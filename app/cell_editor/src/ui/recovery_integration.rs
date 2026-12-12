use super::*;
use crate::hierarchy_views::HierarchyKind;

#[cfg(feature = "memory-first-authoring")]
use cell_project::{
    ProjectAssetQuery, ProjectDomainQuery, ProjectEditCursor, ProjectHistoryState, ProjectRevision,
    ProjectSessionErrorCode, ProjectSessionFuture, ProjectSessionHandle, ProjectSessionPortError,
    session_recovery::RecoveryRestoreReport,
    task_host::{ProjectTaskCompletionWaker, ProjectTaskDispatch, ProjectTaskHost},
};
#[cfg(feature = "memory-first-authoring")]
use session_recovery::RecoveryReconciliationProof;

/// The callback must obtain a Core-validated, authoritative restore report from the
/// original provider. UI cursor arithmetic or history counters cannot produce it.
#[cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
pub(crate) type RecoveryCoreValidator = std::sync::Arc<
    dyn Fn(RecoveryVerificationRequest) -> ProjectSessionFuture<'static, RecoveryRestoreReport>
        + Send
        + Sync,
>;
#[cfg(all(feature = "memory-first-authoring", target_arch = "wasm32"))]
pub(crate) type RecoveryCoreValidator = std::rc::Rc<
    dyn Fn(RecoveryVerificationRequest) -> ProjectSessionFuture<'static, RecoveryRestoreReport>,
>;

#[cfg(feature = "memory-first-authoring")]
#[derive(Clone)]
pub(crate) struct RecoveryVerificationRequest {
    pub project: db::ProjectId,
    pub session: ProjectSessionHandle,
    pub binding_generation: u64,
    pub proof: RecoveryReconciliationProof,
}
#[cfg(feature = "memory-first-authoring")]
impl RecoveryVerificationRequest {
    fn same(&self, other: &Self) -> bool {
        self.project == other.project
            && self.binding_generation == other.binding_generation
            && ProjectSessionHandle::ptr_eq(&self.session, &other.session)
    }
}

#[cfg(feature = "memory-first-authoring")]
#[derive(Clone)]
enum RecoveryEvidence {
    Applied(RecoveryRestoreReport),
    Rejected,
    Unknown,
}
#[cfg(feature = "memory-first-authoring")]
#[derive(Clone)]
struct RecoveryRead {
    request: RecoveryVerificationRequest,
    evidence: RecoveryEvidence,
}
#[cfg(feature = "memory-first-authoring")]
struct RecoveryVerified {
    read: RecoveryRead,
    cursor: ProjectEditCursor,
    history: ProjectHistoryState,
    report: Option<RecoveryRestoreReport>,
    registered: bool,
    install_requested: bool,
}
#[cfg(feature = "memory-first-authoring")]
type RecoveryReply = (
    RecoveryRead,
    Result<RecoveryVerified, ProjectSessionPortError>,
);

/// Owned by CellEditor, not a thread-local/global cache. In-flight original providers
/// remain retained across UI binding changes until their replies have been consumed.
#[cfg(feature = "memory-first-authoring")]
#[derive(Default)]
pub(crate) struct RecoveryReconciliation {
    tasks: ProjectTaskHost<RecoveryReply>,
    pending: Option<RecoveryRead>,
    queue: std::collections::VecDeque<RecoveryRead>,
    installs: Vec<RecoveryVerified>,
    known_receipts: Vec<RecoveryRead>,
    core_validator: Option<RecoveryCoreValidator>,
}
#[cfg(feature = "memory-first-authoring")]
impl RecoveryReconciliation {
    fn set_waker(&self, waker: ProjectTaskCompletionWaker) {
        self.tasks.set_completion_waker(Some(waker));
    }
    fn needs_frame(&self) -> bool {
        self.tasks.is_pending() || !self.queue.is_empty() || !self.installs.is_empty()
    }
    fn enqueue(&mut self, mut read: RecoveryRead) {
        if matches!(read.evidence, RecoveryEvidence::Unknown) {
            if let Some(known) = self
                .known_receipts
                .iter()
                .find(|known| known.request.same(&read.request))
            {
                read.evidence = known.evidence.clone();
            }
        } else if !self
            .known_receipts
            .iter()
            .any(|known| known.request.same(&read.request))
        {
            self.known_receipts.push(read.clone());
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|active| active.request.same(&read.request))
            || self
                .queue
                .iter()
                .any(|active| active.request.same(&read.request))
            || self
                .installs
                .iter()
                .any(|active| active.read.request.same(&read.request))
        {
            return;
        }
        self.queue.push_back(read);
    }
}

