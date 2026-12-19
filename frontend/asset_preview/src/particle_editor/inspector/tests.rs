mod fire_motion;

use super::super::{hierarchy::FireObjectType, tests::inspector_fixture};
use super::system_panel::Control;
use super::*;
use TransformField::{Position, Rotation, Scale};
use cell_3d::effects::{FireColliderShape, FireForceField, FireObjectKind, FirePreset};
use cell_id::{IdGeneratorExt, SystemIdGenerator};

fn inspector() -> (DeclarativeUi, ParticleInspector) {
    let (mut ui, mut inspector, author, lease) = inspector_fixture();
    inspector.sync(
        &mut ui,
        Some(EffectAuthorFrame {
            project: author.project,
            asset: author.asset,
            project_revision: author.project_revision,
            lease,
            author: Some(&author),
            writable: true,
            pending: false,
            unknown: None,
            error: None,
        }),
    );
    assert!(!inspector.has_unconfirmed_draft());
    (ui, inspector)
}

fn control(panel: &ParticleInspector, control: Control) -> WidgetId {
    panel
        .systems
        .controls
        .iter()
        .find(|(key, _)| *key == control)
        .unwrap()
        .1
}

fn option(panel: &ParticleInspector, source: WidgetId, index: usize) -> UiAction {
    UiAction::new(source, UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {
        index,
        key: Some(UiSelectionKey::Text(format!(
            "{}:{index}",
            panel.option_generation
        ))),
    })
}

fn select(ui: &mut DeclarativeUi, panel: &mut ParticleInspector, key: Control, index: usize) {
    panel.action(ui, &option(panel, control(panel, key), index));
}

fn number(
    ui: &mut DeclarativeUi,
    panel: &mut ParticleInspector,
    key: FireField,
    axis: usize,
    value: f64,
) {
    edit_field(ui, panel, NumField::Fire(key, axis), value);
}

fn edit_field(ui: &mut DeclarativeUi, panel: &mut ParticleInspector, field: NumField, value: f64) {
    let source = panel.number_widget(field);
    panel.action(ui, &UiAction::new(source, UiActionKind::EditStarted));
    panel.action(
        ui,
        &UiAction::new(source, UiActionKind::EditConfirmed)
            .with_value(UiActionValue::Number(value)),
    );
}

#[test]
fn interrupted_field_restores_only_its_own_edit_and_retires_late_confirmation() {
    let (mut ui, mut panel) = inspector();
    let baseline = panel.draft().unwrap().clone();
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    let staged = panel.draft().unwrap().clone();
    let id = panel.number_widget(NumField::Fire(FireField::Buoyancy, 0));
    panel.action(&mut ui, &UiAction::new(id, UiActionKind::EditStarted));
    panel.action(
        &mut ui,
        &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(17.)),
    );
    assert_ne!(panel.draft(), Some(&staged));
    panel.interrupt_input(&mut ui);
    panel.action(
        &mut ui,
        &UiAction::new(id, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(18.)),
    );
    panel.interrupt_input(&mut ui);
    assert_eq!(panel.draft(), Some(&staged));
    assert_eq!(panel.selected(), &ParticleSelection::System(1));
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&baseline));
    assert!(panel.redo(&mut ui));
    assert_eq!(panel.draft(), Some(&staged));
}

#[test]
fn mixed_system_edits_preview_cancel_and_submit_once() {
    let (mut ui, mut panel) = inspector();
    let original = panel.draft().unwrap().clone();
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    let added = panel.draft().unwrap().clone();
    assert_eq!(panel.selected(), &ParticleSelection::System(1));
    let source = panel.number_widget(NumField::Fire(FireField::Buoyancy, 0));
    panel.action(&mut ui, &UiAction::new(source, UiActionKind::EditStarted));
    for value in [1., 2., 3.] {
        panel.action(
            &mut ui,
            &UiAction::new(source, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(value)),
        );
        assert_eq!(
            panel.preview_candidate().unwrap().2.systems[1]
                .fire()
                .unwrap()
                .motion
                .buoyancy,
            value as f32
        );
    }
    panel.action(&mut ui, &UiAction::new(source, UiActionKind::EditCancelled));
    assert_eq!(panel.draft(), Some(&added));
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&original));
    assert!(panel.redo(&mut ui));
    panel.set_selected(&mut ui, ParticleSelection::System(1));
    number(&mut ui, &mut panel, FireField::Brightness, 0, 3.);
    number(&mut ui, &mut panel, FireField::SmokeColor, 1, 0.25);
    select(&mut ui, &mut panel, Control::Filter, 2);
    assert!(panel.cancel(&mut ui));
    assert_eq!(panel.draft(), Some(&original));
    assert!(!panel.has_unconfirmed_draft());

    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::ParticleSystem));
    assert!(panel.add_emitter(&mut ui));
    assert_eq!(
        panel.draft().unwrap().systems[2]
            .particles()
            .unwrap()
            .emitters
            .len(),
        2
    );
    panel.set_selected(&mut ui, ParticleSelection::System(1));
    number(&mut ui, &mut panel, FireField::Steps, 0, 256.);
    let Some(EffectAuthorDecision::Apply(request)) = panel.apply(&mut ui) else {
        panic!("apply")
    };
    assert_eq!(request.definition.systems[0], original.systems[0]);
    assert_eq!(
        request.definition.systems[1]
            .fire()
            .unwrap()
            .rendering
            .ray_steps,
        256
    );
    assert!(
        request
            .semantic_request(SystemIdGenerator.generate())
            .is_ok()
    );
    assert!(panel.apply(&mut ui).is_none());
}

#[test]
fn fire_object_fields_and_targets_round_trip_without_retargeting_stale_edits() {
    let (mut ui, mut panel) = inspector();
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    // Older assets can still contain simulation-local forces.
    let ParticleSelection::System(i) = *panel.selected() else {
        panic!("simulation")
    };
    let object = cell_3d::effects::FireObject::new(
        ops::new_local_id("legacy"),
        "局部风",
        FireObjectKind::Force(Default::default()),
    );
    let sim = panel.draft.as_mut().unwrap().systems[i].fire_mut().unwrap();
    let j = cell_3d::effects::fire_object_ops::add(sim, object).unwrap();
    panel.set_selected(&mut ui, ParticleSelection::FireObject(i, j));
    select(&mut ui, &mut panel, Control::Scope, 1);
    select(&mut ui, &mut panel, Control::Target, 0);
    select(&mut ui, &mut panel, Control::ForceKind, 2);
    number(&mut ui, &mut panel, FireField::Lift, 0, -1.);
    let stale = option(&panel, control(&panel, Control::ForceKind), 3);
    panel.set_selected(&mut ui, ParticleSelection::FireObject(i, 0));
    select(&mut ui, &mut panel, Control::EmitterShape, 1);
    number(&mut ui, &mut panel, FireField::Size, 2, 0.75);
    select(&mut ui, &mut panel, Control::Mode, 1);
    number(&mut ui, &mut panel, FireField::BurstHeat, 0, 7.);
    panel.set_selected(&mut ui, ParticleSelection::FireObject(i, j));
    panel.action(&mut ui, &stale);
    let sim = panel.draft().unwrap().systems[i].fire().unwrap();
    let FireObjectKind::Force(f) = &sim.objects[j].kind else {
        panic!("force")
    };
    assert!(matches!(f.field, FireForceField::Vortex {lift, ..} if lift == -1.));
    assert_eq!(f.targets.as_deref(), Some([].as_slice()));
    let FireObjectKind::Emitter(e) = &sim.objects[0].kind else {
        panic!("emitter")
    };
    assert!(e.burst_mode);
    assert_eq!(e.size[2], 0.75);
    assert_eq!(e.burst.charge.heat, 7.);
    assert!(panel.add_fire_object(&mut ui, FireObjectType::Collider));
    let target = panel.object_transform().unwrap();
    assert!(target.can_scale(panel.draft().unwrap()));
    edit_field(&mut ui, &mut panel, NumField::Transform(Scale, 0), 1.5);
    number(&mut ui, &mut panel, FireField::ColliderSize, 1, 4.);
    select(&mut ui, &mut panel, Control::ColliderShape, 1);
    for action in [UiActionKind::ValueChanged, UiActionKind::Submitted] {
        panel.action(
            &mut ui,
            &UiAction::new(panel.systems.name, action)
                .with_value(UiActionValue::Text("挡板".into())),
        );
    }
    let sim = panel.draft().unwrap().systems[i].fire().unwrap();
    let object = sim.objects.last().unwrap();
    assert_eq!(object.name, "挡板");
    let FireObjectKind::Collider(c) = &object.kind else {
        panic!("collider")
    };
    assert_eq!(c.shape, FireColliderShape::Sphere { radius: 2. });
    assert_eq!(c.scale, [1.5, 1., 1.]);
    let before = panel.draft().unwrap().clone();
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.duplicate, UiActionKind::Activated),
    );
    assert_ne!(panel.draft().unwrap(), &before);
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.delete, UiActionKind::Activated),
    );
    assert_eq!(panel.draft(), Some(&before));
    assert!(panel.draft().unwrap().validate_committed().is_ok());
}

