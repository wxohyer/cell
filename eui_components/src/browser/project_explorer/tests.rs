use eui::{IconRequestCollector, OverlayKind, OverlayPointerPolicy, OverlayWidget, WidgetSurface};
use eui::{
    ContextMenu, IconRef, TreeViewState, UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    Widget, WidgetId, WidgetInvalidation,
};
use math::{Rect, Vec2};

use super::helpers::{drag_icon_bounds, item_icon_ref};
use super::*;

fn ready_model() -> ProjectExplorerModel {
    ProjectExplorerModel {
        generation: 1,
        state: ProjectExplorerState::Ready,
        title: "EXPLORER".into(),
        message: String::new(),
        can_undo: false,
        can_redo: false,
        items: vec![
            ProjectExplorerItem {
                key: "project".into(),
                parent_key: None,
                label: "Demo".into(),
                secondary: None,
                tooltip: Some("Demo.cell".into()),
                kind: ProjectExplorerItemKind::ProjectRoot,
                state: ProjectExplorerItemState::Clean,
                capabilities: ProjectExplorerCapabilities::default(),
            },
            ProjectExplorerItem {
                key: "folder:Blueprints".into(),
                parent_key: Some("project".into()),
                label: "Blueprints".into(),
                secondary: None,
                tooltip: None,
                kind: ProjectExplorerItemKind::Folder,
                state: ProjectExplorerItemState::Clean,
                capabilities: ProjectExplorerCapabilities::default(),
            },
            ProjectExplorerItem {
                key: "asset:player".into(),
                parent_key: Some("folder:Blueprints".into()),
                label: "Player".into(),
                secondary: Some("Blueprint".into()),
                tooltip: None,
                kind: ProjectExplorerItemKind::Blueprint,
                state: ProjectExplorerItemState::Dirty,
                capabilities: ProjectExplorerCapabilities::default(),
            },
        ],
    }
}

#[test]
fn explorer_scrollbar_drag_does_not_arm_resource_drag_or_relayout_rows() {
    for overlay in [false, true] {
        explorer_scrollbar_drag_does_not_arm_resource_drag_or_relayout_rows_for_mode(overlay);
    }
}

fn explorer_scrollbar_drag_does_not_arm_resource_drag_or_relayout_rows_for_mode(overlay: bool) {
    let mut model = ready_model();
    for index in 0..300 {
        let mut item = model.items[2].clone();
        item.key = format!("asset:{index:04}");
        item.label = format!("Resource {index:04}");
        item.parent_key = Some("project".into());
        model.items.push(item);
    }
    let mut explorer = ProjectExplorer::new();
    explorer.set_model(model).unwrap();
    explorer.restore_tree_state(&TreeViewState {
        selected_key: None,
        expanded_keys: vec!["project".into()],
    });
    let id = explorer.id();
    let mut scene = eui::UiScene::new(explorer);
    let size = Vec2::new(320., 360.);
    scene.update(size, eui::UiInput::default());
    // 初始主题装配会重建内部 ScrollView 样式，之后再配置本用例的轨道模式。
    scene.with_widget_mut_preserving_structure(id, |widget| {
        let explorer = widget
            .as_any_mut()
            .downcast_mut::<ProjectExplorer>()
            .unwrap();
        explorer.tree_scroll.style_mut().scrollbar.overlay = overlay;
    });
    scene.update(size, eui::UiInput::default());
    scene.with_widget(id, |widget| {
        let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
        assert_eq!(
            explorer.tree_scroll.invalidation(),
            WidgetInvalidation::Clean
        );
        assert_eq!(explorer.tree().invalidation(), WidgetInvalidation::Clean);
        assert_eq!(
            explorer.context_menu.invalidation(),
            WidgetInvalidation::Clean
        );
    });
    let idle = scene.update(size, eui::UiInput::default());
    assert_eq!(
        idle.timings.layout_passes, 0,
        "paint must consume active child invalidation"
    );
    let start = scene
        .with_widget(id, |widget| {
            let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
            let viewport = explorer.tree_scroll.viewport_rect();
            let scrollbar = explorer.tree_scroll.style().scrollbar;
            assert_eq!(scrollbar.overlay, overlay);
            assert!(explorer.tree_scroll.vertical_scroll_range() > 0.);
            Vec2::new(
                if overlay {
                    viewport.max.x - scrollbar.padding - scrollbar.thickness * 0.5
                } else {
                    viewport.max.x + scrollbar.padding + scrollbar.thickness * 0.5
                },
                viewport.min.y
                    + if overlay { scrollbar.padding } else { 0. }
                    + scrollbar.min_thumb_size * 0.5,
            )
        })
        .unwrap();
    // 先 hover 显示轨道，再验证命中的是实际滚动条，而不是资源树行。
    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: start,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert!(
        scene
            .with_widget(id, |widget| {
                let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                explorer.tree_scroll.captures_pointer_before_children(start)
            })
            .unwrap(),
        "overlay={overlay}: 测试必须命中滚动条轨道"
    );
    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    let mut last_offset = 0.;
    for delta in [24., 72., 120., 180.] {
        let frame = scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: start + Vec2::new(0., delta),
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
        );
        let offset = scene
            .with_widget(id, |widget| {
                let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                assert!(
                    explorer.drag.candidate.is_none(),
                    "scrollbar must not arm a resource drag (layout_passes={}, offset={})",
                    frame.timings.layout_passes,
                    explorer.tree_scroll.scroll_offset().y,
                );
                assert!(explorer.drag.entries.is_empty());
                explorer.tree_scroll.scroll_offset().y
            })
            .unwrap();
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(
            offset > last_offset,
            "every thumb Move must advance the viewport"
        );
        last_offset = offset;
    }
    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: start + Vec2::new(0., 180.),
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
    );
    assert_drag_cleared(&scene, id);
}

