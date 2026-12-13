use super::*;

#[test]
fn canvas_child_eight_handle_gizmo_resizes_edges_corners_and_outer_handle_area() {
    use ui_editor::layout_document::{ChildLink, UiLayoutNode};

    let make_canvas_fixture = || {
        let views = UiAuthorViews::new();
        {
            let mut state = views.state.borrow_mut();
            state.canvas.size_mode = UiCanvasSizeMode::Fixed {
                width: 800,
                height: 600,
            };
            state.canvas.pan = Vec2::new(24., 24.);
        }
        let mut doc = LayoutDocument::new("Canvas Gizmo", UiLayoutNode::new("Canvas"));
        let button = UiLayoutNode::new("Button");
        let id = button.id;
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: id,
                slot: StoredSlot::Canvas {
                    x: 80.,
                    y: 60.,
                    width: StoredLength::Pixels(120.),
                    height: StoredLength::Pixels(44.),
                    z_index: 2,
                },
            });
        doc.nodes.insert(id, button);
        views.set_document(Some(Arc::new(doc)), 15);
        views.set_selection(Some(id));
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
        let size = Vec2::new(600., 400.);
        scene.update(size, Default::default());
        views.drain_actions();
        (views, scene, id, size)
    };

    // 1. 悬停不同手柄时更新 hovered_resize_handle 并反馈对应缩放光标
    {
        let (views, mut scene, id, size) = make_canvas_fixture();
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&id].actual_bounds,
                state.canvas.pan,
            )
        };
        let screen_bounds = Rect::from_min_max(origin + bounds.min, origin + bounds.max);
        for (handle, expected_cursor) in [
            (ResizeHandle::Right, eui::CursorIcon::EwResize),
            (ResizeHandle::Bottom, eui::CursorIcon::NsResize),
            (ResizeHandle::TopLeft, eui::CursorIcon::NwseResize),
            (ResizeHandle::TopRight, eui::CursorIcon::NeswResize),
        ] {
            let pos = handle.anchor_point(screen_bounds);
            let frame = scene.update(
                size,
                UiInput {
                    pointer: Some(eui::PointerState {
                        position: pos,
                        pressed: false,
                        released: false,
                    }),
                    ..Default::default()
                },
            );
            assert_eq!(
                scene
                    .root()
                    .as_any()
                    .downcast_ref::<AuthorView>()
                    .unwrap()
                    .hovered_resize_handle,
                Some(handle)
            );
            assert_eq!(frame.cursor_icon, Some(expected_cursor));
        }
    }

    // 2. 拖动右边中点仅修改宽度，保持位置与高度不变
    {
        let (views, mut scene, id, size) = make_canvas_fixture();
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&id].actual_bounds,
                state.canvas.pan,
            )
        };
        let screen_bounds = Rect::from_min_max(origin + bounds.min, origin + bounds.max);
        let right_mid = ResizeHandle::Right.anchor_point(screen_bounds);
        scene.update(size, pointer(right_mid, true, false));
        scene.update(size, pointer(right_mid + Vec2::new(35., 18.), false, false));
        scene.update(size, pointer(right_mid + Vec2::new(35., 18.), false, true));
        assert!(matches!(
            views.drain_actions().as_slice(),
            [UiAuthorAction::SetSlot {
                node,
                slot: StoredSlot::Canvas {
                    x: 80.,
                    y: 60.,
                    width: StoredLength::Pixels(155.),
                    height: StoredLength::Pixels(44.),
                    z_index: 2,
                },
                ..
            }] if *node == id
        ));
    }

    // 3. 拖动下边中点仅修改高度，保持位置与宽度不变
    {
        let (views, mut scene, id, size) = make_canvas_fixture();
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&id].actual_bounds,
                state.canvas.pan,
            )
        };
        let screen_bounds = Rect::from_min_max(origin + bounds.min, origin + bounds.max);
        let bottom_mid = ResizeHandle::Bottom.anchor_point(screen_bounds);
        scene.update(size, pointer(bottom_mid, true, false));
        scene.update(
            size,
            pointer(bottom_mid + Vec2::new(22., 26.), false, false),
        );
        scene.update(size, pointer(bottom_mid + Vec2::new(22., 26.), false, true));
        assert!(matches!(
            views.drain_actions().as_slice(),
            [UiAuthorAction::SetSlot {
                node,
                slot: StoredSlot::Canvas {
                    x: 80.,
                    y: 60.,
                    width: StoredLength::Pixels(120.),
                    height: StoredLength::Pixels(70.),
                    z_index: 2,
                },
                ..
            }] if *node == id
        ));
    }

    // 4. 拖动左边中点同步移动 x 并保持右边缘锚定
    {
        let (views, mut scene, id, size) = make_canvas_fixture();
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&id].actual_bounds,
                state.canvas.pan,
            )
        };
        let screen_bounds = Rect::from_min_max(origin + bounds.min, origin + bounds.max);
        let left_mid = ResizeHandle::Left.anchor_point(screen_bounds);
        scene.update(size, pointer(left_mid, true, false));
        scene.update(size, pointer(left_mid + Vec2::new(-20., 9.), false, false));
        scene.update(size, pointer(left_mid + Vec2::new(-20., 9.), false, true));
        assert!(matches!(
            views.drain_actions().as_slice(),
            [UiAuthorAction::SetSlot {
                node,
                slot: StoredSlot::Canvas {
                    x: 60.,
                    y: 60.,
                    width: StoredLength::Pixels(140.),
                    height: StoredLength::Pixels(44.),
                    z_index: 2,
                },
                ..
            }] if *node == id
        ));
    }

    // 5. 拖动左上角手柄外侧区域不会取消选中，且同步调整 x/y/宽/高并锚定右下角
    {
        let (views, mut scene, id, size) = make_canvas_fixture();
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&id].actual_bounds,
                state.canvas.pan,
            )
        };
        let screen_bounds = Rect::from_min_max(origin + bounds.min, origin + bounds.max);
        // 故意点在左上角控件边界外侧 3px 的手柄外半区
        let outer_top_left = ResizeHandle::TopLeft.anchor_point(screen_bounds) - Vec2::splat(3.);
        scene.update(size, pointer(outer_top_left, true, false));
        assert_eq!(views.state.borrow().selected, Some(id));
        scene.update(
            size,
            pointer(outer_top_left + Vec2::new(-15., -10.), false, false),
        );
        scene.update(
            size,
            pointer(outer_top_left + Vec2::new(-15., -10.), false, true),
        );
        assert!(matches!(
            views.drain_actions().as_slice(),
            [UiAuthorAction::SetSlot {
                node,
                slot: StoredSlot::Canvas {
                    x: 65.,
                    y: 50.,
                    width: StoredLength::Pixels(135.),
                    height: StoredLength::Pixels(54.),
                    z_index: 2,
                },
                ..
            }] if *node == id
        ));
    }
}

