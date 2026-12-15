//! 第三版独立验收：真实产品 Reference Provider、UI 意图和原项目事务。
use super::application_run_tests::project_notice;
use super::blueprint_tests::{create_asset, open, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::command::ProjectSelection;
use crate::project_controller::ProjectAssetTemplate;
use blueprint_editor::BlueprintNode;
use cell_project::ProjectSessionErrorCode;
use eui_winit::PlatformKind;
use input::UiInputCollector;

const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn product_app(temporary: &tempfile::TempDir, state: &str) -> CellEditor {
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_product_user_state_provider_for_test(temporary.path().join(state));
    app
}

fn fixture() -> (tempfile::TempDir, CellEditor, db::AssetId) {
    let temporary = tempfile::Builder::new()
        .prefix("reference-ui-v3-")
        .tempdir()
        .unwrap();
    let mut app = product_app(&temporary, "user-state");
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("Blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    assert!(
        temporary
            .path()
            .join("Blueprint.cell")
            .join(cell_project::publication::PROJECT_HEAD_PATH)
            .exists(),
        "must create current reference publication"
    );
    let asset = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, asset);
    assert!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .is_some()
    );
    (temporary, app, asset)
}

fn input(app: &mut CellEditor, collector: &mut UiInputCollector) {
    let frame = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
}

fn graph(app: &CellEditor) -> serde_json::Value {
    serde_json::to_value(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
    )
    .unwrap()
}

fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}

fn connect(
    from: &BlueprintNode,
    from_index: usize,
    to: &BlueprintNode,
    to_index: usize,
) -> BlueprintEditKind {
    BlueprintEditKind::Connect {
        from_node: from.id,
        from_pin: from.pin_id(from_index).unwrap(),
        to_node: to.id,
        to_pin: to.pin_id(to_index).unwrap(),
    }
}

fn reopen(
    temporary: &tempfile::TempDir,
    mut app: CellEditor,
    asset: db::AssetId,
    state: &str,
) -> CellEditor {
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    wait_for_document_recovery(&mut app);
    let outcome = app.project_controller.close_project();
    settle(&mut app, Some(outcome));
    drop(app);
    let mut cold = product_app(temporary, state);
    let outcome = cold
        .project_controller
        .open_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("Blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut cold, Some(outcome));
    open(&mut cold, asset);
    cold
}

fn key(app: &mut CellEditor, key: input::UiInputKey) {
    let mut collector = UiInputCollector::default();
    collector.key_input(key.clone(), true, false);
    input(app, &mut collector);
    collector.key_input(key, false, false);
    input(app, &mut collector);
}

fn right_click(app: &mut CellEditor, point: Vec2) {
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(point);
    collector.secondary_pressed();
    input(app, &mut collector);
    collector.secondary_released();
    input(app, &mut collector);
}

fn history(app: &mut CellEditor, command: &str) {
    app.handle_blueprint_command(command);
    settle(app, None);
}

fn wait_for_document_recovery(app: &mut CellEditor) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.project_controller.project_open_recovery_pending() {
        assert!(std::time::Instant::now() < deadline, "recovery timed out");
        settle(app, None);
        std::thread::yield_now();
    }
}

#[test]
fn reference_ui_v3_move_undo_redo_via_editor_commands_and_reopen() {
    let (temporary, mut app, asset) = fixture();
    wait_for_document_recovery(&mut app);
    let node = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .first()
        .unwrap()
        .id;
    let original = graph(&app);
    edit(
        &mut app,
        BlueprintEditKind::Move {
            node,
            position: Vec2::new(256., 119.),
        },
    );
    let moved = graph(&app);
    assert_ne!(moved, original);
    assert!(app.project_controller.can_undo());
    assert!(app.execute_command_id("edit.undo"));
    let mut status = String::new();
    app.with_workbench_mut(|workbench| status = workbench.chrome().status_left.clone());
    settle(&mut app, None);
    assert_eq!(graph(&app), original, "{status}");
    assert!(app.execute_command_id("edit.redo"));
    settle(&mut app, None);
    assert_eq!(graph(&app), moved);
    wait_for_document_recovery(&mut app);
    let cold = reopen(&temporary, app, asset, "cold-history-user-state");
    assert_eq!(graph(&cold), moved);
}

