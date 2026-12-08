//! 项目变更集门面：定义 ProjectChangeSet 与上界估算结构，并拆分元数据共享、构造方法与权限执行子模块。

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


mod constructors;
mod metadata_and_sharing;
mod requirements_and_apply;

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "domain_diff_sharing_tests.rs"]
mod domain_diff_sharing_tests;

#[cfg(test)]
#[path = "domain_delta_shell_upper_tests.rs"]
mod domain_delta_shell_upper_tests;