#[test]
fn canvas_drag_snaps_pixels_locks_axis_with_shift_bypasses_with_alt_and_aligns_guides() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let sibling = UiLayoutNode::new("Button");
    let sibling_id = sibling.id;
    doc.add_node(
        doc.root,
        1,
        sibling,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 200.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 120.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selection(Some(first));
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());

    let drag = {
        let state = views.state.borrow();
        let geo = state.preview.as_ref().unwrap().geometry().unwrap();
        let slot = *state.document.as_ref().unwrap().layout(first).unwrap();
        Drag {
            base: DragBaseline::new(
                first,
                &state,
                geo.generation,
                Vec2::ZERO,
                geo.nodes[&first].actual_bounds,
            ),
            selection: vec![first],
            slot,
            current: slot,
            resize: false,
            resize_handle: None,
            duplicate: false,
            duplicate_preview_nodes: Vec::new(),
            group: vec![(first, slot)],
            group_current: vec![(first, slot)],
        }
    };

    let state = views.state.borrow();
    // 1. 普通拖拽四舍五入到 1px 整数像素
    let (snapped, guides) = snap_drag_delta(&state, &drag, Vec2::new(14.6, 22.3), Default::default());
    assert_eq!(snapped, Vec2::new(15.0, 22.0));
    assert!(guides.is_empty());

    // 2. 按住 Alt 绕过吸附与参考线
    let (free, free_guides) = snap_drag_delta(
        &state,
        &drag,
        Vec2::new(198.4, 22.3),
        eui::UiModifiers {
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(free, Vec2::new(198.4, 22.3));
    assert!(free_guides.is_empty());

    // 3. 按住 Shift 锁定主轴方向
    let (axis_locked, _) = snap_drag_delta(
        &state,
        &drag,
        Vec2::new(33.2, 8.4),
        eui::UiModifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(axis_locked, Vec2::new(33.0, 0.0));

    // 4. 靠近兄弟节点左边缘 (x=200) 和顶边缘 (y=120) 时触发智能对齐吸附并产出两条参考线
    let (aligned, aligned_guides) = snap_drag_delta(
        &state,
        &drag,
        Vec2::new(197.0, 122.0),
        Default::default(),
    );
    assert_eq!(aligned, Vec2::new(200.0, 120.0));
    assert_eq!(aligned_guides.len(), 2);
    assert!(aligned_guides.iter().any(|g| g.axis == GuideAxis::Vertical && (g.pos - 200.0).abs() < 0.01));
    assert!(aligned_guides.iter().any(|g| g.axis == GuideAxis::Horizontal && (g.pos - 120.0).abs() < 0.01));
    let _ = sibling_id;
}

#[test]
fn canvas_arrow_keys_nudge_selected_anchor_and_canvas_nodes() {
    let (views, mut scene, node) = canvas_fixture();
    views.set_selection(Some(node));
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());
    let canvas = views.canvas_widget_id(&scene).unwrap();
    scene.request_focus(canvas);
    scene.update(size, Default::default());
    views.drain_actions();

    // 普通方向键微调 1px
    scene.update_with_event(
        size,
        Default::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::ArrowRight,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetSlot {
            node: target,
            slot: StoredSlot::Anchor {
                x: StoredAnchorAxis::Point { offset: 1.0, .. },
                y: StoredAnchorAxis::Point { offset: 0.0, .. },
                ..
            },
            ..
        }] if *target == node
    ));

    // Shift + 方向键微调 10px
    scene.update_with_event(
        size,
        Default::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::ArrowDown,
            repeat_count: 1,
            modifiers: eui::UiModifiers {
                shift: true,
                ..Default::default()
            },
        }),
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetSlot {
            node: target,
            slot: StoredSlot::Anchor {
                x: StoredAnchorAxis::Point { offset: 0.0, .. },
                y: StoredAnchorAxis::Point { offset: 10.0, .. },
                ..
            },
            ..
        }] if *target == node
    ));
}

