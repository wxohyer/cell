use super::*;
use eui::PointerEventKind;
use eui::WidgetExt;

const SIZE: Vec2 = Vec2::new(800., 600.);

#[test]
fn library_wire_draft_and_drag_preview_share_definition_source_compatibility() {
    use crate::library_type_test_support::LibraryTypes;
    use blueprint_editor::{GraphData, GraphDefinition, PinType};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let metadata = LibraryTypes::new(83_000_000);
    let mut ids = SequenceIdGenerator::new(83_001_000);
    let outer = ids.generate();
    let mut definition = metadata.receiver(outer, metadata.signature(83_002_000), 83_003_000);
    definition.library_imports.push(metadata.library.clone());
    let graph_id = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: graph_id,
        name: "preview".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    definition.validate(Default::default()).unwrap();
    let mut graph = BlueprintEditor::new();
    let from = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(30., 40.));
    let to = graph.add_node(
        blueprint_editor::NodeTemplate::PrintString,
        Vec2::new(360., 40.),
    );
    graph.node_mut(from).unwrap().dynamic_pins = graph.node(from).unwrap().template.pins().to_vec();
    graph.node_mut(from).unwrap().dynamic_pins[0].data_type = metadata.direct(metadata.root);
    graph.node_mut(to).unwrap().dynamic_pins = graph.node(to).unwrap().template.pins().to_vec();
    graph.node_mut(to).unwrap().dynamic_pins[1].data_type = metadata.imported(outer, metadata.root);
    let intent = BlueprintEditKind::Connect {
        from_node: from,
        from_pin: graph.node(from).unwrap().pin_id(0).unwrap(),
        to_node: to,
        to_pin: graph.node(to).unwrap().pin_id(1).unwrap(),
    };
    let before = graph.connections.clone();
    assert!(WirePreview::resolve(&graph, &intent, None).is_none());
    assert!(WirePreview::resolve(&graph, &intent, Some(&definition)).is_some());
    let views = BlueprintViews::new();
    let context = BlueprintEditContext {
        project: ids.generate(),
        asset: ids.generate(),
        graph: blueprint_editor::GraphTarget::Definition {
            definition: definition.id,
            graph: graph_id,
        },
        project_revision: cell_project::ProjectRevision::new(0),
        document_revision: 0,
    };
    views.sync_author_snapshot(
        Arc::new(graph.clone()),
        context,
        Some(from),
        "source-preview".into(),
    );
    views.set_edit_context(Some(context), false, false);
    views
        .set_author_metadata(Some(
            crate::inspector_metadata::BlueprintInspectorMetadata::new(
                context,
                Arc::new(definition.clone()),
                vec![],
            )
            .unwrap(),
        ))
        .unwrap();
    let mut view = View::new(Kind::Canvas, views.state.clone());
    view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(1000., 800.)));
    let origin = Vec2::new(80., 80.);
    let point = view.pin_position(graph.node(to).unwrap(), 1, origin, 1.);
    assert!(
        view.wire_candidate(&graph, from, 0, point, origin, 1.)
            .unwrap()
            .compatible
    );
    views.state.borrow_mut().stage_wire(context, &intent);
    assert!(views.state.borrow().pending.pending_wire.is_some());
    assert_eq!(
        graph.connections, before,
        "preview is not a second connection authority"
    );
    // 形状与 TypeId 相同，但不同不可变发布不能匹配。
    for reference in &mut definition.library_imports[0].callables {
        let blueprint_editor::function_library_contract::ImplementationRef::Builtin {
            implementation_release,
            ..
        } = &mut reference.implementation
        else {
            panic!()
        };
        *implementation_release = "different-publication".into();
    }
    assert!(!definition.pin_types_compatible(
        metadata.imported(outer, metadata.root),
        metadata.direct(metadata.root)
    ));
    assert!(WirePreview::resolve(&graph, &intent, Some(&definition)).is_none());
    views
        .set_author_metadata(Some(
            crate::inspector_metadata::BlueprintInspectorMetadata::new(
                context,
                Arc::new(definition),
                vec![],
            )
            .unwrap(),
        ))
        .unwrap();
    assert!(
        !view
            .wire_candidate(&graph, from, 0, point, origin, 1.)
            .unwrap()
            .compatible
    );
    views.set_author_metadata(None).unwrap();
    assert!(
        !view
            .wire_candidate(&graph, from, 0, point, origin, 1.)
            .unwrap()
            .compatible
    );
    assert!(!pin_types_compatible(
        None,
        PinType::Any,
        metadata.direct(metadata.root)
    ));
    assert_eq!(graph.connections, before);
}
/// 连线反馈测试夹具，组合真实保留画布、作者展示图和连线端点。
struct Fixture {
    views: BlueprintViews,
    scene: eui::UiScene,
    graph: Arc<BlueprintEditor>,
    from: NodeId,
    to: NodeId,
}
fn fixture(connected: bool) -> Fixture {
    use cell_id::IdGeneratorExt;
    let mut graph = BlueprintEditor::new();
    let from = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
    let to = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(400., 80.));
    if connected {
        graph.connect(from, 0, to, 0).unwrap();
    }
    let graph = Arc::new(graph);
    let context = BlueprintEditContext {
        graph: crate::test_support::current_graph(&graph),
        project: cell_id::SystemIdGenerator.generate(),
        asset: cell_id::SystemIdGenerator.generate(),
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    };
    let views = BlueprintViews::new();
    // 独立夹具显式提供配置语义，与生产同一窄适配路径；不依赖 cfg(test) 原始键回退。
    views.set_input_actions(BlueprintInputActions {
        disconnect_modifiers: Some(eui::UiModifiers {
            alt: true,
            control: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    views.sync_author_snapshot(graph.clone(), context, Some(from), "wire-test".into());
    views.set_edit_context(Some(context), false, false);
    let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
    scene.update(SIZE, Default::default());
    let f = Fixture {
        views,
        scene,
        graph,
        from,
        to,
    };
    view(&f).publish_geometry();
    f
}
fn view(f: &Fixture) -> &View {
    f.scene.root().as_any().downcast_ref::<View>().unwrap()
}
fn edit_view(f: &mut Fixture, change: impl FnOnce(&mut View)) {
    let id = view(f).id;
    f.scene.with_widget_mut_preserving_structure(id, |w| {
        change(w.as_any_mut().downcast_mut::<View>().unwrap())
    });
}
fn endpoints(f: &Fixture) -> (Vec2, Vec2) {
    let v = view(f);
    let (origin, scale) = v.transform(&f.graph);
    (
        v.pin_position(f.graph.node(f.from).unwrap(), 0, origin, scale),
        v.pin_position(f.graph.node(f.to).unwrap(), 0, origin, scale),
    )
}
fn wire_point(f: &Fixture) -> Vec2 {
    let (a, b) = endpoints(f);
    let p = BlueprintPaint::wire_points(a, b);
    p[p.len() / 2]
}
fn pointer(f: &mut Fixture, p: Vec2, kind: PointerEventKind, disconnect: bool) {
    f.scene.update_with_event(
        SIZE,
        Default::default(),
        UiEventKind::Pointer(eui::PointerEvent {
            kind,
            button: eui::PointerButton::Primary,
            position: p,
            pressed: !matches!(kind, PointerEventKind::Up | PointerEventKind::Cancel),
            modifiers: input::UiModifiers {
                alt: disconnect,
                ..Default::default()
            },
        }),
    );
}
fn connect(f: &mut Fixture) -> BlueprintEditAction {
    let (a, b) = endpoints(f);
    pointer(f, a, PointerEventKind::Down, false);
    pointer(f, b - Vec2::new(35., 0.), PointerEventKind::Move, false);
    pointer(f, b - Vec2::new(35., 0.), PointerEventKind::Up, false);
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    assert!(matches!(actions[0].kind, BlueprintEditKind::Connect { .. }));
    f.views.move_submission_result(&actions[0], true);
    actions[0].clone()
}
fn deliver(f: &mut Fixture, graph: BlueprintEditor) {
    let c = f
        .views
        .state
        .borrow()
        .pending
        .pending_wire
        .as_ref()
        .unwrap()
        .context;
    let c = BlueprintEditContext {
        document_revision: c.document_revision + 1,
        project_revision: cell_project::ProjectRevision::new(c.project_revision.value() + 1),
        ..c
    };
    f.graph = Arc::new(graph);
    f.views.set_edit_context(Some(c), false, false);
    f.views
        .sync_author_snapshot(f.graph.clone(), c, Some(f.from), "confirmed".into());
    assert!(f.views.state.borrow().pending.pending_wire.is_none());
}
fn visible(f: &Fixture) -> Vec<blueprint_editor::BlueprintConnection> {
    presented_edges(&f.graph, view(f).wire_preview(&f.graph)).collect()
}
/// 验证真实回退连线绘制，包括排除正在动画的边。
fn assert_single_body(f: &Fixture, font: &mut eui::FontAtlas) {
    let v = view(f);
    let (origin, scale) = v.transform(&f.graph);
    let release = v
        .interaction
        .released_fusion
        .filter(|e| v.released_fusion_valid(*e));
    let mut actual = Renderer::new(font, None);
    v.draw_connections(
        &mut actual,
        &f.graph,
        (origin, scale),
        None,
        release,
        WirePaint::Base,
    );
    if let Some(e) = release {
        let (a, b) = e.wire_ends();
        BlueprintPaint::draw_wire_at_scale(&mut actual, a, b, e.data_type, 1., scale);
    }
    let actual = actual.into_mesh();
    let (a, b, kind) = if let Some(e) = release {
        let (a, b) = e.wire_ends();
        (a, b, e.data_type)
    } else {
        let edges = visible(f);
        assert_eq!(edges.len(), 1);
        let edge = edges[0];
        (
            v.pin_position(
                f.graph.node(edge.from_node).unwrap(),
                edge.from_pin,
                origin,
                scale,
            ),
            v.pin_position(
                f.graph.node(edge.to_node).unwrap(),
                edge.to_pin,
                origin,
                scale,
            ),
            edge.data_type,
        )
    };
    let mut expected = Renderer::new(font, None);
    BlueprintPaint::draw_wire_at_scale(&mut expected, a, b, kind, 1., scale);
    let expected = expected.into_mesh();
    assert!(!actual.vertices.is_empty());
    assert_eq!(actual.vertices, expected.vertices);
    assert_eq!(actual.indices, expected.indices);
}
#[test]
fn slow_connect_has_one_body_before_during_and_after_author_handoff() {
    let mut f = fixture(false);
    let action = connect(&mut f);
    let mut font = eui::FontAtlas::default();
    for context in [Some(action.context), None, Some(action.context)] {
        f.views.set_edit_context(context, false, true);
        // 包含远超完整 0.36 秒装饰生命周期的慢 IO。
        for dt in [0.11, 0.13, 0.18, 1.] {
            edit_view(&mut f, |v| {
                v.update_frame(dt, eui::MotionTheme::default());
            });
            assert_single_body(&f, &mut font);
        }
        f.views.sync_author_snapshot(
            f.graph.clone(),
            action.context,
            Some(f.from),
            "still pending".into(),
        );
        assert_single_body(&f, &mut font);
    }
    assert!(
        !view(&f).needs_frame(),
        "static pending wire must not spin frames while IO waits"
    );
    assert!(f.graph.connections.is_empty());
    assert!(f.views.take_edit_actions().is_empty());
    let mut graph = (*f.graph).clone();
    graph.connect(f.from, 0, f.to, 0).unwrap();
    deliver(&mut f, graph);
    assert_single_body(&f, &mut font);
}
#[test]
fn fast_connect_never_double_draws_the_author_edge_during_animation() {
    let mut f = fixture(false);
    connect(&mut f);
    let mut graph = (*f.graph).clone();
    graph.connect(f.from, 0, f.to, 0).unwrap();
    deliver(&mut f, graph);
    let mut font = eui::FontAtlas::default();
    for dt in [0., 0.1, 0.14, 1.] {
        edit_view(&mut f, |v| {
            v.update_frame(dt, eui::MotionTheme::default());
        });
        assert_single_body(&f, &mut font);
    }
}
#[test]
fn reduced_motion_pan_and_resize_retire_decoration_not_the_connection() {
    let mut f = fixture(false);
    connect(&mut f);
    let mut font = eui::FontAtlas::default();
    edit_view(&mut f, |v| {
        v.update_frame(0., eui::MotionTheme::disabled());
    });
    assert!(!view(&f).needs_frame());
    assert_single_body(&f, &mut font);
    edit_view(&mut f, |v| {
        v.camera.pan += Vec2::new(9., 3.);
        v.camera.zoom = 0.85;
        v.bounds.max += Vec2::new(25., 15.);
    });
    assert_single_body(&f, &mut font);
    assert!(f.graph.connections.is_empty());
}
#[test]
fn failed_connect_retires_body_and_glow_but_unrelated_rejection_does_not() {
    let mut f = fixture(false);
    let action = connect(&mut f);
    let unrelated = BlueprintEditAction {
        context: action.context,
        kind: BlueprintEditKind::Disconnect {
            node: f.to,
            pin: f.graph.node(f.to).unwrap().pin_id(0).unwrap(),
        },
    };
    f.views.move_submission_result(&unrelated, false);
    assert_eq!(visible(&f).len(), 1);
    f.views.move_submission_result(&action, false);
    assert!(visible(&f).is_empty());
    assert!(!view(&f).released_fusion_valid(view(&f).interaction.released_fusion.unwrap()));
}
#[test]
fn pending_wire_survives_selection_but_not_foreign_document_or_read_only() {
    for read_only in [true, false] {
        let mut f = fixture(false);
        let action = connect(&mut f);
        f.views.set_selections(&[f.to], Some(f.to));
        assert_eq!(visible(&f).len(), 1);
        let mut c = action.context;
        if !read_only {
            use cell_id::IdGeneratorExt;
            c.asset = cell_id::SystemIdGenerator.generate();
        }
        f.views.set_edit_context(Some(c), read_only, true);
        assert!(visible(&f).is_empty());
    }
}
#[test]
fn disconnect_press_is_immediate_and_cancel_or_outside_release_restores_without_a_command() {
    for cancel in [true, false] {
        let mut f = fixture(true);
        let point = wire_point(&f);
        pointer(&mut f, point, PointerEventKind::Down, true);
        assert!(visible(&f).is_empty());
        assert!(f.views.take_edit_actions().is_empty());
        assert_eq!(f.graph.connections.len(), 1);
        if cancel {
            pointer(&mut f, point, PointerEventKind::Cancel, true);
        } else {
            pointer(&mut f, Vec2::new(750., 500.), PointerEventKind::Up, true);
        }
        assert_eq!(visible(&f).len(), 1);
        assert!(f.views.take_edit_actions().is_empty());
    }
}
#[test]
fn disconnect_remains_hidden_until_confirmed_and_never_resubmits_on_frames() {
    let mut f = fixture(true);
    let point = wire_point(&f);
    pointer(&mut f, point, PointerEventKind::Down, true);
    pointer(&mut f, point, PointerEventKind::Up, true);
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    f.views.move_submission_result(&actions[0], true);
    f.views.set_edit_context(None, false, true);
    for _ in 0..5 {
        edit_view(&mut f, |v| {
            v.update_frame(1., eui::MotionTheme::default());
        });
        assert!(visible(&f).is_empty());
    }
    assert_eq!(f.graph.connections.len(), 1);
    assert!(f.views.take_edit_actions().is_empty());
    let mut graph = (*f.graph).clone();
    graph.disconnect_pin(f.to, 0).unwrap();
    deliver(&mut f, graph);
    assert!(visible(&f).is_empty());
}
#[test]
fn failed_keyboard_disconnect_restores_wire_and_hit_target() {
    let f = fixture(true);
    let point = wire_point(&f);
    f.views.state.borrow_mut().selection.selected_wire =
        Some((f.to, f.graph.node(f.to).unwrap().pin_id(0).unwrap()));
    let action = f.views.selected_wire_delete_action().unwrap();
    f.views.move_submission_result(&action, true);
    assert!(visible(&f).is_empty());
    let (origin, scale) = view(&f).transform(&f.graph);
    assert!(view(&f).hit_wire(&f.graph, point, origin, scale).is_none());
    f.views.reject_submitted_move();
    assert_eq!(visible(&f).len(), 1);
    assert_eq!(
        view(&f).hit_wire(&f.graph, point, origin, scale),
        Some((f.to, 0))
    );
    assert!(f.views.take_edit_actions().is_empty());
}
#[test]
fn disconnect_preview_matches_cached_author_paint_including_pin_indicators() {
    let f = fixture(true);
    let mut font = eui::FontAtlas::default();
    let mut cache = crate::blueprint_pan_cache::PanCache::default();
    let preview = WirePreview::Disconnect {
        node: f.to,
        pin: 0,
        direction: PinDirection::Input,
    };
    let mut r = Renderer::new(&mut font, None);
    assert!(cache.prepare_selection_with_wires(
        &mut r,
        &f.graph,
        0,
        &[],
        1.,
        Some(preview),
        None,
        None,
        None,
    ));
    let pending = cache.mesh().clone();
    drop(r);
    let mut graph = (*f.graph).clone();
    graph.disconnect_pin(f.to, 0).unwrap();
    let mut r = Renderer::new(&mut font, None);
    assert!(cache.prepare_selection_with_wires(
        &mut r,
        &Arc::new(graph),
        0,
        &[],
        1.,
        None,
        None,
        None,
        None,
    ));
    assert_eq!(pending.vertices, cache.mesh().vertices);
    assert_eq!(pending.indices, cache.mesh().indices);
}
#[test]
fn connect_replacement_and_output_disconnect_preserve_exact_topology() {
    let f = fixture(true);
    let mut graph = (*f.graph).clone();
    graph.connect(f.from, 0, f.to, 1).unwrap();
    let third = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 250.));
    let kind = BlueprintEditKind::Connect {
        from_node: third,
        from_pin: graph.node(third).unwrap().pin_id(0).unwrap(),
        to_node: f.to,
        to_pin: graph.node(f.to).unwrap().pin_id(0).unwrap(),
    };
    let edges =
        presented_edges(&graph, WirePreview::resolve(&graph, &kind, None)).collect::<Vec<_>>();
    assert_eq!(edges.len(), 2);
    assert!(edges.iter().any(|e| e.from_node == third && e.to_pin == 0));
    assert!(edges.iter().any(|e| e.from_node == f.from && e.to_pin == 1));
    let kind = BlueprintEditKind::Disconnect {
        node: f.from,
        pin: graph.node(f.from).unwrap().pin_id(0).unwrap(),
    };
    assert_eq!(
        presented_edges(&graph, WirePreview::resolve(&graph, &kind, None)).count(),
        0
    );
    assert_eq!(graph.connections.len(), 2);
}
#[test]
fn busy_status_repaint_does_not_rebuild_static_geometry() {
    let f = fixture(true);
    let mut font = eui::FontAtlas::default();
    for _ in 0..3 {
        let mut r = Renderer::new(&mut font, None);
        view(&f).render(&mut r);
    }
    let before = view(&f).render_caches.pan_cache.borrow().rebuilds;
    let c = f.views.state.borrow().author.context.unwrap();
    let display = f.views.state.borrow().author.document.clone().unwrap();
    f.views.set_edit_context(Some(c), false, true);
    f.views
        .sync_author_snapshot(f.graph.clone(), c, Some(f.from), "waiting on IO".into());
    assert!(Arc::ptr_eq(
        f.views.state.borrow().author.document.as_ref().unwrap(),
        &display
    ));
    let mut r = Renderer::new(&mut font, None);
    view(&f).render(&mut r);
    assert_eq!(view(&f).render_caches.pan_cache.borrow().rebuilds, before);
}
#[test]
fn warm_wire_hit_uses_retained_samples_and_pan_does_not_rebuild() {
    let mut graph = BlueprintEditor::new();
    let source = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
    for n in 0..1000 {
        let target = graph.add_node(
            blueprint_editor::NodeTemplate::Add,
            Vec2::new(500., n as f32 * 180.),
        );
        graph.connect(source, 0, target, 0).unwrap();
    }
    let graph = Arc::new(graph);
    let mut cache = wire_hit_cache::WireHitCache::default();
    assert!(cache.prepare(&graph, 1., None));
    let before = cache.builds;
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        assert!(cache.prepare(&graph, 1., None));
        let _ = cache.hit(Vec2::new(300., 100.), None);
    }
    eprintln!(
        "warm wire hit: 1000 queries / 1000 edges {:?}; curve rebuilds {}; actual geometric queries {}",
        start.elapsed(),
        cache.builds - before,
        cache.queries
    );
    assert_eq!(cache.builds, before);
    assert_eq!(
        cache.queries, 1,
        "same-point hover/down/up reuse the same hit query"
    );
    let _ = cache.hit(Vec2::new(301., 100.), None);
    assert_eq!(
        cache.queries, 2,
        "moving the pointer must query the current geometry"
    );
    assert!(cache.prepare(&graph, 0.5, None));
    assert_eq!(cache.builds, before + 1);
    assert!(cache.prepare(&Arc::new((*graph).clone()), 0.5, None));
    assert_eq!(
        cache.builds,
        before + 1,
        "equal geometry in a new Arc must retain wire samples"
    );
    let curves = cache.curves_rebuilt;
    let mut changed = (*graph).clone();
    let target = changed.connections[0].to_node;
    changed.node_mut(target).unwrap().position.x += 20.;
    assert!(cache.prepare(&Arc::new(changed), 0.5, None));
    assert_eq!(cache.builds, before + 2);
    assert_eq!(
        cache.curves_rebuilt,
        curves + 1,
        "one moved target invalidates only its incident curve"
    );
}
#[test]
fn clear_hover_clears_every_overlay_even_when_node_hover_is_present() {
    let mut f = fixture(true);
    let from = f.from;
    let edge = f.graph.connections[0];
    edit_view(&mut f, |v| {
        v.hover.hovered_node = Some(from);
        v.hover.hovered_value = Some(from);
        v.hover.hovered_pin = Some((from, 0));
        v.hover.hovered_wire = Some(edge);
        assert!(v.clear_hover());
        assert!(
            v.hover.hovered_node.is_none()
                && v.hover.hovered_value.is_none()
                && v.hover.hovered_pin.is_none()
                && v.hover.hovered_wire.is_none()
        );
    });
}