#[cfg(feature = "memory-first-authoring")]
fn recovery_error(code: ProjectSessionErrorCode) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        code,
        "recovery reconciliation",
        "recovery state could not be verified",
    )
}

#[cfg(feature = "memory-first-authoring")]
fn recovery_read_lease(
    request: &RecoveryVerificationRequest,
) -> Result<ProjectEditCursor, ProjectSessionPortError> {
    let session = &request.session;
    let snapshot = session.current_explorer_snapshot()?;
    if session.manifest().project_id != request.project
        || snapshot.project_id != request.project
        || snapshot.generation != request.proof.source_generation
        || request.proof.project != request.project
    {
        return Err(recovery_error(ProjectSessionErrorCode::RevisionConflict));
    }
    if !matches!(
        session.poll_external_changes()?,
        cell_project::ProjectSessionExternalState::Unchanged
    ) {
        return Err(recovery_error(ProjectSessionErrorCode::ExternalConflict));
    }
    let cursor = session
        .author_cursor()?
        .ok_or_else(|| recovery_error(ProjectSessionErrorCode::Unsupported))?;
    if session.edit_cursor()? != cursor {
        return Err(recovery_error(ProjectSessionErrorCode::RevisionConflict));
    }
    Ok(cursor)
}

#[cfg(feature = "memory-first-authoring")]
async fn verify_recovery_read(
    read: RecoveryRead,
    core_validator: Option<RecoveryCoreValidator>,
) -> Result<RecoveryVerified, ProjectSessionPortError> {
    const MAX_ASSETS: usize = 4096;
    const MAX_PAGES: usize = 64;
    const MAX_DOCUMENT_BYTES: u64 = 64 * 1024 * 1024;
    const MAX_TOTAL_BYTES: usize = 128 * 1024 * 1024;
    let request = &read.request;
    let cursor = recovery_read_lease(request)?;
    let published = ProjectRevision::new(request.proof.source_generation);
    let applied = match &read.evidence {
        RecoveryEvidence::Applied(report) => {
            if !request.proof.matches_restored_cursor(cursor)
                || cursor.seq != report.restored_through_seq
                || report.saved_through_seq > report.recovery_synced_seq
                || report.recovery_synced_seq > cursor.seq
            {
                return Err(recovery_error(ProjectSessionErrorCode::RevisionConflict));
            }
            true
        }
        RecoveryEvidence::Rejected => {
            if Some(cursor) != request.proof.before_cursor {
                return Err(recovery_error(ProjectSessionErrorCode::RecoveryRequired));
            }
            false
        }
        RecoveryEvidence::Unknown => {
            if cursor != request.proof.expected_cursor {
                // Unchanged metadata is not proof that an unknown write was rejected.
                return Err(recovery_error(ProjectSessionErrorCode::RecoveryRequired));
            }
            true
        }
    };
    let history = request.session.history_state()?;
    if history.can_undo != (history.undo_len != 0) || history.can_redo != (history.redo_len != 0) {
        return Err(recovery_error(ProjectSessionErrorCode::RecoveryRequired));
    }

    // Enumerate the authorized set completely, never use raw catalog/name lookups.
    let mut query = ProjectAssetQuery::new(request.project);
    query.expected_revision = Some(published);
    query.limit = 256;
    let mut pages = 0usize;
    let mut assets = std::collections::BTreeSet::new();
    let mut page_cursors = std::collections::BTreeSet::new();
    let mut total_bytes = 0usize;
    let mut materialized_images = 0usize;
    loop {
        pages += 1;
        if pages > MAX_PAGES {
            return Err(recovery_error(ProjectSessionErrorCode::BudgetExceeded));
        }
        let page = request.session.query_assets(query.clone()).await?;
        if page.schema_version != query.schema_version
            || page.project != request.project
            || page.project_revision != published
        {
            return Err(recovery_error(ProjectSessionErrorCode::RevisionConflict));
        }
        for entry in page.assets {
            if !assets.insert(entry.asset) || assets.len() > MAX_ASSETS {
                return Err(recovery_error(ProjectSessionErrorCode::BudgetExceeded));
            }
            if recovery_read_lease(request)? != cursor {
                return Err(recovery_error(ProjectSessionErrorCode::RevisionConflict));
            }
            let image = match request.session.session_author_image(
                request.project,
                entry.asset,
                published,
                cursor,
                MAX_DOCUMENT_BYTES,
            ) {
                Ok(image) => image,
                // Saved-only/blob assets do not carry a recovered author working image.
                // Complete Core validation is still required for an unknown result below.
                Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => continue,
                Err(error) => return Err(error),
            };
            if image.project != request.project
                || image.asset != entry.asset
                || image.published_revision != published
                || image.cursor != cursor
                || (applied && !request.proof.matches_materialized_author_image(&image))
            {
                return Err(recovery_error(ProjectSessionErrorCode::InvalidTarget));
            }
            let bytes = image.document.bytes.as_slice();
            if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
                return Err(recovery_error(ProjectSessionErrorCode::BudgetExceeded));
            }
            total_bytes = total_bytes
                .checked_add(bytes.len())
                .filter(|bytes| *bytes <= MAX_TOTAL_BYTES)
                .ok_or_else(|| recovery_error(ProjectSessionErrorCode::BudgetExceeded))?;
            // query_domain uses the original provider's registered/configured Adapter,
            // validates the complete document and authorized relation closure before paging.
            let view = request
                .session
                .query_domain(ProjectDomainQuery::new(entry.asset))
                .await?;
            if view.project != request.project
                || view.asset != entry.asset
                || view.project_revision != published
                || view.document_revision != image.document.revision
                || view.dirty != image.document.dirty
                || view.schema.domain.to_string() != image.document.domain
            {
                return Err(recovery_error(ProjectSessionErrorCode::RevisionConflict));
            }
            materialized_images += 1;
        }
        match page.next_cursor {
            Some(next) => {
                if !page_cursors.insert(next.clone()) {
                    return Err(recovery_error(ProjectSessionErrorCode::InvalidRequest));
                }
                query.cursor = Some(next);
            }
            None => break,
        }
    }
    if applied && materialized_images == 0 {
        return Err(recovery_error(ProjectSessionErrorCode::PermissionDenied));
    }

    let report = match &read.evidence {
        RecoveryEvidence::Applied(report) => Some(*report),
        RecoveryEvidence::Rejected => None,
        RecoveryEvidence::Unknown => {
            // Only Core can verify the full recovered history and true saved/log prefixes.
            // Do not synthesize a report from first_seq/last_seq or history summary counts.
            let report = if let Some(validator) = core_validator {
                validator(request.clone()).await?
            } else {
                let before_cursor = request
                    .proof
                    .before_cursor
                    .ok_or_else(|| recovery_error(ProjectSessionErrorCode::InvalidRequest))?;
                request
                    .session
                    .reconcile_session_recovery(
                        cell_project::session_recovery::RecoveryReconciliationRequest {
                            project: request.project,
                            expected_published_revision: published,
                            before_cursor,
                            expected_cursor: request.proof.expected_cursor,
                            base_head: request.proof.base_head,
                            first_seq: request.proof.first_seq,
                            segment_count: request.proof.segment_count,
                            trailing_bytes: request.proof.trailing_bytes,
                        },
                    )
                    .await?
            };
            if report.restored_through_seq != cursor.seq
                || report.saved_through_seq > report.recovery_synced_seq
                || report.recovery_synced_seq > cursor.seq
            {
                return Err(recovery_error(ProjectSessionErrorCode::RecoveryRequired));
            }
            Some(report)
        }
    };
    if recovery_read_lease(request)? != cursor || request.session.history_state()? != history {
        return Err(recovery_error(ProjectSessionErrorCode::RevisionConflict));
    }
    Ok(RecoveryVerified {
        read,
        cursor,
        history,
        report,
        registered: false,
        install_requested: false,
    })
}

