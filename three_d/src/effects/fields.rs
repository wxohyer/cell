//! Read-only physical fields at one accepted simulation step. No asset or GPU ownership.
use super::{EffectWind, FireDraw, MAX_EFFECT_SYSTEMS, ParticleDraw};
use crate::asset::{AssetError, AssetResult, LocalId, require};
use math::core::Affine3d;

mod feedback;
mod fluid;
pub use feedback::{FieldFeedback, FieldImpulse};
pub use fluid::{FluidCell, FluidGrid};

/// Scope is one runtime view. The host supplies the final mounted instance ID and
/// advances generation on seek, reset, grid/pose replacement or device change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldStamp {
    pub instance: u64,
    pub generation: u64,
    pub cycle: i64,
    /// Completed 1/60 s steps, independent of the desired playback phase.
    pub step: u32,
}

type Vector = [f64; 3];

/// Tangent plane at the closest boundary. Negative distance means inside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldContact {
    pub distance: f64,
    pub normal: Vector,
    pub boundary_velocity: Vector,
}

/// SI vectors in the query space. Density is a non-negative relative scalar.
/// None means no data. A measured zero still participates in mixing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldSample {
    pub velocity: Option<Vector>,
    pub acceleration: Option<Vector>,
    pub density: Option<f64>,
    pub contact: Option<FieldContact>,
}

fn finite(v: Vector) -> bool {
    v.into_iter().all(f64::is_finite)
}

fn length([x, y, z]: Vector) -> f64 {
    x.hypot(y).hypot(z)
}

impl From<EffectWind> for FieldSample {
    fn from(wind: EffectWind) -> Self {
        Self {
            acceleration: Some(wind.0.map(f64::from)),
            ..Self::default()
        }
    }
}

impl FieldSample {
    fn validate(self) -> AssetResult<()> {
        require(
            self.velocity.is_none_or(finite)
                && self.acceleration.is_none_or(finite)
                && self.density.is_none_or(|d| d.is_finite() && d >= 0.)
                && self.contact.is_none_or(|c| {
                    c.distance.is_finite()
                        && finite(c.boundary_velocity)
                        && finite(c.normal)
                        && (length(c.normal) - 1.).abs() <= 1e-5
                }),
            "physical field sample",
        )
    }

    fn transformed(self, forward: Affine3d, inverse: Affine3d) -> AssetResult<Self> {
        self.validate()?;
        let mut out = Self {
            velocity: self.velocity.map(|v| forward.transform_vector(v)),
            acceleration: self.acceleration.map(|a| forward.transform_vector(a)),
            ..self
        };
        if let Some(c) = self.contact {
            // For x' = A x + b, transform the local tangent plane by A^-T.
            let cols = inverse.columns();
            let n = std::array::from_fn(|i| super::evaluate::dot(cols[i], c.normal));
            let scale = length(n);
            require(scale.is_finite() && scale > 0., "field contact transform")?;
            out.contact = Some(FieldContact {
                distance: c.distance / scale,
                normal: n.map(|v| v / scale),
                boundary_velocity: forward.transform_vector(c.boundary_velocity),
            });
        }
        out.validate()?;
        Ok(out)
    }

    /// Acceleration only. The fire solver's 50 m/s² cap must not limit particle motion.
    pub fn fire_wind(self) -> AssetResult<EffectWind> {
        self.validate()?;
        let a = self.acceleration.unwrap_or_default();
        let norm = length(a);
        require(norm.is_finite(), "field acceleration magnitude")?;
        let scale = (norm / 49.999).max(1.);
        Ok(EffectWind(a.map(|v| (v / scale) as f32)))
    }

    /// Exact displacement for a uniform acceleration held throughout the particle's life.
    pub(super) fn apply_uniform_acceleration(self, point: &mut Vector, seconds: f64) {
        if let Some(a) = self.acceleration {
            for (x, a) in point.iter_mut().zip(a) {
                *x += 0.5 * a * seconds * seconds;
            }
        }
    }
}

/// Column-major local-to-world transform, prepared once per anchored field.
#[derive(Clone, Copy, Debug)]
pub struct FieldSpace {
    forward: Affine3d,
    inverse: Affine3d,
}

impl FieldSpace {
    pub const WORLD: Self = Self {
        forward: Affine3d::IDENTITY,
        inverse: Affine3d::IDENTITY,
    };

    pub fn new(matrix: [[f64; 4]; 4]) -> AssetResult<Self> {
        require(
            matrix.map(|col| col[3]) == [0., 0., 0., 1.],
            "non-affine field anchor",
        )?;
        let forward = super::volume_evaluate::affine(matrix);
        let inverse = forward
            .try_inverse()
            .ok_or(AssetError::Invalid("singular field anchor"))?;
        Ok(Self { forward, inverse })
    }

    pub fn to_local(self, sample: FieldSample) -> AssetResult<FieldSample> {
        sample.transformed(self.inverse, self.forward)
    }

    pub fn to_world(self, sample: FieldSample) -> AssetResult<FieldSample> {
        sample.transformed(self.forward, self.inverse)
    }
}

