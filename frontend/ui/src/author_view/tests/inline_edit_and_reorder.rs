use super::*;

#[test]
fn design_canvas_alt_distance_measurements_between_parent_and_siblings() {
    use ui_editor::layout_document::UiLayoutNode;

    // 1. 纯几何计算：父子包含关系产生四周边距
    let parent_rect = Rect::from_min_max(Vec2::new(0., 0.), Vec2::new(400., 300.));
    let child_rect = Rect::from_min_max(Vec2::new(40., 20.), Vec2::new(140., 80.));
    let margins = compute_distance_measurements(child_rect, parent_rect);
    assert_eq!(margins.len(), 4);
    assert!((margins[0].distance - 40.).abs() < 1e-3); // left
    assert!((margins[1].distance - 260.).abs() < 1e-3); // right
    assert!((margins[2].distance - 20.).abs() < 1e-3); // top
    assert!((margins[3].distance - 220.).abs() < 1e-3); // bottom

    // 2. 纯几何计算：无垂直重叠的分离兄弟控件产生水平+垂直间距与延长辅助线
    let sib_rect = Rect::from_min_max(Vec2::new(200., 120.), Vec2::new(300., 160.));
    let gaps = compute_distance_measurements(child_rect, sib_rect);
    assert_eq!(gaps.len(), 2);
    assert!((gaps[0].distance - 60.).abs() < 1e-3); // horizontal gap: 200 - 140
    assert!(gaps[0].extension.is_some());
    assert!((gaps[1].distance - 40.).abs() < 1e-3); // vertical gap: 120 - 80
    assert!(gaps[1].extension.is_some());

    // 3. 画布交互：选中 first 并按住 Alt 悬停 second / 空白处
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
    views.set_selection(Some(first));
    let size = Vec2::new(700., 500.);
    scene.update(size, UiInput::default());

    // 按住 Alt 悬停在 second 上（screen ≈ 204..304, 84..124）
    let alt_hover = scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(230., 100.),
                pressed: false,
                released: false,
            }),
            modifiers: eui::UiModifiers {
                alt: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    assert_eq!(alt_hover.timings.layout_passes, 0);
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let state = views.state.borrow();
        let g = state.preview.as_ref().unwrap().geometry().unwrap();
        let (src, tgt) = view
            .distance_measure_pair(&state, g)
            .expect("按住 Alt 悬停兄弟控件时应返回测量对");
        assert_eq!(src, g.nodes.get(&first).unwrap().actual_bounds);
        assert_eq!(tgt, g.nodes.get(&second).unwrap().actual_bounds);
    }

    // 按住 Alt 悬停在选中控件自身上时，回退测量其到父容器的边距
    scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(60., 40.),
                pressed: false,
                released: false,
            }),
            modifiers: eui::UiModifiers {
                alt: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let state = views.state.borrow();
        let g = state.preview.as_ref().unwrap().geometry().unwrap();
        let root = state.document.as_ref().unwrap().root;
        let (src, tgt) = view
            .distance_measure_pair(&state, g)
            .expect("悬停自身时应回退测量相对父容器的边距");
        assert_eq!(src, g.nodes.get(&first).unwrap().actual_bounds);
        assert_eq!(tgt, g.nodes.get(&root).unwrap().actual_bounds);
    }

    // 松开 Alt 后隐藏测量红线
    scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(230., 100.),
                pressed: false,
                released: false,
            }),
            modifiers: eui::UiModifiers::default(),
            ..Default::default()
        },
    );
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let state = views.state.borrow();
        let g = state.preview.as_ref().unwrap().geometry().unwrap();
        assert!(view.distance_measure_pair(&state, g).is_none());
    }
}

