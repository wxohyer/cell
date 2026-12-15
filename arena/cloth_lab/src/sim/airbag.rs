//! Two sewn membranes with one enclosed-volume XPBD constraint.
//!
//! "Inflation" is a rest-volume ratio, not a thermodynamic pressure in Pa.
//! The shell has no internal tetrahedra and no self-contact barrier.

use super::{AIRBAG_MAX_TARGET, AIRBAG_MIN_TARGET, Simulation};
use glam::Vec3;
use std::collections::BTreeMap;

const SIDE: usize = 17;
const CENTER_Y: f32 = 1.10;
const BULK_PENALTY: f32 = 45_000.0;

// Single shell constraint; scratch is sized once, not allocated per tick.
pub(super) struct Airbag {
    faces: Vec<[usize; 3]>,
    gradients: Vec<Vec3>,
    rest_volume: f32,
    ratio: f32,
    lambda: f32,
}

impl Airbag {
    fn new(faces: Vec<[usize; 3]>, positions: &[Vec3]) -> Self {
        let rest_volume = signed_volume(positions, &faces);
        debug_assert!(rest_volume > 0.0);
        Self {
            faces,
            gradients: vec![Vec3::ZERO; positions.len()],
            rest_volume,
            ratio: 1.0,
            lambda: 0.0,
        }
    }

    pub(super) fn begin_substep(&mut self) {
        self.lambda = 0.0;
    }

    pub(super) fn volume_ratio(&self, positions: &[Vec3]) -> f32 {
        if positions.len() != self.gradients.len() {
            return f32::NAN;
        }
        signed_volume(positions, &self.faces) / self.rest_volume
    }

    pub(super) fn set_target_ratio(&mut self, ratio: f32) {
        if ratio.is_finite() {
            self.ratio = ratio.clamp(AIRBAG_MIN_TARGET, AIRBAG_MAX_TARGET);
        }
    }

    pub(super) fn target_ratio(&self) -> f32 {
        self.ratio
    }

    pub(super) fn is_valid(&self, positions: &[Vec3]) -> bool {
        // Defense against a collapsed or numerically exploded shell. Positive
        // total signed volume does *not* prove no face intersections.
        (0.08..=2.5).contains(&self.volume_ratio(positions))
    }

    pub(super) fn solve(&mut self, positions: &mut [Vec3], inv_mass: &[f32], inv_h2: f32) {
        self.gradients.fill(Vec3::ZERO);
        // Shift the origin for numerical conditioning. For a closed shell the
        // derivative with respect to this origin cancels by telescoping.
        let origin = positions[0];
        let mut six_volume = 0.0;
        for &[i, j, k] in &self.faces {
            let (a, b, c) = (
                positions[i] - origin,
                positions[j] - origin,
                positions[k] - origin,
            );
            let bc = b.cross(c);
            six_volume += a.dot(bc);
            self.gradients[i] += bc;
            self.gradients[j] += c.cross(a);
            self.gradients[k] += a.cross(b);
        }

        // E = K / (2 V0) * (V - target)^2. Solve the scalar residual
        // in actual volume units; gradients above are for 6V.
        let alpha = (self.rest_volume / BULK_PENALTY) * inv_h2;
        let mut denom = alpha;
        let mut max_move_per_lambda = 0.0f32;
        for (g, &w) in self.gradients.iter_mut().zip(inv_mass) {
            *g /= 6.0;
            let l2 = g.length_squared();
            denom += w * l2;
            max_move_per_lambda = max_move_per_lambda.max(w * l2.sqrt());
        }
        if !(denom > 1e-10 && max_move_per_lambda > 1e-8) {
            return;
        }
        let c = six_volume / 6.0 - self.ratio * self.rest_volume;
        // Limit the single pass displacement on a large control jump. The
        // accumulated lambda always uses the displacement actually applied.
        let max_dl = 0.018 / max_move_per_lambda;
        let dl = ((-c - alpha * self.lambda) / denom).clamp(-max_dl, max_dl);
        self.lambda += dl;
        for ((p, g), &w) in positions.iter_mut().zip(&self.gradients).zip(inv_mass) {
            *p += (w * dl) * *g;
        }
    }
}

