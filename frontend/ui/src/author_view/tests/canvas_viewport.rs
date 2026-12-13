use super::*;

#[test]
fn selected_horizontal_draft_and_accepted_receipt_publish_only_x() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectEditCursor, ProjectRevision};

    let (views, mut scene, node) = canvas_fixture();
    views.set_selection(Some(node));
    let size = Vec2::new(500., 400.);
    scene.update(size, Default::default());
    let (start, structure) = views.inspector_change(None).unwrap();
    assert_eq!(structure, UiInspectorChange::Structure);
    const X: &str = "slot.anchor.x.point.offset";
    const Y: &str = "slot.anchor.y.point.offset";
    let only_x = UiInspectorChange::Fields(vec![X.into()]);
    for key in [X, Y] {
        assert_eq!(views.inspector_field(key).unwrap().value, "0");
        assert!(
            views
                .inspector_structure()
                .into_iter()
                .find(|field| field.key == key)
                .unwrap()
                .value
                .is_empty()
        );
    }
    let press = Vec2::new(58., 50.);
    scene.update(size, pointer(press, true, false));
    views.drain_actions();
    let moved = press + Vec2::new(19., 0.);
    scene.update(size, pointer(moved, false, false));
    assert!(views.inspector_has_change_since(&start));
    let (draft, change) = views.inspector_change(Some(&start)).unwrap();
    assert_eq!(change, only_x);
    assert_eq!(views.inspector_field(X).unwrap().value, "19");
    assert_eq!(views.inspector_field(Y).unwrap().value, "0");
    assert_eq!(views.inspector_frame().unwrap().revision, 7);
    assert!(views.drain_actions().is_empty());

    scene.update(size, pointer(moved, false, true));
    let [UiAuthorAction::SetSlot { slot, .. }]: [UiAuthorAction; 1] = views
        .drain_actions()
        .try_into()
        .ok()
        .expect("single confirmed command")
    else {
        panic!("expected slot edit");
    };
    views.set_busy(true);
    assert_eq!(views.inspector_field(X).unwrap().value, "19");
    assert_eq!(views.inspector_frame().unwrap().revision, 7);
    assert!(!views.inspector_has_change_since(&draft));
    let mut ids = SequenceIdGenerator::new(183_526_100);
    let cursor = ProjectEditCursor {
        session: ids.generate(),
        seq: 7,
    };
    let next = ProjectEditCursor { seq: 8, ..cursor };
    let (before, prior_widget, preview_generation) = {
        let state = views.state.borrow();
        let document = state.document.as_ref().unwrap();
        let preview = state.preview.as_ref().unwrap().geometry().unwrap();
        (
            document.nodes[&document.root].clone(),
            preview.nodes[&node].widget,
            preview.generation,
        )
    };
    let mut after = before.clone();
    after.children[0].slot = slot;
    views.bind_author_cursor(Some(cursor));
    let receipt = crate::UiPropertyReceipt {
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: ProjectRevision::new(7),
        before_revision: 7,
        after_revision: 8,
        before_cursor: cursor,
        after_cursor: next,
        nodes: vec![crate::UiPropertyNodePatch {
            before: before.clone(),
            after: after.clone(),
        }],
    };
    assert!(views.apply_property_receipt(&receipt));
    let (accepted, change) = views.inspector_change(Some(&draft)).unwrap();
    assert_eq!(change, UiInspectorChange::Context);
    assert_eq!(views.inspector_field(X).unwrap().value, "19");
    assert_eq!(views.inspector_frame().unwrap().selected, node);
    assert!(!views.state.borrow().inspector.pending_canvas());
    {
        let state = views.state.borrow();
        let preview = state.preview.as_ref().unwrap().geometry().unwrap();
        assert_eq!(preview.nodes[&node].widget, prior_widget);
        assert!(preview.generation.same_instance(preview_generation));
    }
    let undo = crate::UiPropertyReceipt {
        before_revision: 8,
        after_revision: 9,
        before_cursor: next,
        after_cursor: ProjectEditCursor { seq: 9, ..cursor },
        nodes: vec![crate::UiPropertyNodePatch {
            before: after,
            after: before,
        }],
        ..receipt
    };
    assert!(views.apply_property_receipt(&undo));
    assert_eq!(views.inspector_change(Some(&accepted)).unwrap().1, only_x);
    assert_eq!(views.inspector_field(X).unwrap().value, "0");
}

#[test]
fn cancelled_or_rejected_canvas_display_returns_to_the_accepted_slot() {
    const X: &str = "slot.anchor.x.point.offset";
    for release in [false, true] {
        let (views, mut scene, node) = canvas_fixture();
        views.set_selection(Some(node));
        let size = Vec2::new(500., 400.);
        let press = Vec2::new(58., 50.);
        let moved = press + Vec2::new(19., 0.);
        scene.update(size, Default::default());
        scene.update(size, pointer(press, true, false));
        views.drain_actions();
        scene.update(size, pointer(moved, false, false));
        let (draft, _) = views.inspector_change(None).unwrap();
        assert_eq!(views.inspector_field(X).unwrap().value, "19");

        if release {
            scene.update(size, pointer(moved, false, true));
            assert!(matches!(
                views.drain_actions().as_slice(),
                [UiAuthorAction::SetSlot { .. }]
            ));
            views.set_busy(true);
            assert_eq!(views.inspector_field(X).unwrap().value, "19");
            assert!(!views.inspector_has_change_since(&draft));
            views.set_busy(false);
            views.discard_pending_canvas_inspector_preview();
        } else {
            views.cancel_canvas_drafts(&mut scene);
            scene.update(size, pointer(moved, false, true));
        }
        assert!(views.inspector_has_change_since(&draft));
        assert_eq!(
            views.inspector_change(Some(&draft)).unwrap().1,
            UiInspectorChange::Fields(vec![X.into()]),
        );
        assert_eq!(views.inspector_field(X).unwrap().value, "0");
        assert_eq!(views.inspector_frame().unwrap().revision, 7);
        assert!(views.drain_actions().is_empty());
    }
}

