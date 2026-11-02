//! A real Reference outcome must progress independently of a capability retry timer.
//! Only query delivery is controlled; the original Native Session owns acceptance.
use super::*;
use std::time::{Duration, Instant};
#[cfg(feature = "resource-mutex-test-support")]
#[path = "resource_mutex_busy_tests.rs"]
pub(super) mod resource_mutex_busy;

#[derive(Default)]
pub(super) struct CapabilityGate {
    entered: AtomicBool,
    released: Mutex<bool>,
    changed: std::sync::Condvar,
}
impl CapabilityGate {
    pub(super) fn wait(&self) {
        self.entered.store(true, Ordering::SeqCst);
        let mut released = self.released.lock().unwrap();
        while !*released {
            released = self.changed.wait(released).unwrap();
        }
    }
    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.changed.notify_all();
    }
}
struct ReleaseCapability(Arc<CapabilityGate>);
impl Drop for ReleaseCapability {
    fn drop(&mut self) {
        self.0.release();
    }
}

fn poll_record(
    controller: &mut ProjectController,
    requests: &mut Vec<cell_semantics::SemanticRequestId>,
) {
    if let Some(outcome) = controller.poll_async() {
        assert!(outcome.error_code.is_none(), "poll failed: {outcome:?}");
        if let Some(receipt) = outcome.blueprint_submission {
            assert!(matches!(
                receipt.result,
                BlueprintSubmissionResult::Accepted { .. }
            ));
            requests.push(receipt.request);
        }
    }
}

