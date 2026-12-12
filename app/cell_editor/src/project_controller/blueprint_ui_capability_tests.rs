//! 独立普通项目验收：只走默认 Provider、正式作品命令及全新 Session。
use super::*;
use std::time::Instant;

fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
    assert!(initial.error_code.is_none(), "{initial:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(outcome) = controller.poll_async() {
            let retrying_cursor_read = matches!(
                outcome.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy
                ))
            ) && !outcome.discard_submitted_edit
                && outcome
                    .status
                    .starts_with("project session edit cursor failed")
                && controller.has_pending_author_operation();
            assert!(
                outcome.error_code.is_none() || retrying_cursor_read,
                "{outcome:?}"
            );
        }
        if !controller.has_pending_operation()
            && !controller.has_pending_publication()
            && (controller.active_document().is_none() || controller.blueprint_snapshot().is_some())
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "ui v3 capability settle timed out"
        );
        std::thread::yield_now();
    }
}

fn fixture() -> (tempfile::TempDir, ProjectController, AssetId) {
    let temporary = tempfile::Builder::new()
        .prefix("reference-ui-v3-capability-")
        .tempdir()
        .unwrap();
    let mut controller = ProjectController::new();
    controller.set_product_user_state_provider_for_test(temporary.path().join("user-state"));
    let initial = controller.create_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Node.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut controller, initial);
    assert!(
        temporary
            .path()
            .join("Node.cell")
            .join(cell_project::publication::PROJECT_HEAD_PATH)
            .exists(),
        "fixture must use reference publication"
    );
    let initial = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    settle(&mut controller, initial);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
        .unwrap()
        .0;
    let initial = controller.open_document(controller.current_project_id().unwrap(), asset);
    settle(&mut controller, initial);
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .is_some()
    );
    (temporary, controller, asset)
}

fn availability(
    controller: &mut ProjectController,
) -> blueprint_editor_frontend::blueprint_availability::BlueprintAvailability {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let value = controller.blueprint_operation_availability();
        if value.blocked_reason.is_none() {
            return value;
        }
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        assert!(
            Instant::now() < deadline,
            "availability never ready: {value:?}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn reference_ui_v3_capability_uses_real_producers_and_retires_old_cursor() {
    let (_temporary, mut controller, _) = fixture();
    let before = controller.blueprint_snapshot().unwrap().clone();
    let ready = availability(&mut controller);
    let context = controller.blueprint_edit_context();
    for operation in [
        "blueprint.node_create",
        "blueprint.node_delete",
        "blueprint.node_move",
        "blueprint.pin_connect",
        "blueprint.pin_disconnect",
        "blueprint.property_set",
    ] {
        assert!(
            ready.reason(context, operation).is_none(),
            "{operation}: {ready:?}"
        );
    }
    assert!(ready.layout_only_organization);
    for operation in [
        "blueprint.organize",
        "blueprint.node_clone",
        "blueprint.nodes_duplicate",
        "blueprint.fragment_paste",
        "behavior.task_create",
    ] {
        assert!(
            ready.reason(context, operation).is_none(),
            "{operation}: {ready:?}"
        );
    }
    for operation in [
        "behavior.function_extract",
        "blueprint.clone",
        "blueprint.paste",
    ] {
        assert!(
            ready.reason(context, operation).is_some(),
            "unsupported operation enabled: {operation}"
        );
    }
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        before.document_revision
    );
    assert_eq!(
        controller.blueprint_snapshot().unwrap().edit_cursor,
        before.edit_cursor
    );
    let old_context = context.unwrap();
    let initial = controller.apply_blueprint_edit(crate::blueprint_actions::BlueprintEditAction {
        context: old_context,
        kind: crate::blueprint_actions::BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: math::Vec2::new(400., 200.),
        },
    });
    settle(&mut controller, initial);
    let refreshed = availability(&mut controller);
    assert_ne!(refreshed.context, Some(old_context));
    assert!(
        refreshed
            .reason(Some(old_context), "blueprint.node_create")
            .is_some(),
        "old context cannot reuse newly qualified capability"
    );
    assert!(
        refreshed
            .reason(controller.blueprint_edit_context(), "blueprint.node_create")
            .is_none()
    );
}

