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
