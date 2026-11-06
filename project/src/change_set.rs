use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use db::{AssetId, ChangeSet, ChangeSetError, ChangeSetId, ReversibleOperation};

use crate::{
    ProjectChange, ProjectResourceOperation, ProjectResourceOperationError, ProjectResourceState,
    ProjectWorkingCopy,
};

// History admission uses canonical JSON lengths as part of the existing
// logical charge. Count the exact same serializer output without allocating
// another complete temporary copy of either directional Diff or the delta.
pub(crate) fn history_json_len(value: &impl serde::Serialize) -> usize {
    struct Counting(usize);
    impl std::io::Write for Counting {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_add(bytes.len())
                .ok_or(std::io::ErrorKind::InvalidData)?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut out = Counting(0);
    serde_json::to_writer(&mut out, value).map_or(usize::MAX / 2, |()| out.0)
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectDependencyImpact {
    pub affected_assets: Vec<AssetId>,
    pub blocking_dependents: Vec<AssetId>,
}

/// Pure numeric upper for the fresh, single-asset `from_domain_delta` shell.
/// Excludes delta input ownership, paired semantic Diff payloads, document roots,
/// source reads, StoredEntry and every other later wrapper. Domain/schema strings
/// must be fresh `str` copies or `String::clone` copies, not arbitrary spare
/// capacities. The two labels come from the constructor's `&str` argument.
/// This computes no builder, scope, ID string or allocation to estimate its size.
pub fn project_domain_delta_shell_upper_bound(
    domain: &str,
    working_schema: &str,
    label_bytes_upper: usize,
) -> Result<u64, crate::ProjectCommandError> {
    use crate::reference_format::native_allocation::Native;
    use std::mem::{align_of, size_of};

    // A new explicit string/Arc allocation gets a 64-byte header/alignment guard.
    // Existing Native::vector's Vec header + 256-byte conservative container
    // projection and the post-meter's root +256 remain unchanged. These are
    // controlled allocation bounds, not claims about allocator RSS or mallocs.
    const ALLOCATION_GUARD_BYTES: u64 = 64;
    const EXISTING_ROOT_PROJECTION_GUARD_BYTES: u64 = 256;
    const CAPABILITY: &str = "project.domain.edit";
    const UUID_HYPHENATED_BYTES: usize = 36;
    const SCOPE_DEPTH: usize = 4;
    let calculate = || -> Option<u64> {
        let mut n = Native(
            (size_of::<ProjectChangeSet>() as u64)
                .checked_add(size_of::<ProjectChangeSetData>() as u64)?
                .checked_add(2 * size_of::<usize>() as u64)?
                .checked_add(EXISTING_ROOT_PROJECTION_GUARD_BYTES)?,
        );
        let text = |n: &mut Native, length: usize| -> Option<()> {
            n.add(
                u64::try_from(length)
                    .ok()?
                    .checked_add(ALLOCATION_GUARD_BYTES)?,
            )
        };
        // Display formats into String by geometric growth. Each final typed ID
        // is PREFIX + ':' + a fixed 36-byte UUID; 2*len covers that growth.
        let formatted_id = |n: &mut Native, prefix: &str| -> Option<()> {
            let length = prefix
                .len()
                .checked_add(1)?
                .checked_add(UUID_HYPHENATED_BYTES)?;
            n.add(
                u64::try_from(length)
                    .ok()?
                    .checked_mul(2)?
                    .checked_add(ALLOCATION_GUARD_BYTES)?,
            )
        };
        // 保留原空 Vec 首次 push 的保守上界；单操作构造已无需这些额外槽位。
        let operation_slots = if size_of::<ProjectResourceOperation>() <= 1024 {
            4
        } else {
            1
        };
        n.vector::<ProjectResourceOperation>(operation_slots)?;
        text(&mut n, label_bytes_upper)?; // ChangeSet::label
        text(&mut n, label_bytes_upper)?; // ProjectChangeSetData::label
        text(&mut n, CAPABILITY.len())?;
        n.vector::<AssetId>(1)?; // affected_assets
        n.vector::<AssetId>(1)?; // dependency_impact.affected_assets
        n.vector::<AssetId>(0)?; // dependency_impact.blocking_dependents
        for _ in 0..2 {
            // Each direction is vec![Semantic, WorkingCopyChanged], then Arc.
            // Deep semantic payloads are separately covered by the domain bound.
            n.vector::<ProjectChange>(2)?;
            n.add(
                (2 * size_of::<usize>() as u64)
                    .checked_add(align_of::<Vec<ProjectChange>>() as u64)?
                    .checked_add(ALLOCATION_GUARD_BYTES)?,
            )?;
        }
        for _ in 0..2 {
            // Each side has exactly one asset-scoped domain.edit requirement.
            // Exact-size collect uses one slot; even a first-push Vec fallback
            // uses at most the fixed four-slot minimum for this element size.
            n.vector::<crate::AuthorizationRequirement>(4)?;
            text(&mut n, CAPABILITY.len())?;
            // db::asset_scope = project / ProjectId / asset / AssetId. The last
            // ScopePath::child clones three entries and pushes one: <=2*depth.
            n.vector::<String>(SCOPE_DEPTH.checked_mul(2)?)?;
            text(&mut n, "project".len())?;
            formatted_id(&mut n, db::ProjectId::PREFIX)?;
            text(&mut n, "asset".len())?;
            formatted_id(&mut n, AssetId::PREFIX)?;
        }
        // Empty object maps allocate only their own Arc bodies, no BTree nodes.
        for bytes in [
            size_of::<BTreeMap<db::BlobId, Vec<u8>>>(),
            size_of::<BTreeMap<db::BlobId, u64>>(),
        ] {
            n.add(
                (bytes as u64)
                    .checked_add(2 * size_of::<usize>() as u64)?
                    .checked_add(ALLOCATION_GUARD_BYTES)?,
            )?;
        }
        text(&mut n, working_schema.len())?; // operation.schema
        text(&mut n, domain.len())?; // operation.before.domain
        text(&mut n, domain.len())?; // operation.after.domain
        Some(n.0)
    };
    calculate().ok_or_else(|| crate::reference_format::budget("domain delta shell upper overflow"))
}

#[derive(Clone, Debug)]
pub struct ProjectChangeSet {
    data: Arc<ProjectChangeSetData>,
    origin: crate::entry_origin::EntryOrigin,
    reference_entry: Option<Arc<crate::reference_format::StoredEntry>>,
    asset_path_catalogs: Option<Arc<AssetPathCatalogProof>>,
    resource_archives: Option<
        Arc<(
            (
                crate::reference_format::ObjectRef,
                Arc<crate::reference_format::ResourceArchive>,
            ),
            (
                crate::reference_format::ObjectRef,
                Arc<crate::reference_format::ResourceArchive>,
            ),
        )>,
    >,
    resource_settings: Option<
        Arc<(
            (crate::reference_format::ObjectRef, Arc<db::ProjectSettings>),
            (crate::reference_format::ObjectRef, Arc<db::ProjectSettings>),
        )>,
    >,
    resource_folders: Option<
        Arc<(
            (
                crate::reference_format::ObjectRef,
                Arc<crate::reference_format::Folders>,
            ),
            (
                crate::reference_format::ObjectRef,
                Arc<crate::reference_format::Folders>,
            ),
        )>,
    >,
}

#[derive(Clone, Debug)]
struct AssetPathCatalogProof {
    before: (crate::reference_format::ObjectRef, Arc<db::ResourceCatalog>),
    after: (crate::reference_format::ObjectRef, Arc<db::ResourceCatalog>),
}

/// Immutable per-entry payload, shared by Session history snapshots. Only a
/// single explicitly mutated entry takes a copy; freezing a recovery seed never
/// clones operations, semantic Diffs or document payloads.
#[derive(Clone, Debug)]
pub struct ProjectChangeSetData {
    pub id: ChangeSetId,
    pub label: String,
    pub merge_key: Option<String>,
    pub affected_assets: Vec<AssetId>,
    pub dependency_impact: ProjectDependencyImpact,
    operations: ChangeSet<ProjectResourceOperation>,
    forward_changes: Arc<Vec<ProjectChange>>,
    reverse_changes: Arc<Vec<ProjectChange>>,
    capability: String,
    new_objects: Arc<BTreeMap<db::BlobId, Vec<u8>>>,
    pub(crate) staged_objects: Arc<BTreeMap<db::BlobId, u64>>,
    forward_requirements: Vec<crate::AuthorizationRequirement>,
    reverse_requirements: Vec<crate::AuthorizationRequirement>,
    pub(crate) external_inputs: Option<Arc<crate::staging::ExternalPublicationInputs>>,
    pub(crate) relation_evidence: crate::domain_relations::ProjectRelationEvidence,
    semantic_mapping: Vec<(cell_semantics::SemanticRef, cell_semantics::SemanticRef)>,
    verified_domain_noop: bool,
}

impl std::ops::Deref for ProjectChangeSet {
    type Target = ProjectChangeSetData;
    fn deref(&self) -> &Self::Target {
        &self.data
    }
}
impl std::ops::DerefMut for ProjectChangeSet {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.data)
    }
}

