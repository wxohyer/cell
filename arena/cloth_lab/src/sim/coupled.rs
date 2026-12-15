//! CPU-only opposed-rail cloth and same deformable jelly as the free-fall preset.
use super::*;

pub const COUPLED_SIDE: usize = 17;
pub const COUPLED_HALF_EXTENT: f32 = 1.55;
pub const COUPLED_RAIL_Y: f32 = 1.45;
pub const COUPLED_GAP: f32 = 0.025;
const JELLY_START_CLEARANCE: f32 = 0.32;
// A light specimen of the same shape and elastic parameters for suspension.
// The ordinary free-fall Jelly keeps its original density.
const JELLY_DENSITY_SCALE: f32 = 1.0 / 12.0;

impl Simulation {
    pub(super) fn coupled(&mut self, enable_contact: bool) {
        self.sheet(COUPLED_SIDE);
        let split = self.positions.len();
        for (i, (p, mass)) in self
            .positions
            .iter_mut()
            .zip(&mut self.inv_mass)
            .enumerate()
        {
            let x = i % COUPLED_SIDE;
            p.y = COUPLED_RAIL_Y;
            if x == 0 || x == COUPLED_SIDE - 1 {
                p.x = if x == 0 {
                    -COUPLED_HALF_EXTENT
                } else {
                    COUPLED_HALF_EXTENT
                };
                *mass = 0.0;
            }
        }

        // Offset every topology index once. Do not weld cloth and jelly,
        // change the jelly's rest shape/material stiffness, or submit its interior vertices
        // to surface contact. The two surfaces exchange positional reaction.
        let mut jelly = Self::with_fabric(Preset::Jelly, self.fabric);
        let bottom = jelly
            .positions
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min);
        let lift = COUPLED_RAIL_Y + JELLY_START_CLEARANCE - bottom;
        self.positions
            .extend(jelly.positions.drain(..).map(|p| p + Vec3::Y * lift));
        self.inv_mass
            .extend(jelly.inv_mass.drain(..).map(|w| w / JELLY_DENSITY_SCALE));
        self.edges.extend(jelly.edges.drain(..).map(|mut edge| {
            edge.i += split;
            edge.j += split;
            edge
        }));
        self.tets.extend(jelly.tets.drain(..).map(|mut tet| {
            tet.ids = tet.ids.map(|i| i + split);
            tet
        }));
        self.triangles.extend(
            jelly
                .triangles
                .drain(..)
                .map(|tri| tri.map(|i| i + split as u32)),
        );

        if enable_contact {
            self.self_contact = Some(Contact::between_bodies(
                &self.triangles,
                &self.positions,
                split,
                COUPLED_GAP,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::STEP_SECONDS;

    const N: usize = COUPLED_SIDE;
    const SPLIT: usize = N * N;
    const MID: usize = N * (N / 2) + N / 2;

    #[derive(Debug)]
    struct Sample {
        cloth_y: f32,
        jelly_mean_y: f32,
        jelly_bottom: f32,
        volume_ratio: f32,
        min_tet_ratio: f32,
    }

    fn sample(sim: &Simulation) -> Sample {
        let jelly = &sim.positions[SPLIT..];
        assert!(!sim.tets.is_empty());
        let min_tet_ratio = sim
            .tets
            .iter()
            .map(|t| volume(t.ids.map(|i| sim.positions[i])) / t.rest)
            .fold(f32::INFINITY, f32::min);
        Sample {
            cloth_y: sim.positions[MID].y,
            jelly_mean_y: jelly.iter().map(|p| p.y).sum::<f32>() / jelly.len() as f32,
            jelly_bottom: jelly.iter().map(|p| p.y).fold(f32::INFINITY, f32::min),
            volume_ratio: sim.volume_ratio().unwrap(),
            min_tet_ratio,
        }
    }

    #[test]
    fn cloth_and_jelly_both_respond_to_cross_body_contact() {
        for fabric in [Fabric::Satin, Fabric::Cotton] {
            let mut on = Simulation::with_self_contact(Preset::Coupled, fabric, true);
            let mut off = Simulation::with_self_contact(Preset::Coupled, fabric, false);
            let start = on.positions.clone();
            assert_eq!(on.positions, off.positions);
            assert_eq!(on.triangles, off.triangles);
            assert_eq!(on.inv_mass, off.inv_mass);
            let mut worst_volume = 0.0_f32;
            let mut worst_tet = f32::INFINITY;
            for tick in 1..=180 {
                on.step(STEP_SECONDS);
                off.step(STEP_SECONDS);
                for sim in [&on, &off] {
                    assert_eq!(sim.rollbacks(), 0, "{fabric:?} rollback at tick {tick}");
                    assert_eq!(sim.self_contact_metrics().2, 0);
                    assert!(sim.positions.iter().all(|p| p.is_finite()));
                    for row in 0..N {
                        for col in [0, N - 1] {
                            let index = row * N + col;
                            assert_eq!(sim.positions[index], start[index]);
                        }
                    }
                }
                let a = sample(&on);
                let b = sample(&off);
                assert!(
                    a.min_tet_ratio > 0.1 && b.min_tet_ratio > 0.1,
                    "{fabric:?} tick {tick}: on={a:?} off={b:?}"
                );
                worst_tet = worst_tet.min(a.min_tet_ratio);
                worst_volume = worst_volume.max((1.0 - a.volume_ratio).abs());
                assert!(
                    a.jelly_bottom > 0.5,
                    "{fabric:?} jelly fell through to the floor at tick {tick}: {a:?}"
                );
                if tick <= 10 {
                    // No force or geometry difference before contact activates.
                    assert_eq!(on.positions, off.positions);
                }
                if matches!(tick, 40 | 90 | 180) {
                    assert!(
                        b.cloth_y - a.cloth_y > 0.12,
                        "{fabric:?} no cloth reaction at tick {tick}: on={a:?} off={b:?}"
                    );
                    assert!(
                        a.jelly_mean_y - b.jelly_mean_y > 0.55,
                        "{fabric:?} no jelly reaction at tick {tick}: on={a:?} off={b:?}"
                    );
                    assert!(
                        b.jelly_bottom < 1e-4,
                        "{fabric:?} off control did not hit the floor: {b:?}"
                    );
                    println!(
                        "{fabric:?} tick={tick}: on={a:?} off={b:?} contact_stats={:?}",
                        on.self_contact_metrics()
                    );
                }
            }
            assert!(
                worst_volume < 0.03,
                "{fabric:?} total-volume error {worst_volume}"
            );
            assert!(on.self_contact_metrics().1 > 0);
            assert_eq!(off.self_contact_metrics(), (0, 0, 0));
            println!(
                "{fabric:?} over 180 ticks: worst_total_volume_error={worst_volume:.6} min_tet_volume_ratio={worst_tet:.6}"
            );
            on.reset();
            off.reset();
            assert!(on.coupling_enabled());
            assert!(!off.coupling_enabled());
            assert_eq!(on.positions, start);
            assert_eq!(off.positions, start);
        }
    }
}