#[test]
fn pin_hover_animates_and_only_highlights_presented_incident_wires() {
    let mut f = fixture(true);
    let mut graph = (*f.graph).clone();
    let other = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(45., 240.));
    let fanout = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(430., 245.));
    graph.connect(other, 0, f.to, 1).unwrap();
    graph.connect(f.from, 0, fanout, 0).unwrap();
    let context = f.views.state.borrow().author.context.unwrap();
    let graph = Arc::new(graph);
    f.views
        .sync_author_snapshot(graph.clone(), context, Some(f.from), "hover-test".into());
    f.graph = graph.clone();
    let from = f.from;
    let to = f.to;
    let (start, end) = endpoints(&f);
    let theme = eui::MotionTheme::default();
    let mut font = eui::FontAtlas::default();
    edit_view(&mut f, |v| {
        let (origin, scale) = v.transform(&graph);
        assert!(v.update_hover(&graph, start, origin, scale));
        assert!(v.needs_frame());
        v.update_frame(0.02, theme);
        let strength = v.hover.pin_hover.strength(graph.node(from).unwrap(), 0);
        assert!(strength > 0. && strength < 1.);
        assert!(v.hover.pin_hover.has_connected_wire(&graph, None));

        let mut actual = Renderer::new(&mut font, None);
        v.draw_connections(
            &mut actual,
            &graph,
            (origin, scale),
            None,
            None,
            WirePaint::PinHover,
        );
        let actual = actual.into_mesh();
        let mut expected = Renderer::new(&mut font, None);
        BlueprintPaint::draw_pin_wire_highlight(
            Default::default(),
            &mut expected,
            (start, end),
            graph.connections[0].data_type,
            None,
            (origin, scale),
            strength,
        );
        BlueprintPaint::draw_pin_wire_highlight(
            Default::default(),
            &mut expected,
            (
                start,
                v.pin_position(graph.node(fanout).unwrap(), 0, origin, scale),
            ),
            graph.connections[2].data_type,
            None,
            (origin, scale),
            strength,
        );
        let expected = expected.into_mesh();
        assert!(!actual.vertices.is_empty());
        assert_eq!(actual.vertices, expected.vertices);

        v.update_frame(0.10, theme);
        assert_eq!(v.hover.pin_hover.strength(graph.node(from).unwrap(), 0), 1.);
        assert!(!v.needs_frame());
        v.clear_hover();
        v.update_frame(0.02, theme);
        let fading = v.hover.pin_hover.strength(graph.node(from).unwrap(), 0);
        assert!(fading > 0. && fading < 1.);
        v.update_frame(0.10, theme);
        assert!(!v.hover.pin_hover.has_connected_wire(&graph, None));
        assert!(!v.needs_frame());

        assert!(v.update_hover(&graph, end, origin, scale));
        v.update_frame(0., eui::MotionTheme::disabled());
        assert_eq!(v.hover.pin_hover.strength(graph.node(to).unwrap(), 0), 1.);
        assert!(v.hover.pin_hover.has_connected_wire(&graph, None));
        assert!(!v.needs_frame());
    });
    assert!(f.views.take_edit_actions().is_empty());
}

