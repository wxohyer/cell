//! 基于现有作者状态与单条历史的作用域引用发布门面。
//! 在物化之前冻结原始请求/策略/来源，拆分准备、绑定、构建、发布与会话应用子模块。
use super::*;
use crate::reference_format as refs;
use db::AssetId;
use std::sync::Mutex;

pub(crate) enum ReferenceSavePrepareStep<G> {
    Ready(crate::ProjectPreparedSessionSave<G>),
    Project {
        ticket: ReferenceSaveProjectionTicket,
        task: refs::FrozenPrefixProjection,
    },
}
pub(crate) struct ReferenceSaveProjectionTicket {
    request: ProjectCommandRequest,
    expected: ProjectEditCursor,
    history: crate::ProjectSessionSaveHistory,
    source: refs::LiveSource,
    epoch: u64,
    allocation: u64,
    policy: u64,
    adapters: usize,
}

#[derive(Clone)]
pub(super) struct SaveSelection {
    pub owner: db::AssetId,
    pub author: refs::AuthorOwner,
    pub before: Option<refs::SavedOwner>,
    pub reuse: Option<refs::SavedOwner>,
    pub acted: bool,
    pub body: crate::ProjectDocumentBytes,
    pub domain: Arc<dyn ProjectDomainAdapter>,
    pub revision: db::AssetRevisionId,
}
pub(super) struct SaveBinding {
    pub project: db::ProjectId,
    pub request: ProjectCommandRequest,
    pub expected: ProjectEditCursor,
    /// 全项目已保存前缀；Settings scope不能跨其它未保存的owner。
    /// expected仍是本次scope的冻结作者坐标，二者不能互换。
    pub saved_through: ProjectEditCursor,
    pub policy: crate::ProjectSessionSaveHistory,
    pub digest: db::BlobId,
    pub frozen_digest: db::BlobId,
    pub live_source: refs::LiveSource,
    pub source: refs::ProjectionSource,
    pub epoch: u64,
    pub allocation: u64,
    pub policy_generation: u64,
    pub history: OperationHistory<ProjectChangeSet>,
    pub selected: Vec<SaveSelection>,
    pub settings: Option<refs::SettingsSelectionChange>,
    pub folders: Option<refs::FoldersSelectionChange>,
    pub resource_catalog: Option<refs::ResourceSelectionChange>,
    pub archive: Option<refs::ArchiveSelectionChange>,
    pub physical_changed: bool,
    pub at: chrono::DateTime<chrono::Utc>,
    pub checkpoint_id: Option<db::ChangeSetId>,
    pub preview: crate::ProjectCommandPreview,
    pub requirements: Vec<crate::AuthorizationRequirement>,
}

