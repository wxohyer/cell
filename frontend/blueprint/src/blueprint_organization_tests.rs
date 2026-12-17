use super::*;
use blueprint_editor::{BlueprintConnection, NodeTemplate};
use cell_id::IdGeneratorExt;

fn context() -> BlueprintEditContext {
    BlueprintEditContext {
        project: cell_id::SystemIdGenerator.generate(),
        asset: cell_id::SystemIdGenerator.generate(),
        graph: crate::test_support::current_graph(&BlueprintEditor::new()),
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    }
}
fn fixture() -> (BlueprintViews, eui::UiScene, Vec<NodeId>) {
    let mut document = BlueprintEditor::new();
    let a = document.add_node(NodeTemplate::Float, Vec2::new(40., 80.));
    let b = document.add_node(NodeTemplate::Add, Vec2::new(420., 240.));
    let c = document.add_node(NodeTemplate::Float, Vec2::new(820., 480.));
    document.connect(a, 0, b, 0).unwrap();
    let views = BlueprintViews::new();
    views.sync(
        Some(Arc::new(document)),
        Some(a),
        "organization test".into(),
    );
    views.set_edit_context(Some(context()), false, false);
    views.set_selections(&[a, b, c], Some(a));
    let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
    scene.update(Vec2::new(1000., 700.), Default::default());
    let view = scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<View>()
        .unwrap();
    view.sync_organization_controls();
    view.publish_geometry();
    view.publish_organization_controls();
    scene.render(Vec2::new(1000., 700.));
    (views, scene, vec![a, b, c])
}
fn pointer(
    scene: &mut eui::UiScene,
    position: Vec2,
    button: eui::PointerButton,
    kind: eui::PointerEventKind,
) -> eui::UiFrame {
    let frame = scene.update(
        Vec2::new(1000., 700.),
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position,
                pressed: kind != eui::PointerEventKind::Up,
                released: kind == eui::PointerEventKind::Up,
            }),
            pointer_pressed: kind == eui::PointerEventKind::Down
                && button == eui::PointerButton::Primary,
            secondary_pointer_pressed: kind == eui::PointerEventKind::Down
                && button == eui::PointerButton::Secondary,
            secondary_pointer_released: kind == eui::PointerEventKind::Up
                && button == eui::PointerButton::Secondary,
            ..Default::default()
        },
    );
    scene.render(Vec2::new(1000., 700.));
    frame
}
fn control_bounds(widget: &dyn Widget, id: WidgetId) -> Option<Rect> {
    if widget.id() == id {
        return Some(widget.bounds());
    }
    let mut found = None;
    widget.visit_children(&mut |child| {
        if found.is_none() {
            found = control_bounds(child, id);
        }
    });
    found
}
fn activate(scene: &mut eui::UiScene, views: &BlueprintViews, key: &str) {
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    let id = view.org.organization_controls.template.id(key).unwrap();
    let bounds = control_bounds(&*view.org.organization_controls.root, id).unwrap();
    let point = (bounds.min + bounds.max) * 0.5;
    pointer(
        scene,
        point,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Down,
    );
    let frame = pointer(
        scene,
        point,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Up,
    );
    assert!(
        frame
            .actions
            .iter()
            .any(|action| action.source == id && action.kind == UiActionKind::Activated),
        "actual retained button must be reachable"
    );
    for action in &frame.actions {
        views.handle_action(action);
    }
}

#[test]
fn layout_controls_are_only_present_for_a_preview_and_queue_one_organization() {
    let (views, mut scene, nodes) = fixture();
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    assert!(!view.org.organization_controls.visible);
    assert!(views.state.borrow().org.organization_controls.is_none());
    let before = views
        .state
        .borrow()
        .author.document
        .as_ref()
        .unwrap()
        .to_graph_data()
        .unwrap();
    let context = views.state.borrow().author.context.unwrap();
    {
        let mut state = views.state.borrow_mut();
        state.availability = Some(crate::blueprint_availability::BlueprintAvailability {
            context: Some(context),
            ..Default::default()
        });
        assert!(state.operation_reason("blueprint.organize").is_some());
        assert!(state.apply_organization_intent(
            context,
            OrganizationIntent::Preview(OrganizationOperation::AutoArrange {
                nodes: nodes.clone(),
                axis: OrganizationAxis::Horizontal,
                spacing: [100., 60.],
            }),
        ));
    }
    views.invalidate_changed_views(&mut scene);
    scene.update(Vec2::new(1000., 700.), Default::default());
    scene.render(Vec2::new(1000., 700.));
    activate(&mut scene, &views, "org-layout-cancel");
    assert!(views.take_edit_actions().is_empty());
    assert!(views.state.borrow().org.organization_layout.is_none());

    views.state.borrow_mut().availability = None;
    assert!(views.preview_auto_arrange(context, nodes.clone(), OrganizationAxis::Horizontal));
    views.invalidate_changed_views(&mut scene);
    scene.update(Vec2::new(1000., 700.), Default::default());
    scene.render(Vec2::new(1000., 700.));
    activate(&mut scene, &views, "org-layout-confirm");
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0].kind,
        BlueprintEditKind::Organize {
            operation: OrganizationOperation::AutoArrange {
                nodes,
                axis: OrganizationAxis::Horizontal,
                spacing: [100., 60.],
            }
        }
    );
    assert_eq!(
        views
            .state
            .borrow()
            .author.document
            .as_ref()
            .unwrap()
            .to_graph_data()
            .unwrap(),
        before
    );
}

#[test]
fn actual_secondary_menu_dispatches_frozen_selection_and_retires_on_revision() {
    let (views, mut scene, nodes) = fixture();
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    let document = views.state.borrow().author.document.clone().unwrap();
    let (origin, scale) = view.transform(&document);
    let rect = view.node_rect(document.node(nodes[1]).unwrap(), origin, scale);
    let target = (rect.min + rect.max) * 0.5;
    pointer(
        &mut scene,
        target,
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Down,
    );
    pointer(
        &mut scene,
        target,
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Up,
    );
    let lease = views
        .state
        .borrow()
        .org.organization_menu
        .clone()
        .expect("real secondary menu");
    // 菜单也包含本地预览项；选择实际语义编辑，不能假设它仍处于新增预览项之前的第零位。
    let (index, (item, _)) = lease
        .items
        .iter()
        .enumerate()
        .find(|(_, (_, intent))| {
            matches!(
                intent,
                OrganizationIntent::Edit(OrganizationOperation::Align {
                    alignment: Alignment::Left,
                    ..
                })
            )
        })
        .expect("reachable left-align command");
    let action = UiAction::new(lease.menu, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::StableId(*item)),
        },
    );
    views.handle_action(&action);
    assert_eq!(
        views.take_edit_actions()[0].kind,
        BlueprintEditKind::Organize {
            operation: OrganizationOperation::Align {
                nodes,
                alignment: Alignment::Left
            }
        }
    );
    let mut next = views.state.borrow().author.context.unwrap();
    next.document_revision += 1;
    views.set_edit_context(Some(next), false, false);
    views.handle_action(&action);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn node_context_menu_keeps_breakpoints_and_exposes_organization() {
    let (views, mut scene, nodes) = fixture();
    let context = views.state.borrow().author.context.unwrap();
    views.set_debug_context(Some(BlueprintDebugContext {
        project: context.project,
        asset: context.asset,
        definition: cell_id::SystemIdGenerator.generate(),
        graph: cell_id::SystemIdGenerator.generate(),
        source: None,
        session_generation: 1,
        config_generation: 1,
    }));
    let widget = scene.root().id();
    let (menu, breakpoint, organize) = scene
        .with_widget_mut(widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            assert!(view.open_event_once_menu(nodes[0], Vec2::new(400., 200.)));
            let items = view.inline_editor.event_once_menu.items();
            let breakpoint = items.iter().find(|item| item.label == "添加断点").unwrap();
            let organize = items
                .iter()
                .find(|item| item.label == "图组织")
                .unwrap()
                .children
                .iter()
                .find(|item| item.label == "左对齐")
                .unwrap();
            assert!(organize.enabled);
            (view.inline_editor.event_once_menu.id(), breakpoint.id, organize.id)
        })
        .unwrap();
    let select = |menu, item| {
        let action = UiAction::new(menu, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::StableId(item)),
            },
        );
        views.handle_action(&action)
    };
    assert!(select(menu, organize));
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0].kind,
        BlueprintEditKind::Organize {
            operation: OrganizationOperation::Align {
                nodes: nodes.clone(),
                alignment: Alignment::Left,
            },
        }
    );
    assert!(
        !select(menu, breakpoint),
        "closed menu actions must be retired"
    );
    assert!(views.take_debug_request().is_none());

    let (menu, breakpoint) = scene
        .with_widget_mut(widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            assert!(view.open_event_once_menu(nodes[0], Vec2::new(400., 200.)));
            (
                view.inline_editor.event_once_menu.id(),
                view.inline_editor.event_once_menu.items()[0].id,
            )
        })
        .unwrap();
    assert!(select(menu, breakpoint));
    assert_eq!(views.take_debug_request().unwrap().node, nodes[0]);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn wire_double_click_queues_a_real_connection_route_without_a_logic_node() {
    let (views, mut scene, _) = fixture();
    let document = views.state.borrow().author.document.clone().unwrap();
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    let (origin, scale) = view.transform(&document);
    let edge = &document.connections[0];
    let start = view.pin_position(
        document.node(edge.from_node).unwrap(),
        edge.from_pin,
        origin,
        scale,
    );
    let end = view.pin_position(
        document.node(edge.to_node).unwrap(),
        edge.to_pin,
        origin,
        scale,
    );
    let points = BlueprintPaint::wire_points(start, end);
    let point = points[points.len() / 2];
    pointer(
        &mut scene,
        point,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Down,
    );
    pointer(
        &mut scene,
        point,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Up,
    );
    scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<View>()
        .unwrap()
        .org.last_organization_click = Some((
        OrganizationHit::Wire(edge.to_node, edge.to_pin),
        Instant::now(),
        point,
    ));
    pointer(
        &mut scene,
        point,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Down,
    );
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    let BlueprintEditKind::Organize {
        operation: OrganizationOperation::PutRoute { route },
    } = &edits[0].kind
    else {
        panic!("typed route required")
    };
    assert_eq!(
        route.connection,
        projection::connection_data(&document, edge).unwrap()
    );
    assert_eq!(route.points.len(), 1);
    assert_eq!(
        views.state.borrow().author.document.as_ref().unwrap().nodes.len(),
        3
    );
}