#[test]
fn preset_selection_is_view_only_and_confirm_adds_an_independent_system() {
    let (mut ui, mut panel) = inspector();
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    let before = panel.draft().unwrap().clone();
    let index = FirePreset::ALL
        .iter()
        .position(|p| *p == FirePreset::SmallFlame)
        .unwrap();
    panel.action(&mut ui, &option(&panel, panel.systems.preset, index));
    assert_eq!(panel.draft(), Some(&before));
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.add_preset, UiActionKind::Activated),
    );
    let draft = panel.draft().unwrap();
    assert_eq!(draft.systems[..2], before.systems);
    let mut expected = FirePreset::SmallFlame.build();
    expected.anchor = draft.anchors[0].id.clone();
    assert_eq!(draft.systems[2].fire(), Some(&expected));
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&before));
}

#[test]
fn system_changes_preserve_identity_and_discard_unsubmitted_text_on_selection_change() {
    let (mut ui, mut panel) = inspector();
    let original = panel.draft().unwrap().systems[0].clone();
    panel.set_selected(&mut ui, ParticleSelection::System(0));
    let name = panel.systems.name;
    let text = |kind| UiAction::new(name, kind).with_value(UiActionValue::Text("火星".into()));
    panel.action(&mut ui, &text(UiActionKind::ValueChanged));
    assert_eq!(panel.draft().unwrap().systems[0], original);
    panel.action(&mut ui, &text(UiActionKind::Submitted));
    let off = UiAction::new(panel.systems.enabled, UiActionKind::ValueChanged)
        .with_value(UiActionValue::Bool(false));
    panel.action(&mut ui, &off);
    let system = &panel.draft().unwrap().systems[0];
    assert!(!system.enabled);
    assert_eq!(system.id, original.id);
    assert_eq!(system.name, "火星");

    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.duplicate, UiActionKind::Activated),
    );
    assert_eq!(panel.selected(), &ParticleSelection::System(1));
    let copy = panel.draft().unwrap().systems[1].clone();
    assert_ne!(copy.id, original.id);
    assert_ne!(
        copy.particles().unwrap().emitters[0].id,
        original.particles().unwrap().emitters[0].id
    );
    panel.set_selected(&mut ui, ParticleSelection::System(0));
    panel.action(&mut ui, &text(UiActionKind::ValueChanged));
    panel.set_selected(&mut ui, ParticleSelection::System(1));
    panel.action(&mut ui, &text(UiActionKind::Submitted));
    assert_eq!(panel.draft().unwrap().systems[1], copy);
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.delete, UiActionKind::Activated),
    );
    assert_eq!(panel.draft().unwrap().systems.len(), 1);
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft().unwrap().systems[1], copy);
}

#[test]
fn changing_fire_anchor_only_rebinds_the_selected_system() {
    let (mut ui, mut panel) = inspector();
    assert!(panel.add_anchor(&mut ui));
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    let before = panel.draft().unwrap().clone();
    select(&mut ui, &mut panel, Control::Anchor, 1);
    let draft = panel.draft().unwrap();
    assert_eq!(draft.systems[1].fire().unwrap().anchor, draft.anchors[1].id);
    assert_eq!(draft.systems[0], before.systems[0]);
    draft.validate().unwrap();
}

#[test]
fn fluid_edits_share_the_draft_and_submit_once() {
    use FluidField::*;
    use cell_3d::effects::FluidPreset;
    let (mut ui, mut panel) = inspector();
    let original = panel.draft().unwrap().clone();
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FluidSystem));
    let added = panel.draft().unwrap().clone();
    let source = panel.number_widget(NumField::Fluid(Depth));
    panel.action(&mut ui, &UiAction::new(source, UiActionKind::EditStarted));
    for depth in [0.5, 0.8, 1.1] {
        panel.action(
            &mut ui,
            &UiAction::new(source, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(depth)),
        );
        assert_eq!(
            panel.preview_candidate().unwrap().2.systems[1]
                .fluid()
                .unwrap()
                .initial_depth,
            depth as f32
        );
    }
    panel.action(&mut ui, &UiAction::new(source, UiActionKind::EditCancelled));
    assert_eq!(panel.draft(), Some(&added));
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&original));
    assert!(panel.redo(&mut ui));
    assert!(panel.cancel(&mut ui));
    assert_eq!(panel.draft(), Some(&original));

    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FluidSystem));
    let baffle = FluidPreset::ALL
        .iter()
        .position(|p| *p == FluidPreset::Baffle)
        .unwrap();
    panel.action(&mut ui, &option(&panel, panel.systems.fluid.grid, 0));
    let edit = |panel: &mut ParticleInspector, ui: &mut DeclarativeUi, key, value| {
        let id = panel.number_widget(NumField::Fluid(key));
        panel.action(ui, &UiAction::new(id, UiActionKind::EditStarted));
        panel.action(
            ui,
            &UiAction::new(id, UiActionKind::EditConfirmed)
                .with_value(UiActionValue::Number(value)),
        );
    };
    let feedback = UiAction::new(panel.systems.fluid.feedback, UiActionKind::ValueChanged)
        .with_value(UiActionValue::Bool(true));
    panel.action(&mut ui, &feedback);
    assert!(!panel.draft().unwrap().systems[1].fluid().unwrap().feedback);
    edit(&mut panel, &mut ui, Color(0), 0.42);
    panel.action(&mut ui, &option(&panel, panel.systems.fluid.preset, baffle));
    assert!(
        panel.draft().unwrap().systems[1]
            .fluid()
            .unwrap()
            .tracer_count
            > 0
    );
    let stale = option(&panel, panel.systems.fluid.grid, 2);
    for (key, value) in [
        (Depth, 1.),
        (Inflow, 2.),
        (Outflow, 0.5),
        (Force(1), -0.5),
        (Damping, 0.02),
        (Prewarm, 120.),
        (Interval, 240.),
        (Absorption(2), 1.2),
        (Opacity, 0.62),
        (Roughness, 0.31),
        (Refraction, 0.25),
        (TracerCount, 512.),
        (TracerCount, 1025.),
        (TracerCount, 0.5),
    ] {
        edit(&mut panel, &mut ui, key, value);
    }
    panel.action(&mut ui, &feedback);
    panel.set_selected(&mut ui, ParticleSelection::FluidBaffle(1));
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.fluid.feedback, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Bool(false)),
    );
    edit(&mut panel, &mut ui, Size(1), 3.);
    edit(&mut panel, &mut ui, Center(1), 1.);
    edit(&mut panel, &mut ui, Center(1), 3.5);
    assert_eq!(
        panel.draft().unwrap().systems[1]
            .fluid()
            .unwrap()
            .baffle_center,
        [0., 1.]
    );
    panel.set_selected(&mut ui, ParticleSelection::System(1));
    panel.action(&mut ui, &stale);
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.up, UiActionKind::Activated),
    );
    let Some(EffectAuthorDecision::Apply(request)) = panel.apply(&mut ui) else {
        panic!("apply")
    };
    assert_eq!(request.definition.systems[1], original.systems[0]);
    let f = request.definition.systems[0].fluid().unwrap();
    assert_eq!(f.preset, FluidPreset::Baffle);
    assert_eq!(f.surface.color[0], 0.42);
    assert_eq!(f.surface.absorption[2], 1.2);
    assert_eq!(f.surface.opacity, 0.62);
    assert_eq!(f.surface.roughness, 0.31);
    assert_eq!(f.surface.refraction, 0.25);
    assert_eq!(f.tracer_count, 512);
    assert!(f.feedback);
    assert!(f.baffle_enabled);
    assert_eq!(f.baffle_size, [0.8, 3.]);
    assert_eq!(f.resolution, 64);
    assert_eq!(f.prewarm_steps, 120);
    assert_eq!(f.pulse_interval_ticks, 240);
    assert_eq!(f.force, [0., -0.5]);
    assert_eq!(
        (f.initial_depth, f.inflow, f.outflow, f.damping),
        (1., 2., 0.5, 0.02)
    );
    assert!(
        request
            .semantic_request(SystemIdGenerator.generate())
            .is_ok()
    );
    assert!(panel.apply(&mut ui).is_none());
}