#[derive(Clone)]
struct RuntimeCapture {
    project: db::ProjectId,
    head: refs::ConfirmedHead,
    fence: crate::ProjectReferenceWriterGuard,
    author: refs::Index,
    saved: refs::Index,
    images: refs::Index,
    results: refs::Index,
    result_fact_ledger: refs::QuotaSet,
    history_ledger: refs::HistoryLedger,
    history_baseline: BTreeMap<AssetId, refs::ObjectRef>,
    owners: BTreeMap<AssetId, refs::AuthorOwner>,
    selections: BTreeMap<AssetId, refs::SavedOwner>,
    physical: BTreeMap<AssetId, refs::SavedOwner>,
    catalog: refs::ObjectRef,
    catalog_value: Arc<db::ResourceCatalog>,
    settings: refs::ObjectRef,
    selected_settings: refs::ObjectRef,
    archive: refs::ObjectRef,
    selected_archive: refs::ObjectRef,
    archive_value: Arc<refs::ResourceArchive>,
    selected_archive_value: Arc<refs::ResourceArchive>,
    folders_value: Arc<refs::Folders>,
    selected_folders_value: Arc<refs::Folders>,
    selected_resource_catalog_ref: refs::ObjectRef,
    selected_resource_catalog_value: Arc<db::ResourceCatalog>,
    folders: Option<refs::ObjectRef>,
    selected_folders: Option<refs::ObjectRef>,
    folders_ref: refs::ObjectRef,
    selected_folders_ref: refs::ObjectRef,
    sequence: u64,
    state: Option<refs::ObjectRef>,
    live_source: refs::LiveSource,
    projection_source: Option<refs::ProjectionSource>,
    pending: refs::PendingReservations,
    control: refs::ControlReservation,
}
impl RuntimeCapture {
    fn from_runtime(value: &refs::Runtime) -> Result<Self, ProjectCommandError> {
        Ok(Self {
            project: value.project,
            head: value.head.clone(),
            fence: value
                .fence
                .clone()
                .ok_or_else(|| refs::invalid("Save requires writer guard"))?,
            author: value.author.clone(),
            saved: value.saved.clone(),
            images: value.images.clone(),
            results: value.results.clone(),
            result_fact_ledger: value.result_fact_ledger.clone(),
            history_ledger: value.history_ledger.clone(),
            history_baseline: value.history_baseline.clone(),
            owners: value.owners.clone(),
            selections: value.selections.clone(),
            physical: value.physical_selections.clone(),
            catalog: value.catalog.clone(),
            catalog_value: value.catalog_value.clone(),
            settings: value.settings.clone(),
            selected_settings: value.selected_settings.clone(),
            archive: value.archive.clone(),
            selected_archive: value.selected_archive.clone(),
            archive_value: value.archive_value.clone(),
            selected_archive_value: value.selected_archive_value.clone(),
            folders_value: value.folders_value.clone(),
            selected_folders_value: value.selected_folders_value.clone(),
            selected_resource_catalog_ref: value.selected_resource_catalog.clone(),
            selected_resource_catalog_value: value.selected_resource_catalog_value.clone(),
            folders: value.folders.clone(),
            selected_folders: value.selected_folders.clone(),
            folders_ref: value.folders_ref.clone(),
            selected_folders_ref: value.selected_folders_ref.clone(),
            sequence: value.sequence,
            state: value.projection_source().map(|source| source.state),
            live_source: value.live_source(),
            projection_source: value.projection_source(),
            pending: value.pending_reservations.clone(),
            control: value.control_reservation.clone(),
        })
    }
}
#[derive(Clone)]
struct LiveSnapshot {
    runtime: RuntimeCapture,
    copies: BTreeMap<AssetId, crate::ProjectWorkingCopy>,
    tombstones: Vec<crate::ProjectResourceTombstone>,
    asset_publication:
        BTreeMap<AssetId, (Option<db::AssetRevisionId>, chrono::DateTime<chrono::Utc>)>,
    catalog_time: chrono::DateTime<chrono::Utc>,
    cursor: ProjectEditCursor,
    revision: ProjectRevision,
    epoch: u64,
    policy: u64,
    allocation: u64,
    history: OperationHistory<ProjectChangeSet>,
}
impl LiveSnapshot {
    fn capture<S: AsyncStorage, G: IdGenerator + Clone>(
        session: &ProjectResourceSession<S, G>,
    ) -> Result<Self, ProjectCommandError> {
        let runtime = RuntimeCapture::from_runtime(
            session
                .reference
                .as_ref()
                .ok_or_else(|| refs::invalid("reference Save source missing"))?,
        )?;
        refs::require(
            session.state.catalog.assets.len() <= refs::MAX_ACTIVE_AUTHORS
                && session
                    .state
                    .catalog
                    .assets
                    .len()
                    .checked_add(session.state.catalog.retired_assets.len())
                    .is_some_and(|n| n <= refs::MAX_KNOWN_RESOURCE_IDENTITIES)
                && session.state.working_copies.len() == runtime.owners.len(),
            "Save live owner scope",
        )?;
        Ok(Self {
            runtime,
            copies: session.state.working_copies.clone(),
            tombstones: session.state.tombstones.clone(),
            asset_publication: session
                .state
                .catalog
                .assets
                .iter()
                .map(|(id, a)| (*id, (a.current_revision, a.updated_at)))
                .collect(),
            catalog_time: session.state.catalog.updated_at,
            cursor: session.edit_cursor(),
            revision: session.revision,
            epoch: session.state_epoch,
            policy: session.entrypoint_policy_generation,
            allocation: session.review_allocation_epoch,
            history: session.history.clone(),
        })
    }
}
#[derive(Clone, Copy)]
pub(super) enum AcceptedTailKind {
    Execute,
    Undo,
    Redo,
    Noop,
}
#[derive(Clone)]
pub(super) struct AcceptedSaveTail {
    kind: AcceptedTailKind,
    entry: Option<db::operation_history::HistoryEntryLease<ProjectChangeSet>>,
    before: Option<refs::ObjectRef>,
    after: Option<refs::ObjectRef>,
    live_before: refs::LiveSource,
    live_after: refs::LiveSource,
    frame: Option<refs::ObjectRef>,
    reservation: refs::WalReservation,
    command_id: crate::ProjectCommandId,
    binding: db::BlobId,
    terminal: refs::ObjectRef,
    entry_ref: Option<refs::ObjectRef>,
    sequence: u64,
    from: ProjectEditCursor,
    to: ProjectEditCursor,
    before_history: OperationHistory<ProjectChangeSet>,
    after_history: OperationHistory<ProjectChangeSet>,
}
struct SaveCapture {
    binding: Arc<SaveBinding>,
    author: ProjectResourceState,
    physical: ProjectResourceState,
    live: LiveSnapshot,
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum ReferenceSavePhase {
    Preparing,
    Sealed,
    Writing,
    KnownFailed,
    Unknown,
    Confirmed,
    Complete,
}
struct SaveFlightData {
    publisher: std::sync::Weak<()>,
    phase: ReferenceSavePhase,
    live: LiveSnapshot,
    tail: Vec<AcceptedSaveTail>,
    plan: Option<Arc<refs::PreparedPublication>>,
    candidate: Option<Arc<SaveCandidate>>,
    outcome: Option<Result<refs::ConfirmedHead, ProjectCommandError>>,
    budgets: Option<refs::ProjectionBudgets>,
    projection_task: Option<refs::FrozenPrefixProjection>,
    prepublication_failure: bool,
}
pub(crate) struct ReferenceSaveFlight {
    capture: Arc<SaveCapture>,
    data: Mutex<SaveFlightData>,
}
/// Cancelling any async worker returns its consumed budget to the same flight.
/// A projection task owns the slot while it is being driven and is retained
/// separately in SaveFlightData so cancellation cannot erase that continuation.
struct SaveBudgetLease<'a> {
    flight: &'a ReferenceSaveFlight,
    value: Option<refs::ProjectionBudgets>,
}
impl<'a> SaveBudgetLease<'a> {
    fn take(flight: &'a ReferenceSaveFlight) -> Result<Self, ProjectCommandError> {
        let value = flight
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?
            .budgets
            .take()
            .ok_or_else(|| refs::invalid("Save budget already owned"))?;
        Ok(Self {
            flight,
            value: Some(value),
        })
    }
    fn budgets(&mut self) -> &mut refs::ProjectionBudgets {
        self.value.as_mut().expect("Save budget lease owned")
    }
}
impl Drop for SaveBudgetLease<'_> {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            if let Ok(mut data) = self.flight.data.lock() {
                debug_assert!(data.budgets.is_none());
                data.budgets = Some(value);
            }
        }
    }
}
struct SaveCandidate {
    images: refs::Index,
    saved: refs::Index,
    results: refs::Index,
    result_ledger: refs::QuotaSet,
    result_fact_ledger: refs::QuotaSet,
    history_ledger: refs::HistoryLedger,
    history_baseline: BTreeMap<AssetId, refs::ObjectRef>,
    selections: BTreeMap<AssetId, refs::SavedOwner>,
    physical_selections: BTreeMap<AssetId, refs::SavedOwner>,
    history: OperationHistory<ProjectChangeSet>,
    catalog: refs::ObjectRef,
    settings: refs::ObjectRef,
    selected_settings: refs::ObjectRef,
    selected_settings_value: Arc<db::ProjectSettings>,
    archive: refs::ObjectRef,
    selected_archive: refs::ObjectRef,
    archive_value: Arc<refs::ResourceArchive>,
    selected_archive_value: Arc<refs::ResourceArchive>,
    folders_value: Arc<refs::Folders>,
    selected_folders_value: Arc<refs::Folders>,
    selected_resource_catalog: refs::ObjectRef,
    selected_resource_catalog_value: Arc<db::ResourceCatalog>,
    folders: Option<refs::ObjectRef>,
    selected_folders: Option<refs::ObjectRef>,
    folders_ref: refs::ObjectRef,
    selected_folders_ref: refs::ObjectRef,
    author_folders: BTreeSet<db::AssetPath>,
    author_tombstones: Vec<crate::ProjectResourceTombstone>,
    author_catalog: Arc<db::ResourceCatalog>,
    state: refs::ObjectRef,
    sequence: u64,
    next_revision: ProjectRevision,
    physical: ProjectResourceState,
    physical_archive: refs::ObjectRef,
    physical_folders: refs::ObjectRef,
    physical_settings: refs::ObjectRef,
    records: Vec<db::AssetRevision>,
    changes: Vec<ProjectChange>,
    terminal_fact: Arc<refs::TerminalResult>,
    receipt_principal: Arc<PrincipalContext>,
    live: LiveSnapshot,
    expired: u64,
    next_epoch: u64,
}
pub(super) struct FrozenReferenceSave {
    publisher: Arc<()>,
    pub(super) flight: Arc<ReferenceSaveFlight>,
    lane: Arc<Mutex<refs::PublicationLane>>,
    finished: bool,
}
pub(super) struct CompletedReferenceSave {
    pub(super) flight: Arc<ReferenceSaveFlight>,
    lane: Arc<Mutex<refs::PublicationLane>>,
}

