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
    let id = view.organization_controls.template.id(key).unwrap();
    let bounds = control_bounds(&*view.organization_controls.root, id).unwrap();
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
fn retained_toolbar_queues_one_organization_without_writing_the_projection() {
    let (views, mut scene, nodes) = fixture();
    let before = views
        .state
        .borrow()
        .document
        .as_ref()
        .unwrap()
        .to_graph_data()
        .unwrap();
    activate(&mut scene, &views, "org-align");
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0].kind,
        BlueprintEditKind::Organize {
            operation: OrganizationOperation::Align {
                nodes,
                alignment: Alignment::Left
            }
        }
    );
    assert_eq!(
        views
            .state
            .borrow()
            .document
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
    pointer(
        &mut scene,
        Vec2::new(900., 640.),
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Down,
    );
    pointer(
        &mut scene,
        Vec2::new(900., 640.),
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Up,
    );
    let lease = views
        .state
        .borrow()
        .organization_menu
        .clone()
        .expect("real secondary menu");
    // Menus also contain local previews. Pick the actual semantic edit, not
    // whichever item happened to occupy ordinal zero before those were added.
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
    let mut next = views.state.borrow().context.unwrap();
    next.document_revision += 1;
    views.set_edit_context(Some(next), false, false);
    views.handle_action(&action);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn wire_double_click_queues_a_real_connection_route_without_a_logic_node() {
    let (views, mut scene, _) = fixture();
    let document = views.state.borrow().document.clone().unwrap();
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
        .last_organization_click = Some((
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
        views.state.borrow().document.as_ref().unwrap().nodes.len(),
        3
    );
}

#[test]
fn collapsed_view_hides_real_nodes_and_enter_leave_changes_only_view_state() {
    let (views, mut scene, nodes) = fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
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
    let context = views.state.borrow().context.unwrap();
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
    scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<View>()
        .unwrap()
        .sync_organization_controls();
    assert!(views.leave_organization_group(context));
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(document.nodes.len(), 3);
    assert_eq!(document.connections.len(), 1);
}

#[test]
fn route_paint_hit_cache_and_named_tunnel_use_the_same_visible_paths() {
    let (views, _, _) = fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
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
    assert_eq!(cache.hit(point, None), Some((edge.to_node, edge.to_pin)));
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
fn extraction_button_queues_the_shared_graph_scoped_contract() {
    let (views, mut scene, nodes) = fixture();
    activate(&mut scene, &views, "org-extract");
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert!(
        matches!(&edits[0].kind, BlueprintEditKind::ExtractFunction { nodes: selected, task: false, pure: false, .. } if selected == &nodes)
    );
}

#[test]
fn named_route_double_click_adds_a_point_without_unnaming_or_reidentifying() {
    let (views, mut scene, _) = fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let edge = document.connections[0];
    let route = WireRoute {
        id: new_presentation_id(),
        connection: projection::connection_data(&document, &edge).unwrap(),
        points: vec![],
        name: Some("StablePair".into()),
    };
    document.presentation.routes.insert(route.id, route.clone());
    let context = views.state.borrow().context.unwrap();
    let document = Arc::new(document);
    views.sync_author_snapshot(document.clone(), context, None, "named source".into());
    scene.update(Vec2::new(1000., 700.), Default::default());
    scene.render(Vec2::new(1000., 700.));
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    let (origin, scale) = view.transform(&document);
    let from = document.node(edge.from_node).unwrap();
    let start = view.pin_position(from, edge.from_pin, origin, scale);
    let point = start + Vec2::new(28. * scale, 0.);
    scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<View>()
        .unwrap()
        .last_organization_click = Some((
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
        views.state.borrow().document.as_ref().unwrap().connections,
        document.connections
    );
}

#[test]
fn selected_group_context_menu_extracts_members_and_old_group_scope_menu_is_rejected() {
    let (views, mut scene, nodes) = fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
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
    let context = views.state.borrow().context.unwrap();
    views.sync_author_snapshot(Arc::new(document), context, None, "group source".into());
    views.state.borrow_mut().selected_nodes.clear();
    views.state.borrow_mut().selected_presentation = Some(id);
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
    let lease = views.state.borrow().organization_menu.clone().unwrap();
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
    let lease = views.state.borrow().organization_menu.clone().unwrap();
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
    let context = views.state.borrow().context.unwrap();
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

#[test]
fn route_handle_drag_is_draft_cancel_is_empty_and_release_queues_one_operation() {
    let (views, mut scene, _) = fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let edge = document.connections[0];
    let route = WireRoute {
        id: new_presentation_id(),
        connection: projection::connection_data(&document, &edge).unwrap(),
        points: vec![[370., 550.]],
        name: None,
    };
    document.presentation.routes.insert(route.id, route.clone());
    let context = views.state.borrow().context.unwrap();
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
    assert_eq!(
        views
            .state
            .borrow()
            .document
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
    pointer(
        &mut scene,
        point + Vec2::new(35., 20.),
        eui::PointerButton::Primary,
        eui::PointerEventKind::Up,
    );
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert!(
        matches!(&edits[0].kind, BlueprintEditKind::Organize { operation: OrganizationOperation::PutRoute { route: changed } } if changed.id == route.id && changed.points != route.points)
    );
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
    assert!(views.state.borrow().organization_menu.is_none());
    assert!(views.take_edit_actions().is_empty());
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    assert_eq!(view.pan, Vec2::new(-40., -30.));
}

#[test]
fn auto_arrange_preview_cancel_and_confirm_do_not_write_before_one_command() {
    let (views, _, nodes) = fixture();
    let context = views.state.borrow().context.unwrap();
    let before = views
        .state
        .borrow()
        .document
        .as_ref()
        .unwrap()
        .to_graph_data()
        .unwrap();
    assert!(views.preview_auto_arrange(context, nodes, OrganizationAxis::Horizontal));
    assert!(views.state.borrow().organization_layout.is_some());
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(
        views
            .state
            .borrow()
            .document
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
            .document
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
    let document = views.state.borrow().document.clone().unwrap();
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
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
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
    let context = views.state.borrow().context.unwrap();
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
    let lease = views.state.borrow().organization_menu.clone().unwrap();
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