fn wait_for_projection(
    controller: &mut ProjectController,
    cursor: ProjectEditCursor,
    node: NodeId,
    title: &str,
    requests: &mut Vec<cell_semantics::SemanticRequestId>,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut partial_page_seen = false;
    while Instant::now() < deadline {
        partial_page_seen |= controller
            .blueprint_author
            .receipt_delivery
            .as_ref()
            .is_some_and(|pending| pending.offset > 0);
        poll_record(controller, requests);
        let projected = controller.blueprint_snapshot().is_some_and(|snapshot| {
            snapshot.edit_cursor == Some(cursor)
                && snapshot
                    .document
                    .node(node)
                    .is_some_and(|node| node.title == title)
        });
        if projected
            && controller.blueprint_author.receipt_delivery.is_none()
            && !controller.has_pending_operation()
        {
            return partial_page_seen;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!(
        "accepted Reference did not progress by polling: expected={cursor:?}, actual={:?}, receipt_offset={:?}, capability_worker={}, retry_due={:?}",
        controller
            .blueprint_snapshot()
            .and_then(|snapshot| snapshot.edit_cursor),
        controller
            .blueprint_author
            .receipt_delivery
            .as_ref()
            .map(|pending| pending.offset),
        controller.blueprint_capabilities.worker_pending(),
        controller.blueprint_capabilities.retry_due_for_test()
    );
}

fn assert_original_pages(port: &BusyPort, reference: &ProjectChangeSetRef) {
    let pages = port.result_pages.lock().unwrap();
    let own = pages
        .iter()
        .filter(|(source, _, _)| source.command_id == reference.command_id)
        .collect::<Vec<_>>();
    assert!(
        own.len() >= 2,
        "the regression must exercise segmented Reference delivery"
    );
    let mut offset = 0;
    for (source, from, to) in own {
        assert_eq!(
            source, reference,
            "a page cannot switch the original command/source"
        );
        assert_eq!(*from, offset);
        assert!(*to > *from);
        offset = *to;
    }
    assert_eq!(offset, reference.result_bytes);
}

#[test]
fn accepted_reference_progresses_past_due_capability_retry_without_new_input() {
    let base = std::path::Path::new(
        "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-20261101/receipt-scheduler",
    );
    let (_temporary, mut controller, port, session, _asset, node) = setup_busy_branch_in(base);
    let mut requests = Vec::new();
    // The query Port may return a shorter legal page; the original Session still
    // supplies and validates every byte of the exact accepted result.
    port.result_page_limit.store(4096, Ordering::SeqCst);

    // First prove the exclusion is a real worker ownership rule, using the same
    // production capability TaskHost while an actual accepted Reference waits.
    let gate = Arc::new(CapabilityGate::default());
    let _release_on_panic = ReleaseCapability(gate.clone());
    *port.capability_gate.lock().unwrap() = Some(gate.clone());
    controller.invalidate_blueprint_operation_availability();
    let availability = controller.blueprint_operation_availability();
    assert!(availability.pending);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !gate.entered.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < deadline,
            "the real capability worker never entered"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let before = session.edit_cursor().unwrap();
    let accepts = port.accepts.load(Ordering::SeqCst);
    let first_title = format!("S2 held worker {}", "界".repeat(4096));
    let outcome = title_edit(&mut controller, node, &first_title);
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    let first_request = controller.blueprint_author.feedback_submission.unwrap().0;
    let deadline = Instant::now() + Duration::from_secs(5);
    while controller.blueprint_author.receipt_delivery.is_none() {
        poll_record(&mut controller, &mut requests);
        assert!(
            Instant::now() < deadline,
            "the actual command did not return a Reference"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let first_receipt = port
        .accepted_receipts
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    let ProjectSessionChangeDelivery::Reference {
        reference: first_source,
    } = &first_receipt.changes
    else {
        panic!("a synthetic pending flag cannot replace a real Reference receipt");
    };
    assert_eq!(
        first_receipt.status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    assert_eq!(first_receipt.from, before);
    assert_eq!(first_receipt.to.seq, before.seq + 1);
    let pending = controller
        .blueprint_author
        .receipt_delivery
        .as_ref()
        .unwrap();
    assert_eq!(pending.receipt.command_id, first_receipt.command_id);
    assert!(ProjectSessionHandle::ptr_eq(&pending.session, &session));
    assert!(controller.blueprint_capabilities.worker_pending());
    for _ in 0..8 {
        poll_record(&mut controller, &mut requests);
        assert!(controller.start_scene_refresh().is_none());
        assert_eq!(
            controller
                .blueprint_author
                .receipt_delivery
                .as_ref()
                .unwrap()
                .offset,
            0
        );
    }
    assert!(
        !port
            .result_pages
            .lock()
            .unwrap()
            .iter()
            .any(|(source, _, _)| source == first_source),
        "an actual capability worker must exclude receipt page reads"
    );
    gate.release();
    *port.capability_gate.lock().unwrap() = None;
    assert!(wait_for_projection(
        &mut controller,
        first_receipt.to,
        node,
        &first_title,
        &mut requests
    ));
    assert_original_pages(&port, first_source);
    assert_eq!(requests, [first_request]);
    assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 1);

    // A genuine transient capability query now creates the original retry timer.
    // Once due, keep that timer untouched and accept a second Reference through
    // the same author command path. From then on, only poll_async may make progress.
    controller.invalidate_blueprint_operation_availability();
    port.capability_busy_once.store(true, Ordering::SeqCst);
    assert!(controller.blueprint_operation_availability().pending);
    let deadline = Instant::now() + Duration::from_secs(5);
    while controller
        .blueprint_capabilities
        .retry_due_for_test()
        .is_none()
    {
        controller.poll_blueprint_operation_capabilities();
        assert!(
            Instant::now() < deadline,
            "the original transient-query retry was not scheduled"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let due = controller
        .blueprint_capabilities
        .retry_due_for_test()
        .unwrap();
    while web_time::Instant::now() < due {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        controller.blueprint_capabilities.needs_poll(),
        "a due timer must still request a wake"
    );
    assert!(!controller.blueprint_capabilities.worker_pending());
    let before = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let accepts = port.accepts.load(Ordering::SeqCst);
    let legacy = port.legacy_accepts.load(Ordering::SeqCst);
    let second_title = format!("S2 timer only {}", "新".repeat(4096));
    let outcome = title_edit(&mut controller, node, &second_title);
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    let second_request = controller.blueprint_author.feedback_submission.unwrap().0;
    let partial_page_seen = wait_for_projection(
        &mut controller,
        ProjectEditCursor {
            seq: before.seq + 1,
            ..before
        },
        node,
        &second_title,
        &mut requests,
    );
    assert!(
        partial_page_seen,
        "polling must advance the original Reference in bounded pages"
    );
    let second_receipt = port
        .accepted_receipts
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    let ProjectSessionChangeDelivery::Reference {
        reference: second_source,
    } = &second_receipt.changes
    else {
        panic!("timer-only proof requires the real accepted Reference");
    };
    assert_original_pages(&port, second_source);
    assert_eq!(requests, [first_request, second_request]);
    assert_eq!(second_receipt.from, before);
    assert_eq!(session.edit_cursor().unwrap(), second_receipt.to);
    assert_eq!(
        port.accepts.load(Ordering::SeqCst),
        accepts + 1,
        "polling cannot replay acceptance"
    );
    assert_eq!(port.legacy_accepts.load(Ordering::SeqCst), legacy);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        poll_record(&mut controller, &mut requests);
        if !controller.blueprint_operation_availability().pending {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "capability retry did not recover after receipt delivery"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        controller
            .blueprint_operation_availability()
            .reason(
                controller.blueprint_edit_context(),
                "blueprint.property_set"
            )
            .is_none()
    );
    assert!(!controller.has_pending_operation());
    assert!(controller.can_modify_project());
    println!(
        "S2_REFERENCE_RETRY_TIMER_COMPLETE {}",
        serde_json::json!({
            "first_command": first_receipt.command_id, "first_to": first_receipt.to,
            "second_command": second_receipt.command_id, "second_to": second_receipt.to,
            "semantic_requests": requests, "second_result_bytes": second_source.result_bytes,
            "second_accept_count": port.accepts.load(Ordering::SeqCst) - accepts,
            "partial_page_seen": partial_page_seen,
            "capability_worker_pending": controller.blueprint_capabilities.worker_pending(),
            "capability_retry_pending": controller.blueprint_capabilities.needs_poll(),
        })
    );
}

#[test]
fn single_page_reference_returns_its_completed_progress_with_the_original_ack() {
    let base = std::path::Path::new(
        "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-20261101/receipt-status-progress",
    );
    let (_temporary, mut controller, port, session, asset, node) = setup_busy_branch_in(base);
    let before = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let accepts = port.accepts.load(Ordering::SeqCst);
    let title = format!("S2 single page {}", "单".repeat(2048));
    let dispatched = title_edit(&mut controller, node, &title);
    assert!(dispatched.error_code.is_none(), "{dispatched:?}");
    let (request, context, _, _) = controller.blueprint_author.feedback_submission.unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let returned = loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            if outcome
                .blueprint_submission
                .as_deref()
                .is_some_and(|receipt| receipt.request == request)
            {
                break outcome;
            }
        }
        assert!(
            Instant::now() < deadline,
            "the original acceptance ACK did not arrive"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    // Check the actual causal precondition before judging the status: this must
    // be a real Reference drained in its first 64KiB page by that same poll.
    let receipt = port
        .accepted_receipts
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    let ProjectSessionChangeDelivery::Reference { reference } = &receipt.changes else {
        panic!("single-page regression requires an actual Reference receipt");
    };
    assert!(reference.result_bytes > PROJECT_SESSION_INLINE_RECEIPT_BYTES);
    assert!(
        reference.result_bytes <= 64 * 1024,
        "fixture must fit the original single read limit"
    );
    let pages = port
        .result_pages
        .lock()
        .unwrap()
        .iter()
        .filter(|(source, _, _)| source.command_id == receipt.command_id)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(pages, [(reference.clone(), 0, reference.result_bytes)]);
    assert!(
        controller.blueprint_author.receipt_delivery.is_none(),
        "the causal precondition is completed delivery, not an abandoned or still-busy reader"
    );
    let snapshot = controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.project, receipt.project);
    assert_eq!(snapshot.asset, asset);
    assert_eq!(snapshot.edit_cursor, Some(receipt.to));
    assert_eq!(snapshot.document.node(node).unwrap().title, title);
    assert_eq!(
        controller
            .blueprint_author
            .root_lease
            .as_ref()
            .unwrap()
            .cursor(),
        receipt.to
    );
    let acknowledgement = returned.blueprint_submission.as_deref().unwrap();
    assert_eq!(
        acknowledgement.request, request,
        "progress cannot replace the original semantic ACK"
    );
    assert!(
        matches!(acknowledgement.result, BlueprintSubmissionResult::Accepted { before, cursor: Some(to) }
        if before == context && to == receipt.to)
    );
    if let Some(trace) = returned.authoring_trace {
        assert_eq!(
            trace.command,
            Some(receipt.command_id),
            "the original observation identity must survive"
        );
    }
    assert_eq!(receipt.from, before);
    assert_eq!(receipt.to.seq, before.seq + 1);
    assert_eq!(session.edit_cursor().unwrap(), receipt.to);
    assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    assert!(
        returned.model_changed,
        "the completed author projection must retain its UI refresh effect"
    );
    assert!(
        !returned.status.contains("完整变更待读取"),
        "the return value must describe completed delivery rather than the superseded waiting status: {}",
        returned.status
    );
    assert!(
        returned
            .status
            .contains(&format!("会话编辑 {}", receipt.to.seq)),
        "{}",
        returned.status
    );
    println!(
        "S2_SINGLE_PAGE_PROGRESS_COMPLETE {}",
        serde_json::json!({
            "command":receipt.command_id,"semantic_request":request,"to":receipt.to,
            "result_bytes":reference.result_bytes,"status":returned.status,
            "model_changed":returned.model_changed,"receipt_pending":false,
            "accept_count":port.accepts.load(Ordering::SeqCst)-accepts,
        })
    );
}

struct ReferenceInspector {
    ui: eui::DeclarativeUi,
    documents: crate::editor_documents::EditorDocuments,
    rows: blueprint_editor_frontend::inspector_rows::BlueprintInspectorRows,
    views: blueprint_editor_frontend::blueprint_surface::BlueprintViews,
}
impl ReferenceInspector {
    fn new(controller: &mut ProjectController, node: NodeId) -> Self {
        use std::collections::BTreeMap;
        let placeholder = blueprint_editor_frontend::blueprint_surface::BlueprintViews::new();
        let mut factories = eui::WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).unwrap();
        placeholder.register_factories(&mut factories).unwrap();
        let xml = format!(
            "<HBox><WorkbenchViewGrid id=\"documents\"><ViewGroup key=\"main\"/></WorkbenchViewGrid><TabView id=\"inspector-tabs\" selected-key=\"blueprint\">{}</TabView></HBox>",
            blueprint_editor_frontend::INSPECTOR_TEMPLATE,
        );
        let ui = eui::DeclarativeUi::new_with_theme(
            &xml,
            blueprint_editor_frontend::INSPECTOR_STYLES,
            &factories,
            BTreeMap::<String, eui::UiValue>::new(),
            eui::Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let documents =
            crate::editor_documents::EditorDocuments::new(ui.output().id("documents").unwrap());
        let rows =
            blueprint_editor_frontend::inspector_rows::BlueprintInspectorRows::new(ui.output())
                .unwrap();
        assert!(
            controller
                .blueprint_select_node(Some(node))
                .error_code
                .is_none()
        );
        let mut panel = Self {
            ui,
            documents,
            rows,
            views: placeholder,
        };
        panel.sync(controller);
        panel
    }
    fn sync(&mut self, controller: &mut ProjectController) {
        self.documents.sync(&mut self.ui, controller, false);
        self.views = self
            .documents
            .active_blueprint_views()
            .expect("actual Blueprint document");
        let inspector = self.ui.output().id("blueprint-inspector").unwrap();
        self.views
            .rebind_sidebars(self.ui.runtime_mut().scene_mut(), &[inspector]);
        self.rows.sync(&mut self.ui, &self.views).unwrap();
        let frame = self
            .ui
            .runtime_mut()
            .scene_mut()
            .update(math::Vec2::new(1400., 900.), Default::default());
        for action in &frame.actions {
            self.rows.handle_action(action, &self.views, &mut self.ui);
        }
    }
    fn title(&mut self) -> eui::WidgetId {
        self.rows
            .outputs_mut()
            .into_iter()
            .find_map(|output| output.id("blueprint-row-text"))
            .expect("the ordinary title TextInput must stay mounted")
    }
    fn event(&mut self, event: eui::UiEventKind) {
        let frame = self.ui.runtime_mut().scene_mut().update_with_event(
            math::Vec2::new(1400., 900.),
            Default::default(),
            event,
        );
        for action in &frame.actions {
            self.rows.handle_action(action, &self.views, &mut self.ui);
        }
    }
    fn replace_text(&mut self, id: eui::WidgetId, value: &str) {
        self.ui.runtime_mut().scene_mut().request_focus(id);
        self.ui
            .runtime_mut()
            .scene_mut()
            .update(math::Vec2::new(1400., 900.), Default::default());
        self.event(eui::UiEventKind::Command(eui::UiCommandEvent {
            command: eui::UiCommand::SelectAll,
            text: None,
        }));
        self.event(eui::UiEventKind::Text(eui::UiTextEvent {
            text: value.into(),
        }));
    }
    fn enter(&mut self) {
        self.event(eui::UiEventKind::Key(eui::UiKeyEvent {
            key: eui::UiKey::Enter,
            repeat_count: 1,
            modifiers: Default::default(),
        }));
        self.event(eui::UiEventKind::KeyState {
            key: input::UiInputKey::Enter,
            pressed: false,
            repeat: false,
            modifiers: Default::default(),
        });
    }
    fn state(&self, id: eui::WidgetId) -> (String, String, usize, bool) {
        self.ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                (
                    input.text().to_owned(),
                    input.preedit().to_owned(),
                    input.cursor(),
                    input.is_read_only(),
                )
            })
            .expect("the original focused input cannot be removed during a qualified Reference")
    }
    fn dispatch(
        &mut self,
        controller: &mut ProjectController,
    ) -> cell_semantics::SemanticRequestId {
        let actions = self.views.take_edit_actions();
        assert_eq!(
            actions.len(),
            1,
            "one confirmation must produce exactly one original author intent"
        );
        let action = &actions[0];
        let immediate = controller.apply_blueprint_edit(action.clone());
        assert!(immediate.error_code.is_none(), "{immediate:?}");
        let (request, binding, view) = controller.blueprint_submission_identity().unwrap();
        self.views
            .bind_field_submission(action, request, binding, view);
        self.views.move_submission_result(action, true);
        request
    }
    fn consume(&self, outcome: &ProjectControllerOutcome) {
        if let Some(receipt) = outcome.blueprint_submission.as_deref() {
            self.views.field_submission_result(
                receipt.request,
                receipt.binding_generation,
                receipt.view_generation,
                matches!(receipt.result, BlueprintSubmissionResult::Accepted { .. }),
            );
        }
    }
}

#[test]
fn reference_context_none_retains_real_text_ime_and_rejects_confirmation_until_original_ack() {
    let base = std::path::Path::new(
        "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-20261101/receipt-draft-context",
    );
    let (_temporary, mut controller, port, session, _asset, node) = setup_busy_branch_in(base);
    port.result_page_limit.store(4096, Ordering::SeqCst);
    let before = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let accepts = port.accepts.load(Ordering::SeqCst);
    let mut panel = ReferenceInspector::new(&mut controller, node);
    let title = panel.title();
    let n = format!("S2 Reference N {}", "旧".repeat(2048));
    panel.replace_text(title, &n);
    assert!(panel.views.take_edit_actions().is_empty());
    panel.enter();
    let request = panel.dispatch(&mut controller);
    // Before consuming acceptance, a second real input begins composition in
    // the retained row. Its incomplete IME text is not an author command.
    panel.sync(&mut controller);
    panel.event(eui::UiEventKind::Command(eui::UiCommandEvent {
        command: eui::UiCommand::SelectAll,
        text: None,
    }));
    panel.event(eui::UiEventKind::Ime(eui::UiImeEvent {
        preedit: "新的草稿".into(),
        cursor: Some((0, 12)),
    }));
    let composing = panel.state(title);
    assert_eq!(composing.1, "新的草稿");
    assert!(!composing.3);
    assert!(panel.views.take_edit_actions().is_empty());
    let deadline = Instant::now() + Duration::from_secs(5);
    let outcome = loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            if outcome
                .blueprint_submission
                .as_deref()
                .is_some_and(|receipt| receipt.request == request)
            {
                break outcome;
            }
        }
        assert!(
            Instant::now() < deadline,
            "the actual Reference acceptance did not arrive"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    panel.consume(&outcome);
    assert!(
        controller.blueprint_author.receipt_delivery.is_some(),
        "fixture must retain a real segmented Reference"
    );
    assert!(
        controller.blueprint_edit_context().is_none(),
        "this must exercise the real unavailable command context"
    );
    assert!(controller.blueprint_author_admission_pending());
    assert_eq!(session.edit_cursor().unwrap().seq, before.seq + 1);
    let work = panel.rows.work();
    panel.sync(&mut controller);
    assert_eq!(panel.title(), title);
    assert_eq!(panel.state(title), composing);
    assert_eq!(panel.ui.runtime().scene().focused_widget(), Some(title));
    assert_eq!(
        panel.rows.work().reconciles,
        work.reconciles,
        "a temporary command-context gap is not schema removal"
    );
    assert!(
        !panel.views.inspector_snapshot().unwrap().editable,
        "retaining a Draft cannot grant confirmation"
    );
    // Commit the IME candidate locally, then attempt Enter while the exact
    // Reference still owns admission. No author command may be queued.
    panel.event(eui::UiEventKind::Text(eui::UiTextEvent {
        text: "新的草稿".into(),
    }));
    assert!(panel.views.take_edit_actions().is_empty());
    panel.enter();
    assert!(panel.views.take_edit_actions().is_empty());
    assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            panel.consume(&outcome);
        }
        panel.sync(&mut controller);
        if controller.blueprint_edit_context().is_some()
            && !controller.blueprint_author_admission_pending()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "original Reference did not finish"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(panel.title(), title);
    assert_eq!(
        panel.state(title).0,
        "新的草稿",
        "old N ACK must not clear the newer ordinary Draft"
    );
    panel.enter();
    let second = panel.dispatch(&mut controller);
    assert_ne!(request, second);
    // The old result cannot retire the new command's pending feedback.
    let (_, binding, view) = controller.blueprint_submission_identity().unwrap();
    panel
        .views
        .field_submission_result(request, binding, view, false);
    assert_eq!(
        panel
            .views
            .inspector_snapshot()
            .unwrap()
            .pending
            .as_ref()
            .unwrap()
            .1,
        "新的草稿"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            panel.consume(&outcome);
        }
        panel.sync(&mut controller);
        let projected = controller.blueprint_snapshot().is_some_and(|snapshot| {
            snapshot.edit_cursor
                == Some(ProjectEditCursor {
                    seq: before.seq + 2,
                    ..before
                })
                && snapshot
                    .document
                    .node(node)
                    .is_some_and(|node| node.title == "新的草稿")
        });
        if projected
            && !controller.has_pending_operation()
            && !controller.background_read_in_flight()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the original second command did not finish its qualified author projection"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        session.edit_cursor().unwrap(),
        ProjectEditCursor {
            seq: before.seq + 2,
            ..before
        }
    );
    assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 2);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 2
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "新的草稿"
    );
}