impl ProjectChangeSet {
    fn constructed(data: ProjectChangeSetData) -> Self {
        Self {
            data: Arc::new(data),
            reference_entry: None,
            asset_path_catalogs: None,
            resource_archives: None,
            resource_folders: None,
            resource_settings: None,
            origin: crate::entry_origin::EntryOrigin::Unproven(
                crate::entry_origin::UnprovenReason::Constructed,
            ),
        }
    }
    fn recovered(data: ProjectChangeSetData) -> Self {
        Self {
            data: Arc::new(data),
            reference_entry: None,
            asset_path_catalogs: None,
            resource_archives: None,
            resource_folders: None,
            resource_settings: None,
            origin: crate::entry_origin::EntryOrigin::Unproven(
                crate::entry_origin::UnprovenReason::RecoveryRecord,
            ),
        }
    }
    /// 派生缓存只接受原Entry已绑定且重新typed编码相等的Catalog；不产生新的权威。
    pub(crate) fn with_asset_path_catalogs(
        mut self,
        before: (crate::reference_format::ObjectRef, Arc<db::ResourceCatalog>),
        after: (crate::reference_format::ObjectRef, Arc<db::ResourceCatalog>),
        b: &mut crate::reference_format::Budget,
    ) -> Result<Self, crate::ProjectCommandError> {
        use crate::reference_format as refs;
        let entry = self
            .reference_entry
            .as_ref()
            .ok_or_else(|| refs::invalid("path cache requires original bound Entry"))?;
        let (expected_before, expected_after) = match &entry.effect {
            refs::Effect::AssetPaths {
                before_catalog,
                after_catalog,
                ..
            } => (before_catalog, after_catalog),
            refs::Effect::SavedSelection {
                resource_catalog: Some(paths),
                ..
            } => (&paths.before, &paths.after),
            refs::Effect::ResourceTopology { before, after, .. } => {
                (&before.catalog, &after.catalog)
            }
            _ => return Err(refs::invalid("Entry has no bound asset path endpoints")),
        };
        refs::require(
            before.0 == *expected_before && after.0 == *expected_after,
            "path cache original effect endpoints",
        )?;
        for (reference, catalog) in [&before, &after] {
            let actual = refs::ObjectBatch::default().put(
                reference.project,
                refs::Role::Catalog,
                catalog.as_ref(),
                b,
            )?;
            refs::require(
                actual == *reference,
                "path cache typed Catalog reference mismatch",
            )?;
        }

        let metadata = (std::mem::size_of::<AssetPathCatalogProof>()
            + 4 * std::mem::size_of::<usize>()) as u64;
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(metadata)?;
        self.asset_path_catalogs = Some(Arc::new(AssetPathCatalogProof { before, after }));
        Ok(self)
    }
    pub(crate) fn asset_path_catalog(
        &self,
        reference: &crate::reference_format::ObjectRef,
    ) -> Option<&Arc<db::ResourceCatalog>> {
        let cache = self.asset_path_catalogs.as_ref()?;
        if cache.before.0 == *reference {
            Some(&cache.before.1)
        } else if cache.after.0 == *reference {
            Some(&cache.after.1)
        } else {
            None
        }
    }

    pub(crate) fn with_resource_archives(
        mut self,
        before: (
            crate::reference_format::ObjectRef,
            Arc<crate::reference_format::ResourceArchive>,
        ),
        after: (
            crate::reference_format::ObjectRef,
            Arc<crate::reference_format::ResourceArchive>,
        ),
        b: &mut crate::reference_format::Budget,
    ) -> Result<Self, crate::ProjectCommandError> {
        use crate::reference_format as refs;
        let effect = &self
            .reference_entry
            .as_ref()
            .ok_or_else(|| refs::invalid("resource cache requires bound Entry"))?
            .effect;
        let (old, next) = match effect {
            refs::Effect::SavedSelection {
                archive: Some(edge),
                ..
            } => (&edge.before, &edge.after),
            refs::Effect::ResourceTopology { before, after, .. } => {
                (&before.archive, &after.archive)
            }
            _ => return Err(refs::invalid("Entry lacks bound archive endpoints")),
        };
        refs::require(
            before.0 == *old && after.0 == *next,
            "resource cache original endpoints",
        )?;
        for (reference, value) in [&before, &after] {
            let actual = refs::ObjectBatch::default().put(
                reference.project,
                refs::Role::ResourceArchive,
                value.as_ref(),
                b,
            )?;
            refs::require(actual == *reference, "resource cache typed identity")?;
        }
        b.work(1024)?;
        b.stage(1024)?;
        b.resident(1024)?;
        self.resource_archives = Some(Arc::new((before, after)));
        Ok(self)
    }
    pub(crate) fn resource_archive(
        &self,
        reference: &crate::reference_format::ObjectRef,
    ) -> Option<&Arc<crate::reference_format::ResourceArchive>> {
        let pair = self.resource_archives.as_ref()?;
        if pair.0.0 == *reference {
            Some(&pair.0.1)
        } else if pair.1.0 == *reference {
            Some(&pair.1.1)
        } else {
            None
        }
    }

    pub(crate) fn with_resource_folders(
        mut self,
        before: (
            crate::reference_format::ObjectRef,
            Arc<crate::reference_format::Folders>,
        ),
        after: (
            crate::reference_format::ObjectRef,
            Arc<crate::reference_format::Folders>,
        ),
        b: &mut crate::reference_format::Budget,
    ) -> Result<Self, crate::ProjectCommandError> {
        use crate::reference_format as refs;
        let effect = &self
            .reference_entry
            .as_ref()
            .ok_or_else(|| refs::invalid("resource cache requires bound Entry"))?
            .effect;
        let (old, next) = match effect {
            refs::Effect::SavedSelection {
                folders: Some(edge),
                ..
            } => (&edge.before, &edge.after),
            refs::Effect::ResourceTopology { before, after, .. } => {
                (&before.folders, &after.folders)
            }
            refs::Effect::AssetPaths {
                before_folders,
                after_folders,
                ..
            } => (before_folders, after_folders),
            _ => return Err(refs::invalid("Entry lacks bound folders endpoints")),
        };
        refs::require(
            before.0 == *old && after.0 == *next,
            "resource cache original endpoints",
        )?;
        for (reference, value) in [&before, &after] {
            let actual = refs::ObjectBatch::default().put(
                reference.project,
                refs::Role::Folders,
                value.as_ref(),
                b,
            )?;
            refs::require(actual == *reference, "resource cache typed identity")?;
        }
        b.work(1024)?;
        b.stage(1024)?;
        b.resident(1024)?;
        self.resource_folders = Some(Arc::new((before, after)));
        Ok(self)
    }
    pub(crate) fn resource_folders(
        &self,
        reference: &crate::reference_format::ObjectRef,
    ) -> Option<&Arc<crate::reference_format::Folders>> {
        let pair = self.resource_folders.as_ref()?;
        if pair.0.0 == *reference {
            Some(&pair.0.1)
        } else if pair.1.0 == *reference {
            Some(&pair.1.1)
        } else {
            None
        }
    }