/// An immutable solver view. Sparse holes and out-of-domain positions return None.
/// Values use the provider's local coordinates. Never advance the solver here.
pub trait FieldProvider {
    fn sample_local(&self, point: Vector) -> Option<FieldSample>;
}

struct Source<'a> {
    system: &'a LocalId,
    space: FieldSpace,
    weight: f64,
    provider: &'a dyn FieldProvider,
}

/// One instance and one completed step. System ID order makes reduction independent of UI order.
pub struct FieldSnapshot<'a> {
    stamp: FieldStamp,
    sources: Vec<Source<'a>>,
}

/// Bind all providers before publishing a read-only snapshot to either solver.
pub struct FieldBindings<'a> {
    stamp: FieldStamp,
    sources: Vec<Source<'a>>,
}

impl<'a> FieldBindings<'a> {
    pub fn new(stamp: FieldStamp) -> Self {
        Self {
            stamp,
            sources: Vec::new(),
        }
    }

    pub fn bind(
        &mut self,
        stamp: FieldStamp,
        system: &'a LocalId,
        space: FieldSpace,
        weight: f64,
        provider: &'a dyn FieldProvider,
    ) -> AssetResult<()> {
        require(self.stamp == stamp, "stale field source")?;
        require((0.0..=1.0).contains(&weight), "field weight")?;
        if self.sources.len() >= MAX_EFFECT_SYSTEMS {
            return Err(AssetError::Budget);
        }
        let index = match self.sources.binary_search_by_key(&system, |s| s.system) {
            Ok(_) => return Err(AssetError::Invalid("duplicate field system")),
            Err(index) => index,
        };
        self.sources.insert(
            index,
            Source {
                system,
                space,
                weight,
                provider,
            },
        );
        Ok(())
    }

    /// Bind measured data only. A FireDraw by itself contains no velocity or density.
    pub fn bind_fire(
        &mut self,
        stamp: FieldStamp,
        fire: &'a FireDraw,
        weight: f64,
        provider: &'a dyn FieldProvider,
    ) -> AssetResult<()> {
        require(stamp.cycle == fire.cycle, "fire field cycle")?;
        self.bind(
            stamp,
            &fire.system,
            FieldSpace::new(fire.local_to_world)?,
            weight,
            provider,
        )
    }

    pub fn freeze(self) -> FieldSnapshot<'a> {
        FieldSnapshot {
            stamp: self.stamp,
            sources: self.sources,
        }
    }
}

impl FieldSnapshot<'_> {
    pub fn sample_particle(
        &self,
        stamp: FieldStamp,
        particle: &ParticleDraw,
    ) -> AssetResult<Option<FieldSample>> {
        self.sample_world(stamp, particle.position, None)
    }

    /// Return contributions from other systems in solver-local coordinates.
    /// The uniform wind in FireDraw is already applied separately.
    pub fn sample_fire(
        &self,
        stamp: FieldStamp,
        fire: &FireDraw,
        local: Vector,
    ) -> AssetResult<Option<FieldSample>> {
        require(stamp.cycle == fire.cycle, "fire field cycle")?;
        let space = FieldSpace::new(fire.local_to_world)?;
        self.sample_world(
            stamp,
            space.forward.transform_point(local),
            Some(&fire.system),
        )?
        .map(|s| space.to_local(s))
        .transpose()
    }

    pub fn sample_world(
        &self,
        stamp: FieldStamp,
        point: Vector,
        exclude: Option<&LocalId>,
    ) -> AssetResult<Option<FieldSample>> {
        require(stamp == self.stamp, "stale field query")?;
        require(finite(point), "field query position")?;
        let mut mixed = FieldSample::default();
        let mut velocity_weight = 0.;
        for source in &self.sources {
            if source.weight == 0. || Some(source.system) == exclude {
                continue;
            }
            let local = source.space.inverse.transform_point(point);
            require(finite(local), "field local position")?;
            let Some(value) = source.provider.sample_local(local) else {
                continue;
            };
            let sample = source.space.to_world(value)?;
            let weight = source.weight;
            for (target, value) in [
                (&mut mixed.velocity, sample.velocity),
                (&mut mixed.acceleration, sample.acceleration),
            ] {
                if let Some(value) = value {
                    for (sum, v) in target.get_or_insert([0.; 3]).iter_mut().zip(value) {
                        *sum += weight * v;
                    }
                }
            }
            if sample.velocity.is_some() {
                velocity_weight += weight;
            }
            if let Some(density) = sample.density {
                *mixed.density.get_or_insert(0.) += weight * density;
            }
            if let Some(c) = sample.contact
                && mixed.contact.is_none_or(|old| c.distance < old.distance)
            {
                mixed.contact = Some(c);
            }
        }
        if let Some(v) = mixed.velocity {
            mixed.velocity = Some(v.map(|x| x / velocity_weight));
        }
        mixed.validate()?;
        Ok((mixed != FieldSample::default()).then_some(mixed))
    }
}

#[cfg(test)]
mod tests;
