//! Main directional or environment shadow, plus bounded six-face fire shadows.
mod point;
mod smoke;
use super::*;
use bytemuck::{Pod, Zeroable};
use cell_3d::light::PunctualLight;
pub(super) use point::{ShadowMaps, ShadowPlan, point_slots};
use smoke::{MAX_SMOKE, SmokeRegion};
pub(super) use smoke::{SMOKE_EDGE, SmokeVolume};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirectionalShadowSettings {
    pub resolution: u32,
    pub receiver_bias: f32,
    pub normal_bias: f32,
    pub max_map_bytes: u64,
    pub max_bounds_work: usize,
}
impl Default for DirectionalShadowSettings {
    fn default() -> Self {
        Self {
            resolution: 1024,
            receiver_bias: 0.0005,
            normal_bias: 0.0015,
            max_map_bytes: 16 * 1024 * 1024,
            max_bounds_work: 262144,
        }
    }
}
impl DirectionalShadowSettings {
    pub fn validate(self) -> Result<(), StaticRenderError> {
        if self.resolution == 0
            || !self.resolution.is_power_of_two()
            || !self.receiver_bias.is_finite()
            || !(0.0..=0.05).contains(&self.receiver_bias)
            || !self.normal_bias.is_finite()
            || !(0.0..=0.1).contains(&self.normal_bias)
            || self.max_bounds_work == 0
        {
            return Err(StaticRenderError::NonFinite);
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DirectionalShadowStatus {
    #[default]
    Disabled,
    Active {
        resolution: u32,
    },
    EnvironmentVisibility {
        resolution: u32,
    },
    NoDirectionalLight,
    NoCasters,
    NoReceivers,
    BoundsBudget,
    DeviceLimits,
    Budget,
    InvalidBounds,
}
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(super) struct ShadowUniform {
    pub matrix: [[f32; 4]; 4],
    pub params: [f32; 4],
    pub point_indices: [u32; 4],
    flags: [u32; 4],
    smoke: [SmokeRegion; MAX_SMOKE],
}
pub(super) const MATRIX_BYTES: u64 = size_of::<[[f32; 4]; 4]>() as u64;
pub(super) const SHADOW_UNIFORM_BYTES: u64 = std::mem::size_of::<ShadowUniform>() as u64;
pub(super) struct DirectionalPlan {
    pub uniform: ShadowUniform,
    pub direction: [f64; 3],
    pub resolution: u32,
}
pub(super) struct ShadowShared {
    pub layout: wgpu::BindGroupLayout,
    pub sampler: wgpu::Sampler,
    linear: wgpu::Sampler,
    smoke_packer: std::sync::OnceLock<cell_fire::library::smoke_shadow::SmokePacker>,
}
impl ShadowShared {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("shadow.receiver.layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(SHADOW_UNIFORM_BYTES),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2Array,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D3,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            }),
            smoke_packer: Default::default(),
            linear: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("shadow.smoke.sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("shadow.pcf.sampler"),
                compare: Some(wgpu::CompareFunction::LessEqual),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                ..Default::default()
            }),
        }
    }
}
pub(super) struct ShadowTargets {
    pub view: wgpu::TextureView,
    pub faces: Vec<wgpu::TextureView>,
    pub point_view: wgpu::TextureView,
    smoke: wgpu::TextureView,
    pub camera: wgpu::Buffer,
    pub camera_binding: wgpu::BindGroup,
    pub uniform: wgpu::Buffer,
    pub binding: wgpu::BindGroup,
    pub maps: ShadowMaps,
}
impl ShadowTargets {
    pub fn new(renderer: &StaticSceneRenderer, shared: &ShadowShared, maps: ShadowMaps) -> Self {
        let device = &renderer.device;
        let depth = |label, size, layers| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: layers,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        // When smoke is the sole caster, a single unreferenced depth texel
        // satisfies both depth bindings without drawing six empty faces.
        let directional = (maps.directional != 0 || maps.point_size == 0)
            .then(|| depth("shadow.directional.depth", maps.directional.max(1), 1));
        let points = (maps.point_size != 0)
            .then(|| depth("shadow.fire.depth", maps.point_size, maps.layers()));
        let smoke = smoke::atlas(device, maps.smoke);
        let first = directional
            .as_ref()
            .or(points.as_ref())
            .expect("active shadow map");
        let array = points.as_ref().unwrap_or(first);
        let layer = |t: &wgpu::Texture, index| {
            t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: index,
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let view = layer(first, 0);
        let faces = (0..maps.layers()).map(|i| layer(array, i)).collect();
        let point_view = array.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow.camera"),
            size: super::lighting::CAMERA_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_binding =
            renderer
                .builtins
                .black_studio
                .binding(device, &renderer.view_layout, &camera);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow.receiver.uniform"),
            size: SHADOW_UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow.receiver"),
            layout: &shared.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&shared.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&point_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&smoke),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&shared.linear),
                },
            ],
        });
        Self {
            faces,
            point_view,
            smoke,
            view,
            camera,
            camera_binding,
            uniform,
            binding,
            maps,
        }
    }
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 1e-12).then(|| a.map(|v| v / l))
}
pub(super) struct ShadowLighting {
    pub volume_receiver: bool,
    pub mode: ShadingMode,
    pub scene_lights: bool,
    pub studio_intensity: f32,
    pub environment_visibility: Option<[f32; 4]>,
}

