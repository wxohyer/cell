//! 作品修订和异步能力核对退役写入租约，但不能闪烁静态节点库。
use super::*;
use crate::blueprint_availability::{BlueprintAvailability, BlueprintOperationState};

fn ready(context: BlueprintEditContext) -> BlueprintAvailability {
    BlueprintAvailability {
        context: Some(context),
        operations: ["blueprint.node_create", "blueprint.library_call_create"]
            .into_iter()
            .map(|key| {
                (
                    key.into(),
                    BlueprintOperationState {
                        enabled: true,
                        reason: None,
                    },
                )
            })
            .collect(),
        ..Default::default()
    }
}
fn snapshot(
    scene: &eui::UiScene,
) -> (
    WidgetId,
    WidgetId,
    String,
    Vec<String>,
    Vec2,
    Vec<(WidgetId, Rect, bool)>,
    Option<String>,
) {
    let p = scene.root().as_any().downcast_ref::<Palette>().unwrap();
    let mut rows = Vec::new();
    for item in p.collapse().items() {
        let group = item.content().as_any().downcast_ref::<Rows>().unwrap();
        rows.extend(
            group
                .items()
                .iter()
                .map(|r| (r.id, r.bounds, r.visually_enabled())),
        );
    }
    (
        p.id,
        p.search.id(),
        p.query.clone(),
        p.collapse()
            .active_keys()
            .into_iter()
            .map(str::to_owned)
            .collect(),
        p.scroll.scroll_offset(),
        rows,
        p.blocked_reason(),
    )
}
#[test]
fn revision_pending_ready_preserves_palette_mesh_and_view_state_but_rejects_old_drop() {
    let palette = BlueprintPalette::new();
    let (mut context, mut geometry) = super::tests::context();
    palette.set_context(Some(context), Some(geometry), true);
    palette.set_operation_availability(ready(context));
    // 即使 Host 尚未撤下 writable，typed Pending 本身也必须禁止新写入。
    palette.set_operation_availability(BlueprintAvailability {
        pending: true,
        ..ready(context)
    });
    assert!(
        Row::new(NodeTemplate::Float, palette.state.clone())
            .intent()
            .is_none()
    );
    palette.set_operation_availability(ready(context));
    let mut widget = Palette::new(palette.state.clone());
    widget.filter("print");
    let mut scene = eui::UiScene::new(widget);
    let size = Vec2::new(250., 160.);
    scene.update(size, Default::default());
    let root = scene.root().id();
    scene.with_widget_mut(root, |w| {
        w.as_any_mut()
            .downcast_mut::<Palette>()
            .unwrap()
            .scroll
            .set_scroll_offset(Vec2::new(0., 35.))
    });
    scene.update(size, Default::default());
    let before = scene.update(size, Default::default());
    let original = snapshot(&scene);
    let mut drag = Row::new(NodeTemplate::PrintString, palette.state.clone());
    drag.begin(Vec2::ZERO);
    assert!(drag.drag.is_some());
    for step in 2..=6 {
        context.document_revision = step;
        context.project_revision = cell_project::ProjectRevision::new(step);
        geometry.context = context;
        palette.set_context(Some(context), Some(geometry), false);
        palette.set_operation_availability(BlueprintAvailability {
            pending: true,
            blocked_reason: None,
            ..ready(context)
        });
        assert!(drag.intent().is_none());
        palette.invalidate_changed_views(&mut scene);
        let pending = scene.update(size, Default::default());
        assert_eq!(pending.timings.layout_passes, 0);
        assert!(!pending.timings.mesh_rebuilt);
        assert!(Arc::ptr_eq(&before.mesh, &pending.mesh));
        assert_eq!(snapshot(&scene), original);
        palette.set_context(Some(context), Some(geometry), true);
        palette.set_operation_availability(ready(context));
        palette.invalidate_changed_views(&mut scene);
        let after = scene.update(size, Default::default());
        assert_eq!(after.timings.layout_passes, 0);
        assert!(!after.timings.mesh_rebuilt);
        assert_eq!(snapshot(&scene), original);
        assert_eq!(drag.intent().unwrap().context, context);
    }
    drag.finish(Vec2::new(300., 100.));
    assert!(palette.take_drops().is_empty());
    drag.begin(Vec2::ZERO);
    drag.finish(Vec2::new(300., 100.));
    assert_eq!(palette.take_drops().len(), 1);
}
#[test]
fn irrelevant_operations_stay_clean_but_create_permission_changes_repaint() {
    let palette = BlueprintPalette::new();
    let (context, geometry) = super::tests::context();
    palette.set_context(Some(context), Some(geometry), true);
    palette.set_operation_availability(ready(context));
    let mut scene = eui::UiScene::new(Palette::new(palette.state.clone()));
    let size = Vec2::new(250., 300.);
    scene.update(size, Default::default());
    let before = scene.update(size, Default::default());
    let mut availability = ready(context);
    for operation in ["project.undo", "blueprint.property_set"] {
        availability.operations.insert(
            operation.into(),
            BlueprintOperationState {
                enabled: false,
                reason: Some("禁用".into()),
            },
        );
        palette.set_operation_availability(availability.clone());
        palette.invalidate_changed_views(&mut scene);
        let frame = scene.update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.timings.mesh_rebuilt);
        assert!(Arc::ptr_eq(&before.mesh, &frame.mesh));
    }
    availability
        .operations
        .get_mut("blueprint.node_create")
        .unwrap()
        .enabled = false;
    palette.set_operation_availability(availability);
    palette.invalidate_changed_views(&mut scene);
    let frame = scene.update(size, Default::default());
    assert!(frame.timings.mesh_rebuilt);
    assert!(snapshot(&scene).6.is_some());
    let row = Row::new(NodeTemplate::Float, palette.state.clone());
    assert!(!row.visually_enabled());
    assert!(row.intent().is_none());
}

#[test]
fn real_readonly_catalog_and_search_still_refresh_visuals() {
    let palette = BlueprintPalette::new();
    let (context, geometry) = super::tests::context();
    palette.set_context(Some(context), Some(geometry), true);
    palette.set_operation_availability(ready(context));
    let mut scene = eui::UiScene::new(Palette::new(palette.state.clone()));
    let size = Vec2::new(250., 300.);
    scene.update(size, Default::default());
    scene.update(size, Default::default());
    let original = snapshot(&scene);
    let mut readonly = ready(context);
    readonly.blocked_reason = Some("项目只读".into());
    palette.set_context(Some(context), Some(geometry), false);
    palette.set_operation_availability(readonly);
    palette.invalidate_changed_views(&mut scene);
    assert!(scene.update(size, Default::default()).timings.mesh_rebuilt);
    assert_eq!(snapshot(&scene).6.as_deref(), Some("项目只读"));
    assert!(
        Row::new(NodeTemplate::Float, palette.state.clone())
            .intent()
            .is_none()
    );
    palette.set_library_catalog(vec![super::tests::library_entry(
        "org.cell.refresh",
        "测试目录",
    )]);
    palette.invalidate_changed_views(&mut scene);
    let catalog = scene.update(size, Default::default());
    assert!(catalog.timings.layout_passes > 0);
    assert_ne!(snapshot(&scene).5, original.5);
    let search = snapshot(&scene).1;
    assert!(
        palette.handle_action(
            &UiAction::new(search, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("delay".into())),
            &mut scene
        )
    );
    assert!(scene.update(size, Default::default()).timings.layout_passes > 0);
    assert_eq!(snapshot(&scene).2, "delay");
}
