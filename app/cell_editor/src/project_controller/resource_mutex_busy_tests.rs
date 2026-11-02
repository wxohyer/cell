//! Real Desktop resource guard, original Accepted result, production documents
//! and real Inspector widgets. This gate never returns a fabricated Busy.
use super::*;
use crate::blueprint_actions::BlueprintPresentationState;
use std::sync::Condvar;

pub(in super::super) struct RootReadGate {
    project: db::ProjectId,
    asset: AssetId,
    cursor: ProjectEditCursor,
    token: ProjectResourceMutexTestToken,
    armed: AtomicBool,
    requested: Mutex<bool>,
    changed: Condvar,
    errors: Mutex<Vec<ProjectSessionErrorCode>>,
}
impl RootReadGate {
    pub(in super::super) fn before_read(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        cursor: ProjectEditCursor,
    ) {
        if (project, asset, cursor) != (self.project, self.asset, self.cursor)
            || !self.armed.swap(false, Ordering::SeqCst)
        {
            return;
        }
        *self.requested.lock().unwrap() = true;
        self.changed.notify_all();
        self.token.wait_entered(Duration::from_secs(5)).expect(
            "the real Desktop resource guard must enter before releasing the original root read",
        );
    }
    pub(in super::super) fn observe(
        &self,
        cursor: ProjectEditCursor,
        result: &Result<ProjectAuthorRootLease, ProjectSessionPortError>,
    ) {
        if cursor == self.cursor
            && let Err(error) = result
        {
            self.errors.lock().unwrap().push(error.code());
        }
    }
    fn wait_requested(&self) {
        let state = self.requested.lock().unwrap();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(5), |r| !*r)
            .unwrap();
        assert!(
            *state,
            "the original post-Accepted root read must request the real gate"
        );
    }
}

fn base() -> std::path::PathBuf {
    std::env::var_os("CELL_RESOURCE_BUSY_QA_ROOT").map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-resourcebusy-20261102/qa-projects"))
}
fn input_state(
    panel: &ReferenceInspector,
    id: eui::WidgetId,
) -> (String, usize, Option<std::ops::Range<usize>>, bool) {
    panel
        .ui
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (
                input.text().into(),
                input.cursor(),
                input.selection_range(),
                input.is_focused(),
            )
        })
        .expect("original real TextInput must remain mounted")
}

#[test]
fn real_resource_mutex_reports_busy_for_root_old_lease_and_cursor_then_recovers() {
    let (_temp, controller, port, _session, asset, _node) = setup_busy_branch_in(&base());
    let inner = port.inner.clone();
    let before = inner.author_cursor().unwrap().unwrap();
    let history = inner.history_state().unwrap();
    let lease = controller
        .blueprint_author
        .root_lease
        .as_ref()
        .unwrap()
        .clone();
    let barrier = ProjectResourceMutexTestBarrier::new(inner.manifest().project_id);
    let token = barrier.token();
    let worker_session = inner.clone();
    let worker = std::thread::spawn(move || worker_session.hold_resource_mutex_for_test(&token));
    barrier.wait_entered(Duration::from_secs(5)).unwrap();
    assert_eq!(inner.access_mode().unwrap(), ProjectAccessMode::Writable);
    let root_error = inner
        .session_author_root_lease(
            lease.project(),
            asset,
            lease.published_revision(),
            before,
            32 << 20,
        )
        .unwrap_err();
    let lease_error = inner.validate_author_root_lease(&lease).unwrap_err();
    let cursor_error = inner.author_cursor().unwrap_err();
    assert_eq!(
        (root_error.code(), lease_error.code(), cursor_error.code()),
        (
            ProjectSessionErrorCode::Busy,
            ProjectSessionErrorCode::Busy,
            ProjectSessionErrorCode::Busy
        )
    );
    assert_eq!(barrier.observation(), (true, false, false));
    println!(
        "S2_REAL_MUTEX_CORE entered=true root={root_error:?} old_lease={lease_error:?} cursor={cursor_error:?} access=Writable"
    );
    barrier.release();
    worker.join().unwrap().unwrap();
    assert_eq!(barrier.observation(), (true, true, false));
    inner.validate_author_root_lease(&lease).unwrap();
    assert_eq!(inner.author_cursor().unwrap(), Some(before));
    assert_eq!(inner.history_state().unwrap(), history);
}