#[test]
fn unconnected_pin_glow_does_not_require_the_wire_overlay() {
    let mut f = fixture(false);
    let (start, _) = endpoints(&f);
    let from = f.from;
    let graph = f.graph.clone();
    let mut font = eui::FontAtlas::default();
    edit_view(&mut f, |v| {
        let (origin, scale) = v.transform(&graph);
        assert!(v.update_hover(&graph, start, origin, scale));
        v.update_frame(0.03, eui::MotionTheme::default());
        let strength = v.hover.pin_hover.strength(graph.node(from).unwrap(), 0);
        assert!(strength > 0. && strength < 1.);
        assert!(!v.hover.pin_hover.has_connected_wire(&graph, None));
        let mut renderer = Renderer::new(&mut font, None);
        v.draw_hovered_pins(&mut renderer, &graph, origin, scale, None);
        let shadow_alpha = (185. * strength).round() as u8;
        assert!(
            renderer
                .into_mesh()
                .vertices
                .iter()
                .any(|vertex| { vertex.mode == -3. && vertex.color.a() == shadow_alpha })
        );
    });
}

#[test]
fn memoized_hit_cannot_survive_a_disconnect_projection_or_a_new_snapshot() {
    let f = fixture(true);
    let point = wire_point(&f);
    let (origin, scale) = view(&f).transform(&f.graph);
    let point = point - origin;
    let mut cache = wire_hit_cache::WireHitCache::default();
    assert!(cache.prepare(&f.graph, scale, None));
    assert_eq!(cache.hit(point, None), Some(f.graph.connections[0]));
    assert_eq!(cache.hit(point, None), Some(f.graph.connections[0]));
    assert_eq!(cache.queries, 1);
    let preview = Some(WirePreview::Disconnect {
        node: f.to,
        pin: 0,
        direction: PinDirection::Input,
    });
    assert!(cache.hit(point, preview).is_none());
    assert_eq!(cache.queries, 2);
    assert_eq!(cache.hit(point, None), Some(f.graph.connections[0]));
    assert_eq!(cache.queries, 3);
    let mut graph = (*f.graph).clone();
    graph.disconnect_pin(f.to, 0).unwrap();
    assert!(cache.prepare(&Arc::new(graph), scale, None));
    assert!(cache.hit(point, None).is_none());
    assert_eq!(cache.queries, 4);
}

