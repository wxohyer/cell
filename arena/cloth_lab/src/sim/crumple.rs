//! Prescribed four-jaw rig driving actual cloth contacts. No cloth vertex is
//! attached to, teleported by, or rescaled with an actuator.
use super::{Contact, Simulation, contact};
use glam::Vec3;

pub const CRUMPLE_SIDE: usize = 19;
pub const CRUMPLE_END_SECS: f64 = 4.2;
const THICKNESS: f32 = 0.024;
const MARGIN: f32 = 0.012;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrumpleJaw {
    /// Horizontal inward normal. The face leans outward with height.
    pub inward: Vec3,
    pub distance: f32,
    pub slope: f32,
}
impl CrumpleJaw {
    pub fn face_point(self, y: f32) -> Vec3 {
        -self.inward * (self.distance + self.slope * y) + Vec3::Y * y
    }

    fn normal(self) -> Vec3 {
        (self.inward + Vec3::Y * self.slope).normalize()
    }
}

fn eased(t: f64, start: f64, end: f64) -> f32 {
    let x = ((t - start) / (end - start)).clamp(0.0, 1.0);
    (x * x * (3.0 - 2.0 * x)) as f32
}

pub(super) fn jaws_at(t: f64) -> [CrumpleJaw; 4] {
    // Equal end clearances with deliberately unequal timing. The second axis
    // engages after the first has buckled, so the crease directions cross.
    let yaw = 0.22 * eased(t, 1.3, 3.9);
    let (s, c) = yaw.sin_cos();
    let x = Vec3::new(c, 0.0, s);
    let z = Vec3::new(-s, 0.0, c);
    let directions = [x, -x, z, -z];
    let starts = [0.36, 0.57, 1.19, 1.37];
    let ends = [2.37, 2.52, 3.18, 3.41];
    let ramp = [0.33, 0.15, 0.27, 0.19];
    std::array::from_fn(|i| {
        let close = eased(t, starts[i], ends[i]);
        let tuck = eased(t, 2.65, CRUMPLE_END_SECS);
        CrumpleJaw {
            inward: directions[i],
            distance: 1.73 - 1.17 * close - 0.19 * tuck,
            slope: ramp[i] * (1.0 - 0.42 * tuck),
        }
    })
}

pub(super) fn pad_y_at(t: f64) -> f32 {
    // The last push folds the tall ridges back into the centre. The slightly
    // rounded pressure envelope is high at the middle and lower at the rim.
    2.50 - 1.75 * eased(t, 2.30, CRUMPLE_END_SECS)
}

pub(super) fn project_jaws(p: &mut Vec3, previous: Vec3, jaws: &[CrumpleJaw; 4], pad_y: f32) {
    for &jaw in jaws {
        let n = jaw.normal();
        let depth = MARGIN - (*p - jaw.face_point(0.0)).dot(n);
        if depth > 0.0 {
            // Inclined contact has an upward component. A low coefficient
            // leaves the edge free to slide and tuck, not stick to a corner.
            contact(p, previous, n, depth, 0.11);
        }
    }
    let r2 = p.x * p.x + p.z * p.z;
    let curvature = 0.25;
    let cap = pad_y - curvature * r2.min(1.35);
    if p.y > cap - MARGIN {
        let n = if r2 < 1.35 {
            Vec3::new(-2.0 * curvature * p.x, -1.0, -2.0 * curvature * p.z).normalize()
        } else {
            Vec3::NEG_Y
        };
        contact(p, previous, n, (p.y - cap + MARGIN) * -n.y, 0.075);
    }
}

impl Simulation {
    pub(super) fn crumple(&mut self, enabled: bool) {
        self.sheet(CRUMPLE_SIDE);
        for p in &mut self.positions {
            let (x, z) = (p.x, p.z);
            // Only an initial seed, small enough to look like laid cloth.
            p.y = 0.051 + 0.013 * (4.3 * x - 3.1 * z).sin() + 0.009 * (6.0 * z + x).cos();
        }
        if enabled {
            self.self_contact = Some(Contact::new(&self.triangles, &self.positions, THICKNESS));
        }
    }

    pub fn crumple_jaws(&self) -> Option<[CrumpleJaw; 4]> {
        (self.preset == super::Preset::Crumple).then(|| jaws_at(self.time))
    }

    pub fn crumple_cap_y(&self) -> Option<f32> {
        (self.preset == super::Preset::Crumple).then(|| pad_y_at(self.time))
    }

    pub fn crumple_phase(&self) -> Option<&'static str> {
        self.crumple_jaws().map(|_| match self.time {
            t if t < 0.36 => "展开",
            t if t < 1.19 => "第一道折叠",
            t if t < 2.65 => "交错揉褶",
            t if t < CRUMPLE_END_SECS => "合拢",
            _ => "保持",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Preset;

    #[test]
    fn four_jaws_close_from_clearance_and_hold() {
        let sim = Simulation::new(Preset::Crumple);
        let start = jaws_at(0.0);
        assert!(sim.positions.iter().all(|p| {
            start
                .iter()
                .all(|jaw| (*p - jaw.face_point(0.0)).dot(jaw.normal()) > MARGIN)
        }));
        assert_eq!(jaws_at(CRUMPLE_END_SECS), jaws_at(15.0));
        let mut p = Vec3::new(0.8, 0.10, 0.0);
        let previous = p;
        project_jaws(&mut p, previous, &jaws_at(4.2), pad_y_at(4.2));
        assert!(p.x < 0.8 && p.y > 0.10);
    }

    #[test]
    fn full_roll_compacts_and_keeps_contact() {
        let mut sim = Simulation::new(Preset::Crumple);
        let edges = sim.triangles.clone();
        assert!(sim.self_contact_enabled());
        let area = |sim: &Simulation| {
            sim.triangles
                .iter()
                .map(|&f| {
                    let [a, b, c] = f.map(|v| sim.positions[v as usize]);
                    0.5 * (b - a).cross(c - a).length()
                })
                .sum::<f32>()
        };
        let starting_area = area(&sim);
        let mut peak_height = 0.0_f32;
        for tick in 1..=310 {
            sim.step(1.0 / 60.0);
            if [1, 60, 120, 180, 240, 310].contains(&tick) {
                let (lo, hi) = sim.positions.iter().fold(
                    (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                    |(lo, hi), &p| {
                        assert!(p.is_finite());
                        (lo.min(p), hi.max(p))
                    },
                );
                peak_height = peak_height.max(hi.y);
                eprintln!(
                    "crumple tick={tick} lo={lo:?} hi={hi:?} contact={:?}",
                    sim.self_contact_metrics()
                );
                if tick == 310 {
                    assert!(hi.x - lo.x < 1.23 && hi.z - lo.z < 1.23);
                    assert!(hi.y > 0.24 && hi.y < 0.84 && lo.y > 0.0);
                }
            }
        }
        assert_eq!(sim.rollbacks(), 0);
        assert_eq!(sim.triangles, edges);
        assert!(peak_height > 0.24);
        assert!(sim.self_contact_metrics().1 > 0);
        let retained = area(&sim) / starting_area;
        eprintln!("retained cloth surface area={retained:.5}");
        assert!(
            (0.79..1.16).contains(&retained),
            "excessive surface compression or stretching: {retained}"
        );
        sim.reset();
        assert_eq!(sim.crumple_jaws(), Some(jaws_at(0.0)));
        assert!(sim.self_contact_enabled());
    }
}