fn validate_map(
    renderer: &StaticSceneRenderer,
    settings: DirectionalShadowSettings,
) -> Result<(), DirectionalShadowStatus> {
    if settings.resolution > renderer.device.limits().max_texture_dimension_2d
        || renderer.device.limits().max_bind_groups < 4
    {
        return Err(DirectionalShadowStatus::DeviceLimits);
    }
    if u64::from(settings.resolution).pow(2) * 4 > settings.max_map_bytes {
        return Err(DirectionalShadowStatus::Budget);
    }
    Ok(())
}

fn studio_direction() -> [f64; 3] {
    unit([-0.4364358, -0.8728716, -0.2182179]).unwrap()
}

pub(super) fn prepare(
    renderer: &StaticSceneRenderer,
    lights: super::preview_lighting::LightSlice<'_>,
    camera: StaticCamera,
    settings: DirectionalShadowSettings,
    lighting: ShadowLighting,
    transforms: Option<&BTreeMap<cell_3d::projection::DrawIdentity, math::core::Affine3d>>,
) -> Result<DirectionalPlan, DirectionalShadowStatus> {
    let ShadowLighting {
        volume_receiver,
        mode,
        scene_lights,
        studio_intensity,
        environment_visibility,
    } = lighting;
    if !matches!(mode, ShadingMode::Scene | ShadingMode::MaterialPreview) {
        return Err(DirectionalShadowStatus::Disabled);
    }
    validate_map(renderer, settings)?;
    let direct = if mode == ShadingMode::MaterialPreview && studio_intensity > 0.0 {
        Some((studio_direction(), 0))
    } else if scene_lights {
        let mut candidates: Vec<_> = lights
            .iter()
            .enumerate()
            .filter(|(_, l)| {
                matches!(l.light, PunctualLight::Directional { .. }) && l.light.intensity() > 0.
            })
            .collect();
        candidates.sort_by(|a, b| {
            let score = |l: &super::preview_lighting::LightRef<'_>| {
                dot(l.light.color(), [0.2126, 0.7152, 0.0722]) * l.light.intensity()
            };
            score(&b.1)
                .total_cmp(&score(&a.1))
                .then(a.1.id.cmp(&b.1.id))
                .then(a.0.cmp(&b.0))
        });
        if let Some((index, light)) = candidates.first() {
            Some((
                unit(light.world.transform_vector([0., 0., -1.]))
                    .ok_or(DirectionalShadowStatus::InvalidBounds)?,
                *index,
            ))
        } else {
            None
        }
    } else {
        None
    };
    // Nonnegative selects a direct light; a negative value carries the weight
    // of the environment lobe. No camera or material layout changes.
    let (direction, selector) = if let Some((direction, index)) = direct {
        (direction, index as f32)
    } else if let Some([x, y, z, weight]) = environment_visibility {
        ([-f64::from(x), -f64::from(y), -f64::from(z)], -weight)
    } else {
        return Err(DirectionalShadowStatus::NoDirectionalLight);
    };
    if !renderer
        .draws
        .iter()
        .any(|(d, m, _)| d.cast_shadows && !renderer.materials[m].blend)
    {
        return Err(DirectionalShadowStatus::NoCasters);
    }
    if !volume_receiver && !renderer.draws.iter().any(|(d, _, _)| d.receive_shadows) {
        return Err(DirectionalShadowStatus::NoReceivers);
    }
    fit_map(renderer, camera, settings, direction, selector, transforms)
}

/// Only the XZ reference plane receives this map. The caller has verified that
/// the opaque pass contains a caster, even in an unlit BaseColor preview.
pub(super) fn prepare_studio(
    renderer: &StaticSceneRenderer,
    camera: StaticCamera,
    settings: DirectionalShadowSettings,
    transforms: Option<&BTreeMap<cell_3d::projection::DrawIdentity, math::core::Affine3d>>,
) -> Result<DirectionalPlan, DirectionalShadowStatus> {
    validate_map(renderer, settings)?;
    let mut plan = fit_map(
        renderer,
        camera,
        settings,
        studio_direction(),
        0.,
        transforms,
    )?;
    // Zero texel size disables directional lookup by both surface and volume
    // lights. The plane shader gets the actual dimensions from the texture.
    plan.uniform.params[3] = 0.;
    Ok(plan)
}