#[test]
fn switching_graph_under_same_owner_retires_released_fusion_and_late_ack() {
    let mut f = fixture(false);
    let action = connect(&mut f);
    assert!(view(&f).interaction.released_fusion.is_some());
    let next = BlueprintEditContext {
        graph: blueprint_editor::GraphTarget::Definition {
            definition: blueprint_editor::DefinitionId::from_bytes([9; 16]).unwrap(),
            graph: blueprint_editor::GraphId::from_bytes([10; 16]).unwrap(),
        },
        ..action.context
    };
    f.views.set_edit_context(Some(next), false, false);
    assert!(!view(&f).released_fusion_valid(view(&f).interaction.released_fusion.unwrap()));
    f.views.move_submission_result(&action, true);
    assert!(f.views.state.borrow().pending.pending_wire.is_none());
    edit_view(&mut f, |view| {
        view.update_frame(0., eui::MotionTheme::default());
    });
    assert!(view(&f).interaction.released_fusion.is_none());
    assert!(f.graph.connections.is_empty());
}

#[test]
fn pending_flow_merge_keeps_existing_incoming_and_only_replaces_source_output() {
    let mut graph = BlueprintEditor::new();
    let a = graph.add_node(blueprint_editor::NodeTemplate::BeginPlay, Vec2::ZERO);
    let b = graph.add_node(blueprint_editor::NodeTemplate::BeginPlay, Vec2::ZERO);
    let merge = graph.add_node(blueprint_editor::NodeTemplate::Delay, Vec2::ZERO);
    let other = graph.add_node(blueprint_editor::NodeTemplate::Delay, Vec2::ZERO);
    graph.connect(a, 0, merge, 0).unwrap();
    let intent = |source, target| BlueprintEditKind::Connect {
        from_node: source,
        from_pin: graph.node(source).unwrap().pin_id(0).unwrap(),
        to_node: target,
        to_pin: graph.node(target).unwrap().pin_id(0).unwrap(),
    };
    let preview = WirePreview::resolve(&graph, &intent(b, merge), None).unwrap();
    let edges: Vec<_> = presented_edges(&graph, Some(preview)).collect();
    assert_eq!(edges.len(), 2);
    assert!(edges.iter().all(|e| e.to_node == merge));
    let redirected = WirePreview::resolve(&graph, &intent(a, other), None).unwrap();
    let edges: Vec<_> = presented_edges(&graph, Some(redirected)).collect();
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].to_node, other);
    assert_eq!(graph.connections.len(), 1); // 纯绘制草稿不影响作者状态。
}