#[test]
fn fullscreen_preview_waits_for_the_first_actual_slot_and_preserves_resize() {
    let views = UiAuthorViews::new();
    let mut canvas = views.canvas_widget();
    let document = Arc::new(LayoutDocument::new(
        "Initial viewport",
        ui_editor::layout_document::UiLayoutNode::new("OverlayPanel"),
    ));
    views.set_document(Some(document.clone()), 1);
    assert!(views.geometry_generation().is_none());
    canvas.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
    assert!(views.geometry_generation().is_none());
    let initial = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.));
    canvas.arrange_in_slot(initial);
    let first_geometry = views.geometry_generation().expect("actual initial slot");
    canvas.arrange_in_slot(initial);
    assert_eq!(views.geometry_generation(), Some(first_geometry));
    let resized = Rect::from_min_max(Vec2::ZERO, Vec2::new(900., 700.));
    canvas.arrange_in_slot(resized);
    assert_ne!(views.geometry_generation(), Some(first_geometry));
    canvas.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
    views.set_document(Some(document), 2);
    let state = views.state.borrow();
    let geometry = state.preview.as_ref().unwrap().geometry().unwrap();
    assert_eq!(geometry.viewport, resized.size());
}

#[test]
fn canvas_keeps_root_frame_and_only_shows_container_guides_on_hover_or_request() {
    let (views, _, container) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    doc.nodes.get_mut(&container).unwrap().tag = "HBox".into();
    views.set_document(Some(Arc::new(doc)), 8);
    let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
    canvas.layout(Vec2::ZERO, Vec2::new(900., 700.));
    let mut font = eui::FontAtlas::default();
    let mut colors = |canvas: &AuthorView| {
        let mut renderer = Renderer::new(&mut font, None);
        canvas.render(&mut renderer);
        let mesh = renderer.into_mesh();
        let has_color = |color| mesh.vertices.iter().any(|vertex| vertex.color == color);
        (
            has_color(Color32::from_rgb(109, 126, 149)),
            has_color(Color32::from_rgb(122, 142, 168).with_alpha(145)),
            has_color(Color32::from_rgb(86, 157, 255)),
        )
    };
    assert_eq!(colors(&canvas), (true, false, false));
    canvas.layout_hover_point = Some(Vec2::new(60., 42.));
    assert_eq!(colors(&canvas), (true, true, false));
    canvas.layout_hover_point = None;
    views.toggle_layout_bounds();
    assert_eq!(colors(&canvas), (true, true, false));
    views.set_selection(Some(container));
    assert_eq!(colors(&canvas), (true, false, true));
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    assert_eq!(colors(&canvas), (false, false, false));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn canvas_theme_switch_repaints_guides_and_tools_without_recoloring_authored_text() {
    let (views, mut scene, node) = canvas_fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let label = document.nodes.get_mut(&node).unwrap();
    label.tag = "Label".into();
    label.text = "Custom".into();
    label.attributes.insert("color".into(), "#892F73".into());
    let original = Arc::new(document);
    views.set_document(Some(original.clone()), 8);
    views.set_selection(Some(node));
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());
    let mut light = eui::Theme::light();
    light.palette.accent = Color32::from_rgb(32, 71, 181);
    let p = light.palette;
    for theme in [light, eui::Theme::dark()] {
        scene.set_theme(theme).unwrap();
        let frame = scene.update(size, Default::default());
        assert!(frame.mesh_changed);
        let has_color = |color| frame.mesh.vertices.iter().any(|v| v.color == color);
        let has_text = |color| frame.mesh.glyphs.iter().any(|g| g.color == color);
        let day = theme.mode == eui::ThemeMode::Light;
        assert_eq!(has_color(p.canvas), day);
        assert_eq!(has_color(p.border.with_alpha(64)), day);
        assert_eq!(has_color(p.border.with_alpha(132)), day);
        assert_eq!(has_color(p.field), day);
        assert_eq!(has_color(p.accent), day);
        assert_eq!(has_color(Color32::from_rgb(28, 30, 35)), !day);
        assert_eq!(has_color(Color32::from_rgb(86, 157, 255)), !day);
        assert_eq!(has_text(p.muted), day, "ruler labels");
        assert_eq!(has_text(p.text), day, "zoom toolbar");
        assert!(has_text(Color32::from_rgb(0x89, 0x2f, 0x73)));
        let state = views.state.borrow();
        assert_eq!(state.selected, Some(node));
        assert_eq!(state.revision, 8);
        assert!(Arc::ptr_eq(&original, state.document.as_ref().unwrap()));
        assert!(state.actions.is_empty());
    }
}

#[test]
fn canvas_guides_keep_grid_spacing_readable_across_zoom() {
    for zoom in [0.000592, 0.00125, 0.01, 0.05, 0.25, 1.0, 2.0, 8.0] {
        let step = canvas_grid_step(zoom);
        let pixels = step * zoom;
        assert!(step.is_finite() && step > 0.0);
        assert!((12.0..=48.0).contains(&pixels), "zoom={zoom} step={step}");
    }
    assert_eq!(canvas_ruler_value(0.0), "0");
    assert_eq!(canvas_ruler_value(100.0), "100");
}
#[test]
fn canvas_guides_render_at_the_actual_content_scale() {
    let (views, _, _) = canvas_fixture();
    let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
    canvas.layout(Vec2::new(91., 57.), Vec2::new(600., 400.));
    let mut state = views.state.borrow_mut();
    state.canvas.zoom = 0.0005;
    state.canvas.pan = Vec2::new(100., 80.);
    let expected =
        canvas.bounds.min.x + state.canvas.pan.x + canvas_grid_step(state.canvas.zoom) * state.canvas.zoom;
    let mut font = eui::FontAtlas::default();
    for ruler in [false, true] {
        let mut renderer = Renderer::new(&mut font, None);
        let style = CanvasStyle::new(&state.resources.theme);
        if ruler {
            canvas.render_canvas_rulers(&mut renderer, &state, &style);
        } else {
            canvas.render_canvas_grid(&mut renderer, &state, &style);
        }
        let mesh = renderer.into_mesh();
        let tick = Color32::from_rgb(136, 148, 166).with_alpha(190);
        assert!(
            mesh.vertices.chunks_exact(4).any(|quad| {
                let min_x = quad.iter().map(|v| v.pos.x).fold(f32::INFINITY, f32::min);
                let max_x = quad
                    .iter()
                    .map(|v| v.pos.x)
                    .fold(f32::NEG_INFINITY, f32::max);
                let min_y = quad.iter().map(|v| v.pos.y).fold(f32::INFINITY, f32::min);
                let max_y = quad
                    .iter()
                    .map(|v| v.pos.y)
                    .fold(f32::NEG_INFINITY, f32::max);
                max_x - min_x <= 1.51
                    && max_y - min_y >= 4.9
                    && (!ruler || quad[0].color == tick)
                    && ((min_x + max_x) * 0.5 - expected).abs() < 0.001
            }),
            "ruler={ruler}: guides must use the exact same scale as content and hit testing"
        );
    }
}