#[test]
fn force_menu_creates_independent_fields_without_adding_systems() {
    let (mut ui, mut panel) = inspector();
    let systems = panel.draft().unwrap().systems.clone();
    assert!(panel.add_fire_object(&mut ui, FireObjectType::Force));
    for index in 1..4 {
        assert!(panel.create_force(&mut ui, index));
        assert_eq!(panel.selected(), &ParticleSelection::Force(index));
    }
    let draft = panel.draft().unwrap().clone();
    assert_eq!(draft.systems, systems);
    let names = draft
        .force_fields
        .iter()
        .filter_map(|item| {
            let FireObjectKind::Force(force) = &item.object.kind else {
                return None;
            };
            assert!(force.targets.is_none());
            assert!(item.emitters.is_empty());
            Some(match force.field {
                FireForceField::Wind { .. } => "风",
                FireForceField::Turbulence { .. } => "湍流",
                FireForceField::Vortex { .. } => "涡旋",
                FireForceField::Radial { .. } => "径向",
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(names, ["风", "湍流", "涡旋", "径向"]);
    assert!(!panel.create_force(&mut ui, 4));
    assert_eq!(panel.draft(), Some(&draft));
    let document = AssetDocument::new(AssetData::Effect(draft));
    assert_eq!(
        AssetDocument::decode(&document.encode().unwrap()).unwrap(),
        document
    );
}

#[test]
fn emitter_force_checkboxes_bind_independently_and_survive_round_trip() {
    use cell_3d::effects::ForceEmitter;
    let (mut ui, mut panel) = inspector();
    assert!(panel.create_force(&mut ui, 0));
    assert!(panel.create_force(&mut ui, 1));
    select(&mut ui, &mut panel, Control::ForceKind, 2);
    number(&mut ui, &mut panel, FireField::Lift, 0, -1.);
    let asset = panel.draft().unwrap();
    let FireObjectKind::Force(f) = &asset.force_fields[1].object.kind else {
        panic!()
    };
    assert!(matches!(f.field,FireForceField::Vortex{lift,..} if lift == -1.));
    let particle = ForceEmitter::Particle(asset.emitter(0).unwrap().id.clone());
    panel.set_selected(&mut ui, ParticleSelection::Emitter(0));
    let set_forces = |ui: &mut DeclarativeUi, panel: &mut ParticleInspector, indices: &[usize]| {
        let id = panel.force_select().unwrap();
        let keys = indices
            .iter()
            .map(|&i| UiSelectionKey::Text(format!("{}:{i}", panel.option_generation)))
            .collect();
        panel.action(
            ui,
            &UiAction::new(id, UiActionKind::SelectionChanged).with_value(
                UiActionValue::SelectionSet {
                    keys,
                    primary: None,
                },
            ),
        );
    };
    set_forces(&mut ui, &mut panel, &[0]);
    set_forces(&mut ui, &mut panel, &[0, 1]);
    set_forces(&mut ui, &mut panel, &[0, 1]);
    assert!(
        panel
            .draft()
            .unwrap()
            .force_fields
            .iter()
            .all(|f| f.emitters.as_slice() == std::slice::from_ref(&particle))
    );
    set_forces(&mut ui, &mut panel, &[1]);
    assert!(panel.draft().unwrap().force_fields[0].emitters.is_empty());
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft().unwrap().force_fields[0].emitters.len(), 1);
    assert!(panel.redo(&mut ui));
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    let ParticleSelection::System(i) = *panel.selected() else {
        panic!()
    };
    panel.set_selected(&mut ui, ParticleSelection::FireObject(i, 0));
    set_forces(&mut ui, &mut panel, &[0, 1]);
    let asset = panel.draft().unwrap();
    assert!(matches!(
        asset.force_fields[1].emitters.as_slice(),
        [ForceEmitter::Particle(_), ForceEmitter::Fire { .. }]
    ));
    let doc = AssetDocument::new(AssetData::Effect(asset.clone()));
    assert_eq!(AssetDocument::decode(&doc.encode().unwrap()).unwrap(), doc);
    select(&mut ui, &mut panel, Control::Mode, 1);
    set_forces(&mut ui, &mut panel, &[0]);
    let asset = panel.draft().unwrap();
    assert!(asset.force_fields[0].emitters.is_empty());
    assert_eq!(asset.force_fields[1].emitters, vec![particle]);
    let id = panel.force_select().unwrap();
    assert_eq!(
        ui.runtime().scene().with_widget(id, |w| w
            .as_any()
            .downcast_ref::<eui::Select>()
            .unwrap()
            .is_enabled()),
        Some(false)
    );
    panel.set_selected(&mut ui, ParticleSelection::Force(1));
    let before = panel.draft().unwrap().clone();
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.delete, UiActionKind::Activated),
    );
    assert_eq!(panel.draft().unwrap().force_fields.len(), 1);
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&before));
}