#[test]
fn fused_data_pin_skips_marker_in_overlay_and_hover_pass() {
    let mut f = fixture(false);
    let (_, end) = endpoints(&f);
    let target = (f.to, 0);
    let graph = f.graph.clone();
    let mut font = eui::FontAtlas::default();
    edit_view(&mut f, |v| {
        let (origin, scale) = v.transform(&graph);
        assert!(v.update_hover(&graph, end, origin, scale));
        v.update_frame(0., eui::MotionTheme::disabled());
        for hover in [false, true] {
            let mut draw = |pin| {
                let mut renderer = Renderer::new(&mut font, None);
                if hover {
                    v.draw_hovered_pins(&mut renderer, &graph, origin, scale, pin);
                } else {
                    v.draw_pin_overlay(&mut renderer, &graph, origin, scale, pin);
                }
                renderer.into_mesh().vertices
            };
            let hollow = draw(None);
            let fused = draw(Some(target));
            assert!(fused.len() < hollow.len());
            assert!(fused.iter().all(|v| hollow.contains(v)));
            assert_eq!(draw(None), hollow);
        }
    });
    assert!(graph.connections.is_empty());
}

#[test]
fn transfer_draft_cancels_returns_or_moves_only_the_picked_input() {
    use blueprint_editor::author_commands::WireChange;
    let mut f = fixture(true);
    let (_, a) = endpoints(&f);
    let (origin, scale) = view(&f).transform(&f.graph);
    let b = view(&f).pin_position(f.graph.node(f.to).unwrap(), 1, origin, scale);
    let press = |f: &mut Fixture| {
        f.scene.update_with_event(
            SIZE,
            Default::default(),
            UiEventKind::Pointer(eui::PointerEvent {
                kind: PointerEventKind::Down,
                button: eui::PointerButton::Primary,
                position: a,
                pressed: true,
                modifiers: eui::UiModifiers {
                    control: true,
                    ..Default::default()
                },
            }),
        );
    };
    for (end, kind) in [(a, PointerEventKind::Up), (b, PointerEventKind::Cancel)] {
        press(&mut f);
        pointer(&mut f, b, PointerEventKind::Move, false);
        assert!(visible(&f).is_empty());
        assert!(f.views.take_edit_actions().is_empty());
        pointer(&mut f, end, kind, false);
        assert!(f.views.take_edit_actions().is_empty());
        assert_eq!(visible(&f), f.graph.connections);
    }
    press(&mut f);
    pointer(&mut f, b, PointerEventKind::Up, false);
    let commands = f.views.take_edit_actions();
    let [
        BlueprintEditAction {
            kind:
                BlueprintEditKind::Rewire {
                    from,
                    to,
                    change: WireChange::Transfer { previous },
                },
            ..
        },
    ] = commands.as_slice()
    else {
        panic!("{commands:?}")
    };
    assert_eq!(
        *from,
        (f.from, f.graph.node(f.from).unwrap().pin_id(0).unwrap())
    );
    assert_eq!(*to, (f.to, f.graph.node(f.to).unwrap().pin_id(1).unwrap()));
    assert_eq!(
        *previous,
        (f.to, f.graph.node(f.to).unwrap().pin_id(0).unwrap())
    );
    assert_eq!(f.graph.connections.len(), 1);
}