fn signed_volume(x: &[Vec3], faces: &[[usize; 3]]) -> f32 {
    let origin = x[0];
    let six_volume: f32 = faces
        .iter()
        .map(|&[i, j, k]| (x[i] - origin).dot((x[j] - origin).cross(x[k] - origin)))
        .sum();
    six_volume / 6.0
}

impl Simulation {
    // The renderer uses this static seam mask, not deformed world coordinates.
    // The top panel owns SIDE*SIDE nodes; the bottom appends its interior only.
    #[cfg(feature = "viewer")]
    pub(crate) fn airbag_seam(&self, node: usize) -> bool {
        if self.airbag.is_none() || node >= SIDE * SIDE {
            return false;
        }
        let (i, j) = (node % SIDE, node / SIDE);
        i == 0 || i == SIDE - 1 || j == 0 || j == SIDE - 1
    }

    pub(super) fn airbag(&mut self) {
        let mut ids = [[[0; SIDE]; SIDE]; 2];
        for side in 0..2 {
            for j in 0..SIDE {
                let v = -1.0 + 2.0 * j as f32 / (SIDE - 1) as f32;
                for i in 0..SIDE {
                    let u = -1.0 + 2.0 * i as f32 / (SIDE - 1) as f32;
                    let rim = i == 0 || i == SIDE - 1 || j == 0 || j == SIDE - 1;
                    if side == 1 && rim {
                        // Both panels share a single fully sewn seam, not
                        // coincident independent vertices that may separate.
                        ids[1][j][i] = ids[0][j][i];
                        continue;
                    }
                    let loft = 0.28 * ((1.0 - u.powi(4)) * (1.0 - v.powi(4))).sqrt();
                    let y = CENTER_Y + 0.075 * u - 0.055 * v + if side == 0 { loft } else { -loft };
                    ids[side][j][i] = self.positions.len();
                    self.positions.push(Vec3::new(
                        0.975 * u * (1.0 - 0.24 * v.powi(4)).sqrt(),
                        y,
                        0.825 * v * (1.0 - 0.24 * u.powi(4)).sqrt(),
                    ));
                }
            }
        }

        let mut faces = Vec::with_capacity(4 * (SIDE - 1).pow(2));
        for (side, panel) in ids.iter().enumerate() {
            for j in 0..SIDE - 1 {
                for i in 0..SIDE - 1 {
                    let [a, b, c, d] = [
                        panel[j][i],
                        panel[j][i + 1],
                        panel[j + 1][i],
                        panel[j + 1][i + 1],
                    ];
                    // For the four corners both panels meet at three rim
                    // vertices. Split each corner quad from its corner to
                    // its inner vertex, so no triangle is duplicated.
                    let lower_diag = match (i, j) {
                        (0, 0) => true,
                        (i, 0) if i == SIDE - 2 => false,
                        (0, j) if j == SIDE - 2 => false,
                        (i, j) if i == SIDE - 2 && j == SIDE - 2 => true,
                        _ => (i + j) % 2 == 0,
                    };
                    let pair = if lower_diag {
                        [[a, c, d], [a, d, b]]
                    } else {
                        [[a, c, b], [b, c, d]]
                    };
                    faces.extend(
                        pair.map(|[i, j, k]| if side == 0 { [i, j, k] } else { [i, k, j] }),
                    );
                }
            }
        }

        let mut masses = vec![0.0; self.positions.len()];
        let mut wing = BTreeMap::new();
        let face_split = faces.len() / 2;
        for (face, &[a, b, c]) in faces.iter().enumerate() {
            let [va, vb, vc] = [a, b, c].map(|i| self.positions[i]);
            let mass = 0.42 * 0.5 * (vb - va).cross(vc - va).length();
            for i in [a, b, c] {
                masses[i] += mass / 3.0;
            }
            let panel = face >= face_split;
            for (u, v, opposite) in [(a, b, c), (b, c, a), (c, a, b)] {
                let edge = (u.min(v), u.max(v));
                if let Some((other, first_panel)) = wing.remove(&edge) {
                    let length = self.positions[u].distance(self.positions[v]);
                    let is_seam = panel != first_panel;
                    self.add_edge(u, v, length, if is_seam { 1_750.0 } else { 650.0 });
                    if !is_seam {
                        // Long chord across two adjacent triangles: lightweight
                        // hinge proxy, not a dihedral or material-fit model.
                        let length = self.positions[opposite].distance(self.positions[other]);
                        self.add_edge(opposite, other, length, 4.5);
                    }
                } else {
                    wing.insert(edge, (opposite, panel));
                }
            }
        }
        debug_assert!(wing.is_empty(), "airbag shell must be closed");
        self.inv_mass = masses.into_iter().map(|m| 1.0 / m).collect();
        self.triangles = faces.iter().map(|face| face.map(|i| i as u32)).collect();
        self.airbag = Some(Airbag::new(faces, &self.positions));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Preset;

    #[test]
    fn airbag_is_one_closed_oriented_shell_not_a_tet_mesh() {
        let sim = Simulation::new(Preset::Airbag);
        let pressure = sim.airbag.as_ref().unwrap();
        assert!(sim.tets.is_empty());
        assert_eq!(sim.positions.len(), 514);
        assert_eq!(sim.triangles.len(), 1024);
        assert!((1.0..2.0).contains(&pressure.rest_volume));
        assert!(sim.inv_mass.iter().all(|w| w.is_finite() && *w > 0.0));
        let mut counts = BTreeMap::<_, (usize, i32)>::new();
        for [a, b, c] in sim.triangles {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                let entry = counts.entry((u.min(v), u.max(v))).or_default();
                entry.0 += 1;
                entry.1 += if u < v { 1 } else { -1 };
            }
        }
        assert!(counts.into_values().all(|n| n == (2, 0)));
        let translated: Vec<_> = sim
            .positions
            .iter()
            .map(|&p| p + Vec3::new(12.0, -43.0, 93.0))
            .collect();
        assert!((pressure.volume_ratio(&translated) - 1.0).abs() < 2e-5);
    }