#[test]
fn wire_double_click_near_either_pin_deletes_wire_with_retract_animation() {
    for near_start in [true, false] {
        let (views, mut scene, _) = fixture();
        let document = views.state.borrow().author.document.clone().unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let (origin, scale) = view.transform(&document);
        let edge = document.connections[0];
        let start = view.pin_position(
            document.node(edge.from_node).unwrap(),
            edge.from_pin,
            origin,
            scale,
        );
        let end = view.pin_position(
            document.node(edge.to_node).unwrap(),
            edge.to_pin,
            origin,
            scale,
        );
        let points = BlueprintPaint::wire_points_at_scale(start, end, scale);
        // 选取落在原 3 半径（22 * scale）之外、但在 3 个引脚直径（5.5 + 3 * 11 = 38.5 * scale）之内的连线点。
        let anchor = if near_start { start } else { end };
        let point = points
            .iter()
            .copied()
            .find(|p| {
                let d = p.distance(anchor);
                d > 4.0 * 5.5 * scale + 1.0 && d <= 7.0 * 5.5 * scale - 0.5
            })
            .expect("wire should pass through the 3-diameter delete zone outside 3-radius");
        assert!(view.hit_pin(&document, point, origin, scale).is_none());
        assert_eq!(
            view.hit_wire(&document, point, origin, scale),
            Some((edge.to_node, edge.to_pin))
        );

        pointer(
            &mut scene,
            point,
            eui::PointerButton::Primary,
            eui::PointerEventKind::Down,
        );
        pointer(
            &mut scene,
            point,
            eui::PointerButton::Primary,
            eui::PointerEventKind::Up,
        );
        pointer(
            &mut scene,
            point,
            eui::PointerButton::Primary,
            eui::PointerEventKind::Down,
        );

        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1);
        let expected_pin = document.node(edge.to_node).unwrap().pin_id(edge.to_pin).unwrap();
        assert_eq!(
            edits[0].kind,
            BlueprintEditKind::Disconnect {
                node: edge.to_node,
                pin: expected_pin,
            }
        );

        let view = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap();
        assert_eq!(view.interaction.retracting_wires.len(), 1);
        assert_eq!(view.interaction.retracting_wires[0].retract_from_start, near_start);
        assert!(view.widget_policy().needs_frame);

        let motion = eui::MotionTheme::default();
        view.update_frame(0.25, motion);
        assert_eq!(view.interaction.retracting_wires.len(), 1);
        assert!((view.interaction.retracting_wires[0].opacity() - 1.0).abs() < 0.001);
        let mid_paths = view.interaction.retracting_wires[0].retracted_paths();
        assert_eq!(mid_paths.len(), 1);
        let remaining = &mid_paths[0];
        if near_start {
            // 从起点向终点收回：剩余折线头部应已离开 start，尾部仍锚定在 end。
            assert!(remaining.first().unwrap().distance(start) > 20.0);
            assert!(remaining.last().unwrap().distance(end) < 0.5);
        } else {
            // 从终点向起点收回：剩余折线头部仍锚定在 start，尾部应已离开 end。
            assert!(remaining.first().unwrap().distance(start) < 0.5);
            assert!(remaining.last().unwrap().distance(end) > 20.0);
        }

        // 进入后 0.2s 淡出阶段（elapsed = 0.4s 时淡出约一半）。
        view.update_frame(0.15, motion);
        assert_eq!(view.interaction.retracting_wires.len(), 1);
        let fade_opacity = view.interaction.retracting_wires[0].opacity();
        assert!(fade_opacity > 0.4 && fade_opacity < 0.6);

        // 满 0.5s 后动画自动清理消失。
        view.update_frame(0.12, motion);
        assert!(view.interaction.retracting_wires.is_empty());
    }
}

#[test]
fn wire_double_click_inside_pin_hit_radius_still_deletes_wire() {
    for near_start in [true, false] {
        let (views, mut scene, _) = fixture();
        let document = views.state.borrow().author.document.clone().unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let (origin, scale) = view.transform(&document);
        let edge = document.connections[0];
        let start = view.pin_position(
            document.node(edge.from_node).unwrap(),
            edge.from_pin,
            origin,
            scale,
        );
        let end = view.pin_position(
            document.node(edge.to_node).unwrap(),
            edge.to_pin,
            origin,
            scale,
        );
        let points = BlueprintPaint::wire_points_at_scale(start, end, scale);
        // 选取紧邻引脚、落入固定 12px Pin 命中区内且仍在连线上的点，验证双击可直接断开连线。
        let anchor = if near_start { start } else { end };
        let point = points
            .iter()
            .copied()
            .find(|p| {
                let d = p.distance(anchor);
                d > 5.5 * scale && d < 11.5
            })
            .expect("wire should pass through the inner pin hit radius outside the node rect");
        assert!(view.hit_pin(&document, point, origin, scale).is_some());
        assert_eq!(
            view.hit_wire(&document, point, origin, scale),
            Some((edge.to_node, edge.to_pin))
        );

        pointer(
            &mut scene,
            point,
            eui::PointerButton::Primary,
            eui::PointerEventKind::Down,
        );
        pointer(
            &mut scene,
            point,
            eui::PointerButton::Primary,
            eui::PointerEventKind::Up,
        );
        // 首次单击不应误断开连线。
        assert!(views.take_edit_actions().is_empty());
        pointer(
            &mut scene,
            point,
            eui::PointerButton::Primary,
            eui::PointerEventKind::Down,
        );

        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1);
        let expected_pin = document.node(edge.to_node).unwrap().pin_id(edge.to_pin).unwrap();
        assert_eq!(
            edits[0].kind,
            BlueprintEditKind::Disconnect {
                node: edge.to_node,
                pin: expected_pin,
            }
        );
    }
}