#[test]
fn reference_context_none_never_retains_a_revoked_or_retired_presentation_source() {
    for mode in [
        "permission",
        "lease_port_denied",
        "selection",
        "root_lease",
        "binding",
        "view",
    ] {
        let base = std::path::Path::new(
            "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-20261101/receipt-draft-context-negative",
        );
        let (_temporary, mut controller, port, session, _asset, node) = setup_busy_branch_in(base);
        port.result_page_limit.store(4096, Ordering::SeqCst);
        let mut panel = ReferenceInspector::new(&mut controller, node);
        let title = panel.title();
        panel.replace_text(title, &format!("S2 negative {}", "界".repeat(2048)));
        panel.enter();
        let request = panel.dispatch(&mut controller);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(outcome) = controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                panel.consume(&outcome);
                if outcome
                    .blueprint_submission
                    .as_deref()
                    .is_some_and(|receipt| receipt.request == request)
                {
                    break;
                }
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(controller.blueprint_author.receipt_delivery.is_some());
        assert!(controller.blueprint_edit_context().is_none());
        let before = session.edit_cursor().unwrap();
        match mode {
            "permission" => port.presentation_read_only.store(true, Ordering::SeqCst),
            "lease_port_denied" => {
                assert_eq!(session.access_mode().unwrap(), ProjectAccessMode::Writable);
                let lease = controller.blueprint_author.root_lease.as_ref().unwrap();
                session.validate_author_root_lease(lease).unwrap();
                *port.lease_validation_error.lock().unwrap() =
                    Some(ProjectSessionErrorCode::PermissionDenied);
                assert_eq!(
                    session
                        .validate_author_root_lease(lease)
                        .unwrap_err()
                        .code(),
                    ProjectSessionErrorCode::PermissionDenied
                );
                assert_eq!(session.access_mode().unwrap(), ProjectAccessMode::Writable);
            }
            "selection" => {
                controller.blueprint_select_node(None);
            }
            "root_lease" => controller.blueprint_author.root_lease = None,
            "binding" => controller.session_binding_generation += 1,
            "view" => {
                controller
                    .blueprint_author
                    .generation
                    .fetch_add(1, Ordering::AcqRel);
            }
            _ => unreachable!(),
        }
        let validation_checks = port.lease_validation_checks.load(Ordering::SeqCst);
        panel.sync(&mut controller);
        if mode == "lease_port_denied" {
            assert!(
                port.lease_validation_checks.load(Ordering::SeqCst) > validation_checks,
                "the Reference presentation fallback must revalidate its original root lease"
            );
            eprintln!(
                "S2_REFERENCE_WRITABLE_PORT_LEASE_DENIED access=Writable error=PermissionDenied checks={}",
                port.lease_validation_checks.load(Ordering::SeqCst) - validation_checks
            );
        }
        assert!(
            panel.views.inspector_identity().is_none(),
            "retired {mode} cannot masquerade as a live Inspector source"
        );
        assert!(
            panel
                .ui
                .runtime()
                .scene()
                .with_widget(title, |_| ())
                .is_none(),
            "{mode} must retire the old field"
        );
        assert!(panel.views.take_edit_actions().is_empty());
        assert_eq!(
            session.edit_cursor().unwrap(),
            before,
            "{mode} never writes author state"
        );
    }
}