/// UI interaction timing only: no document, revision, history or save ticket.
/// Sampling an idle frame does not extend the quiet window. The temporary
/// pre-action frame fence in the shell must not be sampled as a real Draft.
#[derive(Default)]
pub(super) struct AuthorPublicationQuiet {
    was_active: bool,
    quiet_since: Option<web_time::Instant>,
}

impl AuthorPublicationQuiet {
    fn blocks(&mut self, active: bool) -> bool {
        self.blocks_at(active, web_time::Instant::now())
    }

    fn blocks_at(&mut self, active: bool, now: web_time::Instant) -> bool {
        if active {
            self.was_active = true;
            self.quiet_since = None;
            return true;
        }
        if std::mem::take(&mut self.was_active) {
            self.quiet_since = Some(now);
        }
        let idle = std::time::Duration::from_millis(
            cell_project::session_autosave::AutosavePolicy::default().idle_ms,
        );
        self.quiet_since
            .is_some_and(|since| now.saturating_duration_since(since) < idle)
    }
}

#[cfg(test)]
mod author_publication_quiet_tests {
    use super::AuthorPublicationQuiet;
    use cell_project::session_autosave::{AutosavePolicy, SessionAutosaveScheduler};
    use std::time::Duration;
    use web_time::Instant;

    #[test]
    fn idle_frames_do_not_starve_due_publication() {
        let start = Instant::now();
        let mut quiet = AuthorPublicationQuiet::default();
        let mut scheduler = SessionAutosaveScheduler::new(AutosavePolicy::default());
        assert!(scheduler.accepted(1, 0));
        for ms in [0, 1_000, 4_999] {
            assert!(!quiet.blocks_at(false, start + Duration::from_millis(ms)));
            assert_eq!(scheduler.take_save_due(ms, false), None);
        }
        let blocked = quiet.blocks_at(false, start + Duration::from_millis(5_000));
        assert!(!blocked);
        assert_eq!(scheduler.take_save_due(5_000, blocked), Some(1));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn recipe_draft_blocks_publication_without_changing_author_history() {
        use crate::ui::{CellEditor, InspectorOwner};
        use eui::{UiAction, UiActionKind, UiActionValue};
        use eui_winit::EuiApplication;
        let (_dir, mut controller, asset) =
            crate::project_controller::tests::render_recipe_author_tests::fixture(
                "RecipeDraftPublication",
            );
        crate::project_controller::tests::render_recipe_author_tests::publish_fixture(
            &mut controller,
            asset,
        );
        let session = controller.application_run_source().unwrap().0;
        let history = session.history_state().unwrap();
        let mut app = CellEditor::new();
        app.project_controller = controller;
        app.inspector_owner = InspectorOwner::Editor;
        app.apply_project_outcome(crate::scene_ui::status("Recipe publication admission"));
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while app.recipe_inspector.control_id("rr-exposure").is_none() {
            app.update(&eui::UiInputFrame::default(), math::Vec2::new(1440., 900.));
            assert!(
                std::time::Instant::now() < deadline,
                "Recipe Inspector did not obtain its actual view lease"
            );
            std::thread::yield_now();
        }
        let exposure = app.recipe_inspector.control_id("rr-exposure").unwrap();
        assert!(
            app.handle_recipe_author_action(&UiAction::new(exposure, UiActionKind::EditStarted))
        );
        assert!(
            app.handle_recipe_author_action(
                &UiAction::new(exposure, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Number(1.25))
            )
        );
        app.sync_author_interaction_hint();
        assert!(
            app.author_publication_quiet.was_active,
            "an unconfirmed Recipe Draft must hold its original author publication baseline"
        );
        assert_eq!(session.history_state().unwrap(), history);
        let start = Instant::now();
        let mut scheduler = SessionAutosaveScheduler::new(AutosavePolicy::default());
        assert!(scheduler.accepted(1, 0));
        let blocked = app
            .author_publication_quiet
            .blocks_at(true, start + Duration::from_millis(60_000));
        assert!(blocked);
        assert_eq!(scheduler.take_save_due(60_000, blocked), None);
        assert_eq!(scheduler.take_recovery_due(60_000), Some(1));
        assert!(app.recipe_inspector.cancel_draft(&mut app.declarative));
        app.sync_author_interaction_hint();
        assert!(!app.author_publication_quiet.was_active);
        let release = app.author_publication_quiet.quiet_since.unwrap();
        assert!(
            app.author_publication_quiet
                .blocks_at(false, release + Duration::from_millis(4_999))
        );
        assert!(
            !app.author_publication_quiet
                .blocks_at(false, release + Duration::from_millis(5_000))
        );
        assert_eq!(session.history_state().unwrap(), history);
    }

    #[test]
    fn held_draft_allows_recovery_but_release_waits_for_real_idle() {
        let start = Instant::now();
        let mut quiet = AuthorPublicationQuiet::default();
        let mut scheduler = SessionAutosaveScheduler::new(AutosavePolicy::default());
        assert!(scheduler.accepted(1, 0));
        assert!(quiet.blocks_at(true, start + Duration::from_millis(300)));
        assert_eq!(scheduler.take_recovery_due(300), Some(1));
        scheduler.recovery_synced(1, 300);
        assert_eq!(scheduler.recovery_synced_seq(), 1);
        assert_eq!(scheduler.saved_through_seq(), 0);
        for ms in [5_000, 60_000] {
            let blocked = quiet.blocks_at(true, start + Duration::from_millis(ms));
            assert!(blocked);
            assert_eq!(scheduler.take_save_due(ms, blocked), None);
        }
        for ms in [60_001, 65_000] {
            let blocked = quiet.blocks_at(false, start + Duration::from_millis(ms));
            assert!(blocked);
            assert_eq!(scheduler.take_save_due(ms, blocked), None);
        }
        let blocked = quiet.blocks_at(false, start + Duration::from_millis(65_001));
        assert!(!blocked);
        assert_eq!(scheduler.take_save_due(65_001, blocked), Some(1));
    }
}

impl CellEditor {
    pub(super) fn has_blueprint_member_draft(&self) -> bool {
        let scene = self.declarative.runtime().scene();
        self.variable_tree
            .as_ref()
            .is_some_and(|tree| tree.has_draft(scene))
            || self
                .function_tree
                .as_ref()
                .is_some_and(|tree| tree.has_draft(scene))
            || [&self.blueprint_variables, &self.blueprint_functions]
                .into_iter()
                .flatten()
                .any(|form| form.has_draft(scene))
    }

