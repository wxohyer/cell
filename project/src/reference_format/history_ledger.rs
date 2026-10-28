//! Derived per-history closure account. Facts come only from the owning writer
//! or the bounded semantic loader. No serialized stamps/charges grant credit.
//! Weak witness siblings and publication/history audit links are not traversed.
use super::*;
use std::{collections::BTreeSet, sync::Arc};
mod map;
mod stepper;
use map::Map;
pub(crate) use stepper::HistoryLedgerStepper;
const FACTS: usize = 65_536;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum Key {
    Object(Role, db::BlobId),
    Image(db::AssetId, ImageId),
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Edge {
    pub key: Key,
    pub shallow: bool,
}
impl Edge {
    pub fn object(reference: &ObjectRef) -> Self {
        Self {
            key: Key::Object(reference.role, reference.digest),
            shallow: false,
        }
    }
    pub fn shallow(reference: &ObjectRef) -> Self {
        Self {
            shallow: true,
            ..Self::object(reference)
        }
    }
    pub fn image(owner: db::AssetId, image: ImageId) -> Self {
        Self {
            key: Key::Image(owner, image),
            shallow: false,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Fact {
    pub reference: Option<ObjectRef>,
    pub edges: Arc<[Edge]>,
    pub complete: bool,
}
impl Fact {
    pub fn object(reference: ObjectRef, edges: Vec<Edge>) -> (Key, Self) {
        (
            Key::Object(reference.role, reference.digest),
            Self {
                reference: Some(reference),
                edges: edges.into(),
                complete: true,
            },
        )
    }
    pub fn image(owner: db::AssetId, image: ImageId, reference: &ObjectRef) -> (Key, Self) {
        (
            Key::Image(owner, image),
            Self {
                reference: None,
                edges: vec![Edge::object(reference)].into(),
                complete: true,
            },
        )
    }
}
#[derive(Clone)]
struct Value {
    fact: Arc<Fact>,
    full: u64,
    shallow: u64,
    baseline: u64,
}
impl Value {
    fn charged(&self) -> u128 {
        if (self.full > 0 || self.shallow > 0) && self.baseline == 0 {
            self.fact.reference.as_ref().map_or(0, |r| r.length as u128)
        } else {
            0
        }
    }
}
#[derive(Clone, Default)]
pub(crate) struct HistoryLedger {
    project: Option<db::ProjectId>,
    map: Map,
    root: Option<ObjectRef>,
    baseline: BTreeSet<Key>,
}
impl HistoryLedger {
    fn set(&mut self, key: Key, value: Value, b: &mut Budget) -> Result<()> {
        // Conservative path-copy/rotation reservation, independent of payload
        // accounting and not an RSS claim. Height/count are internally bounded.
        b.stage(self.map.allocation_bound())?;
        self.map = self.map.put(key, value);
        Ok(())
    }
    pub(crate) fn logical_bytes(&self) -> u128 {
        self.map.charged()
    }
    pub(crate) fn define(
        &mut self,
        project: db::ProjectId,
        key: Key,
        fact: Fact,
        b: &mut Budget,
    ) -> Result<()> {
        require(
            self.project.is_none_or(|p| p == project),
            "history ledger project",
        )?;
        self.project = Some(project);
        if let Some(reference) = &fact.reference {
            reference.check(project, reference.role)?;
            require(
                key == Key::Object(reference.role, reference.digest),
                "ledger exact fact key",
            )?;
        } else {
            require(matches!(key, Key::Image(_, _)), "ledger virtual image key")?;
        }
        require(fact.edges.len() <= 512, "ledger fact fanout")?;
        b.visit()?;
        let old = self.map.get(&key).cloned();
        if let Some(old) = &old {
            require(
                old.fact.reference == fact.reference,
                "ledger fact reference changed",
            )?;
            if old.fact.complete && !fact.complete {
                return Ok(());
            }
            if old.fact.as_ref() == &fact {
                return Ok(());
            }
            // Immutable CAS objects cannot change their adjacency/length. Only
            // an already semantically verified ImageId representation may rebind.
            require(
                (matches!(key, Key::Image(_, _)) && old.fact.reference.is_none())
                    || (!old.fact.complete && old.full == 0),
                "ledger immutable fact changed",
            )?;
        }
        require(
            old.is_some() || self.map.len() < FACTS,
            "history ledger fact cache / NeedsCold",
        )?;
        b.stage((2 * std::mem::size_of::<Fact>()) as u64)?;
        let mut value = old.clone().unwrap_or(Value {
            fact: Arc::new(fact.clone()),
            full: 0,
            shallow: 0,
            baseline: 0,
        });
        value.fact = Arc::new(fact);
        self.set(key, value.clone(), b)?;
        if old.as_ref().is_some_and(|v| v.full > 0) {
            // One positive-reachability edge per parent, irrespective of how
            // many roots share it. The old owning ledger is unaffected.
            for edge in old.as_ref().unwrap().fact.edges.iter() {
                self.adjust(edge.clone(), false, b)?;
            }
            for edge in value.fact.edges.iter() {
                self.adjust(edge.clone(), true, b)?;
            }
        }
        Ok(())
    }
    fn adjust(&mut self, first: Edge, add: bool, b: &mut Budget) -> Result<()> {
        b.stage(std::mem::size_of::<Edge>() as u64)?;
        let mut pending = vec![first];
        while let Some(edge) = pending.pop() {
            b.visit()?;
            let mut value = self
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
            if !edge.shallow && ((add && prior == 0) || (!add && value.full == 0)) {
                require(
                    pending
                        .len()
                        .checked_add(value.fact.edges.len())
                        .is_some_and(|n| n <= FACTS),
                    "history closure pending work",
                )?;
                b.work(value.fact.edges.len() as u64)?;
                b.stage(
                    (value.fact.edges.len() as u64)
                        .checked_mul(std::mem::size_of::<Edge>() as u64)
                        .ok_or_else(|| budget("history closure work staging"))?,
                )?;
                pending.extend(value.fact.edges.iter().cloned());
            }
            self.set(edge.key, value, b)?;
        }
        Ok(())
    }
    pub(crate) fn transition(
        &self,
        project: db::ProjectId,
        facts: impl IntoIterator<Item = (Key, Fact)>,
        root: ObjectRef,
        baseline: &[ObjectRef],
        b: &mut Budget,
    ) -> Result<Self> {
        let next = self.propose(project, facts, root, baseline, b)?;
        next.ensure_limit()?;
        Ok(next)
    }
    pub(crate) fn ensure_limit(&self) -> Result<()> {
        if self.logical_bytes() > HISTORY_BYTES as u128 {
            return Err(budget("combined history logical closure bytes"));
        }
        Ok(())
    }
    pub(crate) fn propose(
        &self,
        project: db::ProjectId,
        facts: impl IntoIterator<Item = (Key, Fact)>,
        root: ObjectRef,
        baseline: &[ObjectRef],
        b: &mut Budget,
    ) -> Result<Self> {
        require(baseline.len() <= 2, "history baseline owner bound")?;
        root.check(project, Role::HistoryRoot)?;
        let mut next = self.clone();
        for (key, fact) in facts {
            next.define(project, key, fact, b)?;
        }
        // Only actual verified raw Full baselines receive byte credit. A
        // current delta's ancestry is never an automatic free closure.
        let mut credited = BTreeSet::new();
        for reference in baseline {
            reference.check(project, Role::RawBody)?;
            let key = Key::Object(Role::RawBody, reference.digest);
            next.define(
                project,
                key.clone(),
                Fact {
                    reference: Some(reference.clone()),
                    edges: Arc::from([]),
                    complete: true,
                },
                b,
            )?;
            credited.insert(key);
        }
        for key in self.baseline.difference(&credited) {
            b.visit()?;
            let mut value = next
                .map
                .get(key)
                .cloned()
                .ok_or_else(|| invalid("history baseline missing"))?;
            value.baseline = 0;
            next.set(*key, value, b)?;
        }
        for key in credited.difference(&self.baseline) {
            b.visit()?;
            let mut value = next
                .map
                .get(key)
                .cloned()
                .ok_or_else(|| invalid("history baseline missing"))?;
            value.baseline = 1;
            next.set(*key, value, b)?;
        }
        if self.root.as_ref() != Some(&root) {
            next.adjust(Edge::object(&root), true, b)?;
            if let Some(old) = &self.root {
                next.adjust(Edge::object(old), false, b)?;
            }
        }
        next.root = Some(root);
        next.baseline = credited;
        Ok(next)
    }
}

impl ObjectBatch {
    pub(crate) fn ledger_plan(&self, b: &mut Budget) -> Result<Vec<(Key, Fact)>> {
        let count =
            u64::try_from(self.ledger_facts.len()).map_err(|_| budget("ledger fact count"))?;
        require(count <= 1_000_000, "ledger fact occurrence bound")?;
        b.work(count)?;
        b.stage(
            count
                .checked_mul(std::mem::size_of::<(Key, Fact)>() as u64)
                .ok_or_else(|| budget("ledger fact staging"))?,
        )?;
        Ok(self.ledger_facts.clone())
    }
    pub(crate) fn ledger_leaf(&mut self, reference: &ObjectRef) {
        self.ledger_facts
            .push(Fact::object(reference.clone(), Vec::new()));
    }
    fn ledger_shallow(&mut self, reference: &ObjectRef) {
        self.ledger_facts.push((
            Key::Object(reference.role, reference.digest),
            Fact {
                reference: Some(reference.clone()),
                edges: Arc::from([]),
                complete: false,
            },
        ));
    }
    pub(crate) fn ledger_image(&mut self, reference: &ObjectRef, image: &Image) {
        let edges = match &image.representation {
            Representation::Full { body, .. } => {
                self.ledger_leaf(body);
                vec![Edge::object(body)]
            }
            Representation::Delta { base, delta, .. } => {
                self.ledger_leaf(delta);
                vec![Edge::image(image.owner, *base), Edge::object(delta)]
            }
        };
        self.ledger_facts
            .push(Fact::object(reference.clone(), edges));
        self.ledger_facts
            .push(Fact::image(image.owner, image.id, reference));
    }
    pub(crate) fn ledger_entry(&mut self, reference: &ObjectRef, entry: &Entry, effect: &Effect) {
        let mut effect_edges = Vec::new();
        match effect {
            Effect::AssetPaths {
                before_folders,
                before_catalog,
                after_catalog,
                forward_diff,
                reverse_diff,
            } => {
                for value in [
                    before_folders,
                    before_catalog,
                    after_catalog,
                    forward_diff,
                    reverse_diff,
                ] {
                    self.ledger_leaf(value);
                    effect_edges.push(Edge::object(value));
                }
            }
            Effect::Folders {
                before_catalog,
                before,
                after,
                forward_diff,
                reverse_diff,
            } => {
                for value in [before_catalog, before, after, forward_diff, reverse_diff] {
                    self.ledger_leaf(value);
                    effect_edges.push(Edge::object(value));
                }
            }
            Effect::Settings {
                before_folders,
                before_catalog,
                after_catalog,
                before,
                after,
                forward_diff,
                reverse_diff,
            } => {
                for value in [
                    before_folders,
                    before_catalog,
                    after_catalog,
                    before,
                    after,
                    forward_diff,
                    reverse_diff,
                ] {
                    self.ledger_leaf(value);
                    effect_edges.push(Edge::object(value));
                }
            }
            Effect::Domain {
                owner,
                before,
                after,
                saved_image_at_creation,
                delta,
                forward_diff,
                reverse_diff,
                ..
            } => {
                for image in [before, after, saved_image_at_creation] {
                    effect_edges.push(Edge::image(*owner, *image));
                }
                for value in [delta, forward_diff, reverse_diff] {
                    self.ledger_leaf(value);
                    effect_edges.push(Edge::object(value));
                }
            }
            Effect::SavedSelection {
                owners,
                witness,
                settings,
                folders,
                asset_paths,
                ..
            } => {
                if let Some(edge) = asset_paths {
                    for value in [&edge.before, &edge.after] {
                        self.ledger_leaf(value);
                        effect_edges.push(Edge::object(value));
                    }
                }
                if let Some(edge) = folders {
                    for value in [&edge.before, &edge.after] {
                        self.ledger_leaf(value);
                        effect_edges.push(Edge::object(value));
                    }
                }
                for value in [
                    witness.header.folders.as_ref(),
                    witness.header.selected_folders.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    self.ledger_shallow(value);
                    effect_edges.push(Edge::shallow(value));
                }
                if let Some(edge) = settings {
                    for value in [&edge.before, &edge.after] {
                        self.ledger_leaf(value);
                        effect_edges.push(Edge::object(value));
                    }
                }
                // save_witness::verify reads this exact Catalog to prove the
                // complete frozen owner set. Its bytes are a required shallow
                // strong edge; references inside the Catalog remain outside
                // this witness proof and receive no closure/ledger credit.
                self.ledger_shallow(&witness.header.catalog);
                effect_edges.push(Edge::shallow(&witness.header.catalog));
                if let Some(value) = &witness.header.selected_asset_catalog {
                    self.ledger_shallow(value);
                    effect_edges.push(Edge::shallow(value));
                }
                for value in [
                    &witness.header.settings,
                    witness
                        .header
                        .selected_settings
                        .as_ref()
                        .unwrap_or(&witness.header.settings),
                ] {
                    self.ledger_shallow(value);
                    effect_edges.push(Edge::shallow(value));
                }
                for edge in owners {
                    effect_edges.push(Edge::image(edge.owner, edge.before.image));
                    effect_edges.push(Edge::image(edge.owner, edge.after.image));
                }
                // Explicit members/path node bytes are strong shallow edges;
                // their siblings, source StateRoot and remaining header refs are
                // weak commitments, never historical closure/credit evidence.
                for path in witness
                    .author
                    .iter()
                    .chain(&witness.saved)
                    .chain(&witness.images)
                {
                    for value in path.path.iter().chain(std::iter::once(&path.value)) {
                        self.ledger_shallow(value);
                        effect_edges.push(Edge::shallow(value));
                    }
                }
            }
        }
        self.ledger_facts
            .push(Fact::object(entry.effect.clone(), effect_edges));
        let mut edges = vec![Edge::object(&entry.effect)];
        if let Origin::Single { request } = &entry.origin {
            self.ledger_leaf(request);
            edges.push(Edge::object(request));
        }
        self.ledger_facts
            .push(Fact::object(reference.clone(), edges));
    }
    pub(crate) fn ledger_history_node(&mut self, reference: &ObjectRef, node: &HistoryNode) {
        let edges = match node {
            HistoryNode::Leaf { entry } => vec![Edge::object(entry)],
            HistoryNode::Branch { left, right, .. } => {
                vec![Edge::object(left), Edge::object(right)]
            }
        };
        self.ledger_facts
            .push(Fact::object(reference.clone(), edges));
    }
    pub(crate) fn ledger_history_root(&mut self, reference: &ObjectRef, root: &HistoryRoot) {
        self.ledger_facts.push(Fact::object(
            reference.clone(),
            root.undo
                .iter()
                .chain(root.redo.iter())
                .map(Edge::object)
                .collect(),
        ));
    }
}
#[cfg(test)]
mod stepper_tests;
#[cfg(test)]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32"), feature = "memory-first-authoring"))]
mod real_catalog_tests;
