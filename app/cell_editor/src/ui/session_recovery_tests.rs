use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectCommand, ProjectCommandResult, ProjectDomainAdapter, ProjectEditSessionId,
    ProjectExplorerSnapshot, ProjectHistoryState, ProjectSessionAdapterPort,
    ProjectSessionCommandPort, ProjectSessionExternalPort, ProjectSessionFuture,
    ProjectSessionQueryPort,
};
use cell_storage::VirtualPath;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, AtomicUsize},
    mpsc,
};
use std::time::{Duration, Instant};

type Gate = (mpsc::Sender<()>, mpsc::Receiver<()>);
struct Session {
    manifest: db::ProjectManifest,
    generation: AtomicU64,
    read_only: AtomicBool,
    cursor: Mutex<ProjectEditCursor>,
    candidates: Mutex<Vec<RecoveryCandidate>>,
    discovery_error: Mutex<Option<ProjectSessionPortError>>,
    restore_error: Mutex<Option<ProjectSessionPortError>>,
    discovery_gate: Mutex<Option<Gate>>,
    restore_gate: Mutex<Option<Gate>>,
    queries: AtomicUsize,
    restores: AtomicUsize,
    restored_paths: Mutex<Vec<Vec<VirtualPath>>>,
}
fn wait_gate(gate: &Mutex<Option<Gate>>) {
    let gate = gate.lock().unwrap().take();
    if let Some((entered, release)) = gate {
        entered.send(()).unwrap();
        release
            .recv_timeout(Duration::from_secs(4))
            .expect("test gate not released");
    }
}
fn error(code: ProjectSessionErrorCode) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "fixture", "private body: NEVER_SHOW_THIS")
}
fn unsupported<T>() -> ProjectSessionFuture<'static, T> {
    Box::pin(async { Err(error(ProjectSessionErrorCode::Unsupported)) })
}
impl ProjectSessionQueryPort for Session {
    fn manifest(&self) -> &db::ProjectManifest {
        &self.manifest
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        Ok(if self.read_only.load(Ordering::Acquire) {
            ProjectAccessMode::ReadOnly
        } else {
            ProjectAccessMode::Writable
        })
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        Ok(ProjectExplorerSnapshot {
            project_id: self.manifest.project_id,
            generation: self.generation.load(Ordering::Acquire),
            entries: vec![],
        })
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        Ok(Some(*self.cursor.lock().unwrap()))
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(Default::default())
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        Ok(db::ResourceCatalog::new(
            self.manifest.project_id,
            "Fixture",
        ))
    }
    fn recovery_candidates(&self) -> ProjectSessionFuture<'_, Vec<RecoveryCandidate>> {
        Box::pin(async move {
            self.queries.fetch_add(1, Ordering::AcqRel);
            wait_gate(&self.discovery_gate);
            if let Some(error) = self.discovery_error.lock().unwrap().take() {
                return Err(error);
            }
            Ok(self.candidates.lock().unwrap().clone())
        })
    }
}
impl ProjectSessionAdapterPort for Session {
    fn register_domain_adapter(
        &self,
        _: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        Ok(())
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(0)
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(vec![])
    }
}
impl ProjectSessionCommandPort for Session {
    fn execute_command<'a>(
        &'a self,
        _: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        unsupported()
    }
    fn restore_session_recovery(
        &self,
        paths: Vec<VirtualPath>,
    ) -> ProjectSessionFuture<'_, RecoveryRestoreReport> {
        Box::pin(async move {
            self.restores.fetch_add(1, Ordering::AcqRel);
            self.restored_paths.lock().unwrap().push(paths);
            wait_gate(&self.restore_gate);
            if let Some(error) = self.restore_error.lock().unwrap().take() {
                return Err(error);
            }
            *self.cursor.lock().unwrap() = ProjectEditCursor {
                session: self.candidates.lock().unwrap()[0].session,
                seq: 4,
            };
            Ok(RecoveryRestoreReport {
                restored_through_seq: 4,
                saved_through_seq: 0,
                recovery_synced_seq: 4,
                frame_count: 4,
                ignored_tail_bytes: 0,
            })
        })
    }
}
impl ProjectSessionExternalPort for Session {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        unsupported()
    }
}
fn fixture(seed: u64) -> Arc<Session> {
    let mut ids = SequenceIdGenerator::new(seed.into());
    let project = ids.generate();
    let old_session = ids.generate::<ProjectEditSessionId>();
    let active_session = ids.generate();
    Arc::new(Session {
        manifest: db::ProjectManifest::new(project, "Fixture"),
        generation: AtomicU64::new(12),
        read_only: AtomicBool::new(false),
        cursor: Mutex::new(ProjectEditCursor {
            session: active_session,
            seq: 0,
        }),
        candidates: Mutex::new(vec![RecoveryCandidate {
            session: old_session,
            base_head: db::BlobId::for_bytes(b"private baseline"),
            paths: vec![
                VirtualPath::new(
                    cell_storage::StorageScheme::Project,
                    ".cell/recovery/private-name/0001.log",
                )
                .unwrap(),
                VirtualPath::new(
                    cell_storage::StorageScheme::Project,
                    ".cell/recovery/private-name/0002.log",
                )
                .unwrap(),
            ],
            first_seq: 1,
            last_seq: 4,
            trailing_bytes: 7,
            base_matches_current_head: true,
        }]),
        discovery_error: Mutex::new(None),
        restore_error: Mutex::new(None),
        discovery_gate: Mutex::new(None),
        restore_gate: Mutex::new(None),
        queries: AtomicUsize::new(0),
        restores: AtomicUsize::new(0),
        restored_paths: Mutex::new(vec![]),
    })
}
fn attach(prompt: &mut RecoveryPrompt, session: &Arc<Session>, generation: u64) {
    prompt.attach(
        session.manifest.project_id,
        session.clone(),
        false,
        generation,
    );
}
fn until(
    prompt: &mut RecoveryPrompt,
    done: impl Fn(&RecoveryPrompt) -> bool,
) -> Vec<RecoveryOutcome> {
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut outcomes = Vec::new();
    loop {
        outcomes.extend(prompt.poll());
        if done(prompt) {
            return outcomes;
        }
        assert!(
            Instant::now() < deadline,
            "recovery prompt task did not finish"
        );
        std::thread::yield_now();
    }
}
fn ready(prompt: &mut RecoveryPrompt) {
    until(prompt, |prompt| {
        prompt.proof.is_some() && !prompt.tasks.is_pending()
    });
    let root = prompt.take_root(&Theme::default()).unwrap();
    assert!(root.as_any().downcast_ref::<Modal>().unwrap().is_visible());
}
fn click(prompt: &mut RecoveryPrompt, source: WidgetId) -> bool {
    prompt.handle_action(&UiAction::new(source, UiActionKind::Activated))
}
fn gate(slot: &Mutex<Option<Gate>>) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (entered, wait_entered) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    *slot.lock().unwrap() = Some((entered, wait_release));
    (wait_entered, release)
}

