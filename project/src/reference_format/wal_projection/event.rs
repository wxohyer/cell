//! 单个原接受事实的有界纯投影；成功结果仍由外层核验并安装。
use super::*;

/// 每次仅推进一个Index节点或一个闭合控制对象。失败保留phase、children与objects。
pub(crate) struct EventProjectionKernel {
    facts: Arc<AcceptedEventFacts>,
    before: ProjectionSource,
    index: usize,
    active: Option<IndexProjectionStepper>,
    roots: Vec<IndexRoot>,
    objects: ObjectBatch,
    state: Option<ObjectRef>,
    frame: Option<ObjectRef>,
    completed: Option<Arc<ProjectedEvent>>,
}
impl EventProjectionKernel {
    pub(crate) fn new(
        facts: Arc<AcceptedEventFacts>,
        before: ProjectionSource,
        b: &mut Budget,
    ) -> Result<Self> {
        before.state.check(facts.project, Role::StateRoot)?;
        require(
            !matches!(facts.kind, WalKind::Save),
            "ordinary event projection excludes Save",
        )?;
        require(
            facts.live_before.next_event(facts.sequence)? == facts.live_after
                && facts.live_after.project() == facts.project,
            "event projection original live identity",
        )?;
        let own = Self::metadata_upper()?;
        b.work(own)?;
        b.stage(own)?;
        let mut objects = ObjectBatch::default();
        objects.merge_charged(&facts.objects, b)?;
        Ok(Self {
            facts,
            before,
            index: 0,
            active: None,
            roots: Vec::with_capacity(4),
            objects,
            state: None,
            frame: None,
            completed: None,
        })
    }
    pub(crate) fn metadata_upper() -> Result<u64> {
        (std::mem::size_of::<Self>() as u64)
            .checked_add(4 * std::mem::size_of::<IndexRoot>() as u64)
            .and_then(|n| n.checked_add(4 * std::mem::size_of::<usize>() as u64))
            .ok_or_else(|| budget("event kernel metadata overflow"))
    }
    pub(crate) fn step(&mut self, b: &mut Budget) -> Result<ProjectionStep> {
        if self.completed.is_some() {
            return Ok(ProjectionStep::Ready);
        }
        if self.index < 4 {
            if self.active.is_none() {
                self.active = Some(self.facts.indexes[self.index].projection_stepper(b)?);
            } else if self.active.as_mut().expect("active index").step(
                self.facts.project,
                &mut self.objects,
                b,
            )? == ProjectionStep::Ready
            {
                let root = self.active.as_ref().expect("active index").result()?;
                self.roots.push(root);
                self.active = None;
                self.index += 1;
            }
            return Ok(ProjectionStep::More);
        }
        if self.state.is_none() {
            require(self.roots.len() == 4, "event projection four index roots")?;
            let state = StateRoot {
                selected_resource_catalog: self.facts.selected_resource_catalog.clone(),
                archive: self.facts.archive.clone(),
                selected_archive: self.facts.selected_archive.clone(),
                folders: self.facts.folders.clone(),
                selected_folders: self.facts.selected_folders.clone(),
                selected_settings: Some(self.facts.selected_settings.clone()),
                expired_result_snapshots_through: self.facts.expired,
                author: self.roots[0].clone(),
                saved: self.roots[1].clone(),
                images: self.roots[2].clone(),
                results: self.roots[3].clone(),
                history: self.facts.history.clone(),
                catalog: self.facts.catalog.clone(),
                settings: self.facts.settings.clone(),
                cursor: self.facts.to,
                saved_through: self.facts.saved_through,
            };
            let reference = self
                .objects
                .put(self.facts.project, Role::StateRoot, &state, b)?;
            self.state = Some(reference);
            return Ok(ProjectionStep::More);
        }
        if self.frame.is_none() {
            self.objects.check_inventory(self.facts.project, b)?;
            require(
                self.objects.refs.len() <= 512,
                "event frame new object fanout",
            )?;
            let bytes = (self.objects.refs.len() as u64)
                .checked_mul(std::mem::size_of::<ObjectRef>() as u64)
                .ok_or_else(|| budget("event frame ref buffer"))?;
            b.work(bytes)?;
            b.stage(bytes)?;
            let frame = WalFrame {
                save: None,
                source: self.before.state.clone(),
                entry: self.facts.entry.clone(),
                new_objects: self.objects.refs.values().cloned().collect(),
                epoch: self.facts.live_after.epoch(),
                sequence: self.facts.sequence,
                previous: self.before.previous_frame,
                command_id: self.facts.command_id,
                binding: self.facts.binding,
                kind: self.facts.kind.clone(),
                from: self.facts.from,
                to: self.facts.to,
                state: self.state.as_ref().expect("state encoded").clone(),
                terminal: self.facts.terminal.clone(),
            };
            let reference = self
                .objects
                .put(self.facts.project, Role::WalFrame, &frame, b)?;
            self.frame = Some(reference);
            return Ok(ProjectionStep::More);
        }
        let mut owned = Some(std::mem::take(&mut self.objects));
        let reservation = match WalReservation::from_owned_batch_at(
            self.facts.project,
            self.facts.sequence,
            &mut owned,
            self.state.as_ref().expect("state encoded").clone(),
            self.frame.as_ref().expect("frame encoded").clone(),
            self.facts.to,
            Some(self.before.clone()),
            b,
        ) {
            Ok(value) => value,
            Err(error) => {
                // owned API在所有校验与收费成功前不take；错误交还同一份容器。
                self.objects = owned.expect("failed owned reservation retains batch");
                return Err(error);
            }
        };
        let completed = reservation
            .projected()
            .expect("exact reservation has projection");
        self.completed = Some(completed);
        Ok(ProjectionStep::Ready)
    }
    pub(crate) fn result(&self) -> Result<Arc<ProjectedEvent>> {
        self.completed
            .clone()
            .ok_or_else(|| invalid("event projection not ready"))
    }
}