#[test]
fn native_path_mode_changes_only_view_state_and_never_writes_baked_segments() {
    use super::super::ParticleTransformTarget;
    for is_nurbs in [false, true] {
        let (mut ui, mut panel) = inspector();
        assert!(panel.add_scene_path(&mut ui, is_nurbs));
        let original = panel.draft().unwrap().clone();
        let path = &original.paths[0];
        assert!(path.curve.is_some());
        assert!(path.render.is_none());
        assert_eq!(
            panel.transform_target(&original),
            Some(ParticleTransformTarget::Path(path.id.clone()))
        );
        assert!(!panel.path_edit_mode());
        let button = panel.path_mode;
        panel.action(&mut ui, &UiAction::new(button, UiActionKind::Activated));
        assert!(panel.path_edit_mode());
        let point = if is_nurbs { 0 } else { 2 };
        panel.select_path_point(&mut ui, 1, point);
        assert_eq!(
            panel.transform_target(&original),
            Some(ParticleTransformTarget::PathPoint {
                path: path.id.clone(),
                segment: 1,
                point
            })
        );
        for id in [panel.path_seg_add, panel.path_seg_remove] {
            panel.action(&mut ui, &UiAction::new(id, UiActionKind::Activated));
        }
        assert!(panel.read_number(NumField::PathPoint(0, 0)).is_none());
        assert!(!panel.write_number(NumField::PathPoint(0, 0), 2.).unwrap());
        assert_eq!(panel.draft(), Some(&original));
        panel.set_selected(&mut ui, ParticleSelection::Global);
        assert!(!panel.path_edit_mode());
        panel.set_selected(&mut ui, ParticleSelection::Path(0));
        assert!(!panel.path_edit_mode());
        assert!(panel.toggle_path_edit_mode(&mut ui));
        panel.retire(&mut ui);
        assert!(!panel.path_edit_mode());
    }
}

#[test]
fn anchor_and_curve_share_local_transform_fields_but_control_points_do_not() {
    let (mut ui, mut panel) = inspector();
    panel.set_selected(&mut ui, ParticleSelection::Anchor(0));
    for curve in [false, true] {
        if curve {
            assert!(panel.add_scene_path(&mut ui, false));
        }
        let before = panel.draft().unwrap().clone();
        for (field, value) in [(Position, 2.), (Rotation, 45.), (Scale, 3.)] {
            edit_field(&mut ui, &mut panel, NumField::Transform(field, 0), value);
            let read = panel.read_number(NumField::Transform(field, 0)).unwrap();
            assert!((read - value).abs() < 1e-8);
        }
        let (_, _, asset, _) = panel.transform_source().unwrap();
        let (pose, parent) = panel.transform_target(asset).unwrap().pose(asset).unwrap();
        assert_eq!(pose.translation[0], 2.);
        assert_eq!(pose.scale[0], 3.);
        assert_eq!(
            parent.transform_point(pose.translation)[0],
            if curve { 8. } else { 2. }
        );
        asset.validate_committed().unwrap();
        if curve {
            assert_eq!(asset.paths[0].curve, before.paths[0].curve);
            assert_eq!(asset.paths[0].segments, before.paths[0].segments);
            assert!(panel.toggle_path_edit_mode(&mut ui));
            assert_eq!(panel.read_number(NumField::Transform(Scale, 0)), None);
            assert!(
                !panel
                    .write_number(NumField::Transform(Position, 0), 10.)
                    .unwrap()
            );
            assert!(panel.toggle_path_edit_mode(&mut ui));
        }
        assert!(panel.undo(&mut ui));
        assert_eq!(panel.read_number(NumField::Transform(Scale, 0)), Some(1.));
        assert!(panel.redo(&mut ui));
        assert_eq!(panel.read_number(NumField::Transform(Scale, 0)), Some(3.));
    }
}

#[test]
fn ellipsoid_preserves_local_radii_and_transform_across_shape_changes() {
    let (mut ui, mut panel) = inspector();
    panel.set_selected(&mut ui, ParticleSelection::ColliderFolder);
    let create = panel.collider_create[2];
    panel.action(&mut ui, &UiAction::new(create, UiActionKind::Activated));
    let target = panel.object_transform().unwrap();
    let collider = |panel: &ParticleInspector| *target.collider(panel.draft().unwrap()).unwrap();
    assert!(matches!(
        collider(&panel).shape,
        FireColliderShape::Ellipsoid { .. }
    ));
    for (axis, radius) in [0.25, 0.5, 1.].into_iter().enumerate() {
        number(&mut ui, &mut panel, FireField::ColliderRadii, axis, radius);
    }
    edit_field(&mut ui, &mut panel, NumField::Transform(Rotation, 1), 120.);
    edit_field(&mut ui, &mut panel, NumField::Transform(Scale, 0), 3.);
    edit_field(&mut ui, &mut panel, NumField::Transform(Position, 2), -4.);
    let c = collider(&panel);
    assert_eq!(
        c.shape,
        FireColliderShape::Ellipsoid {
            radii: [0.25, 0.5, 1.]
        }
    );
    assert_eq!(
        c.effective_shape(),
        FireColliderShape::Ellipsoid {
            radii: [0.75, 0.5, 1.]
        }
    );
    assert_eq!(c.rotation, [0., 120., 0.]);
    assert_eq!(c.position[2], -4.);
    assert_eq!(c.scale, [3., 1., 1.]);
    select(&mut ui, &mut panel, Control::ColliderShape, 0);
    assert_eq!(
        collider(&panel).shape,
        FireColliderShape::Box {
            size: [0.5, 1., 2.]
        }
    );
    assert_eq!(
        panel.read_number(NumField::Fire(FireField::ColliderRadii, 0)),
        None
    );
    select(&mut ui, &mut panel, Control::ColliderShape, 2);
    assert_eq!(collider(&panel), c);
    select(&mut ui, &mut panel, Control::ColliderShape, 1);
    assert_eq!(
        collider(&panel).shape,
        FireColliderShape::Sphere { radius: 1. }
    );
    assert_eq!(collider(&panel).scale, c.scale);
    assert!(panel.undo(&mut ui));
    assert_eq!(collider(&panel), c);
    let document = AssetDocument::new(AssetData::Effect(panel.draft().unwrap().clone()));
    assert_eq!(
        AssetDocument::decode(&document.encode().unwrap()).unwrap(),
        document
    );
}

#[test]
fn independent_colliders_edit_duplicate_delete_and_reopen_without_a_fire_system() {
    let (mut ui, mut panel) = inspector();
    let systems = panel.draft().unwrap().systems.clone();
    panel.set_selected(&mut ui, ParticleSelection::ColliderFolder);
    let create = panel.collider_create[0];
    panel.action(&mut ui, &UiAction::new(create, UiActionKind::Activated));
    assert_eq!(panel.selected(), &ParticleSelection::Collider(0));
    edit_field(&mut ui, &mut panel, NumField::Transform(Position, 0), -2.);
    edit_field(&mut ui, &mut panel, NumField::Transform(Rotation, 1), 45.);
    number(&mut ui, &mut panel, FireField::ColliderSize, 2, 4.);
    select(&mut ui, &mut panel, Control::ColliderShape, 1);
    let item = &panel.draft().unwrap().colliders[0];
    let FireObjectKind::Collider(c) = &item.kind else {
        panic!()
    };
    assert_eq!(c.position[0], -2.);
    assert_eq!(c.rotation[1], 45.);
    assert_eq!(c.shape, FireColliderShape::Sphere { radius: 2. });
    number(&mut ui, &mut panel, FireField::ColliderRadius, 0, 1.25);
    for event in [UiActionKind::ValueChanged, UiActionKind::Submitted] {
        panel.action(
            &mut ui,
            &UiAction::new(panel.systems.name, event)
                .with_value(UiActionValue::Text("移动边界".into())),
        );
    }
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.enabled, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Bool(false)),
    );
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.duplicate, UiActionKind::Activated),
    );
    assert_eq!(panel.selected(), &ParticleSelection::Collider(1));
    let draft = panel.draft().unwrap().clone();
    assert_eq!(draft.colliders[0].name, "移动边界");
    assert!(!draft.colliders[0].enabled);
    assert_ne!(draft.colliders[0].id, draft.colliders[1].id);
    assert_eq!(draft.colliders[0].kind, draft.colliders[1].kind);
    let FireObjectKind::Collider(copy) = &draft.colliders[1].kind else {
        panic!()
    };
    assert_eq!(copy.shape, FireColliderShape::Sphere { radius: 1.25 });
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.delete, UiActionKind::Activated),
    );
    assert_eq!(panel.selected(), &ParticleSelection::ColliderFolder);
    assert_eq!(panel.draft().unwrap().colliders.len(), 1);
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&draft));
    assert_eq!(draft.systems, systems);
    let document = AssetDocument::new(AssetData::Effect(draft));
    assert_eq!(
        AssetDocument::decode(&document.encode().unwrap()).unwrap(),
        document
    );
}

