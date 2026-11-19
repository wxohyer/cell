use super::*;
use db::{AssetId, AssetRevisionId, BlobId, ChangeSetId, ProjectId};
use serde::{Deserialize, Serialize};

pub(crate) const FORMAT: &str = "cell-project-refs";
pub(crate) const VERSION: u32 = 1;
pub(crate) const CONTROL_BYTES: u64 = 1024 * 1024;
pub(crate) const DATA_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const HISTORY_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const HISTORY_COUNT: u64 = 1000;

/// 本阶段保持完整 owner proof 为 canonical 单 leaf；不能独立提高此界。
pub(crate) const MAX_ACTIVE_AUTHORS: usize = 16;
/// 两个各自有界的来源／目标 Saved 或 author-image 集合的最大并集。
pub(crate) const MAX_OWNER_SET_DIFFERENCES: usize = 2 * MAX_ACTIVE_AUTHORS;
pub(crate) const MAX_KNOWN_RESOURCE_IDENTITIES: usize = 2048;
mod image_identity {
    use std::result::Result;
    cell_id::define_id!(pub struct ImageId("authorimage"));
}
pub use image_identity::ImageId;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Role {
    RawBody,
    Catalog,
    Settings,
    Folders,
    ResourceArchive,
    PublishedCommit,
    Image,
    IndexNode,
    AuthorOwner,
    SavedOwner,
    HistoryEntry,
    Effect,
    Delta,
    Diff,
    Request,
    ImportProof,
    HistoryNode,
    HistoryRoot,
    TerminalResult,
    StateRoot,
    WalFrame,
    Checkpoint,
    PublicationPlan,
}
impl Role {
    pub(crate) fn cap(self) -> u64 {
        match self {
            Self::RawBody => 512 * 1024 * 1024,
            // Domain description remains <=16 KiB UTF-8. JSON escaping and
            // fixed settings/envelope fields have their own bounded allowance.
            Self::Settings => 256 * 1024,
            Self::Folders | Self::ResourceArchive => crate::PROJECT_FOLDERS_OBJECT_BYTES,
            Self::Delta | Self::Diff | Self::Catalog | Self::Request => DATA_BYTES,
            _ => CONTROL_BYTES,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjectRef {
    pub role: Role,
    pub version: u32,
    pub project: ProjectId,
    pub digest: BlobId,
    pub length: u64,
}
impl ObjectRef {
    pub fn check(&self, project: ProjectId, role: Role) -> Result<()> {
        require(
            self.project == project && self.role == role && self.version == VERSION,
            "object reference project/role/version",
        )?;
        require(
            self.length > 0 && self.length <= role.cap(),
            "object reference length",
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Envelope<T> {
    pub role: Role,
    pub version: u32,
    pub project: ProjectId,
    pub payload: T,
}
pub(crate) type Bootstrap = db::ProjectBootstrap;
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    Ready,
    Intent,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HeadView {
    pub published_commit: ObjectRef,
    pub checkpoint: ObjectRef,
    pub wal_epoch: crate::ProjectEditSessionId,
    pub covered_sequence: u64,
    pub covered_frame_id: Option<BlobId>,
    pub last_sequence: u64,
    pub wal_tip: Option<ObjectRef>,
}

pub(crate) const HEAD_COLLECTION_VERSION: u32 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReaderProtocol {
    ObjectCollectionV1,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Head {
    pub format: String,
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_protocol: Option<ReaderProtocol>,
    pub project: ProjectId,
    pub phase: Phase,
    pub storage_generation: u64,
    pub root_view: HeadView,
    pub pending_plan: Option<ObjectRef>,
}
impl Head {
    pub(crate) fn supports_object_collection(&self) -> bool {
        self.version == HEAD_COLLECTION_VERSION
            && self.reader_protocol == Some(ReaderProtocol::ObjectCollectionV1)
    }

    pub(super) fn same_reader_protocol(&self, other: &Self) -> bool {
        self.version == other.version && self.reader_protocol == other.reader_protocol
    }

    pub fn validate(&self) -> Result<()> {
        require(
            self.format == FORMAT
                && ((self.version == VERSION && self.reader_protocol.is_none())
                    || self.supports_object_collection()),
            "unsupported project HEAD format or reader protocol",
        )?;
        require(self.storage_generation > 0, "zero storage generation")?;
        self.root_view
            .published_commit
            .check(self.project, Role::PublishedCommit)?;
        self.root_view
            .checkpoint
            .check(self.project, Role::Checkpoint)?;
        require(
            self.root_view.covered_sequence <= self.root_view.last_sequence,
            "WAL covered range",
        )?;
        match (&self.phase, &self.pending_plan) {
            (Phase::Ready, None) => {}
            (Phase::Intent, Some(plan)) => plan.check(self.project, Role::PublicationPlan)?,
            _ => return Err(invalid("HEAD phase/pending plan")),
        }
        if let Some(tip) = &self.root_view.wal_tip {
            tip.check(self.project, Role::WalFrame)?;
        }
        require(
            self.root_view.wal_tip.is_some()
                == (self.root_view.last_sequence > self.root_view.covered_sequence),
            "WAL tip/range",
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IndexRoot {
    pub tree: Option<ObjectRef>,
    pub count: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub(crate) enum IndexNode {
    Leaf {
        entries: Vec<(String, ObjectRef)>,
    },
    Branch {
        left: ObjectRef,
        right: ObjectRef,
        split_key: String,
        min_key: String,
        max_key: String,
        count: u64,
        height: u32,
    },
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CodecIdentity {
    pub domain: String,
    pub canonical_codec: String,
    pub canonical_version: u32,
    pub working_schema: String,
    pub delta_version: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub(crate) enum Representation {
    Full {
        body: ObjectRef,
        semantic_digest: BlobId,
    },
    Delta {
        base: ImageId,
        delta: ObjectRef,
        reverse: bool,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Image {
    pub pinned_content: Vec<db::BlobReference>,
    pub auxiliary: Vec<db::BlobReference>,
    pub author_revision: u64,
    pub id: ImageId,
    pub owner: AssetId,
    pub codec: CodecIdentity,
    pub representation: Representation,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AuthorOwner {
    pub pinned_content: Vec<db::BlobReference>,
    pub auxiliary: Vec<db::BlobReference>,
    pub owner: AssetId,
    pub image: ImageId,
    pub revision: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedOwner {
    pub author_revision: u64,
    pub owner: AssetId,
    pub image: ImageId,
    pub revision: AssetRevisionId,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Folders {
    pub paths: Vec<db::AssetPath>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FoldersSelectionChange {
    pub before: ObjectRef,
    pub after: ObjectRef,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResourceArchive {
    pub entries: Vec<ResourceArchiveEntry>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResourceArchiveEntry {
    pub target: crate::ProjectEntryRef,
    pub folders: Vec<db::AssetPath>,
    pub assets: Vec<db::AssetRecord>,
    pub dependencies: Vec<db::DependencyEdge>,
    pub entrypoints: std::collections::BTreeMap<String, AssetId>,
    pub owners: Vec<ArchivedResourceOwner>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArchivedResourceOwner {
    pub author: AuthorOwner,
    pub codec: CodecIdentity,
    pub image: ObjectRef,
    pub dirty_at_delete: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResourceMetadataRoots {
    pub catalog: ObjectRef,
    pub folders: ObjectRef,
    pub archive: ObjectRef,
    pub settings: ObjectRef,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResourceImageProof {
    pub owner: AssetId,
    pub image: ImageId,
    pub reference: ObjectRef,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResourceContentProof {
    pub blob_role: String,
    pub owner: AssetId,
    #[serde(deserialize_with = "required_option")]
    pub revision: Option<AssetRevisionId>,
    pub content: ObjectRef,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FrozenResourceSource {
    pub source: ObjectRef,
    pub header: StateRoot,
    pub author: Vec<IndexMembership>,
    pub saved: Vec<IndexMembership>,
    pub related_images: Vec<IndexMembership>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub(crate) enum ResourceAllocation {
    Create {
        asset: AssetId,
    },
    Import {
        manifest: ObjectRef,
    },
    Copy {
        assets: Vec<(AssetId, AssetId)>,
        revisions: Vec<((AssetId, AssetRevisionId), AssetRevisionId)>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PublishedCommit {
    pub archive: ObjectRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders: Option<ObjectRef>,
    pub parent: Option<ObjectRef>,
    pub publication_generation: u64,
    pub catalog: ObjectRef,
    pub settings: ObjectRef,
    pub owners: IndexRoot,
    pub principal: cell_permission::PrincipalContext,
    pub at: chrono::DateTime<chrono::Utc>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub(crate) enum Effect {
    ResourceTopology {
        before: ResourceMetadataRoots,
        after: ResourceMetadataRoots,
        before_owners: Vec<AuthorOwner>,
        after_owners: Vec<AuthorOwner>,
        source: FrozenResourceSource,
        images: Vec<ResourceImageProof>,
        source_content: Vec<ResourceContentProof>,
        output_content: Vec<ResourceContentProof>,
        at: chrono::DateTime<chrono::Utc>,
        allocation: Option<ResourceAllocation>,
        forward_diff: ObjectRef,
        reverse_diff: ObjectRef,
    },
    AssetPaths {
        before_settings: ObjectRef,
        before_archive: ObjectRef,
        after_folders: ObjectRef,
        before_folders: ObjectRef,
        before_catalog: ObjectRef,
        after_catalog: ObjectRef,
        forward_diff: ObjectRef,
        reverse_diff: ObjectRef,
    },
    Folders {
        before_settings: ObjectRef,
        before_archive: ObjectRef,
        before_catalog: ObjectRef,
        before: ObjectRef,
        after: ObjectRef,
        forward_diff: ObjectRef,
        reverse_diff: ObjectRef,
    },
    /// 原 whole-settings Command 的完整 source/candidate；不包含 owner 拓扑变化。
    Settings {
        before_archive: ObjectRef,
        before_folders: ObjectRef,
        before_catalog: ObjectRef,
        after_catalog: ObjectRef,
        before: ObjectRef,
        after: ObjectRef,
        forward_diff: ObjectRef,
        reverse_diff: ObjectRef,
    },
    Domain {
        owner: AssetId,
        before: ImageId,
        after: ImageId,
        before_revision: u64,
        after_revision: u64,
        saved_image_at_creation: Option<ImageId>,
        source: Option<FrozenResourceSource>,
        codec: CodecIdentity,
        delta: ObjectRef,
        forward_diff: ObjectRef,
        reverse_diff: ObjectRef,
    },
    /// 完整领域候选；所有 key 必填，两个 nullable 字段也不能缺失。
    DomainFull {
        owner: AssetId,
        before: ImageId,
        after: ImageId,
        before_revision: u64,
        after_revision: u64,
        #[serde(deserialize_with = "required_option")]
        saved_image_at_creation: Option<ImageId>,
        source: FrozenResourceSource,
        codec: CodecIdentity,
        #[serde(deserialize_with = "required_option")]
        allocation: Option<cell_id::CellId>,
        forward_diff: ObjectRef,
        reverse_diff: ObjectRef,
    },
    SavedSelection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource_catalog: Option<ResourceSelectionChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        archive: Option<ArchiveSelectionChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folders: Option<FoldersSelectionChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settings: Option<SettingsSelectionChange>,
        owners: Vec<SelectionChange>,
        frozen_owners: Vec<AuthorOwner>,
        frozen_saved: Vec<SavedOwner>,
        witness: FrozenSaveWitness,
    },
}
// deserialize_with 避免 serde 为 Option 缺 key 静默补 None；旧 Domain 语义不变。
fn required_option<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    deserializer: D,
) -> std::result::Result<Option<T>, D::Error> {
    Option::<T>::deserialize(deserializer)
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResourceSelectionChange {
    pub before: ObjectRef,
    pub after: ObjectRef,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArchiveSelectionChange {
    pub before: ObjectRef,
    pub after: ObjectRef,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SettingsSelectionChange {
    pub before: ObjectRef,
    pub after: ObjectRef,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SelectionChange {
    pub owner: AssetId,
    pub before: Option<SavedOwner>,
    pub after: Option<SavedOwner>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SavePolicy {
    Checkpoint,
    Preserve,
}
#[cfg(feature = "memory-first-authoring")]
impl From<crate::ProjectSessionSaveHistory> for SavePolicy {
    fn from(value: crate::ProjectSessionSaveHistory) -> Self {
        match value {
            crate::ProjectSessionSaveHistory::Checkpoint => Self::Checkpoint,
            crate::ProjectSessionSaveHistory::Preserve => Self::Preserve,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub(crate) enum RequestData {
    Author {
        value: crate::ProjectSessionEditRequest,
    },
    Save {
        value: crate::ProjectCommandRequest,
        expected: crate::ProjectEditCursor,
        history: SavePolicy,
    },
}
/// Borrowed writer view of the exact closed RequestData wire family. No input
/// Vec/String clone precedes the native audit/counting admission.
#[derive(Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub(crate) enum RequestDataBorrowed<'a> {
    Author {
        value: &'a crate::ProjectSessionEditRequest,
    },
    Save {
        value: &'a crate::ProjectCommandRequest,
        expected: crate::ProjectEditCursor,
        history: SavePolicy,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub(crate) enum TerminalOutcome {
    Author {
        status: crate::ProjectSessionEditStatus,
    },
    Publication {
        status: crate::ProjectCommandStatus,
        saved_through: crate::ProjectEditCursor,
    },
}
/// Only the selected membership paths are strong proof edges. Other refs in
/// header and sibling refs in path nodes are weak commitments, not a verified
/// closure or history ledger credit. The exact header hash binds frozen N.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedBodyProof {
    pub target: ResourceImageProof,
    pub selection: SavedOwner,
    pub content: ResourceContentProof,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FrozenPhysicalWitness {
    pub publication: ObjectRef,
    pub catalog: ObjectRef,
    pub owners: Vec<IndexMembership>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FrozenSaveWitness {
    pub body_targets: Vec<SavedBodyProof>,
    pub physical: FrozenPhysicalWitness,
    pub source: ObjectRef,
    pub header: StateRoot,
    pub author: Vec<IndexMembership>,
    pub saved: Vec<IndexMembership>,
    pub images: Vec<IndexMembership>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IndexMembership {
    pub key: String,
    pub value: ObjectRef,
    pub path: Vec<ObjectRef>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SaveCompletion {
    pub body_targets: Vec<SavedBodyProof>,
    pub at: chrono::DateTime<chrono::Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_catalog: Option<ResourceSelectionChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<ArchiveSelectionChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_at: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_catalog_at: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders: Option<FoldersSelectionChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders_at: Option<chrono::DateTime<chrono::Utc>>,
    pub original: ObjectRef,
    pub frozen_state: ObjectRef,
    pub frozen_binding: BlobId,
    pub frozen_cursor: crate::ProjectEditCursor,
    pub frozen_sequence: u64,
    pub frozen_previous: Option<BlobId>,
    pub through_state: ObjectRef,
    pub history: SavePolicy,
    pub selected: Vec<SelectionChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<SettingsSelectionChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_at: Option<chrono::DateTime<chrono::Utc>>,
    pub records: Vec<db::AssetRevision>,
    pub checkpoint_entry: Option<ObjectRef>,
    pub tail: Vec<ObjectRef>,
    pub published_commit: ObjectRef,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub(crate) enum Origin {
    Single { request: ObjectRef },
    CompositeUnproven,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub logical_id: ChangeSetId,
    pub label: String,
    pub origin: Origin,
    pub effect: ObjectRef,
    pub forward_requirements: Vec<crate::AuthorizationRequirement>,
    pub reverse_requirements: Vec<crate::AuthorizationRequirement>,
    pub charge: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub(crate) enum HistoryNode {
    Leaf {
        entry: ObjectRef,
    },
    Branch {
        left: ObjectRef,
        right: ObjectRef,
        count: u64,
        charge: u64,
        height: u32,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HistoryRoot {
    pub undo: Option<ObjectRef>,
    pub redo: Option<ObjectRef>,
    pub undo_count: u64,
    pub redo_count: u64,
    pub charged_bytes: u64,
    pub publication_context: ObjectRef,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TerminalResult {
    pub snapshot_selected_resource_catalog: ObjectRef,
    pub snapshot_archive: ObjectRef,
    pub snapshot_selected_archive: ObjectRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_folders: Option<ObjectRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_selected_folders: Option<ObjectRef>,
    pub wal_sequence: u64,
    pub snapshot_owners: Vec<AuthorOwner>,
    pub snapshot_saved: Vec<SavedOwner>,
    pub snapshot_catalog: ObjectRef,
    pub snapshot_settings: ObjectRef,
    pub request: ObjectRef,
    pub command_id: crate::ProjectCommandId,
    pub binding: BlobId,
    pub outcome: TerminalOutcome,
    pub published_revision: crate::ProjectRevision,
    pub from: crate::ProjectEditCursor,
    pub to: crate::ProjectEditCursor,
    pub history_summary: crate::ProjectHistoryState,
    pub actual_diff: ObjectRef,
    pub changed_images: Vec<(AssetId, ImageId)>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StateRoot {
    pub selected_resource_catalog: ObjectRef,
    pub archive: ObjectRef,
    pub selected_archive: ObjectRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders: Option<ObjectRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_folders: Option<ObjectRef>,
    /// None 是原 scalar 项目；其 logical Saved Settings 等于 settings。
    /// 独立解释根不改变真实 PublishedCommit，也不成为第二份作者正文。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_settings: Option<ObjectRef>,
    /// Explicit durable retirement, never a TTL. Historical result facts/bindings remain.
    pub expired_result_snapshots_through: u64,
    pub author: IndexRoot,
    pub saved: IndexRoot,
    pub images: IndexRoot,
    pub results: IndexRoot,
    pub history: ObjectRef,
    pub catalog: ObjectRef,
    pub settings: ObjectRef,
    pub cursor: crate::ProjectEditCursor,
    pub saved_through: crate::ProjectEditCursor,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WalKind {
    Execute,
    Undo,
    Redo,
    Save,
    ResultOnly,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WalFrame {
    pub save: Option<SaveCompletion>,
    pub source: ObjectRef,
    pub entry: Option<ObjectRef>,
    pub new_objects: Vec<ObjectRef>,
    pub epoch: crate::ProjectEditSessionId,
    pub sequence: u64,
    pub previous: Option<BlobId>,
    pub command_id: crate::ProjectCommandId,
    pub binding: BlobId,
    pub kind: WalKind,
    pub from: crate::ProjectEditCursor,
    pub to: crate::ProjectEditCursor,
    pub state: ObjectRef,
    pub terminal: ObjectRef,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Checkpoint {
    /// Latest complete Save causal proof; ordinary checkpointing preserves it.
    pub save_proof: Option<ObjectRef>,
    /// Weak audit source; the owning writer verified this exact accepted root
    /// before reanchoring. It is not a forever-GC edge or author admission token.
    pub source_state_digest: BlobId,
    pub reanchored: Vec<(ImageId, BlobId, ObjectRef)>,
    pub state: ObjectRef,
    pub epoch: crate::ProjectEditSessionId,
    pub covered_sequence: u64,
    pub covered_frame_id: Option<BlobId>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PublicationPlan {
    pub operation: crate::ProjectCommandId,
    pub source: Option<Vec<u8>>,
    pub source_digest: Option<BlobId>,
    pub final_head: Vec<u8>,
    pub final_digest: BlobId,
    pub roots: Vec<ObjectRef>,
}

#[derive(Clone, Debug)]
pub(crate) struct SavedReceipt {
    /// Live detail authorization evidence, retired with the complete Diff.
    pub principal: Option<std::sync::Arc<cell_permission::PrincipalContext>>,
    pub command: crate::ProjectCommandResult,
    pub saved_through: crate::ProjectEditCursor,
}