#[test]
fn model_builds_hierarchy_and_preserves_state_by_key() {
    let mut explorer = ProjectExplorer::new();
    explorer.set_model(ready_model()).unwrap();
    let mut state = explorer.tree_state();
    state.selected_key = Some("asset:player".into());
    state.expanded_keys = vec!["folder:Blueprints".into(), "project".into()];
    explorer.restore_tree_state(&state);

    let mut updated = ready_model();
    updated.generation = 2;
    updated.items[2].label = "Player Controller".into();
    explorer.set_model(updated).unwrap();

    assert_eq!(explorer.tree_state(), state);
    assert_eq!(explorer.visible_item_count(), 3);
}

#[test]
fn selection_maps_to_select_and_preview_while_activation_pins() {
    let mut explorer = ProjectExplorer::new();
    explorer.set_model(ready_model()).unwrap();
    let selection = UiAction::new(explorer.tree_id(), UiActionKind::SelectionChanged)
        .with_value(UiActionValue::Selection {
            index: 2,
            key: Some(UiSelectionKey::Text("asset:player".into())),
        });
    assert_eq!(
        explorer.actions_from_ui(&selection),
        vec![
            ProjectExplorerAction::Select {
                key: "asset:player".into()
            },
            ProjectExplorerAction::OpenPreview {
                key: "asset:player".into()
            }
        ]
    );

    let activation = UiAction::new(explorer.tree_id(), UiActionKind::Activated).with_value(
        UiActionValue::Selection {
            index: 2,
            key: Some(UiSelectionKey::Text("asset:player".into())),
        },
    );
    assert_eq!(
        explorer.actions_from_ui(&activation),
        vec![ProjectExplorerAction::OpenPinned {
            key: "asset:player".into()
        }]
    );
}

#[test]
fn invalid_models_reject_missing_parents_and_cycles() {
    let mut explorer = ProjectExplorer::new();
    let mut model = ready_model();
    model.items[1].parent_key = Some("missing".into());
    assert_eq!(
        explorer.set_model(model),
        Err(ProjectExplorerModelError::MissingParent("missing".into()))
    );

    let mut model = ready_model();
    model.items[0].parent_key = Some("folder:Blueprints".into());
    assert!(matches!(
        explorer.set_model(model),
        Err(ProjectExplorerModelError::Cycle(_))
    ));
}

#[test]
fn first_frame_and_large_model_are_visible() {
    let mut explorer = ProjectExplorer::new();
    let mut model = ready_model();
    for index in 0..10_000 {
        model.items.push(ProjectExplorerItem {
            key: format!("asset:{index}"),
            parent_key: Some("folder:Blueprints".into()),
            label: format!("Asset {index:05}"),
            secondary: None,
            tooltip: None,
            kind: ProjectExplorerItemKind::Binary,
            state: ProjectExplorerItemState::Clean,
            capabilities: ProjectExplorerCapabilities::default(),
        });
    }
    explorer.set_model(model).unwrap();
    explorer.restore_tree_state(&TreeViewState {
        selected_key: None,
        expanded_keys: vec!["project".into(), "folder:Blueprints".into()],
    });
    explorer.layout(Vec2::ZERO, Vec2::new(260.0, 240.0));
    let mut font = eui::FontAtlas::default();
    let mut renderer = eui::Renderer::new(&mut font, None);
    explorer.render(&mut renderer);
    let mesh = renderer.into_mesh();

    assert_eq!(explorer.visible_item_count(), 10_003);
    assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
    assert_eq!(explorer.tree_scroll.bounds().height(), 205.0);
    assert!(explorer.tree_scroll.vertical_scroll_range() > 0.0);
    assert_eq!(explorer.tree().style().border_color, None);
    assert_eq!(explorer.tree().style().border_width, 0.0);
}