#[test]
fn canvas_ruler_large_negative_values_stay_on_one_line() {
    let (views, _, _) = canvas_fixture();
    let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
    canvas.layout(Vec2::ZERO, Vec2::new(600., 400.));
    let mut s = views.state.borrow_mut();
    s.canvas.zoom = 2.;
    s.canvas.pan = Vec2::new(24., 3400.);
    let mut font = eui::FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    canvas.render_canvas_rulers(&mut renderer, &s, &CanvasStyle::new(&s.resources.theme));
    let mesh = renderer.into_mesh();
    // -1650 主刻度位于 y=100；五个字符必须保持在同一标签行，
    // 不能将“50”换到第二行。
    let glyphs: Vec<_> = mesh
        .glyphs
        .iter()
        .filter(|g| g.min.x < 24. && g.min.y >= 102. && g.min.y < 140.)
        .collect();
    assert_eq!(glyphs.len(), 5);
    assert!(glyphs.iter().all(|g| g.max.y <= 114. && g.max.x <= 24.));
}

#[test]
fn canvas_zoom_out_after_a_small_fit_never_zooms_in() {
    for pinch in [false, true] {
        let (views, mut scene, _) = canvas_fixture();
        scene.update(Vec2::new(60., 60.), Default::default());
        assert!(views.fit_canvas());
        let before = views.zoom_factor();
        if pinch {
            assert!(!views.zoom_canvas_at(Vec2::new(40., 40.), 1.));
            views.zoom_canvas_at(Vec2::new(40., 40.), 0.8);
        } else {
            views.activate_titlebar_action(UiAuthorToolbarAction::ZoomOut);
        }
        assert!(
            views.zoom_factor() <= before,
            "Zoom Out must not jump a tiny fit to 10%"
        );
    }
}

#[test]
fn canvas_rulers_do_not_select_or_drag_the_hidden_content() {
    let (views, mut scene, _) = canvas_fixture();
    views.state.borrow_mut().canvas.pan = Vec2::ZERO;
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());
    for point in [Vec2::new(10., 30.), Vec2::new(30., 10.)] {
        scene.update(size, pointer(point, true, false));
        scene.update(size, pointer(point + Vec2::new(40., 40.), false, false));
        scene.update(size, pointer(point + Vec2::new(40., 40.), false, true));
        assert!(
            views.drain_actions().is_empty(),
            "rulers cannot hit hidden author nodes"
        );
    }
}

#[test]
fn canvas_moving_host_bounds_cancels_old_drag_coordinates() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.drag()
            .is_some()
    );
    let id = scene.root().id();
    scene.with_widget_mut_preserving_structure(id, |canvas| {
        canvas.arrange_in_slot(Rect::from_min_max(
            Vec2::new(100., 80.),
            Vec2::new(700., 480.),
        ));
    });
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    assert!(
        views.drain_actions().is_empty(),
        "moving the host must not submit an old-coordinate Draft"
    );
}

#[test]
fn canvas_coordinates_and_hits_survive_pan_zoom_and_size_presets() {
    let (views, mut scene, button) = canvas_fixture();
    views.set_read_only(true);
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());
    let document = views.state.borrow().document.clone().unwrap();
    for factor in [0.8, 1.25, 0.8, 1.25] {
        let before = {
            let s = views.state.borrow();
            (s.canvas.pan, s.canvas.zoom)
        };
        views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize);
        scene.update(size, Default::default());
        {
            let s = views.state.borrow();
            assert_eq!((s.canvas.pan, s.canvas.zoom), before);
        }
        assert!(views.zoom_canvas_at(Vec2::new(300., 200.), factor));
        let delta = {
            let s = views.state.borrow();
            let bounds =
                s.preview.as_ref().unwrap().geometry().unwrap().nodes[&button].actual_bounds;
            let world = (bounds.min + bounds.max) * 0.5;
            // 先将控件平移到可见客户区，再测试命中。
            s.canvas.origin + s.canvas.pan + world * s.canvas.zoom - Vec2::new(200., 150.)
        };
        scene.update(
            size,
            UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(300., 200.),
                    ..Default::default()
                }),
                scroll_delta: delta,
                ..Default::default()
            },
        );
        let screen = {
            let s = views.state.borrow();
            let bounds =
                s.preview.as_ref().unwrap().geometry().unwrap().nodes[&button].actual_bounds;
            let world = (bounds.min + bounds.max) * 0.5;
            let screen = s.canvas.origin + s.canvas.pan + world * s.canvas.zoom;
            let canvas = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
            assert!((canvas.point(screen, &s) - world).length() < 0.001);
            assert_eq!(s.revision, 7);
            assert!(Arc::ptr_eq(&document, s.document.as_ref().unwrap()));
            screen
        };
        assert!(views.canvas_point_available(screen));
        scene.update(size, pointer(screen, true, false));
        scene.update(size, pointer(screen, false, true));
        assert_eq!(views.state.borrow().selected, Some(button));
        assert!(
            views
                .drain_actions()
                .iter()
                .all(|a| matches!(a, UiAuthorAction::SelectMany { .. }))
        );
    }
}

#[test]
fn canvas_preset_switch_cancels_old_drag_coordinates() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize);
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.state.borrow().revision, 7);
}

