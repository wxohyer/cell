use super::*;
use cell_3d::effects::{FireObject, FireShape};

fn setup() -> (DeclarativeUi, ParticleInspector) {
    let (mut ui, mut panel) = inspector();
    assert!(panel.add_scene_path(&mut ui, false));
    assert!(panel.add_scene_path(&mut ui, true));
    assert!(panel.add_system(&mut ui, ops::SystemTemplate::FireSimulation));
    panel.set_selected(&mut ui, ParticleSelection::FireObject(1, 0));
    (ui, panel)
}

fn source(asset: &EffectAsset) -> &FireObject {
    &asset.systems[1].fire().unwrap().objects[0]
}

fn selected_index(ui: &DeclarativeUi, panel: &ParticleInspector, key: Control) -> usize {
    ui.runtime()
        .scene()
        .with_widget(control(panel, key), |w| {
            w.as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .selected()
                .unwrap()
        })
        .unwrap()
}

#[test]
fn fire_motion_binding_converts_to_sphere_and_clears_on_incompatible_modes() {
    let (mut ui, mut panel) = setup();
    number(&mut ui, &mut panel, FireField::Radius, 0, 0.5);
    number(&mut ui, &mut panel, FireField::Heat, 0, 7.);
    select(&mut ui, &mut panel, Control::EmitterShape, 1);
    select(&mut ui, &mut panel, Control::Mode, 1);
    let original = panel.draft().unwrap().clone();
    assert_eq!(selected_index(&ui, &panel, Control::EmitterPath), 0);
    select(&mut ui, &mut panel, Control::EmitterPath, 2);
    let bound = panel.draft().unwrap().clone();
    let item = source(&bound);
    let FireObjectKind::Emitter(emitter) = &item.kind else {
        panic!("emitter")
    };
    assert!(!emitter.burst_mode);
    assert_eq!(emitter.shape, FireShape::Sphere);
    assert_eq!(emitter.radius, 0.5);
    assert_eq!(emitter.emission.heat, 7.);
    let motion = item.motion.as_ref().unwrap();
    assert_eq!(motion.path, bound.paths[1].id);
    assert_eq!(motion.window, [0, bound.duration_ticks]);
    assert_eq!(motion.end_scale, 0.4);
    assert_eq!(selected_index(&ui, &panel, Control::Mode), 0);
    assert_eq!(selected_index(&ui, &panel, Control::EmitterShape), 0);
    assert_eq!(selected_index(&ui, &panel, Control::EmitterPath), 2);
    bound.validate_committed().unwrap();
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&original));
    assert!(panel.redo(&mut ui));
    select(&mut ui, &mut panel, Control::EmitterShape, 2);
    assert_eq!(source(panel.draft().unwrap()).motion.as_ref(), Some(motion));
    assert!(panel.undo(&mut ui));
    for (control, index) in [
        (Control::EmitterPath, 0),
        (Control::EmitterShape, 1),
        (Control::EmitterShape, 3),
        (Control::Mode, 1),
    ] {
        select(&mut ui, &mut panel, control, index);
        assert!(source(panel.draft().unwrap()).motion.is_none());
        assert_eq!(selected_index(&ui, &panel, Control::EmitterPath), 0);
        assert!(
            panel
                .read_number(NumField::FirePath(FirePathField::Start))
                .is_none()
        );
        assert!(panel.undo(&mut ui));
        assert_eq!(panel.draft(), Some(&bound));
    }
}