    pub(crate) fn with_resource_settings(
        mut self,
        before: (crate::reference_format::ObjectRef, Arc<db::ProjectSettings>),
        after: (crate::reference_format::ObjectRef, Arc<db::ProjectSettings>),
        b: &mut crate::reference_format::Budget,
    ) -> Result<Self, crate::ProjectCommandError> {
        use crate::reference_format as refs;
        let effect = &self
            .reference_entry
            .as_ref()
            .ok_or_else(|| refs::invalid("settings cache requires bound Entry"))?
            .effect;
        let (old, next) = match effect {
            refs::Effect::SavedSelection {
                settings: Some(edge),
                ..
            } => (&edge.before, &edge.after),
            refs::Effect::ResourceTopology { before, after, .. } => {
                (&before.settings, &after.settings)
            }
            refs::Effect::Settings { before, after, .. } => (before, after),
            _ => return Err(refs::invalid("Entry lacks settings endpoints")),
        };
        refs::require(
            before.0 == *old && after.0 == *next,
            "settings cache source",
        )?;
        for (reference, value) in [&before, &after] {
            let actual = refs::ObjectBatch::default().put(
                reference.project,
                refs::Role::Settings,
                value.as_ref(),
                b,
            )?;
            refs::require(actual == *reference, "settings cache typed identity")?;
        }
        b.work(1024)?;
        b.stage(1024)?;
        b.resident(1024)?;
        self.resource_settings = Some(Arc::new((before, after)));
        Ok(self)
    }
    pub(crate) fn resource_settings(
        &self,
        reference: &crate::reference_format::ObjectRef,
    ) -> Option<&Arc<db::ProjectSettings>> {
        let pair = self.resource_settings.as_ref()?;
        if pair.0.0 == *reference {
            Some(&pair.0.1)
        } else if pair.1.0 == *reference {
            Some(&pair.1.1)
        } else {
            None
        }
    }

    pub(crate) fn from_reference_selection(
        id: ChangeSetId,
        label: &str,
        owners: Vec<AssetId>,
        forward: Vec<ProjectChange>,
        reverse: Vec<ProjectChange>,
        requirements: Vec<crate::AuthorizationRequirement>,
    ) -> Self {
        Self::constructed(ProjectChangeSetData {
            id,
            label: label.into(),
            merge_key: None,
            affected_assets: owners.clone(),
            dependency_impact: ProjectDependencyImpact {
                affected_assets: owners,
                blocking_dependents: Vec::new(),
            },
            operations: ChangeSet::new(id, label),
            forward_changes: Arc::new(forward),
            reverse_changes: Arc::new(reverse),
            capability: "project.domain.commit".into(),
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            forward_requirements: requirements.clone(),
            reverse_requirements: requirements,
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
            verified_domain_noop: false,
        })
    }
    pub(crate) fn shares_exact_reference_payload(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
            && self
                .reference_entry
                .as_ref()
                .zip(other.reference_entry.as_ref())
                .is_some_and(|(old, new)| Arc::ptr_eq(old, new))
    }