fn sdk_tree_ledger(root: &std::path::Path) -> std::collections::BTreeMap<String, db::BlobId> {
    fn visit(
        root: &std::path::Path,
        path: &std::path::Path,
        out: &mut std::collections::BTreeMap<String, db::BlobId>,
    ) {
        for entry in std::fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            assert!(
                !kind.is_symlink(),
                "the SDK fixture cannot borrow a source symlink"
            );
            if kind.is_dir() {
                visit(root, &path, out);
            } else if kind.is_file() {
                out.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .to_owned(),
                    db::BlobId::for_bytes(&std::fs::read(path).unwrap()),
                );
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    visit(root, root, &mut out);
    out
}
fn copy_sdk_tree(source: &std::path::Path, destination: &std::path::Path) {
    std::fs::create_dir_all(destination).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let target = destination.join(entry.file_name());
        assert!(!kind.is_symlink());
        if kind.is_dir() {
            copy_sdk_tree(&entry.path(), &target);
        } else if kind.is_file() {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}
struct ImmutableSdkSeed {
    seed: std::path::PathBuf,
    before: std::collections::BTreeMap<String, db::BlobId>,
    original: Option<(
        std::path::PathBuf,
        std::collections::BTreeMap<String, db::BlobId>,
    )>,
}
impl Drop for ImmutableSdkSeed {
    fn drop(&mut self) {
        let unchanged = sdk_tree_ledger(&self.seed) == self.before;
        let original_unchanged = self
            .original
            .as_ref()
            .map(|(path, before)| sdk_tree_ledger(path) == *before);
        eprintln!(
            "S2_SDK_SEED_UNCHANGED unchanged={unchanged} original_unchanged={original_unchanged:?} files={}",
            self.before.len()
        );
        if !std::thread::panicking() {
            assert!(unchanged, "the frozen SDK seed was modified");
            assert!(
                original_unchanged != Some(false),
                "the original G3 SDK project was modified"
            );
        }
    }
}
fn setup_real_sdk_gain() -> (
    tempfile::TempDir,
    ProjectController,
    Arc<BusyPort>,
    ProjectSessionHandle,
    AssetId,
    NodeId,
    blueprint_editor::FieldId,
    String,
    ImmutableSdkSeed,
) {
    let base = std::path::Path::new(
        "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-20261101/sdk-parameter-reference",
    );
    let seed = std::env::var_os("CELL_S2_SDK_SEED")
        .map(std::path::PathBuf::from)
        .expect("this ignored QA requires CELL_S2_SDK_SEED pointing to the closed Saved35 SDK project; see tests/fixtures/s2-sdk/README.md");
    let before = sdk_tree_ledger(&seed);
    assert_eq!(
        before.len(),
        1094,
        "use the frozen, normally closed G3 SDK project"
    );
    let original = std::env::var_os("CELL_S2_SDK_ORIGINAL").map(|path| {
        let path = std::path::PathBuf::from(path);
        let ledger = sdk_tree_ledger(&path);
        assert_eq!(
            ledger, before,
            "the optional original source must match the frozen seed"
        );
        (path, ledger)
    });
    let proof = ImmutableSdkSeed {
        seed: seed.clone(),
        before: before.clone(),
        original,
    };
    std::fs::create_dir_all(base).unwrap();
    let temporary = tempfile::Builder::new()
        .prefix("native-gain-")
        .tempdir_in(base)
        .unwrap();
    let project = temporary.path().join("sdk.cell");
    copy_sdk_tree(&seed, &project);
    assert_eq!(sdk_tree_ledger(&project), before);
    let mut controller = ProjectController::new();
    controller.set_author_interaction_active(true);
    controller.set_product_user_state_provider_for_test(temporary.path().join("state"));
    let opened = controller.open_project(ProjectSelection::NativePath(
        project.to_string_lossy().into_owned(),
    ));
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle_busy_fixture(&mut controller);
    let original = controller.session.as_ref().unwrap().clone();
    controller.session_recovery.retire(&original);
    let port = Arc::new(BusyPort::new(original));
    let session: ProjectSessionHandle = port.clone();
    controller.session = Some(session.clone());
    controller.activate_production_authoring().unwrap();
    controller.enable_blueprint_session_edits_for_test();
    controller
        .session_recovery
        .hold_background_publication_for_test(true);
    let asset: AssetId = "asset:01a197a3-204d-7c10-828a-0ed08f0c269a"
        .parse()
        .unwrap();
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle_busy_fixture(&mut controller);
    let (node, gain, label) = {
        let snapshot = controller.blueprint_snapshot().unwrap();
        let definition = snapshot
            .author_definition
            .as_ref()
            .expect("the real SDK declarations must be loaded");
        snapshot
            .document
            .nodes
            .iter()
            .find_map(|node| {
                let blueprint_editor::NodeProperty::LibraryCall(call) = &node.property else {
                    return None;
                };
                let (import, spec, _) = definition.library_callable(call).ok()?;
                let parameter = spec
                    .parameters
                    .iter()
                    .find(|parameter| parameter.key == "gain")?;
                let gain = blueprint_definition::function_library::derive_parameter_id(
                    import.library.namespace,
                    &spec.id,
                    &parameter.key,
                )
                .ok()?;
                call.parameter_overrides.contains_key(&gain).then_some((
                    node.id,
                    gain,
                    parameter.name.clone(),
                ))
            })
            .expect("select the actual imported SDK affine call and its existing gain override")
    };
    // Warm the real SDK node through the public author command before measuring.
    // Its Number parameter uses the actual sparse Inline receipt.
    let warm = title_edit(&mut controller, node, "S2 SDK gain warm");
    assert!(warm.error_code.is_none(), "{warm:?}");
    settle_busy_fixture(&mut controller);
    let cursor = session.edit_cursor().unwrap();
    pollster::block_on(session.flush_session_recovery()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        let revision =
            ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
        if let Ok(status) =
            session.query_session_lifecycle(session.manifest().project_id, revision, cursor)
        {
            if status.recovery_synced.seq >= cursor.seq
                && !controller.has_pending_operation()
                && !controller.background_read_in_flight()
            {
                break;
            }
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(sdk_tree_ledger(&seed), before);
    (
        temporary, controller, port, session, asset, node, gain, label, proof,
    )
}
impl ReferenceInspector {
    fn sdk_parameter(&mut self, label: &str) -> Option<eui::WidgetId> {
        for output in self.rows.outputs_mut() {
            let Some(label_id) = output.id("blueprint-row-label") else {
                continue;
            };
            let name = self.ui.runtime().scene().with_widget(label_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            });
            if name
                .as_deref()
                .is_some_and(|name| name == label || name.starts_with(&format!("{label}（")))
            {
                return output.id("blueprint-row-text");
            }
        }
        None
    }
    fn input_error(&self, id: eui::WidgetId) -> Option<String> {
        self.ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .error()
                    .map(str::to_owned)
            })
            .flatten()
    }
}
fn snapshot_sdk_gain(
    controller: &ProjectController,
    node: NodeId,
    gain: blueprint_editor::FieldId,
) -> Option<f64> {
    let blueprint_editor::NodeProperty::LibraryCall(call) = &controller
        .blueprint_snapshot()?
        .document
        .node(node)?
        .property
    else {
        return None;
    };
    match call.parameter_overrides.get(&gain)? {
        blueprint_definition::AuthorValue::Number(value) => Some(*value),
        _ => None,
    }
}
fn assert_core_sdk_gain(
    session: &ProjectSessionHandle,
    asset: AssetId,
    graph: GraphTarget,
    node: NodeId,
    gain: blueprint_editor::FieldId,
    value: f64,
    cursor: ProjectEditCursor,
) {
    use cell_project::ProjectDomainAdapter;
    let revision = ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let lease = session
        .session_author_root_lease(
            session.manifest().project_id,
            asset,
            revision,
            cursor,
            32 * 1024 * 1024,
        )
        .unwrap();
    assert_eq!(lease.cursor(), cursor);
    let adapter = blueprint_editor::BlueprintProjectAdapter::new();
    let schema = adapter.working_state_schema().unwrap();
    let component = lease
        .read_component(session.as_ref(), schema)
        .unwrap()
        .unwrap();
    let definition = blueprint_editor::working_definition_from_component(component).unwrap();
    let source_graph = definition.graph(graph).unwrap();
    let source = source_graph.node(node).unwrap();
    let blueprint_editor::NodeProperty::LibraryCall(call) = &source.property else {
        panic!("the original SDK node cannot change identity");
    };
    assert_eq!(
        call.parameter_overrides.get(&gain),
        Some(&blueprint_definition::AuthorValue::Number(value))
    );
}

#[test]
#[ignore = "dedicated Native Saved35 SDK QA; requires explicit CELL_S2_SDK_SEED, see tests/fixtures/s2-sdk/README.md"]
fn sdk_gain_inline_nonhot_ack_preserves_the_next_real_field_draft() {
    let (_temporary, mut controller, port, session, asset, node, gain, label, _seed) =
        setup_real_sdk_gain();
    let before = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let graph = controller.blueprint_snapshot().unwrap().graph;
    let accepts = port.accepts.load(Ordering::SeqCst);
    port.result_page_limit.store(4096, Ordering::SeqCst);
    let mut panel = ReferenceInspector::new(&mut controller, node);
    let input = panel
        .sdk_parameter(&label)
        .expect("the real gain descriptor must mount a normal scalar row");
    panel.replace_text(input, "3");
    assert!(panel.views.take_edit_actions().is_empty());
    panel.enter();
    // Hold the original accepted root read once so the presentation-gap assertions
    // are independent of whether the complete reader finishes in the same poll.
    port.arm.store(true, Ordering::SeqCst);
    let request = panel.dispatch(&mut controller);
    panel.sync(&mut controller);
    panel.replace_text(input, "4");
    assert!(panel.views.take_edit_actions().is_empty());
    panel.enter();
    assert!(
        panel.views.take_edit_actions().is_empty(),
        "pending N must reject M confirmation"
    );
    eprintln!(
        "S2_SDK_BUSY_CONFIRM_ERROR error={:?}",
        panel.input_error(input)
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let receipt = loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            panel.consume(&outcome);
            if outcome
                .blueprint_submission
                .as_deref()
                .is_some_and(|receipt| receipt.request == request)
            {
                break port
                    .accepted_receipts
                    .lock()
                    .unwrap()
                    .last()
                    .unwrap()
                    .clone();
            }
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(
        matches!(receipt.changes, ProjectSessionChangeDelivery::Inline { .. }),
        "the actual small Number parameter must retain its natural Inline delivery"
    );
    assert_eq!(receipt.from, before);
    assert_eq!(receipt.to.seq, before.seq + 1);
    assert!(
        port.busy_hits.load(Ordering::SeqCst) >= 1,
        "the controlled original root-read gap must actually occur"
    );
    assert!(
        controller.blueprint_edit_context().is_none(),
        "nonhot acceptance must retain the real unavailable write context"
    );
    let qualified = controller
        .blueprint_author
        .accepted_presentation
        .as_ref()
        .expect("nonhot delivery must retain only its original presentation qualification")
        .clone();
    assert_eq!(
        controller.blueprint_presentation_context(),
        Some(qualified.before)
    );
    for field in ["binding", "view", "request", "from", "to", "source"] {
        let mut stale = qualified.clone();
        match field {
            "binding" => stale.binding += 1,
            "view" => stale.view += 1,
            "request" => stale.request = cell_id::SystemIdGenerator.generate(),
            "from" => stale.from.seq += 1,
            "to" => stale.to.seq += 1,
            "source" => stale.source = std::sync::Weak::new(),
            _ => unreachable!(),
        }
        controller.blueprint_author.accepted_presentation = Some(stale);
        assert!(
            controller.blueprint_presentation_context().is_none(),
            "stale {field} must not retain a display baseline"
        );
    }
    controller.blueprint_author.accepted_presentation = Some(qualified);
    port.presentation_read_only.store(true, Ordering::SeqCst);
    assert!(
        controller.blueprint_presentation_context().is_none(),
        "current read-only access must revoke the fallback"
    );
    port.presentation_read_only.store(false, Ordering::SeqCst);
    let read_lease = controller.blueprint_author.read_lease.take();
    assert!(
        controller.blueprint_presentation_context().is_none(),
        "retired source read lease cannot retain a display baseline"
    );
    controller.blueprint_author.read_lease = read_lease;
    panel.sync(&mut controller);
    assert_eq!(
        panel.sdk_parameter(&label),
        Some(input),
        "the same gain row must survive the original nonhot Inline delivery"
    );
    assert_eq!(panel.state(input).0, "4");
    assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 1);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            panel.consume(&outcome);
        }
        panel.sync(&mut controller);
        assert_eq!(
            panel.sdk_parameter(&label),
            Some(input),
            "nonhot SDK delivery must not retire a valid newer gain Draft"
        );
        assert_eq!(panel.state(input).0, "4", "N ACK cannot replace M");
        if controller.blueprint_edit_context().is_some()
            && !controller.has_pending_operation()
            && !controller.background_read_in_flight()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the actual SDK parameter N did not finish"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(snapshot_sdk_gain(&controller, node, gain), Some(3.));
    assert!(
        controller.blueprint_content_receipt().is_none(),
        "SDK parameter acceptance must cover the nonhot full-delivery path"
    );
    assert_core_sdk_gain(&session, asset, graph, node, gain, 3., receipt.to);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    eprintln!(
        "S2_SDK_N_COMPLETE request={request} command={} from={:?} to={:?} binding={} view={} applied={:?} input_error={:?}",
        receipt.command_id,
        receipt.from,
        receipt.to,
        controller.session_binding_generation,
        controller
            .blueprint_author
            .generation
            .load(Ordering::Acquire),
        controller.blueprint_applied_receipt(),
        panel.input_error(input)
    );
    panel.enter();
    let second = panel.dispatch(&mut controller);
    assert_ne!(request, second);
    let (_, binding, view) = controller.blueprint_submission_identity().unwrap();
    panel
        .views
        .field_submission_result(request, binding, view, false);
    assert_eq!(
        panel
            .views
            .inspector_snapshot()
            .unwrap()
            .pending
            .as_ref()
            .unwrap()
            .1,
        "4"
    );
    let expected = ProjectEditCursor {
        seq: before.seq + 2,
        ..before
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            panel.consume(&outcome);
        }
        panel.sync(&mut controller);
        if controller
            .blueprint_snapshot()
            .is_some_and(|snapshot| snapshot.edit_cursor == Some(expected))
            && !controller.has_pending_operation()
            && !controller.background_read_in_flight()
        {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(session.edit_cursor().unwrap(), expected);
    assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 2);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 2
    );
    assert_core_sdk_gain(&session, asset, graph, node, gain, 4., expected);
    assert_eq!(panel.sdk_parameter(&label), Some(input));
    assert!(
        panel.input_error(input).is_none(),
        "a successful original ACK must clear the earlier busy-confirm error"
    );
    println!(
        "S2_REAL_SDK_GAIN_INLINE_COMPLETE {}",
        serde_json::json!({"request_n":request,"request_m":second,"command_n":receipt.command_id,"result_bytes":serde_json::to_vec(&receipt).unwrap().len(),
        "from":before,"to":expected,"gain":gain,"value":4,"accepts":port.accepts.load(Ordering::SeqCst)-accepts,"input_error":panel.input_error(input)})
    );
}