#[derive(Clone, Copy)]
enum Continuation {
    Confirm,
    Cancel,
    Invalid,
}
fn real_widget_gap(continuation: Continuation) {
    let (_temp, mut controller, port, session, asset, node) = setup_busy_branch_in(&base());
    let mut panel = ReferenceInspector::new(&mut controller, node);
    let input = panel.title();
    let before = session.author_cursor().unwrap().unwrap();
    let accepts = port.accepts.load(Ordering::SeqCst);
    let original_lease = controller
        .blueprint_author
        .root_lease
        .as_ref()
        .unwrap()
        .clone();
    let expected = ProjectEditCursor {
        session: before.session,
        seq: before.seq + 1,
    };
    let barrier = ProjectResourceMutexTestBarrier::new(session.manifest().project_id);
    let gate = Arc::new(RootReadGate {
        project: session.manifest().project_id,
        asset,
        cursor: expected,
        token: barrier.token(),
        armed: AtomicBool::new(true),
        requested: Mutex::new(false),
        changed: Condvar::new(),
        errors: Mutex::new(Vec::new()),
    });
    *port.resource_root_gate.lock().unwrap() = Some(gate.clone());
    let worker_gate = gate.clone();
    let worker_session = port.inner.clone();
    let token = barrier.token();
    let worker = std::thread::spawn(move || {
        worker_gate.wait_requested();
        worker_session.hold_resource_mutex_for_test(&token)
    });
    panel.replace_text(input, "resource mutex accepted N");
    panel.enter();
    let request = panel.dispatch(&mut controller);
    // M is local input while N is accepted but the original root read has not
    // delivered. No injected Accepted/Busy or replacement command is involved.
    panel.replace_text(input, "resource mutex draft M");
    let draft = panel.rows.draft_observation_for_test();
    let text = input_state(&panel, input);
    let removed = panel.rows.work().rows_removed;
    let deadline = Instant::now() + Duration::from_secs(5);
    while port
        .accepted_receipts
        .lock()
        .unwrap()
        .last()
        .is_none_or(|r| r.to != expected)
        || controller.blueprint_edit_context().is_some()
    {
        if let Some(outcome) = controller.poll_async() {
            panel.consume(&outcome);
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        assert!(
            Instant::now() < deadline,
            "actual Accepted/read gap not reached"
        );
        std::thread::yield_now();
    }
    barrier.wait_entered(Duration::from_secs(5)).unwrap();
    let receipt = port
        .accepted_receipts
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(receipt.from, before);
    assert_eq!(receipt.to, expected);
    let root_error = port
        .inner
        .session_author_root_lease(
            original_lease.project(),
            asset,
            original_lease.published_revision(),
            expected,
            32 << 20,
        )
        .unwrap_err();
    let lease_error = port
        .inner
        .validate_author_root_lease(&original_lease)
        .unwrap_err();
    let cursor_error = port.inner.author_cursor().unwrap_err();
    assert_eq!(
        (root_error.code(), lease_error.code(), cursor_error.code()),
        (
            ProjectSessionErrorCode::Busy,
            ProjectSessionErrorCode::Busy,
            ProjectSessionErrorCode::Busy
        )
    );
    let state = controller.blueprint_presentation_state();
    panel.sync(&mut controller);
    println!(
        "S2_REAL_MUTEX_WIDGET request={request} command={} from={:?} to={:?} state={state:?} entered={:?} rows_removed_before={removed} rows_removed_after={} root_errors={:?} widget={input:?}",
        receipt.command_id,
        receipt.from,
        receipt.to,
        barrier.observation(),
        panel.rows.work().rows_removed,
        gate.errors.lock().unwrap()
    );
    assert_eq!(
        panel.title(),
        input,
        "actual Busy must preserve the exact mounted field"
    );
    assert_eq!(
        input_state(&panel, input),
        text,
        "text/cursor/selection/focus retained"
    );
    assert_eq!(
        panel.rows.draft_observation_for_test(),
        draft,
        "FieldKey/baseline/Draft lease retained"
    );
    assert_eq!(panel.rows.work().rows_removed, removed);
    assert_eq!(state, BlueprintPresentationState::BusySuspended);
    assert!(controller.blueprint_presentation_context().is_none());
    assert!(
        panel.views.inspector_snapshot().is_none(),
        "Busy cannot publish a new snapshot"
    );
    assert!(
        panel.views.operation_owner_context().is_none(),
        "Busy issues no author baseline"
    );
    panel.enter();
    assert!(
        panel.views.take_edit_actions().is_empty(),
        "Busy confirmation is not queued"
    );
    assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 1);
    assert_eq!(
        port.busy_hits.load(Ordering::SeqCst),
        0,
        "legacy fake Busy gate must remain unused"
    );
    assert!(
        gate.errors
            .lock()
            .unwrap()
            .contains(&ProjectSessionErrorCode::Busy)
    );
    assert_eq!(
        barrier.observation(),
        (true, false, false),
        "UI sync must not block until the guard times out"
    );
    barrier.release();
    worker.join().unwrap().unwrap();
    *port.resource_root_gate.lock().unwrap() = None;
    port.inner
        .validate_author_root_lease(&original_lease)
        .unwrap();
    assert_eq!(
        port.inner.author_cursor().unwrap(),
        Some(expected),
        "M made no author mutation"
    );
    let n_history = port.inner.history_state().unwrap();

    if matches!(continuation, Continuation::Invalid) {
        let accepted = controller
            .blueprint_author
            .accepted_presentation
            .clone()
            .expect("real original Accepted presentation proof");
        for field in ["binding", "view", "source"] {
            let mut stale = accepted.clone();
            match field {
                "binding" => stale.binding += 1,
                "view" => stale.view += 1,
                "source" => stale.source = std::sync::Weak::new(),
                _ => unreachable!(),
            }
            controller.blueprint_author.accepted_presentation = Some(stale);
            assert_eq!(
                controller.blueprint_presentation_state(),
                BlueprintPresentationState::Invalid,
                "foreign {field}"
            );
        }
        controller.blueprint_author.accepted_presentation = Some(accepted);
        for code in [
            ProjectSessionErrorCode::PermissionDenied,
            ProjectSessionErrorCode::RevisionConflict,
        ] {
            *port.lease_validation_error.lock().unwrap() = Some(code);
            assert_eq!(
                controller.blueprint_presentation_state(),
                BlueprintPresentationState::Invalid
            );
        }
        *port.lease_validation_error.lock().unwrap() = None;
        port.presentation_read_only.store(true, Ordering::SeqCst);
        assert_eq!(
            controller.blueprint_presentation_state(),
            BlueprintPresentationState::Invalid
        );
        port.presentation_read_only.store(false, Ordering::SeqCst);
        let bound = controller.session.take();
        controller.session = Some(port.inner.clone());
        assert_eq!(
            controller.blueprint_presentation_state(),
            BlueprintPresentationState::Invalid,
            "a different real Session handle cannot borrow the old proof"
        );
        controller.session = bound;
        *port.lease_validation_error.lock().unwrap() =
            Some(ProjectSessionErrorCode::PermissionDenied);
        panel.sync(&mut controller);
        assert!(
            panel.rows.work().rows_removed > removed,
            "terminal denial retires existing rows/Draft"
        );
        assert!(panel.rows.draft_observation_for_test().is_empty());
        assert_eq!(port.inner.author_cursor().unwrap(), Some(expected));
        assert_eq!(port.inner.history_state().unwrap(), n_history);
        return;
    }
    // Only the original success/ACK successor path may renew the Draft lease.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(outcome) = controller.poll_async() {
            panel.consume(&outcome);
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        panel.sync(&mut controller);
        if controller
            .blueprint_snapshot()
            .is_some_and(|s| s.edit_cursor == Some(expected))
            && controller.blueprint_edit_context().is_some()
            && !controller.blueprint_author_admission_pending()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "original ACK/source qualification must recover"
        );
        std::thread::yield_now();
    }
    assert_eq!(panel.title(), input);
    assert_eq!(input_state(&panel, input).0, "resource mutex draft M");
    if matches!(continuation, Continuation::Confirm) {
        panel.replace_text(input, "resource mutex confirmed M");
        panel.enter();
        panel.dispatch(&mut controller);
        settle_busy_fixture(&mut controller);
        assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 2);
        assert_eq!(
            port.inner.author_cursor().unwrap().unwrap().seq,
            expected.seq + 1
        );
        assert_eq!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .title,
            "resource mutex confirmed M"
        );
    } else {
        // Escape cancellation is an App input intent, not a TextInput action.
        // Match CellEditor::update's normalized cancel/overlay boundary and call
        // the same production Inspector cancellation endpoint. Raw Widget Key
        // delivery alone never invokes Cancel (TextInput has no Escape action).
        let mut cancel_input = input::UiInputCollector::default();
        cancel_input.key_input(input::UiInputKey::Escape, true, false);
        cancel_input.key_input(input::UiInputKey::Escape, false, false);
        let frame = cancel_input.next_frame_with_delta(None, 0.);
        assert!(
            frame.cancel_requested(),
            "real normalized Escape must produce Cancel"
        );
        assert!(
            !panel.ui.runtime().scene().overlay_keyboard_owned(),
            "Cancel belongs to the focused Inspector, not an overlay"
        );
        let handled =
            if frame.cancel_requested() && !panel.ui.runtime().scene().overlay_keyboard_owned() {
                panel.rows.cancel_focused_draft(&mut panel.ui, &panel.views)
            } else {
                false
            };
        assert!(
            handled,
            "production Cancel must handle the actual focused field"
        );
        assert!(panel.views.take_edit_actions().is_empty());
        panel.sync(&mut controller);
        assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 1);
        assert_eq!(port.inner.author_cursor().unwrap(), Some(expected));
        assert_eq!(port.inner.history_state().unwrap(), n_history);
        assert_eq!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .title,
            "resource mutex accepted N"
        );
        assert_eq!(
            input_state(&panel, input).0,
            "resource mutex accepted N",
            "Cancel restores the actual qualified N value"
        );
        assert!(
            panel
                .rows
                .draft_observation_for_test()
                .iter()
                .all(|(_, lease, _)| lease.is_none()),
            "Cancel retires the local Draft lease"
        );
    }
    println!(
        "S2_REAL_MUTEX_FINISH original_command={} request={request} final_cursor={:?} accepts={} guard={:?}",
        receipt.command_id,
        port.inner.author_cursor().unwrap(),
        port.accepts.load(Ordering::SeqCst) - accepts,
        barrier.observation()
    );
}
#[test]
fn real_resource_mutex_keeps_inspector_draft_then_confirm_once() {
    real_widget_gap(Continuation::Confirm);
}
#[test]
fn real_resource_mutex_keeps_inspector_draft_then_cancel_zero() {
    real_widget_gap(Continuation::Cancel);
}
#[test]
fn real_resource_mutex_invalid_source_denial_conflict_readonly_and_session_retire() {
    real_widget_gap(Continuation::Invalid);
}