#[test]
fn fire_motion_window_and_radius_scale_preview_rebind_cancel_and_apply_once() {
    use FirePathField::*;
    let (mut ui, mut panel) = setup();
    select(&mut ui, &mut panel, Control::EmitterPath, 1);
    let bound = panel.draft().unwrap().clone();
    let id = panel.number_widget(NumField::FirePath(EndScale));
    panel.action(&mut ui, &UiAction::new(id, UiActionKind::EditStarted));
    for value in [0.25, 0.5, 0.75] {
        panel.action(
            &mut ui,
            &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(value)),
        );
        let preview = panel.preview_candidate().unwrap().2;
        assert_eq!(
            source(preview).motion.as_ref().unwrap().end_scale,
            value as f32
        );
    }
    panel.action(&mut ui, &UiAction::new(id, UiActionKind::EditCancelled));
    assert_eq!(panel.draft(), Some(&bound));
    for (field, value) in [
        (Start, 480.),
        (End, 481.),
        (EndScale, 0.09),
        (EndScale, 2.01),
    ] {
        edit_field(&mut ui, &mut panel, NumField::FirePath(field), value);
    }
    assert_eq!(panel.draft(), Some(&bound));
    for (field, value) in [(Start, 24.), (End, 240.), (EndScale, 0.25)] {
        edit_field(&mut ui, &mut panel, NumField::FirePath(field), value);
    }
    let stale = option(&panel, control(&panel, Control::EmitterPath), 0);
    select(&mut ui, &mut panel, Control::EmitterPath, 2);
    panel.action(&mut ui, &stale);
    let Some(EffectAuthorDecision::Apply(request)) = panel.apply(&mut ui) else {
        panic!("apply")
    };
    let motion = source(&request.definition).motion.as_ref().unwrap();
    assert_eq!(motion.path, bound.paths[1].id);
    assert_eq!(motion.window, [24, 240]);
    assert_eq!(motion.end_scale, 0.25);
    assert_eq!(request.definition.paths, bound.paths);
    assert_eq!(request.definition.systems[0], bound.systems[0]);
    assert!(
        request
            .semantic_request(SystemIdGenerator.generate())
            .is_ok()
    );
    assert!(panel.apply(&mut ui).is_none());
}

#[test]
fn fire_motion_binding_preserves_a_minimum_radius_sphere() {
    let (mut ui, mut panel) = setup();
    number(&mut ui, &mut panel, FireField::Radius, 0, 0.01);
    select(&mut ui, &mut panel, Control::EmitterPath, 1);
    let asset = panel.draft().unwrap();
    let item = source(asset);
    assert_eq!(item.motion.as_ref().unwrap().end_scale, 1.);
    assert!(matches!(&item.kind, FireObjectKind::Emitter(e) if e.radius == 0.01));
    asset.validate_committed().unwrap();
}

#[test]
fn ramp_edits_validate_the_window_and_apply_once() {
    use RampField::*;
    let (mut ui, mut panel) = setup();
    panel.set_selected(&mut ui, ParticleSelection::System(1));
    let id = control(&panel, Control::ColorRamp);
    let toggle =
        |on| UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(on));
    panel.action(&mut ui, &toggle(true));
    let bound = panel.draft().unwrap().clone();
    let ramp = bound.systems[1].fire().unwrap().color_ramp.unwrap();
    assert_eq!(ramp.window, [0, bound.duration_ticks]);
    for (field, value) in [
        (Start, 480.),
        (End, 481.),
        (Brightness, 11.),
        (Color(0), 1.01),
    ] {
        edit_field(&mut ui, &mut panel, NumField::FireRamp(field), value);
    }
    assert_eq!(panel.draft(), Some(&bound));
    for (field, value) in [
        (Start, 10.),
        (End, 200.),
        (Color(2), 0.75),
        (Brightness, 3.5),
    ] {
        edit_field(&mut ui, &mut panel, NumField::FireRamp(field), value);
    }
    panel.action(&mut ui, &toggle(false));
    assert!(
        panel.draft().unwrap().systems[1]
            .fire()
            .unwrap()
            .color_ramp
            .is_none()
    );
    assert!(panel.undo(&mut ui));
    let Some(EffectAuthorDecision::Apply(request)) = panel.apply(&mut ui) else {
        panic!("apply")
    };
    let ramp = request.definition.systems[1]
        .fire()
        .unwrap()
        .color_ramp
        .unwrap();
    assert_eq!(ramp.window, [10, 200]);
    assert_eq!(ramp.color[2], 0.75);
    assert_eq!(ramp.brightness, 3.5);
    assert!(
        request
            .semantic_request(SystemIdGenerator.generate())
            .is_ok()
    );
    assert!(panel.apply(&mut ui).is_none());
}