#[test]
fn collapsed_view_hides_real_nodes_and_enter_leave_changes_only_view_state() {
    let (views, mut scene, nodes) = fixture();
    let mut document = (**views.state.borrow().author.document.as_ref().unwrap()).clone();
    let id = new_presentation_id();
    blueprint_editor::organization::apply_organization(
        &mut document,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id,
                title: "calculation".into(),
                members: nodes[..2].to_vec(),
                parent: None,
                position: [40., 80.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    let context = views.state.borrow().author.context.unwrap();
    let document = Arc::new(document);
    views.sync_author_snapshot(document.clone(), context, None, "test".into());
    assert!(!projection::node_visible(&document, None, nodes[0]));
    assert!(projection::node_visible(&document, None, nodes[2]));
    assert!(views.enter_organization_group(context, id));
    assert_eq!(
        views.organization_breadcrumbs(),
        vec![(id, "calculation".into())]
    );
    assert!(projection::node_visible(&document, Some(id), nodes[0]));
    views.invalidate_changed_views(&mut scene);
    scene.update(Vec2::new(1000., 700.), Default::default());
    scene.render(Vec2::new(1000., 700.));
    activate(&mut scene, &views, "org-back");
    assert!(views.organization_scope().is_none());
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(document.nodes.len(), 3);
    assert_eq!(document.connections.len(), 1);
}

#[test]
fn frozen_canvas_returns_from_nested_breakpoint_groups_without_an_author_edit() {
    let (author, _, nodes) = fixture();
    let mut document = (**author.state.borrow().author.document.as_ref().unwrap()).clone();
    let outer = new_presentation_id();
    let inner = new_presentation_id();
    for (id, parent, members) in [
        (outer, None, nodes.clone()),
        (inner, Some(outer), nodes[..2].to_vec()),
    ] {
        blueprint_editor::organization::apply_organization(
            &mut document,
            &OrganizationOperation::Collapse {
                group: CollapsedGroup {
                    id,
                    title: "group".into(),
                    members,
                    parent,
                    position: [40., 80.],
                    size: [240., 110.],
                },
            },
        )
        .unwrap();
    }
    let document = Arc::new(document);
    let views = BlueprintViews::new();
    views.sync(Some(document.clone()), None, String::new());
    views.set_edit_context(None, true, false);
    let size = Vec2::new(1000., 700.);
    let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
    scene.update(size, Default::default());
    assert!(views.focus_node(&mut scene, nodes[0]));
    scene.update(size, Default::default());
    scene.render(size);
    assert_eq!(views.organization_scope(), Some(inner));
    assert!(views.canvas_geometry().is_none());
    let old_back = views.state.borrow().org.organization_controls.as_ref().unwrap().ids["org-back"];
    activate(&mut scene, &views, "org-back");
    assert_eq!(views.organization_scope(), Some(outer));

    views.invalidate_changed_views(&mut scene);
    scene.update(size, Default::default());
    scene.render(size);
    assert!(!views.handle_action(&UiAction::new(old_back, UiActionKind::Activated)));
    activate(&mut scene, &views, "org-back");
    assert_eq!(views.organization_scope(), None);
    assert!(views.take_edit_actions().is_empty());
    assert!(Arc::ptr_eq(views.state.borrow().author.document.as_ref().unwrap(), &document));
}

#[test]
fn route_paint_hit_cache_and_named_tunnel_use_the_same_visible_paths() {
    let (views, _, _) = fixture();
    let mut document = (**views.state.borrow().author.document.as_ref().unwrap()).clone();
    let edge: BlueprintConnection = document.connections[0];
    let route = WireRoute {
        id: new_presentation_id(),
        connection: projection::connection_data(&document, &edge).unwrap(),
        points: vec![[370., 550.]],
        name: None,
    };
    document.presentation.routes.insert(route.id, route.clone());
    let document = Arc::new(document);
    let mut cache = wire_hit_cache::WireHitCache::default();
    assert!(cache.prepare_scope(&document, 1., None, None));
    let from = document.node(edge.from_node).unwrap();
    let to = document.node(edge.to_node).unwrap();
    let start =
        BlueprintPaint::pin_screen_position(from, from.position, edge.from_pin, Vec2::ZERO, 1.)
            .unwrap();
    let end =
        BlueprintPaint::pin_screen_position(to, to.position, edge.to_pin, Vec2::ZERO, 1.).unwrap();
    let point = Vec2::new(370., 550.);
    assert_eq!(cache.hit(point, None), Some(edge));
    let mut named = route;
    named.name = Some("signal".into());
    let paths = projection::wire_paths(start, end, Some(&named), Vec2::ZERO, 1.);
    assert_eq!(paths.len(), 2);
    let hidden = (start + end) * 0.5;
    assert!(
        paths
            .iter()
            .flat_map(|p| p.windows(2))
            .all(|segment| projection::distance_to_segment(hidden, segment[0], segment[1]) > 6.)
    );
}

#[test]
fn extraction_menu_queues_the_shared_graph_scoped_contract() {
    let (views, mut scene, nodes) = fixture();
    let view = scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<View>()
        .unwrap();
    assert!(view.open_organization_menu(Vec2::new(650., 500.)));
    let lease = views.state.borrow().org.organization_menu.clone().unwrap();
    let (index, (item, _)) = lease
        .items
        .iter()
        .enumerate()
        .find(|(_, (_, intent))| {
            matches!(
                intent,
                OrganizationIntent::Extract {
                    task: false,
                    pure: false,
                    ..
                }
            )
        })
        .unwrap();
    let action = UiAction::new(lease.menu, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::StableId(*item)),
        },
    );
    views.handle_action(&action);
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert!(
        matches!(&edits[0].kind, BlueprintEditKind::ExtractFunction { nodes: selected, name: None, task: false, pure: false } if selected == &nodes)
    );
}

#[test]
fn named_route_double_click_adds_a_point_without_unnaming_or_reidentifying() {
    let (views, mut scene, _) = fixture();
    let mut document = (**views.state.borrow().author.document.as_ref().unwrap()).clone();
    let edge = document.connections[0];
    let route = WireRoute {
        id: new_presentation_id(),
        connection: projection::connection_data(&document, &edge).unwrap(),
        points: vec![],
        name: Some("StablePair".into()),
    };
    document.presentation.routes.insert(route.id, route.clone());
    let context = views.state.borrow().author.context.unwrap();
    let document = Arc::new(document);
    views.sync_author_snapshot(document.clone(), context, None, "named source".into());
    scene.update(Vec2::new(1000., 700.), Default::default());
    scene.render(Vec2::new(1000., 700.));
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    let (origin, scale) = view.transform(&document);
    let from = document.node(edge.from_node).unwrap();
    let start = view.pin_position(from, edge.from_pin, origin, scale);
    let point = start + Vec2::new(48. * scale, 0.);
    scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<View>()
        .unwrap()
        .org.last_organization_click = Some((
        OrganizationHit::Wire(edge.to_node, edge.to_pin),
        Instant::now(),
        point,
    ));
    pointer(
        &mut scene,
        point,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Down,
    );
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    let BlueprintEditKind::Organize {
        operation: OrganizationOperation::PutRoute { route: updated },
    } = &edits[0].kind
    else {
        panic!("route command required")
    };
    assert_eq!(updated.id, route.id);
    assert_eq!(updated.name, route.name);
    assert_eq!(updated.connection, route.connection);
    assert_eq!(updated.points.len(), 1);
    assert_eq!(
        projection::wire_paths(
            start,
            start + Vec2::new(400., 150.),
            Some(updated),
            origin,
            scale
        )
        .len(),
        2
    );
    assert_eq!(document.presentation.routes[&route.id], route);
    assert_eq!(
        views.state.borrow().author.document.as_ref().unwrap().connections,
        document.connections
    );
}

#[test]
fn selected_group_context_menu_extracts_members_and_old_group_scope_menu_is_rejected() {
    let (views, mut scene, nodes) = fixture();
    let mut document = (**views.state.borrow().author.document.as_ref().unwrap()).clone();
    let id = new_presentation_id();
    blueprint_editor::organization::apply_organization(
        &mut document,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id,
                title: "group".into(),
                members: nodes[..2].to_vec(),
                parent: None,
                position: [40., 80.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    let context = views.state.borrow().author.context.unwrap();
    views.sync_author_snapshot(Arc::new(document), context, None, "group source".into());
    views.state.borrow_mut().selection.selected_nodes.clear();
    views.state.borrow_mut().org.selected_presentation = Some(id);
    views.invalidate_changed_views(&mut scene);
    scene.update(Vec2::new(1000., 700.), Default::default());
    scene.render(Vec2::new(1000., 700.));
    {
        let view = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap();
        view.publish_geometry();
        view.publish_organization_controls();
    }
    assert!(
        scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap()
            .open_organization_menu(Vec2::new(650., 500.))
    );
    let lease = views.state.borrow().org.organization_menu.clone().unwrap();
    let (index, (item, intent)) = lease
        .items
        .iter()
        .enumerate()
        .find(|(_, (_, intent))| matches!(intent, OrganizationIntent::Extract { pure: true, .. }))
        .unwrap();
    assert!(
        matches!(intent, OrganizationIntent::Extract { nodes: selected, .. } if selected == &nodes[..2])
    );
    let action = UiAction::new(lease.menu, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::StableId(*item)),
        },
    );
    views.handle_action(&action);
    assert!(
        matches!(&views.take_edit_actions()[0].kind, BlueprintEditKind::ExtractFunction { nodes: selected, pure: true, .. } if selected == &nodes[..2])
    );
    assert!(
        scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap()
            .open_organization_menu(Vec2::new(650., 500.))
    );
    let lease = views.state.borrow().org.organization_menu.clone().unwrap();
    let (index, (item, _)) = lease
        .items
        .iter()
        .enumerate()
        .find(|(_, (_, intent))| matches!(intent, OrganizationIntent::Extract { .. }))
        .unwrap();
    let stale = UiAction::new(lease.menu, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::StableId(*item)),
        },
    );
    assert!(views.enter_organization_group(context, id));
    views.handle_action(&stale);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn readonly_busy_and_stale_context_cannot_queue_author_organization() {
    let (views, _, nodes) = fixture();
    let context = views.state.borrow().author.context.unwrap();
    let operation = OrganizationOperation::Align {
        nodes,
        alignment: Alignment::Left,
    };
    views.set_edit_context(Some(context), true, false);
    assert!(!views.submit_organization(context, operation.clone()));
    views.set_edit_context(Some(context), false, true);
    assert!(!views.submit_organization(context, operation.clone()));
    let mut next = context;
    next.document_revision += 1;
    views.set_edit_context(Some(next), false, false);
    assert!(!views.submit_organization(context, operation));
    assert!(views.take_edit_actions().is_empty());
}

