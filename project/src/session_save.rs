//! 会话保存门面：定义保存范围、飞行态与冻结句柄结构，并拆分冻结发布、会话操作、保存执行与尾部重放子模块。

//! Frozen-prefix publication. The live author state is never moved into a save worker.
use super::*;
use db::{AssetId, ChangeSetId, ReversibleOperation};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, OnceLock};

#[path = "session_save_review.rs"]
mod review;
pub use review::ProjectPreparedSessionSave;
#[path = "session_lifecycle.rs"]
mod lifecycle;
pub use lifecycle::{
    PROJECT_SESSION_DISCARD_MAX_RECEIPT_BYTES, ProjectSessionDiscardResult,
    ProjectSessionLifecycleStatus,
};

/// Publication scope is explicit; Settings is never represented by asset=None.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectSessionSaveScope {
    Project,
    Document(AssetId),
    Settings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionSaveResult {
    pub command: ProjectCommandResult,
    pub saved_through: ProjectEditCursor,
}

// Only in-flight transaction coordination lives here, never mutable author authority.
// Keeping this bounded sidecar local to the save module avoids changing the Session
// layout owned by the parallel incremental-authoring work. Uncertain candidates stay
// rooted until their original request reconciles the journal; they are never evicted.
const MAX_SAVE_FLIGHTS: usize = 64;
static SAVES: OnceLock<Mutex<BTreeMap<ProjectEditSessionId, Arc<Mutex<SaveFlight>>>>> =
    OnceLock::new();
// Save-only revision edges, bounded independently of uncertain publication roots.
// Evicting an old proof only makes stale requests conflict; it never grants access.
static SAVE_ALIASES: OnceLock<Mutex<BTreeMap<ProjectEditSessionId, VecDeque<SaveAlias>>>> =
    OnceLock::new();
struct SaveAlias {
    project: db::ProjectId,
    before: ProjectRevision,
    after: ProjectRevision,
    cursor: ProjectEditCursor,
}
fn save_aliases() -> &'static Mutex<BTreeMap<ProjectEditSessionId, VecDeque<SaveAlias>>> {
    SAVE_ALIASES.get_or_init(Default::default)
}
pub(super) fn record_save_alias(
    project: db::ProjectId,
    before: ProjectRevision,
    after: ProjectRevision,
    cursor: ProjectEditCursor,
) {
    let mut aliases = save_aliases().lock().expect("save alias lock");
    if !aliases.contains_key(&cursor.session) && aliases.len() >= MAX_SAVE_FLIGHTS {
        aliases.pop_first();
    }
    let chain = aliases.entry(cursor.session).or_default();
    if chain
        .back()
        .is_some_and(|last| last.after != before || last.project != project)
    {
        chain.clear();
    }
    chain.push_back(SaveAlias {
        project,
        before,
        after,
        cursor,
    });
    while chain.len() > 16 {
        chain.pop_front();
    }
}

fn saves() -> &'static Mutex<BTreeMap<ProjectEditSessionId, Arc<Mutex<SaveFlight>>>> {
    SAVES.get_or_init(Default::default)
}

#[derive(Clone, Copy, PartialEq)]
enum SavePhase {
    Preparing,
    Publishing,
    Uncertain,
    // Original uncertain request exclusively claimed; never a new publication.
    Reconciling,
    Complete,
}
struct SaveFlight {
    request: ProjectCommandRequest,
    history_policy: crate::ProjectSessionSaveHistory,
    cursor: ProjectEditCursor,
    phase: SavePhase,
    prepared: Option<Arc<PreparedSessionSave>>,
    outcome: Option<Result<crate::ProjectPublicationReceipt, ProjectCommandError>>,
    diagnostics: Vec<ProjectDiagnostic>,
    tail: Vec<SavedTailEdit>,
    retention_objects: std::collections::BTreeSet<db::BlobId>,
}

const MAX_SAVE_TAIL: usize = 10_000;
#[derive(Clone, Copy)]
enum TailKind {
    Execute,
    Checkpoint,
    Undo,
    Redo,
}
#[derive(Clone)]
struct SavedTailEdit {
    seq: u64,
    command_id: crate::ProjectCommandId,
    kind: TailKind,
    change: ProjectChangeSet,
    copies: BTreeMap<AssetId, Option<crate::ProjectWorkingCopy>>,
}

#[derive(Clone)]
struct ReservedIds(VecDeque<cell_id::CellId>);
impl IdGenerator for ReservedIds {
    fn next_raw(&mut self) -> cell_id::CellId {
        self.0.pop_front().expect("save IDs reserved at freeze")
    }
}

struct FrozenAuthor {
    history_policy: crate::ProjectSessionSaveHistory,
    last_publication: Option<crate::ProjectPublicationReceipt>,
    state: ProjectResourceState,
    published: ProjectResourceState,
    revision: ProjectRevision,
    epoch: u64,
    policies: BTreeMap<String, ProjectEntrypointPolicy>,
    policy_generation: u64,
    history: OperationHistory<ProjectChangeSet>,
    adapters: Vec<Arc<dyn ProjectDomainAdapter>>,
    ids: ReservedIds,
}

/// Owned immutable capture. Run `publish` after releasing the Session guard, then
/// consume `complete_session_save` under a short guard. Do not discard a write future.
/// Reusing the *same* request after an uncertain result reconciles, never republishes.
pub struct FrozenSessionSave {
    author: Option<FrozenAuthor>,
    flight: Option<Arc<Mutex<SaveFlight>>>,
    reference: Option<super::reference_save::FrozenReferenceSave>,
    finished: bool,
    reviewed_ready: bool,
}

/// Publication outcome rooted independently of the live Session until installation.
pub struct CompletedSessionSave {
    flight: Option<Arc<Mutex<SaveFlight>>>,
    reference: Option<super::reference_save::CompletedReferenceSave>,
}

struct PreparedSessionSave {
    published: ProjectResourceState,
    author: ProjectResourceState,
    candidate: ProjectResourceState,
    revision: ProjectRevision,
    next_revision: ProjectRevision,
    forward: Vec<ProjectChange>,
    evidence: crate::domain_relations::ProjectRelationEvidence,
    history: OperationHistory<ProjectChangeSet>,
    checkpoint: ProjectChangeSet,
    settings_only: bool,
    discard: Option<lifecycle::DiscardPublication>,
    saved_through: u64,
    accepted_ids: std::collections::BTreeSet<crate::ProjectCommandId>,
}

impl Drop for FrozenSessionSave {
    fn drop(&mut self) {
        if self.reference.is_some() {
            return;
        }
        if !self.finished {
            let mut flight = self.legacy_flight().lock().expect("save flight lock");
            if flight.phase == SavePhase::Preparing {
                flight.outcome = Some(Err(ProjectCommandError::new(
                    ProjectErrorCode::Cancelled,
                    "frozen save abandoned before publication",
                )));
                flight.phase = SavePhase::Complete;
            } else if matches!(flight.phase, SavePhase::Publishing | SavePhase::Reconciling) {
                flight.phase = SavePhase::Uncertain;
            }
        }
    }
}


#[path = "session_save/frozen_save.rs"]
mod frozen_save;
#[path = "session_save/save_execution.rs"]
mod save_execution;
#[path = "session_save/session_ops.rs"]
mod session_ops;
#[path = "session_save/tail_replay.rs"]
mod tail_replay;

use tail_replay::{SaveReplay, copy_asset, is_recovery_save_checkpoint, replay_save_tail, save_selects_asset, tail_change};