#[test]
fn reference_ui_v3_capability_busy_and_readonly_block_without_author_changes() {
    let (temporary, mut controller, asset) = fixture();
    let _ = availability(&mut controller);
    let before = controller.blueprint_snapshot().unwrap().clone();
    controller.external_command_pending = true;
    let busy = controller.blueprint_operation_availability();
    assert!(
        busy.blocked_reason.as_deref().unwrap().contains("正在处理"),
        "{busy:?}"
    );
    assert!(
        busy.reason(controller.blueprint_edit_context(), "blueprint.node_create")
            .is_some()
    );
    controller.external_command_pending = false;
    assert_eq!(
        controller.blueprint_snapshot().unwrap().edit_cursor,
        before.edit_cursor
    );
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        before.document_revision
    );
    let project = controller.current_project_id().unwrap();
    let initial = controller.save_project();
    settle(&mut controller, initial);
    let initial = controller.close_project();
    settle(&mut controller, initial);
    drop(controller);
    let mut reader = ProjectController::new();
    reader.set_product_user_state_provider_for_test(temporary.path().join("reader-state"));
    let initial = reader.open_project_path_with_access(
        &temporary.path().join("Node.cell"),
        "只读打开",
        ProjectAccessMode::ReadOnly,
    );
    settle(&mut reader, initial);
    let initial = reader.open_document(project, asset);
    settle(&mut reader, initial);
    let readonly = reader.blueprint_operation_availability();
    assert!(
        readonly.blocked_reason.as_deref().unwrap().contains("只读"),
        "{readonly:?}"
    );
    assert!(
        readonly
            .reason(reader.blueprint_edit_context(), "blueprint.node_create")
            .is_some()
    );
    assert!(!reader.blueprint_snapshot().unwrap().dirty);
}

#[test]
fn reference_ui_v3_capability_qualifies_document_switch_and_same_project_cold_source() {
    let (temporary, mut controller, asset) = fixture();
    let old = availability(&mut controller);
    let initial = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    settle(&mut controller, initial);
    let other = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(id, _, kind)| *kind == EditorKind::Blueprint && *id != asset)
        .unwrap()
        .0;
    let project = controller.current_project_id().unwrap();
    let initial = controller.open_document(project, other);
    settle(&mut controller, initial);
    let next = availability(&mut controller);
    assert_eq!(next.context.unwrap().asset, other);
    assert!(next.reason(old.context, "blueprint.node_create").is_some());
    // 此来源查询可尚未完成；关闭后仍须排空并拒绝旧 Session 的迟到回执。
    controller.invalidate_blueprint_operation_availability();
    let _ = controller.blueprint_operation_availability();
    let initial = controller.save_project();
    settle(&mut controller, initial);
    let initial = controller.close_project();
    settle(&mut controller, initial);
    let closed = controller.blueprint_operation_availability();
    assert!(closed.blocked_reason.is_some());
    let initial = controller.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Node.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut controller, initial);
    let initial = controller.open_document(project, asset);
    settle(&mut controller, initial);
    let reopened = availability(&mut controller);
    assert_eq!(reopened.context.unwrap().asset, asset);
    assert!(
        reopened
            .reason(controller.blueprint_edit_context(), "blueprint.node_create")
            .is_none()
    );
    assert!(
        reopened
            .reason(next.context, "blueprint.node_create")
            .is_some()
    );
    assert!(!controller.blueprint_snapshot().unwrap().dirty);
}

#[test]
fn reference_ui_v3_capability_worker_wakes_idle_host_and_keeps_authority_clean() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (_temporary, mut controller, _) = fixture();
    let before = controller.blueprint_snapshot().unwrap().clone();
    let wakes = Arc::new(AtomicUsize::new(0));
    let observed = wakes.clone();
    controller.set_host_completion_waker(Arc::new(move || {
        observed.fetch_add(1, Ordering::SeqCst);
    }));
    controller.invalidate_blueprint_operation_availability();
    let first = controller.blueprint_operation_availability();
    assert!(first.blocked_reason.is_some());
    let deadline = Instant::now() + Duration::from_secs(10);
    while wakes.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < deadline,
            "idle host never received capability completion wake"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let ready = availability(&mut controller);
    assert!(
        ready
            .reason(controller.blueprint_edit_context(), "blueprint.node_create")
            .is_none()
    );
    let after = controller.blueprint_snapshot().unwrap();
    assert_eq!(after.edit_cursor, before.edit_cursor);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.dirty, before.dirty);
}