#[test]
fn independent_collider_motion_respects_particle_bindings_and_preserves_position() {
    let (mut ui, mut panel) = setup();
    assert!(panel.create_collider(&mut ui, ops::ColliderPrimitive::Box));
    panel.set_selected(&mut ui, ParticleSelection::Emitter(0));
    let select_colliders = |ui: &mut DeclarativeUi, panel: &mut ParticleInspector, indices: &[usize]| {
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
    select_colliders(&mut ui, &mut panel, &[0]);
    panel.set_selected(&mut ui, ParticleSelection::Collider(0));
    select(&mut ui, &mut panel, Control::ColliderPath, 1);
    assert!(panel.draft().unwrap().colliders[0].motion.is_none());
    panel.set_selected(&mut ui, ParticleSelection::Emitter(0));
    select_colliders(&mut ui, &mut panel, &[]);
    panel.set_selected(&mut ui, ParticleSelection::Collider(0));
    edit_field(&mut ui, &mut panel, NumField::Transform(Position, 0), 2.);
    let original = panel.draft().unwrap().clone();
    select(&mut ui, &mut panel, Control::ColliderPath, 1);
    edit_field(
        &mut ui,
        &mut panel,
        NumField::FirePath(FirePathField::ColliderEnd),
        240.,
    );
    select(&mut ui, &mut panel, Control::ColliderPath, 2);
    let bound = panel.draft().unwrap();
    let motion = bound.colliders[0].motion.as_ref().unwrap();
    assert_eq!(motion.path, bound.paths[1].id);
    assert_eq!(motion.window, [0, 240]);
    assert_eq!(motion.end_scale, 1.);
    bound.validate_committed().unwrap();
    select(&mut ui, &mut panel, Control::ColliderPath, 0);
    assert_eq!(panel.draft(), Some(&original));
}

#[test]
fn static_box_emission_window_clears_on_burst_and_path_binding() {
    let (mut ui, mut panel) = setup();
    select(&mut ui, &mut panel, Control::EmitterShape, 1);
    let id = control(&panel, Control::TimedEmission);
    let toggle =
        |on| UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(on));
    let window = |panel: &ParticleInspector| {
        let FireObjectKind::Emitter(e) = &source(panel.draft().unwrap()).kind else {
            panic!("emitter")
        };
        e.emission_window
    };
    panel.action(&mut ui, &toggle(true));
    assert_eq!(
        window(&panel),
        Some([0, panel.draft().unwrap().duration_ticks])
    );
    for (axis, value) in [(0, 120.), (1, 240.), (0, 240.), (1, 119.), (1, 481.)] {
        number(&mut ui, &mut panel, FireField::EmissionWindow, axis, value);
    }
    assert_eq!(window(&panel), Some([120, 240]));
    panel.draft().unwrap().validate_committed().unwrap();
    panel.action(&mut ui, &toggle(false));
    assert_eq!(window(&panel), None);
    assert!(panel.undo(&mut ui));
    for key in [Control::Mode, Control::EmitterPath] {
        assert_eq!(window(&panel), Some([120, 240]));
        select(&mut ui, &mut panel, key, 1);
        assert_eq!(window(&panel), None);
        panel.action(&mut ui, &toggle(true));
        assert_eq!(window(&panel), None);
        panel.draft().unwrap().validate_committed().unwrap();
        assert!(panel.undo(&mut ui));
    }
}