fn emphasis_points(view: &View, document: &BlueprintEditor, origin: Vec2, scale: f32) -> Vec<Vec2> {
    let mut font = eui::FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    view.draw_organized_wire_emphasis(&mut renderer, document, &view.state.borrow(), origin, scale);
    renderer
        .into_mesh()
        .vertices
        .iter()
        .filter(|v| v.color.a() > 0)
        .map(|v| v.pos)
        .collect()
}

#[test]
fn flow_merge_hover_follows_exact_branch_and_selection_shows_the_whole_input() {
    let mut graph = BlueprintEditor::new();
    let branch = graph.add_node(NodeTemplate::Branch, Vec2::new(40., 80.));
    let print = graph.add_node(NodeTemplate::PrintString, Vec2::new(720., 160.));
    for (index, pin) in NodeTemplate::Branch.pins().iter().enumerate() {
        if pin.direction == PinDirection::Output && pin.data_type == blueprint_editor::PinType::Flow
        {
            graph.connect(branch, index, print, 0).unwrap();
        }
    }
    assert_eq!(graph.connections.len(), 2);
    let document = Arc::new(graph);
    let views = BlueprintViews::new();
    views.sync(Some(document.clone()), None, String::new());
    views.set_edit_context(Some(context()), false, false);
    let mut view = View::new(Kind::Canvas, views.state.clone());
    view.layout(Vec2::ZERO, Vec2::new(1100., 600.));
    let target = document.node(print).unwrap();
    let end = view.pin_position(target, 0, Vec2::ZERO, 1.);
    let points = [0, 1].map(|i| {
        let edge = document.connections[i];
        let start = view.pin_position(
            document.node(branch).unwrap(),
            edge.from_pin,
            Vec2::ZERO,
            1.,
        );
        let path = BlueprintPaint::wire_points(start, end);
        path[path.len() / 4]
    });
    let highlighted = |view: &View| {
        let mesh = emphasis_points(view, &document, Vec2::ZERO, 1.);
        points.map(|p| mesh.iter().any(|v| v.distance(p) < 5.))
    };
    for i in [0, 1] {
        assert!(view.update_hover(&document, points[i], Vec2::ZERO, 1.));
        assert_eq!(view.hover.hovered_wire, Some(document.connections[i]));
        assert_eq!(highlighted(&view), [i == 0, i == 1]);
        assert_eq!(
            view.hit_wire(&document, points[i], Vec2::ZERO, 1.),
            Some((print, 0))
        );
    }
    assert_eq!(view.render_caches.wire_hit_cache.borrow().queries, 2);
    let pin = target.pin_id(0).unwrap();
    views.state.borrow_mut().selection.selected_wire = Some((print, pin));
    assert_eq!(highlighted(&view), [true, true]);
    assert!(matches!(views.selected_wire_delete_action().unwrap().kind,
        BlueprintEditKind::Disconnect { node, pin: id } if node == print && id == pin));
    view.clear_hover();
    views.state.borrow_mut().selection.selected_wire = None;
    assert_eq!(highlighted(&view), [false, false]);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn group_socket_highlight_follows_the_preview_and_returns_on_cancel() {
    let (document, id, _, inside) = interface_fixture();
    let document = Arc::new(document);
    let views = BlueprintViews::new();
    views.sync(Some(document.clone()), None, String::new());
    let context = context();
    views.set_edit_context(Some(context), false, false);
    let mut view = View::new(Kind::Canvas, views.state.clone());
    view.layout(Vec2::ZERO, Vec2::new(1100., 600.));
    view.hover.hovered_wire = Some(document.connections[0]);
    let origin = Vec2::new(460., 0.);
    let old = projection::projected_pin(&document, None, inside, 0, origin, 1.).unwrap();
    let mut group = document.presentation.groups[&id].clone();
    group.position[1] += 110.;
    let moved = old + Vec2::new(0., 110.);
    let highlighted = || {
        let mesh = emphasis_points(&view, &document, origin, 1.);
        [old, moved].map(|p| mesh.iter().any(|v| v.distance(p) < 5.))
    };
    assert!(
        views
            .state
            .borrow_mut()
            .preview_organization(context, OrganizationOperation::Collapse { group },)
    );
    assert_eq!(highlighted(), [false, true]);
    views.state.borrow_mut().cancel_layout_preview();
    assert_eq!(highlighted(), [true, false]);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn reroute_return_lane_follows_stacked_nodes_and_keeps_the_authored_order() {
    let (views, _, ids) = fixture();
    let mut doc = (**views.state.borrow().author.document.as_ref().unwrap()).clone();
    let edge = doc.connections[0];
    doc.node_mut(ids[1]).unwrap().position = Vec2::new(40., 300.);
    let points = projection::return_lane(&doc, &edge).unwrap();
    let route = WireRoute {
        id: new_presentation_id(),
        connection: projection::connection_data(&doc, &edge).unwrap(),
        points,
        name: None,
    };
    let pin = |node, index| {
        let node = doc.node(node).unwrap();
        BlueprintPaint::pin_screen_position(node, node.position, index, Vec2::ZERO, 1.).unwrap()
    };
    let a = pin(edge.from_node, edge.from_pin);
    let b = pin(edge.to_node, edge.to_pin);
    let [right, down, left, up] = route.points.as_slice() else {
        panic!("four bends")
    };
    assert!(right[0] > a.x && up[0] < b.x);
    assert_eq!(right[0], down[0]);
    assert_eq!(left[0], up[0]);
    assert_eq!(left[1], down[1]);
    let middle = (Vec2::from(*down) + Vec2::from(*left)) * 0.5;
    let inserted = projection::insert_route_point(&route, a, b, middle);
    assert_eq!(inserted[2], [middle.x, middle.y]);
    for zoom in [0.1, 0.25, 0.5, 1., 2., 8.] {
        let origin = Vec2::new(200., 50.);
        let path = projection::route_points(
            origin + a * zoom,
            origin + b * zoom,
            Some(&route),
            origin,
            zoom,
        );
        assert!(path.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
        for (i, p) in route.points.iter().enumerate() {
            let point = origin + Vec2::from(*p) * zoom;
            assert_eq!(path.iter().filter(|v| **v == point).count(), 1);
            assert_eq!(
                projection::nearest_route_point(&route, point, origin, zoom),
                Some(i)
            );
        }
    }
}

#[test]
fn reroute_context_removes_just_one_point_and_preserves_the_edge() {
    let (views, mut scene, _) = fixture();
    let mut doc = (**views.state.borrow().author.document.as_ref().unwrap()).clone();
    let edge = doc.connections[0];
    let route = WireRoute {
        id: new_presentation_id(),
        connection: projection::connection_data(&doc, &edge).unwrap(),
        points: vec![[370., 480.], [370., 550.]],
        name: None,
    };
    doc.presentation.routes.insert(route.id, route.clone());
    let context = views.state.borrow().author.context.unwrap();
    views.sync_author_snapshot(Arc::new(doc), context, None, "test".into());
    scene.update(Vec2::new(1000., 700.), Default::default());
    let view = scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<View>()
        .unwrap();
    view.publish_geometry();
    let geometry = views.canvas_geometry().unwrap();
    let point = geometry.origin + Vec2::from(route.points[1]) * geometry.scale;
    assert!(view.open_organization_menu(point));
    let state = views.state.borrow();
    let items = &state.org.organization_menu.as_ref().unwrap().items;
    let (id, _) = items.iter().find(|(_, action)| matches!(action,
        OrganizationIntent::Edit(OrganizationOperation::PutRoute { route: edited })
          if edited.id == route.id && edited.connection == route.connection && edited.points == route.points[..1]
    )).expect("only the pointed bend should be removed");
    assert!(
        view.org
            .organization_menu
            .items()
            .iter()
            .any(|item| item.id == *id && item.label == "移除此转接点")
    );
    assert!(state.edits.is_empty());
}

#[test]
fn route_handle_drag_is_draft_cancel_is_empty_and_release_queues_one_operation() {
    let (views, mut scene, _) = fixture();
    let mut document = (**views.state.borrow().author.document.as_ref().unwrap()).clone();
    let edge = document.connections[0];
    let route = WireRoute {
        id: new_presentation_id(),
        connection: projection::connection_data(&document, &edge).unwrap(),
        points: vec![[370., 550.]],
        name: None,
    };
    document.presentation.routes.insert(route.id, route.clone());
    let context = views.state.borrow().author.context.unwrap();
    views.sync_author_snapshot(Arc::new(document), context, None, "test".into());
    scene.update(Vec2::new(1000., 700.), Default::default());
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    view.publish_geometry();
    let geometry = views.canvas_geometry().unwrap();
    let point = geometry.origin + Vec2::new(370., 550.) * geometry.scale;
    pointer(
        &mut scene,
        point,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Down,
    );
    pointer(
        &mut scene,
        point + Vec2::new(35., 20.),
        eui::PointerButton::Primary,
        eui::PointerEventKind::Move,
    );
    assert!(views.has_unconfirmed_draft(&scene));
    assert!(views.take_edit_actions().is_empty());
    {
        let view = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap();
        view.hover.hovered_wire = Some(edge);
        let document = views.state.borrow().author.document.clone().unwrap();
        let points = emphasis_points(view, &document, geometry.origin, geometry.scale);
        assert!(
            points
                .iter()
                .any(|p| p.distance(point + Vec2::new(35., 20.)) < 5.)
        );
    }
    assert_eq!(
        views
            .state
            .borrow()
            .author.document
            .as_ref()
            .unwrap()
            .presentation
            .routes[&route.id],
        route
    );
    views.cancel_input_drafts(&mut scene);
    assert!(!views.has_unconfirmed_draft(&scene));
    assert!(views.take_edit_actions().is_empty());
    pointer(
        &mut scene,
        point,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Down,
    );
    pointer(
        &mut scene,
        point + Vec2::new(35., 20.),
        eui::PointerButton::Primary,
        eui::PointerEventKind::Move,
    );
    // The last sample differs from Move. Do not hide a one-frame jump by
    // settling the author task before checking the actual rendered vertices.
    let released = point + Vec2::new(64., 38.);
    pointer(
        &mut scene,
        released,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Up,
    );
    let assert_pose = |scene: &eui::UiScene, expected: Vec2, stale: Vec2| {
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let document = views.state.borrow().author.document.clone().unwrap();
        let points = emphasis_points(view, &document, geometry.origin, geometry.scale);
        assert!(points.iter().any(|p| p.distance(expected) < 5.));
        assert!(!points.iter().any(|p| p.distance(stale) < 5.));
        assert_eq!(
            view.hit_wire_edge(&document, expected, geometry.origin, geometry.scale),
            Some(edge)
        );
        assert_eq!(
            view.hit_wire_edge(&document, stale, geometry.origin, geometry.scale),
            None
        );
    };
    assert_pose(&scene, released, point);
    assert!(!views.has_unconfirmed_draft(&scene));
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    let BlueprintEditKind::Organize {
        operation: OrganizationOperation::PutRoute { route: changed },
    } = &edits[0].kind
    else {
        panic!("expected exactly one PutRoute");
    };
    assert_eq!(changed.id, route.id);
    assert!(
        (geometry.origin + Vec2::from(changed.points[0]) * geometry.scale).distance(released)
            < 0.01
    );
    views.move_submission_result(&edits[0], true);
    views.set_edit_context(Some(context), false, true);
    let source = views.state.borrow().author.document.clone().unwrap();
    for _ in 0..2 {
        views.sync_author_snapshot(source.clone(), context, None, "busy".into());
        scene.update(Vec2::new(1000., 700.), Default::default());
        scene.render(Vec2::new(1000., 700.));
        assert_pose(&scene, released, point);
        assert_eq!(source.presentation.routes[&route.id], route);
    }
    let next = BlueprintEditContext {
        document_revision: context.document_revision + 1,
        ..context
    };
    let mut accepted = (*source).clone();
    accepted
        .presentation
        .routes
        .insert(route.id, changed.clone());
    views.set_edit_context(Some(next), false, false);
    views.sync_author_snapshot(Arc::new(accepted), next, None, "applied".into());
    assert!(views.state.borrow().pending.pending_wire.is_none());
    {
        let view = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap();
        view.hover.hovered_wire = Some(edge);
        view.publish_geometry();
    }
    assert_pose(&scene, released, point);
    // A later denied move must roll back to the newly accepted pose, not the original.
    for (position, phase) in [
        (released, eui::PointerEventKind::Down),
        (point, eui::PointerEventKind::Up),
    ] {
        pointer(&mut scene, position, eui::PointerButton::Primary, phase);
    }
    assert_pose(&scene, point, released);
    let retry = views.take_edit_actions();
    assert_eq!(retry.len(), 1);
    views.move_submission_result(&retry[0], false);
    assert!(views.state.borrow().pending.pending_wire.is_none());
    let view = scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<View>()
        .unwrap();
    view.hover.hovered_wire = Some(edge);
    assert_pose(&scene, released, point);
}

#[test]
fn secondary_drag_keeps_pan_and_does_not_open_the_organization_menu() {
    let (views, mut scene, _) = fixture();
    let start = Vec2::new(900., 640.);
    pointer(
        &mut scene,
        start,
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Down,
    );
    pointer(
        &mut scene,
        start - Vec2::new(40., 30.),
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Move,
    );
    pointer(
        &mut scene,
        start - Vec2::new(40., 30.),
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Up,
    );
    assert!(views.state.borrow().org.organization_menu.is_none());
    assert!(views.take_edit_actions().is_empty());
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    // 初始位置贴近左上边界，向外拖动应触发阻尼和回弹。
    assert!((-40.0..0.0).contains(&view.camera.pan.x));
    assert!((-30.0..0.0).contains(&view.camera.pan.y));
    assert!(view.camera.pan_bouncing);
}

#[test]
fn auto_arrange_preview_cancel_and_confirm_do_not_write_before_one_command() {
    let (views, _, nodes) = fixture();
    let context = views.state.borrow().author.context.unwrap();
    let before = views
        .state
        .borrow()
        .author.document
        .as_ref()
        .unwrap()
        .to_graph_data()
        .unwrap();
    assert!(views.preview_auto_arrange(context, nodes, OrganizationAxis::Horizontal));
    assert!(views.state.borrow().org.organization_layout.is_some());
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(
        views
            .state
            .borrow()
            .author.document
            .as_ref()
            .unwrap()
            .to_graph_data()
            .unwrap(),
        before
    );
    views.cancel_organization_preview();
    assert!(views.take_edit_actions().is_empty());
    assert!(views.preview_auto_arrange(context, vec![], OrganizationAxis::Horizontal));
    assert!(views.confirm_organization_preview());
    assert_eq!(views.take_edit_actions().len(), 1);
    assert_eq!(
        views
            .state
            .borrow()
            .author.document
            .as_ref()
            .unwrap()
            .to_graph_data()
            .unwrap(),
        before
    );
}

#[test]
fn wire_geometry_cache_reuses_scalar_delivery_and_updates_only_incident_curve() {
    let (views, _, _) = fixture();
    let document = views.state.borrow().author.document.clone().unwrap();
    let mut cache = wire_hit_cache::WireHitCache::default();
    assert!(cache.prepare_scope(&document, 1., None, None));
    let initial = (cache.builds, cache.curves_rebuilt);
    let mut scalar = (*document).clone();
    scalar.nodes[2].property = blueprint_editor::NodeProperty::Float(8.);
    assert!(cache.prepare_scope(&Arc::new(scalar.clone()), 1., None, None));
    assert_eq!((cache.builds, cache.curves_rebuilt), initial);
    scalar.nodes[0].position.x += 40.;
    assert!(cache.prepare_scope(&Arc::new(scalar), 1., None, None));
    assert_eq!(cache.curves_rebuilt, initial.1 + 1);
}

fn interface_fixture() -> (BlueprintEditor, PresentationId, NodeId, NodeId) {
    let mut document = BlueprintEditor::new();
    let outside = document.add_node(NodeTemplate::Float, Vec2::new(-400., 80.));
    let inside = document.add_node(NodeTemplate::Add, Vec2::new(40., 80.));
    document.connect(outside, 0, inside, 0).unwrap();
    let group = new_presentation_id();
    blueprint_editor::organization::apply_organization(
        &mut document,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id: group,
                title: "interface".into(),
                members: vec![inside],
                parent: None,
                position: [40., 80.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    (document, group, outside, inside)
}

#[test]
fn collapsed_interface_has_two_nodes_and_allows_zero_outputs() {
    let (document, id, _, _) = interface_fixture();
    let group = &document.presentation.groups[&id];
    assert_eq!(projection::group_pins(&document, group, false).len(), 1);
    assert!(projection::group_pins(&document, group, true).is_empty());
    let input = projection::interface_rect(&document, group, false, Vec2::ZERO, 1.);
    let output = projection::interface_rect(&document, group, true, Vec2::ZERO, 1.);
    assert!(input.width() > 0. && output.width() > 0.);
    assert!(input.max.x < output.min.x);
}

#[test]
fn exposed_pins_and_crossings_deduplicate_and_parent_sockets_use_real_identity() {
    let (mut document, id, _, node) = interface_fixture();
    let logic = document.to_graph_data().unwrap();
    for index in [0, 1, 2] {
        let pin = blueprint_editor::GroupPin {
            node,
            pin: document.node(node).unwrap().pin_id(index).unwrap(),
        };
        blueprint_editor::organization::apply_organization(
            &mut document,
            &OrganizationOperation::SetGroupPin {
                group: id,
                pin,
                exposed: true,
            },
        )
        .unwrap();
    }
    let group = &document.presentation.groups[&id];
    assert_eq!(
        projection::group_pins(&document, group, false),
        vec![(node, 0), (node, 1)]
    );
    assert_eq!(
        projection::group_pins(&document, group, true),
        vec![(node, 2)]
    );
    let views = BlueprintViews::new();
    views.sync(Some(Arc::new(document.clone())), None, "interfaces".into());
    views.set_edit_context(Some(context()), false, false);
    let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
    scene.update(Vec2::new(1000., 700.), Default::default());
    scene.render(Vec2::new(1000., 700.));
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    let (origin, scale) = view.transform(&document);
    for index in [0, 1, 2] {
        let point = projection::projected_pin(&document, None, node, index, origin, scale).unwrap();
        assert_eq!(
            view.hit_pin(&document, point, origin, scale),
            Some((node, index))
        );
    }
    assert_eq!(document.to_graph_data().unwrap().nodes, logic.nodes);
    assert_eq!(
        document.to_graph_data().unwrap().connections,
        logic.connections
    );
}

#[test]
fn crossing_wire_reaches_input_anchor_and_shape_scales_with_canvas() {
    let (document, id, outside, inside) = interface_fixture();
    let group = &document.presentation.groups[&id];
    let edge = document.connections[0];
    let endpoints = |scale| {
        let a = document.node(outside).unwrap();
        let b = document.node(inside).unwrap();
        let start =
            BlueprintPaint::pin_screen_position(a, a.position, 0, Vec2::ZERO, scale).unwrap();
        let end = BlueprintPaint::pin_screen_position(b, b.position, 0, Vec2::ZERO, scale).unwrap();
        projection::wire_endpoints(&document, Some(id), &edge, start, end, Vec2::ZERO, scale)
            .unwrap()
    };
    let (start, end) = endpoints(1.);
    assert_eq!(
        Some(start),
        projection::interface_socket(&document, group, false, inside, 0, Vec2::ZERO, 1.)
    );
    assert_eq!(
        Some(start),
        projection::projected_pin(&document, Some(id), outside, 0, Vec2::ZERO, 1.)
    );
    for scale in [0.1, 0.5, 2., 8.] {
        let (a, b) = endpoints(scale);
        assert!((a / scale - start).length() < 0.001);
        assert!((b / scale - end).length() < 0.001);
    }
    assert!(!projection::edge_inside_scope(&document, Some(id), &edge));
}

#[test]
fn internal_pin_menu_queues_one_exposure_and_rejects_stale_lease() {
    let (views, mut scene, nodes) = fixture();
    let mut document = (**views.state.borrow().author.document.as_ref().unwrap()).clone();
    let group = new_presentation_id();
    blueprint_editor::organization::apply_organization(
        &mut document,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id: group,
                title: "menu".into(),
                members: nodes[..2].to_vec(),
                parent: None,
                position: [40., 80.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    let context = views.state.borrow().author.context.unwrap();
    views.sync_author_snapshot(Arc::new(document), context, None, "menu".into());
    assert!(views.enter_organization_group(context, group));
    views.set_selections(&[nodes[1]], Some(nodes[1]));
    views.invalidate_changed_views(&mut scene);
    scene.update(Vec2::new(1000., 700.), Default::default());
    scene.render(Vec2::new(1000., 700.));
    {
        let view = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap();
        view.publish_geometry();
        assert!(view.open_organization_menu(Vec2::new(650., 500.)));
    }
    let lease = views.state.borrow().org.organization_menu.clone().unwrap();
    let (index, (item, _)) = lease
        .items
        .iter()
        .enumerate()
        .find(|(_, (_, intent))| {
            matches!(
                intent,
                OrganizationIntent::Edit(OrganizationOperation::SetGroupPin { exposed: true, .. })
            )
        })
        .unwrap();
    let action = UiAction::new(lease.menu, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::StableId(*item)),
        },
    );
    views.handle_action(&action);
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert!(matches!(edits[0].kind, BlueprintEditKind::Organize {
        operation: OrganizationOperation::SetGroupPin { group: id, exposed: true, .. }
    } if id == group));
    assert!(views.leave_organization_group(context));
    views.handle_action(&action);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn collapsed_interface_projects_multiple_data_and_flow_outputs() {
    let (mut document, id, _, add) = interface_fixture();
    let print = document.add_node(NodeTemplate::PrintString, Vec2::new(350., 80.));
    let text = document.add_node(NodeTemplate::String, Vec2::new(350., 420.));
    let mut group = document.presentation.groups[&id].clone();
    group.members.extend([print, text]);
    blueprint_editor::organization::apply_organization(
        &mut document,
        &OrganizationOperation::Collapse { group },
    )
    .unwrap();
    let targets = [(add, 2), (print, 7), (text, 0)];
    for (node, index) in targets {
        let pin = blueprint_editor::GroupPin {
            node,
            pin: document.node(node).unwrap().pin_id(index).unwrap(),
        };
        blueprint_editor::organization::apply_organization(
            &mut document,
            &OrganizationOperation::SetGroupPin {
                group: id,
                pin,
                exposed: true,
            },
        )
        .unwrap();
    }
    let group = &document.presentation.groups[&id];
    assert_eq!(projection::group_pins(&document, group, true), targets);
    let positions: Vec<_> = targets
        .into_iter()
        .map(|(node, pin)| {
            projection::interface_socket(&document, group, true, node, pin, Vec2::ZERO, 1.).unwrap()
        })
        .collect();
    assert!(positions.windows(2).all(|pair| pair[0].y < pair[1].y));
    assert_eq!(
        document.node(print).unwrap().pin(7).unwrap().data_type,
        blueprint_editor::PinType::Flow
    );
    assert_eq!(
        document.node(text).unwrap().pin(0).unwrap().data_type,
        blueprint_editor::PinType::String
    );
    let before = document.to_graph_data().unwrap();
    assert_eq!(before.nodes.len(), 4);
    assert_eq!(before.connections.len(), 1);
}

fn comment_drag_fixture(
    with_members: bool,
) -> (
    BlueprintViews,
    eui::UiScene,
    Arc<BlueprintEditor>,
    CommentBox,
    BlueprintEditContext,
) {
    let (views, mut scene, nodes) = fixture();
    let mut document = (**views.state.borrow().author.document.as_ref().unwrap()).clone();
    let comment = CommentBox {
        id: new_presentation_id(),
        title: "delayed comment".into(),
        position: [20., 80.],
        size: [650., 350.],
        color: [0.2, 0.4, 0.8, 0.3],
        members: if with_members {
            nodes[..2].to_vec()
        } else {
            vec![]
        },
    };
    blueprint_editor::organization::apply_organization(
        &mut document,
        &OrganizationOperation::PutComment {
            comment: comment.clone(),
        },
    )
    .unwrap();
    let mut context = views.state.borrow().author.context.unwrap();
    context.graph = crate::test_support::current_graph(&document);
    views.set_edit_context(Some(context), false, false);
    let document = Arc::new(document);
    views.sync_author_snapshot(document.clone(), context, None, "comment fixture".into());
    scene.update(Vec2::new(1000., 700.), Default::default());
    scene.render(Vec2::new(1000., 700.));
    scene
        .root()
        .as_any()
        .downcast_ref::<View>()
        .unwrap()
        .publish_geometry();
    (views, scene, document, comment, context)
}
fn comment_idle(scene: &mut eui::UiScene, views: &BlueprintViews) {
    views.invalidate_changed_views(scene);
    scene.update(Vec2::new(1000., 700.), Default::default());
    scene.render(Vec2::new(1000., 700.));
}
fn drag_comment(
    scene: &mut eui::UiScene,
    views: &BlueprintViews,
    comment: &CommentBox,
    release: bool,
) -> Vec2 {
    let g = views.canvas_geometry().unwrap();
    let down = g.origin + (Vec2::from(comment.position) + Vec2::new(500., 12.)) * g.scale;
    let delta = Vec2::new(64., 32.);
    pointer(
        scene,
        down,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Down,
    );
    let author = views.state.borrow().author.document.as_ref().unwrap().clone();
    let view = scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<View>()
        .unwrap();
    view.interaction.gesture = None;
    view.interaction.marquee = None;
    view.publish_geometry();
    if view.org.organization_region_draft.is_none() {
        view.begin_comment_region(comment, down, &author);
    }
    assert!(
        view.org.organization_region_draft.is_some(),
        "semantic comment begin must capture painted geometry"
    );
    let gesture_scale = view.organization_region_geometry_for_test().unwrap().scale;
    pointer(
        scene,
        down + delta,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Move,
    );
    assert!(
        views.take_edit_actions().is_empty(),
        "draft movement must not write author history"
    );
    if release {
        pointer(
            scene,
            down + delta,
            eui::PointerButton::Primary,
            eui::PointerEventKind::Up,
        );
    }
    delta / gesture_scale
}
fn assert_comment_pose(
    scene: &eui::UiScene,
    author: &BlueprintEditor,
    comment: &CommentBox,
    delta: Vec2,
) {
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    let live = &author.presentation.comments[&comment.id];
    let expected = Vec2::from(comment.position) + delta;
    assert!(
        (Vec2::from(view.presented_comment(live)) - expected).length() < 0.001,
        "comment presentation jumped before matching author delivery"
    );
    for id in &comment.members {
        let baseline = author.node(*id).unwrap();
        let shown = view.node_position(baseline);
        assert!(
            (shown - (baseline.position + delta)).length() < 0.001,
            "member preview must remain at the same frozen-draft position"
        );
    }
}
fn later_comment_context(mut context: BlueprintEditContext) -> BlueprintEditContext {
    context.document_revision += 1;
    context.project_revision =
        cell_project::ProjectRevision::new(context.project_revision.value() + 1);
    context
}
#[test]
fn comment_release_retains_final_pose_through_busy_missing_context_and_exact_author_handoff() {
    for with_members in [false, true] {
        let (views, mut scene, author, comment, context) = comment_drag_fixture(with_members);
        let baseline = author.to_graph_data().unwrap();
        let delta = drag_comment(&mut scene, &views, &comment, true);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let origin = Vec2::new(20., 30.);
        let translated = view.route_origin(&author.connections[0], origin, 0.5);
        assert_eq!(
            translated,
            if with_members {
                origin + delta * 0.5
            } else {
                origin
            }
        );
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(&actions[0].kind,BlueprintEditKind::Organize{operation:OrganizationOperation::TranslateComment{id,delta:d,move_members:true}} if *id==comment.id && (Vec2::from(*d)-delta).length()<0.001)
        );
        assert_eq!(actions[0].context, context);
        assert_comment_pose(&scene, &author, &comment, delta);
        assert_eq!(
            views
                .state
                .borrow()
                .author.document
                .as_ref()
                .unwrap()
                .to_graph_data()
                .unwrap(),
            baseline
        );
        for next in [Some(context), None] {
            views.set_edit_context(next, false, next.is_some());
            for _ in 0..3 {
                comment_idle(&mut scene, &views);
                assert_comment_pose(&scene, &author, &comment, delta);
                assert!(views.take_edit_actions().is_empty());
            }
        }
        views.move_submission_result(&actions[0], true);
        views.set_edit_context(Some(context), false, true);
        comment_idle(&mut scene, &views);
        assert_comment_pose(&scene, &author, &comment, delta);
        let unrelated_context = later_comment_context(context);
        views.set_edit_context(Some(unrelated_context), false, false);
        let mut unrelated_author = (*author).clone();
        unrelated_author
            .nodes
            .iter_mut()
            .find(|node| !comment.members.contains(&node.id))
            .unwrap()
            .position
            .x += 1.;
        views.sync_author_snapshot(
            Arc::new(unrelated_author.clone()),
            unrelated_context,
            None,
            "unrelated same-graph revision".into(),
        );
        comment_idle(&mut scene, &views);
        assert_comment_pose(&scene, &author, &comment, delta);
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .org.organization_region_draft
                .is_some(),
            "empty comments must not retire by vacuous member equality"
        );
        let mut delivered = unrelated_author;
        let BlueprintEditKind::Organize { operation } = &actions[0].kind else {
            unreachable!()
        };
        blueprint_editor::organization::apply_organization(&mut delivered, operation).unwrap();
        let after = later_comment_context(unrelated_context);
        views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
            before: context,
            after,
        }));
        views.set_edit_context(Some(after), false, false);
        views.sync_author_snapshot(
            Arc::new(delivered.clone()),
            after,
            None,
            "matching final author".into(),
        );
        for _ in 0..3 {
            comment_idle(&mut scene, &views);
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.org.organization_region_draft.is_none());
            assert_eq!(
                view.presented_comment(&delivered.presentation.comments[&comment.id]),
                delivered.presentation.comments[&comment.id].position
            );
            for id in &comment.members {
                assert_eq!(
                    view.node_position(delivered.node(*id).unwrap()),
                    author.node(*id).unwrap().position + delta
                );
            }
            assert!(views.take_edit_actions().is_empty());
        }
        assert_eq!(
            author.to_graph_data().unwrap(),
            baseline,
            "frontend Draft must never mutate retained author graph"
        );
    }
}
#[test]
fn comment_submission_rejection_is_exact_and_cross_graph_or_cancel_never_write_author() {
    for mode in ["reject", "switch", "cancel"] {
        let (views, mut scene, author, comment, context) = comment_drag_fixture(true);
        let baseline = author.to_graph_data().unwrap();
        let delta = drag_comment(&mut scene, &views, &comment, mode != "cancel");
        if mode == "cancel" {
            views.cancel_input_drafts(&mut scene);
            assert!(views.take_edit_actions().is_empty());
        } else {
            let actions = views.take_edit_actions();
            assert_eq!(actions.len(), 1);
            if mode == "reject" {
                let mut wrong = actions[0].clone();
                if let BlueprintEditKind::Organize {
                    operation: OrganizationOperation::TranslateComment { delta, .. },
                } = &mut wrong.kind
                {
                    delta[0] += 1.;
                }
                views.move_submission_result(&wrong, false);
                comment_idle(&mut scene, &views);
                assert_comment_pose(&scene, &author, &comment, delta);
                views.move_submission_result(&actions[0], false);
            } else {
                let mut other = context;
                other.graph = crate::test_support::current_graph(&author);
                views.set_edit_context(Some(other), false, false);
                views.sync_author_snapshot(author.clone(), other, None, "other graph".into());
            }
        }
        comment_idle(&mut scene, &views);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert!(view.org.organization_region_draft.is_none());
        assert_eq!(view.presented_comment(&comment), comment.position);
        assert!(views.take_edit_actions().is_empty());
        if mode == "reject" {
            let retry_delta = drag_comment(&mut scene, &views, &comment, true);
            assert_eq!(
                retry_delta, delta,
                "retry must match the previously rejected action exactly"
            );
            let retried = views.take_edit_actions();
            assert_eq!(retried.len(), 1);
            for _ in 0..3 {
                comment_idle(&mut scene, &views);
                assert_comment_pose(&scene, &author, &comment, delta);
                assert!(
                    scene
                        .root()
                        .as_any()
                        .downcast_ref::<View>()
                        .unwrap()
                        .org.organization_region_draft
                        .is_some(),
                    "a stale identical rejection must not cancel a fresh submission"
                );
                assert!(views.take_edit_actions().is_empty());
            }
            views.move_submission_result(&retried[0], true);
        }
        assert_eq!(
            views
                .state
                .borrow()
                .author.document
                .as_ref()
                .unwrap()
                .to_graph_data()
                .unwrap(),
            baseline
        );
    }
}