fn wait_for_available_create(app: &mut CellEditor) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        let availability = app.project_controller.blueprint_operation_availability();
        if availability
            .reason(
                app.project_controller.blueprint_edit_context(),
                "blueprint.node_create",
            )
            .is_none()
        {
            app.sync_blueprint_palette();
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "create availability never ready: {availability:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn popup_add(app: &mut CellEditor, query: &str, offset: Vec2) -> BlueprintNode {
    wait_for_available_create(app);
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let point = geometry.bounds.min + offset;
    let expected = geometry.screen_to_document(point).unwrap();
    for node in &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
    {
        let min = geometry.origin + node.position * geometry.scale;
        let max = min + node.size * geometry.scale;
        assert!(
            !(point.x >= min.x && point.x <= max.x && point.y >= min.y && point.y <= max.y),
            "QA popup point overlaps node {}: {point:?} in {min:?}..{max:?}",
            node.title
        );
    }
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .edit_cursor
        .unwrap()
        .seq;
    let ids: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    right_click(app, point);
    assert!(
        app.blueprint_views.node_search_open(),
        "blank secondary click must open search"
    );
    let mut collector = UiInputCollector::default();
    if query == "浮点" {
        // 走正式 Clipboard Command，覆盖 Native 曾出现文本已粘贴但候选未即时刷新的路径。
        collector.clipboard_command(input::UiInputCommand::Paste, Some(query.into()));
    } else {
        collector.insert_text(query);
    }
    input(app, &mut collector);
    // 搜索和鼠标移动均只是临时 UI，创建位置仍为首次右键的文档位置。
    collector.pointer_moved(point + Vec2::new(25., 18.));
    input(app, &mut collector);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .unwrap()
            .seq,
        before
    );
    key(app, input::UiInputKey::Enter);
    settle(app, None);
    assert!(!app.blueprint_views.node_search_open());
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(
        snapshot.edit_cursor.unwrap().seq,
        before + 1,
        "one accepted popup creates one transaction"
    );
    let added: Vec<_> = snapshot
        .document
        .nodes
        .iter()
        .filter(|n| !ids.contains(&n.id))
        .collect();
    assert_eq!(added.len(), 1);
    assert!(
        (added[0].position - expected).length() < 0.01,
        "popup must freeze original document position"
    );
    added[0].clone()
}

#[test]
fn reference_ui_v3_popup_create_wire_history_save_two_cold_opens() {
    let (temporary, mut app, asset) = fixture();
    let a = popup_add(&mut app, "Float", Vec2::new(380., 260.));
    let b = popup_add(&mut app, "浮点", Vec2::new(100., 420.));
    let sum = popup_add(&mut app, "Add", Vec2::new(650., 160.));
    edit(&mut app, connect(&a, 0, &sum, 0));
    let first = graph(&app);
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .edit_cursor
        .unwrap()
        .seq;
    edit(&mut app, connect(&b, 0, &sum, 0));
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .unwrap()
            .seq,
        before + 1
    );
    let replaced = graph(&app);
    history(&mut app, "blueprint-undo");
    assert_eq!(graph(&app), first);
    history(&mut app, "blueprint-redo");
    assert_eq!(graph(&app), replaced);
    edit(
        &mut app,
        BlueprintEditKind::Disconnect {
            node: sum.id,
            pin: sum.pin_id(0).unwrap(),
        },
    );
    let disconnected = graph(&app);
    history(&mut app, "blueprint-undo");
    assert_eq!(graph(&app), replaced);
    history(&mut app, "blueprint-redo");
    assert_eq!(graph(&app), disconnected);
    let mut cold = reopen(&temporary, app, asset, "cold-one");
    assert_eq!(graph(&cold), disconnected);
    assert!(!cold.project_controller.blueprint_snapshot().unwrap().dirty);
    for old in [&a, &b, &sum] {
        let snapshot = cold.project_controller.blueprint_snapshot().unwrap();
        let actual = snapshot.document.node(old.id).unwrap();
        assert_eq!(actual.pin_id(0), old.pin_id(0));
        assert_eq!(actual.position, old.position);
    }
    edit(&mut cold, connect(&a, 0, &sum, 1));
    let continued = graph(&cold);
    let reopened = reopen(&temporary, cold, asset, "cold-two");
    assert_eq!(graph(&reopened), continued);
    assert!(
        !reopened
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .dirty
    );
}