#[test]
fn secondary_click_opens_rename_delete_context_menu() {
    let mut model = ready_model();
    model.items[2].capabilities.rename = true;
    model.items[2].capabilities.delete = true;
    let mut explorer = ProjectExplorer::new();
    explorer.set_model(model).unwrap();
    explorer.restore_tree_state(&TreeViewState {
        selected_key: None,
        expanded_keys: vec!["project".into(), "folder:Blueprints".into()],
    });
    let explorer_id = explorer.id();
    let context_id = explorer.context_menu.id();
    let mut scene = eui::UiScene::new(explorer);
    let size = Vec2::new(260.0, 300.0);
    scene.update(size, eui::UiInput::default());
    let row = scene
        .with_widget(explorer_id, |widget| {
            widget
                .as_any()
                .downcast_ref::<ProjectExplorer>()
                .unwrap()
                .tree()
                .row_bounds_for_key("asset:player")
                .unwrap()
        })
        .unwrap();
    let position = (row.min + row.max) * 0.5;
    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position,
                pressed: true,
                released: false,
            }),
            secondary_pointer_pressed: true,
            ..eui::UiInput::default()
        },
    );

    assert_eq!(scene.overlay_manager().entries().len(), 1);
    let menu = scene
        .with_widget(context_id, |widget| {
            widget
                .as_any()
                .downcast_ref::<ContextMenu>()
                .unwrap()
                .clone()
        })
        .unwrap();
    assert!(menu.is_visible());
    assert_eq!(
        menu.items()
            .iter()
            .map(|item| (item.label.as_str(), item.enabled))
            .collect::<Vec<_>>(),
        vec![("重命名", true), ("删除", true)]
    );

    let rename_action = UiAction::new(context_id, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(
                scene
                    .with_widget(explorer_id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<ProjectExplorer>()
                            .unwrap()
                            .context_rename
                    })
                    .unwrap(),
            )),
        },
    );
    let mapped = scene
        .with_widget_mut(explorer_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ProjectExplorer>()
                .unwrap()
                .actions_from_ui(&rename_action)
        })
        .unwrap();
    assert_eq!(
        mapped,
        vec![ProjectExplorerAction::BeginRename {
            key: "asset:player".into()
        }]
    );
    assert_eq!(
        scene
            .with_widget(explorer_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectExplorer>()
                    .unwrap()
                    .rename_target()
                    .map(str::to_owned)
            })
            .flatten(),
        Some("asset:player".into())
    );
}