#[test]
fn collider_checkboxes_preserve_disabled_resources_and_support_burst_emitters() {
    use cell_3d::effects::ForceEmitter;
    let (mut ui, mut panel) = inspector();
    assert!(panel.create_force(&mut ui, 0));
    assert!(panel.create_collider(&mut ui, ops::ColliderPrimitive::Box));
    assert!(panel.create_collider(&mut ui, ops::ColliderPrimitive::Sphere));
    assert!(panel.collider_select().is_none());
    panel.set_selected(&mut ui, ParticleSelection::Emitter(0));
    let set_colliders = |ui: &mut DeclarativeUi, panel: &mut ParticleInspector, indices: &[usize]| {
        let id = panel.collider_select().unwrap();
        let keys = indices
            .iter()
            .map(|&i| UiSelectionKey::Text(format!("{}:{i}", panel.option_generation)))
            .collect();
        panel.action(
            ui,
            &UiAction::new(id, UiActionKind::SelectionChanged).with_value(
                UiActionValue::SelectionSet {
                    keys,
                    primary: None,
                },
            ),
        );
    };
    let state = |ui: &DeclarativeUi, panel: &ParticleInspector, index: usize| {
        ui.runtime()
            .scene()
            .with_widget(panel.collider_select().unwrap(), |w| {
                let s = w.as_any().downcast_ref::<eui::Select>().unwrap();
                let opt = &s.options()[index];
                (
                    s.is_index_selected(index),
                    s.is_enabled() && !opt.is_disabled(),
                    opt.label().contains("已停用"),
                )
            })
            .unwrap()
    };
    set_colliders(&mut ui, &mut panel, &[0, 1]);
    panel.set_selected(&mut ui, ParticleSelection::Collider(1));
    panel.action(
        &mut ui,
        &UiAction::new(panel.systems.enabled, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Bool(false)),
    );
    panel.set_selected(&mut ui, ParticleSelection::Emitter(0));
    assert_eq!(state(&ui, &panel, 1), (true, true, true));
    let asset = panel.draft().unwrap();
    let particle = ForceEmitter::Particle(asset.emitter(0).unwrap().id.clone());
    assert!(asset.collider_selected(0, &particle));
    assert!(asset.collider_selected(1, &particle));
    assert!(asset.force_fields[0].emitters.is_empty());
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    let ParticleSelection::System(i) = *panel.selected() else {
        panic!()
    };
    panel.set_selected(&mut ui, ParticleSelection::FireObject(i, 0));
    assert_eq!(state(&ui, &panel, 0), (false, true, false));
    set_colliders(&mut ui, &mut panel, &[0]);
    select(&mut ui, &mut panel, Control::Mode, 1);
    assert_eq!(state(&ui, &panel, 0), (true, true, false));
    set_colliders(&mut ui, &mut panel, &[0, 1]);
    let asset = panel.draft().unwrap();
    let system = &asset.systems[i];
    let fire = ForceEmitter::Fire {
        system: system.id.clone(),
        object: system.fire().unwrap().objects[0].id.clone(),
    };
    assert!(asset.collider_selected(0, &fire));
    assert!(asset.collider_selected(1, &fire));
    let doc = AssetDocument::new(AssetData::Effect(asset.clone()));
    assert_eq!(AssetDocument::decode(&doc.encode().unwrap()).unwrap(), doc);
    set_colliders(&mut ui, &mut panel, &[1]);
    assert!(!panel.draft().unwrap().collider_selected(0, &fire));
    assert!(panel.draft().unwrap().collider_selected(0, &particle));
    assert!(panel.undo(&mut ui));
    assert!(panel.draft().unwrap().collider_selected(0, &fire));
    assert!(panel.redo(&mut ui));
    assert!(!panel.draft().unwrap().collider_selected(0, &fire));
}

#[test]
fn model_transform_fields_share_viewport_draft_and_history() {
    use cell_3d::asset::{AssetRef, LocalId};
    use cell_3d::effects::{EffectResource, EffectResourceSource};
    let (mut ui, mut panel) = inspector();
    let draft = panel.draft.as_mut().unwrap();
    let index = draft.resources.len();
    draft.resources.push(EffectResource {
        display_name: None,
        id: LocalId::new("reference_box").unwrap(),
        kind: ResourceKind::Model,
        source: EffectResourceSource::Asset(AssetRef {
            asset: SystemIdGenerator.generate(),
            revision: None,
        }),
        preview_transform: None,
        preview_animation: None,
    });
    panel.mark_dirty();
    panel.set_selected(&mut ui, ParticleSelection::Resource(index));
    assert_eq!(panel.read_number(NumField::Transform(Scale, 1)), Some(1.));
    let target = panel.object_transform().unwrap();
    for (field, value) in [
        (NumField::Transform(Position, 1), 1.75),
        (NumField::Transform(Rotation, 1), 120.),
        (NumField::Transform(Scale, 0), 0.4),
    ] {
        let id = panel.number_widget(field);
        panel.action(&mut ui, &UiAction::new(id, UiActionKind::EditStarted));
        panel.action(
            &mut ui,
            &UiAction::new(id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(value * 0.9)),
        );
        assert!(panel.transform_source().is_none());
        panel.action(
            &mut ui,
            &UiAction::new(id, UiActionKind::EditConfirmed)
                .with_value(UiActionValue::Number(value)),
        );
    }
    let (version, lease, asset, _) = panel.transform_source().unwrap();
    let (mut pose, _) = target.pose(asset).unwrap();
    assert_eq!(pose.translation, [0., 1.75, 0.]);
    assert_eq!(pose.scale, [0.4, 1., 1.]);
    assert_eq!(
        pose.rotation,
        math::core::quaternion_from_euler_xyz_f64([0., 120_f64.to_radians(), 0.]).unwrap()
    );
    let mut next = asset.clone();
    pose.translation[2] = 6.;
    assert!(target.write_pose(&mut next, pose));
    assert!(matches!(
        panel.submit_spatial_edit(&mut ui, version, lease, &next),
        Ok(Some(EffectAuthorDecision::Updated))
    ));
    assert_eq!(
        panel.read_number(NumField::Transform(Position, 2)),
        Some(6.)
    );
    assert!(panel.undo(&mut ui));
    assert_eq!(
        panel.read_number(NumField::Transform(Position, 2)),
        Some(0.)
    );
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.read_number(NumField::Transform(Scale, 0)), Some(1.));
    assert!(panel.redo(&mut ui));
    assert_eq!(panel.read_number(NumField::Transform(Scale, 0)), Some(0.4));
    panel.set_selected(&mut ui, ParticleSelection::Resource(0));
    assert!(panel.object_transform().is_none());
    assert_eq!(panel.read_number(NumField::Transform(Position, 1)), None);
    assert!(
        !panel
            .write_number(NumField::Transform(Scale, 0), 1.)
            .unwrap()
    );
}