#[test]
fn set_canvas_size_mode_switches_presets_directly() {
    let views = UiAuthorViews::new();
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    scene.update(Vec2::new(600., 400.), Default::default());
    assert_eq!(views.canvas_size_mode(), UiCanvasSizeMode::Fullscreen);

    let fhd = UiCanvasSizeMode::Fixed {
        width: 1920,
        height: 1080,
    };
    assert!(views.set_canvas_size_mode(fhd));
    assert_eq!(views.canvas_size_mode(), fhd);
    assert_eq!(views.state.borrow().canvas.viewport, Vec2::new(1920., 1080.));
    assert_eq!(views.toolbar_state().canvas_size_label, "1920×1080 ▾");
    // 重复设置同一模式返回 false 且不触发无谓变更
    assert!(!views.set_canvas_size_mode(fhd));

    let mobile = UiCanvasSizeMode::Fixed {
        width: 390,
        height: 844,
    };
    assert!(views.set_canvas_size_mode(mobile));
    assert_eq!(views.canvas_size_mode(), mobile);
    assert_eq!(views.state.borrow().canvas.viewport, Vec2::new(390., 844.));

    assert!(views.set_canvas_size_mode(UiCanvasSizeMode::Fullscreen));
    assert_eq!(views.canvas_size_mode(), UiCanvasSizeMode::Fullscreen);
    assert_eq!(views.state.borrow().canvas.viewport, Vec2::new(600., 400.));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn canvas_marquee_selects_intersecting_children_supports_shift_additive_and_paint_only() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 160.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    let third_node = UiLayoutNode::new("Button");
    let third = third_node.id;
    doc.add_node(
        doc.root,
        2,
        third_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 400.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 200.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    let size = Vec2::new(700., 500.);
    scene.update(size, Default::default());
    views.drain_actions();

    // pan = (24, 24), zoom = 1.0:
    // first: world (0..100, 0..40) -> screen (24..124, 24..64)
    // second: world (160..260, 60..100) -> screen (184..284, 84..124)
    // third: world (400..500, 200..240) -> screen (424..524, 224..264)
    // 在空白/根背景 (140, 30) 开始向右下拉框到 (220, 110)，仅覆盖 second；再从 (30, 80) 拉框到 (220, 35) 覆盖 first 和 second
    let start = Vec2::new(140., 30.);
    let end = Vec2::new(220., 110.);
    scene.update(size, pointer(start, true, false));
    views.drain_actions();
    let drag_frame = scene.update(size, pointer(end, false, false));
    assert_eq!(drag_frame.timings.layout_passes, 0);
    assert!(drag_frame.mesh_changed);
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.marquee()
            .is_some_and(|m| m.active)
    );
    scene.update(size, pointer(end, false, true));
    assert_eq!(views.state.borrow().selected_nodes, vec![second]);
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SelectMany { nodes, .. }] if nodes == &[second]
    ));

    // Shift 加选框选：保留 second 并加选 third
    let shift_start = Vec2::new(380., 180.);
    let shift_end = Vec2::new(460., 250.);
    let shift_pointer = |pos: Vec2, down: bool, up: bool| eui::UiInput {
        pointer: Some(eui::PointerState {
            position: pos,
            pressed: !up,
            released: up,
        }),
        pointer_pressed: down,
        modifiers: eui::UiModifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    };
    scene.update(size, shift_pointer(shift_start, true, false));
    views.drain_actions();
    scene.update(size, shift_pointer(shift_end, false, false));
    scene.update(size, shift_pointer(shift_end, false, true));
    let mut expected = vec![second, third];
    expected.sort();
    assert_eq!(views.state.borrow().selected_nodes, expected);

    // 反向框选（从 second 右下空白处拖向 first 内部）同时覆盖 first 与 second
    let rev_start = Vec2::new(295., 135.);
    let rev_end = Vec2::new(60., 45.);
    scene.update(size, pointer(rev_start, true, false));
    views.drain_actions();
    scene.update(size, pointer(rev_end, false, false));
    scene.update(size, pointer(rev_end, false, true));
    let mut expected_two = vec![first, second];
    expected_two.sort();
    assert_eq!(views.state.borrow().selected_nodes, expected_two);
}

#[test]
fn canvas_multi_selection_align_distribute_and_floating_bar_interaction() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    // first: (0, 0), 100x40
    // second: (120, 60), 80x40
    // third: (360, 180), 100x40
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(80.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 120.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    let third_node = UiLayoutNode::new("Button");
    let third = third_node.id;
    doc.add_node(
        doc.root,
        2,
        third_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 360.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 180.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    let size = Vec2::new(700., 500.);
    scene.update(size, Default::default());

    // 1. 单选时对齐不可用，悬浮栏不显示
    views.set_selection(Some(first));
    assert!(!views.align_selection(UiAlignOp::Left));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .alignment_bar_layout(&views.state.borrow())
            .is_none()
    );

    // 2. 选中 2 个控件时支持对齐，不支持分布，悬浮栏显示 6 个对齐按钮
    views.set_selections(Some(first), vec![first, second]);
    assert!(!views.align_selection(UiAlignOp::DistributeH));
    {
        let (_, buttons) = scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .alignment_bar_layout(&views.state.borrow())
            .unwrap();
        assert_eq!(buttons.len(), 6);
    }

    // 3. 选中 3 个控件时支持分布，悬浮栏显示 8 个按钮
    views.set_selections(Some(first), vec![first, second, third]);
    let (_, buttons) = scene
        .root()
        .as_any()
        .downcast_ref::<AuthorView>()
        .unwrap()
        .alignment_bar_layout(&views.state.borrow())
        .unwrap();
    assert_eq!(buttons.len(), 8);

    // 验证水平等距分布：span = 460 - 0 = 460, total_w = 100 + 80 + 100 = 280, gap = 90
    // 期望 middle(second) x = 100 + 90 = 190
    assert!(views.align_selection(UiAlignOp::DistributeH));
    let actions = views.drain_actions();
    let [UiAuthorAction::SetSlots { edits, revision: 8, generation: Some(_) }] = actions.as_slice() else {
        panic!("expected single atomic SetSlots: {actions:?}");
    };
    let second_edit = edits.iter().find(|(id, _)| *id == second).unwrap().1;
    assert!(matches!(
        second_edit,
        StoredSlot::Anchor {
            x: StoredAnchorAxis::Point { offset, .. },
            y: StoredAnchorAxis::Point { offset: 60.0, .. },
            ..
        } if (offset - 190.0).abs() < 0.01
    ));

    // 验证垂直等距分布：span = 220 - 0 = 220, total_h = 120, gap = 50 -> second y = 40 + 50 = 90
    assert!(views.align_selection(UiAlignOp::DistributeV));
    let actions = views.drain_actions();
    let [UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
        panic!("expected single atomic SetSlots: {actions:?}");
    };
    let second_edit = edits.iter().find(|(id, _)| *id == second).unwrap().1;
    assert!(matches!(
        second_edit,
        StoredSlot::Anchor {
            x: StoredAnchorAxis::Point { offset: 120.0, .. },
            y: StoredAnchorAxis::Point { offset, .. },
            ..
        } if (offset - 90.0).abs() < 0.01
    ));

    // 4. 悬停并点击悬浮工具条上的「右对齐」按钮：
    //    悬停仅触发纯重绘（0 布局失效）与 Pointer 光标；点击不取消多选并产出 SetSlots
    scene.update(size, Default::default());
    let right_btn = buttons
        .iter()
        .find(|(op, _)| *op == UiAlignOp::Right)
        .unwrap()
        .1;
    let btn_center = (right_btn.min + right_btn.max) * 0.5;
    let hover_frame = scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: btn_center,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert_eq!(hover_frame.timings.layout_passes, 0);
    assert!(hover_frame.mesh_changed);
    assert_eq!(hover_frame.cursor_icon, Some(eui::CursorIcon::Pointer));
    assert_eq!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .hovered_align_op,
        Some(UiAlignOp::Right)
    );

    scene.update(size, pointer(btn_center, true, false));
    scene.update(size, pointer(btn_center, false, true));
    // 多选保持不变
    assert_eq!(views.state.borrow().selected_nodes.len(), 3);
    // 右对齐目标 max_x = 460 -> first (w=100) x=360, second (w=80) x=380, third (w=100) x=360
    let actions = views.drain_actions();
    let [UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
        panic!("expected single atomic SetSlots from floating bar click: {actions:?}");
    };
    let first_edit = edits.iter().find(|(id, _)| *id == first).unwrap().1;
    let second_edit = edits.iter().find(|(id, _)| *id == second).unwrap().1;
    assert!(matches!(
        first_edit,
        StoredSlot::Anchor {
            x: StoredAnchorAxis::Point { offset, .. },
            ..
        } if (offset - 360.0).abs() < 0.01
    ));
    assert!(matches!(
        second_edit,
        StoredSlot::Anchor {
            x: StoredAnchorAxis::Point { offset, .. },
            ..
        } if (offset - 380.0).abs() < 0.01
    ));
}