#[test]
fn pointer_drag_emits_transactional_tree_drop_action() {
    let mut model = ready_model();
    model.items[0].capabilities.create = true;
    model.items[1].capabilities.create = true;
    model.items[2].capabilities.duplicate = true;
    model.items.push(ProjectExplorerItem {
        key: "folder:UI".into(),
        parent_key: Some("project".into()),
        label: "UI".into(),
        secondary: None,
        tooltip: None,
        kind: ProjectExplorerItemKind::Folder,
        state: ProjectExplorerItemState::Clean,
        capabilities: ProjectExplorerCapabilities {
            create: true,
            ..ProjectExplorerCapabilities::default()
        },
    });
    let mut explorer = ProjectExplorer::new();
    explorer.set_model(model).unwrap();
    explorer.restore_tree_state(&TreeViewState {
        selected_key: Some("asset:player".into()),
        expanded_keys: vec!["project".into(), "folder:Blueprints".into()],
    });
    let explorer_id = explorer.id();
    let mut scene = eui::UiScene::new(explorer);
    let size = Vec2::new(260.0, 320.0);
    scene.update(size, eui::UiInput::default());
    let (source, target) = scene
        .with_widget(explorer_id, |widget| {
            let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
            (
                explorer.tree().row_bounds_for_key("asset:player").unwrap(),
                explorer.tree().row_bounds_for_key("folder:UI").unwrap(),
            )
        })
        .unwrap();
    let source = (source.min + source.max) * 0.5;
    let target = (target.min + target.max) * 0.5;
    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: source,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..eui::UiInput::default()
        },
    );
    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: target,
                pressed: true,
                released: false,
            }),
            ..eui::UiInput::default()
        },
    );
    let preview = scene
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == explorer_id && entry.kind == OverlayKind::DragPreview)
        .cloned()
        .expect("active tree drag should register a global drag preview");
    assert_eq!(preview.pointer_policy, OverlayPointerPolicy::PassThrough);
    assert_eq!(preview.bounds.min, target + Vec2::new(12.0, 12.0));
    let preview_mesh = scene
        .with_widget(explorer_id, |widget| {
            let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
            let mut requests = IconRequestCollector::new(preview.bounds, 2.0);
            explorer.collect_icon_requests(&mut requests);
            assert_eq!(requests.len(), 1, "drag preview prepares its scene icon");
            assert_eq!(drag_icon_bounds(preview.bounds).size(), Vec2::splat(16.0));
            let mut font = eui::FontAtlas::default();
            let mut renderer = eui::Renderer::new(&mut font, None);
            explorer.render_overlay(&mut renderer);
            renderer.into_mesh()
        })
        .unwrap();
    assert!(!preview_mesh.vertices.is_empty());
    assert!(!preview_mesh.glyphs.is_empty());
    let (drag_target, drag_label, drag_icon) = scene
        .with_widget(explorer_id, |widget| {
            let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
            let candidate = explorer.drag.candidate.as_ref().unwrap();
            let item = explorer.items.get(&candidate.key).unwrap();
            (
                explorer.drag_target.clone(),
                item.label.clone(),
                item_icon_ref(&item.kind),
            )
        })
        .unwrap();
    assert_eq!(drag_target.as_deref(), Some("folder:UI"));
    assert_eq!(drag_label, "Player");
    assert_eq!(
        drag_icon.as_ref().map(IconRef::as_str),
        Some("cell/resources/blueprint-scene")
    );
    let dropped = scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: target,
                pressed: false,
                released: true,
            }),
            ..eui::UiInput::default()
        },
    );
    assert!(
        scene.overlay_manager().entries().iter().all(|entry| {
            entry.owner != explorer_id || entry.kind != OverlayKind::DragPreview
        })
    );
    let action = dropped
        .actions
        .iter()
        .find(|action| action.source == explorer_id && action.kind == UiActionKind::Moved)
        .cloned()
        .expect("drag release should emit a ProjectExplorer move action");
    let mapped = scene
        .with_widget_mut(explorer_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ProjectExplorer>()
                .unwrap()
                .actions_from_ui(&action)
        })
        .unwrap();
    assert_eq!(
        mapped,
        vec![ProjectExplorerAction::DropEntries {
            keys: vec!["asset:player".into()],
            destination_key: "folder:UI".into(),
            copy: false,
        }]
    );
}

fn external_target(
    key: &str,
    bounds: Rect,
    accepted: &[&str],
) -> ProjectExplorerExternalDropTarget {
    ProjectExplorerExternalDropTarget {
        key: key.into(),
        bounds,
        accepted_keys: accepted.iter().map(|key| (*key).into()).collect(),
    }
}

fn external_bounds() -> Rect {
    Rect::from_min_max(Vec2::new(340., 80.), Vec2::new(650., 300.))
}

fn external_drag_scene() -> (eui::UiScene, WidgetId, Vec2, Vec2) {
    let mut model = ready_model();
    let mut other = model.items[2].clone();
    other.key = "asset:other".into();
    other.label = "Other".into();
    model.items.push(other);
    let mut explorer = ProjectExplorer::new();
    explorer.set_model(model).unwrap();
    explorer.restore_tree_state(&TreeViewState {
        selected_key: Some("asset:player".into()),
        expanded_keys: vec!["project".into(), "folder:Blueprints".into()],
    });
    explorer
        .set_external_drop_targets(vec![external_target(
            "viewport",
            external_bounds(),
            &["asset:player"],
        )])
        .unwrap();
    let id = explorer.id();
    let frame = eui::Frame::none().with_inner_margin(eui::Margin::new(20., 420., 30., 50.));
    let mut scene = eui::UiScene::new(eui::FrameContainer::new(frame, Box::new(explorer)));
    let size = Vec2::new(700., 400.);
    scene.update(size, eui::UiInput::default());
    let source = scene
        .with_widget(id, |widget| {
            let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
            assert_eq!(explorer.bounds.min, Vec2::new(20., 30.));
            assert_eq!(explorer.bounds.size(), Vec2::new(260., 320.));
            let row = explorer.tree().row_bounds_for_key("asset:player").unwrap();
            (row.min + row.max) * 0.5 - explorer.tree_scroll.scroll_offset()
        })
        .unwrap();
    (scene, id, size, source)
}

