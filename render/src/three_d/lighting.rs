use super::preview_lighting::LightSlice;
use super::{StaticCamera, StaticRenderError};
use bytemuck::{Pod, Zeroable};
use cell_3d::light::PunctualLight;
use math::core::{Mat4, Vec4};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShadingMode {
    #[default]
    BaseColor,
    FlatColor,
    Scene,
    MaterialPreview,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadingSettings {
    pub mode: ShadingMode,
    pub exposure: f32,
    pub tone_mapping: bool,
}
impl Default for ShadingSettings {
    fn default() -> Self {
        Self {
            mode: ShadingMode::BaseColor,
            exposure: 1.,
            tone_mapping: true,
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct LightUniform {
    position_kind: [f32; 4],
    direction_range: [f32; 4],
    color_intensity: [f32; 4],
    cone: [f32; 4],
}
/// GPU lights occupy the buffer prefix. Six column-major view-projection
/// matrices per source start at faces_offset, in +X,-X,+Y,-Y,+Z,-Z order.
pub(crate) struct GpuLightBatch {
    pub buffer: wgpu::Buffer,
    pub count: usize,
    pub faces_offset: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct CameraUniform {
    matrix: [[f32; 4]; 4],
    inverse: [[f32; 4]; 4],
    eye: [f32; 4],
    forward: [f32; 4],
    settings: [f32; 4],
    studio: [f32; 4],
    pub(super) display_background: [f32; 4],
    pub(super) content_rect: [f32; 4],
    pub(super) grounded_dome: [f32; 4],
    pub(super) grounded_center: [f32; 4],
    pub(super) wire_color: [f32; 4],
    lights: [LightUniform; super::area_lighting::MAX_RENDER_LIGHTS],
}
#[derive(Default)]
pub(super) struct SmokeLamps {
    pub selected: Vec<(u32, cell_fire::engine::scattering::SceneLamp)>,
    pub dropped: usize,
}

impl CameraUniform {
    /// Use only the admitted ordinary prefix. Never re-add the dominant
    /// directional light, GPU emission slots or zero-energy placeholders.
    pub(super) fn smoke_lamps(&self, prefix: usize) -> SmokeLamps {
        let mut ranked = self.lights[..prefix]
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                let [r, g, b, intensity] = l.color_intensity;
                let power = (r * 0.2126 + g * 0.7152 + b * 0.0722) * intensity;
                (l.position_kind[3] > 0. && power > 0.).then_some((i, power))
            })
            .collect::<Vec<_>>();
        ranked.sort_by(|(a, x), (b, y)| y.total_cmp(x).then(a.cmp(b)));
        let dropped = ranked.len().saturating_sub(4);
        let selected = ranked
            .into_iter()
            .take(4)
            .map(|(i, _)| {
                let l = self.lights[i];
                (
                    i as u32,
                    cell_fire::engine::scattering::SceneLamp {
                        position_kind: l.position_kind,
                        direction_range: l.direction_range,
                        color_intensity: l.color_intensity,
                        cone: l.cone,
                    },
                )
            })
            .collect();
        SmokeLamps { selected, dropped }
    }

    pub(super) fn scattering_sun(&self) -> ([f32; 4], [f32; 4], Option<usize>) {
        let mut sun = ([0.; 4], [0.; 4], None);
        let mut peak = 0.;
        for (index, light) in self.lights[..self.light_count()].iter().enumerate() {
            if light.position_kind[3] != 0. {
                continue;
            }
            let [r, g, b, power] = light.color_intensity;
            let energy = (r * 0.2126 + g * 0.7152 + b * 0.0722) * power;
            if energy > peak {
                peak = energy;
                let [x, y, z, _] = light.direction_range;
                sun = (
                    [-x, -y, -z, 0.],
                    [r * power, g * power, b * power, 0.],
                    Some(index),
                );
            }
        }
        sun
    }
    pub(super) fn scattering_eye(&self) -> [f32; 4] {
        if self.eye[3] != 0. {
            self.eye
        } else {
            let [x, y, z, _] = self.forward;
            [x, y, z, 0.]
        }
    }

    pub(super) fn light_count(&self) -> usize {
        self.settings[2] as usize
    }

    /// Reserve only unused slots after the complete authored/preview rig. Keep
    /// one primary light per batch before spending spare slots on secondary lights.
    pub(super) fn reserve_gpu_lights(&mut self, batches: &mut [GpuLightBatch]) -> u64 {
        let mut used = self.light_count();
        let offset = std::mem::offset_of!(Self, lights) + used * size_of::<LightUniform>();
        let batch_count = batches.len();
        for (i, batch) in batches.iter_mut().enumerate() {
            let free = self.lights.len() - used;
            let others = batch_count - i - 1;
            batch.count = batch
                .count
                .min(free.saturating_sub(others).max(1))
                .min(free);
            used += batch.count;
        }
        self.settings[2] = used as f32;
        offset as u64
    }

    pub(super) fn apply_raster_filters(&mut self, filters: super::RasterFilters) {
        // forward.xyz is a direction; w was padding. Keep the camera ABI and
        // all existing upload budgets unchanged, including the shadow camera.
        self.forward[3] = if filters.high_quality_pbr { 1. } else { 0. };
    }

    pub(super) fn apply_display_profile(
        &mut self,
        profile: cell_3d::render_recipe::RecipeDisplayProfile,
    ) {
        if self.settings[3] > 0. {
            self.settings[3] = (crate::display::profile_index(profile) + 1) as f32;
        }
    }
}
pub(super) const CAMERA_BYTES: u64 = std::mem::size_of::<CameraUniform>() as u64;
pub(super) fn camera_uniform(
    camera: StaticCamera,
    settings: ShadingSettings,
    lights: LightSlice<'_>,
    studio: Option<super::StudioEnvironment>,
    preview_light_intensity: f32,
) -> Result<CameraUniform, StaticRenderError> {
    if !settings.exposure.is_finite()
        || settings.exposure <= 0.
        || settings.exposure > crate::display::MAX_EXPOSURE_GAIN
        || lights.len() > super::area_lighting::MAX_RENDER_LIGHTS
    {
        return Err(StaticRenderError::NonFinite);
    }
    let c = camera
        .view_projection
        .map(|c| Vec4::new(c[0], c[1], c[2], c[3]));
    let inverse = Mat4::from_cols(c[0], c[1], c[2], c[3])
        .try_inverse()
        .ok_or(StaticRenderError::NonFinite)?;
    let eye = inverse.mul_vec4(Vec4::new(0., 0., 1., 0.));
    let eye = if eye.w.abs() > 1e-12 {
        [eye.x / eye.w, eye.y / eye.w, eye.z / eye.w, 1.]
    } else {
        [0.; 4]
    };
    if !eye.iter().all(|v| v.is_finite())
        || !inverse
            .to_cols_array_2d()
            .iter()
            .flatten()
            .all(|v| v.is_finite())
    {
        return Err(StaticRenderError::NonFinite);
    }
    let mut result = CameraUniform {
        matrix: camera.view_projection,
        inverse: inverse.to_cols_array_2d(),
        display_background: [0., 0., 0., -1.],
        content_rect: [0., 0., -1., -1.],
        grounded_dome: [0.; 4],
        grounded_center: [0.; 4],
        wire_color: [0.25, 0.88, 0.92, 1.],
        eye,
        forward: [
            camera.forward[0] as f32,
            camera.forward[1] as f32,
            camera.forward[2] as f32,
            0.,
        ],
        settings: [
            match settings.mode {
                ShadingMode::BaseColor => 0.,
                ShadingMode::FlatColor => 2.,
                ShadingMode::Scene | ShadingMode::MaterialPreview => 1.,
            },
            settings.exposure,
            0.,
            if settings.tone_mapping
                && matches!(
                    settings.mode,
                    ShadingMode::Scene | ShadingMode::MaterialPreview
                )
            {
                1.
            } else {
                0.
            },
        ],
        studio: studio.map_or([0.; 4], super::StudioEnvironment::uniform),
        lights: [LightUniform::zeroed(); super::area_lighting::MAX_RENDER_LIGHTS],
    };
    if settings.mode == ShadingMode::MaterialPreview {
        result.settings[2] = 2.;
        result.lights[0] = LightUniform {
            position_kind: [0.; 4],
            direction_range: [-0.4364358, -0.8728716, -0.2182179, 0.],
            color_intensity: [1., 0.95, 0.9, 3.],
            cone: [0.; 4],
        };
        result.lights[1] = LightUniform {
            position_kind: [0.; 4],
            direction_range: [std::f32::consts::FRAC_1_SQRT_2, -0.2828427, 0.6480741, 0.],
            color_intensity: [0.65, 0.78, 1., 1.],
            cone: [0.; 4],
        };
        result.lights[0].color_intensity[3] *= preview_light_intensity;
        result.lights[1].color_intensity[3] *= preview_light_intensity;
    } else {
        result.settings[2] = lights.len() as f32;
        for (out, projected) in result.lights.iter_mut().zip(lights.iter()) {
            projected.light.validate()?;
            let color = projected.light.color();
            out.color_intensity = [
                color[0] as f32,
                color[1] as f32,
                color[2] as f32,
                projected.light.intensity() as f32,
            ];
            let position = projected.world.columns()[3];
            let direction = projected.world.transform_vector([0., 0., -1.]);
            let length = direction[0].hypot(direction[1]).hypot(direction[2]);
            if !length.is_finite() || length == 0. {
                return Err(StaticRenderError::NonFinite);
            }
            out.direction_range = [
                (direction[0] / length) as f32,
                (direction[1] / length) as f32,
                (direction[2] / length) as f32,
                0.,
            ];
            if let PunctualLight::Point { range_meters, .. }
            | PunctualLight::Spot { range_meters, .. } = *projected.light
            {
                out.position_kind = [
                    (position[0] - camera.origin[0]) as f32,
                    (position[1] - camera.origin[1]) as f32,
                    (position[2] - camera.origin[2]) as f32,
                    if matches!(projected.light, PunctualLight::Spot { .. }) {
                        2.
                    } else {
                        1.
                    },
                ];
                out.direction_range[3] = range_meters.unwrap_or(0.) as f32;
            }
            if let PunctualLight::Spot {
                inner_cone_angle_rad,
                outer_cone_angle_rad,
                ..
            } = *projected.light
            {
                out.cone = [
                    inner_cone_angle_rad.cos() as f32,
                    outer_cone_angle_rad.cos() as f32,
                    0.,
                    0.,
                ];
            }
            if !out
                .position_kind
                .iter()
                .chain(out.direction_range.iter())
                .chain(out.color_intensity.iter())
                .chain(out.cone.iter())
                .all(|v| v.is_finite())
            {
                return Err(StaticRenderError::NonFinite);
            }
        }
    }
    Ok(result)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Instance {
    pub world: [[f32; 4]; 4],
    pub normal: [[f32; 4]; 3],
}
impl Instance {
    /// The unused affine fourth row carries one camera-relative clipping half-space without
    /// exceeding WebGPU's 16 vertex attributes. The shader restores the affine row explicitly.
    pub fn set_section_plane(
        &mut self,
        plane: Option<[f64; 4]>,
        origin: [f64; 3],
    ) -> Result<(), StaticRenderError> {
        let mut packed = plane.unwrap_or([0., 0., 0., 1.]);
        packed[3] += (0..3).map(|i| packed[i] * origin[i]).sum::<f64>();
        let packed = packed.map(|v| v as f32);
        if !packed.iter().all(|v| v.is_finite()) {
            return Err(StaticRenderError::NonFinite);
        }
        for (column, value) in self.world.iter_mut().zip(packed) {
            column[3] = value;
        }
        Ok(())
    }
    pub fn new(world: math::core::Affine3d, origin: [f64; 3]) -> Result<Self, StaticRenderError> {
        let matrix = world
            .relative_columns_f32(origin)
            .ok_or(StaticRenderError::NonFinite)?;
        let [a, b, c, _] = world.columns();
        let cross = |a: [f64; 3], b: [f64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let determinant = world.determinant();
        if !determinant.is_finite() || determinant == 0. {
            return Err(StaticRenderError::NonFinite);
        }
        let cofactors = [cross(b, c), cross(c, a), cross(a, b)];
        let magnitude = cofactors
            .iter()
            .flatten()
            .map(|v| v.abs())
            .fold(0_f64, f64::max);
        if !magnitude.is_finite() || magnitude == 0. {
            return Err(StaticRenderError::NonFinite);
        }
        // A common positive rescale preserves every transformed normal direction while avoiding
        // f32 overflow in the inverse transpose under highly nonuniform author scale.
        let sign = determinant.signum();
        let normal = cofactors.map(|c| {
            [
                (c[0] / magnitude * sign) as f32,
                (c[1] / magnitude * sign) as f32,
                (c[2] / magnitude * sign) as f32,
                sign as f32,
            ]
        });
        Ok(Self {
            world: matrix,
            normal,
        })
    }
}

#[test]
fn fire_ordinary_lamps_exclude_sun_gpu_tail_and_zero_energy() {
    let mut camera = CameraUniform::zeroed();
    for (i, l) in camera.lights[..8].iter_mut().enumerate() {
        l.position_kind[3] = if i == 2 { 0. } else { 1. };
        l.color_intensity = [1., 1., 1., [1., 0., 20., 2., 4., 2., 3., 10.][i]];
    }
    let set = camera.smoke_lamps(7);
    assert_eq!(set.dropped, 1);
    assert_eq!(
        set.selected.iter().map(|s| s.0).collect::<Vec<_>>(),
        [4, 6, 3, 5]
    );
}