    pub(super) fn sync_author_interaction_hint(&mut self) {
        let active = self.author_interaction_active(HierarchyKind::Blueprint)
            || self.author_interaction_active(HierarchyKind::Ui)
            || self.author_interaction_active(HierarchyKind::Scene)
            || self.scene_parameter_draft.is_some()
            || self.editor_documents.effect_author_interaction_active()
            || self.recipe_inspector.has_unconfirmed_draft()
            || self
                .scene_ui
                .has_unconfirmed_author_draft(self.declarative.runtime().scene())
            || self
                .behavior_reuse
                .has_unconfirmed_draft(self.declarative.runtime().scene())
            || self.has_blueprint_member_draft();
        self.project_controller
            .set_author_interaction_active(self.author_publication_quiet.blocks(active));
    }

    pub(super) fn recovery_prompt_needs_frame(&self) -> bool {
        #[cfg(feature = "memory-first-authoring")]
        {
            self.recovery_prompt.needs_frame() || self.recovery_reconciliation.needs_frame()
        }
        #[cfg(not(feature = "memory-first-authoring"))]
        {
            false
        }
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(super) fn set_recovery_reconciliation_waker(&self, wake: ProjectTaskCompletionWaker) {
        self.recovery_reconciliation.set_waker(wake);
    }

    #[cfg(feature = "memory-first-authoring")]
    fn finish_recovery_query_failure(
        &mut self,
        read: &RecoveryRead,
        code: ProjectSessionErrorCode,
    ) {
        self.recovery_prompt.reconciliation_query_finished(
            read.request.project,
            &read.request.session,
            read.request.binding_generation,
        );
        if self.project_controller.current_project_id() == Some(read.request.project) {
            self.with_workbench_mut(|workbench| {
                workbench.chrome_mut().status_left =
                    format!("恢复状态仍需核对：{code:?}；原始记录已保留")
            });
        }
    }

    #[cfg(feature = "memory-first-authoring")]
    fn advance_recovery_reconciliation(&mut self) {
        if let Some(reply) = self.recovery_reconciliation.tasks.poll() {
            let pending = self.recovery_reconciliation.pending.take();
            match reply {
                Ok((_read, Ok(verified))) => self.recovery_reconciliation.installs.push(verified),
                Ok((read, Err(error))) => self.finish_recovery_query_failure(&read, error.code()),
                Err(_) => {
                    if let Some(read) = pending {
                        self.finish_recovery_query_failure(
                            &read,
                            ProjectSessionErrorCode::Internal,
                        );
                    }
                }
            }
        }
        // Install replies only while the original complete lease is unchanged. A late
        // provider remains retained; it is never installed into a different project.
        let installs = std::mem::take(&mut self.recovery_reconciliation.installs);
        for mut verified in installs {
            let request = &verified.read.request;
            let state_matches = recovery_read_lease(request)
                .is_ok_and(|cursor| cursor == verified.cursor)
                && request
                    .session
                    .history_state()
                    .is_ok_and(|history| history == verified.history);
            if !state_matches {
                self.finish_recovery_query_failure(
                    &verified.read,
                    ProjectSessionErrorCode::RevisionConflict,
                );
                continue;
            }
            if !verified.registered {
                if let Some(report) = &verified.report
                    && self
                        .project_controller
                        .register_restored_session(request.project, request.session.clone(), report)
                        .is_err()
                {
                    self.finish_recovery_query_failure(
                        &verified.read,
                        ProjectSessionErrorCode::RecoveryRequired,
                    );
                    continue;
                }
                verified.registered = true;
            }
            if !verified.install_requested {
                let outcome = self.project_controller.install_recovered_projection(
                    request.project,
                    &request.session,
                    request.binding_generation,
                );
                self.apply_project_outcome(outcome);
                // install_recovered_projection may retire its controller gate while only
                // requesting a refresh. Keep the independent recovery fence until ready.
                self.project_controller
                    .set_recovery_pending(self.recovery_prompt.blocks_authoring());
                verified.install_requested = true;
            }
            match self.project_controller.recovered_projection_installed(
                request.project,
                &request.session,
                request.binding_generation,
                verified.cursor,
            ) {
                Ok(true) => {
                    self.recovery_prompt.reconcile_after_authorized_refresh(
                        request.project,
                        &request.session,
                        request.binding_generation,
                    );
                    self.recovery_reconciliation
                        .known_receipts
                        .retain(|known| !known.request.same(request));
                }
                Ok(false) => self.recovery_reconciliation.installs.push(verified),
                Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                    self.recovery_reconciliation.installs.push(verified);
                }
                Err(error) => self.finish_recovery_query_failure(&verified.read, error.code()),
            }
        }
        if !self.recovery_reconciliation.tasks.is_pending()
            && let Some(read) = self.recovery_reconciliation.queue.pop_front()
        {
            let worker = read.clone();
            let validator = self.recovery_reconciliation.core_validator.clone();
            match self
                .recovery_reconciliation
                .tasks
                .dispatch(move || async move {
                    let result = verify_recovery_read(worker.clone(), validator).await;
                    (worker, result)
                }) {
                Ok(ProjectTaskDispatch::Pending) => {
                    self.recovery_reconciliation.pending = Some(read)
                }
                Ok(ProjectTaskDispatch::Busy) => {
                    self.recovery_reconciliation.queue.push_front(read)
                }
                Err(_) => {
                    self.finish_recovery_query_failure(&read, ProjectSessionErrorCode::Internal)
                }
            }
        }
    }