#[test]
fn canvas_pan_follows_direct_manipulation_direction() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(300., 200.),
                ..Default::default()
            }),
            scroll_delta: Vec2::new(-18.0, 12.0),
            ..Default::default()
        },
    );
    assert_eq!(views.state.borrow().canvas.pan, Vec2::new(42.0, 12.0));
}

#[test]
fn canvas_pan_keeps_gliding_after_trackpad_release() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(300., 200.),
                ..Default::default()
            }),
            scroll_delta: Vec2::new(-18.0, 12.0),
            ..Default::default()
        },
    );
    let direct = views.state.borrow().canvas.pan;
    assert!(views.tick_pan_inertia(1. / 60.));
    let after_release = views.state.borrow().canvas.pan;
    assert!(after_release.x > direct.x && after_release.y < direct.y);
}
#[test]
fn canvas_pinch_zoom_keeps_pointer_anchored() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());
    let point = Vec2::new(260., 180.);
    let before = views.state.borrow();
    let before_document = (point - before.canvas.origin - before.canvas.pan) / before.canvas.zoom;
    drop(before);
    assert!(views.zoom_canvas_at(point, 1.5));
    let after = views.state.borrow();
    let after_document = (point - after.canvas.origin - after.canvas.pan) / after.canvas.zoom;
    assert!((after_document.x - before_document.x).abs() < 0.0001);
    assert!((after_document.y - before_document.y).abs() < 0.0001);
    assert_eq!(after.canvas.zoom, 1.5);
}
#[test]
fn drag_submits_once_on_release_and_keeps_snapshot_immutable() {
    let (views, mut scene, id) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(55., 44.), false, false));
    let transient_ids = |scene: &eui::UiScene| {
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .transient
            .as_ref()
            .unwrap()
            .geometry()
            .unwrap()
            .nodes
            .values()
            .map(|node| node.widget)
            .collect::<Vec<_>>()
    };
    let first_ids = transient_ids(&scene);
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    assert_eq!(
        transient_ids(&scene),
        first_ids,
        "subsequent drag moves retain the preview tree"
    );
    assert!(views.drain_actions().is_empty());
    let original = *views
        .state
        .borrow()
        .document
        .as_ref()
        .unwrap()
        .layout(id)
        .unwrap();
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    let actions = views.drain_actions();
    assert_eq!(actions.len(), 1);
    assert!(
        matches!(&actions[0],UiAuthorAction::SetSlot{node,revision:7,generation:Some(_),slot:StoredSlot::Anchor{x:StoredAnchorAxis::Point{offset:25.,..},y:StoredAnchorAxis::Point{offset:15.,..},..}} if *node==id)
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .transient
            .is_some(),
        "keep the committed preview visible until the ProjectSession result arrives"
    );
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    assert!(views.drain_actions().is_empty());
    assert_eq!(
        *views
            .state
            .borrow()
            .document
            .as_ref()
            .unwrap()
            .layout(id)
            .unwrap(),
        original
    );
}
#[test]
fn escape_and_readonly_cancel_drag_without_commit() {
    for cancel in [true, false] {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        if cancel {
            scene.update(
                size,
                eui::UiInput {
                    cancel: true,
                    ..Default::default()
                },
            );
        } else {
            views.set_read_only(true);
        }
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        assert!(views.drain_actions().is_empty());
    }
}
#[test]
fn clean_canvas_reuses_second_frame_and_unchanged_setters_do_not_invalidate() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, eui::UiInput::default());
    views.set_selection(None);
    views.set_read_only(false);
    views.set_busy(false);
    views.set_error(None);
    views.invalidate_changed_views(&mut scene);
    let frame = scene.update(size, eui::UiInput::default());
    assert!(!frame.mesh_changed);
    assert_eq!(frame.timings.layout_passes, 0);
    views.set_busy(true);
    assert!(scene.root().is_dirty());
    views.invalidate_changed_views(&mut scene);
    let changed = scene.update(size, eui::UiInput::default());
    assert!(changed.mesh_changed);
    assert!(!scene.update(size, eui::UiInput::default()).mesh_changed);
}
#[test]
fn preview_and_transient_use_host_resources() {
    let (views, mut scene, _) = canvas_fixture();
    let font = scene.font_atlas();
    let images = scene.image_atlas();
    views.set_resources(font.clone(), images.clone());
    {
        let s = views.state.borrow();
        let p = s.preview.as_ref().unwrap();
        assert!(Rc::ptr_eq(&font, &p.scene().font_atlas()));
        assert!(Rc::ptr_eq(&images, &p.scene().image_atlas()));
    }
    let epoch = views.state.borrow().epoch;
    views.set_resources(font.clone(), images.clone());
    assert_eq!(epoch, views.state.borrow().epoch);
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
    let p = view.transient.as_ref().unwrap();
    assert!(Rc::ptr_eq(&font, &p.scene().font_atlas()));
    assert!(Rc::ptr_eq(&images, &p.scene().image_atlas()));
}
#[test]
fn root_exposes_content_properties_without_incoming_slot() {
    let (views, _, _) = canvas_fixture();
    let root = views.state.borrow().document.as_ref().unwrap().root;
    views.set_selection(Some(root));
    let rows = inspector_fields(&views.state.borrow());
    let labels: Vec<_> = rows.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(
        labels,
        ["名称", "文本", "可见", "控件配置与外观", "内容边距", "离屏表面"]
    );
    assert_eq!(
        property_edit("可见", "false"),
        Some(("visible".into(), cell_semantics::SemanticValue::Bool(false)))
    );
    assert!(property_edit("可见", "maybe").is_none());
}
#[test]
fn preview_animation_ticks_preserve_pointer_position_and_press_state() {
    let (views, mut scene, _) = canvas_fixture();
    views.state.borrow_mut().mode = UiAuthorMode::Preview;
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    let expected = views.state.borrow().preview_input.pointer.unwrap();
    assert!(expected.pressed);
    scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<AuthorView>()
        .unwrap()
        .update_frame(0.016, eui::MotionTheme::default());
    let after = views.state.borrow().preview_input.pointer.unwrap();
    assert_eq!(expected.position, after.position);
    assert!(after.pressed);
    assert!(!after.released);
    scene.update(size, pointer(Vec2::new(40., 39.), false, true));
    assert!(!views.state.borrow().preview_input.pointer.unwrap().pressed);
}
#[test]
fn switching_preview_back_to_design_clears_preview_input_and_restores_picking() {
    let (views, mut scene, id) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    assert!(views.activate_titlebar_mode(UiAuthorMode::Preview));
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    scene.update(size, pointer(Vec2::new(40., 39.), false, true));
    assert!(views.state.borrow().preview_input.pointer.is_some());
    assert!(views.activate_titlebar_mode(UiAuthorMode::Design));
    assert_eq!(views.state.borrow().mode, UiAuthorMode::Design);
    assert!(!views.state.borrow().preview_input.focused);
    assert!(views.state.borrow().preview_input.pointer.is_none());
    views.set_selection(None);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    assert_eq!(views.state.borrow().selected, Some(id));
}
#[test]
fn preview_mode_switch_preserves_mode_relative_view_offset() {
    for zoom in [0.1, 1., 2.] {
        let (views, mut scene, _) = canvas_fixture();
        scene.update(Vec2::new(600., 400.), Default::default());
        assert!(views.set_zoom_factor(zoom));
        scene.update(
            Vec2::new(600., 400.),
            UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(300., 200.),
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(-18., 12.),
                ..Default::default()
            },
        );
        let (bounds, design_pan, scale) = views.preview_canvas_transform();
        let geometry = views.geometry_generation();
        let original = views.state.borrow().document.clone().unwrap();
        for _ in 0..20 {
            views.activate_titlebar_mode(UiAuthorMode::Preview);
            let (_, pan, current_scale) = views.preview_canvas_transform();
            assert!((pan - (design_pan - Vec2::splat(24.))).length() < 0.0001);
            assert_eq!(current_scale, scale);
            views.activate_titlebar_mode(UiAuthorMode::Preview);
            assert_eq!(views.preview_canvas_transform().1, pan);
            views.activate_titlebar_mode(UiAuthorMode::Design);
            let (current_bounds, pan, current_scale) = views.preview_canvas_transform();
            assert_eq!(current_bounds, bounds);
            assert!((pan - design_pan).length() < 0.0001);
            assert_eq!(current_scale, scale);
            views.activate_titlebar_mode(UiAuthorMode::Design);
            assert_eq!(views.preview_canvas_transform().1, pan);
        }
        assert!(!views.pan_inertia_active());
        assert_eq!(views.geometry_generation(), geometry);
        assert_eq!(views.state.borrow().revision, 7);
        assert!(Arc::ptr_eq(
            &original,
            views.state.borrow().document.as_ref().unwrap()
        ));
        assert!(views.drain_actions().is_empty());
    }
}