fn begin_routed_drag(scene: &mut eui::UiScene, size: Vec2, source: Vec2, position: Vec2) {
    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: source,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        },
    );
}

fn end_routed_drag(scene: &mut eui::UiScene, size: Vec2, position: Vec2) -> eui::UiFrame {
    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
    )
}

fn mapped_actions(
    scene: &mut eui::UiScene,
    id: WidgetId,
    frame: &eui::UiFrame,
) -> Vec<ProjectExplorerAction> {
    scene
        .with_widget_mut(id, |widget| {
            let explorer = widget
                .as_any_mut()
                .downcast_mut::<ProjectExplorer>()
                .unwrap();
            frame
                .actions
                .iter()
                .flat_map(|action| explorer.actions_from_ui(action))
                .collect()
        })
        .unwrap()
}

fn assert_drag_cleared(scene: &eui::UiScene, id: WidgetId) {
    scene
        .with_widget(id, |widget| {
            let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
            assert!(explorer.drag.candidate.is_none());
            assert!(explorer.drag.entries.is_empty());
            assert!(!explorer.drag_has_target());
        })
        .unwrap();
    assert!(
        scene
            .overlay_manager()
            .entries()
            .iter()
            .all(|entry| { entry.owner != id || entry.kind != OverlayKind::DragPreview })
    );
}

#[test]
fn pointer_external_drop_emits_one_custom_intent_in_scene_coordinates() {
    let (mut scene, id, size, source) = external_drag_scene();
    let target = Vec2::new(420., 180.);
    begin_routed_drag(&mut scene, size, source, target);
    scene
        .with_widget(id, |widget| {
            let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
            assert!(explorer.drag_has_target());
            assert!(explorer.drag_target.is_none());
            assert_eq!(explorer.external_drag_target.as_deref(), Some("viewport"));
        })
        .unwrap();
    assert!(scene.overlay_manager().entries().iter().any(|entry| {
        entry.owner == id
            && entry.kind == OverlayKind::DragPreview
            && entry.bounds.min == target + Vec2::new(12., 12.)
    }));
    let frame = end_routed_drag(&mut scene, size, target);
    assert!(
        frame
            .actions
            .iter()
            .all(|action| action.source != id || action.kind != UiActionKind::Moved)
    );
    let custom = frame
        .actions
        .iter()
        .find(|action| action.source == id && action.kind == UiActionKind::Custom)
        .unwrap();
    assert_eq!(custom.value, UiActionValue::Text("external_drop".into()));
    assert_eq!(
        mapped_actions(&mut scene, id, &frame),
        vec![ProjectExplorerAction::DropOnTarget {
            keys: vec!["asset:player".into()],
            target: "viewport".into(),
            position: target,
        }]
    );
    assert!(mapped_actions(&mut scene, id, &frame).is_empty());
    assert_drag_cleared(&scene, id);
}

#[test]
fn pointer_external_drop_uses_release_position_and_stable_overlap_priority() {
    let (mut scene, id, size, source) = external_drag_scene();
    let left = Rect::from_min_max(Vec2::new(340., 80.), Vec2::new(470., 300.));
    let right = Rect::from_min_max(Vec2::new(480., 80.), Vec2::new(650., 300.));
    scene
        .with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ProjectExplorer>()
                .unwrap()
                .set_external_drop_targets(vec![
                    external_target("left", left, &["asset:player"]),
                    external_target("right", right, &["asset:player"]),
                    external_target("overlap", right, &["asset:player"]),
                ])
                .unwrap();
        })
        .unwrap();
    begin_routed_drag(&mut scene, size, source, Vec2::new(400., 160.));
    let position = Vec2::new(550., 180.);
    let frame = end_routed_drag(&mut scene, size, position);
    assert_eq!(
        mapped_actions(&mut scene, id, &frame),
        vec![ProjectExplorerAction::DropOnTarget {
            keys: vec!["asset:player".into()],
            target: "right".into(),
            position,
        }]
    );
    assert_drag_cleared(&scene, id);

    begin_routed_drag(&mut scene, size, source, position);
    let frame = end_routed_drag(&mut scene, size, Vec2::new(680., 350.));
    assert!(mapped_actions(&mut scene, id, &frame).is_empty());
    assert_drag_cleared(&scene, id);
}

