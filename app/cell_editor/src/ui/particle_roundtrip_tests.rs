use super::*;
use crate::ui::{
    scene_drop_tests::drag_asset_to_effect, scene_tests::particle_acceptance_tests::*,
};
use asset_preview::particle_editor::ParticleSelection;
use cell_3d::effects::{EffectResourceSource, FireForceField, FireObjectKind, ResourceKind};

fn wait(app: &mut CellEditor, step: &str, check: impl Fn(&EffectAsset) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(25);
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
    let panel = &mut app.particle_workbench.inspector;
    panel.set_selected(&mut app.declarative, selection);
    let (version, lease, a) = panel.spatial_edit_source().unwrap();
    let target = panel.transform_target(a).unwrap();
    let mut next = a.clone();
    let (mut pose, _) = target.pose(a).unwrap();
    pose.translation = position;
    assert!(target.write_pose(&mut next, pose));
    let decision = panel
        .submit_spatial_edit(&mut app.declarative, version, lease, &next)
        .unwrap()
        .unwrap();
    app.dispatch_particle_author_decision(asset, decision);
    wait(app, "move", |a| a == &next);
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
}

#[test]
#[ignore = "requires CELL_FX_QA_GLB; creates an isolated native acceptance project"]
fn particle_acceptance_engine() {
    let (path, mut app, model, texture, effect) = fresh_effect_project();
    wait(&mut app, "fresh", |_| true);
    let contains = |a: &EffectAsset, id| {
        a.resources.iter().any(
            |r| matches!(&r.source,EffectResourceSource::Asset(reference) if reference.asset==id),
        )
    };
    drag_asset_to_effect(&mut app, model, "view");
    wait(&mut app, "model", |a| contains(a, model));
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
    for sphere in [false, true] {
        assert!(panel.create_collider(&mut app.declarative, sphere));
    }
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
    let decision = panel.apply(&mut app.declarative).unwrap();
    app.dispatch_particle_author_decision(effect, decision);
    wait(&mut app, "create Bézier, NURBS Path and vortex", |a| {
        a.paths.len() == 2
            && a.colliders.len() == 2
            && a.force_fields.len() == 1
            && a.systems == systems
    });
    edit_native_path(&mut app, effect, 0, false);
    edit_native_path(&mut app, effect, 1, true);
    translate(&mut app, effect, field.clone(), [1., 2., 3.]);
    translate(
        &mut app,
        effect,
        ParticleSelection::Collider(0),
        [0.5, 1., 0.25],
    );
    let edited = app.particle_workbench.inspector.draft().unwrap().clone();
    use cell_3d::effects::FireColliderShape;
    assert!(
        matches!(&edited.colliders[0].kind,FireObjectKind::Collider(c) if matches!(c.shape,FireColliderShape::Box{..})&&c.position==[0.5,1.,0.25])
    );
    assert!(
        matches!(&edited.colliders[1].kind,FireObjectKind::Collider(c) if matches!(c.shape,FireColliderShape::Sphere{..}))
    );
    assert_eq!(edited.paths[0].transform.translation, [0.25, 0.5, 0.75]);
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
    save(&mut app);
    drop(app);
    let mut app = reopen_effect_project(&path, effect);
    wait(&mut app, "reopen exact author and preview", |a| {
        a == &edited
    });
    let reopened = app.particle_workbench.inspector.draft().unwrap();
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
