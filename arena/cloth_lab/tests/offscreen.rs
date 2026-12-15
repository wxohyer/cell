#![cfg(feature = "viewer")]

use cloth_lab::{
    clock::STEP_SECONDS,
    sim::{Fabric, Preset, Simulation},
    view::capture,
};

const W: u32 = 480;
const H: u32 = 320;

fn sample(preset: Preset, fabric: Fabric, ticks: usize) -> Vec<u8> {
    let mut sim = Simulation::with_fabric(preset, fabric);
    for _ in 0..ticks {
        sim.step(STEP_SECONDS);
    }
    assert_eq!(sim.rollbacks(), 0);
    let pixels = pollster::block_on(capture(&sim, W, H)).expect("render and read back a sample");
    assert_eq!(pixels.len(), (W * H * 4) as usize);
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255)
    );
    let lumas = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2]));
    assert!(lumas.clone().max().unwrap() - lumas.min().unwrap() > 180);
    pixels
}

fn different_pixels(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(x, y)| {
            x.iter()
                .zip(y.iter())
                .take(3)
                .any(|(&x, &y)| x.abs_diff(y) > 16)
        })
        .count()
}

#[test]
#[ignore = "requires a supported wgpu adapter (hardware or software)"]
fn renders_distinct_materials_and_presents_soft_body_motion() {
    let satin = sample(Preset::Drape, Fabric::Satin, 150);
    let cotton = sample(Preset::Drape, Fabric::Cotton, 150);
    let jelly_start = sample(Preset::Jelly, Fabric::Satin, 0);
    let jelly_floor = sample(Preset::Jelly, Fabric::Satin, 120);
    assert!(different_pixels(&satin, &cotton) > 350);
    assert!(different_pixels(&jelly_start, &jelly_floor) > 1_000);
    assert!(different_pixels(&satin, &jelly_floor) > 10_000);
}

#[test]
#[ignore = "requires a wgpu adapter with GPU compute"]
fn resident_drape_matches_the_initial_mesh_and_visibly_moves() {
    let sim = Simulation::with_fabric(Preset::Drape, Fabric::Satin);
    let cpu_initial = sample(Preset::Drape, Fabric::Satin, 0);
    let resident = |ticks| {
        let image = pollster::block_on(cloth_lab::view::capture_live_gpu(&sim, ticks, W, H))
            .expect("read back only the resident pipeline's final image");
        assert_eq!(image.len(), (W * H * 4) as usize);
        assert!(image.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
        image
    };
    let gpu_initial = resident(0);
    let gpu_draped = resident(60);
    // The initial geometry is shared. Allow small backend differences in
    // operation order, shadow depth and raster edge coverage.
    assert!(different_pixels(&cpu_initial, &gpu_initial) < (W * H / 250) as usize);
    assert!(different_pixels(&gpu_initial, &gpu_draped) > (W * H / 100) as usize);
}
