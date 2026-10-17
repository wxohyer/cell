//! Explicit session recovery chooser. Mount the returned Modal in the shell OverlayPanel.
//! Attach on every project/scope change; always poll even while the chooser is hidden.
#![cfg(feature = "memory-first-authoring")]

use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

use cell_project::{
    ProjectAccessMode, ProjectEditCursor, ProjectSessionErrorCode, ProjectSessionHandle,
    ProjectSessionPortError,
    session_recovery::{RecoveryCandidate, RecoveryRestoreReport},
    task_host::{ProjectTaskCompletionWaker, ProjectTaskDispatch, ProjectTaskHost},
};
use db::ProjectId;
use eui::{
    Button, FrameContainer, HBox, Label, Modal, Select, SelectOption, SizeBox, Theme, UiAction,
    UiActionKind, UiActionValue, VBox, Widget, WidgetId, WidgetRef,
};

const APPROVED: u8 = 0;
const ISSUED: u8 = 1;
const RETIRED: u8 = 2;
const MAX_CANDIDATES: usize = 256;
const MAX_SEGMENTS: usize = 4096;

/// Metadata-only receipts. The shell consumes every receipt and refreshes the originating
/// authorized view for Restored. Test-only `current` observations do not confer authorization.
pub enum RecoveryOutcome {
    Restored {
        project: ProjectId,
        session: ProjectSessionHandle,
        ui_generation: u64,
        report: RecoveryRestoreReport,
        #[cfg(test)]
        current: bool,
    },
    Failed {
        project: ProjectId,
        session: ProjectSessionHandle,
        ui_generation: u64,
        code: ProjectSessionErrorCode,
        may_have_applied: bool,
        #[cfg(test)]
        current: bool,
    },
    Later {},
    /// Request an authorized query of the original provider. This is never a restore retry.
    ReconcileRequested {
        project: ProjectId,
        session: ProjectSessionHandle,
        ui_generation: u64,
        proof: RecoveryReconciliationProof,
        #[cfg(test)]
        current: bool,
    },
}

/// Frozen discovery metadata, not a replacement author image or proof of a completed write.
/// The host must obtain and validate the relevant materialized author image/history itself.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryReconciliationProof {
    pub project: ProjectId,
    pub source_generation: u64,
    pub before_cursor: Option<ProjectEditCursor>,
    pub expected_cursor: ProjectEditCursor,
    pub base_head: db::BlobId,
    pub first_seq: u64,
    pub segment_count: usize,
    pub trailing_bytes: usize,
}
impl RecoveryReconciliationProof {
    pub fn matches_restored_cursor(&self, cursor: ProjectEditCursor) -> bool {
        cursor.session == self.expected_cursor.session && cursor.seq >= self.expected_cursor.seq
    }
    /// Identity preflight only. Domain/body validation and completed view installation still
    /// belong to the authorized host; an unchanged cursor does not prove a rejected write.
    pub fn matches_materialized_author_image(
        &self,
        image: &cell_project::ProjectSessionAuthorImage,
    ) -> bool {
        image.project == self.project
            && image.published_revision.value() == self.source_generation
            && self.matches_restored_cursor(image.cursor)
    }
}

#[derive(Clone)]
struct Origin {
    project: ProjectId,
    session: ProjectSessionHandle,
    ui_generation: u64,
}
impl Origin {
    fn same(&self, other: &Self) -> bool {
        self.project == other.project
            && self.ui_generation == other.ui_generation
            && ProjectSessionHandle::ptr_eq(&self.session, &other.session)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SourceProof {
    project: ProjectId,
    generation: u64,
    cursor: Option<ProjectEditCursor>,
}
fn failure(code: ProjectSessionErrorCode) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        code,
        "session recovery chooser",
        "recovery precondition failed",
    )
}
fn source_proof(origin: &Origin) -> Result<SourceProof, ProjectSessionPortError> {
    let snapshot = origin.session.current_explorer_snapshot()?;
    if snapshot.project_id != origin.project
        || origin.session.manifest().project_id != origin.project
    {
        return Err(failure(ProjectSessionErrorCode::InvalidTarget));
    }
    Ok(SourceProof {
        project: snapshot.project_id,
        generation: snapshot.generation,
        cursor: origin.session.author_cursor()?,
    })
}
fn eligible(candidate: &RecoveryCandidate) -> bool {
    candidate.base_matches_current_head
        && !candidate.paths.is_empty()
        && candidate.paths.len() <= MAX_SEGMENTS
        && candidate.first_seq <= candidate.last_seq
        && candidate
            .paths
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            == candidate.paths.len()
}