#[test]
fn fractional_group_region_handoff_uses_the_author_reducers_exact_final_coordinates() {
    let (views, mut scene, nodes) = fixture();
    let mut author = (**views.state.borrow().author.document.as_ref().unwrap()).clone();
    for (index, id) in nodes[..2].iter().enumerate() {
        author
            .nodes
            .iter_mut()
            .find(|node| node.id == *id)
            .unwrap()
            .position = Vec2::new(1000. + index as f32 * 380., 1000.);
    }
    let id = new_presentation_id();
    blueprint_editor::organization::apply_organization(
        &mut author,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id,
                title: "fractional".into(),
                members: nodes[..2].to_vec(),
                parent: None,
                position: [500., 500.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    let mut context = views.state.borrow().author.context.unwrap();
    context.graph = crate::test_support::current_graph(&author);
    views.set_edit_context(Some(context), false, false);
    views.sync_author_snapshot(
        Arc::new(author.clone()),
        context,
        None,
        "fractional group".into(),
    );
    comment_idle(&mut scene, &views);
    let down = Vec2::new(500., 350.);
    pointer(
        &mut scene,
        down,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Down,
    );
    let scale = {
        let view = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap();
        view.interaction.gesture = None;
        view.interaction.marquee = None;
        view.publish_geometry();
        view.begin_group_region(id, down, &author);
        view.organization_region_geometry_for_test()
            .expect("semantic group begin")
            .scale
    };
    let (end, pointer_delta, expected_positions, delivered) = [5.1, 8.1, 16.1, 32.1, 64.1]
        .into_iter()
        .find_map(|delta| {
            let end = down + Vec2::new(scale * delta, 0.);
            if (end - down).length() < 4. {
                return None;
            }
            let actual = (end - down) / scale;
            let positions: Vec<_> = nodes[..2]
                .iter()
                .map(|id| (*id, author.node(*id).unwrap().position + actual))
                .collect();
            let mut projected = author.clone();
            blueprint_editor::organization::apply_member_move(&mut projected, &positions).unwrap();
            (projected.presentation.groups[&id].position[0]
                != author.presentation.groups[&id].position[0] + actual.x)
                .then_some((end, actual, positions, projected))
        })
        .expect("bounded real pointer path must exercise f32 rounding");
    pointer(
        &mut scene,
        end,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Move,
    );
    pointer(
        &mut scene,
        end,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Up,
    );
    let actions = views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    let BlueprintEditKind::MoveMany { positions } = &actions[0].kind else {
        panic!("one real member move required")
    };
    assert!(
        (positions[0].1.x - author.node(positions[0].0).unwrap().position.x - pointer_delta.x)
            .abs()
            < 0.0001
    );
    assert_eq!(
        *positions, expected_positions,
        "PointerEnd must emit the independently calculated frozen-camera positions"
    );
    let exact_group = delivered.presentation.groups[&id].position;
    assert_ne!(
        exact_group[0],
        author.presentation.groups[&id].position[0] + pointer_delta.x,
        "fixture must exercise inexact member-subtraction rounding"
    );
    assert_ne!(exact_group, author.presentation.groups[&id].position);
    views.move_submission_result(&actions[0], true);
    views.set_edit_context(Some(context), false, true);
    for _ in 0..3 {
        comment_idle(&mut scene, &views);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_eq!(view.organization_group_positions(&author)[&id], exact_group);
        assert!(views.take_edit_actions().is_empty());
    }
    let after = later_comment_context(context);
    views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
        before: context,
        after,
    }));
    views.set_edit_context(Some(after), false, false);
    views.sync_author_snapshot(
        Arc::new(delivered.clone()),
        after,
        None,
        "fractional final author".into(),
    );
    for _ in 0..3 {
        comment_idle(&mut scene, &views);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert!(
            view.org.organization_region_draft.is_none(),
            "floating-point reducer output must retire the exact accepted overlay"
        );
        assert!(
            !view
                .organization_group_positions(&delivered)
                .contains_key(&id)
        );
        for (node, position) in positions {
            assert_eq!(
                view.node_position(delivered.node(*node).unwrap()),
                *position
            );
        }
        assert!(views.take_edit_actions().is_empty());
    }
}