#[test]
fn preview_fit_returns_to_design_below_the_rulers() {
    let views = UiAuthorViews::new();
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    scene.update(Vec2::new(600., 400.), Default::default());
    assert_eq!(views.preview_canvas_transform().1, Vec2::splat(24.));
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    assert!(views.fit_canvas());
    assert_eq!(views.preview_canvas_transform().1, Vec2::ZERO);
    assert_eq!(views.zoom_factor(), 1.);
    views.activate_titlebar_mode(UiAuthorMode::Design);
    assert_eq!(views.preview_canvas_transform().1, Vec2::splat(24.));
    assert_eq!(views.zoom_factor(), 1.);
}

#[test]
fn preview_mode_round_trip_cancels_the_previous_author_drag() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    views.activate_titlebar_mode(UiAuthorMode::Design);
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.state.borrow().revision, 7);
}

#[test]
fn titlebar_mode_is_document_local_and_preserves_author_state() {
    let (first, _, _) = canvas_fixture();
    let (second, _, _) = canvas_fixture();
    let original = first.state.borrow().document.clone().unwrap();
    let revision = first.state.borrow().revision;
    let epoch = first.state.borrow().epoch;
    first.set_read_only(true);
    first.set_busy(true);
    assert!(first.activate_titlebar_mode(UiAuthorMode::Preview));
    assert_eq!(first.mode(), UiAuthorMode::Preview);
    assert_eq!(second.mode(), UiAuthorMode::Design);
    assert!(first.state.borrow().epoch > epoch);
    assert!(second.activate_titlebar_mode(UiAuthorMode::Preview));
    assert!(first.activate_titlebar_mode(UiAuthorMode::Design));
    assert_eq!(first.mode(), UiAuthorMode::Design);
    assert_eq!(second.mode(), UiAuthorMode::Preview);
    assert_eq!(first.state.borrow().revision, revision);
    assert!(Arc::ptr_eq(
        &original,
        first.state.borrow().document.as_ref().unwrap()
    ));
    assert!(first.drain_actions().is_empty());
    assert!(second.drain_actions().is_empty());
}

#[test]
fn titlebar_design_mode_rejects_previous_preview_clipboard_session() {
    let (views, mut scene, _) = text_preview_fixture();
    let request = preview_command(&views, &mut scene, eui::UiCommand::Paste)
        .clipboard_requests
        .remove(0);
    let before = views.state.borrow().epoch;
    assert!(views.activate_titlebar_mode(UiAuthorMode::Design));
    assert!(!views.state.borrow().preview_input.focused);
    assert!(views.state.borrow().preview_input.pointer.is_none());
    assert!(views.state.borrow().epoch > before);
    assert!(!views.complete_clipboard(request.completion(Ok(Some("old preview".into())))));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn titlebar_save_uses_current_revision_and_respects_author_write_access() {
    let (views, _, _) = canvas_fixture();
    let original = views.state.borrow().document.clone().unwrap();
    let root = original.root;
    let revision = views.state.borrow().revision;
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::Save));
    assert!(matches!(views.drain_actions().as_slice(),
        [UiAuthorAction::Save { root: saved_root, revision: saved_revision }]
        if *saved_root == root && *saved_revision == revision));
    views.set_read_only(true);
    assert!(!views.toolbar_state().save_enabled);
    assert!(!views.activate_titlebar_action(UiAuthorToolbarAction::Save));
    views.set_read_only(false);
    views.set_busy(true);
    assert!(!views.toolbar_state().save_enabled);
    assert!(!views.activate_titlebar_action(UiAuthorToolbarAction::Save));
    views.set_busy(false);
    assert!(views.toolbar_state().save_enabled);
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.state.borrow().revision, revision);
    assert!(Arc::ptr_eq(
        &original,
        views.state.borrow().document.as_ref().unwrap()
    ));
}