#[test]
fn delete_selection_protects_shared_slots_and_uses_one_undo_per_object() {
    use ParticleSelection::*;
    use cell_3d::asset::{AssetRef, LocalId};
    use cell_3d::effects::{EffectResource, EffectResourceSource};
    let (mut ui, mut panel) = inspector();
    let initial = panel.draft().unwrap().clone();
    for selection in [
        Global,
        ForceField,
        CurveFolder,
        ColliderFolder,
        Resource(0),
        Anchor(0),
    ] {
        panel.set_selected(&mut ui, selection);
        assert!(!panel.delete_selection(&mut ui));
        assert_eq!(panel.draft(), Some(&initial));
    }
    assert!(!panel.has_unconfirmed_draft());
    for kind in [ResourceKind::Model, ResourceKind::Texture] {
        let draft = panel.draft.as_mut().unwrap();
        let index = draft.resources.len();
        draft.resources.push(EffectResource {
            display_name: None,
            id: LocalId::new(&format!("unused_{index}")).unwrap(),
            kind,
            source: EffectResourceSource::Asset(AssetRef {
                asset: SystemIdGenerator.generate(),
                revision: None,
            }),
            preview_transform: None,
            preview_animation: None,
        });
        panel.mark_dirty();
        panel.set_selected(&mut ui, Resource(index));
        let before = panel.draft().unwrap().clone();
        assert!(panel.delete_selection(&mut ui));
        assert_eq!(panel.draft().unwrap().resources.len(), index);
        assert_eq!(panel.selected(), &Global);
        assert!(!panel.delete_selection(&mut ui));
        assert!(panel.undo(&mut ui));
        assert_eq!(panel.draft(), Some(&before));
    }
    assert!(panel.create_collider(&mut ui, ops::ColliderPrimitive::Sphere));
    assert!(panel.create_force(&mut ui, 0));
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    for selection in [
        Force(0),
        Collider(0),
        FireObject(1, 0),
        System(1),
        Emitter(0),
    ] {
        panel.set_selected(&mut ui, selection);
        let before = panel.draft().unwrap().clone();
        assert!(panel.delete_selection(&mut ui));
        assert_ne!(panel.draft(), Some(&before));
        panel.draft().unwrap().validate().unwrap();
        assert!(panel.undo(&mut ui));
        assert_eq!(panel.draft(), Some(&before));
    }
    panel.set_selected(&mut ui, Emitter(0));
    panel.writable = false;
    assert!(!panel.delete_selection(&mut ui));
    assert_eq!(panel.draft().unwrap().emitter_count(), 1);
}

#[test]
fn delete_in_curve_edit_mode_removes_only_one_vertex_and_preserves_minimum() {
    let (mut ui, mut panel) = inspector();
    assert!(panel.add_scene_path(&mut ui, true));
    let before = panel.draft().unwrap().clone();
    assert!(panel.toggle_path_edit_mode(&mut ui));
    let ids = |asset: &EffectAsset| {
        asset.paths[0].curve.as_ref().unwrap().splines[0]
            .points
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>()
    };
    let mut expected = ids(&before);
    expected.remove(1);
    panel.select_path_point(&mut ui, 1, 0);
    assert!(panel.delete_selection(&mut ui));
    assert!(panel.path_edit_mode());
    assert_eq!(ids(panel.draft().unwrap()), expected);
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&before));
    while ids(panel.draft().unwrap()).len() > 2 {
        assert!(panel.delete_selection(&mut ui));
    }
    let minimal = panel.draft().unwrap().clone();
    assert!(!panel.delete_selection(&mut ui));
    assert_eq!(panel.draft(), Some(&minimal));
    assert!(panel.toggle_path_edit_mode(&mut ui));
    assert!(panel.delete_selection(&mut ui));
    assert!(panel.draft().unwrap().paths.is_empty());
    assert_eq!(panel.selected(), &ParticleSelection::CurveFolder);
}

#[test]
fn particle_collision_response_gates_coefficients_and_preserves_draft_history() {
    let restitution = NumField::Emitter(EmitterField::Restitution);
    let friction = NumField::Emitter(EmitterField::Friction);
    use cell_3d::effects::{CollisionResponse::*, ParticleCollision};
    let (mut ui, mut panel) = inspector();
    assert!(panel.create_collider(&mut ui, ops::ColliderPrimitive::Box));
    panel.set_selected(&mut ui, ParticleSelection::Emitter(0));
    let id = panel.collision_response_select().unwrap();
    let mode = |ui: &mut DeclarativeUi, panel: &mut ParticleInspector, index| {
        let event = option(panel, id, index);
        panel.action(ui, &event);
    };
    let enabled = |ui: &DeclarativeUi, panel: &ParticleInspector| {
        [restitution, friction].map(|field| {
            ui.runtime()
                .scene()
                .with_widget(panel.number_widget(field), |w| {
                    w.as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .unwrap()
                        .is_enabled()
                })
                .unwrap()
        })
    };
    let edit = |ui: &mut DeclarativeUi, panel: &mut ParticleInspector, field, value| {
        let source = panel.number_widget(field);
        panel.action(ui, &UiAction::new(source, UiActionKind::EditStarted));
        panel.action(
            ui,
            &UiAction::new(source, UiActionKind::EditConfirmed)
                .with_value(UiActionValue::Number(value)),
        );
    };
    let current = |panel: &ParticleInspector| panel.draft().unwrap().emitter(0).unwrap().collision;
    assert_eq!(
        current(&panel),
        ParticleCollision {
            response: Stick,
            restitution: 0.5,
            friction: 0.2
        }
    );
    assert_eq!(enabled(&ui, &panel), [false, false]);
    let stale = option(&panel, id, 3);
    mode(&mut ui, &mut panel, 0);
    panel.action(&mut ui, &stale);
    assert_eq!(current(&panel).response, Bounce);
    assert_eq!(enabled(&ui, &panel), [true, true]);
    edit(&mut ui, &mut panel, restitution, 1.);
    edit(&mut ui, &mut panel, friction, 0.);
    edit(&mut ui, &mut panel, restitution, 1.01);
    edit(&mut ui, &mut panel, friction, -0.01);
    assert_eq!(
        current(&panel),
        ParticleCollision {
            response: Bounce,
            restitution: 1.,
            friction: 0.
        }
    );
    mode(&mut ui, &mut panel, 1);
    assert_eq!(enabled(&ui, &panel), [false, true]);
    edit(&mut ui, &mut panel, restitution, 0.1);
    edit(&mut ui, &mut panel, friction, 0.75);
    let slide = ParticleCollision {
        response: Slide,
        restitution: 1.,
        friction: 0.75,
    };
    assert_eq!(current(&panel), slide);
    mode(&mut ui, &mut panel, 3);
    assert_eq!(enabled(&ui, &panel), [false, false]);
    edit(&mut ui, &mut panel, friction, 0.5);
    assert_eq!(
        current(&panel),
        ParticleCollision {
            response: Destroy,
            ..slide
        }
    );
    assert!(panel.undo(&mut ui));
    assert_eq!(current(&panel), slide);
    assert!(panel.undo(&mut ui));
    assert_eq!(current(&panel).friction, 0.);
    assert!(panel.redo(&mut ui));
    assert_eq!(current(&panel), slide);
    let doc = AssetDocument::new(AssetData::Effect(panel.draft().unwrap().clone()));
    assert_eq!(AssetDocument::decode(&doc.encode().unwrap()).unwrap(), doc);
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    panel.set_selected(&mut ui, ParticleSelection::FireObject(1, 0));
    assert!(panel.collision_response_select().is_none());
    mode(&mut ui, &mut panel, 2);
    assert_eq!(current(&panel), slide);
}

