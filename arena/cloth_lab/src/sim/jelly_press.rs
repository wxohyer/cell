//! Opt-in Jelly press fixture. CPU-only, one-sided kinematic contact; no force sensing.
use super::{Preset, Simulation, contact, volume};
use glam::Vec3;

pub const JELLY_PLATEN_HALF_EXTENT: f32 = 0.95;
pub const JELLY_PLATEN_THICKNESS: f32 = 0.084;
const TOP: f32 = 2.16;
const BOTTOM: f32 = 0.86;
const PERIOD: f64 = 5.0;
const SETTLE: f64 = 1.20;
const DOWN_END: f64 = 2.40;
const HOLD_END: f64 = 2.90;
const UP_END: f64 = 4.00;

pub(super) fn platen_y(time: f64) -> f32 {
    let phase = time.rem_euclid(PERIOD);
    let interpolate = |start: f64, end: f64, a: f32, b: f32| {
        let t = ((phase - start) / (end - start)) as f32;
        a + (b - a) * (t * t * (3.0 - 2.0 * t))
    };
    if phase < SETTLE || phase >= UP_END {
        TOP
    } else if phase < DOWN_END {
        interpolate(SETTLE, DOWN_END, TOP, BOTTOM)
    } else if phase < HOLD_END {
        BOTTOM
    } else {
        interpolate(HOLD_END, UP_END, BOTTOM, TOP)
    }
}

pub(super) fn project_platen(p: &mut Vec3, old: Vec3, y: f32) {
    let depth = p.y - y;
    if depth > 0.0 && p.x.abs().max(p.z.abs()) <= JELLY_PLATEN_HALF_EXTENT {
        contact(p, old, -Vec3::Y, depth, 0.10);
    }
}

impl Simulation {
    /// Switch fixture and restart from a known state; other scenes are untouched.
    pub fn set_jelly_press_enabled(&mut self, enabled: bool) -> bool {
        if self.preset != Preset::Jelly {
            return false;
        }
        if enabled != self.jelly_press_enabled {
            self.jelly_press_enabled = enabled;
            self.reset();
        }
        true
    }

    /// Underside of the horizontal platen, in world metres.
    pub fn jelly_platen_y(&self) -> Option<f32> {
        self.jelly_press_enabled.then(|| platen_y(self.time))
    }

    /// Height and smallest signed current/rest tetrahedron volume ratio.
    pub fn jelly_press_metrics(&self) -> Option<(f32, f32)> {
        if !self.jelly_press_enabled {
            return None;
        }
        let (lo, hi) = self
            .positions
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p.y), hi.max(p.y))
            });
        let min_tet = self.tets.iter().fold(f32::INFINITY, |v, t| {
            v.min(volume(t.ids.map(|i| self.positions[i])) / t.rest)
        });
        Some((hi - lo, min_tet))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::FLOOR_Y;

    #[test]
    fn platen_is_one_sided_and_bounded() {
        for (p, expected) in [
            (Vec3::new(0.0, 0.5, 0.0), 0.5),
            (Vec3::new(0.0, 1.0, 0.0), BOTTOM),
            (Vec3::new(1.0, 1.0, 0.0), 1.0),
        ] {
            let mut actual = p;
            project_platen(&mut actual, p, BOTTOM);
            assert_eq!(actual.y, expected);
        }
    }

    #[test]
    fn jelly_press_repeats_and_recovers_without_inversion() {
        const TICKS_PER_CYCLE: usize = 300;
        let mut sim = Simulation::new(Preset::Jelly);
        assert!(sim.jelly_platen_y().is_none());
        assert!(sim.set_jelly_press_enabled(true));
        let mut compressed = [f32::INFINITY; 3];
        let mut recovered = [0.0; 3];
        let mut min_tet = f32::INFINITY;
        let mut max_volume_error = 0.0f32;
        for tick in 1..=3 * TICKS_PER_CYCLE {
            sim.step(1.0 / 60.0);
            let (height, local_min) = sim.jelly_press_metrics().unwrap();
            let ratio = sim.volume_ratio().unwrap();
            let y = sim.jelly_platen_y().unwrap();
            let min_y = sim
                .positions
                .iter()
                .map(|p| p.y)
                .fold(f32::INFINITY, f32::min);
            let max_y = sim
                .positions
                .iter()
                .map(|p| p.y)
                .fold(f32::NEG_INFINITY, f32::max);
            let cycle = (tick - 1) / TICKS_PER_CYCLE;
            assert!(height.is_finite() && local_min > 0.0 && ratio.is_finite());
            assert!(min_y >= FLOOR_Y - 1e-6 && max_y <= y + 1e-6);
            min_tet = min_tet.min(local_min);
            max_volume_error = max_volume_error.max((ratio - 1.0).abs());
            if (sim.time.rem_euclid(PERIOD) - 2.65).abs() < 0.20 {
                compressed[cycle] = compressed[cycle].min(height);
            }
            recovered[cycle] = height;
        }
        eprintln!(
            "compressed={compressed:?} recovered={recovered:?} min_tet={min_tet} max_volume_error={max_volume_error} rollbacks={}",
            sim.rollbacks()
        );
        assert_eq!(sim.rollbacks(), 0);
        assert!(min_tet > 0.70 && max_volume_error < 0.02);
        for (low, high) in compressed.into_iter().zip(recovered) {
            assert!(low <= BOTTOM + 0.01 && high >= 1.0 && high - low >= 0.13);
        }
        assert!((recovered[2] - recovered[1]).abs() < 0.02);
        sim.reset();
        assert_eq!(sim.jelly_platen_y(), Some(TOP));
        assert!(sim.set_jelly_press_enabled(false));
        assert_eq!(sim.positions, Simulation::new(Preset::Jelly).positions);
        assert!(!Simulation::new(Preset::Drape).set_jelly_press_enabled(true));
    }
}
