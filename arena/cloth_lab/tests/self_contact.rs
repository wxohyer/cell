//! Compare physical layer separation, not just call counts or vertex movement.
use cloth_lab::clock::STEP_SECONDS;
use cloth_lab::sim::{FOLD_SIDE, FOLD_THICKNESS, Fabric, Preset, Simulation};
use glam::Vec3;

fn layer_gaps(sim: &Simulation) -> Vec<f32> {
    // Probe the interior overlap only. This is not a global intersection test:
    // the bend and unsupported borders need not be horizontal or even overlap.
    let n = FOLD_SIDE;
    let lower: Vec<_> = sim
        .triangles
        .iter()
        .copied()
        .filter(|tri| tri.iter().all(|&i| i as usize % n < n / 2))
        .map(|tri| tri.map(|i| sim.positions[i as usize]))
        .collect();
    let mut gaps = vec![];
    let area = |a: Vec3, b: Vec3| a.x * b.z - b.x * a.z;
    for row in 2..n - 2 {
        for col in n / 2 + 3..n - 2 {
            let p = sim.positions[row * n + col];
            let highest = lower
                .iter()
                .filter_map(|&[a, b, c]| {
                    let det = area(b - a, c - a);
                    if det.abs() < 1e-10 {
                        return None;
                    }
                    let u = area(p - a, c - a) / det;
                    let v = area(b - a, p - a) / det;
                    if u < -1e-5 || v < -1e-5 || u + v > 1.00001 {
                        return None;
                    }
                    Some(a.y + u * (b.y - a.y) + v * (c.y - a.y))
                })
                .max_by(f32::total_cmp);
            if let Some(y) = highest {
                gaps.push(p.y - y);
            }
        }
    }
    gaps.sort_by(f32::total_cmp);
    gaps
}

#[test]
fn fold_keeps_interior_layers_apart_with_identical_geometry_and_timing() {
    for enabled in [true, false] {
        let mut sim = Simulation::with_self_contact(Preset::Fold, Fabric::Satin, enabled);
        for tick in 1..=240 {
            sim.step(STEP_SECONDS);
            if tick != 90 && tick != 240 {
                continue;
            }
            assert_eq!(sim.rollbacks(), 0);
            let (peak, contacts, overflows) = sim.self_contact_metrics();
            assert_eq!(overflows, 0);
            assert_eq!(peak > 0 && contacts > 0, enabled);
            let gaps = layer_gaps(&sim);
            assert!(gaps.len() >= 30, "fixture lost its overlap: {}", gaps.len());
            let min = gaps[0];
            // An arch can raise the median even if much of the cloth collapsed
            // onto the floor. Measure the lower tail rather than that median.
            let count_below = |fraction: f32| {
                gaps.iter()
                    .filter(|&&v| v < fraction * FOLD_THICKNESS)
                    .count()
            };
            let compressed = count_below(1.0);
            let thin = count_below(0.95);
            let collapsed = count_below(0.1);
            println!(
                "tick={tick} self_contact={enabled} samples={} min_m={min:.6} below_gap={compressed} below_95pct={thin} below_10pct={collapsed}",
                gaps.len()
            );
            if enabled {
                assert_eq!(thin, 0, "minimum supported gap at tick {tick}: {min}");
            } else {
                assert!(
                    collapsed >= gaps.len() / 4,
                    "missing negative control at tick {tick}"
                );
            }
        }
    }
}