enum Reply {
    Discovered(
        Origin,
        Result<(SourceProof, Vec<RecoveryCandidate>), ProjectSessionPortError>,
    ),
    Restored(
        Origin,
        Result<RecoveryRestoreReport, ProjectSessionPortError>,
    ),
}
enum Pending {
    Discover(Origin),
    Restore(Origin, Arc<AtomicU8>),
}
impl Pending {
    fn origin(&self) -> &Origin {
        match self {
            Self::Discover(origin) | Self::Restore(origin, _) => origin,
        }
    }
    fn retire_unissued(&self) {
        if let Self::Restore(_, approval) = self {
            let _ =
                approval.compare_exchange(APPROVED, RETIRED, Ordering::AcqRel, Ordering::Acquire);
        }
    }
}
#[derive(Clone, Copy)]
struct Actions {
    modal: WidgetId,
    choice: WidgetId,
    restore: WidgetId,
    later: WidgetId,
    refresh: WidgetId,
    reconcile: WidgetId,
}

/// Disposable chooser state only. ProjectSession owns restored documents, history and logs.
pub struct RecoveryPrompt {
    tasks: ProjectTaskHost<Reply>,
    pending: Option<Pending>,
    origin: Option<Origin>,
    read_only: bool,
    proof: Option<SourceProof>,
    candidates: Vec<RecoveryCandidate>,
    selected: Option<usize>,
    needs_discovery: bool,
    dismissed: bool,
    deferred: bool,
    dirty_view: bool,
    status: &'static str,
    actions: Option<Actions>,
    outcomes: Vec<RecoveryOutcome>,
    // An unknown write result must not become another Restore after a tab/project switch.
    uncertain: Vec<(ProjectId, ProjectSessionHandle)>,
    reconciliation: Vec<Origin>,
    restore_proof: Option<RecoveryReconciliationProof>,
    reconciliation_proofs: Vec<(Origin, RecoveryReconciliationProof)>,
    reconciliation_queries: Vec<Origin>,
}
impl Default for RecoveryPrompt {
    fn default() -> Self {
        Self::new()
    }
}
impl RecoveryPrompt {
    pub fn new() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            pending: None,
            origin: None,
            read_only: false,
            proof: None,
            candidates: Vec::new(),
            selected: None,
            needs_discovery: false,
            dismissed: true,
            deferred: false,
            dirty_view: true,
            status: "",
            actions: None,
            outcomes: Vec::new(),
            uncertain: Vec::new(),
            reconciliation: Vec::new(),
            restore_proof: None,
            reconciliation_proofs: Vec::new(),
            reconciliation_queries: Vec::new(),
        }
    }

    /// Pass controller.session_binding_generation as `ui_generation`. Backend
    /// source generation and author cursor are independently frozen and rechecked on the worker.
    pub fn attach(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        read_only: bool,
        ui_generation: u64,
    ) {
        let origin = Origin {
            project,
            session,
            ui_generation,
        };
        if self.is_current(&origin) {
            if self.read_only != read_only {
                self.read_only = read_only;
                if read_only && let Some(pending) = &self.pending {
                    pending.retire_unissued();
                }
                self.dirty_view = true;
            }
            return;
        }
        if let Some(pending) = &self.pending {
            pending.retire_unissued();
        }
        self.origin = Some(origin);
        self.read_only = read_only;
        self.proof = None;
        self.candidates.clear();
        self.selected = None;
        self.needs_discovery = true;
        self.dismissed = true;
        self.deferred = false;
        self.dirty_view = true;
        self.status = "";
        self.actions = None;
    }
    pub fn detach(&mut self) {
        if let Some(pending) = &self.pending {
            pending.retire_unissued();
        }
        self.origin = None;
        self.needs_discovery = false;
        self.dismissed = true;
        self.actions = None;
        self.dirty_view = true;
    }
    pub fn set_waker(&self, waker: ProjectTaskCompletionWaker) {
        self.tasks.set_completion_waker(Some(waker));
    }
    pub fn needs_frame(&self) -> bool {
        self.tasks.is_pending()
            || self.needs_discovery
            || self.dirty_view
            || !self.outcomes.is_empty()
    }
    /// Gate author commands and lifecycle transitions, but keep prompt actions/polling alive.
    /// A successful or rejected issued restore remains blocked until the shell consumes the
    /// outcome, reconciles the original authoritative session and explicitly acknowledges it.
    pub fn blocks_authoring(&self) -> bool {
        self.restore_pending() || !self.reconciliation.is_empty()
    }

    /// Call only after an authorized state refresh resolved the original restore outcome.
    /// For may_have_applied=true, an ordinary repaint/read attempt is not reconciliation:
    /// the backend's actual author/recovery state must first be established. Matching the
    /// original session and binding generation prevents an unrelated refresh releasing a gate.
    pub fn reconcile_after_authorized_refresh(
        &mut self,
        project: ProjectId,
        session: &ProjectSessionHandle,
        ui_generation: u64,
    ) -> bool {
        let before = self.reconciliation.len();
        self.reconciliation.retain(|origin| {
            !(origin.project == project
                && origin.ui_generation == ui_generation
                && ProjectSessionHandle::ptr_eq(&origin.session, session))
        });
        if self.reconciliation.len() == before {
            return false;
        }
        let matches = |origin: &Origin| {
            origin.project == project
                && origin.ui_generation == ui_generation
                && ProjectSessionHandle::ptr_eq(&origin.session, session)
        };
        self.reconciliation_proofs
            .retain(|(origin, _)| !matches(origin));
        self.reconciliation_queries
            .retain(|origin| !matches(origin));
        self.uncertain.retain(|(owner, handle)| {
            !(*owner == project && ProjectSessionHandle::ptr_eq(handle, session))
        });
        self.dirty_view = true;
        if self.origin.as_ref().is_some_and(|origin| {
            origin.project == project && ProjectSessionHandle::ptr_eq(&origin.session, session)
        }) {
            self.proof = None;
            self.needs_discovery = !self.deferred && !self.dismissed;
            self.actions = None;
            self.dirty_view = true;
        }
        true
    }
    fn await_reconciliation(
        &mut self,
        origin: &Origin,
        proof: Option<&RecoveryReconciliationProof>,
    ) {
        if !self
            .reconciliation
            .iter()
            .any(|pending| pending.same(origin))
        {
            self.reconciliation.push(origin.clone());
        }
        if let Some(proof) = proof
            && !self
                .reconciliation_proofs
                .iter()
                .any(|(owner, _)| owner.same(origin))
        {
            self.reconciliation_proofs
                .push((origin.clone(), proof.clone()));
        }
    }
    pub fn reconciliation_proof(
        &self,
        project: ProjectId,
        session: &ProjectSessionHandle,
        ui_generation: u64,
    ) -> Option<RecoveryReconciliationProof> {
        self.reconciliation_proofs
            .iter()
            .find(|(origin, _)| {
                origin.project == project
                    && origin.ui_generation == ui_generation
                    && ProjectSessionHandle::ptr_eq(&origin.session, session)
            })
            .map(|(_, proof)| proof.clone())
    }
    /// Duplicate requests remain suppressed until the host returns its query result.
    /// A failed/unresolved query only reenables another explicit read request, never authoring.
    pub fn reconciliation_query_finished(
        &mut self,
        project: ProjectId,
        session: &ProjectSessionHandle,
        ui_generation: u64,
    ) -> bool {
        let before = self.reconciliation_queries.len();
        self.reconciliation_queries.retain(|origin| {
            !(origin.project == project
                && origin.ui_generation == ui_generation
                && ProjectSessionHandle::ptr_eq(&origin.session, session))
        });
        if before == self.reconciliation_queries.len() {
            return false;
        }
        self.dirty_view = true;
        true
    }
    pub fn request_reconciliation(&mut self) -> bool {
        let Some((origin, proof)) = self
            .reconciliation_proofs
            .iter()
            .find(|(owner, _)| {
                !self
                    .reconciliation_queries
                    .iter()
                    .any(|query| query.same(owner))
            })
            .cloned()
        else {
            return false;
        };
        #[cfg(test)]
        let current = self.is_current(&origin);
        self.reconciliation_queries.push(origin.clone());
        self.outcomes.push(RecoveryOutcome::ReconcileRequested {
            project: origin.project,
            session: origin.session,
            ui_generation: origin.ui_generation,
            proof,
            #[cfg(test)]
            current,
        });
        self.dirty_view = true;
        true
    }
    /// Call after a theme transaction so the new root uses the current registered theme.
    pub fn invalidate_view(&mut self) {
        self.dirty_view = true;
    }
    fn is_current(&self, origin: &Origin) -> bool {
        self.origin
            .as_ref()
            .is_some_and(|current| current.same(origin))
    }
    fn uncertain_for(&self, origin: &Origin) -> bool {
        self.uncertain.iter().any(|(project, session)| {
            *project == origin.project && ProjectSessionHandle::ptr_eq(session, &origin.session)
        })
    }
    fn restore_pending(&self) -> bool {
        matches!(self.pending, Some(Pending::Restore(..)))
    }
    fn failed(&mut self, origin: Origin, code: ProjectSessionErrorCode, may_have_applied: bool) {
        let current = self.is_current(&origin);
        if may_have_applied && !self.uncertain_for(&origin) {
            self.uncertain
                .push((origin.project, origin.session.clone()));
        }
        if current {
            self.status = if may_have_applied {
                "恢复结果尚未确认，请等待项目会话核对。原始记录已保留。"
            } else {
                error_status(code)
            };
            self.dismissed = self.deferred;
            self.dirty_view = true;
        }
        self.outcomes.push(RecoveryOutcome::Failed {
            project: origin.project,
            session: origin.session,
            ui_generation: origin.ui_generation,
            code,
            may_have_applied,
            #[cfg(test)]
            current,
        });
    }
    fn dispatch_discovery(&mut self) {
        let Some(origin) = self.origin.clone() else {
            return;
        };
        if self.tasks.is_pending() {
            return;
        }
        let job = origin.clone();
        match self.tasks.dispatch(move || async move {
            let result = async {
                let before = source_proof(&job)?;
                let candidates = job.session.recovery_candidates().await?;
                if candidates.len() > MAX_CANDIDATES {
                    return Err(failure(ProjectSessionErrorCode::BudgetExceeded));
                }
                if source_proof(&job)? != before {
                    return Err(failure(ProjectSessionErrorCode::RevisionConflict));
                }
                Ok((before, candidates.into_iter().filter(eligible).collect()))
            }
            .await;
            Reply::Discovered(job, result)
        }) {
            Ok(ProjectTaskDispatch::Pending) => {
                self.pending = Some(Pending::Discover(origin));
                self.needs_discovery = false;
            }
            Ok(ProjectTaskDispatch::Busy) => {}
            Err(_) => {
                self.needs_discovery = false;
                self.failed(origin, ProjectSessionErrorCode::Internal, false);
            }
        }
    }

    /// Never drops an Applied restore because the current UI scope no longer matches.
    pub fn poll(&mut self) -> Vec<RecoveryOutcome> {
        if let Some(reply) = self.tasks.poll() {
            let pending = self.pending.take();
            let pending_proof = self.restore_proof.take();
            match reply {
                Ok(Reply::Discovered(origin, result)) => {
                    if self.is_current(&origin) {
                        match result {
                            Ok((proof, candidates)) => {
                                let selected = self
                                    .selected
                                    .and_then(|index| self.candidates.get(index))
                                    .and_then(|old| {
                                        candidates.iter().position(|new| {
                                            new.session == old.session
                                                && new.base_head == old.base_head
                                        })
                                    });
                                self.proof = Some(proof);
                                self.selected =
                                    selected.or_else(|| (!candidates.is_empty()).then_some(0));
                                self.candidates = candidates;
                                self.status = "";
                                self.dismissed = self.deferred || self.candidates.is_empty();
                                self.actions = None;
                                self.dirty_view = true;
                            }
                            Err(error) => self.failed(origin, error.code(), false),
                        }
                    }
                }
                Ok(Reply::Restored(origin, result)) => match result {
                    Ok(report) => {
                        self.await_reconciliation(&origin, pending_proof.as_ref());
                        let current = self.is_current(&origin);
                        if current {
                            self.dismissed = true;
                            self.candidates.clear();
                            self.selected = None;
                            self.proof = None;
                            self.dirty_view = true;
                        }
                        self.outcomes.push(RecoveryOutcome::Restored {
                            project: origin.project,
                            session: origin.session,
                            ui_generation: origin.ui_generation,
                            report,
                            #[cfg(test)]
                            current,
                        });
                    }
                    Err(error) => {
                        let issued = matches!(&pending, Some(Pending::Restore(_, approval)) if approval.load(Ordering::Acquire) == ISSUED);
                        if issued {
                            self.await_reconciliation(&origin, pending_proof.as_ref());
                        }
                        self.failed(origin, error.code(), issued && ambiguous(error.code()));
                    }
                },
                Err(_) => {
                    if let Some(pending) = pending {
                        let issued = matches!(&pending, Pending::Restore(_, approval) if approval.load(Ordering::Acquire) == ISSUED);
                        if issued {
                            self.await_reconciliation(pending.origin(), pending_proof.as_ref());
                        }
                        self.failed(
                            pending.origin().clone(),
                            ProjectSessionErrorCode::Internal,
                            issued,
                        );
                    }
                }
            }
        }
        if self.needs_discovery && !self.tasks.is_pending() {
            self.dispatch_discovery();
        }
        std::mem::take(&mut self.outcomes)
    }
    fn restore(&mut self) {
        if self.read_only || self.tasks.is_pending() || self.dismissed || self.blocks_authoring() {
            return;
        }
        let Some(origin) = self.origin.clone() else {
            return;
        };
        if self.uncertain_for(&origin) {
            return;
        }
        let Some(candidate) = self
            .selected
            .and_then(|index| self.candidates.get(index))
            .cloned()
        else {
            return;
        };
        let Some(proof) = self.proof.clone() else {
            return;
        };
        let reconciliation_proof = RecoveryReconciliationProof {
            project: origin.project,
            source_generation: proof.generation,
            before_cursor: proof.cursor,
            expected_cursor: ProjectEditCursor {
                session: candidate.session,
                seq: candidate.last_seq,
            },
            base_head: candidate.base_head,
            first_seq: candidate.first_seq,
            segment_count: candidate.paths.len(),
            trailing_bytes: candidate.trailing_bytes,
        };
        let approval = Arc::new(AtomicU8::new(APPROVED));
        let gate = approval.clone();
        let job = origin.clone();
        match self.tasks.dispatch(move || async move {
            let result = async {
                if gate.load(Ordering::Acquire) != APPROVED {
                    return Err(failure(ProjectSessionErrorCode::Cancelled));
                }
                if source_proof(&job)? != proof {
                    return Err(failure(ProjectSessionErrorCode::RevisionConflict));
                }
                if job.session.access_mode()? != ProjectAccessMode::Writable {
                    return Err(failure(ProjectSessionErrorCode::ReadOnly));
                }
                let current = job.session.recovery_candidates().await?;
                if current.len() > MAX_CANDIDATES {
                    return Err(failure(ProjectSessionErrorCode::BudgetExceeded));
                }
                if !current
                    .iter()
                    .any(|fresh| fresh == &candidate && eligible(fresh))
                    || source_proof(&job)? != proof
                {
                    return Err(failure(ProjectSessionErrorCode::RevisionConflict));
                }
                if job.session.access_mode()? != ProjectAccessMode::Writable {
                    return Err(failure(ProjectSessionErrorCode::ReadOnly));
                }
                if gate
                    .compare_exchange(APPROVED, ISSUED, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    return Err(failure(ProjectSessionErrorCode::Cancelled));
                }
                job.session.restore_session_recovery(candidate.paths).await
            }
            .await;
            Reply::Restored(job, result)
        }) {
            Ok(ProjectTaskDispatch::Pending) => {
                self.pending = Some(Pending::Restore(origin, approval));
                self.restore_proof = Some(reconciliation_proof);
                self.status = "正在校验并恢复所选会话…";
                self.dirty_view = true;
            }
            Ok(ProjectTaskDispatch::Busy) => {}
            Err(_) => self.failed(origin, ProjectSessionErrorCode::Internal, false),
        }
    }
    fn later(&mut self) {
        if self.blocks_authoring() {
            return;
        }
        if self.origin.is_some() {
            self.outcomes.push(RecoveryOutcome::Later {});
        }
        self.dismissed = true;
        self.deferred = true;
        self.needs_discovery = false;
        self.dirty_view = true;
        self.actions = None;
    }
    pub fn handle_action(&mut self, action: &UiAction) -> bool {
        let Some(ids) = self.actions else {
            return false;
        };
        if action.source == ids.modal && action.kind == UiActionKind::Dismissed {
            self.later();
            return true;
        }
        if action.source == ids.choice && action.kind == UiActionKind::SelectionChanged {
            if !self.tasks.is_pending() {
                let index = match &action.value {
                    UiActionValue::Selection { index, .. } | UiActionValue::Index(index) => {
                        Some(*index)
                    }
                    _ => None,
                };
                if let Some(index) = index.filter(|index| *index < self.candidates.len()) {
                    self.selected = Some(index);
                    self.dirty_view = true;
                }
            }
            return true;
        }
        if action.kind != UiActionKind::Activated {
            return false;
        }
        if action.source == ids.restore {
            self.restore();
            return true;
        }
        if action.source == ids.reconcile {
            self.request_reconciliation();
            return true;
        }
        if action.source == ids.later {
            self.later();
            return true;
        }
        if action.source == ids.refresh {
            if !self.tasks.is_pending() {
                self.needs_discovery = true;
                self.status = "正在重新检查恢复记录…";
                self.dirty_view = true;
            }
            return true;
        }
        false
    }

    /// Some replaces the mounted root, including an invisible Modal to hide it; None is no change.
    /// The returned tree uses registered EUI widgets and owns no author data or secondary UiScene.
    pub fn take_root(&mut self, theme: &Theme) -> Option<WidgetRef> {
        if !self.dirty_view {
            return None;
        }
        self.dirty_view = false;
        let pending = self.tasks.is_pending();
        let uncertain = self
            .origin
            .as_ref()
            .is_some_and(|origin| self.uncertain_for(origin));
        // A read failure may leave dismissed=false before any candidate exists.
        // Discovery itself must never become a modal input/focus fence. An unknown
        // issued restore remains explicit even if a later discovery finds no logs.
        // Applied retires the chooser, but not the reconciliation fence or its read retry.
        let blocked = self.blocks_authoring();
        let visible = self.origin.is_some()
            && (!self.deferred || blocked)
            && (blocked || uncertain || (!self.dismissed && !self.candidates.is_empty()));
        let mut content = VBox::new();
        content.set_padding(math::Vec2::splat(20.));
        content.set_gap(12.).expect("finite recovery spacing");
        for text in if blocked {
            [
                "核对恢复结果",
                "恢复结果尚未完成核对；原始记录已保留，不会重复恢复写入。",
            ]
        } else {
            [
                "发现未保存的会话",
                "请选择一个会话恢复，或稍后处理。原始恢复记录会保留。",
            ]
        } {
            let mut label = Label::new(text);
            label.apply_theme(theme);
            content.push(label);
        }
        let mut choice = Select::new(Vec::new());
        choice.set_option_items(
            self.candidates
                .iter()
                .enumerate()
                .map(|(index, candidate)| {
                    SelectOption::new(index.to_string(), candidate_summary(index, candidate))
                })
                .collect(),
        );
        choice.set_selected(self.selected);
        choice.set_enabled(!pending && !self.candidates.is_empty());
        choice.apply_theme(theme);
        let choice_id = choice.id();
        content.push(choice);
        let notice = if self.read_only {
            "当前项目只读，不能恢复。恢复记录将保留。"
        } else if uncertain {
            "恢复结果尚未确认，需要先核对项目会话。"
        } else if blocked {
            "请等待当前核对完成；核对失败时可再次点击“核对恢复结果”。"
        } else if !self.status.is_empty() {
            self.status
        } else if self.candidates.is_empty() {
            "暂无可恢复会话，可以重新检查或稍后处理。"
        } else {
            "恢复前会再次校验当前来源与写入权限。"
        };
        let mut label = Label::new(notice);
        label.apply_theme(theme);
        content.push(label);
        let mut buttons = HBox::new();
        buttons.set_gap(8.).expect("finite recovery spacing");
        let mut refresh = Button::new("重新检查");
        refresh.apply_theme(theme);
        refresh.set_icon_ref(Some(cell_icons::builtin::navigation::REFRESH));
        refresh.set_enabled(!pending);
        let refresh_id = refresh.id();
        buttons.push(refresh);
        let mut later = Button::new("稍后");
        later.apply_theme(theme);
        later.set_enabled(!blocked);
        let later_id = later.id();
        buttons.push(later);
        let mut restore = Button::new("恢复所选会话");
        restore.apply_theme(theme);
        restore.set_icon_ref(Some(cell_icons::builtin::actions::UNDO));
        restore.set_enabled(
            !self.read_only
                && !pending
                && !uncertain
                && !blocked
                && self.proof.is_some()
                && self.selected.is_some(),
        );
        let restore_id = restore.id();
        buttons.push(restore);
        let mut reconcile = Button::new("核对恢复结果");
        reconcile.apply_theme(theme);
        reconcile.set_icon_ref(Some(cell_icons::builtin::navigation::REFRESH));
        reconcile.set_enabled(
            !pending
                && self.reconciliation_proofs.iter().any(|(owner, _)| {
                    !self
                        .reconciliation_queries
                        .iter()
                        .any(|query| query.same(owner))
                }),
        );
        let reconcile_id = reconcile.id();
        if blocked {
            buttons.push(reconcile);
        }
        content.push(buttons);
        let mut frame = FrameContainer::themed(eui::frame::FrameRole::Window, Box::new(content));
        frame.apply_theme(theme);
        let mut sized = SizeBox::new().with_child(frame);
        sized.set_padding(math::Vec2::ZERO);
        sized.set_width(Some(520.));
        sized.set_max_width(Some(520.));
        let mut modal = Modal::new(Box::new(sized));
        modal.apply_theme(theme);
        modal.set_dismiss_on_background(false);
        modal.set_dismiss_on_escape(!blocked);
        modal.set_visible(visible);
        self.actions = visible.then_some(Actions {
            modal: modal.id(),
            choice: choice_id,
            restore: restore_id,
            later: later_id,
            refresh: refresh_id,
            reconcile: reconcile_id,
        });
        Some(Box::new(modal))
    }
}

