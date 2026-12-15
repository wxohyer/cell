#![cfg(feature = "viewer")]

use cloth_lab::{
    clock::STEP_SECONDS,
    sim::{Preset, Simulation},
    view::capture,
};

fn changed(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(a, b)| {
            a[..3]
                .iter()
                .zip(&b[..3])
                .any(|(&u, &v)| u.abs_diff(v) > 16)
        })
        .count()
}

#[test]
#[ignore = "requires a render-capable wgpu adapter"]
fn capsule_control_keeps_initial_pixels_and_changes_later_contact() {
    let capture =
        |sim: &Simulation| pollster::block_on(capture(sim, 400, 280)).expect("render Sewn");
    let mut on = Simulation::new(Preset::Sewn);
    let mut off = Simulation::new(Preset::Sewn);
    assert!(off.set_collider_enabled(false));
    let initial = capture(&on);
    let initial_off = capture(&off);
    assert_eq!(
        initial, initial_off,
        "collision flags must not change the initial visual control"
    );
    for _ in 0..112 {
        on.step(STEP_SECONDS);
        off.step(STEP_SECONDS);
    }
    assert_eq!(on.rollbacks(), 0);
    assert_eq!(off.rollbacks(), 0);
    assert_eq!(
        on.capsule_pose().unwrap().center,
        off.capsule_pose().unwrap().center
    );
    let active = capture(&on);
    let control = capture(&off);
    assert!(changed(&initial, &active) > 2_500);
    assert!(changed(&active, &control) > 1_000);
}
