//! A read-only shallow-water field. Tracers sample step n in tank space and
//! exchange impulses through the shared world-space n+1 feedback protocol.
use super::{LocalId, SceneFluidRenderer, simulation::Layer};
use cell_3d::{
    asset::{AssetError, AssetResult},
    effects::fields::{
        FieldBindings, FieldImpulse, FieldProvider, FieldSample, FieldSpace, FieldStamp,
    },
};
use cell_fluid::{DT, INLET, PointImpulse, Simulation, WIDTH};
use math::core::Affine3d;
use std::sync::Arc;

const HALF: f32 = WIDTH * 0.5;

/// In world units, sampled at a horizontal location. Immersion is the water
/// thickness above the query point, clamped to the available depth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterColumn {
    pub depth: f64,
    pub surface_y: f64,
    pub immersion: f64,
    pub normal: [f64; 3],
    pub velocity: [f64; 3],
}

/// Immutable state at a completed solver step. Holding this snapshot keeps
/// its grid alive. Obtain a new snapshot after seeking or changing the source.
#[derive(Clone)]
pub struct ShallowWaterField {
    stamp: FieldStamp,
    system: LocalId,
    grid: Arc<Simulation>,
    space: FieldSpace,
    anchor: Affine3d,
    inverse: Affine3d,
}

impl SceneFluidRenderer {
    /// Only accepted layers can be queried. Staging or dropping a candidate
    /// does not change the result.
    pub fn field(&self, instance: u64, system: &LocalId) -> Option<ShallowWaterField> {
        let pool = self.clock.0.lock().ok()?;
        let layer = pool
            .accepted
            .iter()
            .find(|l| l.instance == instance && l.draw.system == *system)?;
        ShallowWaterField::new(layer).ok()
    }
}

impl ShallowWaterField {
    pub(super) fn new(layer: &Layer) -> AssetResult<Self> {
        let matrix = layer.draw.local_to_world;
        let anchor = Affine3d::from_columns(matrix.map(|[x, y, z, _]| [x, y, z]));
        Ok(Self {
            stamp: FieldStamp {
                instance: layer.instance,
                generation: layer.generation,
                cycle: layer.draw.cycle,
                step: layer
                    .sim
                    .stats()
                    .step
                    .try_into()
                    .map_err(|_| AssetError::Budget)?,
            },
            system: layer.draw.system.clone(),
            grid: layer.sim.clone(),
            space: FieldSpace::new(matrix)?,
            anchor,
            inverse: anchor
                .try_inverse()
                .ok_or(AssetError::Invalid("fluid transform"))?,
        })
    }

    pub fn stamp(&self) -> FieldStamp {
        self.stamp
    }

    pub fn bind<'a>(&'a self, bindings: &mut FieldBindings<'a>) -> AssetResult<()> {
        bindings.bind(self.stamp, &self.system, self.space, 1., self)
    }

    /// The shared field contributes only measured flow. Smoke density,
    /// a second copy of the global wind and collision planes are not injected.
    pub fn sample_world(
        &self,
        stamp: FieldStamp,
        world: [f64; 3],
    ) -> AssetResult<Option<FieldSample>> {
        let mut bindings = FieldBindings::new(stamp);
        self.bind(&mut bindings)?;
        bindings.freeze().sample_world(stamp, world, None)
    }

    /// Also available above the surface for locating the waterline.
    pub fn column(&self, world: [f64; 3]) -> Option<WaterColumn> {
        if !world.into_iter().all(f64::is_finite) {
            return None;
        }
        let local = self.inverse.transform_point(world);
        let c = self.grid.sample_column(tank(local))?;
        let depth = self.anchor.columns()[1][1] * f64::from(c.depth);
        let surface_y = self.anchor.columns()[3][1] + depth;
        let normal = self.anchor.transform_vector(c.normal.map(f64::from));
        let length = normal[0].hypot(normal[1]).hypot(normal[2]);
        let velocity =
            self.anchor
                .transform_vector([f64::from(c.velocity[0]), 0., f64::from(c.velocity[1])]);
        if !depth.is_finite()
            || !surface_y.is_finite()
            || !length.is_finite()
            || length == 0.
            || !velocity.into_iter().all(f64::is_finite)
        {
            return None;
        }
        Some(WaterColumn {
            depth,
            surface_y,
            normal: normal.map(|n| n / length),
            velocity,
            immersion: (surface_y - world[1]).clamp(0., depth),
        })
    }
}

fn tank([x, _, z]: [f64; 3]) -> [f32; 2] {
    [x, z].map(|v| (v + f64::from(HALF)) as f32)
}

