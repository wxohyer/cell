use crate::{Cell, DRY, DT, Error, Scene, Stats, WIDTH};

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Rect {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Rect {
    pub(super) fn snap(self, n: usize, dx: f32) -> Result<Self, Error> {
        if !self.valid() {
            return Err(Error::Geometry);
        }
        let edge = |p: f32| {
            let i = (0..n).find(|i| (*i as f32 + 0.5) * dx >= p).unwrap_or(n);
            (i as f32 * dx).min(WIDTH)
        };
        let snapped = Self {
            min: self.min.map(edge),
            max: self.max.map(edge),
        };
        if !snapped.valid() {
            return Err(Error::Geometry);
        }
        Ok(snapped)
    }

    fn valid(self) -> bool {
        (0..2).all(|i| self.min[i] >= 0. && self.max[i] <= WIDTH && self.min[i] < self.max[i])
    }

    pub fn contains(self, x: f32, z: f32) -> bool {
        (self.min[0]..self.max[0]).contains(&x) && (self.min[1]..self.max[1]).contains(&z)
    }
}

pub const BAFFLE: Rect = Rect {
    min: [3.6, 2.],
    max: [4.4, 6.],
};
pub const INLET: Rect = Rect {
    min: [0.25, 3.],
    max: [1., 5.],
};
pub const OUTLET: Rect = Rect {
    min: [7., 3.],
    max: [7.75, 5.],
};

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Controls {
    /// Requested delivery and maximum removal rates in m³/s.
    pub inflow: f32,
    pub outflow: f32,
    /// Uniform acceleration along X and Z, m/s².
    pub force: [f32; 2],
    /// Linear velocity decay rate, s⁻¹.
    pub damping: f32,
}

impl Controls {
    pub(super) fn preset(scene: Scene) -> Self {
        let (inflow, outflow) = match scene {
            Scene::Baffle => (1.2, 1.2),
            Scene::Inlet => (1.4, 0.55),
            _ => (0., 0.),
        };
        Self {
            inflow,
            outflow,
            force: [0.; 2],
            damping: 0.12,
        }
    }

    pub(super) fn validate(self) -> Result<(), Error> {
        if (0.0..=4.).contains(&self.inflow)
            && (0.0..=4.).contains(&self.outflow)
            && (0.0..=10.).contains(&self.damping)
            && self.force.into_iter().all(|a| (-8.0..=8.).contains(&a))
        {
            Ok(())
        } else {
            Err(Error::Controls)
        }
    }

    pub(super) fn accelerate(self, cells: &mut [Cell]) {
        let decay = (-self.damping * DT).exp();
        let [du, dv] = self.force.map(|a| a * DT);
        for c in cells.iter_mut().filter(|c| c.h > DRY) {
            c.u = (c.u + du) * decay;
            c.v = (c.v + dv) * decay;
        }
    }
}

#[derive(Default, Clone)]
pub(super) struct Ports {
    inlet: Vec<usize>,
    outlet: Vec<usize>,
}

impl Ports {
    pub fn register(&mut self, index: usize, x: f32, z: f32) {
        if INLET.contains(x, z) {
            self.inlet.push(index);
        }
        if OUTLET.contains(x, z) {
            self.outlet.push(index);
        }
    }

    pub fn exchange(&self, cells: &mut [Cell], area: f64, controls: &Controls, stats: &mut Stats) {
        if controls.inflow > 0. && !self.inlet.is_empty() {
            let added = f64::from(controls.inflow) * f64::from(DT);
            let dh = (added / (area * self.inlet.len() as f64)) as f32;
            for &i in &self.inlet {
                let c = &mut cells[i];
                // The incoming jet has +X velocity of 1.5 m/s. Mix its momentum.
                let h = c.h + dh;
                if h > DRY {
                    c.u = (c.h * c.u + dh * 1.5) / h;
                    c.v *= c.h / h;
                }
                c.h = h;
            }
            stats.inflow += added;
        }
        if controls.outflow > 0. && !self.outlet.is_empty() {
            let requested = f64::from(controls.outflow) * f64::from(DT);
            let dh = (requested / (area * self.outlet.len() as f64)) as f32;
            for &i in &self.outlet {
                let c = &mut cells[i];
                let removed = dh.min(c.h);
                // Extract momentum in proportion to depth, keeping the local velocity.
                c.h -= removed;
                if c.h <= DRY {
                    c.u = 0.;
                    c.v = 0.;
                }
                stats.outflow += area * f64::from(removed);
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct Impulse {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub strength: f32,
}

impl Impulse {
    pub fn apply(&self, cells: &mut [Cell], n: usize, dx: f32) {
        let range = |centre: f32| {
            let start = ((centre - self.radius) / dx).floor() as usize;
            let end = ((centre + self.radius) / dx).ceil() as usize;
            start..end.min(n)
        };
        for j in range(self.z) {
            for i in range(self.x) {
                let c = &mut cells[j * n + i];
                if c.h <= DRY {
                    continue;
                }
                let x = ((i as f32 + 0.5) * dx - self.x) / self.radius;
                let z = ((j as f32 + 0.5) * dx - self.z) / self.radius;
                let r = (x * x + z * z).sqrt();
                // Smooth radial profile, zero at the centre and at the edge.
                if r < 1. {
                    let velocity = 4. * self.strength * (1. - r);
                    c.u += x * velocity;
                    c.v += z * velocity;
                }
            }
        }
    }
}
