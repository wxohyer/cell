//! Identity-free, immutable lights for a Host's temporary Model preview.
use super::{StaticRenderError, area_lighting::MAX_RENDER_LIGHTS};
use cell_3d::{
    light::PunctualLight,
    projection::{ProjectedLight, ProjectedLightId},
};
use math::core::Affine3d;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum PreviewLight {
    Punctual {
        light: PunctualLight,
        world: Affine3d,
    },
    /// One-sided parallelogram, facing cross(u,v). Linear radiance, not total flux.
    Rectangle {
        corner: [f64; 3],
        u: [f64; 3],
        v: [f64; 3],
        radiance: [f64; 3],
    },
}

#[derive(Clone, Debug)]
struct PunctualPreview {
    light: PunctualLight,
    world: Affine3d,
}

/// At most 96 packed lights, using the existing camera ABI. Each rectangle occupies 16 slots.
/// This quadrature has no area-light shadows; no author identity or document is created.
/// Immutable allocation owner. Hosts may register this Arc independently;
/// view clones retain the same payload after an outer source snapshot is gone.
#[derive(Debug)]
pub struct PreviewLightPayload {
    lights: Vec<PunctualPreview>,
}
impl PreviewLightPayload {
    /// Direct Rust payload, excluding its Arc header and allocator bookkeeping.
    pub fn retained_layout_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.lights.capacity() * std::mem::size_of::<PunctualPreview>()
    }
}
#[derive(Clone, Debug)]
pub struct PreparedPreviewLights(Arc<PreviewLightPayload>);
impl PreparedPreviewLights {
    fn packed_count(lights: &[PreviewLight]) -> Result<usize, StaticRenderError> {
        lights.iter().try_fold(0usize, |n, light| {
            n.checked_add(if matches!(light, PreviewLight::Rectangle { .. }) {
                16
            } else {
                1
            })
            .filter(|v| *v <= MAX_RENDER_LIGHTS)
            .ok_or(StaticRenderError::Budget("preview lights"))
        })
    }
    /// Before allocation; includes the opaque payload, requested Vec and Arc header.
    pub fn managed_peak_bytes(lights: &[PreviewLight]) -> Result<usize, StaticRenderError> {
        Ok(std::mem::size_of::<PreviewLightPayload>()
            + 2 * std::mem::size_of::<usize>()
            + Self::packed_count(lights)? * std::mem::size_of::<PunctualPreview>())
    }
    pub fn allocation_owner(&self) -> Arc<PreviewLightPayload> {
        self.0.clone()
    }
    pub fn prepare(lights: &[PreviewLight]) -> Result<Self, StaticRenderError> {
        let count = Self::packed_count(lights)?;
        let mut packed = Vec::with_capacity(count);
        for light in lights {
            match light {
                PreviewLight::Punctual { light, world } => {
                    light.validate()?;
                    let direction = world.transform_vector([0., 0., -1.]);
                    let length = direction[0].hypot(direction[1]).hypot(direction[2]);
                    if !world.is_finite() || !length.is_finite() || length == 0. {
                        return Err(StaticRenderError::NonFinite);
                    }
                    packed.push(PunctualPreview {
                        light: light.clone(),
                        world: *world,
                    });
                }
                PreviewLight::Rectangle {
                    corner,
                    u,
                    v,
                    radiance,
                } => {
                    if !corner
                        .iter()
                        .chain(u)
                        .chain(v)
                        .chain(radiance)
                        .all(|v| v.is_finite())
                        || radiance.iter().any(|v| *v < 0.)
                    {
                        return Err(StaticRenderError::NonFinite);
                    }
                    let cross = [
                        u[1] * v[2] - u[2] * v[1],
                        u[2] * v[0] - u[0] * v[2],
                        u[0] * v[1] - u[1] * v[0],
                    ];
                    let area = cross[0].hypot(cross[1]).hypot(cross[2]);
                    if !area.is_finite() || area <= 0. {
                        return Err(StaticRenderError::NonFinite);
                    }
                    let normal = cross.map(|v| v / area);
                    let peak = radiance.into_iter().copied().fold(0f64, f64::max);
                    let color = if peak > 0. {
                        radiance.map(|v| v / peak)
                    } else {
                        [0.; 3]
                    };
                    let sample = PunctualLight::Spot {
                        color_linear: color,
                        intensity_candela: peak * area / 16.,
                        range_meters: None,
                        inner_cone_angle_rad: 0.,
                        outer_cone_angle_rad: std::f64::consts::FRAC_PI_2,
                    };
                    sample.validate()?;
                    for index in 0..16 {
                        let a = ((index % 4) as f64 + 0.5) / 4.;
                        let b = ((index / 4) as f64 + 0.5) / 4.;
                        let p = std::array::from_fn(|i| corner[i] + u[i] * a + v[i] * b);
                        let world = Affine3d::from_columns([*u, *v, normal.map(|v| -v), p]);
                        if !world.is_finite() {
                            return Err(StaticRenderError::NonFinite);
                        }
                        packed.push(PunctualPreview {
                            light: sample.clone(),
                            world,
                        });
                    }
                }
            }
        }
        Ok(Self(Arc::new(PreviewLightPayload { lights: packed })))
    }
    pub fn packed_light_count(&self) -> usize {
        self.0.lights.len()
    }
}