#[test]
fn canvas_right_click_context_menu_supports_single_multi_and_empty_actions() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 180.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    let size = Vec2::new(700., 500.);
    scene.update(size, Default::default());
    views.drain_actions();

    let right_click = |pos: Vec2| UiInput {
        pointer: Some(eui::PointerState {
            position: pos,
            pressed: false,
            released: false,
        }),
        secondary_pointer_pressed: true,
        ..Default::default()
    };

    // 1. 右键点击未选中的 first (screen 24..124, 24..64)：自动选中 first 并弹出单选菜单
    let frame = scene.update(size, right_click(Vec2::new(60., 40.)));
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(frame.mesh_changed);
    assert_eq!(views.state.borrow().selected, Some(first));
    views.drain_actions();

    let clone_pos = {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let menu = view.interaction.context_menu().unwrap();
        let (_, rows) = view.context_menu_layout().unwrap();
        let idx = menu
            .items
            .iter()
            .position(|item| item.action == CanvasContextAction::Clone(first))
            .unwrap();
        (rows[idx].min + rows[idx].max) * 0.5
    };
    // 悬停菜单项为纯重绘（0 布局失效）并切 Pointer 光标
    let hover = scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: clone_pos,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert_eq!(hover.timings.layout_passes, 0);
    assert_eq!(hover.cursor_icon, Some(eui::CursorIcon::Pointer));

    // 左键点击「复制节点」产出 Clone 动作并关闭菜单
    scene.update(size, pointer(clone_pos, true, false));
    scene.update(size, pointer(clone_pos, false, true));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.context_menu()
            .is_none()
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Clone { node, revision: 8 }] if *node == first
    ));

    // 2. 多选 [first, second] 时右键保留多选并包含「删除选中 (2)」与对齐菜单项
    views.set_selections(Some(first), vec![first, second]);
    views.drain_actions();
    scene.update(size, right_click(Vec2::new(60., 40.)));
    assert_eq!(views.state.borrow().selected_nodes.len(), 2);
    let delete_pos = {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let menu = view.interaction.context_menu().unwrap();
        let (_, rows) = view.context_menu_layout().unwrap();
        assert!(
            menu.items
                .iter()
                .any(|item| item.action == CanvasContextAction::Align(UiAlignOp::Left))
        );
        let idx = menu
            .items
            .iter()
            .position(|item| item.action == CanvasContextAction::Delete)
            .unwrap();
        (rows[idx].min + rows[idx].max) * 0.5
    };
    scene.update(size, pointer(delete_pos, true, false));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::DeleteMany { nodes, revision: 8 }] if nodes.len() == 2
    ));

    // 3. 无选中时右键空白画布弹出视图菜单，点击「显示布局边框」切换状态且不产作者动作
    views.set_selection(None);
    views.drain_actions();
    scene.update(size, right_click(Vec2::new(500., 350.)));
    let toggle_pos = {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let menu = view.interaction.context_menu().unwrap();
        let (_, rows) = view.context_menu_layout().unwrap();
        let idx = menu
            .items
            .iter()
            .position(|item| item.action == CanvasContextAction::ToggleLayoutBounds)
            .unwrap();
        (rows[idx].min + rows[idx].max) * 0.5
    };
    assert!(!views.toolbar_state().show_layout_bounds);
    scene.update(size, pointer(toggle_pos, true, false));
    assert!(views.toolbar_state().show_layout_bounds);
    assert!(views.drain_actions().is_empty());

    // 4. Escape 关闭菜单
    scene.update(size, right_click(Vec2::new(500., 350.)));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.context_menu()
            .is_some()
    );
    scene.update(
        size,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.context_menu()
            .is_none()
    );
}