    #[test]
    fn airbag_volume_constraint_moves_to_target_in_both_directions() {
        let mut sim = Simulation::new(Preset::Airbag);
        let pressure = sim.airbag.as_mut().unwrap();
        for ratio in [1.32, 0.72, 1.0] {
            pressure.set_target_ratio(ratio);
            for _ in 0..30 {
                pressure.begin_substep();
                pressure.solve(&mut sim.positions, &sim.inv_mass, 240.0f32.powi(2));
            }
            let actual = pressure.volume_ratio(&sim.positions);
            assert!(
                (ratio - actual).abs() < 0.01,
                "target={ratio} actual={actual}"
            );
        }
        pressure.set_target_ratio(-2.0);
        assert_eq!(pressure.target_ratio(), AIRBAG_MIN_TARGET);
        pressure.set_target_ratio(f32::NAN);
        assert_eq!(pressure.target_ratio(), AIRBAG_MIN_TARGET);
        pressure.set_target_ratio(200.0);
        assert_eq!(pressure.target_ratio(), AIRBAG_MAX_TARGET);
    }

    #[test]
    fn released_shell_settles_on_floor_at_two_inflation_targets() {
        let mut actual = [0.0; 2];
        for (i, target) in [0.65, 1.38].into_iter().enumerate() {
            let mut sim = Simulation::new(Preset::Airbag);
            sim.set_pressure_target(target);
            for _ in 0..120 {
                sim.step(1.0 / 60.0);
            }
            let min_y = sim
                .positions
                .iter()
                .map(|p| p.y)
                .fold(f32::INFINITY, f32::min);
            let ratio = sim.volume_ratio().unwrap();
            eprintln!(
                "airbag target={target} actual={ratio} min_y={min_y} rollbacks={}",
                sim.rollbacks()
            );
            assert_eq!(sim.rollbacks(), 0);
            assert!((0.0..0.02).contains(&min_y));
            assert!((ratio - target).abs() < 0.04);
            actual[i] = ratio;
        }
        assert!(actual[1] - actual[0] > 0.65);
    }
}
