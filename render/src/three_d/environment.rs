//! Transient editor guides, independent of author documents and resource snapshots.
use super::{StaticCamera, StaticRenderError};
use bytemuck::{Pod, Zeroable};
use math::{
    Vec2,
    core::{Mat4, Vec4},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridPlane {
    #[default]
    Xz,
    Xy,
    Yz,
}

/// Sky and reference lines only: the grid is not an opaque floor or a Scene entity.
/// Spacing and fade distance use world metres. Logical size controls line width at any DPR.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StaticEnvironment {
    pub sky: bool,
    pub grid: bool,
    pub plane: GridPlane,
    pub spacing: f64,
    pub fade_distance: f64,
    pub logical_size: Vec2,
}
impl StaticEnvironment {
    pub fn editor(logical_size: Vec2, observation_distance: f64) -> Self {
        let units_per_pixel = observation_distance * 0.94 / f64::from(logical_size.y.max(1.));
        let spacing = 10_f64
            .powf((units_per_pixel * 18.).log10().ceil())
            .clamp(1e-7, 1e12);
        Self {
            sky: true,
            grid: true,
            plane: GridPlane::Xz,
            spacing,
            fade_distance: (observation_distance * 40.).clamp(1., 1e12),
            logical_size,
        }
    }
    pub(super) fn prepare(
        self,
        camera: StaticCamera,
        size: (u32, u32),
    ) -> Result<EnvironmentUniform, StaticRenderError> {
        if !self.spacing.is_finite()
            || !(1e-7..=1e12).contains(&self.spacing)
            || !self.fade_distance.is_finite()
            || self.fade_distance <= 0.
            || self.fade_distance > 1e12
            || !self.logical_size.x.is_finite()
            || !self.logical_size.y.is_finite()
            || self.logical_size.x <= 0.
            || self.logical_size.y <= 0.
        {
            return Err(StaticRenderError::NonFinite);
        }
        let c = camera
            .view_projection
            .map(|v| Vec4::new(v[0], v[1], v[2], v[3]));
        let inverse = Mat4::from_cols(c[0], c[1], c[2], c[3])
            .try_inverse()
            .ok_or(StaticRenderError::NonFinite)?;
        let a = inverse.mul_vec4(Vec4::new(0., 0., 0., 1.));
        let b = inverse.mul_vec4(Vec4::new(0., 0., 0.999, 1.));
        if a.w == 0. || b.w == 0. {
            return Err(StaticRenderError::NonFinite);
        }
        let far = inverse.mul_vec4(Vec4::new(0., 0., 1., 1.));
        // Finish fading before a finite far plane; w=0 represents infinite far.
        let reachable = if far.w != 0. {
            let dx = f64::from(far.x / far.w - a.x / a.w);
            let dy = f64::from(far.y / far.w - a.y / a.w);
            let dz = f64::from(far.z / far.w - a.z / a.w);
            dx.hypot(dy).hypot(dz) * 0.85
        } else {
            self.fade_distance
        };
        let fade = self.fade_distance.min(reachable);
        if !fade.is_finite() || fade <= 0. {
            return Err(StaticRenderError::NonFinite);
        }
        let (u, v, normal, plane) = match self.plane {
            GridPlane::Xz => (0, 2, 1, 0.),
            GridPlane::Xy => (0, 1, 2, 1.),
            GridPlane::Yz => (2, 1, 0, 2.),
        };
        // Phase is reduced in f64 before upload; adding a huge world origin in WGSL would
        // destroy local grid precision. Real coordinate axes must never repeat with phase.
        let major = self.spacing * 10.;
        let plane_distance = -camera.origin[normal];
        let grid_visible = self.grid && plane_distance.abs() <= 1e20;
        let result = EnvironmentUniform {
            inverse: inverse.to_cols_array_2d(),
            view_projection: camera.view_projection,
            grid: [
                self.spacing as f32,
                fade as f32,
                if grid_visible { 1. } else { 0. },
                plane,
            ],
            phase: [
                camera.origin[u].rem_euclid(major) as f32,
                camera.origin[v].rem_euclid(major) as f32,
                plane_distance.clamp(-1e20, 1e20) as f32,
                0.,
            ],
            axes: [
                (-camera.origin[u]).clamp(-1e20, 1e20) as f32,
                (-camera.origin[v]).clamp(-1e20, 1e20) as f32,
                0.,
                0.,
            ],
            viewport: [
                size.0 as f32,
                size.1 as f32,
                size.0 as f32 / self.logical_size.x,
                size.1 as f32 / self.logical_size.y,
            ],
        };
        if !bytemuck::cast_slice::<EnvironmentUniform, f32>(&[result])
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(StaticRenderError::NonFinite);
        }
        Ok(result)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct EnvironmentUniform {
    inverse: [[f32; 4]; 4],
    view_projection: [[f32; 4]; 4],
    grid: [f32; 4],
    phase: [f32; 4],
    axes: [f32; 4],
    viewport: [f32; 4],
}
pub(super) const UNIFORM_BYTES: u64 = std::mem::size_of::<EnvironmentUniform>() as u64;

pub(super) struct EnvironmentRenderer {
    pub layout: wgpu::BindGroupLayout,
    pub sky: wgpu::RenderPipeline,
    pub grid: wgpu::RenderPipeline,
}
impl EnvironmentRenderer {
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.three_d.environment.layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(UNIFORM_BYTES),
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.three_d.environment"),
            source: wgpu::ShaderSource::Wgsl(include_str!("environment.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.three_d.environment.pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |sky: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if sky {
                    "render.three_d.sky"
                } else {
                    "render.three_d.grid"
                }),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if sky { "sky_fs" } else { "grid_fs" }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8UnormSrgb,
                        blend: (!sky).then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(if sky {
                        wgpu::CompareFunction::Always
                    } else {
                        wgpu::CompareFunction::LessEqual
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let sky = pipeline(true);
        let grid = pipeline(false);
        Self { layout, sky, grid }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three_d::OrbitCamera;
    #[test]
    fn environment_preserves_large_origin_grid_phase_without_repeating_axes() {
        let size = Vec2::new(800., 600.);
        let mut camera = OrbitCamera::default().camera(size).unwrap();
        let mut settings = StaticEnvironment::editor(size, 5.);
        settings.spacing = 1.;
        camera.origin = [1e12 + 0.25, 0., -1e12 + 0.5];
        let u = settings.prepare(camera, (1600, 1200)).unwrap();
        assert_eq!(&u.phase[..2], &[0.25, 0.5]);
        assert!(u.axes[0] < -1e11 && u.axes[1] > 1e11);
        assert_eq!(&u.viewport[2..], &[2., 2.]);
        camera.view_projection = [[0.; 4]; 4];
        assert!(settings.prepare(camera, (1600, 1200)).is_err());
    }
    #[test]
    fn invalid_environment_is_rejected_before_gpu_work() {
        let size = Vec2::new(800., 600.);
        let camera = OrbitCamera::default().camera(size).unwrap();
        for spacing in [0., -1., f64::NAN, f64::INFINITY] {
            let mut settings = StaticEnvironment::editor(size, 5.);
            settings.spacing = spacing;
            assert!(settings.prepare(camera, (800, 600)).is_err());
        }
    }
}
