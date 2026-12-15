//! Unconstrained swatch released from rest. Only gravity, damping, the
//! normal air drag, shell self-contact, and the static floor act on it.
use super::{Contact, FLOOR_Y, SHELL, Simulation};
use glam::{Quat, Vec3};

pub const FLOOR_DROP_SIDE: usize = 21;
const WIDTH: f32 = 2.55;
const CONTACT_THICKNESS: f32 = 0.019;
pub(super) const FLOOR_DROP_FRICTION: f32 = 0.92;

/// Two-sided quadratic drag from still air, based on the locally deformed
/// sheet normal. The explicit step is capped to avoid reversing the velocity.
pub(super) fn air_drag(
    previous: &[Vec3],
    i: usize,
    velocity: &mut Vec3,
    h: f32,
    fabric: super::Fabric,
) {
    const N: usize = FLOOR_DROP_SIDE;
    let (col, row) = (i % N, i / N);
    let lr = previous[row * N + (col + 1).min(N - 1)] - previous[row * N + col.saturating_sub(1)];
    let ud = previous[(row + 1).min(N - 1) * N + col] - previous[row.saturating_sub(1) * N + col];
    let n = ud.cross(lr).normalize_or_zero();
    let normal_speed = velocity.dot(n);
    let coeff = match fabric {
        super::Fabric::Satin => 1.10,
        super::Fabric::Cotton => 0.90,
    };
    *velocity -= n * normal_speed * (coeff * h * normal_speed.abs()).min(0.85);
}

impl Simulation {
    pub(super) fn floor_drop(&mut self, enable_contact: bool) {
        self.sheet(FLOOR_DROP_SIDE);
        let scale = WIDTH / 3.1;
        // The slight two-axis tilt makes the first contact a single corner.
        // A low, smooth initial sag seeds asymmetry without prescribing any
        // crease or per-frame animation.
        let tilt = Quat::from_rotation_y(-0.26)
            * Quat::from_rotation_z(0.51)
            * Quat::from_rotation_x(0.70);
        for (p, inverse_mass) in self.positions.iter_mut().zip(&mut self.inv_mass) {
            let x = p.x * scale;
            let z = p.z * scale;
            let sag = 0.18 * (2.1 * x + 1.7 * z).sin() + 0.09 * (2.8 * z - 1.1 * x).cos();
            *p = tilt * Vec3::new(x, sag, z) + Vec3::new(0.0, 1.96, 0.0);
            *inverse_mass /= scale * scale;
        }
        for edge in &mut self.edges {
            edge.rest *= scale;
        }
        if enable_contact {
            self.self_contact = Some(Contact::new(
                &self.triangles,
                &self.positions,
                CONTACT_THICKNESS,
            ));
        }
    }

    /// Number of vertices currently within 3 mm of the floor contact band.
    pub fn floor_drop_touching(&self) -> Option<usize> {
        (self.preset == super::Preset::FloorDrop).then(|| {
            self.positions
                .iter()
                .filter(|p| p.y <= FLOOR_Y + SHELL + 0.003)
                .count()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{Fabric, Preset};

    #[test]
    fn still_air_damps_only_the_normal_motion_of_a_flat_patch() {
        let flat: Vec<_> = (0..FLOOR_DROP_SIDE * FLOOR_DROP_SIDE)
            .map(|i| {
                Vec3::new(
                    (i % FLOOR_DROP_SIDE) as f32,
                    0.0,
                    (i / FLOOR_DROP_SIDE) as f32,
                )
            })
            .collect();
        let mut v = Vec3::new(1.0, -4.0, 0.2);
        air_drag(
            &flat,
            FLOOR_DROP_SIDE + 1,
            &mut v,
            1.0 / 240.0,
            Fabric::Satin,
        );
        assert!(v.y > -4.0 && v.y < 0.0);
        assert_eq!(v.x, 1.0);
        assert_eq!(v.z, 0.2);
    }

    #[test]
    fn floor_drop_releases_from_rest_and_corner_lands_before_the_rest() {
        let mut sim = Simulation::new(Preset::FloorDrop);
        let initial = sim.positions.clone();
        assert!(sim.self_contact_enabled());
        assert!(sim.velocity.iter().all(|v| *v == Vec3::ZERO));
        assert!(sim.positions.iter().all(|p| p.y > 0.45));
        let lowest = initial
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.y.total_cmp(&b.y))
            .unwrap()
            .0;
        assert!(
            [
                0,
                FLOOR_DROP_SIDE - 1,
                FLOOR_DROP_SIDE * (FLOOR_DROP_SIDE - 1),
                initial.len() - 1
            ]
            .contains(&lowest)
        );
        let mut first = None;
        let mut mostly = None;
        let mut max_fold = 0.0_f32;
        for tick in 1..=210 {
            sim.step(1.0 / 60.0);
            assert!(
                sim.positions
                    .iter()
                    .all(|p| p.is_finite() && p.y >= FLOOR_Y + SHELL - 1e-6)
            );
            let count = sim.floor_drop_touching().unwrap();
            if count > 0 && first.is_none() {
                assert!(sim.positions[lowest].y <= FLOOR_Y + SHELL + 0.003);
                assert!(count <= 12);
                first = Some(tick);
            }
            if count >= initial.len() / 2 && mostly.is_none() {
                mostly = Some(tick);
            }
            if tick > 55 && tick <= 150 {
                max_fold = max_fold.max(sim.positions.iter().map(|p| p.y).fold(0.0, f32::max));
            }
        }
        let first = first.expect("corner never reached floor");
        let later = mostly.expect("swatch never settled");
        let settled_mean_speed =
            sim.velocity.iter().map(|v| v.length()).sum::<f32>() / sim.velocity.len() as f32;
        eprintln!(
            "first contact tick={first}, mostly on ground tick={later}, late fold height={max_fold:.4} m, mean settled speed={settled_mean_speed:.5} m/s"
        );
        assert!((18..=38).contains(&first));
        assert!(later >= first + 5 && later <= 171);
        assert!(max_fold > 0.035);
        assert!(settled_mean_speed < 0.11);
        assert_eq!(sim.rollbacks(), 0);
        assert_eq!(sim.self_contact_metrics().2, 0);
        sim.reset();
        assert_eq!(sim.positions, initial);
    }

    #[test]
    fn cotton_also_settles_without_rollback() {
        let mut sim = Simulation::with_fabric(Preset::FloorDrop, Fabric::Cotton);
        for _ in 0..210 {
            sim.step(1.0 / 60.0);
        }
        assert_eq!(sim.rollbacks(), 0);
        assert!(sim.floor_drop_touching().unwrap() >= sim.positions.len() / 2);
        assert!(
            sim.positions
                .iter()
                .all(|p| p.is_finite() && p.y >= FLOOR_Y + SHELL - 1e-6)
        );
    }
}