#[test]
fn isolated_compatible_node_drops_onto_a_wire_as_one_edit() {
    use blueprint_editor::{NodeTemplate, author_commands::WireChange};
    for (source, destination, card) in [
        (NodeTemplate::Float, NodeTemplate::Add, NodeTemplate::Add),
        (
            NodeTemplate::BeginPlay,
            NodeTemplate::Delay,
            NodeTemplate::PrintString,
        ),
    ] {
        let mut f = fixture(false);
        let mut doc = BlueprintEditor::new();
        f.from = doc.add_node(source, Vec2::new(40., 40.));
        f.to = doc.add_node(destination, Vec2::new(470., 80.));
        doc.connect(f.from, 0, f.to, 0).unwrap();
        let insert = doc.add_node(card, Vec2::new(230., 300.));
        let c = f.views.state.borrow().author.context.unwrap();
        let context = BlueprintEditContext {
            document_revision: c.document_revision + 1,
            ..c
        };
        f.graph = Arc::new(doc);
        f.views
            .sync_author_snapshot(f.graph.clone(), context, None, "insertion".into());
        f.views.set_edit_context(Some(context), false, false);
        f.scene.update(SIZE, Default::default());
        view(&f).publish_geometry();
        let (origin, scale) = view(&f).transform(&f.graph);
        let node = f.graph.node(insert).unwrap();
        let position = node.position;
        let rect = view(&f).node_rect(node, origin, scale);
        let start = (rect.min + rect.max) * 0.5;
        let end = wire_point(&f);
        pointer(&mut f, start, PointerEventKind::Down, false);
        pointer(&mut f, end, PointerEventKind::Move, false);
        assert!(f.views.take_edit_actions().is_empty());
        assert!(
            view(&f)
                .insert_on_wire(&f.graph, insert, position + (end - start) / scale, end)
                .is_some()
        );
        pointer(&mut f, end, PointerEventKind::Up, false);
        let commands = f.views.take_edit_actions();
        assert!(
            matches!(commands.as_slice(),[BlueprintEditAction{kind:BlueprintEditKind::Rewire{change:WireChange::Insert{node,..},..},..}] if *node==insert),
            "{commands:?}"
        );
        assert_eq!(f.graph.connections.len(), 1);
    }
}