#[test]
fn design_canvas_floating_zoom_bar_buttons_hover_and_absorb_padding_clicks() {
    let (views, mut scene, first) = canvas_fixture();
    views.set_canvas_size_mode(UiCanvasSizeMode::Fixed {
        width: 800,
        height: 600,
    });
    views.set_selection(Some(first));
    views.drain_actions();

    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());

    let (bar_rect, buttons) = {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let state = views.state.borrow();
        view.zoom_bar_layout(&state)
            .expect("设计模式下应显示右下角悬浮缩放条")
    };
    let center_of = |target: ZoomBarButton| {
        let (_, rect) = buttons
            .iter()
            .copied()
            .find(|(b, _)| *b == target)
            .unwrap();
        (rect.min + rect.max) * 0.5
    };

    // 悬停在「+」按钮上应高亮并切换指针光标（0 布局失效）
    let plus_pos = center_of(ZoomBarButton::ZoomIn);
    let hover = scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: plus_pos,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert_eq!(hover.timings.layout_passes, 0);
    assert_eq!(hover.cursor_icon, Some(eui::CursorIcon::Pointer));
    assert_eq!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .hovered_zoom_button,
        Some(ZoomBarButton::ZoomIn)
    );

    // 点击「+」放大，且不改变选中项、不产出作者编辑动作
    scene.update(size, pointer(plus_pos, true, false));
    scene.update(size, pointer(plus_pos, false, true));
    assert!((views.zoom_factor() - 1.25).abs() < 1e-4);
    assert_eq!(views.state.borrow().selected, Some(first));
    assert!(views.drain_actions().is_empty());

    // 点击「-」缩小回 100%
    let minus_pos = center_of(ZoomBarButton::ZoomOut);
    scene.update(size, pointer(minus_pos, true, false));
    scene.update(size, pointer(minus_pos, false, true));
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);

    // 点击「适应」使 800×600 画布完整适配 600×400 视口（zoom < 0.7）
    let fit_pos = center_of(ZoomBarButton::FitCanvas);
    scene.update(size, pointer(fit_pos, true, false));
    scene.update(size, pointer(fit_pos, false, true));
    assert!(views.zoom_factor() < 0.7);
    assert_eq!(views.state.borrow().selected, Some(first));

    // 点击百分比按钮重置为 100%
    let reset_pos = center_of(ZoomBarButton::ResetZoom);
    scene.update(size, pointer(reset_pos, true, false));
    scene.update(size, pointer(reset_pos, false, true));
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);

    // 点击缩放条内部边距不应误取消当前选中控件
    let pad_pos = Vec2::new(bar_rect.min.x + 1.0, bar_rect.min.y + 1.0);
    scene.update(size, pointer(pad_pos, true, false));
    scene.update(size, pointer(pad_pos, false, true));
    assert_eq!(views.state.borrow().selected, Some(first));
    assert!(views.drain_actions().is_empty());

    // 切换到预览模式后悬浮缩放条隐藏
    AuthorView::activate_toolbar(&mut views.state.borrow_mut(), 1);
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .zoom_bar_layout(&views.state.borrow())
            .is_none()
    );
}

#[test]
fn design_canvas_zoom_keyboard_shortcuts_zoom_fit_and_reset() {
    let (views, mut scene, _first) = canvas_fixture();
    views.set_canvas_size_mode(UiCanvasSizeMode::Fixed {
        width: 800,
        height: 600,
    });

    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());
    // 先点击画布获取焦点
    scene.update(size, pointer(Vec2::new(100., 100.), true, false));
    scene.update(size, pointer(Vec2::new(100., 100.), false, true));

    let send_key = |scene: &mut eui::UiScene, ch: &str, command: bool, control: bool| {
        scene.update_with_event(
            size,
            UiInput::default(),
            eui::UiEventKind::KeyState {
                key: input::UiInputKey::Character(ch.into()),
                pressed: true,
                repeat: false,
                modifiers: eui::UiModifiers {
                    command,
                    control,
                    ..Default::default()
                },
            },
        );
    };

    // 未按 Cmd/Ctrl 时普通字符键不触发缩放
    send_key(&mut scene, "=", false, false);
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);

    // Cmd + = 放大
    send_key(&mut scene, "=", true, false);
    assert!((views.zoom_factor() - 1.25).abs() < 1e-4);

    // Ctrl + - 缩小
    send_key(&mut scene, "-", false, true);
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);

    // Cmd + 0 适应画布
    send_key(&mut scene, "0", true, false);
    assert!(views.zoom_factor() < 0.7);

    // Cmd + 1 重置 100%
    send_key(&mut scene, "1", true, false);
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);

    // 预览模式下不响应设计画布缩放快捷键
    AuthorView::activate_toolbar(&mut views.state.borrow_mut(), 1);
    send_key(&mut scene, "=", true, false);
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);
}

#[test]
fn design_canvas_space_hand_tool_pans_without_changing_selection() {
    let (views, mut scene, first) = canvas_fixture();
    views.set_selection(Some(first));
    views.drain_actions();

    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());
    // 点击画布获取焦点
    scene.update(size, pointer(Vec2::new(50., 50.), true, false));
    scene.update(size, pointer(Vec2::new(50., 50.), false, true));
    views.set_selection(Some(first));
    views.drain_actions();

    let initial_pan = views.state.borrow().canvas.pan;

    // 按住空格键进入抓手平移态
    let hold = scene.update_with_event(
        size,
        UiInput::default(),
        eui::UiEventKind::KeyState {
            key: input::UiInputKey::Space,
            pressed: true,
            repeat: false,
            modifiers: eui::UiModifiers::default(),
        },
    );
    assert_eq!(hold.cursor_icon, Some(eui::CursorIcon::Grabbing));

    // 左键拖拽平移画布
    scene.update(size, pointer(Vec2::new(200., 180.), true, false));
    scene.update(size, pointer(Vec2::new(260., 210.), false, false));
    scene.update(size, pointer(Vec2::new(260., 210.), false, true));

    let after_pan = views.state.borrow().canvas.pan;
    assert!((after_pan.x - (initial_pan.x + 60.)).abs() < 1e-3);
    assert!((after_pan.y - (initial_pan.y + 30.)).abs() < 1e-3);
    assert_eq!(views.state.borrow().selected, Some(first));
    assert!(views.drain_actions().is_empty());

    // 松开空格键恢复默认光标
    let release = scene.update_with_event(
        size,
        UiInput::default(),
        eui::UiEventKind::KeyState {
            key: input::UiInputKey::Space,
            pressed: false,
            repeat: false,
            modifiers: eui::UiModifiers::default(),
        },
    );
    assert_eq!(release.cursor_icon, Some(eui::CursorIcon::Default));
}