#[test]
fn design_canvas_double_click_inline_text_edit_commits_on_enter_and_outside_click_cancels_on_escape() {
    let (views, mut scene, button) = canvas_fixture();
    {
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&button).unwrap().text = "确定".into();
        views.set_document(Some(Arc::new(doc)), 8);
    }
    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());
    views.drain_actions();

    let center = Vec2::new(60., 44.);
    let double_click = |scene: &mut eui::UiScene| {
        scene.update(size, pointer(center, true, false));
        scene.update(size, pointer(center, false, true));
        scene.update(size, pointer(center, true, false));
        scene.update(size, pointer(center, false, true));
    };

    // 1. 双击 Button 进入内联编辑，全选原文本，输入替换后按 Enter 提交 SetProperty
    double_click(&mut scene);
    views.drain_actions();
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let edit = view
            .interaction.inline_text_edit()
            .expect("双击文本控件应进入内联编辑状态");
        assert_eq!(edit.node, button);
        assert_eq!(edit.draft, "确定");
        assert!(edit.select_all);
    }

    // 输入新文本替换全选内容
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "提交按钮!".into(),
        }),
    );
    // Backspace 删除感叹号
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Backspace,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    // 方向键左移 + 插入文字不应触发画布微调
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::ArrowLeft,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "主".into(),
        }),
    );
    // 组合态 IME 预览在按 Enter 提交前不会提前产出作者动作
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Ime(eui::UiImeEvent {
            preedit: "!".into(),
            cursor: None,
        }),
    );
    assert!(views.drain_actions().is_empty());

    // Enter 提交
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Enter,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.inline_text_edit()
            .is_none()
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperty {
            node,
            revision: 8,
            property,
            value: cell_semantics::SemanticValue::Text(text),
        }] if *node == button && property == "text" && text == "提交按主!钮"
    ));

    // 2. 再次双击，修改后按 Escape 取消不产出任何动作
    double_click(&mut scene);
    views.drain_actions();
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "临时修改".into(),
        }),
    );
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Escape,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.inline_text_edit()
            .is_none()
    );
    assert!(views.drain_actions().is_empty());

    // 3. 再次双击，修改后点击画布空白处提交
    double_click(&mut scene);
    views.drain_actions();
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "外点提交".into(),
        }),
    );
    scene.update(size, pointer(Vec2::new(400., 300.), true, false));
    scene.update(size, pointer(Vec2::new(400., 300.), false, true));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.inline_text_edit()
            .is_none()
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperty {
            node,
            revision: 8,
            property,
            value: cell_semantics::SemanticValue::Text(text),
        }] if *node == button && property == "text" && text == "外点提交"
    ));

    // 4. 再次双击，未修改直接 Enter 不产出多余动作
    double_click(&mut scene);
    views.drain_actions();
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Enter,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    assert!(views.drain_actions().is_empty());
}

#[test]
fn design_canvas_double_click_ignores_non_text_containers() {
    let (views, mut scene, container) = canvas_fixture();
    {
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&container).unwrap().tag = "HBox".into();
        views.set_document(Some(Arc::new(doc)), 8);
    }
    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());
    views.drain_actions();

    let center = Vec2::new(60., 44.);
    scene.update(size, pointer(center, true, false));
    scene.update(size, pointer(center, false, true));
    scene.update(size, pointer(center, true, false));
    scene.update(size, pointer(center, false, true));

    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.inline_text_edit()
            .is_none(),
        "容器控件双击不应进入内联文本编辑"
    );
}