    pub(crate) fn reference_entry(&self) -> Option<&Arc<crate::reference_format::StoredEntry>> {
        self.reference_entry.as_ref()
    }
    pub(crate) fn with_reference_entry(
        mut self,
        entry: crate::reference_format::StoredEntry,
    ) -> Self {
        self.reference_entry = Some(Arc::new(entry));
        self
    }
    pub(crate) fn entry_origin(&self) -> &crate::entry_origin::EntryOrigin {
        &self.origin
    }
    pub(crate) fn with_fresh_entry_producer(
        mut self,
        producer: Arc<crate::entry_origin::EntryProducer>,
    ) -> Result<Self, crate::ProjectCommandError> {
        if self.origin
            != crate::entry_origin::EntryOrigin::Unproven(
                crate::entry_origin::UnprovenReason::Constructed,
            )
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "fresh producer cannot overwrite bound, merged or recovered origin",
            ));
        }
        self.origin = crate::entry_origin::EntryOrigin::Single(producer);
        Ok(self)
    }
    /// Sole production caller is in-process tail_change, rebuilding a record
    /// from its exact source entry. Equal logical ID is only a sanity check,
    /// never sufficient provenance for an ordinary legacy reader/import.
    pub(crate) fn with_contextual_origin_from(
        mut self,
        source: &Self,
    ) -> Result<Self, crate::ProjectCommandError> {
        if self.id != source.id
            || self.origin
                != crate::entry_origin::EntryOrigin::Unproven(
                    crate::entry_origin::UnprovenReason::RecoveryRecord,
                )
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "contextual origin requires same in-process recovery source",
            ));
        }
        self.origin = source.origin.clone();
        Ok(self)
    }
    #[cfg(test)]
    pub(crate) fn shares_payload_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
    }
    /// 仅数据别名。调用方必须已完成独立N验证和完整Entry/request/双DiffRef匹配；
    /// 此方法不复用权限/operations/root，也不发行任何验证信用。
    pub(crate) fn share_domain_diff_payloads(&mut self, prior: &Self) -> bool {
        let Some(data) = Arc::get_mut(&mut self.data) else {
            return false;
        };
        let domain = |changes: &[ProjectChange]| {
            !changes.is_empty()
                && changes.iter().all(|change| {
                    matches!(
                        change,
                        ProjectChange::Semantic { .. } | ProjectChange::WorkingCopyChanged { .. }
                    )
                })
        };
        if data.id != prior.id
            || !domain(data.forward_changes.as_slice())
            || !domain(data.reverse_changes.as_slice())
            || data.forward_changes.as_slice() != prior.forward_changes()
            || data.reverse_changes.as_slice() != prior.reverse_changes()
        {
            return false;
        }
        data.forward_changes = prior.forward_changes.clone();
        data.reverse_changes = prior.reverse_changes.clone();
        true
    }
    #[cfg(test)]
    pub(crate) fn shares_domain_diff_payloads_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.forward_changes, &other.forward_changes)
            && Arc::ptr_eq(&self.reverse_changes, &other.reverse_changes)
    }
    /// Rebase save-only metadata while preserving the original command identity,
    /// payloads, mappings and permission requirements. No author effect is replayed.
    pub(crate) fn rebase_publication_metadata(
        &self,
        author: &ProjectResourceState,
        published: &ProjectResourceState,
    ) -> Self {
        let mut next = self.clone();
        let mut operations = ChangeSet::new(self.id, self.label.clone());
        if let Some(key) = &self.merge_key {
            operations = operations.with_merge_key(key.clone());
        }
        let mut dirty_before = BTreeMap::new();
        let mut dirty_after = BTreeMap::new();
        // A cold domain edit captures the exact original body before its final
        // replacement. After publication, Undo must keep that body resident:
        // absence would instead fall back to the newly saved edited version.
        let initial_bodies: BTreeMap<_, _> = self
            .operations()
            .windows(2)
            .filter_map(|pair| match (&pair[0], &pair[1]) {
                (
                    ProjectResourceOperation::SetWorkingCopy {
                        asset,
                        before: None,
                        after: Some(initial),
                    },
                    ProjectResourceOperation::SetWorkingCopy {
                        asset: next_asset,
                        before: Some(before),
                        ..
                    },
                ) if asset == next_asset && initial == before => Some((*asset, initial.clone())),
                _ => None,
            })
            .collect();
        let saved_copy = |asset: &AssetId| {
            let old = author.working_copies.get(asset)?;
            let saved = published.working_copies.get(asset)?;
            (old.dirty
                && !saved.dirty
                && old.domain == saved.domain
                && old.revision == saved.revision)
                .then_some(saved)
        };
        for mut operation in self.operations().iter().cloned() {
            match &mut operation {
                ProjectResourceOperation::SetWorkingCopy {
                    asset,
                    before,
                    after,
                } => {
                    if let Some(saved) = saved_copy(asset) {
                        if before.is_none()
                            && let Some(initial) = initial_bodies.get(asset)
                        {
                            *before = Some(initial.clone());
                        }
                        for copy in before.iter_mut().chain(after.iter_mut()) {
                            if copy.domain == saved.domain {
                                copy.dirty = copy.revision != saved.revision;
                                if !copy.dirty {
                                    copy.bytes = saved.bytes.clone();
                                }
                            }
                        }
                        dirty_before.insert(*asset, before.as_ref().is_some_and(|copy| copy.dirty));
                        dirty_after.insert(*asset, after.as_ref().is_some_and(|copy| copy.dirty));
                    }
                }
                ProjectResourceOperation::ApplyDomainDelta {
                    asset,
                    before,
                    after,
                    reversed,
                    ..
                } => {
                    if let Some(saved) = saved_copy(asset) {
                        for copy in [&mut *before, &mut *after] {
                            if copy.domain == saved.domain {
                                copy.dirty = copy.revision != saved.revision;
                            }
                        }
                        dirty_before
                            .insert(*asset, if *reversed { after.dirty } else { before.dirty });
                        dirty_after
                            .insert(*asset, if *reversed { before.dirty } else { after.dirty });
                    }
                }
                ProjectResourceOperation::SetAsset { id, before, after }
                | ProjectResourceOperation::SetRetiredAsset { id, before, after } => {
                    if let (Some(old), Some(saved)) = (
                        author.catalog.assets.get(id),
                        published.catalog.assets.get(id),
                    ) {
                        for record in before.iter_mut().chain(after.iter_mut()) {
                            if record.current_revision == old.current_revision {
                                record.current_revision = saved.current_revision;
                            }
                            if record.updated_at == old.updated_at {
                                record.updated_at = saved.updated_at;
                            }
                        }
                    }
                }
                ProjectResourceOperation::SetCatalogUpdatedAt { before, after } => {
                    for value in [&mut *before, &mut *after] {
                        if *value == author.catalog.updated_at {
                            *value = published.catalog.updated_at;
                        }
                    }
                }
                _ => {}
            }
            operations.push(operation);
        }
        next.operations = operations;
        let next_data = Arc::make_mut(&mut next.data);
        for (changes, flags) in [
            (&mut next_data.forward_changes, &dirty_after),
            (&mut next_data.reverse_changes, &dirty_before),
        ] {
            let changed = changes.iter().any(|change| match change {
                ProjectChange::WorkingCopyChanged { asset, dirty } => {
                    flags.get(asset).is_some_and(|value| value != dirty)
                }
                ProjectChange::AssetRevisionChanged {
                    asset,
                    before,
                    after,
                } => author
                    .catalog
                    .assets
                    .get(asset)
                    .zip(published.catalog.assets.get(asset))
                    .is_some_and(|(old, saved)| {
                        (*before == old.current_revision && *before != saved.current_revision)
                            || (*after == old.current_revision && *after != saved.current_revision)
                    }),
                _ => false,
            });
            if !changed {
                continue;
            }
            for change in Arc::make_mut(changes) {
                match change {
                    ProjectChange::WorkingCopyChanged { asset, dirty } => {
                        if let Some(value) = flags.get(asset) {
                            *dirty = *value;
                        }
                    }
                    ProjectChange::AssetRevisionChanged {
                        asset,
                        before,
                        after,
                    } => {
                        if let (Some(old), Some(saved)) = (
                            author.catalog.assets.get(asset),
                            published.catalog.assets.get(asset),
                        ) {
                            if *before == old.current_revision {
                                *before = saved.current_revision;
                            }
                            if *after == old.current_revision {
                                *after = saved.current_revision;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        next
    }

    /// O(1) owning capture of the formal recovery projection, not full ChangeSetData.
    pub(crate) fn freeze_recovery_projection(
        &self,
    ) -> crate::recovery_record_transport::FrozenRecoveryProjectionV1 {
        crate::recovery_record_transport::FrozenRecoveryProjectionV1::new(self.clone())
    }
    pub(crate) fn recovery_projection_parts(
        &self,
    ) -> crate::recovery_record_transport::RecoveryProjectionPartsV1<'_> {
        crate::recovery_record_transport::RecoveryProjectionPartsV1 {
            id: self.id,
            label: &self.label,
            merge_key: self.merge_key.as_deref(),
            affected: &self.affected_assets,
            operations: self.operations(),
            forward: &self.forward_changes,
            reverse: &self.reverse_changes,
            capability: &self.capability,
            forward_requirements: &self.forward_requirements,
            reverse_requirements: &self.reverse_requirements,
            staged: self.staged_objects.as_ref(),
            new_objects: self.new_objects.as_ref(),
            relation: &self.relation_evidence.objects,
        }
    }

    pub(crate) fn recovery_record(&self) -> crate::session_recovery::RecoveryHistoryRecord {
        let mut objects = self.staged_objects.as_ref().clone();
        objects.extend(
            self.new_objects
                .iter()
                .map(|(id, bytes)| (*id, bytes.len() as u64)),
        );
        objects.extend(
            self.relation_evidence
                .objects
                .iter()
                .map(|(id, len)| (*id, *len)),
        );
        crate::session_recovery::RecoveryHistoryRecord {
            id: self.id,
            label: self.label.clone(),
            merge_key: self.merge_key.clone(),
            affected_assets: self.affected_assets.clone(),
            operations: self.operations().to_vec(),
            forward_changes: self.forward_changes().to_vec(),
            reverse_changes: self.reverse_changes().to_vec(),
            capability: self.capability.clone(),
            forward_requirements: self.forward_requirements.clone(),
            reverse_requirements: self.reverse_requirements.clone(),
            objects,
        }
    }

    pub(crate) fn from_recovery_record(
        catalog: &db::ResourceCatalog,
        record: crate::session_recovery::RecoveryHistoryRecord,
    ) -> Self {
        let mut operations = ChangeSet::new(record.id, record.label.clone());
        if let Some(key) = &record.merge_key {
            operations = operations.with_merge_key(key.clone());
        }
        for operation in record.operations {
            operations.push(operation);
        }
        let mut forward_requirements = crate::authorization::requirements(
            catalog,
            operations.operations(),
            &record.capability,
            false,
        );
        forward_requirements.extend(record.forward_requirements);
        forward_requirements.sort();
        forward_requirements.dedup();
        let mut reverse_requirements = crate::authorization::requirements(
            catalog,
            operations.operations(),
            &record.capability,
            true,
        );
        reverse_requirements.extend(record.reverse_requirements);
        reverse_requirements.sort();
        reverse_requirements.dedup();
        let relation_evidence = crate::domain_relations::ProjectRelationEvidence {
            objects: record.objects.clone(),
            ..Default::default()
        };
        Self::recovered(ProjectChangeSetData {
            id: record.id,
            label: record.label,
            merge_key: record.merge_key,
            dependency_impact: ProjectDependencyImpact {
                affected_assets: record.affected_assets.clone(),
                blocking_dependents: Vec::new(),
            },
            affected_assets: record.affected_assets,
            operations,
            forward_changes: Arc::new(record.forward_changes),
            reverse_changes: Arc::new(record.reverse_changes),
            capability: record.capability,
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            forward_requirements,
            reverse_requirements,
            external_inputs: None,
            relation_evidence,
            semantic_mapping: Vec::new(),
            verified_domain_noop: false,
        })
    }
    /// Move a freshly prepared delta directly into its operation. Cold replay
    /// instead supplies its independently decoded and authenticated value.
    pub(crate) fn from_prepared_domain_delta(
        id: ChangeSetId,
        label: &str,
        catalog: &db::ResourceCatalog,
        asset: AssetId,
        schema: &str,
        before: crate::session_recovery::RecoveryCopyMeta,
        after: crate::session_recovery::RecoveryCopyMeta,
        mut applied: crate::ProjectDomainDeltaResult,
    ) -> Self {
        let operation = ProjectResourceOperation::ApplyDomainDelta {
            asset,
            schema: schema.into(),
            before,
            after,
            delta: applied.delta.take(),
            reversed: false,
        };
        Self::from_domain_delta(id, label, catalog, operation, asset, applied)
    }
    pub(crate) fn from_domain_delta(
        id: ChangeSetId,
        label: &str,
        catalog: &db::ResourceCatalog,
        operation: ProjectResourceOperation,
        asset: AssetId,
        applied: crate::ProjectDomainDeltaResult,
    ) -> Self {
        let ProjectResourceOperation::ApplyDomainDelta { before, after, .. } = &operation else {
            unreachable!("domain delta constructor requires a delta")
        };
        let changes = |diff, old, new, dirty| {
            vec![
                ProjectChange::Semantic {
                    asset,
                    diff,
                    before_author_revision: Some(old),
                    after_author_revision: Some(new),
                },
                ProjectChange::WorkingCopyChanged { asset, dirty },
            ]
        };
        let forward_changes = changes(applied.diff, before.revision, after.revision, after.dirty);
        let reverse_changes = changes(
            applied.reverse_diff,
            after.revision,
            before.revision,
            before.dirty,
        );
        let operations = ChangeSet::from_operation(id, label, operation);
        let capability = "project.domain.edit";
        Self::constructed(ProjectChangeSetData {
            id,
            label: label.into(),
            merge_key: None,
            affected_assets: vec![asset],
            dependency_impact: ProjectDependencyImpact {
                affected_assets: vec![asset],
                blocking_dependents: Vec::new(),
            },
            forward_requirements: crate::authorization::requirements(
                catalog,
                operations.operations(),
                capability,
                false,
            ),
            reverse_requirements: crate::authorization::requirements(
                catalog,
                operations.operations(),
                capability,
                true,
            ),
            operations,
            forward_changes: Arc::new(forward_changes),
            reverse_changes: Arc::new(reverse_changes),
            capability: capability.into(),
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
            verified_domain_noop: false,
        })
    }

    /// Internal review material for an authorized, domain-proven no-op. It has
    /// no reversible operations and must never be installed into history.
    pub(crate) fn from_verified_domain_noop(
        id: ChangeSetId,
        label: &str,
        catalog: &db::ResourceCatalog,
        asset: AssetId,
    ) -> Self {
        let required =
            crate::AuthorizationRequirement::asset(catalog, "project.domain.edit", asset);
        Self::constructed(ProjectChangeSetData {
            id,
            label: label.into(),
            merge_key: None,
            affected_assets: vec![asset],
            dependency_impact: ProjectDependencyImpact {
                affected_assets: vec![asset],
                blocking_dependents: Vec::new(),
            },
            operations: ChangeSet::new(id, label),
            forward_changes: Arc::new(Vec::new()),
            reverse_changes: Arc::new(Vec::new()),
            capability: "project.domain.edit".into(),
            forward_requirements: vec![required.clone()],
            reverse_requirements: vec![required],
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
            verified_domain_noop: true,
        })
    }

    pub(crate) fn is_verified_domain_noop(&self) -> bool {
        self.verified_domain_noop
            && self.operations().is_empty()
            && self.forward_changes.is_empty()
            && self.reverse_changes.is_empty()
    }

    pub(crate) fn is_domain_delta(&self) -> bool {
        matches!(
            self.operations(),
            [ProjectResourceOperation::ApplyDomainDelta { .. }]
        )
    }
    /// Builds the common single-domain-edit operation set without cloning the complete
    /// ProjectResourceState or scanning every catalog collection. Dependency replacement is
    /// optional because a scalar edit with no domain reads leaves the catalog topology intact.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_domain_edit(
        id: ChangeSetId,
        label: impl Into<String>,
        merge_key: Option<String>,
        catalog: &db::ResourceCatalog,
        asset: AssetId,
        before_copy: Option<ProjectWorkingCopy>,
        initial_copy: ProjectWorkingCopy,
        after_copy: ProjectWorkingCopy,
        dependencies: Option<(Vec<db::DependencyEdge>, Vec<db::DependencyEdge>)>,
        forward_changes: Vec<ProjectChange>,
        reverse_changes: Vec<ProjectChange>,
        capability: impl Into<String>,
        dependency_impact: ProjectDependencyImpact,
    ) -> Self {
        let label = label.into();
        let mut operations = ChangeSet::new(id, label.clone());
        if let Some(merge_key) = &merge_key {
            operations = operations.with_merge_key(merge_key.clone());
        }
        let before_copy = if before_copy.is_none() {
            // Both operations belong to one atomic command and one history
            // entry. Keep exact cold input as reversible publication evidence.
            operations.push(ProjectResourceOperation::SetWorkingCopy {
                asset,
                before: None,
                after: Some(Box::new(initial_copy.clone())),
            });
            Some(initial_copy)
        } else {
            before_copy
        };
        operations.push(ProjectResourceOperation::SetWorkingCopy {
            asset,
            before: before_copy.map(Box::new),
            after: Some(Box::new(after_copy)),
        });
        if let Some((before, after)) = dependencies
            && before != after
        {
            operations.push(ProjectResourceOperation::SetDependencies { before, after });
        }
        let capability = capability.into();
        let forward_requirements = crate::authorization::requirements(
            catalog,
            operations.operations(),
            &capability,
            false,
        );
        let reverse_requirements =
            crate::authorization::requirements(catalog, operations.operations(), &capability, true);
        let affected_assets = dependency_impact.affected_assets.clone();
        Self::constructed(ProjectChangeSetData {
            id,
            label,
            merge_key,
            affected_assets,
            dependency_impact,
            operations,
            forward_changes: Arc::new(forward_changes),
            reverse_changes: Arc::new(reverse_changes),
            capability,
            forward_requirements,
            reverse_requirements,
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
            verified_domain_noop: false,
        })
    }

    pub(crate) fn with_resource_topology_operation(
        mut self,
        catalog: &db::ResourceCatalog,
        operation: ProjectResourceOperation,
    ) -> Result<Self, crate::ProjectCommandError> {
        let mut operations = ChangeSet::new(self.id, self.label.clone());
        operations.push(operation);
        self.operations = operations;
        let forward = crate::authorization::requirements(
            catalog,
            self.operations(),
            self.capability(),
            false,
        );
        let reverse =
            crate::authorization::requirements(catalog, self.operations(), self.capability(), true);
        self.forward_requirements.extend(forward);
        self.reverse_requirements.extend(reverse);
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
        Ok(self)
    }

    pub(crate) fn rebuild_resource_proposal(
        mut self,
        before: &ProjectResourceState,
        after: &ProjectResourceState,
        forward: Vec<ProjectChange>,
        reverse: Vec<ProjectChange>,
    ) -> Result<Self, crate::ProjectCommandError> {
        let fresh = Self::from_states(
            self.id,
            self.label.clone(),
            self.merge_key.clone(),
            before,
            after,
            forward,
            reverse,
            self.capability.clone(),
            self.dependency_impact.clone(),
        );
        self.operations = fresh.operations.clone();
        self.forward_changes = fresh.forward_changes.clone();
        self.reverse_changes = fresh.reverse_changes.clone();
        self.forward_requirements
            .extend(fresh.forward_requirements.iter().cloned());
        self.reverse_requirements
            .extend(fresh.reverse_requirements.iter().cloned());
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
        Ok(self)
    }

    pub(crate) fn narrow_resource_paths(
        mut self,
        catalog: &db::ResourceCatalog,
        roots: &[(db::AssetPath, db::AssetPath)],
    ) -> Result<Self, crate::ProjectCommandError> {
        use crate::reference_format as refs;
        let mut result = ChangeSet::new(self.id, self.label.clone());
        for operation in self.operations() {
            match operation {
                ProjectResourceOperation::SetFolder { .. } => result.push(operation.clone()),
                ProjectResourceOperation::SetAsset {
                    id,
                    before: Some(old),
                    after: Some(new),
                } => {
                    let mut expected = (**old).clone();
                    expected.path = new.path.clone();
                    expected.display_name = new.display_name.clone();
                    refs::require(expected == **new, "path proposal changed non-path fields")?;
                    if let Some((before_root, after_root)) = roots.iter().find(|(before, _)| {
                        old.path
                            .as_str()
                            .strip_prefix(before.as_str())
                            .is_some_and(|s| s.starts_with('/'))
                    }) {
                        refs::require(
                            old.display_name == new.display_name,
                            "folder rewrite renamed asset leaf",
                        )?;
                        let suffix = old
                            .path
                            .as_str()
                            .strip_prefix(before_root.as_str())
                            .ok_or_else(|| refs::invalid("folder path source"))?;
                        refs::require(
                            new.path.as_str().strip_prefix(after_root.as_str()) == Some(suffix),
                            "folder path target suffix",
                        )?;
                        result.push(ProjectResourceOperation::SetFolderAssetPath {
                            id: *id,
                            before_root: before_root.clone(),
                            after_root: after_root.clone(),
                            before_path: old.path.clone(),
                            after_path: new.path.clone(),
                        });
                    } else {
                        refs::require(
                            roots.is_empty(),
                            "asset path not owned by original Folder root",
                        )?;
                        result.push(ProjectResourceOperation::SetAssetPath {
                            id: *id,
                            before_path: old.path.clone(),
                            after_path: new.path.clone(),
                            before_display_name: old.display_name.clone(),
                            after_display_name: new.display_name.clone(),
                        });
                    }
                }
                _ => return Err(refs::invalid("path proposal changed non-path state")),
            }
        }
        self.operations = result;
        let forward = crate::authorization::requirements(
            catalog,
            self.operations(),
            self.capability(),
            false,
        );
        let reverse =
            crate::authorization::requirements(catalog, self.operations(), self.capability(), true);
        self.forward_requirements.extend(forward);
        self.reverse_requirements.extend(reverse);
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
        Ok(self)
    }

    /// 仅reference资产路径producer使用；不把全Record放进可逆历史覆盖后续发布pin。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_asset_path_states(
        id: ChangeSetId,
        label: &str,
        before: &ProjectResourceState,
        after: &ProjectResourceState,
        forward: Vec<ProjectChange>,
        reverse: Vec<ProjectChange>,
        capability: &str,
    ) -> Result<Self, crate::ProjectCommandError> {
        let mut change = Self::from_states(
            id,
            label,
            None,
            before,
            after,
            forward,
            reverse,
            capability,
            ProjectDependencyImpact::default(),
        );
        let mut operations = ChangeSet::new(id, label);
        for operation in change.operations.operations() {
            let ProjectResourceOperation::SetAsset {
                id,
                before: Some(old),
                after: Some(new),
            } = operation
            else {
                return Err(crate::reference_format::invalid(
                    "asset path candidate changed non-path state",
                ));
            };
            let mut expected = (**old).clone();
            expected.path.clone_from(&new.path);
            expected.display_name.clone_from(&new.display_name);
            if expected != **new {
                return Err(crate::reference_format::invalid(
                    "asset path candidate changed static/publication fields",
                ));
            }
            operations.push(ProjectResourceOperation::SetAssetPath {
                id: *id,
                before_path: old.path.clone(),
                after_path: new.path.clone(),
                before_display_name: old.display_name.clone(),
                after_display_name: new.display_name.clone(),
            });
        }
        change.affected_assets = operations
            .operations()
            .iter()
            .filter_map(|op| {
                if let ProjectResourceOperation::SetAssetPath { id, .. } = op {
                    Some(*id)
                } else {
                    None
                }
            })
            .collect();
        let affected_assets = change.affected_assets.clone();
        change.dependency_impact.affected_assets = affected_assets;
        change.operations = operations;
        // 以最终窄操作重建双向要求；原from_states的SetAsset要求不含路径审阅读取。
        change.forward_requirements = crate::authorization::requirements(
            &before.catalog,
            change.operations(),
            capability,
            false,
        );
        change.reverse_requirements = crate::authorization::requirements(
            &after.catalog,
            change.operations(),
            capability,
            true,
        );
        Ok(change)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_states(
        id: ChangeSetId,
        label: impl Into<String>,
        merge_key: Option<String>,
        before: &ProjectResourceState,
        after: &ProjectResourceState,
        forward_changes: Vec<ProjectChange>,
        reverse_changes: Vec<ProjectChange>,
        capability: impl Into<String>,
        dependency_impact: ProjectDependencyImpact,
    ) -> Self {
        let label = label.into();
        let mut operations = ChangeSet::new(id, label.clone());
        if let Some(merge_key) = &merge_key {
            operations = operations.with_merge_key(merge_key.clone());
        }

        let folder_paths = before
            .folders
            .union(&after.folders)
            .cloned()
            .collect::<Vec<_>>();
        if before.catalog.project_name != after.catalog.project_name
            || before.catalog.project_metadata != after.catalog.project_metadata
        {
            operations.push(ProjectResourceOperation::SetProjectMetadata {
                before_name: before.catalog.project_name.clone(),
                after_name: after.catalog.project_name.clone(),
                before: before.catalog.project_metadata.clone(),
                after: after.catalog.project_metadata.clone(),
            });
        }
        for id in before
            .catalog
            .checkpoints
            .keys()
            .chain(after.catalog.checkpoints.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            let old = before.catalog.checkpoints.get(&id);
            let new = after.catalog.checkpoints.get(&id);
            if old != new {
                operations.push(ProjectResourceOperation::SetCheckpoint {
                    id,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }
        for path in folder_paths {
            let before_present = before.folders.contains(&path);
            let after_present = after.folders.contains(&path);
            if before_present != after_present {
                operations.push(ProjectResourceOperation::SetFolder {
                    path,
                    before: before_present,
                    after: after_present,
                });
            }
        }

        let asset_ids = before
            .catalog
            .assets
            .keys()
            .chain(after.catalog.assets.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        for id in asset_ids {
            let old = before.catalog.assets.get(&id);
            let new = after.catalog.assets.get(&id);
            if old != new {
                operations.push(ProjectResourceOperation::SetAsset {
                    id,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }

        for id in before
            .catalog
            .retired_assets
            .keys()
            .chain(after.catalog.retired_assets.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            let old = before.catalog.retired_assets.get(&id);
            let new = after.catalog.retired_assets.get(&id);
            if old != new {
                operations.push(ProjectResourceOperation::SetRetiredAsset {
                    id,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }
        if before.catalog.dependencies != after.catalog.dependencies {
            operations.push(ProjectResourceOperation::SetDependencies {
                before: before.catalog.dependencies.clone(),
                after: after.catalog.dependencies.clone(),
            });
        }

        let tombstone_targets = before
            .tombstones
            .iter()
            .chain(&after.tombstones)
            .map(|tombstone| tombstone.target.clone())
            .collect::<BTreeSet<_>>();
        for target in tombstone_targets {
            let old = before.tombstone(&target);
            let new = after.tombstone(&target);
            if old != new {
                operations.push(ProjectResourceOperation::SetTombstone {
                    target,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }

        let roles = before
            .entrypoints
            .keys()
            .chain(after.entrypoints.keys())
            .cloned()
            .collect::<BTreeSet<_>>();
        for role in roles {
            let old = before.entrypoints.get(&role).copied();
            let new = after.entrypoints.get(&role).copied();
            if old != new {
                operations.push(ProjectResourceOperation::SetEntrypoint {
                    role,
                    before: old,
                    after: new,
                });
            }
        }

        if before.catalog.updated_at != after.catalog.updated_at {
            operations.push(ProjectResourceOperation::SetCatalogUpdatedAt {
                before: before.catalog.updated_at,
                after: after.catalog.updated_at,
            });
        }

        let working_copy_assets = before
            .working_copies
            .keys()
            .chain(after.working_copies.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        for asset in working_copy_assets {
            let old = before.working_copies.get(&asset);
            let new = after.working_copies.get(&asset);
            if old != new {
                operations.push(ProjectResourceOperation::SetWorkingCopy {
                    asset,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }

        let revision_ids = before
            .catalog
            .revisions
            .keys()
            .chain(after.catalog.revisions.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        for id in revision_ids {
            let old = before.catalog.revisions.get(&id);
            let new = after.catalog.revisions.get(&id);
            if old != new {
                operations.push(ProjectResourceOperation::SetRevisionRecord {
                    id,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }

        let capability: String = capability.into();
        let forward_requirements = crate::authorization::requirements(
            &before.catalog,
            operations.operations(),
            &capability,
            false,
        );
        let reverse_requirements = crate::authorization::requirements(
            &after.catalog,
            operations.operations(),
            &capability,
            true,
        );
        let affected_assets = dependency_impact.affected_assets.clone();
        Self::constructed(ProjectChangeSetData {
            id,
            label,
            merge_key,
            affected_assets,
            dependency_impact,
            operations,
            forward_changes: Arc::new(forward_changes),
            reverse_changes: Arc::new(reverse_changes),
            capability,
            forward_requirements,
            reverse_requirements,
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
            verified_domain_noop: false,
        })
    }

    pub fn authorization_requirements(&self, reverse: bool) -> &[crate::AuthorizationRequirement] {
        if reverse {
            &self.reverse_requirements
        } else {
            &self.forward_requirements
        }
    }
    pub(crate) fn requirements_for_history(
        &self,
        catalog: &db::ResourceCatalog,
        reverse: bool,
    ) -> Vec<crate::AuthorizationRequirement> {
        let capability = if !reverse
            && matches!(
                self.capability.as_str(),
                "project.resource.create"
                    | "project.resource.import"
                    | "project.resource.duplicate"
            ) {
            "project.resource.restore"
        } else {
            &self.capability
        };
        let mut requirements = crate::authorization::requirements(
            catalog,
            self.operations.operations(),
            capability,
            reverse,
        );
        requirements.extend(self.settings_read_requirements(catalog));
        requirements.extend(crate::authorization::history_minimum_requirements(
            catalog,
            self.operations(),
            reverse,
        ));
        requirements.extend(
            if reverse {
                self.reverse_requirements.iter()
            } else {
                self.forward_requirements.iter()
            }
            .filter(|requirement| {
                requirement.capability.as_str() == "asset.view"
                    || requirement.capability.as_str() == "project.view"
                    || self.reference_entry.as_ref().is_some_and(|e| {
                        matches!(e.effect, crate::reference_format::Effect::AssetPaths { .. })
                    })
            })
            .cloned(),
        );
        requirements.sort();
        requirements.dedup();
        requirements
    }

    fn settings_read_requirements(
        &self,
        catalog: &db::ResourceCatalog,
    ) -> Vec<crate::AuthorizationRequirement> {
        self.forward_changes
            .iter()
            .filter_map(|change| match change {
                ProjectChange::ProjectSettingsChanged { before, after } => {
                    Some((before.main, after.main))
                }
                _ => None,
            })
            .flat_map(|(before, after)| before.into_iter().chain(after))
            .map(|asset| crate::AuthorizationRequirement::asset(catalog, "asset.view", asset))
            .collect()
    }

    pub(crate) fn with_project_view_requirement(mut self, catalog: &db::ResourceCatalog) -> Self {
        let required = crate::AuthorizationRequirement::project(catalog, "project.view");
        self.forward_requirements.push(required.clone());
        self.reverse_requirements.push(required);
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
        self
    }

    /// Settings carry the complete main reference even when only an informational field
    /// changes. Retain that read obligation in prepare/apply and both history directions.
    pub(crate) fn with_settings_read_requirements(mut self, catalog: &db::ResourceCatalog) -> Self {
        let requirements = self.settings_read_requirements(catalog);
        self.forward_requirements
            .extend(requirements.iter().cloned());
        self.reverse_requirements.extend(requirements);
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
        self
    }
    pub(crate) fn with_semantic_mapping(
        mut self,
        mapping: std::collections::BTreeMap<
            cell_semantics::SemanticRef,
            cell_semantics::SemanticRef,
        >,
    ) -> Self {
        self.semantic_mapping = mapping.into_iter().collect();
        self
    }
    pub(crate) fn semantic_mapping(
        &self,
    ) -> &[(cell_semantics::SemanticRef, cell_semantics::SemanticRef)] {
        &self.semantic_mapping
    }

    pub(crate) fn with_source_reads(
        mut self,
        catalog: &db::ResourceCatalog,
        sources: impl IntoIterator<Item = AssetId>,
    ) -> Self {
        self.forward_requirements.extend(
            sources
                .into_iter()
                .map(|asset| crate::AuthorizationRequirement::asset(catalog, "asset.view", asset)),
        );
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self
    }

    pub(crate) fn with_bidirectional_source_reads(
        mut self,
        catalog: &db::ResourceCatalog,
        sources: impl IntoIterator<Item = AssetId>,
    ) -> Self {
        for asset in sources {
            let requirement = crate::AuthorizationRequirement::asset(catalog, "asset.view", asset);
            self.forward_requirements.push(requirement.clone());
            self.reverse_requirements.push(requirement);
        }
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
        self
    }

    pub(crate) fn with_additional_requirements(
        mut self,
        requirements: Vec<crate::AuthorizationRequirement>,
    ) -> Self {
        self.forward_requirements.extend(requirements);
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self
    }

    pub(crate) fn with_new_objects(mut self, objects: BTreeMap<db::BlobId, Vec<u8>>) -> Self {
        self.new_objects = Arc::new(objects);
        self
    }
    pub(crate) fn new_objects(&self) -> Arc<BTreeMap<db::BlobId, Vec<u8>>> {
        self.new_objects.clone()
    }

    pub(crate) fn backup_record(&self) -> serde_json::Value {
        serde_json::json!({"id": self.id, "label": self.label, "merge_key": self.merge_key,
            "operations": self.operations(), "forward": self.forward_changes, "reverse": self.reverse_changes,
            "capability": self.capability, "objects": self.new_objects.keys().collect::<Vec<_>>(),
            "staged_objects": self.staged_objects.as_ref(),
            "relation_objects": self.relation_evidence.objects})
    }

    pub(crate) fn append_operation(&mut self, operation: ProjectResourceOperation) {
        self.operations.push(operation);
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(crate) fn append_review_initial_copy(
        &mut self,
        catalog: &db::ResourceCatalog,
        asset: AssetId,
        copy: ProjectWorkingCopy,
    ) {
        self.operations
            .push(ProjectResourceOperation::SetWorkingCopy {
                asset,
                before: None,
                after: Some(Box::new(copy)),
            });
        Arc::make_mut(&mut self.forward_changes)
            .push(ProjectChange::WorkingCopyChanged { asset, dirty: true });
        Arc::make_mut(&mut self.reverse_changes).insert(
            0,
            ProjectChange::WorkingCopyChanged {
                asset,
                dirty: false,
            },
        );
        let forward =
            crate::authorization::requirements(catalog, self.operations(), &self.capability, false);
        let reverse =
            crate::authorization::requirements(catalog, self.operations(), &self.capability, true);
        self.forward_requirements.extend(forward);
        self.reverse_requirements.extend(reverse);
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
    }

    /// 仅冷重放的原单领域constructor，尚未附加StoredEntry/外部来源的局部包装。
    /// 双Diff的深堆另行穷举；typed delta来自已收费codec输入，Full文档须另核共享Arc。
    pub(crate) fn domain_replay_shell_allocation(&self) -> Option<u64> {
        self.domain_replay_shell_allocation_in(true)
    }
    pub(crate) fn shared_domain_replay_shell_allocation(&self) -> Option<u64> {
        self.domain_replay_shell_allocation_in(false)
    }
    fn domain_replay_shell_allocation_in(&self, include_diff_owners: bool) -> Option<u64> {
        use crate::reference_format::native_allocation::Native;
        use std::mem::size_of;
        let Self {
            data,
            origin,
            reference_entry,
            asset_path_catalogs,
            resource_archives,
            resource_settings,
            resource_folders,
        } = self;
        if reference_entry.is_some()
            || asset_path_catalogs.is_some()
            || resource_archives.is_some()
            || resource_settings.is_some()
            || resource_folders.is_some()
            || !matches!(origin, crate::entry_origin::EntryOrigin::Unproven(_))
        {
            return None;
        }
        let ProjectChangeSetData {
            id: _,
            label,
            merge_key,
            affected_assets,
            dependency_impact,
            operations,
            forward_changes,
            reverse_changes,
            capability,
            new_objects,
            staged_objects,
            forward_requirements,
            reverse_requirements,
            external_inputs,
            relation_evidence,
            semantic_mapping,
            verified_domain_noop: _,
        } = data.as_ref();
        if merge_key.is_some()
            || external_inputs.is_some()
            || !new_objects.is_empty()
            || !staged_objects.is_empty()
            || !relation_evidence.objects.is_empty()
            || !relation_evidence.assets.is_empty()
            || !semantic_mapping.is_empty()
        {
            return None;
        }
        let [operation] = operations.operations() else {
            return None;
        };
        let mut n = Native(
            (size_of::<Self>() as u64)
                .checked_add(size_of::<ProjectChangeSetData>() as u64)?
                .checked_add(2 * size_of::<usize>() as u64)?
                .checked_add(256)?,
        );
        // 保留原单次 push 的保守收费：固定 Rust 1.99 的最小容量为 4 或 1。
        // from_domain_delta 已用单元素 Vec；from_domain_edit 仍走原 push。
        // 两种闭合构造均不超过此上界，减少真实分配不改变原预算准入。
        let slots = if size_of::<ProjectResourceOperation>() <= 1024 {
            4
        } else {
            1
        };
        n.vector::<ProjectResourceOperation>(slots)?;
        n.add((operations.label.capacity() as u64).checked_add(32)?)?;
        n.add((label.capacity() as u64).checked_add(32)?)?;
        n.add((capability.capacity() as u64).checked_add(32)?)?;
        n.vector::<AssetId>(affected_assets.capacity())?;
        let ProjectDependencyImpact {
            affected_assets,
            blocking_dependents,
        } = dependency_impact;
        n.vector::<AssetId>(affected_assets.capacity())?;
        n.vector::<AssetId>(blocking_dependents.capacity())?;
        if include_diff_owners {
            n.vector::<ProjectChange>(forward_changes.capacity())?;
            n.vector::<ProjectChange>(reverse_changes.capacity())?;
            // Vec结构头已由vector计；两个独立Arc owner另有refcounts/对齐/alloc头。
            // 首持M与共享前N临时都实际分配，不能只计共享后的两pointer。
            n.add(
                (2 * std::mem::size_of::<usize>() as u64
                    + std::mem::align_of::<Vec<ProjectChange>>() as u64
                    + 32)
                    .checked_mul(2)?,
            )?;
        }
        for requirements in [forward_requirements, reverse_requirements] {
            n.vector::<crate::AuthorizationRequirement>(requirements.capacity())?;
            for requirement in requirements {
                let crate::AuthorizationRequirement { capability, scope } = requirement;
                n.text(capability.as_str())?;
                // db::asset_scope由有限固定前缀/typed ID做child，最后一步push
                // 的Vec增长不超过2*depth；每段string均为受控clone/format。
                n.vector::<String>(scope.depth().checked_mul(2)?)?;
                for segment in scope.segments() {
                    n.text(segment)?;
                }
            }
        }
        for bytes in [
            size_of::<BTreeMap<db::BlobId, Vec<u8>>>(),
            size_of::<BTreeMap<db::BlobId, u64>>(),
        ] {
            n.add(
                (bytes as u64)
                    .checked_add(2 * size_of::<usize>() as u64)?
                    .checked_add(32)?,
            )?;
        }
        match operation {
            ProjectResourceOperation::ApplyDomainDelta {
                asset: _,
                schema,
                before,
                after,
                delta: _,
                reversed: _,
            } => {
                for value in [schema, &before.domain, &after.domain] {
                    n.add((value.capacity() as u64).checked_add(32)?)?;
                }
            }
            ProjectResourceOperation::SetWorkingCopy {
                asset: _,
                before,
                after,
            } => {
                for copy in [before, after].into_iter().flatten() {
                    n.add((size_of::<ProjectWorkingCopy>() as u64).checked_add(32)?)?;
                    n.add((copy.domain.capacity() as u64).checked_add(32)?)?;
                    // ProjectDocumentBytes仅Clone已有Arc；由调用方验证ptr_eq。
                }
            }
            _ => return None,
        }
        Some(n.0)
    }

    pub fn operations(&self) -> &[ProjectResourceOperation] {
        self.operations.operations()
    }

    pub fn forward_changes(&self) -> &[ProjectChange] {
        self.forward_changes.as_slice()
    }

    pub fn reverse_changes(&self) -> &[ProjectChange] {
        self.reverse_changes.as_slice()
    }

    pub fn capability(&self) -> &str {
        &self.capability
    }

    #[doc(hidden)]
    pub fn inject_failure_after(&mut self, applied_operations: usize) {
        let index = applied_operations.min(self.operations.operations().len());
        let mut rebuilt = ChangeSet::new(self.id, self.label.clone());
        if let Some(merge_key) = &self.merge_key {
            rebuilt = rebuilt.with_merge_key(merge_key.clone());
        }
        for (operation_index, operation) in self.operations.operations().iter().cloned().enumerate()
        {
            if operation_index == index {
                rebuilt.push(ProjectResourceOperation::InjectedFailure {
                    message: format!("after operation {applied_operations}"),
                });
            }
            rebuilt.push(operation);
        }
        if index == self.operations.operations().len() {
            rebuilt.push(ProjectResourceOperation::InjectedFailure {
                message: format!("after operation {applied_operations}"),
            });
        }
        self.operations = rebuilt;
    }
}

impl ReversibleOperation<ProjectResourceState> for ProjectChangeSet {
    type Error = ChangeSetError<ProjectResourceOperationError>;

    fn apply(&mut self, target: &mut ProjectResourceState) -> Result<(), Self::Error> {
        if self.reference_entry.as_ref().is_some_and(|e| {
            matches!(
                e.effect,
                crate::reference_format::Effect::SavedSelection { .. }
            )
        }) {
            return Err(ChangeSetError::Apply {
                error: ProjectResourceOperationError::StateMismatch(
                    "Saved selection requires the source-bound reference interpreter".into(),
                ),
                rollback_error: None,
            });
        }
        self.operations.apply(target)
    }

    fn revert(&mut self, target: &mut ProjectResourceState) -> Result<(), Self::Error> {
        if self.reference_entry.as_ref().is_some_and(|e| {
            matches!(
                e.effect,
                crate::reference_format::Effect::SavedSelection { .. }
            )
        }) {
            return Err(ChangeSetError::Revert {
                error: ProjectResourceOperationError::StateMismatch(
                    "Saved selection requires the source-bound reference interpreter".into(),
                ),
                restore_error: None,
            });
        }
        self.operations.revert(target)
    }

    fn estimated_bytes(&self) -> usize {
        (self.operations.estimated_bytes()
            + self
                .semantic_mapping
                .iter()
                .map(|(before, after)| {
                    before.to_string().len()
                        + after.to_string().len()
                        + std::mem::size_of::<(
                            cell_semantics::SemanticRef,
                            cell_semantics::SemanticRef,
                        )>()
                })
                .sum::<usize>()
            + self
                .forward_changes
                .iter()
                .chain(self.reverse_changes.iter())
                .map(|change| match change {
                    ProjectChange::Semantic { diff, .. } => history_json_len(diff),
                    ProjectChange::AssetDependenciesChanged { before, after, .. } => before
                        .iter()
                        .chain(after)
                        .map(|edge| std::mem::size_of::<db::DependencyEdge>() + edge.role.len())
                        .sum::<usize>(),
                    _ => 0,
                })
                .sum::<usize>()
            + self.new_objects.values().map(Vec::len).sum::<usize>()
            + self.staged_objects.len() * std::mem::size_of::<(db::BlobId, u64)>()
            + self.relation_evidence.objects.len() * std::mem::size_of::<(db::BlobId, u64)>()
            + self.relation_evidence.assets.len() * std::mem::size_of::<AssetId>()
            + self.external_inputs.as_ref().map_or(0, |inputs| {
                inputs
                    .content
                    .values()
                    .flatten()
                    .map(Vec::len)
                    .sum::<usize>()
            })
            + self.affected_assets.len() * std::mem::size_of::<AssetId>()
            + self.capability.len()
            + self
                .forward_requirements
                .iter()
                .chain(&self.reverse_requirements)
                .map(|requirement| {
                    requirement.capability.as_str().len()
                        + requirement.scope.to_string().len()
                        + std::mem::size_of::<crate::AuthorizationRequirement>()
                })
                .sum::<usize>())
        .saturating_add(crate::entry_origin::EntryOrigin::charge())
    }

    fn merge_key(&self) -> Option<&str> {
        self.merge_key.as_deref()
    }

    fn try_merge(&mut self, newer: &Self) -> bool {
        if self.merge_key != newer.merge_key
            || self.merge_key.is_none()
            || self.affected_assets != newer.affected_assets
            || !self.operations.try_merge(&newer.operations)
        {
            return false;
        }
        self.forward_changes.clone_from(&newer.forward_changes);
        self.relation_evidence.clone_from(&newer.relation_evidence);
        self.origin = crate::entry_origin::EntryOrigin::MergedUnproven;
        true
    }
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "domain_diff_sharing_tests.rs"]
mod domain_diff_sharing_tests;

#[cfg(test)]
#[path = "domain_delta_shell_upper_tests.rs"]
mod domain_delta_shell_upper_tests;