impl FieldProvider for ShallowWaterField {
    fn sample_local(&self, point: [f64; 3]) -> Option<FieldSample> {
        let c = self.grid.sample_column(tank(point))?;
        if !(0.0..=f64::from(c.depth)).contains(&point[1]) {
            return None;
        }
        Some(FieldSample {
            velocity: Some([f64::from(c.velocity[0]), 0., f64::from(c.velocity[1])]),
            ..Default::default()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tracer {
    p: [f32; 2],
    velocity: [f32; 2],
}

impl Tracer {
    // Fixed work even for an empty tank. Unsuccessful markers are invisible
    // until their next wet spawn. No random state escapes a discarded frame.
    pub(super) fn spawn(sim: &Simulation, seed: u32, id: u32) -> Self {
        let mut state = seed.wrapping_add(id.wrapping_mul(0x9e37_79b9))
            ^ (sim.stats().step as u32).wrapping_mul(0x85eb_ca6b);
        let mut random = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / 16_777_216.
        };
        let mut p = [0.; 2];
        for attempt in 0..8 {
            p = if sim.controls.inflow > 0. && (attempt == 7 || (id % 4 == 0 && attempt == 0)) {
                std::array::from_fn(|k| INLET.min[k] + random() * (INLET.max[k] - INLET.min[k]))
            } else {
                [random() * WIDTH, random() * WIDTH]
            };
            if sim.is_wet(p) {
                break;
            }
        }
        Self {
            p,
            velocity: [0.; 2],
        }
    }

    pub(super) fn position(&self, sim: &Simulation) -> Option<[f32; 3]> {
        Some([
            self.p[0] - HALF,
            sim.sample_column(self.p)?.depth,
            self.p[1] - HALF,
        ])
    }

    fn advect(&mut self, sim: &Simulation) {
        // Check each crossed half-cell, sliding along blocked faces. Never
        // teleport through a one-cell wall, even during a fast draining step.
        let max = self.velocity[0].abs().max(self.velocity[1].abs());
        let steps = (max * DT * 2. * sim.n() as f32 / WIDTH)
            .ceil()
            .clamp(1., 16.) as u32;
        for _ in 0..steps {
            for k in 0..2 {
                let mut next = self.p;
                next[k] += self.velocity[k] * (DT / steps as f32);
                if sim.is_wet(next) {
                    self.p = next;
                } else {
                    self.velocity[k] = 0.;
                }
            }
        }
    }
}

impl ShallowWaterField {
    pub(super) fn transport(
        &self,
        tracers: &mut [Tracer],
        seed: u32,
        feedback: bool,
    ) -> AssetResult<Vec<PointImpulse>> {
        let mut bindings = FieldBindings::new(self.stamp);
        self.bind(&mut bindings)?;
        let snapshot = bindings.freeze();
        let mut batch = feedback
            .then(|| snapshot.feedback(self.stamp, &self.system))
            .transpose()?;
        for (id, t) in tracers.iter_mut().enumerate() {
            if !self.grid.is_wet(t.p) {
                *t = Tracer::spawn(&self.grid, seed, id as u32);
            }
            let local = [
                f64::from(t.p[0]) - f64::from(HALF),
                0.,
                f64::from(t.p[1]) - f64::from(HALF),
            ];
            let Some(v) = self.sample_local(local).and_then(|s| s.velocity) else {
                continue;
            };
            // Relax over a few fixed steps so the marker has a finite inertial response.
            let dv = [0, 1].map(|k| (v[k * 2] as f32 - t.velocity[k]) * 0.65);
            if let Some(batch) = &mut batch {
                // A 2 g marker exerts the opposite drag impulse. Limit its
                // effective mass in thin films to avoid accelerating a dry front.
                let dx = WIDTH / self.grid.n() as f32;
                let cell = self.grid.cells()
                    [(t.p[1] / dx) as usize * self.grid.n() + (t.p[0] / dx) as usize];
                let mass = f64::from((0.01 * 1000. * cell.h * dx * dx).min(0.002));
                batch.push(FieldImpulse {
                    point: self.anchor.transform_point(local),
                    impulse: self.anchor.transform_vector([
                        -mass * f64::from(dv[0]),
                        0.,
                        -mass * f64::from(dv[1]),
                    ]),
                })?;
            }
            t.velocity[0] += dv[0];
            t.velocity[1] += dv[1];
            t.advect(&self.grid);
        }
        let Some(batch) = batch else {
            return Ok(Vec::new());
        };
        let next = FieldStamp {
            step: self.stamp.step + 1,
            ..self.stamp
        };
        Ok(batch
            .into_next_step(next, &self.system)?
            .into_iter()
            .map(|entry| {
                let v = self.inverse.transform_vector(entry.impulse);
                PointImpulse {
                    position: tank(self.inverse.transform_point(entry.point)),
                    impulse: [v[0] as f32, v[2] as f32],
                }
            })
            .collect())
    }
}