#[test]
fn canvas_container_scoped_marquee_selects_direct_children_and_preserves_container_click_and_drag() {
    use ui_editor::layout_document::UiLayoutNode;

    let views = UiAuthorViews::new();
    {
        let mut state = views.state.borrow_mut();
        state.canvas.size_mode = UiCanvasSizeMode::Fixed {
            width: 800,
            height: 600,
        };
        state.canvas.pan = Vec2::new(24., 24.);
    }
    let mut doc = LayoutDocument::new("Scoped Canvas", UiLayoutNode::new("AnchorPanel"));
    let registry = WidgetFactoryRegistry::new();
    let mut canvas_node = UiLayoutNode::new("Canvas");
    canvas_node.name = "HudCanvas".into();
    let canvas_id = doc
        .add_node(
            doc.root,
            0,
            canvas_node,
            StoredSlot::Anchor {
                item: StoredItemLayout {
                    width: StoredLength::Pixels(360.),
                    height: StoredLength::Pixels(240.),
                    ..Default::default()
                },
                x: StoredAnchorAxis::Point {
                    at: 0.,
                    offset: 40.,
                },
                y: StoredAnchorAxis::Point {
                    at: 0.,
                    offset: 40.,
                },
                pivot: [0., 0.],
            },
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let mut child_a_node = UiLayoutNode::new("Button");
    child_a_node.name = "BtnA".into();
    let child_a = doc
        .add_node(
            canvas_id,
            0,
            child_a_node,
            StoredSlot::Canvas {
                x: 20.,
                y: 20.,
                width: StoredLength::Pixels(80.),
                height: StoredLength::Pixels(40.),
                z_index: 0,
            },
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let mut child_b_node = UiLayoutNode::new("Button");
    child_b_node.name = "BtnB".into();
    let child_b = doc
        .add_node(
            canvas_id,
            1,
            child_b_node,
            StoredSlot::Canvas {
                x: 140.,
                y: 30.,
                width: StoredLength::Pixels(80.),
                height: StoredLength::Pixels(40.),
                z_index: 0,
            },
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let mut outside_node = UiLayoutNode::new("Button");
    outside_node.name = "OutsideBtn".into();
    let outside = doc
        .add_node(
            doc.root,
            1,
            outside_node,
            StoredSlot::Anchor {
                item: StoredItemLayout {
                    width: StoredLength::Pixels(80.),
                    height: StoredLength::Pixels(40.),
                    ..Default::default()
                },
                x: StoredAnchorAxis::Point {
                    at: 0.,
                    offset: 440.,
                },
                y: StoredAnchorAxis::Point {
                    at: 0.,
                    offset: 60.,
                },
                pivot: [0., 0.],
            },
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    views.set_document(Some(Arc::new(doc)), 10);
    let mut scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
    let size = Vec2::new(700., 500.);
    scene.update(size, Default::default());
    views.drain_actions();

    // pan=(24,24):
    // HudCanvas: world (40..400, 40..280) -> screen (64..424, 64..304)
    // BtnA: world (60..140, 60..100) -> screen (84..164, 84..124)
    // BtnB: world (180..260, 70..110) -> screen (204..284, 94..134)
    // OutsideBtn: world (440..520, 60..100) -> screen (464..544, 84..124)

    // 1. 在未选中的 Canvas 容器空白处按下并拖拽 -> 仅框选其直接子控件，即使框选范围拖出容器覆盖到外部控件
    let start = Vec2::new(74., 74.);
    let end = Vec2::new(500., 160.);
    scene.update(size, pointer(start, true, false));
    views.drain_actions();
    let drag_frame = scene.update(size, pointer(end, false, false));
    assert_eq!(drag_frame.timings.layout_passes, 0);
    assert_eq!(drag_frame.cursor_icon, Some(eui::CursorIcon::Crosshair));
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let m = view.interaction.marquee().expect("应启动容器作用域框选");
        assert!(m.active);
        assert_eq!(m.scope_parent, Some(canvas_id));
    }
    scene.update(size, pointer(end, false, true));
    let mut expected_children = vec![child_a, child_b];
    expected_children.sort();
    assert_eq!(views.state.borrow().selected_nodes, expected_children);
    assert!(!views.state.borrow().selected_nodes.contains(&canvas_id));
    assert!(!views.state.borrow().selected_nodes.contains(&outside));
    views.drain_actions();

    // 2. 在 Canvas 容器空白处短点击（<4px）仍正常选中容器本身
    let empty_in_canvas = Vec2::new(350., 250.);
    scene.update(size, pointer(empty_in_canvas, true, false));
    scene.update(size, pointer(empty_in_canvas + Vec2::new(1., 1.), false, false));
    scene.update(size, pointer(empty_in_canvas + Vec2::new(1., 1.), false, true));
    assert_eq!(views.state.borrow().selected_nodes, vec![canvas_id]);
    views.drain_actions();

    // 3. 当可移动的 Canvas 容器已被选中时，无修饰键拖拽会移动容器（产生 SetSlot），而非框选
    scene.update(size, pointer(empty_in_canvas, true, false));
    views.drain_actions();
    scene.update(size, pointer(empty_in_canvas + Vec2::new(20., 15.), false, false));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction
            .drag()
            .is_some()
    );
    scene.update(size, pointer(empty_in_canvas + Vec2::new(20., 15.), false, true));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetSlot { node, .. }] if *node == canvas_id
    ));

    // 4. 从画布外部空白处向 Canvas 内拉框（仅擦碰 Canvas 而未完整包含它）：自动过滤背景容器，仅选命中的子控件
    views.set_selection(None);
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(30., 30.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(150., 120.), false, false));
    scene.update(size, pointer(Vec2::new(150., 120.), false, true));
    assert_eq!(views.state.borrow().selected_nodes, vec![child_a]);

    // 5. 从画布外部拉框完整包含整个 Canvas 容器：选中 Canvas 容器本身，不去重复选中其子控件
    scene.update(size, pointer(Vec2::new(30., 30.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(430., 315.), false, false));
    scene.update(size, pointer(Vec2::new(430., 315.), false, true));
    assert_eq!(views.state.borrow().selected_nodes, vec![canvas_id]);
}