fn linear_reorder_fixture(
    container_tag: &str,
    child_count: usize,
) -> (UiAuthorViews, eui::UiScene, UiNodeId, Vec<UiNodeId>) {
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
    let mut container = UiLayoutNode::new(container_tag);
    container.attributes.insert("spacing".into(), "8".into());
    let container_id = container.id;
    let mut doc = LayoutDocument::new("Linear Reorder", container);
    let registry = WidgetFactoryRegistry::new();
    let mut children = Vec::with_capacity(child_count);
    for i in 0..child_count {
        let mut btn = UiLayoutNode::new("Button");
        btn.text = format!("Item {i}");
        let id = doc
            .add_node(
                container_id,
                i,
                btn,
                StoredSlot::Linear {
                    item: StoredItemLayout {
                        width: StoredLength::Pixels(100.),
                        height: StoredLength::Pixels(40.),
                        ..Default::default()
                    },
                    grow: 0.,
                    cross_align: StoredAlign::Start,
                },
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        children.push(id);
    }
    views.set_document(Some(Arc::new(doc)), 12);
    assert!(
        views.state.borrow().error.is_none(),
        "{:?}",
        views.state.borrow().error
    );
    let mut scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
    scene.update(Vec2::new(700., 500.), UiInput::default());
    views.drain_actions();
    (views, scene, container_id, children)
}

#[test]
fn design_canvas_vbox_children_drag_to_reorder_vertically() {
    let (views, mut scene, _container, children) = linear_reorder_fixture("VBox", 3);
    let size = Vec2::new(700., 500.);
    let screen_center = |node: UiNodeId| {
        let s = views.state.borrow();
        let b = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&node].actual_bounds;
        s.canvas.pan + (b.min + b.max) * 0.5
    };

    let c0 = screen_center(children[0]);
    let c1 = screen_center(children[1]);
    let c2 = screen_center(children[2]);
    assert!(c1.y > c0.y + 30. && c2.y > c1.y + 30.);

    // 1. 向下拖动第 0 项经过第 1 项并继续拖到第 2 项下方
    scene.update(size, pointer(c0, true, false));
    views.drain_actions();
    let mid_frame = scene.update(size, pointer(Vec2::new(c0.x, c1.y + 12.), false, false));
    assert_eq!(mid_frame.timings.layout_passes, 0);
    assert!(mid_frame.mesh_changed);
    assert!(views.has_unconfirmed_canvas_draft(&scene));
    assert!(views.drain_actions().is_empty());
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let drag = view.interaction.reorder_drag().expect("应处于纵向拖动排序态");
        assert!(drag.active);
        assert!(drag.can_drop);
        assert_eq!(drag.axis, LinearReorderAxis::Vertical);
        assert_eq!(drag.original_index, 0);
        assert_eq!(drag.target_index, 1);
        let (a, b) = drag.indicator_line.expect("应生成水平插入指示线");
        assert!((a.y - b.y).abs() < 0.01 && (b.x - a.x).abs() > 10.0);
    }

    // 继续拖到最后一项下方并释放 -> Reorder { index: 2 }
    let drop_end = Vec2::new(c0.x, c2.y + 30.);
    scene.update(size, pointer(drop_end, false, false));
    scene.update(size, pointer(drop_end, false, true));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.reorder_drag()
            .is_none()
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Reorder {
            node,
            index: 2,
            revision: 12,
        }] if *node == children[0]
    ));

    // 2. 向上拖动第 2 项到第 0 项上方 -> Reorder { index: 0 }
    scene.update(size, pointer(c2, true, false));
    views.drain_actions();
    let drop_top = Vec2::new(c2.x, c0.y - 16.);
    scene.update(size, pointer(drop_top, false, false));
    scene.update(size, pointer(drop_top, false, true));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Reorder {
            node,
            index: 0,
            revision: 12,
        }] if *node == children[2]
    ));
}

#[test]
fn design_canvas_hbox_children_drag_to_reorder_horizontally() {
    let (views, mut scene, _container, children) = linear_reorder_fixture("HBox", 3);
    let size = Vec2::new(700., 500.);
    let screen_center = |node: UiNodeId| {
        let s = views.state.borrow();
        let b = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&node].actual_bounds;
        s.canvas.pan + (b.min + b.max) * 0.5
    };

    let c0 = screen_center(children[0]);
    let c1 = screen_center(children[1]);
    let c2 = screen_center(children[2]);
    assert!(c1.x > c0.x + 80. && c2.x > c1.x + 80.);

    // 1. 向右拖动第 0 项到第 2 项右侧 -> Reorder { index: 2 }
    scene.update(size, pointer(c0, true, false));
    views.drain_actions();
    let drop_right = Vec2::new(c2.x + 40., c0.y);
    let drag_frame = scene.update(size, pointer(drop_right, false, false));
    assert_eq!(drag_frame.timings.layout_passes, 0);
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let drag = view.interaction.reorder_drag().expect("应处于横向拖动排序态");
        assert!(drag.active);
        assert!(drag.can_drop);
        assert_eq!(drag.axis, LinearReorderAxis::Horizontal);
        assert_eq!(drag.target_index, 2);
        let (a, b) = drag.indicator_line.expect("应生成竖直插入指示线");
        assert!((a.x - b.x).abs() < 0.01 && (b.y - a.y).abs() > 10.0);
    }
    scene.update(size, pointer(drop_right, false, true));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Reorder {
            node,
            index: 2,
            revision: 12,
        }] if *node == children[0]
    ));

    // 2. 向左拖动第 2 项到第 0 项左侧 -> Reorder { index: 0 }
    scene.update(size, pointer(c2, true, false));
    views.drain_actions();
    let drop_left = Vec2::new(c0.x - 40., c2.y);
    scene.update(size, pointer(drop_left, false, false));
    scene.update(size, pointer(drop_left, false, true));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Reorder {
            node,
            index: 0,
            revision: 12,
        }] if *node == children[2]
    ));
}