    pub(super) fn poll_recovery_prompt(&mut self) {
        #[cfg(feature = "memory-first-authoring")]
        {
            // The additional reader is owned by this CellEditor. It uses the same normal
            // completion waker and frame polling contract as the prompt itself.
            let scope = self.project_controller.current_project_id().map(|project| {
                (
                    project,
                    self.project_controller.application_session_generation(),
                )
            });
            if self.recovery_scope != scope {
                self.recovery_scope = scope;
                if let Some((project, session, readonly, generation)) =
                    self.project_controller.recovery_ui_source()
                {
                    self.recovery_prompt
                        .attach(project, session, readonly, generation);
                } else {
                    self.recovery_prompt.detach();
                }
            }
            for outcome in self.recovery_prompt.poll() {
                let (project, session, generation, proof, evidence) = match outcome {
                    session_recovery::RecoveryOutcome::Restored {
                        project,
                        session,
                        ui_generation,
                        report,
                        ..
                    } => {
                        let proof = self.recovery_prompt.reconciliation_proof(
                            project,
                            &session,
                            ui_generation,
                        );
                        (
                            project,
                            session,
                            ui_generation,
                            proof,
                            RecoveryEvidence::Applied(report),
                        )
                    }
                    session_recovery::RecoveryOutcome::Failed {
                        project,
                        session,
                        ui_generation,
                        code,
                        may_have_applied,
                        ..
                    } => {
                        let proof = self.recovery_prompt.reconciliation_proof(
                            project,
                            &session,
                            ui_generation,
                        );
                        // Discovery/pre-dispatch failures have no issued-write proof. They
                        // must not invalidate author views or create a phantom recovery UI.
                        if proof.is_none() {
                            continue;
                        }
                        if may_have_applied {
                            self.finish_recovery_query_failure(
                                &RecoveryRead {
                                    request: RecoveryVerificationRequest {
                                        project,
                                        session,
                                        binding_generation: ui_generation,
                                        proof: proof.unwrap(),
                                    },
                                    evidence: RecoveryEvidence::Unknown,
                                },
                                code,
                            );
                            continue;
                        }
                        (
                            project,
                            session,
                            ui_generation,
                            proof,
                            RecoveryEvidence::Rejected,
                        )
                    }
                    session_recovery::RecoveryOutcome::ReconcileRequested {
                        project,
                        session,
                        ui_generation,
                        proof,
                        ..
                    } => (
                        project,
                        session,
                        ui_generation,
                        Some(proof),
                        RecoveryEvidence::Unknown,
                    ),
                    session_recovery::RecoveryOutcome::Later { .. } => continue,
                };
                if let Some(proof) = proof {
                    self.recovery_reconciliation.enqueue(RecoveryRead {
                        request: RecoveryVerificationRequest {
                            project,
                            session,
                            binding_generation: generation,
                            proof,
                        },
                        evidence,
                    });
                }
            }
            self.advance_recovery_reconciliation();
            self.project_controller
                .set_recovery_pending(self.recovery_prompt.blocks_authoring());
            if let Some(root) = self.recovery_prompt.take_root(&self.declarative.theme()) {
                self.declarative.runtime_mut().scene_mut().with_widget_mut(
                    self.ids.session_recovery_panel,
                    |widget| {
                        let layer = widget
                            .as_any_mut()
                            .downcast_mut::<recovery_layer::RecoveryLayer>()
                            .expect("recovery overlay slot");
                        let _ = layer.install_root(root);
                    },
                );
            }
        }
    }
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{
        ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionExternalPort,
        ProjectSessionQueryPort,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    struct Provider {
        manifest: db::ProjectManifest,
        cursor: ProjectEditCursor,
        asset: db::AssetId,
        corrupt_domain: bool,
        domain_reads: AtomicUsize,
        authority_enabled: AtomicBool,
        authority_reads: AtomicUsize,
    }
    fn unsupported<T>() -> ProjectSessionFuture<'static, T> {
        Box::pin(async { Err(recovery_error(ProjectSessionErrorCode::Unsupported)) })
    }
    impl ProjectSessionQueryPort for Provider {
        fn reconcile_session_recovery(
            &self,
            request: cell_project::session_recovery::RecoveryReconciliationRequest,
        ) -> ProjectSessionFuture<'_, RecoveryRestoreReport> {
            Box::pin(async move {
                self.authority_reads.fetch_add(1, Ordering::AcqRel);
                if !self.authority_enabled.load(Ordering::Acquire) {
                    return Err(recovery_error(ProjectSessionErrorCode::Unsupported));
                }
                if request.project != self.manifest.project_id
                    || request.expected_published_revision != ProjectRevision::new(7)
                    || request.expected_cursor != self.cursor
                    || request.before_cursor == self.cursor
                    || request.first_seq != 1
                    || request.segment_count != 1
                    || request.trailing_bytes != 0
                {
                    return Err(recovery_error(ProjectSessionErrorCode::RevisionConflict));
                }
                Ok(report())
            })
        }
        fn manifest(&self) -> &db::ProjectManifest {
            &self.manifest
        }
        fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
            Ok(Some(self.cursor))
        }
        fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
            Ok(self.cursor)
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<cell_project::ProjectExplorerSnapshot, ProjectSessionPortError> {
            Ok(cell_project::ProjectExplorerSnapshot {
                project_id: self.manifest.project_id,
                generation: 7,
                entries: vec![],
            })
        }
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
            Ok(ProjectHistoryState {
                can_undo: true,
                can_redo: false,
                undo_len: 2,
                redo_len: 0,
            })
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            Ok(db::ResourceCatalog::new(
                self.manifest.project_id,
                "Fixture",
            ))
        }
        fn query_assets(
            &self,
            query: ProjectAssetQuery,
        ) -> ProjectSessionFuture<'_, cell_project::ProjectAssetPage> {
            Box::pin(async move {
                Ok(cell_project::ProjectAssetPage {
                    schema_version: query.schema_version,
                    project: self.manifest.project_id,
                    project_revision: ProjectRevision::new(7),
                    next_cursor: None,
                    assets: vec![cell_project::AuthorizedAssetEntry {
                        asset: self.asset,
                        kind: db::AssetKind::Blueprint,
                        display_name: "private display name".into(),
                        relative_path: db::AssetPath::new("private.bp").unwrap(),
                        saved_revision: None,
                    }],
                })
            })
        }
        fn session_author_image(
            &self,
            project: db::ProjectId,
            asset: db::AssetId,
            published: ProjectRevision,
            cursor: ProjectEditCursor,
            _: u64,
        ) -> Result<cell_project::ProjectSessionAuthorImage, ProjectSessionPortError> {
            if project != self.manifest.project_id
                || asset != self.asset
                || published != ProjectRevision::new(7)
                || cursor != self.cursor
            {
                return Err(recovery_error(ProjectSessionErrorCode::RevisionConflict));
            }
            Ok(cell_project::ProjectSessionAuthorImage {
                project,
                asset,
                published_revision: published,
                cursor,
                document: cell_project::ProjectWorkingCopy {
                    domain: "fixture.domain".into(),
                    revision: 2,
                    bytes: b"private author body".to_vec().into(),
                    dirty: true,
                },
            })
        }
        fn query_domain(
            &self,
            query: ProjectDomainQuery,
        ) -> ProjectSessionFuture<'_, cell_project::ProjectDomainView> {
            Box::pin(async move {
                self.domain_reads.fetch_add(1, Ordering::AcqRel);
                Ok(cell_project::ProjectDomainView {
                    project: self.manifest.project_id,
                    asset: query.asset,
                    project_revision: ProjectRevision::new(7),
                    document_revision: if self.corrupt_domain { 100 } else { 2 },
                    dirty: true,
                    read_only: false,
                    schema: cell_project::ProjectDomainSchema {
                        schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
                        domain: "fixture.domain".parse().unwrap(),
                        operations: vec![],
                    },
                    snapshot: cell_semantics::SemanticSnapshot::new(
                        "fixture.domain".parse().unwrap(),
                        2,
                    ),
                })
            })
        }
    }
    impl ProjectSessionAdapterPort for Provider {
        fn register_domain_adapter(
            &self,
            _: Arc<dyn cell_project::ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            Ok(())
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            Ok(1)
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            Ok(vec!["fixture.domain".into()])
        }
    }
    impl ProjectSessionCommandPort for Provider {
        fn execute_command<'a>(
            &'a self,
            _: cell_project::ProjectCommand,
            _: String,
        ) -> ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
            unsupported()
        }
    }
    impl ProjectSessionExternalPort for Provider {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            unsupported()
        }
    }
    fn fixture(corrupt_domain: bool) -> (Arc<Provider>, RecoveryRead) {
        let mut ids = SequenceIdGenerator::new(98_000_000);
        let project = ids.generate();
        let provider = Arc::new(Provider {
            manifest: db::ProjectManifest::new(project, "Fixture"),
            cursor: ProjectEditCursor {
                session: ids.generate(),
                seq: 2,
            },
            asset: ids.generate(),
            corrupt_domain,
            domain_reads: AtomicUsize::new(0),
            authority_enabled: AtomicBool::new(false),
            authority_reads: AtomicUsize::new(0),
        });
        let proof = RecoveryReconciliationProof {
            project,
            source_generation: 7,
            before_cursor: Some(ProjectEditCursor {
                session: ids.generate(),
                seq: 0,
            }),
            expected_cursor: provider.cursor,
            base_head: db::BlobId::for_bytes(b"before Head"),
            first_seq: 1,
            segment_count: 1,
            trailing_bytes: 0,
        };
        let read = RecoveryRead {
            request: RecoveryVerificationRequest {
                project,
                session: provider.clone(),
                binding_generation: 3,
                proof,
            },
            evidence: RecoveryEvidence::Unknown,
        };
        (provider, read)
    }
    fn report() -> RecoveryRestoreReport {
        RecoveryRestoreReport {
            restored_through_seq: 2,
            saved_through_seq: 0,
            recovery_synced_seq: 2,
            frame_count: 2,
            ignored_tail_bytes: 0,
        }
    }

    #[test]
    fn unknown_reconciliation_requires_core_authority_after_authorized_domain_read() {
        let (provider, read) = fixture(false);
        let result = pollster::block_on(verify_recovery_read(read, None));
        assert!(
            matches!(result, Err(error) if error.code() == ProjectSessionErrorCode::Unsupported)
        );
        assert_eq!(provider.domain_reads.load(Ordering::Acquire), 1);
        assert_eq!(provider.authority_reads.load(Ordering::Acquire), 1);
    }
    #[test]
    fn authoritative_unknown_result_verifies_original_materialized_lease_without_replay() {
        let (provider, read) = fixture(false);
        provider.authority_enabled.store(true, Ordering::Release);
        let verified = pollster::block_on(verify_recovery_read(read.clone(), None)).unwrap();
        assert_eq!(verified.cursor, read.request.proof.expected_cursor);
        assert_eq!(verified.report.unwrap(), report());
        assert!(!verified.install_requested);
        assert_eq!(provider.authority_reads.load(Ordering::Acquire), 1);
    }
    #[test]
    fn corrupt_domain_projection_cannot_become_a_verified_recovery() {
        let (_, mut read) = fixture(true);
        read.evidence = RecoveryEvidence::Applied(report());
        let result = pollster::block_on(verify_recovery_read(read, None));
        assert!(
            matches!(result, Err(error) if error.code() == ProjectSessionErrorCode::RevisionConflict)
        );
    }
    #[test]
    fn foreign_session_high_sequence_is_not_a_recovered_cursor() {
        let (_, mut read) = fixture(false);
        read.request.proof.expected_cursor.session =
            SequenceIdGenerator::new(98_001_000).generate();
        read.evidence = RecoveryEvidence::Applied(report());
        let result = pollster::block_on(verify_recovery_read(read, None));
        assert!(
            matches!(result, Err(error) if error.code() == ProjectSessionErrorCode::RevisionConflict)
        );
    }
}