#[test]
fn canvas_marquee_toggle_contain_cancel_escape_parent_and_select_all() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 160.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    let size = Vec2::new(700., 500.);
    scene.update(size, Default::default());
    views.drain_actions();

    // first: screen (24..124, 24..64), second: screen (184..284, 84..124)
    let mod_pointer = |pos: Vec2, down: bool, up: bool, modifiers: eui::UiModifiers| eui::UiInput {
        pointer: Some(eui::PointerState {
            position: pos,
            pressed: !up,
            released: up,
        }),
        pointer_pressed: down,
        modifiers,
        ..Default::default()
    };

    // 1. Alt 包含模式：部分相交不选中，完整包含才选中
    let alt = eui::UiModifiers {
        alt: true,
        ..Default::default()
    };
    // 仅部分覆盖 second (184..284, 84..124)
    scene.update(size, mod_pointer(Vec2::new(140., 70.), true, false, alt));
    scene.update(size, mod_pointer(Vec2::new(220., 110.), false, false, alt));
    scene.update(size, mod_pointer(Vec2::new(220., 110.), false, true, alt));
    assert!(views.state.borrow().selected_nodes.is_empty());

    // 完整包住 second
    scene.update(size, mod_pointer(Vec2::new(170., 70.), true, false, alt));
    scene.update(size, mod_pointer(Vec2::new(295., 135.), false, false, alt));
    scene.update(size, mod_pointer(Vec2::new(295., 135.), false, true, alt));
    assert_eq!(views.state.borrow().selected_nodes, vec![second]);

    // 2. Cmd/Ctrl 反选模式（XOR）：同时框过 first（未选）与 second（已选）-> 变为仅选 first
    let cmd = eui::UiModifiers {
        command: true,
        ..Default::default()
    };
    scene.update(size, mod_pointer(Vec2::new(300., 140.), true, false, cmd));
    scene.update(size, mod_pointer(Vec2::new(80., 40.), false, false, cmd));
    scene.update(size, mod_pointer(Vec2::new(80., 40.), false, true, cmd));
    assert_eq!(views.state.borrow().selected_nodes, vec![first]);

    // 3. 框选进行中按 Esc 取消并恢复框选前的选区 [first]
    scene.update(size, pointer(Vec2::new(140., 30.), true, false));
    scene.update(size, pointer(Vec2::new(260., 120.), false, false));
    scene.update(
        size,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction
            .marquee()
            .is_none()
    );
    assert_eq!(views.state.borrow().selected_nodes, vec![first]);

    // 4. 无交互态按 Esc 选中父容器（root）
    let root_id = views.state.borrow().document.as_ref().unwrap().root;
    scene.update(
        size,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert_eq!(views.state.borrow().selected_nodes, vec![root_id]);

    // 5. Cmd/Ctrl + A（UiCommand::SelectAll）选中当前容器全部直接子节点
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Command(eui::UiCommandEvent {
            command: eui::UiCommand::SelectAll,
            text: None,
        }),
    );
    let mut both = vec![first, second];
    both.sort();
    assert_eq!(views.state.borrow().selected_nodes, both);
}

#[test]
fn design_canvas_hover_highlight_edge_auto_pan_and_hierarchy_shift_range() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 160.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    let third_node = UiLayoutNode::new("Button");
    let third = third_node.id;
    doc.add_node(
        doc.root,
        2,
        third_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 320.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 120.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());

    // 1. 悬停未选中控件记录 hovered_node，且纯重绘（0 布局失效）
    let hover = scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(220., 100.),
                pressed: false,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert_eq!(hover.timings.layout_passes, 0);
    assert_eq!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .hovered_node,
        Some(second)
    );

    // 2. 框选拖到视口右边缘触发边缘自动平移并扩展 marquee.current_world
    let pan_before = views.state.borrow().canvas.pan;
    scene.update(size, pointer(Vec2::new(450., 200.), true, false));
    scene.update(size, pointer(Vec2::new(595., 200.), false, false));
    let world_before = scene
        .root()
        .as_any()
        .downcast_ref::<AuthorView>()
        .unwrap()
        .interaction
        .marquee()
        .unwrap()
        .current_world;
    scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<AuthorView>()
        .unwrap()
        .update_frame(0.05, eui::MotionTheme::default());
    let pan_after = views.state.borrow().canvas.pan;
    let world_after = scene
        .root()
        .as_any()
        .downcast_ref::<AuthorView>()
        .unwrap()
        .interaction
        .marquee()
        .unwrap()
        .current_world;
    assert!(pan_after.x < pan_before.x, "拖近右边缘应向左平移画布");
    assert!(world_after.x > world_before.x, "自动平移应同步扩展框选世界坐标");
    scene.update(size, pointer(Vec2::new(595., 200.), false, true));

    // 3. 层级面板 Shift + 点击连续区间多选
    let mut hierarchy_scene =
        eui::UiScene::new(AuthorView::new(Kind::Hierarchy, views.state.clone()));
    let h_size = Vec2::new(260., 400.);
    hierarchy_scene.update(h_size, Default::default());
    // row 0 = root, row 1 = first, row 2 = second, row 3 = third
    let row_pos = |row: usize| Vec2::new(80., 42. + row as f32 * 26. + 10.);
    hierarchy_scene.update(h_size, pointer(row_pos(1), true, false));
    hierarchy_scene.update(h_size, pointer(row_pos(1), false, true));
    assert_eq!(views.state.borrow().selected_nodes, vec![first]);

    let shift_click = |pos: Vec2, down: bool, up: bool| UiInput {
        pointer: Some(eui::PointerState {
            position: pos,
            pressed: !up,
            released: up,
        }),
        pointer_pressed: down,
        modifiers: eui::UiModifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    };
    hierarchy_scene.update(h_size, shift_click(row_pos(3), true, false));
    hierarchy_scene.update(h_size, shift_click(row_pos(3), false, true));
    let mut expected_range = vec![first, second, third];
    expected_range.sort();
    assert_eq!(views.state.borrow().selected_nodes, expected_range);
}