#[test]
fn titlebar_view_tools_reuse_original_state_without_author_commands() {
    let (views, _, _) = canvas_fixture();
    let original = views.state.borrow().document.clone().unwrap();
    let revision = views.state.borrow().revision;
    let geometry = views.geometry_generation();
    assert_eq!(views.toolbar_state().canvas_size_label, "800×600 ▾");
    let initial_zoom = views.state.borrow().canvas.zoom;
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::ZoomOut));
    assert_eq!(views.state.borrow().canvas.zoom, initial_zoom / 1.25);
    assert_eq!(views.geometry_generation(), geometry);
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::ZoomIn));
    assert_eq!(views.state.borrow().canvas.zoom, initial_zoom);
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
    assert_eq!(views.toolbar_state().canvas_size_label, "1024×768 ▾");
    assert_ne!(views.geometry_generation(), geometry);
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.state.borrow().revision, revision);
    assert!(Arc::ptr_eq(
        &original,
        views.state.borrow().document.as_ref().unwrap()
    ));
}

#[test]
fn fit_canvas_keeps_the_whole_frame_below_design_rulers() {
    for mode in [UiAuthorMode::Design, UiAuthorMode::Preview] {
        for fixed in [false, true] {
            let views = UiAuthorViews::new();
            let original = Arc::new(LayoutDocument::new(
                "Fit rulers",
                ui_editor::layout_document::UiLayoutNode::new("AnchorPanel"),
            ));
            views.set_document(Some(original.clone()), 31);
            let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
            views.activate_titlebar_mode(mode);
            scene.update(Vec2::new(600., 400.), Default::default());
            if fixed {
                views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize);
            }
            for size in [
                Vec2::new(600., 400.),
                Vec2::new(390., 844.),
                Vec2::new(60., 60.),
                Vec2::new(24.5, 24.5),
            ] {
                scene.update(size, Default::default());
                let before = views.geometry_generation();
                assert!(views.fit_canvas());
                let state = views.state.borrow();
                let inset = if mode == UiAuthorMode::Design {
                    24.
                } else {
                    0.
                };
                let client_min = Vec2::new(inset, inset);
                let frame_min = state.canvas.pan;
                let frame_max = state.canvas.pan + state.canvas.viewport * state.canvas.zoom;
                assert!(frame_min.x >= client_min.x - 0.001);
                assert!(frame_min.y >= client_min.y - 0.001);
                assert!(frame_max.x <= size.x + 0.001);
                assert!(frame_max.y <= size.y + 0.001);
                assert!(
                    ((frame_min + frame_max) * 0.5 - (client_min + size) * 0.5).length()
                        < 0.001
                );
                assert_eq!(views.geometry_generation(), before);
                assert_eq!(state.revision, 31);
                assert!(Arc::ptr_eq(&original, state.document.as_ref().unwrap()));
                drop(state);
                assert!(views.drain_actions().is_empty());
            }
        }
    }
}

#[test]
fn fit_canvas_rejects_clients_covered_by_rulers_without_changing_the_view() {
    let (views, _, _) = canvas_fixture();
    let mut canvas = views.canvas_widget();
    for size in [Vec2::ZERO, Vec2::new(24., 400.), Vec2::new(400., 24.)] {
        canvas.layout(Vec2::new(91., 57.), size);
        let before = {
            let state = views.state.borrow();
            (
                state.canvas.pan,
                state.canvas.zoom,
                state.epoch,
                state.canvas.interaction_generation,
            )
        };
        assert!(!views.fit_canvas());
        let state = views.state.borrow();
        assert_eq!(
            (
                state.canvas.pan,
                state.canvas.zoom,
                state.epoch,
                state.canvas.interaction_generation
            ),
            before
        );
    }
    canvas.layout(Vec2::new(91., 57.), Vec2::new(600., 400.));
    assert!(views.fit_canvas());
    let state = views.state.borrow();
    assert_eq!(state.canvas.origin, Vec2::new(91., 57.));
    assert!(state.canvas.origin.x + state.canvas.pan.x >= 115.);
    assert!(state.canvas.origin.y + state.canvas.pan.y >= 81.);
}

#[test]
fn fullscreen_resize_only_invalidates_canvas_paint() {
    let views = UiAuthorViews::new();
    let document = LayoutDocument::new(
        "Host UI",
        ui_editor::layout_document::UiLayoutNode::new("AnchorPanel"),
    );
    views.set_document(Some(Arc::new(document)), 1);
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    let mut hierarchy = AuthorView::new(Kind::Hierarchy, views.state.clone());
    let mut palette = AuthorView::new(Kind::Palette, views.state.clone());
    hierarchy.mark_clean();
    palette.mark_clean();
    for size in [
        Vec2::new(650., 450.),
        Vec2::new(730., 450.),
        Vec2::new(730., 550.),
    ] {
        let frame = scene.update(size, Default::default());
        assert!(frame.mesh_changed);
        assert_eq!(views.state.borrow().canvas.viewport, size);
        assert!(!hierarchy.is_dirty());
        assert!(!palette.is_dirty());
    }
    views.set_busy(true);
    assert!(hierarchy.is_dirty());
    assert!(palette.is_dirty());
}

