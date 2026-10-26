use super::*;
use db::{AssetId, AssetRevisionId, BlobId, ChangeSetId, ProjectId};
use serde::{Deserialize, Serialize};

pub(crate) const FORMAT: &str = "cell-project-refs";
pub(crate) const VERSION: u32 = 1;
pub(crate) const CONTROL_BYTES: u64 = 1024 * 1024;
pub(crate) const DATA_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const HISTORY_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const HISTORY_COUNT: u64 = 1000;
cell_id::define_id!(pub struct ImageId("authorimage"));

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Role {
    RawBody,
    Catalog,
    Settings,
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
    HistoryNode,
    HistoryRoot,
    TerminalResult,
    StateRoot,
    WalFrame,
    Checkpoint,
    PublicationPlan,
}
impl Role {
    pub(super) fn cap(self) -> u64 {
        match self {
            Self::RawBody => 512 * 1024 * 1024,
            // Domain description remains <=16 KiB UTF-8. JSON escaping and
            // fixed settings/envelope fields have their own bounded allowance.
            Self::Settings => 256 * 1024,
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
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Head {
    pub format: String,
    pub version: u32,
    pub project: ProjectId,
    pub phase: Phase,
    pub storage_generation: u64,
    pub root_view: HeadView,
    pub pending_plan: Option<ObjectRef>,
}
impl Head {
    pub fn validate(&self) -> Result<()> {
        require(
            self.format == FORMAT && self.version == VERSION,
            "unsupported project format",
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
    pub author_revision: u64,
    pub id: ImageId,
    pub owner: AssetId,
    pub codec: CodecIdentity,
    pub representation: Representation,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AuthorOwner {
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
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PublishedCommit {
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
    Domain {
        owner: AssetId,
        before: ImageId,
        after: ImageId,
        before_revision: u64,
        after_revision: u64,
        saved_image_at_creation: ImageId,
        codec: CodecIdentity,
        delta: ObjectRef,
        forward_diff: ObjectRef,
        reverse_diff: ObjectRef,
    },
    SavedSelection {
        owners: Vec<SelectionChange>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SelectionChange {
    pub owner: AssetId,
    pub before: SavedOwner,
    pub after: SavedOwner,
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
    pub wal_sequence: u64,
    pub snapshot_owners: Vec<AuthorOwner>,
    pub snapshot_saved: Vec<SavedOwner>,
    pub snapshot_catalog: ObjectRef,
    pub snapshot_settings: ObjectRef,
    pub request: ObjectRef,
    pub command_id: crate::ProjectCommandId,
    pub binding: BlobId,
    pub status: crate::ProjectSessionEditStatus,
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

impl<T> Envelope<T> {
 pub fn unreviewed(project: ProjectId, payload:T)->Self {
 Self { role:Role::RawBody, version:99, project, payload }
 }
}