#[test]
fn pointer_external_drop_requires_every_selected_key_and_fresh_authorization() {
    for invalidate in 0..4 {
        let (mut scene, id, size, source) = external_drag_scene();
        if invalidate == 0 {
            scene
                .with_widget_mut(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .unwrap()
                        .set_multi_selection(vec!["asset:player".into(), "asset:other".into()])
                        .unwrap();
                })
                .unwrap();
        }
        let position = Vec2::new(420., 180.);
        begin_routed_drag(&mut scene, size, source, position);
        scene
            .with_widget_mut(id, |widget| {
                let explorer = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .unwrap();
                match invalidate {
                    0 => assert!(
                        !explorer.drag_has_target(),
                        "partial selection must be rejected"
                    ),
                    1 => explorer.set_external_drop_targets(Vec::new()).unwrap(),
                    2 | 3 => {
                        let mut model = explorer.model().clone();
                        model.generation += 1;
                        if invalidate == 3 {
                            model.items.retain(|item| item.key != "asset:player");
                        }
                        explorer.set_model(model).unwrap();
                        assert!(explorer.external_drop_targets.is_empty());
                    }
                    _ => unreachable!(),
                }
            })
            .unwrap();
        let frame = end_routed_drag(&mut scene, size, position);
        assert!(mapped_actions(&mut scene, id, &frame).is_empty());
        assert_drag_cleared(&scene, id);
    }
}

#[test]
fn cancelled_tree_drag_cannot_rearm_a_click_until_a_new_down() {
    for escape in [false, true] {
        let (mut scene, id, size, source) = external_drag_scene();
        begin_routed_drag(&mut scene, size, source, source + Vec2::new(10., 0.));
        scene
            .with_widget_mut(id, |widget| {
                let explorer = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .unwrap();
                explorer.select_tree_key("asset:other");
                if !escape {
                    explorer.cancel_drag();
                }
            })
            .unwrap();
        let frame = scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: source,
                    pressed: true,
                    released: false,
                }),
                cancel: escape,
                ..Default::default()
            },
        );
        assert!(mapped_actions(&mut scene, id, &frame).is_empty());
        // A held-pointer Move after Escape must not establish a new child press.
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: source,
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
        );
        let frame = end_routed_drag(&mut scene, size, source);
        assert!(mapped_actions(&mut scene, id, &frame).is_empty());
        scene
            .with_widget(id, |widget| {
                let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                assert_eq!(explorer.selected_key(), Some("asset:other".into()));
            })
            .unwrap();
        assert_drag_cleared(&scene, id);
    }
}

#[test]
fn pointer_external_drop_cancel_releases_state_without_a_move() {
    for cancel in 0..3 {
        let (mut scene, id, size, source) = external_drag_scene();
        let position = Vec2::new(420., 180.);
        begin_routed_drag(&mut scene, size, source, position);
        let frame = match cancel {
            0 => scene.update(size, eui::UiInput::default()),
            1 => scene.update(
                size,
                eui::UiInput {
                    window_focused: Some(false),
                    ..Default::default()
                },
            ),
            2 => {
                scene
                    .with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<ProjectExplorer>()
                            .unwrap()
                            .cancel_drag();
                    })
                    .unwrap();
                end_routed_drag(&mut scene, size, position)
            }
            _ => unreachable!(),
        };
        assert!(mapped_actions(&mut scene, id, &frame).is_empty());
        assert_drag_cleared(&scene, id);
        let frame = end_routed_drag(&mut scene, size, position);
        assert!(mapped_actions(&mut scene, id, &frame).is_empty());
        scene.update(
            size,
            eui::UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
        );
        begin_routed_drag(&mut scene, size, source, position);
        let frame = end_routed_drag(&mut scene, size, position);
        assert!(matches!(
            mapped_actions(&mut scene, id, &frame).as_slice(),
            [ProjectExplorerAction::DropOnTarget { .. }]
        ));
    }
}