#[test]
fn reference_ui_v3_popup_escape_outside_and_switch_preserve_authority() {
    let (_temporary, mut app, asset) = fixture();
    let other = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, asset);
    wait_for_available_create(&mut app);
    let before = graph(&app);
    let revision = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document_revision;
    let cursor = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .edit_cursor;
    let dirty = app.project_controller.blueprint_snapshot().unwrap().dirty;
    let point = app.blueprint_views.canvas_geometry().unwrap().bounds.min + Vec2::new(450., 260.);
    right_click(&mut app, point);
    assert!(app.blueprint_views.node_search_open());
    key(&mut app, input::UiInputKey::Escape);
    assert!(!app.blueprint_views.node_search_open());
    assert_eq!(graph(&app), before);
    right_click(&mut app, point);
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(Vec2::new(5., 5.));
    collector.primary_pressed();
    input(&mut app, &mut collector);
    collector.primary_released();
    input(&mut app, &mut collector);
    assert!(!app.blueprint_views.node_search_open());
    assert_eq!(graph(&app), before);
    right_click(&mut app, point);
    assert!(app.blueprint_views.node_search_open());
    open(&mut app, other);
    assert!(!app.blueprint_views.node_search_open());
    key(&mut app, input::UiInputKey::Enter);
    open(&mut app, asset);
    assert_eq!(graph(&app), before);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document_revision,
        revision
    );
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor,
        cursor
    );
    assert_eq!(
        app.project_controller.blueprint_snapshot().unwrap().dirty,
        dirty
    );
}

#[test]
fn reference_ui_v3_failure_is_visible_and_does_not_lose_confirmed_or_next_success() {
    let (_temporary, mut app, _) = fixture();
    let stale = app.project_controller.blueprint_edit_context().unwrap();
    let first = popup_add(&mut app, "Float", Vec2::new(380., 260.));
    let confirmed = graph(&app);
    let cursor = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .edit_cursor;
    let outcome = app
        .project_controller
        .apply_blueprint_edit(BlueprintEditAction {
            context: stale,
            kind: BlueprintEditKind::Move {
                node: first.id,
                position: first.position + Vec2::new(40., 20.),
            },
        });
    let mut saw_failure = outcome.error_code.is_some();
    app.apply_project_outcome(outcome);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.project_controller.has_pending_operation() {
        if let Some(outcome) = app.project_controller.poll_async() {
            saw_failure |= outcome.error_code.is_some();
            app.apply_project_outcome(outcome);
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(saw_failure, "stale edit must return a definite failure");
    let feedback = app
        .blueprint_views
        .operation_feedback()
        .expect("rejected edit must remain visible in Blueprint feedback");
    assert!(
        feedback.contains("未完成") && feedback.contains("更新"),
        "{feedback}"
    );
    assert_eq!(graph(&app), confirmed);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor,
        cursor
    );
    settle(&mut app, None);
    let next = popup_add(&mut app, "Add", Vec2::new(650., 160.));
    assert_ne!(first.id, next.id);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert!(snapshot.document.node(first.id).is_some());
    assert!(snapshot.document.node(next.id).is_some());
    assert_eq!(snapshot.edit_cursor.unwrap().seq, cursor.unwrap().seq + 1);
}

#[test]
fn reference_ui_v3_failure_messages_explain_rejection_in_chinese() {
    use crate::project_controller::ProjectControllerErrorCode;
    for (code, reason) in [
        (ProjectSessionErrorCode::ReadOnly, "只读"),
        (ProjectSessionErrorCode::PermissionDenied, "权限"),
        (ProjectSessionErrorCode::Busy, "稍后"),
        (ProjectSessionErrorCode::Unsupported, "不支持"),
        (ProjectSessionErrorCode::RevisionConflict, "已更新"),
        (ProjectSessionErrorCode::InvalidTarget, "引脚"),
        (ProjectSessionErrorCode::RecoveryRequired, "恢复"),
    ] {
        let mut outcome = ProjectControllerOutcome::default();
        outcome.error_code = Some(ProjectControllerErrorCode::Session(code));
        let text = super::blueprint::blueprint_operation_failure_message(&outcome);
        assert!(text.contains(reason), "{code:?}: {text}");
        assert!(!text.contains("provider"));
    }
}

#[test]
fn reference_ui_v3_async_rejection_preserves_confirmed_authority_and_recovers() {
    let (_temporary, mut app, _) = fixture();
    let node = popup_add(&mut app, "Float", Vec2::new(380., 260.));
    let confirmed = graph(&app);
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        // Simulate a stale UI submitting a comment. The document adapter only supports layouts.
        kind: BlueprintEditKind::Organize {
            operation: blueprint_editor::organization::OrganizationOperation::PutComment {
                comment: blueprint_editor::CommentBox {
                    id: blueprint_editor::organization::new_presentation_id(),
                    title: "Note".into(),
                    position: [340., 220.],
                    size: [450., 280.],
                    color: [0.2, 0.4, 0.8, 0.3],
                    members: vec![node.id],
                },
            },
        },
    });
    assert!(
        app.project_controller.has_pending_operation(),
        "valid comment request must reach the asynchronous production command lane"
    );
    assert!(app.blueprint_views.operation_feedback().is_none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut rejected = false;
    while app.project_controller.has_pending_operation() {
        if let Some(outcome) = app.project_controller.poll_async() {
            rejected |= outcome.error_code.is_some();
            app.apply_project_outcome(outcome);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "asynchronous comment denial never retired"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(rejected);
    let feedback = app
        .blueprint_views
        .operation_feedback()
        .expect("late rejection must stay visible for the original graph");
    assert!(feedback.contains("不支持"), "{feedback}");
    let (_, kind, text) = project_notice(&app, "blueprint-input").expect("rejection Message");
    assert_eq!(kind, eui::MessageKind::Warning);
    assert_eq!(text, feedback);
    assert_eq!(graph(&app), confirmed);
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(after.edit_cursor, before.edit_cursor);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.dirty, before.dirty);
    settle(&mut app, None);
    let added = popup_add(&mut app, "Add", Vec2::new(650., 160.));
    assert!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(added.id)
            .is_some()
    );
    assert!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .is_some()
    );
}

