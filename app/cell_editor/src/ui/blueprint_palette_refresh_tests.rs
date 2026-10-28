//! 普通产品项目真实 Move 的能力核对不能重绘独立节点库表面。
use super::blueprint_tests::{create_asset, open, settle};
use super::*;
use crate::command::ProjectSelection;
use crate::project_controller::ProjectAssetTemplate;
use eui_winit::PlatformKind;

#[cfg(feature = "memory-first-authoring")]
#[test]
fn product_move_keeps_independent_palette_mesh_through_pending_and_ready() {
    let temporary = tempfile::Builder::new()
        .prefix("palette-move-")
        .tempdir()
        .unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_product_user_state_provider_for_test(temporary.path().join("state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("Move.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let asset = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, asset);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let availability = app.project_controller.blueprint_operation_availability();
        if availability
            .reason(availability.context, "blueprint.node_create")
            .is_none()
        {
            break;
        }
        settle(&mut app, None);
        assert!(
            std::time::Instant::now() < deadline,
            "create gate did not become ready"
        );
    }
    app.sync_blueprint_palette();
    let mut scene = eui::UiScene::from_boxed(app.blueprint_palette.widget());
    let size = Vec2::new(260., 600.);
    scene.update(size, Default::default());
    let before = scene.update(size, Default::default());
    let id = scene.root().id();
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let node = snapshot.document.nodes[0].id;
    let original_position = snapshot.document.nodes[0].position;
    let revision = snapshot.document_revision;
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let start = geometry.origin + (original_position + Vec2::new(30., 14.)) * geometry.scale;
    let writer = app.project_controller.pause_writer_for_test();
    let mut collector = input::UiInputCollector::default();
    collector.pointer_moved(start);
    collector.primary_pressed();
    let frame = app.update(
        &collector.next_frame_with_delta(None, 0.),
        Vec2::new(1440., 1000.),
    );
    app.process_frame(frame, Vec2::new(1440., 1000.));
    collector.pointer_moved(start + Vec2::new(70., 40.));
    let frame = app.update(
        &collector.next_frame_with_delta(None, 0.),
        Vec2::new(1440., 1000.),
    );
    app.process_frame(frame, Vec2::new(1440., 1000.));
    collector.primary_released();
    let frame = app.update(
        &collector.next_frame_with_delta(None, 0.),
        Vec2::new(1440., 1000.),
    );
    app.process_frame(frame, Vec2::new(1440., 1000.));
    let (_, position) = app
        .blueprint_views
        .submitted_move_for_test()
        .expect("real pointer release must submit one move");
    assert_ne!(position, original_position);
    assert!(app.project_controller.has_pending_operation());
    app.sync_blueprint_palette();
    app.blueprint_palette.invalidate_changed_views(&mut scene);
    let pending = scene.update(size, Default::default());
    assert_eq!(pending.timings.layout_passes, 0);
    assert!(!pending.timings.mesh_rebuilt);
    assert!(std::sync::Arc::ptr_eq(&before.mesh, &pending.mesh));
    writer.send(()).expect("release pending move");
    settle(&mut app, None);
    app.sync_blueprint_palette();
    app.blueprint_palette.invalidate_changed_views(&mut scene);
    let ready = scene.update(size, Default::default());
    assert_eq!(ready.timings.layout_passes, 0);
    assert!(!ready.timings.mesh_rebuilt);
    assert!(std::sync::Arc::ptr_eq(&before.mesh, &ready.mesh));
    assert_eq!(scene.root().id(), id);
    let moved = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(moved.document.node(node).unwrap().position, position);
    assert_eq!(moved.document_revision, revision + 1);
}