#[test]
fn pointer_internal_folder_drop_takes_precedence_over_external_overlap() {
    let (mut scene, id, size, source) = external_drag_scene();
    let folder = scene
        .with_widget_mut(id, |widget| {
            let explorer = widget
                .as_any_mut()
                .downcast_mut::<ProjectExplorer>()
                .unwrap();
            explorer
                .set_external_drop_targets(vec![external_target(
                    "overlap",
                    Rect::from_min_max(Vec2::ZERO, size),
                    &["asset:player"],
                )])
                .unwrap();
            let row = explorer
                .tree()
                .row_bounds_for_key("folder:Blueprints")
                .unwrap();
            (row.min + row.max) * 0.5
        })
        .unwrap();
    begin_routed_drag(&mut scene, size, source, folder);
    let frame = end_routed_drag(&mut scene, size, folder);
    assert_eq!(
        mapped_actions(&mut scene, id, &frame),
        vec![ProjectExplorerAction::DropEntries {
            keys: vec!["asset:player".into()],
            destination_key: "folder:Blueprints".into(),
            copy: false,
        }]
    );
    assert_drag_cleared(&scene, id);

    begin_routed_drag(&mut scene, size, source, source + Vec2::new(8., 0.));
    let frame = end_routed_drag(&mut scene, size, source);
    assert!(
        mapped_actions(&mut scene, id, &frame).is_empty(),
        "an asset row cannot become an external target"
    );
    assert_drag_cleared(&scene, id);
}

#[test]
fn queued_pointer_drops_preserve_each_completed_intent_before_a_later_cancel() {
    let (scene, id, size, source) = external_drag_scene();
    let mut runtime = eui::UiRuntime::new(scene);
    let positions = [Vec2::new(400., 140.), Vec2::new(550., 240.)];
    for position in positions {
        runtime.pointer_moved(source);
        runtime.pointer_pressed();
        runtime.pointer_moved(position);
        runtime.pointer_released();
    }
    runtime.pointer_moved(source);
    runtime.pointer_pressed();
    runtime.pointer_moved(positions[0]);
    runtime.pointer_left();
    let frame = runtime.update(size);
    let drops: Vec<_> = mapped_actions(runtime.scene_mut(), id, &frame)
        .into_iter()
        .filter(|action| matches!(action, ProjectExplorerAction::DropOnTarget { .. }))
        .collect();
    assert_eq!(
        drops,
        positions
            .into_iter()
            .map(|position| ProjectExplorerAction::DropOnTarget {
                keys: vec!["asset:player".into()],
                target: "viewport".into(),
                position,
            })
            .collect::<Vec<_>>()
    );
    assert!(
        mapped_actions(runtime.scene_mut(), id, &frame)
            .into_iter()
            .all(|action| !matches!(action, ProjectExplorerAction::DropOnTarget { .. }))
    );
    assert_drag_cleared(runtime.scene(), id);
}

#[test]
fn external_drop_configuration_rejects_invalid_input_atomically() {
    let mut explorer = ProjectExplorer::new();
    explorer.set_model(ready_model()).unwrap();
    let valid = external_target("viewport", external_bounds(), &["asset:player"]);
    explorer
        .set_external_drop_targets(vec![valid.clone()])
        .unwrap();
    let invalid = [
        vec![external_target("", external_bounds(), &["asset:player"])],
        vec![valid.clone(), valid.clone()],
        vec![external_target(
            "bad",
            Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            &["asset:player"],
        )],
        vec![external_target(
            "bad",
            Rect::from_min_max(Vec2::ZERO, Vec2::new(f32::NAN, 1.)),
            &["asset:player"],
        )],
        vec![external_target("bad", external_bounds(), &["missing"])],
        vec![valid.clone(); 33],
        vec![ProjectExplorerExternalDropTarget {
            key: "too-many-keys".into(),
            bounds: external_bounds(),
            accepted_keys: vec!["asset:player".into(); 65_537],
        }],
    ];
    for targets in invalid {
        assert!(explorer.set_external_drop_targets(targets).is_err());
        assert_eq!(explorer.external_drop_targets, vec![valid.clone()]);
    }
}