#[derive(Clone, Copy)]
pub(super) struct LightRef<'a> {
    pub light: &'a PunctualLight,
    pub world: &'a Affine3d,
    pub id: Option<&'a ProjectedLightId>,
}
#[derive(Clone, Copy)]
pub(super) enum LightSlice<'a> {
    Author(&'a [ProjectedLight]),
    Preview(&'a PreparedPreviewLights),
}
impl<'a> LightSlice<'a> {
    pub fn len(self) -> usize {
        match self {
            Self::Author(v) => v.len(),
            Self::Preview(v) => v.0.lights.len(),
        }
    }
    pub fn iter(self) -> impl Iterator<Item = LightRef<'a>> {
        (0..self.len()).map(move |i| match self {
            Self::Author(v) => LightRef {
                light: &v[i].light,
                world: &v[i].world,
                id: Some(&v[i].id),
            },
            Self::Preview(v) => LightRef {
                light: &v.0.lights[i].light,
                world: &v.0.lights[i].world,
                id: None,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rectangle() -> PreviewLight {
        PreviewLight::Rectangle {
            corner: [4., 5., 6.],
            u: [2., 0., 0.],
            v: [1., 3., 0.],
            radiance: [2., 4., 1.],
        }
    }
    #[test]
    fn rectangle_retains_energy_orientation_and_shear_without_identity() {
        let prepared = PreparedPreviewLights::prepare(&[rectangle()]).unwrap();
        let owner = prepared.allocation_owner();
        assert_eq!(
            owner.retained_layout_bytes() + 2 * std::mem::size_of::<usize>(),
            PreparedPreviewLights::managed_peak_bytes(&[rectangle()]).unwrap()
        );
        assert_eq!(prepared.packed_light_count(), 16);
        let lights: Vec<_> = LightSlice::Preview(&prepared).iter().collect();
        assert_eq!(lights[0].world.columns()[3], [4.375, 5.375, 6.]);
        let total: [f64; 3] = std::array::from_fn(|i| {
            lights
                .iter()
                .map(|l| l.light.color()[i] * l.light.intensity())
                .sum()
        });
        assert_eq!(total, [12., 24., 6.]);
        assert!(
            lights
                .iter()
                .all(|l| l.id.is_none() && l.world.transform_vector([0., 0., -1.])[2] > 0.)
        );
    }
    #[test]
    fn packed_budget_and_degenerate_input_fail_before_publishing() {
        assert_eq!(
            PreparedPreviewLights::prepare(&vec![rectangle(); 6])
                .unwrap()
                .packed_light_count(),
            96
        );
        assert!(PreparedPreviewLights::prepare(&vec![rectangle(); 7]).is_err());
        let mut light = rectangle();
        if let PreviewLight::Rectangle { u, .. } = &mut light {
            *u = [0.; 3];
        }
        assert!(PreparedPreviewLights::prepare(&[light]).is_err());
        assert!(
            PreparedPreviewLights::prepare(&[PreviewLight::Punctual {
                light: PunctualLight::Directional {
                    color_linear: [1.; 3],
                    illuminance_lux: 1.
                },
                world: Affine3d::from_columns([[1., 0., 0.], [0., 1., 0.], [0.; 3], [0.; 3]]),
            }])
            .is_err()
        );
        let mut light = rectangle();
        if let PreviewLight::Rectangle { radiance, .. } = &mut light {
            *radiance = [f64::NAN; 3];
        }
        assert!(PreparedPreviewLights::prepare(&[light]).is_err());
    }
}