#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct ReferenceSaveProbe {
    pub(crate) phase: &'static str,
    pub(crate) identity: usize,
    pub(crate) project: db::ProjectId,
    pub(crate) command_id: crate::ProjectCommandId,
    pub(crate) expected: ProjectEditCursor,
    pub(crate) publisher_live: bool,
    pub(crate) prepublication_failure: bool,
    pub(crate) plan: Option<crate::ProjectReferencePublicationRecovery>,
    pub(crate) parent: Option<refs::BudgetAllowance>,
    pub(crate) projection: Option<refs::BudgetAllowance>,
    pub(crate) publication: Option<refs::BudgetAllowance>,
    pub(crate) budget_leased: bool,
}

#[cfg(test)]
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// 仅给独立测试观察原flight；不能设置phase、制造完成或注入预算。
    pub(crate) fn reference_save_probe_for_test(
        &self,
    ) -> Result<Option<ReferenceSaveProbe>, ProjectCommandError> {
        let Some(runtime) = &self.reference else {
            return Ok(None);
        };
        let flight = runtime
            .lane
            .lock()
            .map_err(|_| refs::invalid("Save probe lane poisoned"))?
            .save
            .clone();
        let Some(flight) = flight else {
            return Ok(None);
        };
        let data = flight
            .data
            .lock()
            .map_err(|_| refs::invalid("Save probe flight poisoned"))?;
        let phase = match data.phase {
            ReferenceSavePhase::Preparing => "Preparing",
            ReferenceSavePhase::Sealed => "Sealed",
            ReferenceSavePhase::Writing => "Writing",
            ReferenceSavePhase::KnownFailed => "KnownFailed",
            ReferenceSavePhase::Unknown => "Unknown",
            ReferenceSavePhase::Confirmed => "Confirmed",
            ReferenceSavePhase::Complete => "Complete",
        };
        Ok(Some(ReferenceSaveProbe {
            phase,
            identity: Arc::as_ptr(&flight) as usize,
            project: flight.capture.binding.project,
            command_id: flight.capture.binding.request.command_id,
            expected: flight.capture.binding.expected,
            publisher_live: data.publisher.upgrade().is_some(),
            prepublication_failure: data.prepublication_failure,
            plan: data.plan.as_ref().map(|plan| plan.recovery_context()),
            parent: data
                .budgets
                .as_ref()
                .map(|b| b.parent.remaining_allowance()),
            projection: data
                .budgets
                .as_ref()
                .map(|b| b.projection.remaining_allowance()),
            publication: data
                .budgets
                .as_ref()
                .map(|b| b.publication.remaining_allowance()),
            budget_leased: data.budgets.is_none(),
        }))
    }
}

pub(super) struct SaveAcceptance<'a> {
    data: std::sync::MutexGuard<'a, SaveFlightData>,
    after: LiveSnapshot,
    tail: AcceptedSaveTail,
}

#[path = "reference_save/prepare_and_preflight.rs"]
mod prepare_and_preflight;
#[path = "reference_save/binding.rs"]
mod binding;
#[path = "reference_save/flight_prepare.rs"]
mod flight_prepare;
#[path = "reference_save/flight_build.rs"]
mod flight_build;
#[path = "reference_save/publish.rs"]
mod publish;
#[path = "reference_save/session_apply.rs"]
mod session_apply;

#[allow(unused_imports)]
use flight_prepare::{
    PreparedSelection, actual_selection_changes, projected_prefix_objects, replay_history,
    same_owner, same_selection,
};
