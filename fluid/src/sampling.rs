//! Sampling and one-step coupling in the solver's [0, WIDTH)² tank coordinates.
use crate::{DRY, Error, Simulation, WIDTH};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    /// Surface elevation above the flat bed, in metres.
    pub depth: f32,
    /// Flow in the XZ plane in metres per second.
    pub velocity: [f32; 2],
    pub normal: [f32; 3],
}

/// An impulse delivered to the wet cell containing `position`, in tank-local N·s.
#[derive(Clone, Copy, Debug)]
pub struct PointImpulse {
    pub position: [f32; 2],
    pub impulse: [f32; 2],
}

impl Simulation {
    fn index(&self, [x, z]: [f32; 2]) -> Option<usize> {
        if !(0.0..WIDTH).contains(&x) || !(0.0..WIDTH).contains(&z) {
            return None;
        }
        let cell = |p: f32| ((p * self.n as f32 / WIDTH) as usize).min(self.n - 1);
        Some(cell(z) * self.n + cell(x))
    }

    pub fn is_wet(&self, p: [f32; 2]) -> bool {
        self.index(p)
            .is_some_and(|i| self.cells[i].h > DRY && !self.cells[i].solid)
    }

    /// Interpolate adjacent wet centres. Dry and solid cells are holes, even
    /// at a shoreline where some neighbours can still contain water.
    pub fn sample_column(&self, p: [f32; 2]) -> Option<Column> {
        let i = self.index(p)?;
        let cell = self.cells[i];
        if cell.h <= DRY || cell.solid {
            return None;
        }
        let [x, z] = p.map(|v| (v / self.dx - 0.5).clamp(0., (self.n - 1) as f32));
        let [ix, iz] = [x as usize, z as usize];
        let [tx, tz] = [x.fract(), z.fract()];
        let mut weight = 0.;
        let mut depth = 0.;
        let mut u = 0.;
        let mut v = 0.;
        for (j, wz) in [(iz, 1. - tz), ((iz + 1).min(self.n - 1), tz)] {
            for (k, wx) in [(ix, 1. - tx), ((ix + 1).min(self.n - 1), tx)] {
                let c = self.cells[j * self.n + k];
                if c.h > DRY && !c.solid {
                    let w = wx * wz;
                    weight += w;
                    depth += w * c.h;
                    u += w * c.u;
                    v += w * c.v;
                }
            }
        }
        // The wet cell that owns p always contributes at least a quarter.
        let height = |j: usize| {
            let c = self.cells[j];
            if c.solid || c.h <= DRY { cell.h } else { c.h }
        };
        let [cx, cz] = [i % self.n, i / self.n];
        let dx = height(if cx == 0 { i } else { i - 1 })
            - height(if cx + 1 == self.n { i } else { i + 1 });
        let dz = height(if cz == 0 { i } else { i - self.n })
            - height(if cz + 1 == self.n { i } else { i + self.n });
        let dy = self.dx * 2.;
        let norm = (dx * dx + dy * dy + dz * dz).sqrt();
        Some(Column {
            depth: depth / weight,
            velocity: [u / weight, v / weight],
            normal: [dx / norm, dy / norm, dz / norm],
        })
    }

    /// Apply to the unpublished work grid only. Outside, solid and dry targets
    /// cannot receive momentum. No impulse is retained for a later step.
    pub(super) fn apply_feedback(&mut self, feedback: &[PointImpulse]) -> Result<(), Error> {
        if feedback.len() > 1024 {
            return Err(Error::Capacity);
        }
        const WATER_DENSITY: f32 = 1000.;
        let kg_per_metre = WATER_DENSITY * self.dx * self.dx;
        for p in feedback {
            if !p.position.iter().chain(&p.impulse).all(|v| v.is_finite()) {
                return Err(Error::Impulse);
            }
            let Some(i) = self.index(p.position) else {
                continue;
            };
            let c = &mut self.work[i];
            if c.solid || c.h <= DRY {
                continue;
            }
            let [du, dv] = p.impulse.map(|value| value / (kg_per_metre * c.h));
            if du.abs() > 8. || dv.abs() > 8. {
                return Err(Error::Impulse);
            }
            c.u += du;
            c.v += dv;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Scene;

    #[test]
    fn samples_at_centres_holes_and_extents() {
        let mut sim = Simulation::new(64, Scene::Baffle).unwrap();
        sim.step().unwrap();
        let c = sim.cells()[12 * 64 + 21];
        let s = sim.sample_column([21.5 * 0.125, 12.5 * 0.125]).unwrap();
        assert_eq!(s.depth, c.h);
        assert_eq!(s.velocity, [c.u, c.v]);
        assert!(s.normal[0] > 0.);
        assert!(sim.sample_column([0., 0.]).is_some());
        for p in [[4., 4.], [-0.01, 5.], [8., 0.], [4., 8.], [f32::NAN, 1.]] {
            assert!(sim.sample_column(p).is_none());
        }
        let dry = Simulation::new(64, Scene::Inlet).unwrap();
        assert!(dry.sample_column([0.5, 4.]).is_none());
    }

    #[test]
    fn point_impulses_are_transactional_and_do_not_change_volume() {
        let mut sim = Simulation::new(64, Scene::Still).unwrap();
        sim.controls.damping = 0.;
        let pulse = PointImpulse {
            position: [2., 2.],
            impulse: [1., 0.],
        };
        let mut invalid = pulse;
        invalid.impulse[0] = f32::NAN;
        assert_eq!(
            sim.step_with_feedback(&[pulse, invalid]),
            Err(Error::Impulse)
        );
        assert_eq!(sim.stats().step, 0);
        assert!(sim.cells().iter().all(|c| c.u == 0.));
        let mut outside = pulse;
        outside.position[0] = -1.;
        sim.step_with_feedback(&[pulse, outside]).unwrap();
        let momentum = sim
            .cells()
            .iter()
            .map(|c| f64::from(c.h * c.u))
            .sum::<f64>()
            * 1000.
            * 0.125_f64.powi(2);
        assert!((momentum - 1.).abs() < 1e-5);
        assert!((sim.stats().volume - 64.).abs() < 1e-6);
    }
}