#[test]
fn writable_toolbar_maps_to_semantic_actions_and_rename_cancel_is_non_mutating() {
    let mut model = ready_model();
    model.can_undo = true;
    model.can_redo = true;
    model.items[0].capabilities.create = true;
    model.items[1].capabilities.create = true;
    model.items[1].capabilities.rename = true;
    model.items[1].capabilities.delete = true;
    model.items[2].capabilities.rename = true;
    model.items[2].capabilities.duplicate = true;
    model.items[2].capabilities.delete = true;
    let mut explorer = ProjectExplorer::new();
    explorer.set_model(model).unwrap();
    explorer.restore_tree_state(&TreeViewState {
        selected_key: Some("asset:player".into()),
        expanded_keys: vec!["project".into(), "folder:Blueprints".into()],
    });

    assert_eq!(explorer.activate_toolbar(2), Some("begin_rename"));
    assert_eq!(explorer.rename_target(), Some("asset:player"));
    let begin = UiAction::new(explorer.id(), UiActionKind::Activated)
        .with_value(UiActionValue::Text("begin_rename".into()));
    assert_eq!(
        explorer.actions_from_ui(&begin),
        vec![ProjectExplorerAction::BeginRename {
            key: "asset:player".into()
        }]
    );
    let submit = UiAction::new(explorer.rename_input.id(), UiActionKind::Submitted)
        .with_value(UiActionValue::Text("Hero".into()));
    assert_eq!(
        explorer.actions_from_ui(&submit),
        vec![ProjectExplorerAction::CommitRename {
            key: "asset:player".into(),
            name: "Hero".into(),
        }]
    );
    let tree_id = explorer.tree_id();
    let rename_id = explorer.rename_input_id();
    let mut scene = eui::UiScene::new(explorer);
    let size = Vec2::new(260.0, 320.0);
    scene.update(size, eui::UiInput::default());
    scene.request_focus(rename_id);
    scene.update(size, eui::UiInput::default());
    scene.request_focus(tree_id);
    scene.update(size, eui::UiInput::default());
    let explorer = scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<ProjectExplorer>()
        .unwrap();
    assert_eq!(explorer.rename_target(), None);
    assert_eq!(explorer.model().items[2].label, "Player");

    assert_eq!(explorer.activate_toolbar(4), Some("delete_impact"));
    let impact = UiAction::new(explorer.id(), UiActionKind::Activated)
        .with_value(UiActionValue::Text("delete_impact".into()));
    assert_eq!(
        explorer.actions_from_ui(&impact),
        vec![ProjectExplorerAction::DeleteImpactRequested {
            key: "asset:player".into()
        }]
    );
    assert_eq!(explorer.activate_toolbar(4), Some("delete_confirmed"));
    let confirmed = UiAction::new(explorer.id(), UiActionKind::Activated)
        .with_value(UiActionValue::Text("delete_confirmed".into()));
    assert_eq!(
        explorer.actions_from_ui(&confirmed),
        vec![ProjectExplorerAction::DeleteConfirmed {
            key: "asset:player".into()
        }]
    );

    for (index, expected) in [
        (5, ProjectExplorerAction::Undo),
        (6, ProjectExplorerAction::Redo),
    ] {
        let command = explorer.activate_toolbar(index).unwrap();
        let action = UiAction::new(explorer.id(), UiActionKind::Activated)
            .with_value(UiActionValue::Text(command.into()));
        assert_eq!(explorer.actions_from_ui(&action), vec![expected]);
    }
}

#[test]
fn multi_selection_drag_drop_and_external_import_emit_one_semantic_action() {
    let mut model = ready_model();
    model.items[0].capabilities.create = true;
    model.items[1].capabilities.create = true;
    model.items[2].capabilities.duplicate = true;
    model.items.push(ProjectExplorerItem {
        key: "asset:other".into(),
        parent_key: Some("folder:Blueprints".into()),
        label: "Other".into(),
        secondary: None,
        tooltip: None,
        kind: ProjectExplorerItemKind::Blueprint,
        state: ProjectExplorerItemState::Clean,
        capabilities: ProjectExplorerCapabilities {
            duplicate: true,
            ..ProjectExplorerCapabilities::default()
        },
    });
    let mut explorer = ProjectExplorer::new();
    explorer.set_model(model).unwrap();
    explorer
        .set_multi_selection(["asset:player".into(), "asset:other".into()])
        .unwrap();
    assert!(explorer.begin_drag());
    assert_eq!(
        explorer.drop_on("folder:Blueprints", true),
        Some(ProjectExplorerAction::DropEntries {
            keys: vec!["asset:other".into(), "asset:player".into()],
            destination_key: "folder:Blueprints".into(),
            copy: true,
        })
    );
    assert_eq!(
        explorer.import_files(
            "folder:Blueprints",
            vec![ProjectExplorerImportFile {
                name: "Imported.prefab".into(),
                bytes: vec![1, 2, 3],
            }]
        ),
        Some(ProjectExplorerAction::ImportFiles {
            destination_key: "folder:Blueprints".into(),
            files: vec![ProjectExplorerImportFile {
                name: "Imported.prefab".into(),
                bytes: vec![1, 2, 3],
            }],
        })
    );
}