fn ambiguous(code: ProjectSessionErrorCode) -> bool {
    matches!(
        code,
        ProjectSessionErrorCode::Internal
            | ProjectSessionErrorCode::FaultedSession
            | ProjectSessionErrorCode::Transport
            | ProjectSessionErrorCode::Offline
            | ProjectSessionErrorCode::StorageUnavailable
    )
}
fn error_status(code: ProjectSessionErrorCode) -> &'static str {
    match code {
        ProjectSessionErrorCode::Busy | ProjectSessionErrorCode::LeaseBusy => {
            "项目会话忙，请稍后重新检查。恢复记录已保留。"
        }
        ProjectSessionErrorCode::ReadOnly | ProjectSessionErrorCode::PermissionDenied => {
            "当前没有恢复写入权限。恢复记录已保留。"
        }
        ProjectSessionErrorCode::RevisionConflict
        | ProjectSessionErrorCode::ExternalConflict
        | ProjectSessionErrorCode::InvalidTarget
        | ProjectSessionErrorCode::Cancelled => "项目或来源已改变，请重新检查。恢复记录已保留。",
        ProjectSessionErrorCode::Unsupported => "当前项目来源不支持会话恢复。",
        _ => "恢复记录校验或读取失败。原始记录已保留，可以稍后处理。",
    }
}
fn candidate_summary(index: usize, candidate: &RecoveryCandidate) -> String {
    let tail = if candidate.trailing_bytes > 0 {
        " · 不完整尾部保留"
    } else {
        ""
    };
    format!(
        "会话 {} · 修改序列 {}–{} · {} 段日志{}",
        index + 1,
        candidate.first_seq,
        candidate.last_seq,
        candidate.paths.len(),
        tail
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "session_recovery_tests.rs"]
mod tests;