#[test]
fn design_canvas_linear_reorder_edge_cases_and_no_conflict_with_resize_and_inline_edit() {
    let (views, mut scene, _container, children) = linear_reorder_fixture("VBox", 3);
    let size = Vec2::new(700., 500.);
    let screen_bounds = |node: UiNodeId| {
        let s = views.state.borrow();
        let b = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&node].actual_bounds;
        Rect::from_min_max(s.canvas.pan + b.min, s.canvas.pan + b.max)
    };
    let b0 = screen_bounds(children[0]);
    let c0 = (b0.min + b0.max) * 0.5;
    let b1 = screen_bounds(children[1]);
    let c1 = (b1.min + b1.max) * 0.5;
    let b2 = screen_bounds(children[2]);
    let c2 = (b2.min + b2.max) * 0.5;

    // 1. 小于 4px 抖动不激活排序，不产出 Reorder
    scene.update(size, pointer(c0, true, false));
    views.drain_actions();
    scene.update(size, pointer(c0 + Vec2::new(1., 2.), false, false));
    assert!(!views.has_unconfirmed_canvas_draft(&scene));
    scene.update(size, pointer(c0 + Vec2::new(1., 2.), false, true));
    assert!(views.drain_actions().is_empty());

    // 2. 拖出阈值后再拖回原位松手不产出 Reorder（使用第 1 项避免与步骤 1 构成双击）
    scene.update(size, pointer(c1, true, false));
    views.drain_actions();
    scene.update(size, pointer(c2 + Vec2::new(0., 25.), false, false));
    assert!(views.has_unconfirmed_canvas_draft(&scene));
    scene.update(size, pointer(c1, false, false));
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let drag = view.interaction.reorder_drag().unwrap();
        assert!(!drag.can_drop);
        assert!(drag.indicator_line.is_none());
    }
    scene.update(size, pointer(c1, false, true));
    assert!(views.drain_actions().is_empty());

    // 3. 拖到容器外部不可落入区域时：保留原位虚框且不显示插入线，松手回到原位不产出 Reorder
    {
        use ui_editor::layout_document::UiLayoutNode;
        let nested_views = UiAuthorViews::new();
        {
            let mut state = nested_views.state.borrow_mut();
            state.canvas.size_mode = UiCanvasSizeMode::Fixed {
                width: 800,
                height: 600,
            };
            state.canvas.pan = Vec2::new(24., 24.);
        }
        let mut doc = LayoutDocument::new("Nested VBox", UiLayoutNode::new("AnchorPanel"));
        let registry = WidgetFactoryRegistry::new();
        let mut vbox = UiLayoutNode::new("VBox");
        vbox.attributes.insert("spacing".into(), "8".into());
        let vbox_id = doc
            .add_node(
                doc.root,
                0,
                vbox,
                StoredSlot::Anchor {
                    item: StoredItemLayout {
                        width: StoredLength::Pixels(120.),
                        height: StoredLength::Pixels(160.),
                        ..Default::default()
                    },
                    x: StoredAnchorAxis::default(),
                    y: StoredAnchorAxis::default(),
                    pivot: [0., 0.],
                },
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let mut nested_children = Vec::new();
        for i in 0..3 {
            let mut btn = UiLayoutNode::new("Button");
            btn.text = format!("Nested {i}");
            let id = doc
                .add_node(
                    vbox_id,
                    i,
                    btn,
                    StoredSlot::Linear {
                        item: StoredItemLayout {
                            width: StoredLength::Pixels(100.),
                            height: StoredLength::Pixels(40.),
                            ..Default::default()
                        },
                        grow: 0.,
                        cross_align: StoredAlign::Start,
                    },
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap();
            nested_children.push(id);
        }
        nested_views.set_document(Some(Arc::new(doc)), 12);
        let mut nested_scene =
            eui::UiScene::new(AuthorView::new(Kind::Canvas, nested_views.state.clone()));
        nested_scene.update(size, UiInput::default());
        nested_views.drain_actions();

        let nested_center = |node: UiNodeId| {
            let s = nested_views.state.borrow();
            let b = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&node].actual_bounds;
            s.canvas.pan + (b.min + b.max) * 0.5
        };
        let nc0 = nested_center(nested_children[0]);
        let nc2 = nested_center(nested_children[2]);

        nested_scene.update(size, pointer(nc0, true, false));
        nested_views.drain_actions();
        let far_outside = Vec2::new(560., 360.);
        nested_scene.update(size, pointer(far_outside, false, false));
        {
            let view = nested_scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
            let drag = view.interaction.reorder_drag().expect("拖出容器外仍保持拖拽态");
            assert!(drag.active);
            assert!(!drag.can_drop);
            assert!(drag.indicator_line.is_none());

            let mut font = eui::FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            view.render(&mut renderer);
            let mesh = renderer.into_mesh();
            let dashed_color = nested_scene.theme().palette.accent.with_alpha(195);
            assert!(
                mesh.vertices.iter().any(|v| v.color == dashed_color),
                "不可落入时应在原位置渲染虚线占位框"
            );
        }
        // 移入有效新位置时：虚线框消失，转为高亮插入指示线
        nested_scene.update(size, pointer(Vec2::new(nc0.x, nc2.y + 20.), false, false));
        {
            let view = nested_scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
            let drag = view.interaction.reorder_drag().unwrap();
            assert!(drag.can_drop);
            assert!(drag.indicator_line.is_some());

            let mut font = eui::FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            view.render(&mut renderer);
            let mesh = renderer.into_mesh();
            let dashed_color = nested_scene.theme().palette.accent.with_alpha(195);
            assert!(
                !mesh.vertices.iter().any(|v| v.color == dashed_color),
                "可落入新位置时原位虚线占位框应消失"
            );
        }
        // 再次移出容器外并松开鼠标 -> 不提交 Reorder
        nested_scene.update(size, pointer(far_outside, false, false));
        nested_scene.update(size, pointer(far_outside, false, true));
        assert!(nested_views.drain_actions().is_empty());
    }

    // 4. 拖动过程中按 Escape 取消不产出 Reorder
    scene.update(size, pointer(c2, true, false));
    views.drain_actions();
    scene.update(size, pointer(c0 - Vec2::new(0., 16.), false, false));
    assert!(views.has_unconfirmed_canvas_draft(&scene));
    scene.update(
        size,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(!views.has_unconfirmed_canvas_draft(&scene));
    scene.update(size, pointer(c0 - Vec2::new(0., 16.), false, true));
    assert!(views.drain_actions().is_empty());

    // 4. 双击 VBox 内 Button 仍可进入内联文本编辑
    scene.update(size, pointer(c0, true, false));
    scene.update(size, pointer(c0, false, true));
    scene.update(size, pointer(c0, true, false));
    scene.update(size, pointer(c0, false, true));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.inline_text_edit()
            .is_some_and(|edit| edit.node == children[0])
    );
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Escape,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );

    // 5. 拖动右侧缩放手柄仍走 SetSlot 缩放，不触发排序
    views.set_selection(Some(children[0]));
    scene.update(size, UiInput::default());
    views.drain_actions();
    let right_handle = ResizeHandle::Right.anchor_point(b0);
    scene.update(size, pointer(right_handle, true, false));
    views.drain_actions();
    scene.update(size, pointer(right_handle + Vec2::new(30., 0.), false, false));
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        assert!(view.interaction.drag().is_some_and(|d| d.resize));
        assert!(view.interaction.reorder_drag().is_none());
    }
    scene.update(size, pointer(right_handle + Vec2::new(30., 0.), false, true));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetSlot { node, .. }] if *node == children[0]
    ));

    // 6. 单子节点的 VBox 不进入拖动排序
    let (single_views, mut single_scene, _single_container, single_children) =
        linear_reorder_fixture("VBox", 1);
    let sb0 = {
        let s = single_views.state.borrow();
        let b = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&single_children[0]]
            .actual_bounds;
        s.canvas.pan + (b.min + b.max) * 0.5
    };
    single_scene.update(size, pointer(sb0, true, false));
    single_views.drain_actions();
    single_scene.update(size, pointer(sb0 + Vec2::new(0., 30.), false, false));
    assert!(
        single_scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.reorder_drag()
            .is_none()
    );
    single_scene.update(size, pointer(sb0 + Vec2::new(0., 30.), false, true));
    assert!(single_views.drain_actions().is_empty());
}


