//! 粒子检查器的全局、发射器、表面层与体积层数值字段读写。

use cell_3d::effects::{EffectAsset, Motion, SurfaceGeometry, UvTransform};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlobalField {
    DurationTicks,
    Seed,
    Wind(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EmitterField {
    Window(usize),
    Rate,
    Restitution,
    Friction,
    Life(usize),
    Translation(usize),
    BurstTick,
    BurstCount,
    Speed(usize),
    ConeDegrees,
    Acceleration(usize),
    PathRadius,
    OutputIntensity,
    UvScroll(usize),
    FbCols,
    FbRows,
    FbCount,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceField {
    Window(usize),
    Intensity,
    QuadSize(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VolumeField {
    Extinction,
    Density,
    NoiseScale,
    FlowFreq,
    Color(usize),
    Smoke,
    Soot,
    Billow,
}

impl GlobalField {
    pub(super) fn read(self, d: &EffectAsset) -> f64 {
        match self {
            Self::DurationTicks => f64::from(d.duration_ticks),
            Self::Seed => f64::from(d.seed),
            Self::Wind(axis) => f64::from(d.wind.0[axis]),
        }
    }

    pub(super) fn write(self, d: &mut EffectAsset, value: f64) -> bool {
        match self {
            Self::DurationTicks => d.duration_ticks = value as u32,
            Self::Seed => d.seed = value as u32,
            Self::Wind(axis) => d.wind.0[axis] = value as f32,
        }
        true
    }
}

impl EmitterField {
    pub(super) fn read(
        self,
        d: &EffectAsset,
        emitter_index: usize,
        burst_index: usize,
    ) -> Option<f64> {
        let e = d.emitter(emitter_index)?;
        match self {
            Self::Window(i) => Some(f64::from(e.window[i])),
            Self::Rate => Some(f64::from(e.rate_per_second)),
            Self::Restitution => Some(e.collision.restitution),
            Self::Friction => Some(e.collision.friction),
            Self::Life(i) => Some(f64::from(e.lifetime_ticks[i])),
            Self::Translation(axis) => Some(e.transform.translation[axis]),
            Self::BurstTick => e.bursts.get(burst_index).map(|b| f64::from(b.tick)),
            Self::BurstCount => e.bursts.get(burst_index).map(|b| f64::from(b.count)),
            Self::Speed(i) => match e.motion {
                Motion::Ballistic { speed, .. } => Some(speed[i]),
                _ => None,
            },
            Self::ConeDegrees => match e.motion {
                Motion::Ballistic { cone_degrees, .. } => Some(cone_degrees),
                _ => None,
            },
            Self::Acceleration(axis) => match e.motion {
                Motion::Ballistic { acceleration, .. } => Some(acceleration[axis]),
                _ => None,
            },
            Self::PathRadius => match e.motion {
                Motion::Path { radius, .. } => Some(radius),
                _ => None,
            },
            Self::OutputIntensity => Some(e.output.intensity),
            Self::UvScroll(axis) => Some(e.output.uv.unwrap_or_default().scroll_per_second[axis]),
            Self::FbCols => e.output.flipbook.map(|f| f64::from(f.columns)),
            Self::FbRows => e.output.flipbook.map(|f| f64::from(f.rows)),
            Self::FbCount => e.output.flipbook.map(|f| f64::from(f.frame_count)),
        }
    }

    pub(super) fn write(
        self,
        d: &mut EffectAsset,
        emitter_index: usize,
        burst_index: usize,
        value: f64,
    ) -> Result<bool, String> {
        let Some(e) = d.emitter_mut(emitter_index) else {
            return Ok(false);
        };
        match self {
            Self::Window(i) => {
                e.window[i] = value as u32;
                Ok(true)
            }
            Self::Restitution | Self::Friction => {
                if !(0. ..=1.).contains(&value) {
                    return Err("碰撞系数应在 0 到 1 之间".into());
                }
                let slot = if self == Self::Restitution {
                    &mut e.collision.restitution
                } else {
                    &mut e.collision.friction
                };
                let changed = *slot != value;
                *slot = value;
                Ok(changed)
            }
            Self::Rate => {
                e.rate_per_second = value as u32;
                Ok(true)
            }
            Self::Life(i) => {
                e.lifetime_ticks[i] = value as u32;
                Ok(true)
            }
            Self::Translation(axis) => {
                e.transform.translation[axis] = value;
                Ok(true)
            }
            Self::BurstTick | Self::BurstCount => {
                let Some(b) = e.bursts.get_mut(burst_index) else {
                    return Ok(false);
                };
                if self == Self::BurstTick {
                    b.tick = value as u32;
                } else {
                    b.count = value as u32;
                }
                Ok(true)
            }
            Self::Speed(i) => {
                let Motion::Ballistic { speed, .. } = &mut e.motion else {
                    return Ok(false);
                };
                speed[i] = value;
                Ok(true)
            }
            Self::ConeDegrees => {
                let Motion::Ballistic { cone_degrees, .. } = &mut e.motion else {
                    return Ok(false);
                };
                *cone_degrees = value;
                Ok(true)
            }
            Self::Acceleration(axis) => {
                let Motion::Ballistic { acceleration, .. } = &mut e.motion else {
                    return Ok(false);
                };
                acceleration[axis] = value;
                Ok(true)
            }
            Self::PathRadius => {
                let Motion::Path { radius, .. } = &mut e.motion else {
                    return Ok(false);
                };
                *radius = value;
                Ok(true)
            }
            Self::OutputIntensity => {
                e.output.intensity = value;
                Ok(true)
            }
            Self::UvScroll(axis) => {
                let uv = e.output.uv.get_or_insert_with(UvTransform::default);
                uv.scroll_per_second[axis] = value;
                if *uv == UvTransform::default() {
                    e.output.uv = None;
                }
                Ok(true)
            }
            Self::FbCols | Self::FbRows | Self::FbCount => {
                let Some(fb) = &mut e.output.flipbook else {
                    return Ok(false);
                };
                match self {
                    Self::FbCols => fb.columns = value as u32,
                    Self::FbRows => fb.rows = value as u32,
                    _ => fb.frame_count = value as u32,
                }
                Ok(true)
            }
        }
    }
}

impl SurfaceField {
    pub(super) fn read(self, d: &EffectAsset, surface_index: usize) -> Option<f64> {
        let s = d.surfaces.get(surface_index)?;
        match self {
            Self::Window(i) => Some(f64::from(s.window[i])),
            Self::Intensity => Some(s.output.intensity),
            Self::QuadSize(axis) => match s.geometry {
                SurfaceGeometry::Quad { size } => Some(size[axis]),
                _ => None,
            },
        }
    }

    pub(super) fn write(self, d: &mut EffectAsset, surface_index: usize, value: f64) -> bool {
        let Some(s) = d.surfaces.get_mut(surface_index) else {
            return false;
        };
        match self {
            Self::Window(i) => s.window[i] = value as u32,
            Self::Intensity => s.output.intensity = value,
            Self::QuadSize(axis) => {
                let SurfaceGeometry::Quad { size } = &mut s.geometry else {
                    return false;
                };
                size[axis] = value;
            }
        }
        true
    }
}

impl VolumeField {
    pub(super) fn read(
        self,
        d: &EffectAsset,
        volume_index: usize,
        color_index: usize,
    ) -> Option<f64> {
        let v = d.volumes.get(volume_index)?;
        Some(match self {
            Self::Extinction => v.optics.extinction,
            Self::Density => v.optics.density,
            Self::NoiseScale => v.noise.scale,
            Self::FlowFreq => v.noise.flow_frequency,
            Self::Color(axis) => v.color_over_phase.get(color_index)?.value[axis],
            Self::Smoke => v.optics.smoke_density,
            Self::Soot => v.optics.soot,
            Self::Billow => v.optics.billow,
        })
    }

    pub(super) fn write(
        self,
        d: &mut EffectAsset,
        volume_index: usize,
        color_index: usize,
        value: f64,
    ) -> bool {
        let Some(v) = d.volumes.get_mut(volume_index) else {
            return false;
        };
        match self {
            Self::Extinction => v.optics.extinction = value,
            Self::Density => v.optics.density = value,
            Self::NoiseScale => v.noise.scale = value,
            Self::FlowFreq => v.noise.flow_frequency = value,
            Self::Color(axis) => {
                let Some(k) = v.color_over_phase.get_mut(color_index) else {
                    return false;
                };
                k.value[axis] = value;
            }
            Self::Smoke => v.optics.smoke_density = value,
            Self::Soot => v.optics.soot = value,
            Self::Billow => v.optics.billow = value,
        }
        true
    }
}
