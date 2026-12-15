#![cfg(feature = "viewer")]

use cloth_lab::{
    clock::STEP_SECONDS,
    sim::{Fabric, Preset, Simulation},
    view::capture,
};

fn fixture(preset: Preset, control: bool, target: Option<f32>, ticks: usize) -> Vec<u8> {
    let mut sim = Simulation::with_self_contact(preset, Fabric::Satin, control);
    if let Some(target) = target {
        assert!(sim.set_pressure_target(target));
    }
    for _ in 0..ticks {
        sim.step(STEP_SECONDS);
    }
    assert_eq!(sim.rollbacks(), 0);
    let pixels = pollster::block_on(capture(&sim, 480, 320)).expect("render fixture");
    assert_eq!(pixels.len(), 480 * 320 * 4);
    assert!(pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    pixels
}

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
fn inflation_target_and_bidirectional_contact_change_the_rendered_fixture() {
    let low = fixture(Preset::Airbag, false, Some(0.65), 120);
    let high = fixture(Preset::Airbag, false, Some(1.38), 120);
    assert!(changed(&low, &high) > 900);

    let on = fixture(Preset::Coupled, true, None, 40);
    let off = fixture(Preset::Coupled, false, None, 40);
    let has_both_materials = |pixels: &[u8]| {
        let colors = pixels.as_chunks::<4>().0;
        let blue = colors
            .iter()
            .filter(|p| u16::from(p[2]) > u16::from(p[0]) + 38)
            .count();
        let amber = colors
            .iter()
            .filter(|p| u16::from(p[0]) > u16::from(p[2]) + 55)
            .count();
        blue > 1_000 && amber > 500
    };
    assert!(has_both_materials(&on));
    assert!(has_both_materials(&off));
    assert!(changed(&on, &off) > 3_000);
}