fn setup_real_sdk_concat() -> (
    tempfile::TempDir,
    ProjectController,
    Arc<BusyPort>,
    ProjectSessionHandle,
    AssetId,
    NodeId,
    blueprint_editor::PortId,
    String,
) {
    let base = std::path::Path::new(
        "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-20261101/sdk-string-reference",
    );
    std::fs::create_dir_all(base).unwrap();
    let temporary = tempfile::Builder::new()
        .prefix("native-concat-")
        .tempdir_in(base)
        .unwrap();
    let mut controller = ProjectController::new();
    controller.set_author_interaction_active(true);
    controller.set_product_user_state_provider_for_test(temporary.path().join("state"));
    let created = controller.create_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("String.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(created.error_code.is_none(), "{created:?}");
    settle_busy_fixture(&mut controller);
    let original = controller.session.as_ref().unwrap().clone();
    controller.session_recovery.retire(&original);
    let port = Arc::new(BusyPort::new(original));
    let session: ProjectSessionHandle = port.clone();
    controller.session = Some(session.clone());
    controller.activate_production_authoring().unwrap();
    controller.enable_blueprint_session_edits_for_test();
    controller
        .session_recovery
        .hold_background_publication_for_test(true);
    let created = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    assert!(created.error_code.is_none(), "{created:?}");
    settle_busy_fixture(&mut controller);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
        .unwrap()
        .0;
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle_busy_fixture(&mut controller);
    let project = controller.current_project_id().unwrap();
    let revision = ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let imported = controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project,
            destination: ProjectEntryRef::Project { id: project },
            revision,
            name: "S2ScalarProbe.cellfn".into(),
            bytes: include_bytes!("../../tests/fixtures/s2-sdk/concat.cellfn").to_vec(),
        },
    );
    assert!(imported.error_code.is_none(), "{imported:?}");
    settle_busy_fixture(&mut controller);
    // The directory issues exact immutable package sources only for a clean
    // package image. Publish the accepted import before constructing the node;
    // this is fixture preparation, outside both measured N/M confirmations.
    let imported_at = session.edit_cursor().unwrap();
    let saved = controller.save_project();
    assert!(saved.error_code.is_none(), "{saved:?}");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        if !controller.has_pending_operation()
            && !controller.has_pending_publication()
            && !controller.background_read_in_flight()
            && !controller.blueprint_refresh_needed()
        {
            let revision =
                ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
            let cursor = session.edit_cursor().unwrap();
            let status = session
                .query_session_lifecycle(project, revision, cursor)
                .unwrap();
            if status.fully_published
                && !status.save_in_flight
                && status.saved_through.session == imported_at.session
                && status.saved_through.seq >= imported_at.seq
            {
                eprintln!(
                    "S2_SDK_STRING_IMPORT_SAVED import={imported_at:?} author={cursor:?} saved={:?} revision={revision:?}",
                    status.saved_through
                );
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "the actual SDK import must reach a stable Saved package source"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let revision = ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let packages = pollster::block_on(
        crate::function_library_catalog::read_project_function_catalog(
            session.as_ref(),
            project,
            revision,
            OperationContext::default(),
        ),
    )
    .unwrap();
    let entry = packages
        .iter()
        .flat_map(|package| &package.entries)
        .find(|entry| entry.reference.identity.function_id == "concat")
        .expect("the unchanged real scalar archive must expose concat")
        .clone();
    assert!(
        entry.package_source.is_some(),
        "the node must retain its actual package source"
    );
    let nodes: Vec<_> = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect();
    let context = controller.blueprint_edit_context().unwrap();
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::CreateLibraryCall {
            entry,
            position: math::Vec2::new(420., 240.),
        },
    });
    assert!(created.error_code.is_none(), "{created:?}");
    settle_busy_fixture(&mut controller);
    let (node, input, label) = {
        let snapshot = controller.blueprint_snapshot().unwrap();
        let node = snapshot
            .document
            .nodes
            .iter()
            .find(|node| !nodes.contains(&node.id))
            .expect("formal creation must install exactly the imported callable");
        let blueprint_editor::NodeProperty::LibraryCall(call) = &node.property else {
            panic!("the created node must be the real LibraryCall");
        };
        let (import, spec, _) = snapshot
            .author_definition
            .as_ref()
            .unwrap()
            .library_callable(call)
            .unwrap();
        assert_eq!(spec.id, "concat");
        let field = spec
            .inputs
            .iter()
            .find(|field| field.key == "left")
            .unwrap();
        assert_eq!(
            serde_json::to_value(&field.constraints).unwrap(),
            serde_json::json!({"kind":"string","max_bytes":4096})
        );
        let input = blueprint_definition::function_library::derive_port_id(
            import.library.namespace,
            &spec.id,
            blueprint_definition::function_library::CallablePortRole::Input,
            &field.key,
        )
        .unwrap();
        (node.id, input, field.name.clone())
    };
    let context = controller.blueprint_edit_context().unwrap();
    let warmed = controller.apply_blueprint_edit(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.library_input".into(),
            value: SemanticValue::Object(
                [
                    (
                        "library.field".parse().unwrap(),
                        SemanticValue::Text(input.to_string()),
                    ),
                    (
                        "library.value".parse().unwrap(),
                        SemanticValue::Text("baseline".into()),
                    ),
                ]
                .into_iter()
                .collect(),
            ),
        },
    });
    assert!(warmed.error_code.is_none(), "{warmed:?}");
    settle_busy_fixture(&mut controller);
    let cursor = session.edit_cursor().unwrap();
    pollster::block_on(session.flush_session_recovery()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        let revision =
            ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
        if session
            .query_session_lifecycle(project, revision, cursor)
            .is_ok_and(|status| status.recovery_synced.seq >= cursor.seq)
            && !controller.has_pending_operation()
            && !controller.background_read_in_flight()
        {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    (
        temporary, controller, port, session, asset, node, input, label,
    )
}

fn assert_core_sdk_text(
    session: &ProjectSessionHandle,
    asset: AssetId,
    graph: GraphTarget,
    node: NodeId,
    input: blueprint_editor::PortId,
    value: &str,
    cursor: ProjectEditCursor,
) -> usize {
    use cell_project::ProjectDomainAdapter;
    let revision = ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let lease = session
        .session_author_root_lease(
            session.manifest().project_id,
            asset,
            revision,
            cursor,
            32 * 1024 * 1024,
        )
        .unwrap();
    assert_eq!(lease.cursor(), cursor);
    let adapter = blueprint_editor::BlueprintProjectAdapter::new();
    let component = lease
        .read_component(session.as_ref(), adapter.working_state_schema().unwrap())
        .unwrap()
        .unwrap();
    let definition = blueprint_editor::working_definition_from_component(component).unwrap();
    let graph = definition.graph(graph).unwrap();
    let source = graph.node(node).unwrap();
    let blueprint_editor::NodeProperty::LibraryCall(call) = &source.property else {
        panic!("the original SDK call must retain its identity");
    };
    assert_eq!(
        call.input_overrides.get(&input),
        Some(&blueprint_definition::AuthorValue::String(value.into()))
    );
    serde_json::to_vec(source).unwrap().len()
}

#[test]
fn sdk_string_input_reference_nonhot_ack_preserves_the_next_real_field_draft() {
    let (_temporary, mut controller, port, session, asset, node, field, label) =
        setup_real_sdk_concat();
    let before = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let graph = controller.blueprint_snapshot().unwrap().graph;
    let accepts = port.accepts.load(Ordering::SeqCst);
    port.result_page_limit.store(4096, Ordering::SeqCst);
    let mut panel = ReferenceInspector::new(&mut controller, node);
    let input = panel
        .sdk_parameter(&label)
        .expect("actual String input must mount a scalar TextInput");
    // These are actual legal String values under the package's 4096-byte constraint.
    // Their real nested JSON encoding, rather than a transport override, causes Reference delivery.
    // The 4000-byte N/M case remains an independent open Core fallback boundary
    // (r9). This S2 case must still prove a real Reference under the original limits.
    let n = "\"".repeat(2048);
    let m = format!("{}x", "\"".repeat(2047));
    assert_eq!(n.len(), 2048);
    assert_eq!(m.len(), 2048);
    panel.replace_text(input, &n);
    assert!(panel.views.take_edit_actions().is_empty());
    panel.enter();
    let request = panel.dispatch(&mut controller);
    panel.sync(&mut controller);
    panel.replace_text(input, &m);
    assert!(panel.views.take_edit_actions().is_empty());
    let deadline = Instant::now() + Duration::from_secs(10);
    let receipt = loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            panel.consume(&outcome);
            if outcome
                .blueprint_submission
                .as_deref()
                .is_some_and(|ack| ack.request == request)
            {
                break port
                    .accepted_receipts
                    .lock()
                    .unwrap()
                    .last()
                    .unwrap()
                    .clone();
            }
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    };
    let ProjectSessionChangeDelivery::Reference { reference } = &receipt.changes else {
        panic!(
            "the actual SDK String input must naturally require Reference; inline_bytes={}",
            serde_json::to_vec(&receipt).unwrap().len()
        );
    };
    assert_eq!(receipt.from, before);
    assert_eq!(receipt.to.seq, before.seq + 1);
    assert!(controller.blueprint_author.receipt_delivery.is_some());
    assert!(controller.blueprint_edit_context().is_none());
    assert!(controller.blueprint_author_admission_pending());
    panel.sync(&mut controller);
    assert_eq!(
        panel.sdk_parameter(&label),
        Some(input),
        "actual SDK String row must survive context gap"
    );
    assert_eq!(panel.state(input).0, m);
    panel.enter();
    assert!(
        panel.views.take_edit_actions().is_empty(),
        "busy confirmation must preserve M without a command"
    );
    eprintln!("S2_SDK_STRING_BUSY_ERROR {:?}", panel.input_error(input));
    assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 1);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            panel.consume(&outcome);
        }
        panel.sync(&mut controller);
        assert_eq!(
            panel.sdk_parameter(&label),
            Some(input),
            "nonhot Reference cannot remove M's row"
        );
        assert_eq!(panel.state(input).0, m, "N ACK cannot replace M");
        if controller.blueprint_edit_context().is_some()
            && !controller.has_pending_operation()
            && !controller.background_read_in_flight()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "SDK String N must finish its original delivery"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        controller.blueprint_content_receipt().is_none(),
        "use nonhot complete delivery"
    );
    let before_m_node_bytes =
        assert_core_sdk_text(&session, asset, graph, node, field, &n, receipt.to);
    assert_original_pages(&port, reference);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    eprintln!(
        "S2_SDK_STRING_N_COMPLETE request={request} command={} from={:?} to={:?} applied={:?}",
        receipt.command_id,
        receipt.from,
        receipt.to,
        controller.blueprint_applied_receipt()
    );
    eprintln!(
        "S2_SDK_STRING_CODEC_LENGTHS {}",
        serde_json::json!({
            "actual_before_m_node_data_bytes":before_m_node_bytes,
            "actual_n_result_bytes":reference.result_bytes,
            "requested_m_string_bytes":m.len(),
            "actual_m_delta_bytes":null,
            "actual_m_paired_diff_bytes":null,
            "unavailable_reason":"accepted receipts do not expose the encoded Core delta or reverse Diff; no duplicate wire or production instrumentation added",
            "r9_4000_boundary":"Core topology fallback rejection proved; exact threshold not measured"
        })
    );
    panel.enter();
    let second = panel.dispatch(&mut controller);
    assert_ne!(request, second);
    let (_, binding, view) = controller.blueprint_submission_identity().unwrap();
    panel
        .views
        .field_submission_result(request, binding, view, false);
    assert_eq!(
        panel
            .views
            .inspector_snapshot()
            .unwrap()
            .pending
            .as_ref()
            .unwrap()
            .1,
        m
    );
    let expected = ProjectEditCursor {
        seq: before.seq + 2,
        ..before
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            panel.consume(&outcome);
        }
        panel.sync(&mut controller);
        if controller
            .blueprint_snapshot()
            .is_some_and(|snapshot| snapshot.edit_cursor == Some(expected))
            && !controller.has_pending_operation()
            && !controller.background_read_in_flight()
        {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(session.edit_cursor().unwrap(), expected);
    assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 2);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 2
    );
    assert_core_sdk_text(&session, asset, graph, node, field, &m, expected);
    assert_eq!(panel.sdk_parameter(&label), Some(input));
    assert!(
        panel.input_error(input).is_none(),
        "original success must clear busy-confirm error"
    );
    println!(
        "S2_REAL_SDK_STRING_INPUT_REFERENCE_COMPLETE {}",
        serde_json::json!({
            "request_n":request,"request_m":second,"command_n":receipt.command_id,
            "from":before,"to":expected,"result_bytes":reference.result_bytes,
            "input":field,"value_bytes":m.len(),"accepts":port.accepts.load(Ordering::SeqCst)-accepts,
            "input_error":panel.input_error(input)
        })
    );
}
