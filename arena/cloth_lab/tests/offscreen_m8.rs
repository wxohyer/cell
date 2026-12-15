#![cfg(feature = "viewer")]

use cloth_lab::{
    stress::{StressComparison, StressConfig},
    view::capture_stress,
};

#[test]
#[ignore = "requires a supported wgpu adapter (hardware or software)"]
fn stress_grid_renders_both_grids_and_replays_without_timing_noise() {
    let mut stress = StressComparison::new(StressConfig {
        instances: 4,
        workers: 2,
    })
    .unwrap();
    const W: u32 = 448;
    const H: u32 = 288;
    let pixels = |s: &StressComparison| pollster::block_on(capture_stress(s, W, H)).unwrap();
    let rest = pixels(&stress);
    for _ in 0..65 {
        stress.step().unwrap();
    }
    let moved = pixels(&stress);
    assert_eq!(moved, pixels(&stress));
    assert_eq!(moved.len(), (W * H * 4) as usize);
    let changed = |lane: usize| {
        rest.chunks_exact(4)
            .zip(moved.chunks_exact(4))
            .enumerate()
            .filter(|(p, (a, b))| {
                usize::from(p % (W as usize) >= W as usize / 2) == lane
                    && a.iter()
                        .zip(b.iter())
                        .take(3)
                        .any(|(&x, &y)| x.abs_diff(y) > 12)
            })
            .count()
    };
    assert!(changed(0) > 750, "serial grid should move");
    assert!(changed(1) > 750, "pooled grid should move");
}
