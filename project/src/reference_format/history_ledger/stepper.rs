//! 原候选的精确闭包续算。每步只处理一个 fact、baseline 或可达边；
//! 不重新运行领域操作，不把尚未完成的账本安装到 Session。
use super::*;

pub(crate) struct HistoryLedgerStepper {
    next: HistoryLedger,
    project: db::ProjectId,
    facts: Vec<(Key, Fact)>,
    at: usize,
    pending: Vec<(Edge, bool)>,
    baseline_changes: Vec<(Key, u64)>,
    baseline_at: usize,
    credited: BTreeSet<Key>,
    root: ObjectRef,
    roots_started: bool,
    complete: bool,
    failed: Option<ProjectCommandError>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn reference(project: db::ProjectId, role: Role, label: &str, length: u64) -> ObjectRef {
        ObjectRef {
            project,
            role,
            version: VERSION,
            digest: db::BlobId::for_bytes(label.as_bytes()),
            length,
        }
    }
    fn drive(task: &mut HistoryLedgerStepper, b: &mut Budget) -> HistoryLedger {
        while task.step(b).unwrap() != ProjectionStep::Ready {}
        task.result().unwrap()
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn resumable_rebind_preserves_exact_closure_and_original_account() {
        let mut ids = SequenceIdGenerator::new(0x617100);
        let project = ids.generate();
        let owner = ids.generate();
        let image = ids.generate();
        let body = reference(project, Role::RawBody, "old-body", 4096);
        let replacement_body = reference(project, Role::RawBody, "new-body", 8192);
        let before = reference(project, Role::Image, "old-image", 200);
        let after = reference(project, Role::Image, "new-image", 201);
        let root = reference(project, Role::HistoryRoot, "root", 100);
        let facts = vec![
            Fact::object(body.clone(), Vec::new()),
            Fact::object(before.clone(), vec![Edge::object(&body)]),
            Fact::image(owner, image, &before),
            Fact::object(
                root.clone(),
                vec![Edge::image(owner, image), Edge::image(owner, image)],
            ),
        ];
        let mut b = Budget::cold();
        let source = HistoryLedger::default()
            .transition(project, facts, root.clone(), &[], &mut b)
            .unwrap();
        let facts = vec![
            Fact::object(replacement_body.clone(), Vec::new()),
            Fact::object(after.clone(), vec![Edge::object(&replacement_body)]),
            Fact::image(owner, image, &after),
        ];
        let expected = source
            .propose(
                project,
                facts.clone(),
                root.clone(),
                &[replacement_body.clone()],
                &mut b,
            )
            .unwrap();
        let mut task =
            HistoryLedgerStepper::new(&source, project, facts, root, &[replacement_body], &mut b)
                .unwrap();
        let old_charge = source.logical_bytes();
        let mut turns = 0;
        while task.step(&mut b).unwrap() != ProjectionStep::Ready {
            turns += 1;
            assert_eq!(source.logical_bytes(), old_charge);
            assert!(task.result().is_err());
        }
        assert!(
            turns > 8,
            "rebind must actually yield inside edge adjustments"
        );
        assert_eq!(task.result().unwrap().logical_bytes(), 100 + 201);
        assert_eq!(
            task.result().unwrap().logical_bytes(),
            expected.logical_bytes()
        );
        assert_eq!(old_charge, 100 + 200 + 4096);
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn exhausted_job_is_sticky_and_cannot_repeat_partial_edge() {
        let mut ids = SequenceIdGenerator::new(0x617200);
        let project = ids.generate();
        let root = reference(project, Role::HistoryRoot, "root", 100);
        let body = reference(project, Role::RawBody, "body", 1024);
        let mut b = Budget::cold();
        let facts = vec![
            Fact::object(body.clone(), Vec::new()),
            Fact::object(root.clone(), vec![Edge::object(&body)]),
        ];
        let source = HistoryLedger::default();
        let mut task =
            HistoryLedgerStepper::new(&source, project, facts.clone(), root.clone(), &[], &mut b)
                .unwrap();
        let mut exhausted = b.take_allowance(1, 0, 1 << 20, 1 << 20, 1 << 20).unwrap();
        assert_eq!(task.step(&mut exhausted).unwrap(), ProjectionStep::More);
        let error = task.step(&mut exhausted).unwrap_err();
        let remaining = exhausted.remaining_allowance();
        assert_eq!(task.step(&mut exhausted).unwrap_err(), error);
        assert_eq!(exhausted.remaining_allowance(), remaining);
        assert!(task.result().is_err());
        assert_eq!(source.logical_bytes(), 0);
        let mut fresh =
            HistoryLedgerStepper::new(&source, project, facts, root, &[], &mut b).unwrap();
        assert_eq!(drive(&mut fresh, &mut b).logical_bytes(), 1124);
    }
}

impl HistoryLedgerStepper {
    pub(crate) fn new(
        source: &HistoryLedger,
        project: db::ProjectId,
        mut facts: Vec<(Key, Fact)>,
        root: ObjectRef,
        baseline: &[ObjectRef],
        b: &mut Budget,
    ) -> Result<Self> {
        require(
            baseline.len() <= MAX_ACTIVE_AUTHORS && source.baseline.len() <= MAX_ACTIVE_AUTHORS,
            "history baseline owner bound",
        )?;
        root.check(project, Role::HistoryRoot)?;
        // 两个各自有界 baseline 的差集；按实际来源上界收费，保守覆盖 Vec 几何扩容。
        let changes = source
            .baseline
            .len()
            .checked_add(baseline.len())
            .ok_or_else(|| budget("history baseline change count"))?;
        let metadata = (std::mem::size_of::<Self>()
            + 2 * changes * std::mem::size_of::<(Key, u64)>()
            + 2 * baseline.len() * (std::mem::size_of::<Key>() + 4 * std::mem::size_of::<usize>())
            + baseline.len() * std::mem::size_of::<(Key, Fact)>()) as u64;
        b.work(metadata)?;
        b.stage(metadata)?;
        let fact_storage = (facts.capacity() as u64)
            .checked_add(baseline.len() as u64)
            .and_then(|n| n.checked_mul(std::mem::size_of::<(Key, Fact)>() as u64))
            .ok_or_else(|| budget("history fact vector retained overflow"))?;
        // source、candidate及一次path-copy瞬态最多三份完整map；共享只会减少实际占用。
        let map_storage = u64::try_from(
            source
                .map
                .retained_upper()
                .checked_mul(3)
                .ok_or_else(|| budget("history ledger retained overflow"))?,
        )
        .map_err(|_| budget("history ledger retained overflow"))?;
        b.resident(
            metadata
                .checked_add(fact_storage)
                .and_then(|n| n.checked_add(map_storage))
                .ok_or_else(|| budget("history ledger retained overflow"))?,
        )?;
        facts.reserve_exact(baseline.len());
        let mut credited = BTreeSet::new();
        for reference in baseline {
            reference.check(project, Role::RawBody)?;
            let key = Key::Object(Role::RawBody, reference.digest);
            facts.push((
                key,
                Fact {
                    reference: Some(reference.clone()),
                    edges: Arc::from([]),
                    complete: true,
                },
            ));
            credited.insert(key);
        }
        let baseline_changes = source
            .baseline
            .difference(&credited)
            .map(|key| (*key, 0))
            .chain(credited.difference(&source.baseline).map(|key| (*key, 1)))
            .collect::<Vec<_>>();
        Ok(Self {
            next: source.clone(),
            project,
            facts,
            at: 0,
            pending: Vec::new(),
            baseline_changes,
            baseline_at: 0,
            credited,
            root,
            roots_started: false,
            complete: false,
            failed: None,
        })
    }

    /// 失败留在原作业上；再调用不重置费用或重放半个变换。
    pub(crate) fn step(&mut self, b: &mut Budget) -> Result<ProjectionStep> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        let result = self.step_inner(b);
        if let Err(error) = &result {
            self.failed = Some(error.clone());
        }
        result
    }

    fn step_inner(&mut self, b: &mut Budget) -> Result<ProjectionStep> {
        b.phase(VisitPhase::HistoryLedger);
        if self.complete {
            return Ok(ProjectionStep::Ready);
        }
        if let Some((edge, add)) = self.pending.last().cloned() {
            b.visit()?;
            let mut value = self
                .next
                .map
                .get(&edge.key)
                .cloned()
                .ok_or_else(|| budget("history closure fact missing / NeedsCold"))?;
            require(
                edge.shallow || value.fact.complete,
                "history strong closure not validated / NeedsCold",
            )?;
            let prior = value.full;
            let count = if edge.shallow {
                &mut value.shallow
            } else {
                &mut value.full
            };
            *count = if add {
                count.checked_add(1)
            } else {
                count.checked_sub(1)
            }
            .ok_or_else(|| invalid("history closure reference count overflow/underflow"))?;
            let expand = !edge.shallow && ((add && prior == 0) || (!add && value.full == 0));
            if expand {
                require(
                    self.pending
                        .len()
                        .checked_sub(1)
                        .and_then(|n| n.checked_add(value.fact.edges.len()))
                        .is_some_and(|n| n <= FACTS),
                    "history closure pending work",
                )?;
                b.work(value.fact.edges.len() as u64)?;
                b.stage((value.fact.edges.len() * std::mem::size_of::<(Edge, bool)>()) as u64)?;
                b.resident(
                    (2 * value.fact.edges.len() * std::mem::size_of::<(Edge, bool)>()) as u64,
                )?;
            }
            self.next.set(edge.key, value.clone(), b)?;
            self.pending.pop();
            if expand {
                self.pending
                    .extend(value.fact.edges.iter().cloned().map(|edge| (edge, add)));
            }
            return Ok(ProjectionStep::More);
        }
        if let Some((key, fact)) = self.facts.get(self.at).cloned() {
            self.define(key, fact, b)?;
            self.at += 1;
            return Ok(ProjectionStep::More);
        }
        if let Some((key, count)) = self.baseline_changes.get(self.baseline_at).copied() {
            b.visit()?;
            let mut value = self
                .next
                .map
                .get(&key)
                .cloned()
                .ok_or_else(|| invalid("history baseline missing"))?;
            value.baseline = count;
            self.next.set(key, value, b)?;
            self.baseline_at += 1;
            return Ok(ProjectionStep::More);
        }
        if !self.roots_started {
            if self.next.root.as_ref() != Some(&self.root) {
                b.stage((2 * std::mem::size_of::<(Edge, bool)>()) as u64)?;
                b.resident((4 * std::mem::size_of::<(Edge, bool)>()) as u64)?;
                if let Some(old) = &self.next.root {
                    self.pending.push((Edge::object(old), false));
                }
                self.pending.push((Edge::object(&self.root), true));
            }
            self.roots_started = true;
            return Ok(ProjectionStep::More);
        }
        self.next.root = Some(self.root.clone());
        self.next.baseline = self.credited.clone();
        self.complete = true;
        Ok(ProjectionStep::Ready)
    }

    fn define(&mut self, key: Key, fact: Fact, b: &mut Budget) -> Result<()> {
        require(
            self.next.project.is_none_or(|p| p == self.project),
            "history ledger project",
        )?;
        if let Some(reference) = &fact.reference {
            reference.check(self.project, reference.role)?;
            require(
                key == Key::Object(reference.role, reference.digest),
                "ledger exact fact key",
            )?;
        } else {
            require(
                matches!(
                    key,
                    Key::Image(_, _) | Key::ArchivePart(_, _) | Key::FullSourcePublication(_)
                ),
                "ledger virtual image/archive/Full-source key",
            )?;
        }
        require(fact.edges.len() <= 512, "ledger fact fanout")?;
        b.visit()?;
        let old = self.next.map.get(&key).cloned();
        if let Some(old) = &old {
            require(
                old.fact.reference == fact.reference,
                "ledger fact reference changed",
            )?;
            if (old.fact.complete && !fact.complete) || old.fact.as_ref() == &fact {
                return Ok(());
            }
            require(
                (matches!(key, Key::Image(_, _)) && old.fact.reference.is_none())
                    || (!matches!(key, Key::ArchivePart(_, _))
                        && !old.fact.complete
                        && old.full == 0),
                "ledger immutable fact changed",
            )?;
        }
        require(
            old.is_some() || self.next.map.len() < FACTS,
            "history ledger fact cache / NeedsCold",
        )?;
        let rebind = old.as_ref().is_some_and(|value| value.full > 0);
        if rebind {
            let count = old.as_ref().unwrap().fact.edges.len() + fact.edges.len();
            b.work(count as u64)?;
            b.stage((count * std::mem::size_of::<(Edge, bool)>()) as u64)?;
            b.resident((2 * count * std::mem::size_of::<(Edge, bool)>()) as u64)?;
        }
        b.stage((2 * std::mem::size_of::<Fact>()) as u64)?;
        // 新key及Image重绑定可能增大事实；分配前预留完整新值，旧值不退款。
        b.resident(
            u64::try_from(Map::fact_retained_upper(&fact) * 3)
                .map_err(|_| budget("history fact retained overflow"))?,
        )?;
        // Match synchronous define: retain one fact carrier, preserving the
        // original admission and reachability counts without a discarded Arc.
        let value = Value {
            fact: Arc::new(fact),
            full: old.as_ref().map_or(0, |value| value.full),
            shallow: old.as_ref().map_or(0, |value| value.shallow),
            baseline: old.as_ref().map_or(0, |value| value.baseline),
        };
        self.next.set(key, value.clone(), b)?;
        self.next.project = Some(self.project);
        if rebind {
            self.pending.extend(
                value
                    .fact
                    .edges
                    .iter()
                    .rev()
                    .cloned()
                    .map(|edge| (edge, true)),
            );
            self.pending.extend(
                old.unwrap()
                    .fact
                    .edges
                    .iter()
                    .rev()
                    .cloned()
                    .map(|edge| (edge, false)),
            );
        }
        Ok(())
    }

    pub(crate) fn result(&self) -> Result<HistoryLedger> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        require(self.complete, "history ledger continuation not complete")?;
        Ok(self.next.clone())
    }
}
