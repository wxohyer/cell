//! Derived per-history closure account. Facts come only from the owning writer
//! or the bounded semantic loader. No serialized stamps/charges grant credit.
//! Weak witness siblings and publication/history audit links are not traversed.
use super::*;
use std::{collections::BTreeSet, sync::Arc};
mod map;
mod reuse;
mod stepper;
use map::Map;
pub(crate) use reuse::{
    AppendOnlyReuseMap, ReuseCauseScratch, reserve_reuse_tree_insert, reserve_reuse_vec_push,
};
pub(crate) use stepper::HistoryLedgerStepper;
const FACTS: usize = 65_536;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum Key {
    Object(Role, db::BlobId),
    Image(db::AssetId, ImageId),
    // Archive canonical条目顺序的固定512边分组；不是持久对象或Blob信用。
    ArchivePart(db::BlobId, u32),
    // Full 原 cause 的两个浅 metadata 验证依赖；非 wire、非历史树递归边。
    FullSourcePublication(db::BlobId),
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
    fn check(&self, project: db::ProjectId, key: Key) -> Result<()> {
        if let Some(reference) = &self.reference {
            reference.check(project, reference.role)?;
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
        require(self.edges.len() <= 512, "ledger fact fanout")
    }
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
    // 调用方先完成费用预收；这里只分配最终 Fact，保留 full/shallow 计数及 baseline 信用。
    fn from_fact(fact: Fact, previous: Option<&Self>) -> Self {
        Self {
            fact: Arc::new(fact),
            full: previous.map_or(0, |value| value.full),
            shallow: previous.map_or(0, |value| value.shallow),
            baseline: previous.map_or(0, |value| value.baseline),
        }
    }
    fn can_replace_fact(&self, key: Key) -> bool {
        (matches!(key, Key::Image(_, _)) && self.fact.reference.is_none())
            || (!matches!(key, Key::ArchivePart(_, _)) && !self.fact.complete && self.full == 0)
    }
    // 只有强引用从零变正或从正变零才传播子边；共享根不会重复展开同一个父事实。
    fn adjust_reachability(&mut self, shallow: bool, add: bool) -> Result<bool> {
        require(
            shallow || self.fact.complete,
            "history strong closure not validated / NeedsCold",
        )?;
        let prior = self.full;
        let count = if shallow {
            &mut self.shallow
        } else {
            &mut self.full
        };
        *count = if add {
            count.checked_add(1)
        } else {
            count.checked_sub(1)
        }
        .ok_or_else(|| invalid("history closure reference count overflow/underflow"))?;
        Ok(!shallow && ((add && prior == 0) || (!add && self.full == 0)))
    }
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
        // The candidate owns its map. Prepay the borrowed allocation query,
        // then bound every clone, inserted leaf, and rotation before writing.
        b.work(self.map.rank_lookup_work_upper())?;
        b.stage(self.map.put_allocation_upper(&key))?;
        self.map.put(key, value);
        Ok(())
    }
    /// A borrowed old material must already have an exact strong fact in the
    /// validated source. Coverage alone may include only a shallow declaration.
    pub(crate) fn has_exact_complete_fact(
        &self,
        reference: &ObjectRef,
        image: Option<(db::AssetId, ImageId)>,
        b: &mut Budget,
    ) -> Result<bool> {
        b.work(2 * self.map.rank_lookup_work_upper())?;
        let key = Key::Object(reference.role, reference.digest);
        let object = self.map.get(&key).is_some_and(|value| {
            value.fact.complete && value.fact.reference.as_ref() == Some(reference)
        });
        Ok(object
            && image.is_none_or(|(owner, image)| {
                self.map
                    .get(&Key::Image(owner, image))
                    .is_some_and(|value| {
                        value.fact.complete
                            && value.fact.edges.as_ref() == [Edge::object(reference)]
                    })
            }))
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
        fact.check(project, key)?;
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
            if !old.can_replace_fact(key) {
                return Err(invalid(format!(
                    "ledger immutable fact changed: key={key:?}; old_edges={}, new_edges={}, old_complete={}, new_complete={}, full={}, shallow={}, baseline={}",
                    old.fact.edges.len(),
                    fact.edges.len(),
                    old.fact.complete,
                    fact.complete,
                    old.full,
                    old.shallow,
                    old.baseline
                )));
            }
        }
        require(
            old.is_some() || self.map.len() < FACTS,
            "history ledger fact cache / NeedsCold",
        )?;
        b.stage((2 * std::mem::size_of::<Fact>()) as u64)?;
        let value = Value::from_fact(fact, old.as_ref());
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
            if value.adjust_reachability(edge.shallow, add)? {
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
    #[cfg_attr(all(test, not(target_arch = "wasm32")), track_caller)]
    fn set_baseline(&mut self, key: Key, count: u64, b: &mut Budget) -> Result<()> {
        b.visit()?;
        let mut value = self
            .map
            .get(&key)
            .cloned()
            .ok_or_else(|| invalid("history baseline missing"))?;
        value.baseline = count;
        self.set(key, value, b)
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
        require(
            baseline.len() <= MAX_ACTIVE_AUTHORS && self.baseline.len() <= MAX_ACTIVE_AUTHORS,
            "history baseline owner bound",
        )?;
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
            next.set_baseline(*key, 0, b)?;
        }
        for key in credited.difference(&self.baseline) {
            next.set_baseline(*key, 1, b)?;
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
    /// 续接作业需要独立持有计划，不能借用稍后仍会合并或移交的 batch。
    pub(crate) fn ledger_plan(&self, b: &mut Budget) -> Result<Vec<(Key, Fact)>> {
        self.reserve_ledger_plan(b)?;
        Ok(self.ledger_facts.clone())
    }
    /// 同步调用按原顺序借用事实，不复制整份 Vec；batch 留给后续闭包校验和发布。
    /// 两种计划沿用相同预收费，借用不授予新的验证或预算信用。
    pub(crate) fn borrowed_ledger_plan<'a>(
        &'a self,
        b: &mut Budget,
    ) -> Result<std::iter::Cloned<std::slice::Iter<'a, (Key, Fact)>>> {
        self.reserve_ledger_plan(b)?;
        Ok(self.ledger_facts.iter().cloned())
    }
    fn reserve_ledger_plan(&self, b: &mut Budget) -> Result<()> {
        let count =
            u64::try_from(self.ledger_facts.len()).map_err(|_| budget("ledger fact count"))?;
        require(count <= 1_000_000, "ledger fact occurrence bound")?;
        b.work(count)?;
        b.stage(
            count
                .checked_mul(std::mem::size_of::<(Key, Fact)>() as u64)
                .ok_or_else(|| budget("ledger fact staging"))?,
        )?;
        Ok(())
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
    /// 精确immutable对象及其真实谱系；旧Archive引用不重绑当前ImageId别名。
    pub(crate) fn ledger_explicit_image_object(&mut self, reference: &ObjectRef, image: &Image) {
        let mut edges = match &image.representation {
            Representation::Full { body, .. } => {
                self.ledger_leaf(body);
                vec![Edge::object(body)]
            }
            Representation::Delta { base, delta, .. } => {
                self.ledger_leaf(delta);
                vec![Edge::image(image.owner, *base), Edge::object(delta)]
            }
        };
        for blob in image.auxiliary.iter().chain(&image.pinned_content) {
            let raw = ObjectRef {
                role: Role::RawBody,
                version: VERSION,
                project: reference.project,
                digest: blob.blob,
                length: blob.len,
            };
            self.ledger_leaf(&raw);
            edges.push(Edge::object(&raw));
        }
        self.ledger_facts
            .push(Fact::object(reference.clone(), edges));
    }
    pub(crate) fn ledger_image(&mut self, reference: &ObjectRef, image: &Image) {
        self.ledger_explicit_image_object(reference, image);
        self.ledger_facts
            .push(Fact::image(image.owner, image.id, reference));
    }
    /// 真实Archive拥有完整Image谱系；仅按canonical entry/owner顺序分组，
    /// 每组保持原512边门。Image的完整事实必须由原resolver实际读取后补齐。
    pub(crate) fn ledger_archive(
        &mut self,
        reference: &ObjectRef,
        archive: &ResourceArchive,
    ) -> Result<()> {
        reference.check(reference.project, Role::ResourceArchive)?;
        let count = archive.entries.iter().try_fold(0usize, |n, entry| {
            n.checked_add(entry.owners.len())
                .ok_or_else(|| budget("archive ledger owner count"))
        })?;
        if count > 2048 {
            return Err(budget("archive ledger owner bound"));
        }
        let mut groups = Vec::with_capacity(count.div_ceil(512));
        let mut images = Vec::with_capacity(count.min(512));
        let mut part = 0u32;
        for entry in &archive.entries {
            for owner in &entry.owners {
                owner.image.check(reference.project, Role::Image)?;
                self.ledger_shallow(&owner.image);
                images.push(Edge::object(&owner.image));
                if images.len() == 512 {
                    let key = Key::ArchivePart(reference.digest, part);
                    self.ledger_facts.push((
                        key,
                        Fact {
                            reference: None,
                            edges: std::mem::take(&mut images).into(),
                            complete: true,
                        },
                    ));
                    groups.push(Edge {
                        key,
                        shallow: false,
                    });
                    part += 1;
                }
            }
        }
        if !images.is_empty() {
            let key = Key::ArchivePart(reference.digest, part);
            self.ledger_facts.push((
                key,
                Fact {
                    reference: None,
                    edges: images.into(),
                    complete: true,
                },
            ));
            groups.push(Edge {
                key,
                shallow: false,
            });
        }
        require(groups.len() <= 4, "archive ledger fixed group bound")?;
        self.ledger_facts
            .push(Fact::object(reference.clone(), groups));
        Ok(())
    }
    // Archive/Image/ImportProof的强边只先登记不完整身份，真实谱系必须由原读取者补齐。
    // Catalog等metadata叶不递归扩展内部领域引用，也不授body信用。
    fn ledger_strong_ref(&mut self, reference: &ObjectRef, edges: &mut Vec<Edge>) {
        if matches!(
            reference.role,
            Role::ResourceArchive | Role::Image | Role::ImportProof
        ) {
            self.ledger_shallow(reference);
        } else {
            self.ledger_leaf(reference);
        }
        edges.push(Edge::object(reference));
    }
    fn ledger_shallow_ref(&mut self, reference: &ObjectRef, edges: &mut Vec<Edge>) {
        self.ledger_shallow(reference);
        edges.push(Edge::shallow(reference));
    }
    pub(crate) fn ledger_full_source_publication(
        &mut self,
        history: &ObjectRef,
        publication: &ObjectRef,
    ) {
        self.ledger_shallow(history);
        self.ledger_shallow(publication);
        self.ledger_facts.push((
            Key::FullSourcePublication(history.digest),
            Fact {
                reference: None,
                edges: vec![Edge::shallow(history), Edge::shallow(publication)].into(),
                complete: true,
            },
        ));
    }
    fn ledger_resource_source(&mut self, source: &FrozenResourceSource, edges: &mut Vec<Edge>) {
        // 原StateRoot自身bytes是强浅proof；不能沿header的全部index展开ACTIVE B正文。
        self.ledger_shallow_ref(&source.source, edges);
        for value in [
            &source.header.catalog,
            &source.header.selected_resource_catalog,
            &source.header.settings,
        ] {
            self.ledger_shallow_ref(value, edges);
        }
        for value in [&source.header.archive, &source.header.selected_archive] {
            self.ledger_strong_ref(value, edges);
        }
        for value in [
            source.header.folders.as_ref(),
            source.header.selected_folders.as_ref(),
            source.header.selected_settings.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            self.ledger_shallow_ref(value, edges);
        }
        for membership in source
            .author
            .iter()
            .chain(&source.saved)
            .chain(&source.related_images)
        {
            for value in membership
                .path
                .iter()
                .chain(std::iter::once(&membership.value))
            {
                self.ledger_shallow_ref(value, edges);
            }
        }
    }
    pub(crate) fn ledger_import_proof(
        &mut self,
        reference: &ObjectRef,
        proof: &crate::history::reference_import_proof::ImportProof,
    ) -> Result<()> {
        reference.check(proof.project, Role::ImportProof)?;
        let mut seen = std::collections::BTreeSet::new();
        let mut edges = Vec::new();
        for child in proof.content_references() {
            child.check(proof.project, Role::RawBody)?;
            if seen.insert((child.role, child.digest)) {
                require(edges.len() < 512, "ImportProof ledger fanout")?;
                self.ledger_leaf(child);
                edges.push(Edge::object(child));
            }
        }
        self.ledger_facts
            .push(Fact::object(reference.clone(), edges));
        Ok(())
    }
    pub(crate) fn ledger_entry(&mut self, reference: &ObjectRef, entry: &Entry, effect: &Effect) {
        let mut effect_edges = Vec::new();
        match effect {
            Effect::ResourceTopology {
                before,
                after,
                source,
                images,
                source_content,
                output_content,
                allocation,
                forward_diff,
                reverse_diff,
                ..
            } => {
                for roots in [before, after] {
                    for value in [
                        &roots.catalog,
                        &roots.folders,
                        &roots.archive,
                        &roots.settings,
                    ] {
                        self.ledger_strong_ref(value, &mut effect_edges);
                    }
                }
                self.ledger_resource_source(source, &mut effect_edges);
                if let Some(ResourceAllocation::Import { manifest }) = allocation {
                    self.ledger_strong_ref(manifest, &mut effect_edges);
                }
                // 唯一body强边来自真实相关Image及copier实读/实产RawBody；完整owner表不隐含正文。
                for proof in images {
                    self.ledger_strong_ref(&proof.reference, &mut effect_edges);
                }
                for proof in source_content.iter().chain(output_content) {
                    self.ledger_strong_ref(&proof.content, &mut effect_edges);
                }
                for value in [forward_diff, reverse_diff] {
                    self.ledger_strong_ref(value, &mut effect_edges);
                }
            }
            Effect::AssetPaths {
                before_settings,
                before_archive,
                after_folders,
                before_folders,
                before_catalog,
                after_catalog,
                forward_diff,
                reverse_diff,
            } => {
                for value in [
                    before_settings,
                    before_archive,
                    after_folders,
                    before_folders,
                    before_catalog,
                    after_catalog,
                    forward_diff,
                    reverse_diff,
                ] {
                    self.ledger_strong_ref(value, &mut effect_edges);
                }
            }
            Effect::Folders {
                before_settings,
                before_archive,
                before_catalog,
                before,
                after,
                forward_diff,
                reverse_diff,
            } => {
                for value in [
                    before_settings,
                    before_archive,
                    before_catalog,
                    before,
                    after,
                    forward_diff,
                    reverse_diff,
                ] {
                    self.ledger_strong_ref(value, &mut effect_edges);
                }
            }
            Effect::Settings {
                before_archive,
                before_folders,
                before_catalog,
                after_catalog,
                before,
                after,
                forward_diff,
                reverse_diff,
            } => {
                for value in [
                    before_archive,
                    before_folders,
                    before_catalog,
                    after_catalog,
                    before,
                    after,
                    forward_diff,
                    reverse_diff,
                ] {
                    self.ledger_strong_ref(value, &mut effect_edges);
                }
            }
            Effect::Domain {
                owner,
                before,
                after,
                saved_image_at_creation,
                source,
                delta,
                forward_diff,
                reverse_diff,
                ..
            } => {
                for image in [before, after]
                    .into_iter()
                    .chain(saved_image_at_creation.iter())
                {
                    effect_edges.push(Edge::image(*owner, *image));
                }
                if let Some(source) = source {
                    self.ledger_resource_source(source, &mut effect_edges);
                }
                for value in [delta, forward_diff, reverse_diff] {
                    self.ledger_strong_ref(value, &mut effect_edges);
                }
            }
            Effect::DomainFull {
                owner,
                before,
                after,
                saved_image_at_creation,
                source,
                forward_diff,
                reverse_diff,
                ..
            } => {
                for image in [before, after]
                    .into_iter()
                    .chain(saved_image_at_creation.iter())
                {
                    effect_edges.push(Edge::image(*owner, *image));
                }
                self.ledger_resource_source(source, &mut effect_edges);
                effect_edges.push(Edge {
                    key: Key::FullSourcePublication(source.header.history.digest),
                    shallow: false,
                });
                for value in [forward_diff, reverse_diff] {
                    self.ledger_strong_ref(value, &mut effect_edges);
                }
            }
            Effect::SavedSelection {
                owners,
                witness,
                settings,
                folders,
                resource_catalog,
                archive,
                ..
            } => {
                if let Some(edge) = resource_catalog {
                    for value in [&edge.before, &edge.after] {
                        self.ledger_strong_ref(value, &mut effect_edges);
                    }
                }
                if let Some(edge) = archive {
                    for value in [&edge.before, &edge.after] {
                        self.ledger_strong_ref(value, &mut effect_edges);
                    }
                }
                if let Some(edge) = folders {
                    for value in [&edge.before, &edge.after] {
                        self.ledger_strong_ref(value, &mut effect_edges);
                    }
                }
                for value in [
                    witness.header.folders.as_ref(),
                    witness.header.selected_folders.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    self.ledger_shallow_ref(value, &mut effect_edges);
                }
                if let Some(edge) = settings {
                    for value in [&edge.before, &edge.after] {
                        self.ledger_strong_ref(value, &mut effect_edges);
                    }
                }
                // Catalog proof只保自身metadata；Archive在本批明确拥有完整真实image谱系。
                for value in [
                    &witness.header.catalog,
                    &witness.header.selected_resource_catalog,
                    &witness.header.history,
                    &witness.physical.publication,
                    &witness.physical.catalog,
                ] {
                    self.ledger_shallow_ref(value, &mut effect_edges);
                }
                for value in [&witness.header.archive, &witness.header.selected_archive] {
                    self.ledger_strong_ref(value, &mut effect_edges);
                }
                for value in [
                    &witness.header.settings,
                    witness
                        .header
                        .selected_settings
                        .as_ref()
                        .unwrap_or(&witness.header.settings),
                ] {
                    self.ledger_shallow_ref(value, &mut effect_edges);
                }
                for edge in owners {
                    for selection in edge.before.iter().chain(&edge.after) {
                        effect_edges.push(Edge::image(edge.owner, selection.image));
                    }
                }
                // 只把chooser真实使用的≤2个目标Image和exact content列为正文强边。
                // physical完整metadata表中未使用的B仍不因证明存在而获得body边。
                for proof in &witness.body_targets {
                    self.ledger_strong_ref(&proof.target.reference, &mut effect_edges);
                    self.ledger_strong_ref(&proof.content.content, &mut effect_edges);
                }
                // membership节点的siblings仍是弱承诺，完整小table不提升未关联body。
                for path in witness
                    .author
                    .iter()
                    .chain(&witness.saved)
                    .chain(&witness.images)
                    .chain(&witness.physical.owners)
                {
                    for value in path.path.iter().chain(std::iter::once(&path.value)) {
                        self.ledger_shallow_ref(value, &mut effect_edges);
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod allocation_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod single_operation_allocation_tests;

#[cfg(all(test, not(target_arch = "wasm32"), feature = "memory-first-authoring"))]
mod real_catalog_tests;
