use eui::{OverlayWidget, WidgetSurface};
    use eui::{
        CursorIcon, IconRef, Label, OverlayKind, PointerEventKind, PointerState, SemanticsAction,
        SemanticsActionRequest, UiActionKind, UiActionValue, UiInput, UiRuntime, UiScene,
        UiSelectionKey,
    };

    use super::layout::ViewDrag;
    use super::*;

    #[test]
    fn refresh_audit_hiding_a_dragged_split_cancels_its_sash_before_reshowing() {
        let mut split = WorkbenchSplitView::new(
            Box::new(Label::new("primary")),
            Box::new(Label::new("secondary")),
            ViewSplitAxis::Horizontal,
        );
        split.set_split_visible(true);
        let id = split.id();
        let mut scene = UiScene::new(split);
        let size = Vec2::new(640., 300.);
        scene.update(size, UiInput::default());
        let start = scene
            .with_widget(id, |widget| {
                let split = widget
                    .as_any()
                    .downcast_ref::<WorkbenchSplitView>()
                    .unwrap();
                (split.splitter.min + split.splitter.max) * 0.5
            })
            .unwrap();
        let pointer = |position, pressed, released| UiInput {
            pointer: Some(PointerState {
                position,
                pressed,
                released,
            }),
            ..Default::default()
        };
        scene.update(
            size,
            UiInput {
                pointer_pressed: true,
                ..pointer(start, true, false)
            },
        );
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchSplitView>()
                .unwrap()
                .set_split_visible(false);
        });
        scene.update(size, pointer(start + Vec2::new(10., 0.), true, false));
        scene.update(size, pointer(start + Vec2::new(10., 0.), false, true));
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchSplitView>()
                .unwrap()
                .set_split_visible(true);
        });
        let shown = scene.update(size, pointer(Vec2::new(120., 100.), false, false));
        assert!(
            !shown
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Resized)
        );
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<WorkbenchSplitView>()
                .unwrap()
                .ratio()),
            Some(0.5)
        );
        let start = scene
            .with_widget(id, |widget| {
                let split = widget
                    .as_any()
                    .downcast_ref::<WorkbenchSplitView>()
                    .unwrap();
                assert!(split.splitter_grab.is_none());
                (split.splitter.min + split.splitter.max) * 0.5
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer_pressed: true,
                ..pointer(start, true, false)
            },
        );
        let moved = scene.update(size, pointer(start + Vec2::new(80., 0.), true, false));
        assert!(
            moved
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Resized)
        );
    }

    #[test]
    fn group_and_pane_splitters_apply_release_position_without_a_move() {
        let size = Vec2::new(900., 600.);
        let mut split = WorkbenchSplitView::new(
            Box::new(Label::new("first")),
            Box::new(Label::new("second")),
            ViewSplitAxis::Horizontal,
        );
        split.set_split_visible(true);
        let mut group = UiScene::new(two_group_grid());
        let mut pane = UiScene::new(split);
        group.update(size, UiInput::default());
        pane.update(size, UiInput::default());
        let group_center = |scene: &UiScene| {
            let grid = scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap();
            (grid.geometry.splitters[0].visual.min + grid.geometry.splitters[0].visual.max) * 0.5
        };
        let pane_center = |scene: &UiScene| {
            let split = scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchSplitView>()
                .unwrap();
            (split.splitter.min + split.splitter.max) * 0.5
        };
        let pointer = |position, down, pressed, released| UiInput {
            pointer: Some(PointerState {
                position,
                pressed,
                released,
            }),
            pointer_pressed: down,
            ..Default::default()
        };
        for (scene, center) in [
            (&mut group, group_center as fn(&UiScene) -> Vec2),
            (&mut pane, pane_center),
        ] {
            let start = center(scene);
            // A held move without a Down on the separator belongs to another gesture.
            scene.update(size, pointer(start, false, true, false));
            scene.update(size, pointer(start + Vec2::new(2., 0.), false, true, false));
            assert_eq!(center(scene), start);
            let target = start + Vec2::new(80., 0.);
            scene.update(size, pointer(target, false, false, true));
            assert_eq!(center(scene), start);
            scene.update(size, pointer(start, true, true, false));
            let ended = scene.update(size, pointer(target, false, false, true));
            assert_eq!(
                ended
                    .actions
                    .iter()
                    .filter(|action| action.kind == UiActionKind::Resized)
                    .count(),
                1
            );
            assert!((center(scene).x - target.x).abs() < 0.01);
            assert_eq!(ended.cursor_icon, Some(CursorIcon::EwResize));
            scene.update(size, pointer(target, true, true, false));
            let past_limit = Vec2::new(size.x - 1., target.y);
            let clamped = scene.update(size, pointer(past_limit, false, false, true));
            assert!(center(scene).x < past_limit.x - 10.);
            assert_eq!(clamped.cursor_icon, Some(CursorIcon::Default));
        }
    }

    #[test]
    fn refresh_audit_repeated_pin_and_activation_preserve_order_and_clean_state() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view("main", view("a").pinned(true));
        grid.add_view("main", view("b").pinned(true));
        grid.set_active_view("main", "a");
        grid.layout(Vec2::ZERO, Vec2::new(640., 300.));
        grid.mark_clean();
        let before = grid.snapshot();
        assert!(grid.pin_view("a", true));
        assert_eq!(
            grid.snapshot(),
            before,
            "same pinned value must not reorder pages"
        );
        assert_eq!(grid.invalidation(), WidgetInvalidation::Clean);
        assert!(grid.set_active_view("main", "a"));
        assert_eq!(grid.invalidation(), WidgetInvalidation::Clean);
        assert!(grid.pin_view("a", false));
        assert_eq!(grid.invalidation(), WidgetInvalidation::Layout);
    }

    #[test]
    fn refresh_audit_repeated_split_projection_preserves_layout_and_mesh() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view(
            "main",
            view("split").split_with(Box::new(Label::new("secondary")), ViewSplitAxis::Horizontal),
        );
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        let size = Vec2::new(640., 300.);
        scene.update(size, UiInput::default());
        for (visible, expected_layouts) in [(false, 0), (true, 1), (true, 0)] {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                assert!(
                    widget
                        .as_any_mut()
                        .downcast_mut::<WorkbenchViewGrid>()
                        .unwrap()
                        .set_split_in_group("split", visible)
                );
            });
            let frame = scene.update(size, UiInput::default());
            assert_eq!(frame.timings.layout_passes, expected_layouts);
            if expected_layouts == 0 {
                assert!(frame.timings.base_mesh_reused);
            }
        }
    }

    #[cfg(feature = "retainer")]
    #[test]
    fn refresh_audit_hidden_split_suspends_frames_and_restores_current_content() {
        let content = eui::Button::new("before");
        let content_id = content.id();
        let mut secondary = eui::widgets::RetainerPanel::new(Box::new(content));
        secondary.set_update_mode(eui::widgets::RetainerUpdateMode::Always);
        let split = WorkbenchSplitView::new(
            Box::new(Label::new("primary")),
            Box::new(secondary),
            ViewSplitAxis::Horizontal,
        );
        let id = split.id();
        let mut scene = UiScene::new(split);
        let size = Vec2::new(640., 300.);
        scene.update(size, UiInput::default());
        assert!(
            !scene.needs_frame(),
            "unpainted secondary must not drive visible frames"
        );
        assert!(
            scene.with_widget(content_id, Widget::bounds).is_some(),
            "hidden identity remains addressable"
        );
        scene.with_widget_mut_preserving_structure(content_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_label("latest");
        });
        for _ in 0..3 {
            let frame = scene.update(size, UiInput::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(!frame.animations_active);
        }
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchSplitView>()
                .unwrap()
                .set_split_visible(true);
        });
        let shown = scene.update(size, UiInput::default());
        assert_eq!(shown.timings.layout_passes, 1);
        assert!(shown.animations_active);
        assert!(
            scene
                .with_widget(content_id, Widget::bounds)
                .unwrap()
                .width()
                > 0.
        );
        assert_eq!(
            scene.with_widget(content_id, |widget| widget
                .as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .label()
                .to_owned()),
            Some("latest".into())
        );
        scene.request_focus(content_id);
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(content_id));
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchSplitView>()
                .unwrap()
                .set_split_visible(false);
        });
        scene.update(size, UiInput::default());
        assert_ne!(scene.focused_widget(), Some(content_id));
        assert!(!scene.needs_frame());
    }

    #[test]
    fn active_view_relayout_preserves_captured_tool_drag_but_hidden_group_cancels() {
        use crate::{FloatingToolPanel, FloatingToolPanelAction, ImageViewport, ViewportTools};
        let tools = ViewportTools::new(
            Box::new(ImageViewport::new(
                cell_graphics::paint_image::ExternalImageId::new(),
            )),
            Box::new(eui::Button::new("Tool")),
        )
        .unwrap();
        let panel = tools.panel_id();
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view(
            "main",
            WorkbenchView::new("tools", "Tools", Box::new(tools)),
        );
        grid.split_group("main", "other", ViewDropDirection::Right, 0.5);
        grid.add_view(
            "other",
            WorkbenchView::new("other", "Other", Box::new(Label::new("Other"))),
        );
        grid.toggle_maximize_group("main");
        let grid_id = grid.id();
        let mut scene = UiScene::new(grid);
        let size = Vec2::new(900., 600.);
        scene.update(size, UiInput::default());
        let handle = scene
            .with_widget(panel, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<FloatingToolPanel>()
                    .unwrap()
                    .handle_bounds()
            })
            .unwrap();
        let start = (handle.min + handle.max) * 0.5;
        let pointer = |position: Vec2, pressed: bool, released: bool| UiInput {
            pointer: Some(PointerState {
                position,
                pressed: !released,
                released,
            }),
            pointer_pressed: pressed,
            ..Default::default()
        };
        let mut actions = scene.update(size, pointer(start, true, false)).actions;
        actions.extend(
            scene
                .update(size, pointer(start + Vec2::new(30., 40.), false, false))
                .actions,
        );
        actions.extend(
            scene
                .update(size, pointer(start + Vec2::new(30., 40.), false, true))
                .actions,
        );
        assert_eq!(
            actions
                .iter()
                .filter(|action| matches!(
                    FloatingToolPanelAction::from_ui(action, panel),
                    Some(FloatingToolPanelAction::Committed(_))
                ))
                .count(),
            1
        );
        assert!(actions.iter().all(|action| !matches!(
            FloatingToolPanelAction::from_ui(action, panel),
            Some(FloatingToolPanelAction::Cancelled)
        )));
        let saved = scene
            .with_widget(panel, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<FloatingToolPanel>()
                    .unwrap()
                    .snapshot()
            })
            .unwrap();
        let handle = scene
            .with_widget(panel, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<FloatingToolPanel>()
                    .unwrap()
                    .handle_bounds()
            })
            .unwrap();
        let start = (handle.min + handle.max) * 0.5;
        scene.update(size, pointer(start, true, false));
        scene.update(size, pointer(start + Vec2::new(10., 10.), false, false));
        scene.with_widget_mut(grid_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchViewGrid>()
                .unwrap()
                .toggle_maximize_group("other");
        });
        let actions = scene
            .update(size, pointer(start + Vec2::new(15., 15.), false, true))
            .actions;
        assert!(actions.iter().all(|action| !matches!(
            FloatingToolPanelAction::from_ui(action, panel),
            Some(FloatingToolPanelAction::Committed(_))
        )));
        assert_eq!(
            scene
                .with_widget(panel, |widget| widget
                    .as_any()
                    .downcast_ref::<FloatingToolPanel>()
                    .unwrap()
                    .snapshot())
                .unwrap(),
            saved
        );
    }

    #[test]
    fn split_views_added_and_transferred_after_theme_change_inherit_the_destination_theme() {
        let light = Theme::light();
        let dark = Theme::dark();
        let custom = Color32::from_rgb(37, 73, 109);
        let mut input = eui::TextInput::new();
        input.set_text("unsaved split view");
        let input_id = input.id();
        let mut explicit = eui::TextInput::new();
        explicit.style_mut().background = custom;
        let explicit_id = explicit.id();
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        let id = grid.id;
        let mut scene = UiScene::new(grid);
        scene.set_theme(light).unwrap();
        scene
            .with_widget_mut(id, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap();
                assert!(
                    grid.add_view(
                        "main",
                        WorkbenchView::new("split", "Split", Box::new(input))
                            .split_with(Box::new(explicit), ViewSplitAxis::Horizontal)
                    )
                );
                assert!(grid.set_split_in_group("split", true));
                assert!(grid.split_group("main", "right", ViewDropDirection::Right, 0.5));
                assert!(grid.move_view("split", "right", 0));
            })
            .unwrap();
        scene.update(Vec2::new(900.0, 600.0), UiInput::default());
        let wrapper_id = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let group = &grid.model.groups[grid.group_index("right").unwrap()];
                assert_eq!(
                    group.tabs.style().container.background,
                    Some(light.palette.canvas)
                );
                let split = group.tabs.pages()[0]
                    .content()
                    .as_any()
                    .downcast_ref::<WorkbenchSplitView>()
                    .unwrap();
                assert_eq!(split.style.background, light.palette.canvas);
                assert_eq!(split.primary.id(), input_id);
                assert_eq!(split.secondary.id(), explicit_id);
                split.id()
            })
            .unwrap();
        assert_eq!(
            scene.with_widget(input_id, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                (input.text().to_owned(), input.style().background)
            }),
            Some(("unsaved split view".to_owned(), light.palette.field))
        );

        let detached = scene
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap()
                    .detach_view("split")
                    .unwrap()
            })
            .unwrap();
        let mut destination = WorkbenchViewGrid::new();
        destination.add_group("destination");
        let destination_id = destination.id();
        let mut destination_scene = UiScene::new(destination);
        destination_scene.set_theme(dark).unwrap();
        destination_scene
            .with_widget_mut(destination_id, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap();
                grid.style_mut().background = custom;
                grid.apply_theme(&dark);
                assert!(grid.add_view("destination", detached));
            })
            .unwrap();
        destination_scene.update(Vec2::new(900.0, 600.0), UiInput::default());
        destination_scene
            .with_widget(wrapper_id, |widget| {
                let split = widget
                    .as_any()
                    .downcast_ref::<WorkbenchSplitView>()
                    .unwrap();
                assert_eq!(split.style.background, dark.palette.canvas);
                assert_eq!(split.primary.id(), input_id);
                assert_eq!(split.secondary.id(), explicit_id);
            })
            .unwrap();
        assert_eq!(
            destination_scene.with_widget(input_id, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                (input.text().to_owned(), input.style().background)
            }),
            Some(("unsaved split view".to_owned(), dark.palette.field))
        );
        assert_eq!(
            destination_scene.with_widget(explicit_id, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .style()
                .background),
            Some(custom)
        );
        assert_eq!(
            destination_scene.with_widget(destination_id, |widget| widget
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .style
                .background),
            Some(custom)
        );
    }

    #[test]
    fn registered_view_icon_survives_move_detach_and_reattach_with_content() {
        let icon = IconRef::from_static("test/document");
        let content = Label::new("unsaved document");
        let content_id = content.id();
        let mut grid = WorkbenchViewGrid::new();
        assert!(grid.add_group("main"));
        assert!(
            grid.add_view(
                "main",
                WorkbenchView::new("document", "Document", Box::new(content))
                    .with_icon(icon.clone())
                    .closable(true)
                    .pinned(true)
            )
        );
        assert!(grid.split_group("main", "right", ViewDropDirection::Right, 0.5));
        assert!(grid.move_view("document", "right", 0));
        let (index, tab) = grid.view_location("document").unwrap();
        assert_eq!(
            grid.view_icon_for_tab(&grid.model.groups[index].key, tab),
            Some(&icon)
        );
        grid.gesture = ViewGridGestureState::DraggingView(ViewDrag {
            group: grid.model.groups[index].key.clone(),
            tab,
            position: Vec2::new(400.0, 200.0),
            grab_offset: Vec2::new(20.0, 14.0),
            tab_size: Vec2::new(140.0, 31.0),
            copy: false,
        });
        let mut requests =
            IconRequestCollector::new(Rect::from_min_max(Vec2::ZERO, Vec2::new(800.0, 600.0)), 2.0);
        grid.collect_icon_requests(&mut requests);
        assert_eq!(requests.len(), 1);
        grid.gesture = ViewGridGestureState::Idle;
        let detached = grid.detach_view("document").unwrap();
        assert_eq!(detached.icon, Some(icon.clone()));
        assert_eq!(detached.content.id(), content_id);
        assert!(detached.closable && detached.pinned && !detached.preview);
        let mut other = WorkbenchViewGrid::new();
        assert!(other.add_group("other"));
        assert!(other.add_view("other", detached));
        let page = &other.model.groups[0].tabs.pages()[0];
        assert_eq!(page.icon(), Some(&icon));
        assert_eq!(page.content().id(), content_id);
    }

    fn view(key: &str) -> WorkbenchView {
        WorkbenchView::new(key, key, Box::new(Label::new(key)))
    }

    fn two_group_grid() -> WorkbenchViewGrid {
        let mut grid = WorkbenchViewGrid::new();
        assert!(grid.add_group("main"));
        assert!(grid.add_view("main", view("a")));
        assert!(grid.add_view("main", view("b")));
        assert!(grid.split_group("main", "right", ViewDropDirection::Right, 0.5));
        assert!(grid.add_view("right", view("c")));
        grid
    }

    fn click_selection_actions(scene: &mut UiScene, position: Vec2) -> Vec<eui::UiAction> {
        let size = Vec2::new(900.0, 600.0);
        let mut actions = scene
            .update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position,
                        pressed: true,
                        released: false,
                    }),
                    pointer_pressed: true,
                    ..UiInput::default()
                },
            )
            .actions;
        actions.extend(
            scene
                .update(
                    size,
                    UiInput {
                        pointer: Some(PointerState {
                            position,
                            pressed: false,
                            released: true,
                        }),
                        ..UiInput::default()
                    },
                )
                .actions,
        );
        actions.retain(|action| action.kind == UiActionKind::SelectionChanged);
        actions
    }

    fn focusable_group_runtime() -> (UiRuntime, WidgetId, WidgetId, WidgetId) {
        let first = eui::Button::new("First content");
        let first_id = first.id();
        let second = eui::Button::new("Second content");
        let second_id = second.id();
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view("main", WorkbenchView::new("a", "a", Box::new(first)));
        grid.split_group("main", "right", ViewDropDirection::Right, 0.5);
        grid.add_view("right", WorkbenchView::new("b", "b", Box::new(second)));
        grid.set_active_view("main", "a");
        let grid_id = grid.id();
        let mut runtime = UiRuntime::new(UiScene::new(grid));
        let size = Vec2::new(900.0, 600.0);
        runtime.update(size);
        runtime.focus_widget(first_id);
        runtime.update(size);
        assert_eq!(runtime.scene().focused_widget(), Some(first_id));
        (runtime, grid_id, first_id, second_id)
    }

    #[test]
    fn focus_widget_in_another_group_emits_one_grid_selection() {
        let (mut runtime, grid_id, _, second_id) = focusable_group_runtime();
        runtime.focus_widget(second_id);
        let frame = runtime.update(Vec2::new(900.0, 600.0));
        let selection = frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::SelectionChanged)
            .collect::<Vec<_>>();
        assert_eq!(selection.len(), 1);
        assert_eq!(selection[0].source, grid_id);
        assert!(matches!(
            &selection[0].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "b"
        ));
        assert_eq!(runtime.scene().focused_widget(), Some(second_id));
        let grid = runtime
            .scene()
            .root()
            .as_any()
            .downcast_ref::<WorkbenchViewGrid>()
            .unwrap();
        assert_eq!(grid.active_group_key(), Some("right"));
        assert_eq!(grid.active_view_key(), Some("b"));
        runtime.focus_widget(second_id);
        assert!(
            runtime
                .update(Vec2::new(900.0, 600.0))
                .actions
                .iter()
                .all(|action| action.kind != UiActionKind::SelectionChanged)
        );
    }

    #[test]
    fn accessibility_activation_of_selected_tab_in_another_group_emits_one_grid_selection() {
        let (mut runtime, grid_id, _, _) = focusable_group_runtime();
        let (tab, tabs_id) = runtime
            .scene()
            .with_widget(grid_id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let group = &grid.model.groups[grid.group_index("right").unwrap()];
                (group.view_id("b").unwrap().as_uuid(), group.tabs.id())
            })
            .unwrap();
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: tab,
            action: SemanticsAction::Activate,
        });
        let frame = runtime.update(Vec2::new(900.0, 600.0));
        let selection = frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::SelectionChanged)
            .collect::<Vec<_>>();
        assert_eq!(selection.len(), 1);
        assert_eq!(selection[0].source, grid_id);
        assert!(matches!(
            &selection[0].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "b"
        ));
        assert_eq!(runtime.scene().focused_widget(), Some(tabs_id));
        assert_eq!(
            runtime
                .scene()
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .active_view_key(),
            Some("b")
        );
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: tab,
            action: SemanticsAction::Activate,
        });
        assert!(
            runtime
                .update(Vec2::new(900.0, 600.0))
                .actions
                .iter()
                .all(|action| action.kind != UiActionKind::SelectionChanged)
        );
    }

    #[test]
    fn accessibility_activation_of_inactive_tab_leaves_only_current_grid_selection_valid() {
        let (mut runtime, grid_id, _, _) = focusable_group_runtime();
        let tab = runtime
            .scene_mut()
            .with_widget_mut(grid_id, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap();
                grid.add_view("right", view("next"));
                grid.set_active_view("right", "b");
                grid.set_active_view("main", "a");
                let group = &grid.model.groups[grid.group_index("right").unwrap()];
                group.view_id("next").unwrap().as_uuid()
            })
            .unwrap();
        runtime.update(Vec2::new(900.0, 600.0));
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: tab,
            action: SemanticsAction::Activate,
        });
        let frame = runtime.update(Vec2::new(900.0, 600.0));
        let grid = runtime
            .scene()
            .root()
            .as_any()
            .downcast_ref::<WorkbenchViewGrid>()
            .unwrap();
        assert_eq!(grid.active_group_key(), Some("right"));
        assert_eq!(grid.active_view_key(), Some("next"));
        let selection = frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::SelectionChanged)
            .collect::<Vec<_>>();
        assert_eq!(selection.len(), 2);
        // Accessibility commits owner focus before selecting its inactive tab.
        // The application's Grid-source identity guard rejects this old key.
        assert_eq!(selection[0].source, grid_id);
        assert!(matches!(
            &selection[0].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key != grid.active_view_key().unwrap()
        ));
        assert_ne!(selection[1].source, grid_id);
        assert!(matches!(
            &selection[1].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "next"
        ));
    }

    #[test]
    fn clicking_selected_tab_in_another_group_emits_one_grid_selection() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view("main", view("a"));
        grid.split_group("main", "right", ViewDropDirection::Right, 0.5);
        grid.add_view("right", view("b"));
        grid.set_active_view("main", "a");
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        scene.update(Vec2::new(900.0, 600.0), UiInput::default());
        let position = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let group = &grid.model.groups[grid.group_index("right").unwrap()];
                let rect = group.tabs.tab_bounds(group.view_id("b").unwrap()).unwrap();
                (rect.min + rect.max) * 0.5
            })
            .unwrap();
        let actions = click_selection_actions(&mut scene, position);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].source, id);
        assert_eq!(
            actions[0].value,
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text("b".into())),
            }
        );
        let grid = scene
            .root()
            .as_any()
            .downcast_ref::<WorkbenchViewGrid>()
            .unwrap();
        assert_eq!(grid.active_group_key(), Some("right"));
        assert_eq!(grid.active_view_key(), Some("b"));
        assert!(click_selection_actions(&mut scene, position).is_empty());
    }

    #[test]
    fn clicking_consuming_content_in_another_group_activates_its_view_once() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view("main", view("a"));
        grid.split_group("main", "right", ViewDropDirection::Right, 0.5);
        let button = eui::Button::new("Content control");
        let button_id = button.id();
        grid.add_view("right", WorkbenchView::new("b", "b", Box::new(button)));
        grid.set_active_view("main", "a");
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        scene.update(Vec2::new(900.0, 600.0), UiInput::default());
        let position = scene
            .with_widget(button_id, |widget| {
                let rect = widget.bounds();
                (rect.min + rect.max) * 0.5
            })
            .unwrap();
        let actions = click_selection_actions(&mut scene, position);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].source, id);
        assert!(matches!(
            &actions[0].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "b"
        ));
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .active_view_key(),
            Some("b")
        );
        assert!(click_selection_actions(&mut scene, position).is_empty());
    }

    #[test]
    fn selecting_inactive_tab_in_another_group_does_not_duplicate_tab_selection() {
        let mut grid = two_group_grid();
        grid.add_view("right", view("d"));
        grid.set_active_view("right", "c");
        grid.set_active_view("main", "a");
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        scene.update(Vec2::new(900.0, 600.0), UiInput::default());
        let (position, tab_id) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let group = &grid.model.groups[grid.group_index("right").unwrap()];
                let rect = group.tabs.tab_bounds(group.view_id("d").unwrap()).unwrap();
                ((rect.min + rect.max) * 0.5, group.tabs.id())
            })
            .unwrap();
        let main_tabs = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                grid.model.groups[grid.group_index("main").unwrap()].tabs.id()
            })
            .unwrap();
        let mut runtime = UiRuntime::new(scene);
        runtime.focus_widget(main_tabs);
        runtime.update(Vec2::new(900.0, 600.0));
        let scene = runtime.scene_mut();
        let actions = click_selection_actions(scene, position);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].source, tab_id);
        assert!(matches!(
            &actions[0].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "d"
        ));
        let grid = scene
            .root()
            .as_any()
            .downcast_ref::<WorkbenchViewGrid>()
            .unwrap();
        assert_eq!(grid.active_group_key(), Some("right"));
        assert_eq!(grid.active_view_key(), Some("d"));
    }

    #[test]
    fn nested_split_tree_supports_spanning_non_uniform_layouts() {
        let mut grid = two_group_grid();
        assert!(grid.split_group("main", "bottom", ViewDropDirection::Bottom, 0.6));
        assert!(grid.add_view("bottom", view("d")));
        grid.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));

        let main = grid.group_bounds("main").unwrap();
        let bottom = grid.group_bounds("bottom").unwrap();
        let right = grid.group_bounds("right").unwrap();
        assert!(bottom.min.y > main.min.y);
        assert_eq!(bottom.min.x, main.min.x);
        assert!(right.min.x > main.max.x);
        assert_eq!(right.height(), 700.0);
    }

    #[test]
    fn views_move_and_reorder_without_rebuilding_content() {
        let mut grid = two_group_grid();
        assert!(grid.move_view("b", "right", 0));
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a"]);
        assert_eq!(grid.group_view_keys("right").unwrap(), vec!["b", "c"]);
        assert!(grid.move_view("c", "right", 0));
        assert_eq!(grid.group_view_keys("right").unwrap(), vec!["c", "b"]);
    }

    #[test]
    fn moving_the_last_view_collapses_the_empty_source_group() {
        let mut grid = two_group_grid();
        assert!(grid.move_view("c", "main", 2));

        assert_eq!(grid.group_count(), 1);
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b", "c"]);
        assert!(matches!(
            grid.snapshot().layout,
            Some(ViewLayoutState::Group { ref group }) if group == "main"
        ));
    }

    #[test]
    fn closing_the_last_view_collapses_only_its_group() {
        let mut grid = two_group_grid();

        assert!(grid.close_view("c"));
        assert_eq!(grid.group_count(), 1);
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b"]);
        assert!(!grid.close_view("missing"));
    }

    #[test]
    fn pinned_tabs_stay_left_and_preview_open_replaces_previous_preview() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view("main", view("regular"));
        grid.add_view("main", view("pinned").pinned(true));
        grid.add_view("main", view("preview-a").preview(true));
        grid.add_view("main", view("preview-b").preview(true));

        assert_eq!(
            grid.group_view_keys("main").unwrap(),
            vec!["pinned", "regular", "preview-b"]
        );
        assert!(grid.pin_view("regular", true));
        assert_eq!(
            grid.group_view_keys("main").unwrap(),
            vec!["pinned", "regular", "preview-b"]
        );
        let state = grid.snapshot();
        assert_eq!(state.groups[0].pinned_views, vec!["pinned", "regular"]);
        assert_eq!(state.groups[0].preview_view.as_deref(), Some("preview-b"));
    }

    #[test]
    fn group_maximize_hides_siblings_without_destroying_the_split_tree() {
        let mut grid = two_group_grid();
        let before = grid.snapshot().layout;
        grid.toggle_maximize_group("main");
        grid.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));

        let mut visible_children = 0;
        grid.visit_children(&mut |_| visible_children += 1);
        let mut owned_children = 0;
        grid.visit_all_children(&mut |_| owned_children += 1);

        assert_eq!(
            grid.group_bounds("main").unwrap().size(),
            Vec2::new(900.0, 600.0)
        );
        assert_eq!(grid.group_bounds("right").unwrap().size(), Vec2::ZERO);
        assert!(grid.geometry.splitters.is_empty());
        assert_eq!(visible_children, 1);
        assert_eq!(owned_children, 2);

        grid.toggle_maximize_group("main");
        grid.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
        assert_eq!(grid.snapshot().layout, before);
        assert!(grid.group_bounds("right").unwrap().width() > 0.0);
    }

    #[test]
    fn group_expand_biases_ancestor_ratios_and_toggles_back_exactly() {
        let mut grid = two_group_grid();
        grid.split_group("main", "bottom", ViewDropDirection::Bottom, 0.6);
        grid.add_view("bottom", view("d"));
        let before = grid.snapshot().layout;
        grid.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));
        let original = grid.group_bounds("main").unwrap();

        grid.toggle_expand_group("main");
        grid.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));
        let expanded = grid.group_bounds("main").unwrap();
        assert!(expanded.width() > original.width());
        assert!(expanded.height() > original.height());

        grid.toggle_expand_group("main");
        assert_eq!(grid.snapshot().layout, before);
    }

    #[test]
    fn split_in_group_toggles_visibility_axis_ratio_and_restores_state() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view(
            "main",
            view("split").split_with(Box::new(Label::new("secondary")), ViewSplitAxis::Horizontal),
        );
        assert!(grid.set_split_in_group("split", true));
        assert!(grid.toggle_split_in_group_axis("split"));
        let state = grid.snapshot();
        let split = grid.split_in_group_state("split").unwrap();
        assert!(split.visible);
        assert_eq!(split.axis, ViewSplitAxis::Vertical);

        grid.set_split_in_group("split", false);
        grid.try_restore(&state).unwrap();
        assert!(grid.split_in_group_state("split").unwrap().visible);
        assert_eq!(grid.snapshot(), state);
    }

    #[test]
    fn managed_view_grid_and_internal_tabs_follow_light_theme() {
        let mut grid = two_group_grid();
        let light = Theme::light();
        grid.apply_theme(&light);

        assert_eq!(grid.style().splitter_size, 1.0);
        assert_eq!(grid.style().tabs.container.border_width, 0.0);
        assert_eq!(grid.style().tabs.tab_bar_height, 34.0);
        assert_eq!(grid.style().tabs.tab_min_width, 88.0);
        assert_eq!(
            grid.style().tabs.tab_corner_radii,
            CornerRadii::new(8.0, 8.0, 0.0, 0.0)
        );
        assert_eq!(
            grid.style().tabs.appearance,
            eui::TabBarAppearance::ConnectedFolder
        );
        assert_eq!(
            grid.style().tabs.close_button_visibility,
            eui::TabCloseButtonVisibility::ActiveOrHover
        );
        assert_eq!(grid.style().background, light.palette.canvas);
        assert_eq!(grid.style().drop_border, light.palette.accent);
        assert!(grid.model.groups.iter().all(|group| {
            group.tabs.style().bar_background == light.palette.surface
                && group.tabs.style().active_tab_color == light.palette.canvas
                && group.tabs.style().active_text_color == light.palette.text
        }));
    }

    #[test]
    fn group_splitter_hover_clears_over_group_content() {
        let size = Vec2::new(900.0, 600.0);
        let mut scene = UiScene::new(two_group_grid());
        scene.update(size, UiInput::default());
        let splitter_center = {
            let grid = scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap();
            (grid.geometry.splitters[0].hit.min + grid.geometry.splitters[0].hit.max) * 0.5
        };
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter_center,
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .hovered_splitter
                .is_some()
        );

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(100.0, 100.0),
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .hovered_splitter
                .is_none()
        );
    }

    #[test]
    fn split_in_group_hover_clears_over_pane_content() {
        let size = Vec2::new(600.0, 400.0);
        let mut split = WorkbenchSplitView::new(
            Box::new(Label::new("primary")),
            Box::new(Label::new("secondary")),
            ViewSplitAxis::Horizontal,
        );
        split.set_split_visible(true);
        let mut scene = UiScene::new(split);
        scene.update(size, UiInput::default());
        let splitter_center = {
            let split = scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchSplitView>()
                .unwrap();
            (split.splitter_hit.min + split.splitter_hit.max) * 0.5
        };
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter_center,
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchSplitView>()
                .unwrap()
                .splitter_hovered
        );

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(80.0, 80.0),
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            !scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchSplitView>()
                .unwrap()
                .splitter_hovered
        );
    }

    #[test]
    fn snapshot_restores_split_tree_order_active_view_and_lock() {
        let mut grid = two_group_grid();
        grid.set_group_locked("right", true);
        grid.set_active_view("main", "b");
        let state = grid.snapshot();
        grid.move_view("b", "right", 0);

        grid.try_restore(&state).unwrap();
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b"]);
        assert_eq!(grid.is_group_locked("right"), Some(true));
        assert_eq!(grid.snapshot(), state);
    }

    #[test]
    fn current_layout_json_defaults_optional_view_preferences() {
        let json = r#"{
          "layout":{"Group":{"group":"main"}},
          "groups":[{"key":"main","active_view":"a","view_order":["a"],"locked":false}],
          "active_group":"main"
        }"#;
        let state: WorkbenchViewGridState = serde_json::from_str(json).unwrap();
        assert!(state.maximized_group.is_none());
        assert!(state.expanded_group.is_none());
        assert!(state.expanded_restore.is_none());
        assert!(state.groups[0].pinned_views.is_empty());
        assert!(state.groups[0].preview_view.is_none());
        assert!(state.groups[0].split_views.is_empty());
        let serialized = serde_json::to_string(&state).unwrap();
        assert_eq!(
            serde_json::from_str::<WorkbenchViewGridState>(&serialized).unwrap(),
            state
        );
    }

    #[test]
    fn scene_drag_to_group_edge_creates_a_new_group_and_emits_moved() {
        let grid = two_group_grid();
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        let size = Vec2::new(900.0, 600.0);
        scene.update(size, UiInput::default());
        let (tab, target) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let source = &grid.model.groups[grid.group_index("main").unwrap()];
                let tab = source
                    .tabs
                    .tab_bounds(source.view_id("a").unwrap())
                    .unwrap();
                let target = grid.group_bounds("right").unwrap();
                (
                    (tab.min + tab.max) * 0.5,
                    Vec2::new(target.max.x - 4.0, (target.min.y + target.max.y) * 0.5),
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: tab,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(
            frame
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Moved })
        );
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .group_count()),
            Some(3)
        );
    }

    #[test]
    fn cancelling_drag_clears_drop_overlay_without_moving_views() {
        let mut grid = two_group_grid();
        grid.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
        let (tabs_id, start) = {
            let source = &grid.model.groups[grid.group_index("main").unwrap()];
            let tab = source
                .tabs
                .tab_bounds(source.view_id("a").unwrap())
                .unwrap();
            (source.tabs.id(), (tab.min + tab.max) * 0.5)
        };
        let target = grid.group_bounds("right").unwrap().max - Vec2::splat(4.0);
        grid.update_view_drag(tabs_id, PointerEventKind::Down, start, false);
        grid.update_view_drag(tabs_id, PointerEventKind::Move, target, false);
        assert!(grid.geometry.drop_target.is_some());
        let overlay = grid.overlay_descriptor().unwrap();
        assert_eq!(overlay.kind, OverlayKind::DragPreview);
        assert!(!overlay.portal);

        grid.cancel_interactions();

        assert!(grid.geometry.drop_target.is_none());
        assert!(!grid.gesture.is_dragging_view());
        assert_eq!(grid.group_count(), 2);
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b"]);
    }

    #[test]
    fn view_tab_drag_clears_and_suppresses_group_splitter_interaction() {
        let grid = two_group_grid();
        let id = grid.id();
        let size = Vec2::new(900.0, 600.0);
        let mut scene = UiScene::new(grid);
        scene.update(size, UiInput::default());
        let (start, splitter) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let source = &grid.model.groups[grid.group_index("main").unwrap()];
                let tab = source
                    .tabs
                    .tab_bounds(source.view_id("a").unwrap())
                    .unwrap();
                let splitter = grid.geometry.splitters[0].hit;
                (
                    (tab.min + tab.max) * 0.5,
                    (splitter.min + splitter.max) * 0.5,
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.with_widget_mut(id, |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<WorkbenchViewGrid>()
                .unwrap();
            grid.hovered_splitter = Some(grid.geometry.splitters[0].split_id);
        });
        let moved = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            !moved
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Resized })
        );
        let (view_drag, split_drag, split_hover) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                (
                    grid.gesture.is_dragging_view(),
                    grid.gesture.is_dragging_splitter(),
                    grid.hovered_splitter.is_some(),
                )
            })
            .unwrap();
        assert!(view_drag);
        assert!(!split_drag);
        assert!(!split_hover);
    }

    #[test]
    fn alt_drag_emits_copy_request_and_application_completes_with_new_content() {
        let grid = two_group_grid();
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        let size = Vec2::new(900.0, 600.0);
        scene.update(size, UiInput::default());
        let (tab, target) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let source = &grid.model.groups[grid.group_index("main").unwrap()];
                let tab = source
                    .tabs
                    .tab_bounds(source.view_id("a").unwrap())
                    .unwrap();
                let target = grid.group_bounds("right").unwrap();
                ((tab.min + tab.max) * 0.5, (target.min + target.max) * 0.5)
            })
            .unwrap();
        let alt = eui::UiModifiers {
            alt: true,
            ..Default::default()
        };
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: tab,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                modifiers: alt,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                modifiers: alt,
                ..UiInput::default()
            },
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                modifiers: alt,
                ..UiInput::default()
            },
        );
        assert!(
            frame
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Custom })
        );
        let request = scene
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap()
                    .take_transfer_request()
            })
            .flatten()
            .unwrap();
        assert_eq!(request.kind, ViewTransferKind::Copy);
        assert_eq!(request.view, "a");
        scene.with_widget_mut(id, |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<WorkbenchViewGrid>()
                .unwrap();
            assert!(grid.complete_copy(&request, view("a-copy")));
            assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b"]);
            assert_eq!(grid.group_view_keys("right").unwrap(), vec!["c", "a-copy"]);
        });
    }

    #[test]
    fn dragging_outside_requests_floating_window_without_detaching_content() {
        let grid = two_group_grid();
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        let size = Vec2::new(900.0, 600.0);
        scene.update(size, UiInput::default());
        let tab = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let source = &grid.model.groups[grid.group_index("main").unwrap()];
                let bounds = source
                    .tabs
                    .tab_bounds(source.view_id("a").unwrap())
                    .unwrap();
                (bounds.min + bounds.max) * 0.5
            })
            .unwrap();
        let outside = Vec2::new(980.0, 650.0);
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: tab,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: outside,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: outside,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        let request = scene
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap()
                    .take_transfer_request()
            })
            .flatten()
            .unwrap();
        assert_eq!(request.kind, ViewTransferKind::Float);
        assert_eq!(request.view, "a");
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .group_view_keys("main")
                .unwrap()),
            Some(vec!["a".to_owned(), "b".to_owned()])
        );
        scene.with_widget_mut(id, |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<WorkbenchViewGrid>()
                .unwrap();
            let detached = grid.detach_view("a").unwrap();
            assert_eq!(detached.key, "a");
            assert_eq!(grid.group_view_keys("main").unwrap(), vec!["b"]);
        });
    }

    #[test]
    fn tab_bar_drag_uses_midpoint_insertion_caret_dims_source_and_suppresses_noop() {
        let mut grid = WorkbenchViewGrid::new();
        assert!(grid.add_group("main"));
        assert!(grid.add_view("main", view("a")));
        assert!(grid.add_view("main", view("b")));
        assert!(grid.add_view("main", view("c")));
        let id = grid.id();
        let size = Vec2::new(900.0, 600.0);
        let mut scene = UiScene::new(grid);
        scene.update(size, UiInput::default());

        let (a_id, a_rect, b_rect) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let group = &grid.model.groups[grid.group_index("main").unwrap()];
                let a_id = group.view_id("a").unwrap();
                let b_id = group.view_id("b").unwrap();
                (
                    a_id,
                    group.tabs.tab_bounds(a_id).unwrap(),
                    group.tabs.tab_bounds(b_id).unwrap(),
                )
            })
            .unwrap();

        let start = (a_rect.min + a_rect.max) * 0.5;
        let b_left_half = Vec2::new(b_rect.min.x + b_rect.width() * 0.25, b_rect.min.y + b_rect.height() * 0.5);
        let b_right_half = Vec2::new(b_rect.min.x + b_rect.width() * 0.75, b_rect.min.y + b_rect.height() * 0.5);

        // Press on tab "a"
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        // Drag onto left half of "b" (gap 1, adjacent to "a") -> no-op, no drop indicator, Grabbing cursor, source dimmed
        let noop_frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: b_left_half,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert_eq!(noop_frame.cursor_icon, Some(CursorIcon::Grabbing));
        scene.with_widget(id, |widget| {
            let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
            assert!(grid.geometry.drop_target.is_none());
            assert_eq!(grid.model.groups[0].tabs.dragged_tab(), Some(a_id));
        });

        // Drag onto right half of "b" (gap 2, after "b") -> crisp TabInsertion caret at b.max.x
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: b_right_half,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        scene.with_widget(id, |widget| {
            let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
            let target = grid.geometry.drop_target.as_ref().unwrap();
            assert_eq!(target.index, 2);
            assert!(matches!(
                target.visual,
                super::layout::ViewDropVisual::TabInsertion { x, .. } if (x - b_rect.max.x).abs() <= 1.5
            ));
        });

        // Release -> reorders [a, b, c] to [b, a, c] and clears dragged_tab
        let drop_frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: b_right_half,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        assert!(drop_frame
            .actions
            .iter()
            .any(|action| action.source == id && action.kind == UiActionKind::Moved));
        scene.with_widget(id, |widget| {
            let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
            assert_eq!(grid.group_view_keys("main").unwrap(), vec!["b", "a", "c"]);
            assert_eq!(grid.model.groups[0].tabs.dragged_tab(), None);
        });
    }

    #[test]
    fn tab_bar_drag_respects_pinned_tab_boundary() {
        let mut grid = WorkbenchViewGrid::new();
        assert!(grid.add_group("main"));
        assert!(grid.add_view("main", view("pinned").pinned(true)));
        assert!(grid.add_view("main", view("first")));
        assert!(grid.add_view("main", view("second")));
        grid.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));

        let (tabs_id, pinned_rect, second_rect) = {
            let group = &grid.model.groups[0];
            (
                group.tabs.id(),
                group.tabs.tab_bounds(group.view_id("pinned").unwrap()).unwrap(),
                group.tabs.tab_bounds(group.view_id("second").unwrap()).unwrap(),
            )
        };
        let start = (second_rect.min + second_rect.max) * 0.5;
        let pinned_left = Vec2::new(pinned_rect.min.x + 4.0, (pinned_rect.min.y + pinned_rect.max.y) * 0.5);

        grid.update_view_drag(tabs_id, PointerEventKind::Down, start, false);
        grid.update_view_drag(tabs_id, PointerEventKind::Move, pinned_left, false);
        let target = grid.geometry.drop_target.as_ref().unwrap();
        // Clamped to index 1 (right after the pinned tab), never index 0.
        assert_eq!(target.index, 1);

        grid.update_view_drag(tabs_id, PointerEventKind::Up, pinned_left, false);
        assert_eq!(
            grid.group_view_keys("main").unwrap(),
            vec!["pinned", "second", "first"]
        );
    }