#[test]
fn fullscreen_host_resize_fills_root_without_author_change_or_automatic_zoom_reset() {
    let views = UiAuthorViews::new();
    let original = Arc::new(LayoutDocument::new(
        "Host UI",
        ui_editor::layout_document::UiLayoutNode::new("AnchorPanel"),
    ));
    views.set_document(Some(original.clone()), 31);
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    assert_eq!(views.canvas_size_mode(), UiCanvasSizeMode::Fullscreen);
    assert_eq!(views.toolbar_state().canvas_size_label, "全屏 ▾");
    for size in [Vec2::new(600., 400.), Vec2::new(900., 700.)] {
        scene.update(size, Default::default());
        let state = views.state.borrow();
        assert_eq!(state.canvas.viewport, size);
        assert_eq!(
            state.preview.as_ref().unwrap().scene().root().bounds(),
            Rect::from_min_max(Vec2::ZERO, size)
        );
        assert_eq!(state.canvas.pan, Vec2::splat(24.));
        assert_eq!(state.canvas.zoom, 1.);
    }
    assert!(views.set_zoom_factor(2.));
    scene.update(Vec2::new(750., 550.), Default::default());
    assert_eq!(views.zoom_factor(), 2.);
    assert!(views.fit_canvas());
    let fitted_zoom = (750.0_f32 - 24.) / 750.;
    let fitted_zoom = fitted_zoom.min((550. - 24.) / 550.);
    assert_eq!(views.zoom_factor(), fitted_zoom);
    assert_eq!(
        views.state.borrow().canvas.pan,
        Vec2::new(24., 24.)
            + (Vec2::new(726., 526.) - Vec2::new(750., 550.) * fitted_zoom) * 0.5
    );
    assert_eq!(views.state.borrow().revision, 31);
    assert!(Arc::ptr_eq(
        &original,
        views.state.borrow().document.as_ref().unwrap()
    ));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn fullscreen_cycle_keeps_desktop_and_mobile_fixed_presets_then_restores_host_size() {
    let views = UiAuthorViews::new();
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());
    for expected in [
        Vec2::new(800., 600.),
        Vec2::new(1024., 768.),
        Vec2::new(390., 844.),
    ] {
        assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
        assert_eq!(views.state.borrow().canvas.viewport, expected);
        assert_eq!(
            views.canvas_size_mode(),
            UiCanvasSizeMode::Fixed {
                width: expected.x as u32,
                height: expected.y as u32
            }
        );
        scene.update(Vec2::new(700., 500.), Default::default());
        assert_eq!(views.state.borrow().canvas.viewport, expected);
        assert!(views.fit_canvas());
        let state = views.state.borrow();
        assert!(state.canvas.pan.x >= 47.999 && state.canvas.pan.y >= 47.999);
        assert!(state.canvas.pan.x + state.canvas.viewport.x * state.canvas.zoom <= 676.001);
        assert!(state.canvas.pan.y + state.canvas.viewport.y * state.canvas.zoom <= 476.001);
    }
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
    assert_eq!(views.canvas_size_mode(), UiCanvasSizeMode::Fullscreen);
    assert_eq!(views.state.borrow().canvas.viewport, Vec2::new(700., 500.));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn absolute_zoom_anchors_center_and_can_replace_a_fit_below_ten_percent() {
    let (views, mut scene, _) = canvas_fixture();
    scene.update(Vec2::new(60., 60.), Default::default());
    assert!(views.fit_canvas());
    assert!(views.zoom_factor() < 0.1);
    let point = Vec2::new(30., 30.);
    let before = {
        let state = views.state.borrow();
        (point - state.canvas.pan) / state.canvas.zoom
    };
    assert!(views.set_zoom_factor(1.));
    assert_eq!(views.zoom_factor(), 1.);
    let state = views.state.borrow();
    let after = (point - state.canvas.pan) / state.canvas.zoom;
    assert!((after - before).length() < 0.001);
    let pan = state.canvas.pan;
    let epoch = state.epoch;
    drop(state);
    for bad in [f32::NAN, f32::INFINITY, 0., 0.09, 8.01] {
        assert!(!views.set_zoom_factor(bad));
        assert_eq!(views.zoom_factor(), 1.);
        assert_eq!(views.state.borrow().canvas.pan, pan);
        assert_eq!(views.state.borrow().epoch, epoch);
    }
    assert!(views.set_zoom_factor(8.));
    scene.update(Vec2::new(120., 90.), Default::default());
    assert_eq!(views.zoom_factor(), 8.);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn manual_zoom_cancels_author_drag_candidate_without_submitting_it() {
    for zoom in [1.0, 1.5] {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .interaction.drag()
                .is_some()
        );
        assert!(views.set_zoom_factor(zoom));
        views.invalidate_changed_views(&mut scene);
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .interaction.drag()
                .is_none()
        );
        assert!(views.drain_actions().is_empty());
        assert_eq!(views.state.borrow().revision, 7);
    }
}

#[test]
fn canvas_pan_overscroll_applies_rubber_band_and_bounces_back_smoothly() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());

    let (min_pan, max_pan) = {
        let s = views.state.borrow();
        canvas_pan_bounds(s.canvas.bounds, s.canvas.viewport, s.canvas.zoom, s.mode)
            .expect("valid pan bounds")
    };

    // 先点击画布获取焦点，再模拟空格 + 拖动画布向右下角大幅拉出边界，触发橡皮筋阻尼。
    scene.update(size, pointer(Vec2::new(100., 100.), true, false));
    scene.update(size, pointer(Vec2::new(100., 100.), false, true));
    scene.update_with_event(
        size,
        UiInput::default(),
        eui::UiEventKind::KeyState {
            key: input::UiInputKey::Space,
            pressed: true,
            repeat: false,
            modifiers: eui::UiModifiers::default(),
        },
    );
    scene.update(size, pointer(Vec2::new(100., 100.), true, false));
    scene.update(size, pointer(Vec2::new(1200., 1000.), false, false));

    let dragged_pan = views.state.borrow().canvas.pan;
    assert!(
        dragged_pan.x > max_pan.x && dragged_pan.y > max_pan.y,
        "rubber-band should allow elastic overscroll past max_pan: {dragged_pan:?} vs {max_pan:?}"
    );
    assert!(
        dragged_pan.x <= max_pan.x + 180.001 && dragged_pan.y <= max_pan.y + 180.001,
        "rubber-band must cap overscroll distance: {dragged_pan:?}"
    );
    // 拖拽按住期间不应自动回弹与用户手势对抗。
    assert!(!views.pan_inertia_active());

    // 松手后触发临界阻尼弹簧回弹。
    scene.update(size, pointer(Vec2::new(1200., 1000.), false, true));
    assert!(views.pan_inertia_active());

    let mut prev_x = dragged_pan.x;
    let mut settled = false;
    for _ in 0..120 {
        let active = views.tick_pan_inertia(1. / 60.);
        let cur = views.state.borrow().canvas.pan;
        assert!(
            cur.x <= prev_x + 0.001,
            "critically damped bounce-back should return monotonically without oscillating outward"
        );
        prev_x = cur.x;
        if !active {
            settled = true;
            break;
        }
    }
    assert!(settled, "bounce-back must settle within 2 seconds");
    let final_pan = views.state.borrow().canvas.pan;
    assert!((final_pan.x - max_pan.x).abs() < 0.01);
    assert!((final_pan.y - max_pan.y).abs() < 0.01);
    assert!(!views.pan_inertia_active());

    // 反向通过触控板/滚轮大幅甩出左边界后，惯性制动并回弹到 min_pan。
    assert!(views.pan_canvas_by(Vec2::new(-3000., -3000.)));
    assert!(views.pan_inertia_active());
    let mut settled_neg = false;
    for _ in 0..180 {
        if !views.tick_pan_inertia(1. / 60.) {
            settled_neg = true;
            break;
        }
    }
    assert!(settled_neg, "wheel overscroll inertia + bounce-back must settle");
    let settled_pan = views.state.borrow().canvas.pan;
    assert!((settled_pan.x - min_pan.x).abs() < 0.01);
    assert!((settled_pan.y - min_pan.y).abs() < 0.01);
    assert!(!views.pan_inertia_active());
}

