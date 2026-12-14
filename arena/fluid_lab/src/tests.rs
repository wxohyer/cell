use super::*;

fn activate(lab: &mut Lab, name: &str) {
    lab.action(&UiAction::new(lab.id(name), UiActionKind::Activated))
        .unwrap();
}

fn select(lab: &mut Lab, name: &str, key: &str) {
    let action = UiAction::new(lab.id(name), UiActionKind::ValueChanged).with_value(
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text(key.to_owned())),
        },
    );
    lab.action(&action).unwrap();
}

#[test]
fn lab_binds_the_viewport_and_delivers_a_single_step_only_once() {
    let mut lab = Lab::init();
    let size = Vec2::new(960., 580.);
    let frame = lab.update(&UiInputFrame::default(), size);
    lab.process_frame(frame, size);
    assert!(lab.viewport_size().x >= 650. && lab.viewport_size().y >= 380.);
    activate(&mut lab, "step");
    assert!(!lab.trial.playing);
    let stats = HostFrameStats {
        frame_interval_ms: 500.,
        ..Default::default()
    };
    lab.observe_host_frame(stats);
    assert_eq!(lab.trial.sim.stats().step, 0);
    lab.encoded = true;
    lab.observe_host_frame(stats);
    lab.observe_host_frame(stats);
    assert_eq!(lab.trial.sim.stats().step, 1);
    activate(&mut lab, "reset");
    assert_eq!(lab.trial.sim.stats().step, 0);
    assert!(!lab.trial.playing);
    activate(&mut lab, "play");
    assert!(lab.trial.playing);
}

#[test]
fn changing_display_keeps_the_state_and_reset_keeps_the_controls() {
    let mut lab = Lab::init();
    for (key, scene) in ["still", "ripples", "dam", "baffle", "inlet"]
        .into_iter()
        .zip(Scene::ALL)
    {
        select(&mut lab, "scene", key);
        assert_eq!(lab.trial.sim.scene(), scene);
    }
    lab.action(
        &UiAction::new(lab.id("inflow"), UiActionKind::ValueChanged)
            .with_value(UiActionValue::Number(1.75)),
    )
    .unwrap();
    select(&mut lab, "resolution", "64");
    assert_eq!(lab.trial.sim.n(), 64);
    assert_eq!(lab.trial.sim.controls.inflow, 1.75);
    lab.trial.sim.step().unwrap();
    let snapshot = lab.trial.sim.cells().to_vec();
    for (i, mode) in ["surface", "depth", "velocity", "grid"].iter().enumerate() {
        select(&mut lab, "view", mode);
        assert_eq!(lab.view, i as u32);
        assert_eq!(lab.trial.sim.cells(), snapshot);
    }
    activate(&mut lab, "reset");
    assert_eq!(lab.trial.sim.controls.inflow, 1.75);
    assert_eq!(lab.trial.sim.stats().volume, 0.);
}

#[test]
fn click_in_the_viewport_disturbs_a_paused_pool() {
    let mut lab = Lab::init();
    let size = Vec2::new(1220., 804.);
    let frame = lab.update(&UiInputFrame::default(), size);
    lab.process_frame(frame, size);
    select(&mut lab, "scene", "still");
    activate(&mut lab, "play");
    let click = ImageViewportAction::Activate(lab.viewport_size() * 0.5).to_ui(lab.id("viewport"));
    lab.action(&click).unwrap();
    assert!(lab.trial.pending);
    lab.encoded = true;
    lab.observe_host_frame(HostFrameStats::default());
    assert!(lab.trial.sim.stats().max_speed > 0.);
    assert_eq!(lab.trial.sim.stats().step, 1);
}