#[test]
fn curve_edit_survives_spatial_submission_author_gaps_and_reordering() {
    use std::sync::Arc;
    let (mut ui, mut panel, mut author, mut lease) = inspector_fixture();
    let mut asset = super::super::tests::sample_particle_asset();
    ops::add_scene_path(&mut asset, false).unwrap();
    ops::add_scene_path(&mut asset, true).unwrap();
    let mut sync = |ui: &mut DeclarativeUi,
                    panel: &mut ParticleInspector,
                    asset: &EffectAsset,
                    lease: EffectViewLease| {
        author.document.bytes = Arc::new(
            AssetDocument::new(AssetData::Effect(asset.clone()))
                .encode()
                .unwrap(),
        )
        .into();
        author.document.revision += 1;
        panel.sync(
            ui,
            Some(EffectAuthorFrame {
                project: author.project,
                asset: author.asset,
                project_revision: author.project_revision,
                lease,
                author: Some(&author),
                writable: true,
                pending: false,
                unknown: None,
                error: None,
            }),
        );
    };
    sync(&mut ui, &mut panel, &asset, lease);
    panel.set_selected(&mut ui, ParticleSelection::Path(0));
    assert!(panel.toggle_path_edit_mode(&mut ui));
    panel.select_path_point(&mut ui, 1, 2);
    let target = panel.transform_target(&asset).unwrap();
    let handle = target.active_handle(&asset).unwrap();
    let (version, _, _, _) = panel.transform_source().unwrap();
    let mut pose = target.pose(&asset).unwrap().0;
    pose.translation[1] += 0.25;
    assert!(target.write_pose(&mut asset, pose));
    assert!(matches!(
        panel.submit_spatial_edit(&mut ui, version, lease, &asset),
        Ok(Some(EffectAuthorDecision::Apply(_)))
    ));
    panel.complete(&mut ui, version, lease, EffectSubmissionResult::Applied);
    panel.sync(&mut ui, None);
    assert!(panel.path_edit_mode());
    assert!(!panel.is_writable());
    assert!(panel.preview_candidate().is_none());
    lease.generation += 1;
    sync(&mut ui, &mut panel, &asset, lease);
    assert_eq!(panel.transform_target(&asset), Some(target));
    assert!(panel.path_edit_mode());
    asset.paths.swap(0, 1);
    asset.paths[1].curve.as_mut().unwrap().splines[0].switch_direction();
    ops::sync_scene_path(&mut asset, 1).unwrap();
    sync(&mut ui, &mut panel, &asset, lease);
    assert_eq!(panel.selected(), &ParticleSelection::Path(1));
    assert_eq!(
        panel
            .transform_target(&asset)
            .unwrap()
            .active_handle(&asset),
        Some(handle)
    );
    let before = asset.clone();
    ops::delete_path(&mut asset, 1).unwrap();
    sync(&mut ui, &mut panel, &asset, lease);
    assert!(!panel.path_edit_mode());
    sync(&mut ui, &mut panel, &before, lease);
    assert!(!panel.path_edit_mode());
    panel.set_selected(&mut ui, ParticleSelection::Path(1));
    assert!(panel.toggle_path_edit_mode(&mut ui));
    lease.owner = WidgetId::new_v4();
    sync(&mut ui, &mut panel, &before, lease);
    assert!(!panel.path_edit_mode());
}

#[test]
fn curve_draft_undo_redo_keeps_the_selected_nurbs_control_until_tab() {
    let (mut ui, mut panel) = inspector();
    assert!(panel.add_scene_path(&mut ui, true));
    assert!(panel.toggle_path_edit_mode(&mut ui));
    panel.select_path_point(&mut ui, 1, 0);
    let (version, lease, asset, _) = panel.transform_source().unwrap();
    let target = panel.transform_target(asset).unwrap();
    let mut next = asset.clone();
    let mut pose = target.pose(asset).unwrap().0;
    pose.translation[1] += 0.1;
    assert!(target.write_pose(&mut next, pose));
    assert!(matches!(
        panel.submit_spatial_edit(&mut ui, version, lease, &next),
        Ok(Some(EffectAuthorDecision::Updated))
    ));
    assert!(panel.undo(&mut ui));
    assert_eq!(
        panel.transform_target(panel.draft().unwrap()),
        Some(target.clone())
    );
    assert!(panel.redo(&mut ui));
    assert_eq!(panel.transform_target(panel.draft().unwrap()), Some(target));
    assert!(panel.toggle_path_edit_mode(&mut ui));
    assert!(!panel.path_edit_mode());
}

#[test]
fn hierarchy_context_rename_keeps_references_and_applies_one_draft() {
    use ParticleSelection::*;
    let (mut ui, mut panel) = inspector();
    let baseline = panel.draft().unwrap().clone();
    assert!(!panel.rename_hierarchy_node(&mut ui, Emitter(0), "  "));
    assert!(!panel.rename_hierarchy_node(&mut ui, Emitter(0), &"水".repeat(43)));
    assert!(!panel.rename_hierarchy_node(&mut ui, Emitter(0), "core_sparks"));
    assert_eq!(panel.draft(), Some(&baseline));
    assert!(!panel.has_unconfirmed_draft());
    assert!(panel.rename_hierarchy_node(&mut ui, Emitter(0), "  飞火  "));
    assert_eq!(
        panel
            .draft()
            .unwrap()
            .emitter(0)
            .unwrap()
            .display_name
            .as_deref(),
        Some("飞火")
    );
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&baseline));
    assert!(panel.redo(&mut ui));
    assert!(panel.cancel(&mut ui));
    assert_eq!(panel.draft(), Some(&baseline));
    assert!(panel.add_scene_path(&mut ui, true));
    assert!(panel.create_collider(&mut ui, ops::ColliderPrimitive::Box));
    assert!(panel.create_force(&mut ui, 0));
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    for (target, name) in [
        (Global, "晚风"),
        (System(0), "火花"),
        (Emitter(0), "飞火"),
        (Anchor(0), "原点"),
        (Resource(0), "星芒"),
        (Path(0), "轨迹"),
        (Collider(0), "石块"),
        (Force(0), "微风"),
        (FireObject(1, 0), "营火"),
    ] {
        let key = target.key(panel.draft().unwrap());
        assert!(
            panel.rename_hierarchy_node(&mut ui, target.clone(), name),
            "{target:?}"
        );
        let draft = panel.draft().unwrap();
        assert_eq!(target.key(draft), key);
        assert_eq!(target.editable_name(draft).as_deref(), Some(name));
    }
    let expected = panel.draft().unwrap().clone();
    assert_eq!(
        expected.emitter(0).unwrap().output.texture,
        baseline.resources[0].id
    );
    assert_eq!(expected.emitter(0).unwrap().anchor, baseline.anchors[0].id);
    assert!(!panel.delete_hierarchy_node(&mut ui, Resource(0)));
    assert_eq!(panel.draft(), Some(&expected));
    assert_eq!(panel.baseline.as_ref().unwrap().definition, baseline);
    let Some(EffectAuthorDecision::Apply(request)) = panel.apply(&mut ui) else {
        panic!("missing apply")
    };
    assert_eq!(request.definition, expected);
    assert!(panel.apply(&mut ui).is_none());
    let document = AssetDocument::new(AssetData::Effect(expected));
    assert_eq!(
        AssetDocument::decode(&document.encode().unwrap()).unwrap(),
        document
    );
}

#[test]
fn hierarchy_context_delete_curve_is_not_a_control_point_edit() {
    let (mut ui, mut panel) = inspector();
    assert!(panel.add_scene_path(&mut ui, true));
    let before = panel.draft().unwrap().clone();
    assert!(panel.toggle_path_edit_mode(&mut ui));
    assert!(panel.delete_hierarchy_node(&mut ui, ParticleSelection::Path(0)));
    assert!(panel.draft().unwrap().paths.is_empty());
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&before));
}