#[test]
fn reference_ui_v3_unrelated_project_error_does_not_become_blueprint_feedback() {
    let (_temporary, mut app, _) = fixture();
    wait_for_available_create(&mut app);
    let before = graph(&app);
    app.apply_project_outcome(ProjectControllerOutcome {
        status: "unrelated project directory operation denied".into(),
        error_code: Some(
            crate::project_controller::ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::PermissionDenied,
            ),
        ),
        ..Default::default()
    });
    assert!(
        app.blueprint_views.operation_feedback().is_none(),
        "non-Blueprint project errors must not be attributed to this graph"
    );
    assert_eq!(graph(&app), before);
}

#[test]
fn reference_ui_v3_late_foreign_graph_failure_does_not_appear_on_current_graph() {
    let (_temporary, mut app, original) = fixture();
    wait_for_available_create(&mut app);
    let origin = crate::project_controller::BlueprintFailurePresentation {
        context: app.project_controller.blueprint_edit_context().unwrap(),
        binding_generation: app.project_controller.application_session_generation(),
    };
    let other = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, other);
    wait_for_available_create(&mut app);
    let current = graph(&app);
    let previous = project_notice(&app, "blueprint-input");
    app.apply_project_outcome(ProjectControllerOutcome {
        status: "late denied property from previous graph".into(),
        error_code: Some(
            crate::project_controller::ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::Unsupported,
            ),
        ),
        blueprint_failure: Some(origin),
        ..Default::default()
    });
    assert!(
        app.blueprint_views.operation_feedback().is_none(),
        "a late failure must retain its original graph owner"
    );
    assert_eq!(project_notice(&app, "blueprint-input"), previous);
    assert_eq!(graph(&app), current);
    open(&mut app, original);
    assert!(
        app.blueprint_views.operation_feedback().is_none(),
        "discarded foreign failure must not be stored for later display"
    );
}

#[test]
fn placement_popup_at_canvas_corner_reveals_only_after_accept_and_undoes_once() {
    let (_temporary, mut app, _) = fixture();
    let baseline = graph(&app);
    let before = app.blueprint_views.canvas_geometry().unwrap();
    let node = popup_add(
        &mut app,
        "Timeline",
        before.bounds.size() - Vec2::splat(48.),
    );
    let after = app.blueprint_views.canvas_geometry().unwrap();
    assert_eq!(after.scale, before.scale);
    let max = after.origin + (node.position + node.size) * after.scale;
    assert!(
        (after.bounds.max - max - Vec2::splat(16.)).length() < 0.01,
        "corner creation should just fit the node: {before:?} -> {after:?}, max={max:?}"
    );
    history(&mut app, "blueprint-undo");
    assert_eq!(graph(&app), baseline);
}