#[test]
fn discovery_groups_segments_without_applying_and_only_explicit_restore_writes_once() {
    let session = fixture(97_010_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    assert_eq!(session.restores.load(Ordering::Acquire), 0);
    assert_eq!(prompt.candidates.len(), 1);
    let restore = prompt.actions.unwrap().restore;
    let (entered, release) = gate(&session.restore_gate);
    assert!(click(&mut prompt, restore));
    entered.recv_timeout(Duration::from_secs(4)).unwrap();
    assert!(
        click(&mut prompt, restore),
        "duplicate confirmation is consumed"
    );
    assert_eq!(session.restores.load(Ordering::Acquire), 1);
    release.send(()).unwrap();
    let outcomes = until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    assert!(
        matches!(&outcomes[..], [RecoveryOutcome::Restored { current: true, report, .. }] if report.frame_count == 4 && report.restored_through_seq == 4 && report.saved_through_seq == 0 && report.recovery_synced_seq == 4)
    );
    assert_eq!(
        session.restored_paths.lock().unwrap()[0],
        session.candidates.lock().unwrap()[0].paths
    );
    assert!(prompt.dismissed);
}

#[test]
fn stale_project_or_replaced_provider_cannot_confirm_an_old_modal() {
    let a = fixture(97_020_000);
    let b = fixture(97_030_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &a, 1);
    ready(&mut prompt);
    let stale_restore = prompt.actions.unwrap().restore;
    attach(&mut prompt, &b, 2);
    assert!(!click(&mut prompt, stale_restore));
    ready(&mut prompt);
    assert_eq!(a.restores.load(Ordering::Acquire), 0);
    assert_eq!(b.restores.load(Ordering::Acquire), 0);
    let replacement = fixture(97_030_000);
    let stale_restore = prompt.actions.unwrap().restore;
    attach(&mut prompt, &replacement, 2);
    assert!(
        !click(&mut prompt, stale_restore),
        "same project/generation still requires exact session handle"
    );
}

#[test]
fn a_foreign_project_handle_is_rejected_before_discovery_and_private_errors_are_not_exposed() {
    let a = fixture(97_040_000);
    let b = fixture(97_050_000);
    let mut prompt = RecoveryPrompt::new();
    prompt.attach(a.manifest.project_id, b.clone(), false, 1);
    let outcomes = until(&mut prompt, |prompt| {
        !prompt.tasks.is_pending() && !prompt.needs_discovery
    });
    assert!(matches!(
        &outcomes[..],
        [RecoveryOutcome::Failed {
            code: ProjectSessionErrorCode::InvalidTarget,
            project,
            session,
            ui_generation: 1,
            ..
        }] if *project == a.manifest.project_id
            && ProjectSessionHandle::ptr_eq(session, &(b.clone() as ProjectSessionHandle))
    ));
    assert_eq!(b.queries.load(Ordering::Acquire), 0);
    assert_eq!(b.restores.load(Ordering::Acquire), 0);
    assert!(!prompt.status.contains("NEVER_SHOW_THIS"));
}

#[test]
fn source_generation_author_cursor_and_fresh_candidate_are_rechecked_before_restore() {
    for change in 0..3 {
        let session = fixture(97_060_000 + change * 1000);
        let mut prompt = RecoveryPrompt::new();
        attach(&mut prompt, &session, 1);
        ready(&mut prompt);
        match change {
            0 => {
                session.generation.fetch_add(1, Ordering::AcqRel);
            }
            1 => {
                session.cursor.lock().unwrap().seq = 1;
            }
            _ => {
                session.candidates.lock().unwrap()[0].base_matches_current_head = false;
            }
        }
        let restore = prompt.actions.unwrap().restore;
        click(&mut prompt, restore);
        let outcomes = until(&mut prompt, |prompt| !prompt.tasks.is_pending());
        assert!(matches!(
            &outcomes[..],
            [RecoveryOutcome::Failed {
                code: ProjectSessionErrorCode::RevisionConflict,
                may_have_applied: false,
                ..
            }]
        ));
        assert_eq!(session.restores.load(Ordering::Acquire), 0);
        assert_eq!(
            prompt.candidates.len(),
            1,
            "failed precondition keeps candidate metadata"
        );
    }
}

#[test]
fn readonly_ui_and_backend_permission_downgrade_disallow_restore() {
    let session = fixture(97_070_000);
    let mut prompt = RecoveryPrompt::new();
    prompt.attach(session.manifest.project_id, session.clone(), true, 1);
    ready(&mut prompt);
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    assert!(!prompt.tasks.is_pending());
    assert_eq!(session.restores.load(Ordering::Acquire), 0);
    prompt.attach(session.manifest.project_id, session.clone(), false, 1);
    prompt.take_root(&Theme::default());
    session.read_only.store(true, Ordering::Release);
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    let outcomes = until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    assert!(matches!(
        &outcomes[..],
        [RecoveryOutcome::Failed {
            code: ProjectSessionErrorCode::ReadOnly,
            ..
        }]
    ));
    assert_eq!(session.restores.load(Ordering::Acquire), 0);
}

#[test]
fn scope_switch_during_revalidation_retires_unissued_write_but_retains_candidates() {
    let a = fixture(97_080_000);
    let b = fixture(97_090_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &a, 1);
    ready(&mut prompt);
    let (entered, release) = gate(&a.discovery_gate);
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    entered.recv_timeout(Duration::from_secs(4)).unwrap();
    attach(&mut prompt, &b, 2);
    release.send(()).unwrap();
    let outcomes = until(&mut prompt, |prompt| {
        prompt.proof.is_some() && !prompt.tasks.is_pending()
    });
    assert!(outcomes.iter().any(|outcome| matches!(outcome, RecoveryOutcome::Failed { project, code: ProjectSessionErrorCode::Cancelled, current: false, .. } if *project == a.manifest.project_id)));
    assert_eq!(a.restores.load(Ordering::Acquire), 0);
    assert_eq!(a.candidates.lock().unwrap().len(), 1);
}

#[test]
fn a_late_success_after_project_switch_is_delivered_for_the_original_session_once() {
    let a = fixture(97_100_000);
    let b = fixture(97_110_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &a, 1);
    ready(&mut prompt);
    let (entered, release) = gate(&a.restore_gate);
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    entered.recv_timeout(Duration::from_secs(4)).unwrap();
    attach(&mut prompt, &b, 2);
    release.send(()).unwrap();
    let outcomes = until(&mut prompt, |prompt| {
        prompt.proof.is_some() && !prompt.tasks.is_pending()
    });
    assert!(outcomes.iter().any(|outcome| matches!(outcome, RecoveryOutcome::Restored { project, session, ui_generation: 1, current: false, .. }
        if *project == a.manifest.project_id && ProjectSessionHandle::ptr_eq(session, &(a.clone() as ProjectSessionHandle)))));
    assert!(prompt.poll().is_empty());
    assert_eq!(b.restores.load(Ordering::Acquire), 0);
}

#[test]
fn rejected_corrupt_restore_keeps_candidates_and_original_group_paths_without_auto_retry() {
    let session = fixture(97_120_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    let before = session.candidates.lock().unwrap().clone();
    *session.restore_error.lock().unwrap() = Some(error(ProjectSessionErrorCode::RecoveryRequired));
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    let outcomes = until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    assert!(matches!(
        &outcomes[..],
        [RecoveryOutcome::Failed {
            may_have_applied: false,
            code: ProjectSessionErrorCode::RecoveryRequired,
            ..
        }]
    ));
    assert_eq!(prompt.candidates, before);
    assert_eq!(*session.candidates.lock().unwrap(), before);
    assert!(!prompt.status.contains("NEVER_SHOW_THIS"));
    for _ in 0..5 {
        prompt.poll();
    }
    assert_eq!(session.restores.load(Ordering::Acquire), 1);
}

#[test]
fn discovery_busy_and_task_spawn_failure_preserve_existing_choices() {
    let session = fixture(97_130_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    let before = prompt.candidates.clone();
    *session.discovery_error.lock().unwrap() = Some(error(ProjectSessionErrorCode::Busy));
    let refresh = prompt.actions.unwrap().refresh;
    click(&mut prompt, refresh);
    let outcomes = until(&mut prompt, |prompt| {
        !prompt.tasks.is_pending() && !prompt.needs_discovery
    });
    assert!(matches!(
        &outcomes[..],
        [RecoveryOutcome::Failed {
            code: ProjectSessionErrorCode::Busy,
            ..
        }]
    ));
    assert_eq!(prompt.candidates, before);
    prompt.tasks = ProjectTaskHost::with_spawner(Arc::new(|_, _| {
        Err(std::io::Error::other("private spawn detail"))
    }));
    prompt.needs_discovery = true;
    let outcomes = prompt.poll();
    assert!(matches!(
        &outcomes[..],
        [RecoveryOutcome::Failed {
            code: ProjectSessionErrorCode::Internal,
            may_have_applied: false,
            ..
        }]
    ));
    assert_eq!(prompt.candidates, before);
}

#[test]
fn an_unknown_write_is_not_reconfirmed_after_an_ui_generation_switch() {
    let session = fixture(97_140_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    *session.restore_error.lock().unwrap() =
        Some(error(ProjectSessionErrorCode::StorageUnavailable));
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    let outcomes = until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    assert!(matches!(
        &outcomes[..],
        [RecoveryOutcome::Failed {
            may_have_applied: true,
            ..
        }]
    ));
    attach(&mut prompt, &session, 2);
    ready(&mut prompt);
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    assert_eq!(session.restores.load(Ordering::Acquire), 1);
    assert!(!prompt.tasks.is_pending());
}

#[test]
fn later_during_refresh_stays_deferred_and_does_not_delete_or_restore_logs() {
    let session = fixture(97_150_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    let before = prompt.candidates.clone();
    let ids = prompt.actions.unwrap();
    let (entered, release) = gate(&session.discovery_gate);
    click(&mut prompt, ids.refresh);
    prompt.poll();
    entered.recv_timeout(Duration::from_secs(4)).unwrap();
    click(&mut prompt, ids.later);
    release.send(()).unwrap();
    let outcomes = until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    assert!(
        outcomes
            .iter()
            .any(|outcome| matches!(outcome, RecoveryOutcome::Later { .. }))
    );
    assert!(
        prompt.dismissed,
        "a late read must not reopen a deferred chooser"
    );
    assert_eq!(prompt.candidates, before);
    assert_eq!(*session.candidates.lock().unwrap(), before);
    assert_eq!(session.restores.load(Ordering::Acquire), 0);
}

#[test]
fn only_eligible_groups_are_offered_and_summaries_reveal_no_paths_or_body() {
    let session = fixture(97_160_000);
    let mut invalid = session.candidates.lock().unwrap()[0].clone();
    invalid.base_matches_current_head = false;
    session.candidates.lock().unwrap().push(invalid);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    assert_eq!(prompt.candidates.len(), 1);
    let summary = candidate_summary(0, &prompt.candidates[0]);
    assert!(summary.contains("2 段日志"));
    assert!(!summary.contains("private-name"));
    assert!(!summary.contains("private baseline"));
    assert!(!summary.contains(&prompt.candidates[0].session.to_string()));
}

#[test]
fn completion_waker_notifies_the_shell_without_consuming_the_receipt() {
    let session = fixture(97_170_000);
    let mut prompt = RecoveryPrompt::new();
    let (notified, notification) = mpsc::channel();
    prompt.set_waker(Arc::new(move || {
        notified.send(()).unwrap();
    }));
    attach(&mut prompt, &session, 1);
    prompt.poll();
    notification.recv_timeout(Duration::from_secs(4)).unwrap();
    assert!(prompt.tasks.is_pending());
    ready(&mut prompt);
    assert_eq!(session.restores.load(Ordering::Acquire), 0);
}

#[test]
fn issued_restore_blocks_authoring_until_exact_original_session_reconciliation() {
    let session = fixture(97_180_000);
    let other = fixture(97_190_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    let (entered, release) = gate(&session.restore_gate);
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    entered.recv_timeout(Duration::from_secs(4)).unwrap();
    assert!(prompt.blocks_authoring());
    prompt.detach();
    assert!(
        prompt.blocks_authoring(),
        "detaching cannot retire an issued restore"
    );
    release.send(()).unwrap();
    let outcomes = until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    assert!(matches!(
        &outcomes[..],
        [RecoveryOutcome::Restored { current: false, .. }]
    ));
    assert!(
        prompt.blocks_authoring(),
        "receipt consumption alone cannot unblock lifecycle"
    );
    let handle: ProjectSessionHandle = session.clone();
    let other_handle: ProjectSessionHandle = other.clone();
    assert!(!prompt.reconcile_after_authorized_refresh(session.manifest.project_id, &handle, 2));
    assert!(!prompt.reconcile_after_authorized_refresh(
        session.manifest.project_id,
        &other_handle,
        1
    ));
    assert!(!prompt.reconcile_after_authorized_refresh(other.manifest.project_id, &handle, 1));
    assert!(prompt.blocks_authoring());
    // Stand in for the shell's completed authorized refresh of the originating session.
    assert_eq!(session.author_cursor().unwrap().unwrap().seq, 4);
    assert!(prompt.reconcile_after_authorized_refresh(session.manifest.project_id, &handle, 1));
    assert!(!prompt.blocks_authoring());
    assert!(!prompt.reconcile_after_authorized_refresh(session.manifest.project_id, &handle, 1));
}

#[test]
fn unknown_restore_stays_blocked_across_attach_detach_and_candidate_refresh() {
    let session = fixture(97_200_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    *session.restore_error.lock().unwrap() =
        Some(error(ProjectSessionErrorCode::StorageUnavailable));
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    let outcomes = until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    assert!(matches!(
        &outcomes[..],
        [RecoveryOutcome::Failed {
            may_have_applied: true,
            ..
        }]
    ));
    assert!(prompt.blocks_authoring());
    prompt.detach();
    attach(&mut prompt, &session, 2);
    ready(&mut prompt);
    assert!(prompt.blocks_authoring());
    let refresh = prompt.actions.unwrap().refresh;
    click(&mut prompt, refresh);
    until(&mut prompt, |prompt| {
        !prompt.tasks.is_pending() && !prompt.needs_discovery
    });
    assert!(
        prompt.blocks_authoring(),
        "candidate discovery is not write-result reconciliation"
    );
    let handle: ProjectSessionHandle = session.clone();
    assert!(!prompt.reconcile_after_authorized_refresh(session.manifest.project_id, &handle, 2));
    assert!(prompt.blocks_authoring());
    // The fixture backend has completed its atomic rejection; the shell now knows its state.
    assert_eq!(session.author_cursor().unwrap().unwrap().seq, 0);
    assert!(prompt.reconcile_after_authorized_refresh(session.manifest.project_id, &handle, 1));
    assert!(!prompt.blocks_authoring());
}

#[test]
fn readonly_ui_downgrade_during_revalidation_retires_unissued_confirmation() {
    let session = fixture(97_210_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    let (entered, release) = gate(&session.discovery_gate);
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    entered.recv_timeout(Duration::from_secs(4)).unwrap();
    prompt.attach(session.manifest.project_id, session.clone(), true, 1);
    release.send(()).unwrap();
    let outcomes = until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    assert!(matches!(
        &outcomes[..],
        [RecoveryOutcome::Failed {
            code: ProjectSessionErrorCode::Cancelled,
            may_have_applied: false,
            current: true,
            ..
        }]
    ));
    assert_eq!(session.restores.load(Ordering::Acquire), 0);
    assert!(!prompt.blocks_authoring());
}

#[test]
fn refreshed_candidate_list_invalidates_queued_actions_from_the_previous_root() {
    let session = fixture(97_220_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    let ids = prompt.actions.unwrap();
    session.candidates.lock().unwrap()[0].last_seq = 8;
    click(&mut prompt, ids.refresh);
    until(&mut prompt, |prompt| {
        !prompt.tasks.is_pending() && !prompt.needs_discovery
    });
    assert!(prompt.actions.is_none());
    assert!(!click(&mut prompt, ids.restore));
    assert_eq!(session.restores.load(Ordering::Acquire), 0);
    prompt.take_root(&Theme::default());
    assert_ne!(prompt.actions.unwrap().restore, ids.restore);
}

#[test]
fn frame_requests_are_bounded_and_theme_changes_replace_the_existing_modal_root() {
    let mut prompt = RecoveryPrompt::new();
    assert!(prompt.needs_frame());
    let root = prompt.take_root(&Theme::default()).unwrap();
    assert!(!root.as_any().downcast_ref::<Modal>().unwrap().is_visible());
    assert!(!prompt.needs_frame());
    assert!(prompt.take_root(&Theme::default()).is_none());
    prompt.invalidate_view();
    assert!(prompt.needs_frame());
    let next = prompt.take_root(&Theme::default()).unwrap();
    assert_ne!(root.id(), next.id());
    assert!(!prompt.needs_frame());
}

fn assert_root_does_not_fence_background(root: WidgetRef) {
    use eui::{ApplicationLayerHost, Button, UiInput, UiScene};
    assert!(!root.as_any().downcast_ref::<Modal>().unwrap().is_visible());
    let background = Button::new("Normal editor action");
    let background_id = background.id();
    let mut host = ApplicationLayerHost::new(Box::new(background));
    host.add_global_overlay(root).unwrap();
    let mut scene = UiScene::new(host);
    scene.update(math::Vec2::new(800., 600.), UiInput::default());
    assert_eq!(scene.navigation_modal_scope(), None);
    assert_eq!(
        scene.hit_test_widget(math::Vec2::new(2., 2.)),
        Some(background_id)
    );
}

#[test]
fn empty_discovery_before_during_and_after_query_has_no_modal_or_focus_fence() {
    let session = fixture(97_230_000);
    session.candidates.lock().unwrap().clear();
    let (entered, release) = gate(&session.discovery_gate);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    assert_root_does_not_fence_background(prompt.take_root(&Theme::default()).unwrap());
    prompt.poll();
    entered.recv_timeout(Duration::from_secs(4)).unwrap();
    assert!(prompt.tasks.is_pending());
    prompt.invalidate_view();
    assert_root_does_not_fence_background(prompt.take_root(&Theme::default()).unwrap());
    release.send(()).unwrap();
    let outcomes = until(&mut prompt, |prompt| {
        !prompt.tasks.is_pending() && !prompt.needs_discovery
    });
    assert!(outcomes.is_empty());
    assert_root_does_not_fence_background(prompt.take_root(&Theme::default()).unwrap());
    assert!(prompt.actions.is_none());
    assert!(!prompt.blocks_authoring());
    assert_eq!(session.restores.load(Ordering::Acquire), 0);
}

#[test]
fn discovery_errors_without_candidates_never_open_a_modal_or_block_authoring() {
    for (index, code) in [
        ProjectSessionErrorCode::Busy,
        ProjectSessionErrorCode::ReadOnly,
        ProjectSessionErrorCode::RevisionConflict,
        ProjectSessionErrorCode::Unsupported,
        ProjectSessionErrorCode::RecoveryRequired,
    ]
    .into_iter()
    .enumerate()
    {
        let session = fixture(97_240_000 + index as u64 * 1000);
        session.candidates.lock().unwrap().clear();
        *session.discovery_error.lock().unwrap() = Some(error(code));
        let mut prompt = RecoveryPrompt::new();
        attach(&mut prompt, &session, 1);
        let outcomes = until(&mut prompt, |prompt| {
            !prompt.tasks.is_pending() && !prompt.needs_discovery
        });
        assert!(
            matches!(&outcomes[..], [RecoveryOutcome::Failed { code: actual, may_have_applied: false, .. }] if *actual == code)
        );
        assert_root_does_not_fence_background(prompt.take_root(&Theme::default()).unwrap());
        assert!(!prompt.blocks_authoring());
        assert_eq!(session.restores.load(Ordering::Acquire), 0);
    }
}

#[test]
fn unknown_issued_restore_remains_explicit_when_rediscovery_has_no_candidates() {
    let session = fixture(97_250_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    *session.restore_error.lock().unwrap() =
        Some(error(ProjectSessionErrorCode::StorageUnavailable));
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    session.candidates.lock().unwrap().clear();
    prompt.take_root(&Theme::default());
    let refresh = prompt.actions.unwrap().refresh;
    click(&mut prompt, refresh);
    until(&mut prompt, |prompt| {
        !prompt.tasks.is_pending() && !prompt.needs_discovery
    });
    assert!(prompt.candidates.is_empty());
    let root = prompt.take_root(&Theme::default()).unwrap();
    assert!(root.as_any().downcast_ref::<Modal>().unwrap().is_visible());
    assert!(prompt.blocks_authoring());
    assert_eq!(session.restores.load(Ordering::Acquire), 1);
}

#[test]
fn reconciliation_request_is_metadata_only_suppresses_duplicates_and_never_retries_restore() {
    let session = fixture(97_260_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    let before = session.author_cursor().unwrap();
    let candidate = session.candidates.lock().unwrap()[0].clone();
    *session.restore_error.lock().unwrap() =
        Some(error(ProjectSessionErrorCode::StorageUnavailable));
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    prompt.take_root(&Theme::default());
    let reconcile = prompt.actions.unwrap().reconcile;
    assert!(click(&mut prompt, reconcile));
    assert!(click(&mut prompt, reconcile));
    let outcomes = prompt.poll();
    let proof = match &outcomes[..] {
        [
            RecoveryOutcome::ReconcileRequested {
                project,
                session: handle,
                ui_generation: 1,
                proof,
                current: true,
            },
        ] => {
            assert_eq!(*project, session.manifest.project_id);
            assert!(ProjectSessionHandle::ptr_eq(
                handle,
                &(session.clone() as ProjectSessionHandle)
            ));
            proof.clone()
        }
        _ => panic!("exactly one metadata reconciliation request expected"),
    };
    assert_eq!(proof.before_cursor, before);
    assert_eq!(
        proof.expected_cursor,
        ProjectEditCursor {
            session: candidate.session,
            seq: candidate.last_seq
        }
    );
    assert_eq!(proof.source_generation, 12);
    assert_eq!(proof.base_head, candidate.base_head);
    assert_eq!(proof.segment_count, candidate.paths.len());
    assert!(!format!("{proof:?}").contains("private-name"));
    assert!(prompt.blocks_authoring());
    assert_eq!(session.restores.load(Ordering::Acquire), 1);
    let handle: ProjectSessionHandle = session.clone();
    assert!(!prompt.reconciliation_query_finished(session.manifest.project_id, &handle, 2));
    assert!(!prompt.request_reconciliation());
    assert!(prompt.reconciliation_query_finished(session.manifest.project_id, &handle, 1));
    assert!(
        prompt.blocks_authoring(),
        "an unresolved query cannot clear the write gate"
    );
    assert!(
        prompt.request_reconciliation(),
        "another explicit read request is allowed"
    );
    assert_eq!(session.restores.load(Ordering::Acquire), 1);
}

#[test]
fn applied_restore_keeps_reconciliation_visible_and_retryable_until_verified() {
    let session = fixture(97_265_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    let restore = prompt.actions.unwrap().restore;
    assert!(click(&mut prompt, restore));
    until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    assert!(prompt.dismissed && prompt.candidates.is_empty());
    assert!(prompt.blocks_authoring());
    let root = prompt.take_root(&Theme::default()).unwrap();
    assert!(root.as_any().downcast_ref::<Modal>().unwrap().is_visible());
    let actions = prompt.actions.unwrap();
    assert!(click(&mut prompt, actions.later));
    assert!(
        !prompt.deferred,
        "an unresolved restore cannot hide its read retry"
    );
    assert!(click(&mut prompt, actions.reconcile));
    let handle: ProjectSessionHandle = session.clone();
    assert!(prompt.reconciliation_query_finished(session.manifest.project_id, &handle, 1));
    let root = prompt.take_root(&Theme::default()).unwrap();
    assert!(root.as_any().downcast_ref::<Modal>().unwrap().is_visible());
    let retry = prompt.actions.unwrap().reconcile;
    assert!(click(&mut prompt, retry));
    assert_eq!(session.restores.load(Ordering::Acquire), 1);
    assert!(!prompt.reconcile_after_authorized_refresh(session.manifest.project_id, &handle, 2));
    assert!(prompt.blocks_authoring());
    assert!(prompt.reconcile_after_authorized_refresh(session.manifest.project_id, &handle, 1));
    assert!(!prompt.blocks_authoring());
    let root = prompt.take_root(&Theme::default()).unwrap();
    assert!(!root.as_any().downcast_ref::<Modal>().unwrap().is_visible());
}

#[test]
fn reconciliation_proof_requires_recovered_session_identity_and_materialized_image_generation() {
    let session = fixture(97_270_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &session, 1);
    ready(&mut prompt);
    let before = session.author_cursor().unwrap().unwrap();
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    let handle: ProjectSessionHandle = session.clone();
    let proof = prompt
        .reconciliation_proof(session.manifest.project_id, &handle, 1)
        .unwrap();
    assert!(!proof.matches_restored_cursor(ProjectEditCursor {
        session: before.session,
        seq: 1000
    }));
    assert!(!proof.matches_restored_cursor(ProjectEditCursor {
        session: proof.expected_cursor.session,
        seq: 3
    }));
    let mut image = cell_project::ProjectSessionAuthorImage {
        project: session.manifest.project_id,
        asset: SequenceIdGenerator::new(97_271_000).generate(),
        published_revision: cell_project::ProjectRevision::new(12),
        cursor: proof.expected_cursor,
        document: cell_project::ProjectWorkingCopy {
            domain: "metadata-test".into(),
            revision: 4,
            bytes: b"materialized image".to_vec().into(),
            dirty: true,
        },
    };
    assert!(proof.matches_materialized_author_image(&image));
    image.published_revision = cell_project::ProjectRevision::new(13);
    assert!(!proof.matches_materialized_author_image(&image));
    image.published_revision = cell_project::ProjectRevision::new(12);
    image.project = SequenceIdGenerator::new(97_272_000).generate();
    assert!(!proof.matches_materialized_author_image(&image));
    assert!(
        prompt.blocks_authoring(),
        "checking metadata alone is not acknowledgement"
    );
    assert!(prompt.reconcile_after_authorized_refresh(session.manifest.project_id, &handle, 1));
    assert!(
        prompt
            .reconciliation_proof(session.manifest.project_id, &handle, 1)
            .is_none()
    );
}

#[test]
fn reconciliation_request_after_scope_switch_targets_the_original_provider_and_generation() {
    let a = fixture(97_280_000);
    let b = fixture(97_290_000);
    let mut prompt = RecoveryPrompt::new();
    attach(&mut prompt, &a, 1);
    ready(&mut prompt);
    *a.restore_error.lock().unwrap() = Some(error(ProjectSessionErrorCode::StorageUnavailable));
    let restore = prompt.actions.unwrap().restore;
    click(&mut prompt, restore);
    until(&mut prompt, |prompt| !prompt.tasks.is_pending());
    attach(&mut prompt, &b, 2);
    assert!(prompt.request_reconciliation());
    let outcomes = prompt.poll();
    assert!(outcomes.iter().any(|outcome| matches!(outcome,
        RecoveryOutcome::ReconcileRequested { project, session, ui_generation: 1, current: false, .. }
        if *project == a.manifest.project_id && ProjectSessionHandle::ptr_eq(session, &(a.clone() as ProjectSessionHandle)))));
    until(&mut prompt, |prompt| {
        !prompt.tasks.is_pending() && !prompt.needs_discovery
    });
    assert_eq!(a.restores.load(Ordering::Acquire), 1);
    assert_eq!(b.restores.load(Ordering::Acquire), 0);
    assert!(prompt.blocks_authoring());
}
