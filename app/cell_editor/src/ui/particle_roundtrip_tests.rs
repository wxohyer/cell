use super::*;
use crate::ui::{
    scene_drop_tests::drag_asset_to_effect, scene_tests::particle_acceptance_tests::*,
};
use asset_preview::particle_editor::ParticleSelection;
use cell_3d::effects::{
    CollisionResponse, EffectResourceSource, EffectTransform, FireForceField, FireObjectKind,
    ForceEmitter, ResourceKind, ops::ColliderPrimitive,
};

fn wait(app: &mut CellEditor, step: &str, check: impl Fn(&EffectAsset) -> bool) {
    wait_for(app, step, 25, check);
}

fn wait_for(app: &mut CellEditor, step: &str, seconds: u64, check: impl Fn(&EffectAsset) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    loop {
        pump(app);
        let panel = &app.particle_workbench.inspector;
        let view = app.editor_documents.active_effect().unwrap();
        if let Some((_, _, a)) = panel.spatial_edit_source()
            && check(a)
            && view.particle_preview_asset() == Some(a)
        {
            eprintln!(
                "passed {step}: {} resources, {} paths, {} systems",
                a.resources.len(),
                a.paths.len(),
                a.systems.len()
            );
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timeout {step}: status {}, writable {}, draft {:?}, preview {:?}",
            view.particle_status_summary(),
            panel.is_writable(),
            panel
                .draft()
                .map(|a| (&a.resources, a.paths.len(), a.systems.len())),
            view.particle_preview_asset().map(|a| a.resources.len())
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn translate(
    app: &mut CellEditor,
    asset: db::AssetId,
    selection: ParticleSelection,
    position: [f64; 3],
) {
    edit_pose(app, asset, selection, |pose| pose.translation = position);
}

fn edit_pose(
    app: &mut CellEditor,
    asset: db::AssetId,
    selection: ParticleSelection,
    edit: impl FnOnce(&mut EffectTransform),
) {
    let panel = &mut app.particle_workbench.inspector;
    panel.set_selected(&mut app.declarative, selection);
    let (version, lease, a) = panel.spatial_edit_source().unwrap();
    let target = panel.transform_target(a).unwrap();
    let mut next = a.clone();
    let (mut pose, _) = target.pose(a).unwrap();
    edit(&mut pose);
    assert!(target.write_pose(&mut next, pose));
    let decision = panel
        .submit_spatial_edit(&mut app.declarative, version, lease, &next)
        .unwrap()
        .unwrap();
    app.dispatch_particle_author_decision(asset, decision);
    wait(app, "object transform", |a| a == &next);
}

fn edit_native_path(app: &mut CellEditor, effect: db::AssetId, index: usize, is_nurbs: bool) {
    use cell_3d::parametric::SplineType;
    let selection = ParticleSelection::Path(index);
    let panel = &mut app.particle_workbench.inspector;
    panel.set_selected(&mut app.declarative, selection.clone());
    let original = panel.draft().unwrap().paths[index].clone();
    assert!(!panel.path_edit_mode());
    assert!(original.render.is_none());
    let spline = &original.curve.as_ref().unwrap().splines[0];
    assert_eq!(
        spline.spline_type,
        if is_nurbs {
            SplineType::Nurbs
        } else {
            SplineType::Bezier
        }
    );
    assert_eq!(spline.point_count(), if is_nurbs { 5 } else { 2 });
    assert_eq!(
        panel.transform_target(panel.draft().unwrap()),
        Some(ParticleTransformTarget::Path(original.id.clone()))
    );
    let object_position = if is_nurbs {
        [0.5, 0.125, -0.25]
    } else {
        [0.25, 0.5, 0.75]
    };
    translate(app, effect, selection.clone(), object_position);
    let panel = &mut app.particle_workbench.inspector;
    let moved = &panel.draft().unwrap().paths[index];
    assert_eq!(moved.transform.translation, object_position);
    assert_eq!(moved.curve, original.curve);
    assert_eq!(moved.segments, original.segments);

    panel.set_selected(&mut app.declarative, selection.clone());
    assert!(panel.toggle_path_edit_mode(&mut app.declarative));
    assert!(panel.path_edit_mode());
    let point = if is_nurbs { 2 } else { 1 };
    panel.select_path_point(&mut app.declarative, point, 0);
    assert_eq!(
        panel.transform_target(panel.draft().unwrap()),
        Some(ParticleTransformTarget::PathPoint {
            path: original.id.clone(),
            segment: point,
            point: 0
        })
    );
    assert!(!panel.has_unconfirmed_draft());
    // Drive the same gesture stream as ImageViewport and cancel it before
    // committing a known local position through the command path below.
    let (version, lease, def) = panel.spatial_edit_source().unwrap();
    let handle = panel
        .transform_target(def)
        .unwrap()
        .active_handle(def)
        .unwrap();
    let def = def.clone();
    let size = app.particle_viewport_size(lease.owner).unwrap();
    let camera = app
        .editor_documents
        .active_effect()
        .unwrap()
        .particle_transform_camera(version, size)
        .unwrap();
    let geo = ParticleTransformTarget::curve_geometry(&def, index, camera, size)
        .unwrap()
        .with_curve_controls(true);
    let position = geo.handle_pixel(handle).unwrap();
    let button = eui::PointerButton::Primary;
    for gesture in [
        ImageViewportGestureAction::Begin { button, position },
        ImageViewportGestureAction::Update {
            button,
            position: position + Vec2::new(9., -5.),
        },
    ] {
        assert!(app.handle_particle_viewport_action(effect, &gesture.to_ui(lease.owner)));
    }
    assert_ne!(
        app.particle_workbench
            .spatial_draft
            .as_ref()
            .unwrap()
            .definition,
        def
    );
    assert_eq!(app.particle_workbench.inspector.draft(), Some(&def));
    assert!(app.handle_particle_viewport_action(
        effect,
        &ImageViewportGestureAction::Cancel.to_ui(lease.owner)
    ));
    assert!(app.particle_workbench.spatial_draft.is_none());
    assert_eq!(
        app.particle_workbench
            .inspector
            .spatial_edit_source()
            .unwrap()
            .0,
        version
    );
    let moved_pointer = position + Vec2::new(9., -5.);
    for gesture in [
        ImageViewportGestureAction::Begin { button, position },
        ImageViewportGestureAction::Update {
            button,
            position: moved_pointer,
        },
    ] {
        assert!(app.handle_particle_viewport_action(effect, &gesture.to_ui(lease.owner)));
    }
    let moved = app
        .particle_workbench
        .spatial_draft
        .as_ref()
        .unwrap()
        .definition
        .clone();
    assert_ne!(moved, def);
    assert!(
        app.handle_particle_viewport_action(
            effect,
            &ImageViewportGestureAction::End {
                button,
                position: moved_pointer
            }
            .to_ui(lease.owner),
        )
    );
    wait(app, "viewport control-point move", |asset| asset == &moved);
    let panel = &app.particle_workbench.inspector;
    assert!(panel.path_edit_mode());
    assert!(matches!(panel.transform_target(panel.draft().unwrap()),
        Some(ParticleTransformTarget::PathPoint { segment, point: 0, .. }) if segment == point));

    let local_position = if is_nurbs {
        [0., 0.25, 0.125]
    } else {
        [1., 0.25, 0.125]
    };
    translate(app, effect, selection, local_position);
    let panel = &app.particle_workbench.inspector;
    assert!(panel.path_edit_mode());
    assert!(
        matches!(panel.transform_target(panel.draft().unwrap()),Some(ParticleTransformTarget::PathPoint{segment,point:0,..}) if segment==point)
    );
    let after = &panel.draft().unwrap().paths[index];
    assert_eq!(after.id, original.id);
    assert_eq!(after.transform.translation, object_position);
    assert_ne!(after.segments, original.segments);
    let changed = &after.curve.as_ref().unwrap().splines[0];
    assert_eq!(changed.point_ids(), spline.point_ids());
    if is_nurbs {
        assert_eq!(changed.points[point].xyz(), local_position);
        assert_eq!(changed.points[point].co[3], spline.points[point].co[3]);
    } else {
        assert_eq!(changed.bezier_points[point].co, local_position);
        assert_eq!(changed.bezier_points[point].handle_left, [0., 0.25, 0.125]);
    }

    let accepted = panel.draft().unwrap().clone();
    let spline = &accepted.paths[index].curve.as_ref().unwrap().splines[0];
    let count = spline.point_count();
    let panel = &mut app.particle_workbench.inspector;
    panel.select_path_point(&mut app.declarative, count - 1, 0);
    let (version, lease, definition) = panel.spatial_edit_source().unwrap();
    let handle = panel
        .transform_target(definition)
        .unwrap()
        .active_handle(definition)
        .unwrap();
    let size = app.particle_viewport_size(lease.owner).unwrap();
    let camera = app
        .editor_documents
        .active_effect()
        .unwrap()
        .particle_transform_camera(version, size)
        .unwrap();
    let position = ParticleTransformTarget::curve_geometry(&accepted, index, camera, size)
        .unwrap()
        .with_curve_controls(true)
        .handle_pixel(handle)
        .unwrap();
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(lease.owner);
    // EUI resolves a focus request during the next layout/input frame.
    pump(app);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(lease.owner)
    );
    let press = |app: &mut CellEditor, key| {
        let mut input = input::UiInputCollector::default();
        input.key_input(key, true, false);
        let frame = input.next_frame_with_delta(None, 0.);
        assert!(
            app.handle_particle_curve_shortcuts(&frame),
            "unhandled {:?}, focus {:?}, modal {}, pending {}",
            frame.events(),
            app.declarative.runtime().scene().focused_widget(),
            app.particle_workbench.spatial_draft.is_some(),
            app.project_controller.has_pending_author_operation()
        );
    };
    let hover = |app: &mut CellEditor, point| {
        assert!(app.handle_particle_viewport_action(
            effect,
            &ImageViewportGestureAction::Hover(point).to_ui(lease.owner),
        ));
    };
    let extrude = |app: &mut CellEditor| {
        // A hover without a draft updates the remembered pointer without consuming it.
        app.handle_particle_viewport_action(
            effect,
            &ImageViewportGestureAction::Hover(position).to_ui(lease.owner),
        );
        press(app, input::UiInputKey::Character("e".into()));
        hover(app, position + Vec2::new(24., -13.));
        let candidate = &app
            .particle_workbench
            .spatial_draft
            .as_ref()
            .unwrap()
            .definition;
        let next = &candidate.paths[index].curve.as_ref().unwrap().splines[0];
        assert_eq!(next.point_count(), count + 1);
        assert_eq!(&next.point_ids()[..count], spline.point_ids().as_slice());
        if is_nurbs {
            assert_ne!(next.points[count].xyz(), spline.points[count - 1].xyz());
        } else {
            assert_ne!(
                next.bezier_points[count].co,
                spline.bezier_points[count - 1].co
            );
        }
        assert_eq!(app.particle_workbench.inspector.draft(), Some(&accepted));
        candidate.clone()
    };
    extrude(app);
    press(app, input::UiInputKey::Escape);
    assert!(app.particle_workbench.spatial_draft.is_none());
    assert_eq!(app.particle_workbench.inspector.draft(), Some(&accepted));
    let candidate = extrude(app);
    press(app, input::UiInputKey::Enter);
    wait(app, "shortcut extrusion", |asset| asset == &candidate);
    let panel = &app.particle_workbench.inspector;
    assert_eq!(
        panel.transform_target(panel.draft().unwrap()),
        Some(ParticleTransformTarget::PathPoint {
            path: original.id.clone(),
            segment: count,
            point: 0,
        })
    );
    assert!(panel.path_edit_mode());
    press(app, input::UiInputKey::Tab);
    let panel = &app.particle_workbench.inspector;
    assert!(!panel.path_edit_mode());
    assert_eq!(panel.selected(), &ParticleSelection::Path(index));
    assert_eq!(panel.draft(), Some(&candidate));
}

fn verify_particle_solo(app: &mut CellEditor, model_index: usize) {
    let panel = &app.particle_workbench.inspector;
    let (_, lease, asset) = panel.spatial_edit_source().unwrap();
    let asset = asset.clone();
    let tree = app.particle_workbench.hierarchy.tree_id();
    let model = ParticleSelection::Resource(model_index);
    let curve = ParticleSelection::Path(0);
    let emitter = ParticleSelection::Emitter(0);
    let original = app.particle_workbench.visibility.clone();
    let visibility = &mut app.particle_workbench.visibility;
    visibility
        .hidden_models
        .insert(asset.resources[model_index].id.clone());
    visibility.hidden_paths.insert(asset.paths[0].id.clone());
    let hidden = visibility.clone();
    let slash = |app: &mut CellEditor| {
        let mut input = input::UiInputCollector::default();
        input.key_input(input::UiInputKey::Character("/".into()), true, false);
        assert!(app.handle_particle_curve_shortcuts(&input.next_frame_with_delta(None, 0.)));
    };
    for (focus, selection, other) in [(lease.owner, &model, &curve), (tree, &curve, &model)] {
        app.particle_workbench
            .inspector
            .set_selected(&mut app.declarative, selection.clone());
        app.sync_particle_workbench();
        app.declarative
            .runtime_mut()
            .scene_mut()
            .request_focus(focus);
        pump(app);
        assert_eq!(
            app.declarative.runtime().scene().focused_widget(),
            Some(focus)
        );
        assert!(
            !app.particle_workbench
                .visibility
                .is_visible(selection, selection, &asset)
        );
        assert!(
            app.particle_workbench
                .visibility
                .is_visible(&emitter, selection, &asset)
        );
        slash(app);
        let solo = &app.particle_workbench.visibility;
        assert!(solo.solo);
        assert!(solo.is_visible(selection, selection, &asset));
        assert!(!solo.is_visible(other, selection, &asset));
        assert!(!solo.is_visible(&emitter, selection, &asset));
        slash(app);
        assert_eq!(app.particle_workbench.visibility, hidden);
        assert!(
            !app.particle_workbench
                .visibility
                .is_visible(selection, selection, &asset)
        );
        assert!(
            app.particle_workbench
                .visibility
                .is_visible(&emitter, selection, &asset)
        );
        assert_eq!(app.particle_workbench.inspector.draft(), Some(&asset));
    }
    app.particle_workbench.visibility = original;
    app.sync_particle_workbench();
}

fn select_viewport_resources(app: &mut CellEditor, asset: db::AssetId, model_index: usize) {
    use asset_preview::particle_editor::{
        ParticleVisibilityFilter, collider_wire::append_collider_wire,
    };
    use eui_components::{ImageViewportAction, ViewportNavigationAction};
    use render::three_d::{GizmoMesh, ViewportPalette};

    let (version, lease, definition) = app
        .particle_workbench
        .inspector
        .spatial_edit_source()
        .unwrap();
    let definition = definition.clone();
    let size = app.particle_viewport_size(lease.owner).unwrap();
    let frame_selection = |app: &mut CellEditor, selection| {
        app.particle_workbench
            .inspector
            .set_selected(&mut app.declarative, selection);
        app.sync_particle_workbench();
        assert!(
            app.editor_documents
                .active_effect_mut()
                .unwrap()
                .action(
                    &mut app.declarative,
                    &mut app.project_controller,
                    asset,
                    &ViewportNavigationAction::FrameSelection.to_ui(lease.owner),
                )
                .unwrap()
        );
        app.particle_workbench
            .inspector
            .set_selected(&mut app.declarative, ParticleSelection::Global);
        app.sync_particle_workbench();
    };
    let activate = |app: &mut CellEditor, position, expected| {
        assert!(!app.particle_workbench.inspector.path_edit_mode());
        assert_ne!(app.particle_workbench.inspector.selected(), &expected);
        let button = eui::PointerButton::Primary;
        for gesture in [
            ImageViewportGestureAction::Begin { button, position },
            ImageViewportGestureAction::End { button, position },
        ] {
            app.handle_particle_viewport_action(asset, &gesture.to_ui(lease.owner));
        }
        assert!(app.handle_particle_viewport_action(
            asset,
            &ImageViewportAction::Activate(position).to_ui(lease.owner),
        ));
        let panel = &app.particle_workbench.inspector;
        assert_eq!(panel.selected(), &expected);
        assert_eq!(
            panel.transform_target(panel.draft().unwrap()),
            ParticleTransformTarget::selected(&definition, &expected),
        );
        assert_eq!(panel.draft(), Some(&definition));
    };
    let model = ParticleSelection::Resource(model_index);
    frame_selection(app, model.clone());
    let preview = app.editor_documents.active_effect().unwrap();
    let point = [0., -0.08, 0.08, -0.16, 0.16]
        .into_iter()
        .flat_map(|y| [0., -0.08, 0.08, -0.16, 0.16].map(move |x| Vec2::new(x, y)))
        .map(|offset| Vec2::new(size.x * (0.5 + offset.x), size.y * (0.5 + offset.y)))
        .find(|&point| {
            preview.pick_particle_model(point, size) == Some(model_index)
                && preview.pick_particle_resource(point, size) == Some(model.clone())
        })
        .expect("a projected point on the framed reference model");
    activate(app, point, model);

    let collider = ParticleSelection::Collider(0);
    frame_selection(app, collider.clone());
    let preview = app.editor_documents.active_effect().unwrap();
    let camera = preview.particle_transform_camera(version, size).unwrap();
    let mut mesh = GizmoMesh::default();
    append_collider_wire(
        &mut mesh,
        &definition,
        &ParticleSelection::Global,
        &ParticleVisibilityFilter::default(),
        camera,
        size,
        ViewportPalette::default(),
    );
    let point = mesh
        .vertices
        .chunks_exact(6)
        .map(|line| {
            let a = line[0].position;
            let b = line[2].position;
            Vec2::new((a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5)
        })
        .find(|&point| preview.pick_particle_resource(point, size) == Some(collider.clone()))
        .expect("a projected point on a visible collider edge");
    activate(app, point, collider.clone());

    let tree = app.particle_workbench.hierarchy.tree_id();
    for focus in [tree, lease.owner] {
        app.particle_workbench
            .inspector
            .set_selected(&mut app.declarative, collider.clone());
        app.declarative
            .runtime_mut()
            .scene_mut()
            .request_focus(focus);
        pump(app);
        assert_eq!(
            app.declarative.runtime().scene().focused_widget(),
            Some(focus)
        );
        assert!(app.handle_particle_delete());
        let panel = &mut app.particle_workbench.inspector;
        let draft = panel.draft().unwrap();
        assert_eq!(draft.colliders.len(), definition.colliders.len() - 1);
        assert!(
            draft
                .colliders
                .iter()
                .all(|item| item.id != definition.colliders[0].id)
        );
        assert!(panel.undo(&mut app.declarative));
        assert_eq!(panel.draft(), Some(&definition));
        app.sync_particle_workbench();
    }
}

fn model_animation_options(
    app: &mut CellEditor,
    model_index: usize,
) -> (
    eui::WidgetId,
    Vec<eui::widgets::SelectOption>,
    Option<usize>,
) {
    let panel = &mut app.particle_workbench.inspector;
    panel.set_selected(
        &mut app.declarative,
        ParticleSelection::Resource(model_index),
    );
    let widget = panel.model_animation_select();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        pump(app);
        let options = app
            .declarative
            .runtime()
            .scene()
            .with_widget(widget, |widget| {
                let select = widget
                    .as_any()
                    .downcast_ref::<eui::widgets::Select>()
                    .unwrap();
                (select.options().to_vec(), select.selected())
            });
        if let Some((options, selected)) = options
            && options.len() > 1
        {
            let mut labels: Vec<_> = options[1..].iter().map(|option| option.label()).collect();
            labels.sort_unstable();
            assert_eq!(
                labels,
                ["Compression", "Cycle_720", "Exhaust", "Intake", "Power"]
            );
            return (widget, options, selected);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "imported engine animation options did not load"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn select_model_animation(app: &mut CellEditor, effect: db::AssetId, model_index: usize) {
    let (widget, options, selected) = model_animation_options(app, model_index);
    assert_eq!(selected, Some(0));
    let accepted = app.particle_workbench.inspector.draft().unwrap();
    assert!(accepted.resources[model_index].preview_animation.is_none());
    let index = options
        .iter()
        .position(|option| option.label() == "Power")
        .unwrap();
    assert!(app.handle_particle_workbench_action(
        &UiAction::new(widget, eui::UiActionKind::SelectionChanged).with_value(
            eui::UiActionValue::Selection {
                index,
                key: Some(eui::UiSelectionKey::Text(options[index].value().to_owned())),
            },
        ),
    ));
    let panel = &mut app.particle_workbench.inspector;
    let clip = panel.draft().unwrap().resources[model_index]
        .preview_animation
        .expect("the model references the selected animation");
    assert!(clip.revision.is_some());
    assert!(panel.has_unconfirmed_draft());
    let decision = panel.apply(&mut app.declarative).unwrap();
    app.dispatch_particle_author_decision(effect, decision);
    wait_for(app, "selected engine animation", 60, |asset| {
        asset.resources[model_index].preview_animation == Some(clip)
    });
}

#[test]
#[ignore = "requires CELL_FX_QA_GLB pointing to the five-clip engine; creates an isolated native acceptance project"]
fn particle_acceptance_engine() {
    let (path, mut app, model, texture, effect) = fresh_effect_project();
    wait(&mut app, "fresh", |_| true);
    verify_overlay_menu(&mut app);
    let contains = |a: &EffectAsset, id| {
        a.resources.iter().any(
            |r| matches!(&r.source,EffectResourceSource::Asset(reference) if reference.asset==id),
        )
    };
    drag_asset_to_effect(&mut app, model, "view");
    wait_for(&mut app, "model", 60, |a| contains(a, model));
    let model_index = app
        .particle_workbench
        .inspector
        .draft()
        .unwrap()
        .resources
        .iter()
        .position(|r| r.kind == ResourceKind::Model)
        .unwrap();
    drag_asset_to_effect(&mut app, model, "group:models");
    assert_eq!(
        app.particle_workbench.inspector.selected(),
        &ParticleSelection::Resource(model_index)
    );
    translate(
        &mut app,
        effect,
        ParticleSelection::Resource(model_index),
        [0.125, 0.25, 0.75],
    );
    drag_asset_to_effect(&mut app, texture, "group:textures");
    wait(&mut app, "texture", |a| contains(a, texture));
    let panel = &mut app.particle_workbench.inspector;
    let ti=panel.draft().unwrap().resources.iter().position(|r|matches!(&r.source,EffectResourceSource::Asset(reference) if reference.asset==texture)).unwrap();
    panel.set_selected(&mut app.declarative, ParticleSelection::Resource(ti));
    app.sync_particle_workbench();
    pump(&mut app);
    assert!(
        app.editor_documents
            .active_effect()
            .unwrap()
            .texture_preview_image()
            .is_some()
    );
    let panel = &mut app.particle_workbench.inspector;
    for is_nurbs in [false, true] {
        assert!(panel.add_scene_path(&mut app.declarative, is_nurbs));
        assert!(!panel.path_edit_mode());
    }
    let systems = panel.draft().unwrap().systems.clone();
    for (index, kind) in ColliderPrimitive::ALL.into_iter().enumerate() {
        assert!(panel.create_collider(&mut app.declarative, kind));
        assert_eq!(panel.selected(), &ParticleSelection::Collider(index));
    }
    assert!(panel.add_anchor(&mut app.declarative));
    let anchor = panel.selected().clone();
    let ParticleSelection::Anchor(anchor_index) = anchor else {
        panic!("new anchor must be selected");
    };
    assert!(panel.create_force(&mut app.declarative, 2));
    let field = panel.selected().clone();
    assert_eq!(panel.draft().unwrap().systems, systems);
    assert!(panel.draft().unwrap().force_fields[0].emitters.is_empty());
    panel.set_selected(&mut app.declarative, ParticleSelection::Emitter(0));
    let cb = panel.force_checkbox(0).unwrap();
    for checked in [true, false, true] {
        panel.action(
            &mut app.declarative,
            &UiAction::new(cb, eui::UiActionKind::ValueChanged)
                .with_value(eui::UiActionValue::Bool(checked)),
        );
        assert_eq!(
            panel.draft().unwrap().force_fields[0].emitters.len(),
            usize::from(checked)
        );
    }
    let emitter = ForceEmitter::Particle(panel.draft().unwrap().emitter(0).unwrap().id.clone());
    let bindings = |asset: &EffectAsset| [0, 1, 2].map(|i| asset.collider_selected(i, &emitter));
    assert_eq!(bindings(panel.draft().unwrap()), [false; 3]);
    for (index, checked, expected) in [
        (0, true, [true, false, false]),
        (1, true, [true, true, false]),
        (2, true, [true, true, true]),
        (0, false, [false, true, true]),
    ] {
        let checkbox = panel.collider_checkbox(index).unwrap();
        panel.action(
            &mut app.declarative,
            &UiAction::new(checkbox, eui::UiActionKind::ValueChanged)
                .with_value(eui::UiActionValue::Bool(checked)),
        );
        assert_eq!(bindings(panel.draft().unwrap()), expected);
    }
    assert_eq!(panel.draft().unwrap().systems, systems);
    let response = panel.collision_response_select().unwrap();
    let bounce_option = app
        .declarative
        .runtime()
        .scene()
        .with_widget(response, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::widgets::Select>()
                .unwrap()
                .options()[0]
                .value()
                .to_owned()
        })
        .unwrap();
    panel.action(
        &mut app.declarative,
        &UiAction::new(response, eui::UiActionKind::SelectionChanged).with_value(
            eui::UiActionValue::Selection {
                index: 0,
                key: Some(eui::UiSelectionKey::Text(bounce_option)),
            },
        ),
    );
    let draft = panel.draft().unwrap();
    assert_eq!(
        draft.emitter(0).unwrap().collision.response,
        CollisionResponse::Bounce
    );
    let systems = draft.systems.clone();
    let decision = panel.apply(&mut app.declarative).unwrap();
    app.dispatch_particle_author_decision(effect, decision);
    wait(
        &mut app,
        "create paths, colliders, anchor and vortex",
        |a| {
            a.paths.len() == 2
                && a.colliders.len() == 3
                && a.anchors.get(anchor_index).is_some()
                && bindings(a) == [false, true, true]
                && a.force_fields.len() == 1
                && a.systems == systems
        },
    );
    edit_native_path(&mut app, effect, 0, false);
    edit_native_path(&mut app, effect, 1, true);
    translate(&mut app, effect, field.clone(), [1., 2., 3.]);
    translate(
        &mut app,
        effect,
        ParticleSelection::Collider(0),
        [0.5, 1., 0.25],
    );
    let scale = [1.5, 0.75, 2.];
    let ellipsoid_position = [-0.5, 1., 0.25];
    edit_pose(&mut app, effect, ParticleSelection::Collider(2), |pose| {
        pose.translation = ellipsoid_position;
        pose.scale = scale;
    });
    edit_pose(&mut app, effect, ParticleSelection::Path(0), |pose| {
        pose.scale = scale;
    });
    let anchor_position = [0.5, 0.25, -0.125];
    edit_pose(
        &mut app,
        effect,
        ParticleSelection::Anchor(anchor_index),
        |pose| {
            pose.translation = anchor_position;
            pose.scale = scale;
        },
    );
    let edited = app.particle_workbench.inspector.draft().unwrap().clone();
    use cell_3d::effects::FireColliderShape;
    assert!(
        matches!(&edited.colliders[0].kind,FireObjectKind::Collider(c) if matches!(c.shape,FireColliderShape::Box{..})&&c.position==[0.5,1.,0.25])
    );
    assert!(
        matches!(&edited.colliders[1].kind,FireObjectKind::Collider(c) if matches!(c.shape,FireColliderShape::Sphere{..}))
    );
    let FireObjectKind::Collider(ellipsoid) = &edited.colliders[2].kind else {
        panic!("the third collider must be an ellipsoid");
    };
    assert!(
        matches!(ellipsoid.shape, FireColliderShape::Ellipsoid { radii } if radii.iter().all(|&radius| radius > 0.))
    );
    assert_eq!(ellipsoid.position, ellipsoid_position.map(|v| v as f32));
    assert_eq!(ellipsoid.scale, scale.map(|v| v as f32));
    assert_eq!(edited.paths[0].transform.translation, [0.25, 0.5, 0.75]);
    assert_eq!(edited.paths[0].transform.scale, scale);
    let anchor_pose = edited.anchors[anchor_index].preview_transform;
    assert_eq!(anchor_pose.translation, anchor_position);
    assert_eq!(anchor_pose.scale, scale);
    assert_eq!(edited.paths[1].transform.translation, [0.5, 0.125, -0.25]);
    let ParticleSelection::Force(i) = field else {
        panic!()
    };
    assert!(
        matches!(&edited.force_fields[i].object.kind, FireObjectKind::Force(f) if matches!(f.field,FireForceField::Vortex{center:[1.,2.,3.],..}))
    );
    assert_eq!(
        edited
            .resources
            .iter()
            .filter(|r| r.kind == ResourceKind::Model)
            .count(),
        1
    );
    verify_particle_solo(&mut app, model_index);
    select_viewport_resources(&mut app, effect, model_index);
    select_model_animation(&mut app, effect, model_index);
    let edited = app.particle_workbench.inspector.draft().unwrap().clone();
    save(&mut app);
    drop(app);
    let mut app = reopen_effect_project(&path, effect);
    wait(&mut app, "reopen exact author and preview", |a| {
        a == &edited
    });
    let (_, options, selected) = model_animation_options(&mut app, model_index);
    assert_eq!(options[selected.unwrap()].label(), "Power");
    let reopened = app.particle_workbench.inspector.draft().unwrap();
    assert_eq!(bindings(reopened), [false, true, true]);
    assert_eq!(
        reopened.emitter(0).unwrap().collision.response,
        CollisionResponse::Bounce
    );
    assert_eq!(
        reopened.paths[0].curve.as_ref().unwrap().splines[0].point_count(),
        3
    );
    assert_eq!(
        reopened.paths[1].curve.as_ref().unwrap().splines[0].point_count(),
        6
    );
    app.particle_workbench
        .inspector
        .set_selected(&mut app.declarative, ParticleSelection::Resource(ti));
    app.sync_particle_workbench();
    pump(&mut app);
    assert!(
        app.editor_documents
            .active_effect()
            .unwrap()
            .texture_preview_image()
            .is_some()
    );
}

fn verify_overlay_menu(app: &mut CellEditor) {
    use eui_winit::EuiApplication;
    let toolbar = app.editor_titlebar.as_ref().unwrap().0;
    let scene = app.declarative.runtime().scene();
    let id = scene
        .with_widget(toolbar, |w| {
            w.as_any()
                .downcast_ref::<crate::titlebar_toolbar::TitlebarToolbar>()
                .unwrap()
                .action_id(PrimaryAction::ParticleOptions)
                .unwrap()
        })
        .unwrap();
    let button = scene.with_widget(id, |w| w.bounds()).unwrap();
    let click = |app: &mut CellEditor, point: Vec2| {
        let mut input = input::UiInputCollector::default();
        input.pointer_moved(point);
        let size = Vec2::new(1440., 1000.);
        for down in [true, false] {
            if down {
                input.primary_pressed();
            } else {
                input.primary_released();
            }
            let frame = app.update(&input.next_frame_with_delta(None, 0.), size);
            app.process_frame(frame, size);
        }
        pump(app);
    };
    let popup = |app: &CellEditor| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |w| {
                w.as_overlay()
                    .unwrap()
                    .overlay_descriptor()
                    .map(|d| d.bounds)
            })
            .unwrap()
    };
    click(app, (button.min + button.max) * 0.5);
    let bounds = popup(app).expect("overlay options open");
    let style = eui::MenuStyle::from_theme(&eui::Theme::default());
    let mut expected = [true, true, false, true];
    let state = app
        .editor_documents
        .active_effect()
        .unwrap()
        .particle_toolbar_state();
    assert_eq!(
        [state.ground, state.floor, state.shadows, state.axes],
        expected
    );
    for index in [0, 1, 2, 3, 1, 2, 3, 0] {
        let y = style.padding.y
            + style.item_height * 0.5
            + index as f32 * (style.item_height + style.item_spacing);
        click(app, bounds.min + Vec2::new(42., y));
        expected[index] = !expected[index];
        let state = app
            .editor_documents
            .active_effect()
            .unwrap()
            .particle_toolbar_state();
        assert_eq!(
            [state.ground, state.floor, state.shadows, state.axes],
            expected
        );
        assert!(
            popup(app).is_some(),
            "toggling a layer leaves the menu open"
        );
    }
    click(app, bounds.min - Vec2::new(20., 0.));
    assert!(popup(app).is_none());
    eprintln!("passed independent grid, floor, shadow and axis toggles");
}

#[test]
#[ignore = "profiling benchmark for Effect Editor cold-open and hot-switch"]
fn effect_editor_cold_and_hot_switch_profile() {
    use crate::ui::{EuiApplication, InspectorOwner, PlatformCapabilities, ProjectExplorerAction};
    use eui_winit::PlatformKind;
    use std::time::Instant;
    const QA_SIZE: Vec2 = Vec2::new(1440., 1000.);

    fn settle(
        app: &mut CellEditor,
        initial: Option<crate::project_controller::ProjectControllerOutcome>,
    ) {
        if let Some(outcome) = initial {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        let deadline = Instant::now() + std::time::Duration::from_secs(30);
        let pending = |app: &CellEditor| {
            app.project_controller.has_pending_operation()
                || app.project_controller.has_pending_author_operation()
                || app.project_controller.has_pending_publication()
                || app.project_controller.document_work_pending_for_test()
        };
        loop {
            let mut progressed = false;
            while let Some(outcome) = app.project_controller.poll_async_without_publication() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
                progressed = true;
            }
            while let Some(outcome) = app.project_controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
                progressed = true;
            }
            if !pending(app) && !progressed {
                break;
            }
            assert!(Instant::now() < deadline, "settle timeout");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    // 1. Setup a project with the real engine model + a rich Effect asset.
    let (path, mut app, model, _texture, effect) = fresh_effect_project();

    // Wait until effect author snapshot is ready, then attach the petrol engine model.
    wait(&mut app, "initial_effect", |_| true);
    drag_asset_to_effect(&mut app, model, "view");
    wait(&mut app, "attach_engine", |a| !a.resources.is_empty());

    // Add a Fire system and Fluid system and Force so the Effect is realistic & rich!
    // Save the project.
    save(&mut app);
    drop(app);

    // 2. Measure fresh CellEditor cold open of the Effect document WITH engine model!
    let t_new = Instant::now();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_product_user_state_provider_for_test(path.parent().unwrap().join("user-state"));
    let editor_new_ms = t_new.elapsed().as_secs_f64() * 1000.0;

    let t_proj = Instant::now();
    let opened_proj = app.project_controller.open_project_path_with_access(
        &path,
        "FX Profile",
        cell_project::ProjectAccessMode::Writable,
    );
    settle(&mut app, Some(opened_proj));
    let open_proj_ms = t_proj.elapsed().as_secs_f64() * 1000.0;

    // Warm up two frames before opening Effect (user already in project).
    pump(&mut app);
    pump(&mut app);

    let t_cold = Instant::now();
    let opened = app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: effect.to_string(),
        },
    );
    let t_settle = Instant::now();
    settle(&mut app, Some(opened));
    let cold_settle_ms = t_settle.elapsed().as_secs_f64() * 1000.0;

    app.inspector_owner = InspectorOwner::Editor;
    let t_upd1 = Instant::now();
    let frame1 = app.update(&Default::default(), QA_SIZE);
    let cold_upd1_ms = t_upd1.elapsed().as_secs_f64() * 1000.0;
    let tim1 = frame1.timings;

    let t_proc1 = Instant::now();
    app.process_frame(frame1, QA_SIZE);
    let cold_proc1_ms = t_proc1.elapsed().as_secs_f64() * 1000.0;

    let t_upd2 = Instant::now();
    let frame2 = app.update(&Default::default(), QA_SIZE);
    let cold_upd2_ms = t_upd2.elapsed().as_secs_f64() * 1000.0;
    let tim2 = frame2.timings;
    app.process_frame(frame2, QA_SIZE);
    let cold_total_ms = t_cold.elapsed().as_secs_f64() * 1000.0;

    eprintln!("=== PROFILE: COLD OPEN WITH ENGINE MODEL ===");
    eprintln!("CellEditor::new: {editor_new_ms:.2} ms | open_project: {open_proj_ms:.2} ms");
    eprintln!("cold_open total (open+settle+2 frames): {cold_total_ms:.2} ms");
    eprintln!("  settle: {cold_settle_ms:.2} ms");
    eprintln!(
        "  update1: {cold_upd1_ms:.2} ms (layout={:.2}ms inter={:.2}ms mesh={:.2}ms nodes={} adv={} passes={} mesh_rebuilt={})",
        tim1.layout.as_secs_f64() * 1000.0,
        tim1.interaction.as_secs_f64() * 1000.0,
        tim1.mesh.as_secs_f64() * 1000.0,
        tim1.tree_nodes_visited,
        tim1.widgets_advanced,
        tim1.layout_passes,
        tim1.mesh_rebuilt
    );
    eprintln!("  process_frame1: {cold_proc1_ms:.2} ms");
    eprintln!(
        "  update2: {cold_upd2_ms:.2} ms (layout={:.2}ms inter={:.2}ms mesh={:.2}ms nodes={} adv={} passes={} mesh_rebuilt={})",
        tim2.layout.as_secs_f64() * 1000.0,
        tim2.interaction.as_secs_f64() * 1000.0,
        tim2.mesh.as_secs_f64() * 1000.0,
        tim2.tree_nodes_visited,
        tim2.widgets_advanced,
        tim2.layout_passes,
        tim2.mesh_rebuilt
    );

    // Wait for effect draft to settle.
    wait(&mut app, "cold_reopen_ready", |a| !a.resources.is_empty());

    // 3. Open Model tab so both tabs are open, then measure Hot Switch (Model <-> Effect) 4 times.
    let opened_model = app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: model.to_string(),
        },
    );
    settle(&mut app, Some(opened_model));
    pump(&mut app);
    pump(&mut app);

    eprintln!("=== PROFILE: HOT SWITCH (Model <-> Effect) ===");
    for iter in 0..4 {
        let t_sw = Instant::now();
        let sw_eff = app.project_controller.handle(
            "project",
            ProjectExplorerAction::OpenPinned {
                key: effect.to_string(),
            },
        );
        settle(&mut app, Some(sw_eff));
        let sw_settle_ms = t_sw.elapsed().as_secs_f64() * 1000.0;

        let t_u = Instant::now();
        let f = app.update(&Default::default(), QA_SIZE);
        let sw_upd_ms = t_u.elapsed().as_secs_f64() * 1000.0;
        let tim = f.timings;

        let t_p = Instant::now();
        app.process_frame(f, QA_SIZE);
        let sw_proc_ms = t_p.elapsed().as_secs_f64() * 1000.0;
        let sw_total_ms = t_sw.elapsed().as_secs_f64() * 1000.0;

        eprintln!(
            "  [iter {iter}] -> Effect: total={sw_total_ms:.2}ms settle={sw_settle_ms:.2}ms upd={sw_upd_ms:.2}ms (layout={:.2}ms inter={:.2}ms mesh={:.2}ms nodes={} adv={} passes={}) proc={sw_proc_ms:.2}ms",
            tim.layout.as_secs_f64() * 1000.0,
            tim.interaction.as_secs_f64() * 1000.0,
            tim.mesh.as_secs_f64() * 1000.0,
            tim.tree_nodes_visited,
            tim.widgets_advanced,
            tim.layout_passes
        );

        // Switch Effect -> Model
        let t_back = Instant::now();
        let sw_mod = app.project_controller.handle(
            "project",
            ProjectExplorerAction::OpenPinned {
                key: model.to_string(),
            },
        );
        settle(&mut app, Some(sw_mod));
        let f_m = app.update(&Default::default(), QA_SIZE);
        let tim_m = f_m.timings;
        app.process_frame(f_m, QA_SIZE);
        let back_total_ms = t_back.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "  [iter {iter}] -> Model:  total={back_total_ms:.2}ms (layout={:.2}ms mesh={:.2}ms nodes={})",
            tim_m.layout.as_secs_f64() * 1000.0,
            tim_m.mesh.as_secs_f64() * 1000.0,
            tim_m.tree_nodes_visited
        );
    }

    // 4. Measure Inspector selection switches.
    let sw_eff = app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: effect.to_string(),
        },
    );
    settle(&mut app, Some(sw_eff));
    pump(&mut app);

    let draft = app.particle_workbench.inspector.draft().cloned().unwrap();
    let mut selections = vec![("Global", ParticleSelection::Global)];
    if !draft.systems.is_empty() {
        selections.push(("System0", ParticleSelection::System(0)));
    }
    if !draft.resources.is_empty() {
        selections.push(("Resource0", ParticleSelection::Resource(0)));
    }
    selections.push(("Global2", ParticleSelection::Global));

    eprintln!("=== PROFILE: INSPECTOR SELECTION SWITCH ===");
    for (name, sel) in selections {
        let t_sel = Instant::now();
        app.particle_workbench
            .inspector
            .set_selected(&mut app.declarative, sel);
        let sel_ms = t_sel.elapsed().as_secs_f64() * 1000.0;
        let t_u = Instant::now();
        let f = app.update(&Default::default(), QA_SIZE);
        let upd_ms = t_u.elapsed().as_secs_f64() * 1000.0;
        let tim = f.timings;
        app.process_frame(f, QA_SIZE);
        eprintln!(
            "  select {name}: set_selected={sel_ms:.2}ms upd={upd_ms:.2}ms (layout={:.2}ms mesh={:.2}ms nodes={} passes={})",
            tim.layout.as_secs_f64() * 1000.0,
            tim.mesh.as_secs_f64() * 1000.0,
            tim.tree_nodes_visited,
            tim.layout_passes
        );
    }

    // Clean up temp project dir created by fresh_effect_project
    if let Some(parent) = path.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
}