fn submit_progress(
    ui: &mut DeclarativeUi,
    panel: &mut ParticleInspector,
    id: WidgetId,
    text: &str,
) {
    let before = panel.draft().unwrap().clone();
    let event = |kind| UiAction::new(id, kind).with_value(UiActionValue::Text(text.into()));
    panel.action(ui, &event(UiActionKind::ValueChanged));
    assert_eq!(panel.draft(), Some(&before));
    panel.action(ui, &event(UiActionKind::Submitted));
}

#[test]
fn progress_samples_validate_and_preserve_both_bindings_on_apply() {
    let (mut ui, mut panel) = setup();
    select(&mut ui, &mut panel, Control::EmitterPath, 1);
    let emitter = panel.systems.emitter_progress;
    let initial = panel.draft().unwrap().clone();
    for invalid in [
        "0",
        "0, 1, 0",
        "0,0.5",
        "0, NaN, 1",
        "0,,1",
        "0,1.1,1",
        "0.5,1",
    ] {
        submit_progress(&mut ui, &mut panel, emitter, invalid);
        assert_eq!(panel.draft(), Some(&initial));
        assert!(panel.message.is_some());
    }
    submit_progress(&mut ui, &mut panel, emitter, "0，0.125, 0.125, 1");
    let bound = panel.draft().unwrap().clone();
    assert_eq!(
        source(&bound).motion.as_ref().unwrap().progress,
        [0., 0.125, 0.125, 1.]
    );
    submit_progress(&mut ui, &mut panel, emitter, "");
    assert_eq!(panel.draft(), Some(&initial));
    assert!(panel.undo(&mut ui));
    assert_eq!(panel.draft(), Some(&bound));
    select(&mut ui, &mut panel, Control::EmitterPath, 2);
    assert!(panel.create_collider(&mut ui, ops::ColliderPrimitive::Box));
    panel.set_selected(&mut ui, ParticleSelection::Collider(0));
    select(&mut ui, &mut panel, Control::ColliderPath, 1);
    let collider = panel.systems.collider_progress;
    submit_progress(&mut ui, &mut panel, collider, "0, 1, 0");
    panel.set_selected(&mut ui, ParticleSelection::FireObject(1, 0));
    let displayed = ui
        .runtime()
        .scene()
        .with_widget(emitter, |w| {
            w.as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_string()
        })
        .unwrap();
    assert_eq!(displayed, "0, 0.125, 0.125, 1");
    let Some(EffectAuthorDecision::Apply(request)) = panel.apply(&mut ui) else {
        panic!("apply")
    };
    assert_eq!(
        source(&request.definition)
            .motion
            .as_ref()
            .unwrap()
            .progress,
        [0., 0.125, 0.125, 1.]
    );
    assert_eq!(
        request.definition.colliders[0]
            .motion
            .as_ref()
            .unwrap()
            .progress,
        [0., 1., 0.]
    );
    request.definition.validate_committed().unwrap();
    assert!(
        request
            .semantic_request(SystemIdGenerator.generate())
            .is_ok()
    );
    assert!(panel.apply(&mut ui).is_none());
}

#[test]
fn progress_sample_limit_and_stale_submission() {
    let samples = "0,".repeat(1023) + "1";
    assert_eq!(
        super::super::fire_motion::parse_progress(&samples, true)
            .unwrap()
            .len(),
        1024
    );
    assert!(super::super::fire_motion::parse_progress(&(samples + ",1"), true).is_err());
    let (mut ui, mut panel) = setup();
    select(&mut ui, &mut panel, Control::EmitterPath, 1);
    let before = panel.draft().unwrap().clone();
    let id = panel.systems.emitter_progress;
    let event = |kind| UiAction::new(id, kind).with_value(UiActionValue::Text("0, 0.4, 1".into()));
    panel.action(&mut ui, &event(UiActionKind::ValueChanged));
    panel.set_selected(&mut ui, ParticleSelection::System(1));
    panel.set_selected(&mut ui, ParticleSelection::FireObject(1, 0));
    panel.action(&mut ui, &event(UiActionKind::Submitted));
    assert_eq!(panel.draft(), Some(&before));
}