#[test]
fn canvas_alt_drag_duplicates_single_and_multi_selection_with_live_preview_snap_and_cancel() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 140.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 20.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 12);
    let size = Vec2::new(700., 500.);
    scene.update(size, Default::default());
    views.drain_actions();

    let alt_pointer = |pos: Vec2, down: bool, up: bool, shift: bool| eui::UiInput {
        pointer: Some(eui::PointerState {
            position: pos,
            pressed: !up,
            released: up,
        }),
        pointer_pressed: down,
        modifiers: eui::UiModifiers {
            alt: true,
            shift,
            ..Default::default()
        },
        ..Default::default()
    };

    // first: world (0..100, 0..40) -> screen (24..124, 24..64)
    // 1. 单选 Alt + 拖拽：实时预览保留原件并在新位置渲染副本，且 Shift 轴锁与吸附生效
    let start = Vec2::new(50., 40.);
    let moved = Vec2::new(50. + 2.0, 40. + 60.0); // x 偏移 2px 吸附回原件左边缘 (x=0)
    scene.update(size, alt_pointer(start, true, false, false));
    views.drain_actions();
    scene.update(size, alt_pointer(moved, false, false, false));
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let drag = view.interaction.drag().expect("应进入复制拖拽态");
        assert!(drag.duplicate);
        assert_eq!(drag.duplicate_preview_nodes.len(), 1);
        let (src_id, clone_id) = drag.duplicate_preview_nodes[0];
        assert_eq!(src_id, first);
        assert_ne!(clone_id, first);
        let transient_geo = view
            .transient
            .as_ref()
            .and_then(|p| p.geometry())
            .expect("复制拖拽应构建实时预览");
        // 原件保持在 (0, 0)，副本移动到 (0, 60)（吸附回原件左边缘）
        assert!((transient_geo.nodes[&first].actual_bounds.min.x - 0.0).abs() < 0.01);
        assert!((transient_geo.nodes[&first].actual_bounds.min.y - 0.0).abs() < 0.01);
        assert!((transient_geo.nodes[&clone_id].actual_bounds.min.x - 0.0).abs() < 0.01);
        assert!((transient_geo.nodes[&clone_id].actual_bounds.min.y - 60.0).abs() < 0.01);
    }
    scene.update(size, alt_pointer(moved, false, true, false));
    let actions = views.drain_actions();
    assert!(matches!(
        actions.as_slice(),
        [UiAuthorAction::DuplicateWithSlots {
            edits,
            revision: 12,
            generation: Some(_),
        }] if edits.len() == 1
            && edits[0].0 == first
            && matches!(
                edits[0].1,
                StoredSlot::Anchor {
                    x: StoredAnchorAxis::Point { offset: ox, .. },
                    y: StoredAnchorAxis::Point { offset: oy, .. },
                    ..
                } if ox.abs() < 0.01 && (oy - 60.0).abs() < 0.01
            )
    ));

    // 2. 多选 Alt + 拖拽：一次原子 DuplicateWithSlots 同时复制两个控件
    views.set_selections(Some(first), vec![first, second]);
    views.drain_actions();
    scene.update(size, alt_pointer(start, true, false, false));
    views.drain_actions();
    scene.update(size, alt_pointer(start + Vec2::new(30., 80.), false, false, false));
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let drag = view.interaction.drag().expect("多选应进入复制拖拽态");
        assert!(drag.duplicate);
        assert_eq!(drag.duplicate_preview_nodes.len(), 2);
    }
    scene.update(size, alt_pointer(start + Vec2::new(30., 80.), false, true, false));
    let actions = views.drain_actions();
    let [UiAuthorAction::DuplicateWithSlots { edits, .. }] = actions.as_slice() else {
        panic!("expected atomic multi-select DuplicateWithSlots: {actions:?}");
    };
    assert_eq!(edits.len(), 2);
    assert!(edits.iter().any(|(id, _)| *id == first));
    assert!(edits.iter().any(|(id, _)| *id == second));

    // 3. Alt + 拖拽中途按 Esc 取消：清空预览且不产出任何复制动作
    views.set_selection(Some(first));
    views.drain_actions();
    scene.update(size, alt_pointer(start, true, false, false));
    views.drain_actions();
    scene.update(size, alt_pointer(start + Vec2::new(50., 50.), false, false, false));
    scene.update(
        size,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(views.drain_actions().is_empty());
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .transient
            .is_none()
    );

    // 4. 零位移 Alt + 点击松手不产生复制
    scene.update(size, alt_pointer(start, true, false, false));
    views.drain_actions();
    scene.update(size, alt_pointer(start, false, true, false));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn canvas_cmd_d_quick_duplicates_with_offset_and_respects_managed_shortcuts() {
    let (views, mut scene, first) = canvas_fixture();
    views.set_selection(Some(first));
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());
    let canvas = views.canvas_widget_id(&scene).unwrap();
    scene.request_focus(canvas);
    scene.update(size, Default::default());
    views.drain_actions();

    let send_cmd_d = |scene: &mut eui::UiScene| {
        scene.update_with_event(
            size,
            UiInput::default(),
            eui::UiEventKind::KeyState {
                key: input::UiInputKey::Character("d".into()),
                pressed: true,
                repeat: false,
                modifiers: eui::UiModifiers {
                    command: true,
                    ..Default::default()
                },
            },
        );
    };

    // 1. 独立 AuthorView 下 Cmd + D 产出带 (+16, +16) 偏移的 DuplicateWithSlots
    send_cmd_d(&mut scene);
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::DuplicateWithSlots {
            edits,
            generation: None,
            ..
        }] if edits.len() == 1
            && edits[0].0 == first
            && matches!(
                edits[0].1,
                StoredSlot::Anchor {
                    x: StoredAnchorAxis::Point { offset: 16.0, .. },
                    y: StoredAnchorAxis::Point { offset: 16.0, .. },
                    ..
                }
            )
    ));

    // 2. 宿主接管快捷键时画布不再重复触发
    views.state.borrow_mut().input_actions.author_shortcuts_managed = true;
    send_cmd_d(&mut scene);
    assert!(views.drain_actions().is_empty());
}