#[test]
fn canvas_flow_add_pin_button_and_secondary_remove_pin_queue_unified_property_edits() {
    let mut document = BlueprintEditor::new();
    let switch = document.add_node(NodeTemplate::SwitchOnString, Vec2::new(160., 120.));
    let sequence = document.add_node(NodeTemplate::Sequence, Vec2::new(520., 120.));
    let views = BlueprintViews::new();
    views.sync(
        Some(Arc::new(document)),
        Some(switch),
        "flow pin canvas test".into(),
    );
    views.set_edit_context(Some(context()), false, false);
    views.set_selections(&[switch], Some(switch));
    let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
    scene.update(Vec2::new(1000., 700.), Default::default());
    {
        let view = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap();
        view.sync_organization_controls();
        view.publish_geometry();
        view.publish_organization_controls();
    }
    scene.render(Vec2::new(1000., 700.));

    // 1. 直接点击节点右下角的「+ 添加引脚」按钮，应通过统一的 blueprint.flow_outputs 命令入队。
    let add_point = {
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let doc = views.state.borrow().author.document.clone().unwrap();
        let node = doc.node(switch).unwrap();
        let (origin, scale) = view.transform(&doc);
        let rect = BlueprintPaint::flow_add_pin_rect(node, node.position, origin, scale)
            .expect("Switch on String 节点应具备添加引脚按钮");
        (rect.min + rect.max) * 0.5
    };
    pointer(
        &mut scene,
        add_point,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Down,
    );
    pointer(
        &mut scene,
        add_point,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Up,
    );
    let add_edits = views.take_edit_actions();
    assert_eq!(add_edits.len(), 1);
    match &add_edits[0].kind {
        BlueprintEditKind::SetProperty { node, name, value } => {
            assert_eq!(*node, switch);
            assert_eq!(name, "blueprint.flow_outputs");
            let cell_semantics::SemanticValue::Object(map) = value else {
                panic!("应输出结构化 flow_outputs 对象");
            };
            assert_eq!(
                map.get("flow.action"),
                Some(&cell_semantics::SemanticValue::Text("add".into()))
            );
        }
        other => panic!("期望 SetProperty(blueprint.flow_outputs)，实际为 {other:?}"),
    }

    // 2. 右键点击 Sequence 的动态输出引脚，应展示「移除引脚」菜单项并在选择后入队 remove 命令。
    let (pin_point, expected_key) = {
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let doc = views.state.borrow().author.document.clone().unwrap();
        let node = doc.node(sequence).unwrap();
        let (origin, scale) = view.transform(&doc);
        let (pin_index, (key, _)) = (0..node.pin_count())
            .find_map(|index| {
                BlueprintPaint::removable_flow_output_pin(node, index).map(|info| (index, info))
            })
            .expect("Sequence 节点默认应存在可移除动态输出引脚");
        (view.pin_position(node, pin_index, origin, scale), key)
    };
    pointer(
        &mut scene,
        pin_point,
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Down,
    );
    pointer(
        &mut scene,
        pin_point,
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Up,
    );
    let lease = views
        .state
        .borrow()
        .org.organization_menu
        .clone()
        .expect("右键动态输出引脚应打开上下文菜单");
    let (index, (item, _)) = lease
        .items
        .iter()
        .enumerate()
        .find(|(_, (_, intent))| {
            matches!(
                intent,
                OrganizationIntent::RemoveFlowPin { node, key }
                    if *node == sequence && *key == expected_key
            )
        })
        .expect("上下文菜单中应包含移除动态引脚项");
    let action = UiAction::new(lease.menu, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::StableId(*item)),
        },
    );
    views.handle_action(&action);
    let remove_edits = views.take_edit_actions();
    assert_eq!(remove_edits.len(), 1);
    match &remove_edits[0].kind {
        BlueprintEditKind::SetProperty { node, name, value } => {
            assert_eq!(*node, sequence);
            assert_eq!(name, "blueprint.flow_outputs");
            let cell_semantics::SemanticValue::Object(map) = value else {
                panic!("应输出结构化 flow_outputs 对象");
            };
            assert_eq!(
                map.get("flow.action"),
                Some(&cell_semantics::SemanticValue::Text("remove".into()))
            );
            assert_eq!(
                map.get("flow.key"),
                Some(&cell_semantics::SemanticValue::Integer(i64::from(expected_key)))
            );
        }
        other => panic!("期望 SetProperty(blueprint.flow_outputs)，实际为 {other:?}"),
    }
}