#[test]
fn canvas_ruler_corner_double_click_and_shift_1_fit_canvas() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());

    // 先改变缩放与平移位置，再双击左上角标尺交汇处。
    assert!(views.set_zoom_factor(2.5));
    assert!(views.pan_canvas_by(Vec2::new(-220., -180.)));
    let corner = Vec2::new(12., 12.);
    scene.update(size, pointer(corner, true, false));
    scene.update(size, pointer(corner, false, true));
    scene.update(size, pointer(corner, true, false));
    scene.update(size, pointer(corner, false, true));

    let expected_zoom = ((576.0_f32 - 48.) / 800.).min((376.0_f32 - 48.) / 600.);
    assert!((views.zoom_factor() - expected_zoom).abs() < 0.001);
    assert!(!views.pan_inertia_active());
    assert!(views.drain_actions().is_empty());

    // 再次偏离视口后，按 Shift+1 一键适配并居中。
    scene.update(size, pointer(Vec2::new(100., 100.), true, false));
    scene.update(size, pointer(Vec2::new(100., 100.), false, true));
    views.drain_actions();
    assert!(views.set_zoom_factor(3.0));
    assert!(views.pan_canvas_by(Vec2::new(200., 160.)));
    scene.update_with_event(
        size,
        UiInput::default(),
        eui::UiEventKind::KeyState {
            key: input::UiInputKey::Character("1".into()),
            pressed: true,
            repeat: false,
            modifiers: eui::UiModifiers {
                shift: true,
                ..Default::default()
            },
        },
    );
    assert!((views.zoom_factor() - expected_zoom).abs() < 0.001);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn focus_offscreen_node_eases_smoothly_to_viewport_center_and_visible_node_stays_put() {
    let (views, mut scene, node) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());

    // 初始状态下节点位于视口内，调用 focus_node_if_outside_viewport 不应移动画布。
    let initial_pan = views.state.borrow().canvas.pan;
    assert!(!views.focus_node_if_outside_viewport(node));
    assert_eq!(views.state.borrow().canvas.pan, initial_pan);
    assert!(!views.pan_inertia_active());

    // 将画布放大并平移，使节点完全移出当前视口。
    assert!(views.set_zoom_factor(2.0));
    views.state.borrow_mut().canvas.pan = Vec2::new(-500., -400.);
    let offscreen_pan = views.state.borrow().canvas.pan;

    assert!(views.focus_node_if_outside_viewport(node));
    assert!(views.pan_inertia_active());

    // 推进帧循环，验证画布单调平滑地缓动到节点居中位置并自然停止。
    let mut prev_dist = f32::INFINITY;
    let target = views.state.borrow().canvas.pan_target.expect("pan_target set");
    let mut settled = false;
    for _ in 0..180 {
        let active = views.tick_pan_inertia(1. / 60.);
        let cur = views.state.borrow().canvas.pan;
        let dist = (cur - target).length();
        assert!(
            dist <= prev_dist + 0.001,
            "focus ease should move monotonically toward target without overshoot"
        );
        prev_dist = dist;
        if !active {
            settled = true;
            break;
        }
    }
    assert!(settled, "focus ease must settle within 3 seconds");
    assert!(!views.pan_inertia_active());

    let final_pan = views.state.borrow().canvas.pan;
    assert_ne!(final_pan, offscreen_pan);
    assert!((final_pan - target).length() < 0.01);

    // 到位后节点中心应位于可用画布视口中心（扣除 24px 标尺）。
    let (node_center, zoom) = {
        let s = views.state.borrow();
        let bounds = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&node].actual_bounds;
        ((bounds.min + bounds.max) * 0.5, s.canvas.zoom)
    };
    let screen_center = final_pan + node_center * zoom;
    let viewport_center = (Vec2::splat(24.) + size) * 0.5;
    assert!(
        (screen_center - viewport_center).length() < 0.5,
        "node should be centered in usable viewport: {screen_center:?} vs {viewport_center:?}"
    );
}

#[test]
fn manual_pan_cancels_in_flight_focus_ease() {
    let (views, mut scene, node) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());

    assert!(views.set_zoom_factor(2.0));
    views.state.borrow_mut().canvas.pan = Vec2::new(-500., -400.);
    assert!(views.focus_node_if_outside_viewport(node));
    assert!(views.tick_pan_inertia(1. / 60.));
    assert!(views.state.borrow().canvas.pan_target.is_some());

    // 用户手动平移画布应立即取消进行中的自动居中缓动。
    assert!(views.pan_canvas_by(Vec2::new(10., 0.)));
    assert!(views.state.borrow().canvas.pan_target.is_none());
}