#[test]
fn audio_track_uses_inspector_draft_and_one_apply() {
    let (mut ui, mut panel, mut author, lease) = inspector_fixture();
    let mut track = super::super::tests::sample_particle_asset();
    track.preview_audio = Some(cell_3d::asset::AssetRef {
        asset: SystemIdGenerator.generate(),
        revision: None,
    });
    // The two objects intentionally share their source, but not their settings.
    let extra = EffectSound {
        id: cell_3d::asset::LocalId::new("voice").unwrap(),
        clip: track.preview_audio.unwrap(),
        volume: 0.5,
        looping: false,
        name: "Voice.wav".into(),
    };
    track.sounds.push(extra.clone());
    let original = AssetDocument::new(AssetData::Effect(track.clone()))
        .encode()
        .unwrap();
    author.document.bytes = std::sync::Arc::new(original).into();
    panel.sync(
        &mut ui,
        Some(EffectAuthorFrame {
            project: author.project,
            asset: author.asset,
            project_revision: author.project_revision,
            lease,
            author: Some(&author),
            writable: true,
            pending: false,
            unknown: None,
            error: None,
        }),
    );
    let selected = ParticleSelection::from_key("audio:audio", &track).unwrap();
    panel.set_selected(&mut ui, selected);
    assert_eq!(
        panel.audio_audition_action(&UiAction::new(panel.audio_play, UiActionKind::Activated)),
        Some(true)
    );
    assert!(!panel.has_unconfirmed_draft());
    edit_field(&mut ui, &mut panel, NumField::AudioVolume, 25.);
    let action = UiAction::new(panel.audio_looping, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text(format!(
                "{}:loop",
                panel.option_generation
            ))),
        },
    );
    panel.action(&mut ui, &action);
    assert_eq!(panel.draft().unwrap().audio_volume, 0.25);
    assert!(panel.draft().unwrap().audio_looping);
    assert_eq!(panel.draft().unwrap().sounds[0], extra);
    assert!(panel.undo(&mut ui));
    assert!(!panel.draft().unwrap().audio_looping);
    assert!(panel.redo(&mut ui));
    assert!(panel.can_apply());
    assert!(panel.has_unconfirmed_draft());
    panel.cancel(&mut ui);
    assert_eq!(panel.draft(), Some(&track));

    edit_field(&mut ui, &mut panel, NumField::AudioVolume, 35.);
    panel.set_selected(&mut ui, ParticleSelection::AudioTrack(extra.id.clone()));
    assert_eq!(panel.selected_sound(), Some(extra.clone()));
    // A stale dropdown from the first object must not retarget the second.
    panel.action(&mut ui, &action);
    assert_eq!(panel.selected_sound(), Some(extra.clone()));
    edit_field(&mut ui, &mut panel, NumField::AudioVolume, 75.);
    let enable_loop = UiAction::new(panel.audio_looping, UiActionKind::SelectionChanged)
        .with_value(UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text(format!(
                "{}:loop",
                panel.option_generation
            ))),
        });
    panel.action(&mut ui, &enable_loop);
    let expected = EffectSound {
        volume: 0.75,
        looping: true,
        ..extra
    };
    assert_eq!(panel.selected_sound(), Some(expected.clone()));
    assert!(panel.undo(&mut ui));
    assert!(!panel.selected_sound().unwrap().looping);
    assert!(panel.redo(&mut ui));
    let Some(EffectAuthorDecision::Apply(request)) = panel.apply(&mut ui) else {
        panic!("apply")
    };
    assert_eq!(request.definition.audio_volume, 0.35);
    assert!(!request.definition.audio_looping);
    assert_eq!(request.definition.sounds, vec![expected]);
    assert!(
        request
            .semantic_request(SystemIdGenerator.generate())
            .is_ok()
    );
    assert!(panel.apply(&mut ui).is_none());
}

#[test]
fn unknown_submission_blocks_blind_retry_and_only_allows_verify() {
    let (mut ui, mut panel) = inspector();
    edit_field(
        &mut ui,
        &mut panel,
        NumField::Global(GlobalField::Seed),
        77.,
    );
    let Some(EffectAuthorDecision::Apply(request)) = panel.apply(&mut ui) else {
        panic!("expected apply request");
    };
    let command = cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
    panel.complete(
        &mut ui,
        request.version,
        request.lease,
        EffectSubmissionResult::Unknown {
            command,
            error: "网络中断，写入结果未知".into(),
        },
    );
    // 未知回执状态下禁止盲重试，只能核实原命令结果。
    assert!(panel.apply(&mut ui).is_none());
    let btn_enabled = |ui: &DeclarativeUi, id: WidgetId| {
        ui.runtime()
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<eui::Button>()
                    .unwrap()
                    .is_enabled()
            })
            .unwrap()
    };
    assert!(btn_enabled(&ui, panel.verify));
    assert!(!btn_enabled(&ui, panel.retry));
    assert!(matches!(
        panel.action(
            &mut ui,
            &UiAction::new(panel.verify, UiActionKind::Activated)
        ),
        Some(EffectAuthorDecision::Verify(target)) if target.command == command
    ));
    // 核实确认成功后清除未知状态并进入等待新作者快照状态。
    panel.complete(
        &mut ui,
        request.version,
        request.lease,
        EffectSubmissionResult::Applied,
    );
    assert!(panel.unknown.is_none());
    assert!(panel.submitted);
}

#[test]
fn returning_to_a_rejected_submission_recovers_only_its_matching_draft() {
    let (mut ui, mut panel, author, original_lease) = inspector_fixture();
    let frame = |lease, pending| EffectAuthorFrame {
        project: author.project,
        asset: author.asset,
        project_revision: author.project_revision,
        lease,
        author: Some(&author),
        writable: true,
        pending,
        unknown: None,
        error: None,
    };
    panel.sync(&mut ui, Some(frame(original_lease, false)));
    edit_field(
        &mut ui,
        &mut panel,
        NumField::Global(GlobalField::Seed),
        77.,
    );
    assert!(matches!(
        panel.apply(&mut ui),
        Some(EffectAuthorDecision::Apply(_))
    ));
    let mut parked = panel.suspend_tab(&mut ui);
    let returned_lease = EffectViewLease {
        owner: original_lease.owner,
        generation: original_lease.generation + 1,
    };
    panel.sync_tab(
        &mut ui,
        Some(frame(returned_lease, true)),
        true,
        &mut parked,
    );
    assert!(
        panel.apply(&mut ui).is_none(),
        "the original write still owns the lane"
    );
    panel.sync_tab(
        &mut ui,
        Some(frame(returned_lease, false)),
        true,
        &mut parked,
    );
    let Some(EffectAuthorDecision::Apply(request)) = panel.apply(&mut ui) else {
        panic!("a rejected write with an unchanged author base must retain the draft");
    };
    assert_eq!(request.lease, returned_lease);
    assert_eq!(request.definition.seed, 77);
}

#[test]
fn retained_effect_ticket_can_be_verified_when_reopened_author_read_fails() {
    let (mut ui, mut panel, author, lease) = inspector_fixture();
    let command = cell_id::IdGeneratorExt::generate(&mut SystemIdGenerator);
    assert!(panel.baseline.is_none());
    panel.sync(
        &mut ui,
        Some(EffectAuthorFrame {
            project: author.project,
            asset: author.asset,
            project_revision: author.project_revision,
            lease,
            author: None,
            writable: false,
            pending: false,
            unknown: Some(command),
            error: Some("作者读取未就绪"),
        }),
    );
    assert!(matches!(
        panel.action(&mut ui, &UiAction::new(panel.verify, UiActionKind::Activated)),
        Some(EffectAuthorDecision::Verify(target))
            if target.command == command && target.lease == lease && target.asset == author.asset
    ));
}