#[test]
fn layout_only_host_allows_preview_and_commit_but_not_comment_commands() {
    use crate::blueprint_availability::{BlueprintAvailability, BlueprintOperationState};
    let (views, _scene, nodes) = fixture();
    let context = views.state.borrow().author.context.unwrap();
    let mut availability = BlueprintAvailability {
        context: Some(context),
        layout_only_organization: true,
        ..Default::default()
    };
    availability.operations.insert(
        "blueprint.organize".into(),
        BlueprintOperationState {
            enabled: true,
            reason: None,
        },
    );
    views.state.borrow_mut().availability = Some(availability);
    let comment = OrganizationOperation::RemoveComment {
        id: new_presentation_id(),
    };
    {
        let mut state = views.state.borrow_mut();
        assert!(
            state
                .organization_intent_denial(&OrganizationIntent::Edit(comment.clone()))
                .is_some()
        );
        assert!(!state.queue_organization(context, comment));
    }
    assert!(views.preview_auto_arrange(context, nodes, OrganizationAxis::Horizontal));
    assert!(views.take_edit_actions().is_empty());
    assert!(views.state.borrow_mut().confirm_layout_preview());
    assert!(matches!(
        views.take_edit_actions().as_slice(),
        [BlueprintEditAction {
            kind: BlueprintEditKind::Organize {
                operation: OrganizationOperation::AutoArrange { .. }
            },
            ..
        }]
    ));
}

#[test]
fn ue_quick_create_comment_uses_the_author_organization_command() {
    let (views, mut scene, nodes) = fixture();
    for selected in [&nodes[..], &[][..]] {
        views.set_selections(selected, selected.first().copied());
        scene.request_keyboard_focus(scene.root().id());
        scene.update(Vec2::new(1000., 700.), Default::default());
        scene.render(Vec2::new(1000., 700.));
        views.set_quick_create_input(None, true, false);
        scene.update_with_event(
            Vec2::new(1000., 700.),
            Default::default(),
            UiEventKind::KeyState {
                key: input::UiInputKey::Character("c".into()),
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            },
        );
        views.set_quick_create_input(None, false, false);
        let actions = views.take_edit_actions();
        let [
            BlueprintEditAction {
                kind:
                    BlueprintEditKind::Organize {
                        operation: OrganizationOperation::PutComment { comment },
                    },
                ..
            },
        ] = actions.as_slice()
        else {
            panic!("one comment command expected, got {actions:?}");
        };
        assert_eq!(comment.members, selected);
        assert!(comment.size.iter().all(|x| *x > 0.));
    }
}