fn fit_map(
    renderer: &StaticSceneRenderer,
    camera: StaticCamera,
    settings: DirectionalShadowSettings,
    direction: [f64; 3],
    selector: f32,
    transforms: Option<&BTreeMap<cell_3d::projection::DrawIdentity, math::core::Affine3d>>,
) -> Result<DirectionalPlan, DirectionalShadowStatus> {
    let up_hint = if direction[1].abs() > 0.95 {
        [1., 0., 0.]
    } else {
        [0., 1., 0.]
    };
    let right = unit(cross(direction, up_hint)).unwrap();
    let up = cross(right, direction);
    let axes = [right, up, direction];
    // Anchor the texel grid to a stable world chunk, not the moving camera origin.
    // Rebasing the chunk first retains local precision in large-coordinate scenes.
    let first = renderer.draws[0].0.world.columns()[3];
    let anchor: [f64; 3] = std::array::from_fn(|i| (first[i] / 1024.0).floor() * 1024.0);
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    let mut work = 0usize;
    for (draw, _, _) in &renderer.draws {
        if !draw.cast_shadows && !draw.receive_shadows {
            continue;
        }
        let world = draw
            .scene_id
            .as_ref()
            .and_then(|id| transforms.and_then(|t| t.get(id)))
            .unwrap_or(&draw.world);
        let bounds = renderer.geometries[&draw.geometry].bounds;
        let joint_count = draw.skin_palette.as_ref().map_or(1, |p| p.len());
        work = work
            .checked_add(joint_count * 8)
            .ok_or(DirectionalShadowStatus::BoundsBudget)?;
        if work > settings.max_bounds_work {
            return Err(DirectionalShadowStatus::BoundsBudget);
        }
        for joint in 0..joint_count {
            for corner in 0..8 {
                let mut p = std::array::from_fn(|i| {
                    if corner & (1 << i) == 0 {
                        bounds.min[i]
                    } else {
                        bounds.max[i]
                    }
                });
                if let Some(palette) = &draw.skin_palette {
                    let m = &palette[joint];
                    p = std::array::from_fn(|r| {
                        f64::from(m[0][r]) * p[0]
                            + f64::from(m[1][r]) * p[1]
                            + f64::from(m[2][r]) * p[2]
                            + f64::from(m[3][r])
                    });
                }
                // Rebase translation before adding local coordinates, preserving large origins.
                let p = world.transform_vector(p);
                let t = world.columns()[3];
                let relative = std::array::from_fn(|i| p[i] + (t[i] - anchor[i]));
                for i in 0..3 {
                    let v = dot(axes[i], relative);
                    if !v.is_finite() {
                        return Err(DirectionalShadowStatus::InvalidBounds);
                    }
                    low[i] = low[i].min(v);
                    high[i] = high[i].max(v);
                }
            }
        }
    }
    let mut scale = [0.; 3];
    let mut offset = [0.; 3];
    for i in 0..3 {
        let extent = (high[i] - low[i]).max(0.01) * 1.05;
        let mut center = (low[i] + high[i]) * 0.5;
        if i < 2 {
            let texel = extent / f64::from(settings.resolution);
            center = (center / texel).round() * texel;
            scale[i] = 2. / extent;
            offset[i] = -center * scale[i];
        } else {
            scale[i] = 1. / extent;
            offset[i] = 0.5 - center * scale[i];
        }
    }
    let camera_delta = std::array::from_fn(|i| camera.origin[i] - anchor[i]);
    for i in 0..3 {
        offset[i] += dot(axes[i], camera_delta) * scale[i];
    }
    let matrix = std::array::from_fn(|col| {
        std::array::from_fn(|row| {
            if row == 3 {
                if col == 3 { 1. } else { 0. }
            } else if col == 3 {
                offset[row] as f32
            } else {
                (axes[row][col] * scale[row]) as f32
            }
        })
    });
    if !matrix.iter().flatten().all(|v| v.is_finite()) {
        return Err(DirectionalShadowStatus::InvalidBounds);
    }
    let columns = matrix.map(|c| math::core::Vec4::new(c[0], c[1], c[2], c[3]));
    let inverse = math::core::Mat4::from_cols(columns[0], columns[1], columns[2], columns[3])
        .try_inverse()
        .ok_or(DirectionalShadowStatus::InvalidBounds)?;
    if !inverse
        .to_cols_array_2d()
        .iter()
        .flatten()
        .all(|v| v.is_finite())
    {
        return Err(DirectionalShadowStatus::InvalidBounds);
    }
    Ok(DirectionalPlan {
        uniform: ShadowUniform {
            matrix,
            point_indices: [u32::MAX; 4],
            params: [
                selector,
                settings.receiver_bias,
                settings.normal_bias,
                1. / settings.resolution as f32,
            ],
            ..ShadowUniform::zeroed()
        },
        direction,
        resolution: settings.resolution,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shadow_settings_reject_nonfinite_bias_and_unbounded_work() {
        for settings in [
            DirectionalShadowSettings {
                receiver_bias: f32::NAN,
                ..Default::default()
            },
            DirectionalShadowSettings {
                normal_bias: -1.,
                ..Default::default()
            },
            DirectionalShadowSettings {
                resolution: 123,
                ..Default::default()
            },
            DirectionalShadowSettings {
                max_bounds_work: 0,
                ..Default::default()
            },
        ] {
            assert!(settings.validate().is_err());
        }
        assert!(DirectionalShadowSettings::default().validate().is_ok());
    }
}
