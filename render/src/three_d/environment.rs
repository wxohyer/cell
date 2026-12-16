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

/// Sky and depth-tested reference plane. Neither the lines nor the fill write depth.
/// `spacing` is the minimum continuous hierarchy scale in metres. Each line family can
/// select coarser decimal levels from its projected footprint. Line widths use logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StaticEnvironment {
    pub sky: bool,
    pub grid: bool,
    /// None keeps the original grid-linked axes for non-FX viewports.
    pub axes: Option<bool>,
    /// Fill the reference plane with the ground color, independently of grid lines.
    pub plane_fill: bool,
    /// Soft light pool on the XZ editor plane. Opt-in, independent of the sky.
    pub studio: bool,
    /// Receive geometry shadows on the reference plane, even without a fill.
    pub studio_shadows: bool,
    pub plane: GridPlane,
    pub spacing: f64,
    pub fade_distance: f64,
    pub logical_size: Vec2,
}
const MIN_GRID_EXPONENT: i32 = -7;
const GRID_LEVEL_COUNT: usize = 22; // -7..=14; a base level up to 12 can read two coarser levels.

impl StaticEnvironment {
    pub fn editor(logical_size: Vec2, observation_distance: f64) -> Self {
        let units_per_pixel = observation_distance * 0.94 / f64::from(logical_size.y.max(1.));
        // Retain the fractional level so zooming can hand off three fixed world lattices.
        let spacing = (units_per_pixel * 18.).clamp(1e-7, 1e12);
        Self {
            sky: true,
            grid: true,
            axes: None,
            plane_fill: false,
            studio: false,
            studio_shadows: false,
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
        let minimum_lod = self.spacing.log10() - f64::from(MIN_GRID_EXPONENT);
        let grid_levels = std::array::from_fn(|index| {
            let exponent = MIN_GRID_EXPONENT + index as i32;
            let pitch = 10_f64.powi(exponent);
            [
                pitch as f32,
                grid_phase(camera.origin[u], exponent),
                grid_phase(camera.origin[v], exponent),
                0.,
            ]
        });
        let plane_distance = -camera.origin[normal];
        let plane_uv = (plane_distance.abs() <= 1e20)
            .then(|| plane_homography(camera.view_projection, u, v, normal, plane_distance))
            .flatten();
        let grid_visible = self.grid && plane_uv.is_some();
        let fill_visible = self.plane_fill && plane_uv.is_some();
        let studio = self.studio && self.plane == GridPlane::Xz && plane_uv.is_some();
        // The editor sets fade_distance to forty orbit radii. Keep the pool
        // camera-relative so large world coordinates never enter the shader.
        let radius = if studio {
            (self.fade_distance / 40.) as f32
        } else {
            0.
        };
        let result = EnvironmentUniform {
            inverse: inverse.to_cols_array_2d(),
            view_projection: camera.view_projection,
            plane_uv: plane_uv.unwrap_or([[0.; 4]; 3]),
            grid: [
                self.spacing as f32,
                fade as f32,
                f32::from(grid_visible)
                    + 2. * f32::from(self.axes.unwrap_or(self.grid) && plane_uv.is_some()),
                plane,
            ],
            phase: [
                f32::from(fill_visible)
                    + 2. * f32::from(
                        self.studio_shadows && self.plane == GridPlane::Xz && plane_uv.is_some(),
                    ),
                radius,
                plane_distance.clamp(-1e20, 1e20) as f32,
                minimum_lod as f32,
            ],
            axes: [
                (-camera.origin[u]).clamp(-1e20, 1e20) as f32,
                (-camera.origin[v]).clamp(-1e20, 1e20) as f32,
                1.,
                1.,
            ],
            viewport: [
                size.0 as f32,
                size.1 as f32,
                size.0 as f32 / self.logical_size.x,
                size.1 as f32 / self.logical_size.y,
            ],
            grid_levels,
            // Unstyled callers retain the original sRGB sky interpolation and guide colors.
            sky_top: [0.105, 0.155, 0.22, 1.],
            horizon: [0.23, 0.29, 0.35, 1.],
            ground: [0.105, 0.135, 0.17, 1.],
            grid_ink: [0.46, 0.51, 0.57, 1.].map(math::linear_from_gamma),
            axis_x: [0.896, 0.467, 0.502, 1.].map(math::linear_from_gamma),
            axis_y: [0.475, 0.78, 0.612, 1.].map(math::linear_from_gamma),
            axis_z: [0.475, 0.655, 0.91, 1.].map(math::linear_from_gamma),
            style: [0.32, 0.56, 0.88, 0.],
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

/// Decimal subdivisions tile an integer metre exactly. Reduce the fractional metre
/// before multiplying instead of fmod(huge_origin, inexact_0.01), which would amplify
/// the divisor's binary rounding error into a visible fine-grid phase shift.
fn grid_phase(origin: f64, exponent: i32) -> f32 {
    if exponent < 0 {
        (origin.fract() * 10_f64.powi(-exponent)).rem_euclid(1.) as f32
    } else {
        let pitch = 10_f64.powi(exponent);
        (origin.rem_euclid(pitch) / pitch) as f32
    }
}

/// Invert the reference plane's projective map directly in f64. Its three columns map
/// (u, v, 1) to clip (x, y, w). The shared determinant cancels in u/w and v/w, so the
/// normalized adjugate is sufficient. This does not subtract two nearly equal depth
/// unprojections; grid location is independent of the camera's near/far conditioning.
fn plane_homography(
    matrix: [[f32; 4]; 4],
    u: usize,
    v: usize,
    normal: usize,
    offset: f64,
) -> Option<[[f32; 4]; 3]> {
    let a = [0, 1, 3].map(|row| f64::from(matrix[u][row]));
    let b = [0, 1, 3].map(|row| f64::from(matrix[v][row]));
    let c =
        [0, 1, 3].map(|row| f64::from(matrix[normal][row]) * offset + f64::from(matrix[3][row]));
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let rows = [cross(b, c), cross(c, a), cross(a, b)];
    let determinant: f64 = a.iter().zip(rows[0]).map(|(a, b)| a * b).sum();
    let scale = rows.iter().flatten().map(|v| v.abs()).fold(0., f64::max);
    if determinant == 0. || !determinant.is_finite() || scale == 0. || !scale.is_finite() {
        return None; // A plane viewed exactly edge-on has no projected area.
    }
    Some(rows.map(|row| {
        [
            (row[0] / scale) as f32,
            (row[1] / scale) as f32,
            (row[2] / scale) as f32,
            0.,
        ]
    }))
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct EnvironmentUniform {
    inverse: [[f32; 4]; 4],
    view_projection: [[f32; 4]; 4],
    plane_uv: [[f32; 4]; 3],
    grid: [f32; 4],
    phase: [f32; 4],
    axes: [f32; 4],
    viewport: [f32; 4],
    grid_levels: [[f32; 4]; GRID_LEVEL_COUNT],
    sky_top: [f32; 4],
    horizon: [f32; 4],
    ground: [f32; 4],
    grid_ink: [f32; 4],
    axis_x: [f32; 4],
    axis_y: [f32; 4],
    axis_z: [f32; 4],
    style: [f32; 4],
}

impl EnvironmentUniform {
    pub(super) fn apply_palette(
        &mut self,
        palette: super::ViewportPalette,
        settings: super::ShadingSettings,
        profile: cell_3d::render_recipe::RecipeDisplayProfile,
    ) {
        let ink = |color| super::viewport_palette::scene_ink(color, settings, profile);
        self.sky_top = ink(palette.sky_top);
        self.horizon = ink(palette.horizon);
        self.ground = ink(palette.ground);
        self.grid_ink = ink(palette.grid);
        self.axis_x = ink(palette.axis_x);
        self.axis_y = ink(palette.axis_y);
        self.axis_z = ink(palette.axis_z);
        let [minor, major] = palette.grid_opacity.map(|v| f32::from(v) / 255.);
        self.style = [minor, major, 1., 1.];
        if settings.tone_mapping
            && matches!(
                settings.mode,
                super::ShadingMode::Scene | super::ShadingMode::MaterialPreview
            )
            && profile == cell_3d::render_recipe::RecipeDisplayProfile::NarkowiczFit
        {
            use super::viewport_palette::grid_blend_weight;
            self.axes[2] = grid_blend_weight(palette.horizon, palette.grid);
            self.axes[3] = grid_blend_weight(palette.ground, palette.grid);
        }
    }
}
pub(super) const UNIFORM_BYTES: u64 = std::mem::size_of::<EnvironmentUniform>() as u64;

pub(super) fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
    })
}
pub(super) fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sky: bool,
    shadow_layout: Option<&wgpu::BindGroupLayout>,
) -> wgpu::RenderPipeline {
    let source = if shadow_layout.is_some() {
        concat!(
            include_str!("environment.wgsl"),
            "\n",
            include_str!("studio_shadow.wgsl")
        )
    } else {
        concat!(
            include_str!("environment.wgsl"),
            "\nfn studio_shadow(p: vec3f) -> f32 { return 0.; }"
        )
    };
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.three_d.environment"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layouts = [Some(layout), shadow_layout];
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.three_d.environment.pipeline-layout"),
        bind_group_layouts: &layouts[..1 + usize::from(shadow_layout.is_some())],
        immediate_size: 0,
    });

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
                format: wgpu::TextureFormat::Rgba16Float,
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
        assert_eq!(&u.grid_levels[7][1..3], &[0.25, 0.5]);
        assert_eq!(u.grid_levels[7][0], 1.);
        assert_eq!(UNIFORM_BYTES, 720);
        assert!(u.axes[0] < -1e11 && u.axes[1] > 1e11);
        assert_eq!(&u.viewport[2..], &[2., 2.]);
        camera.view_projection = [[0.; 4]; 4];
        assert!(settings.prepare(camera, (1600, 1200)).is_err());
    }
    #[test]
    fn hierarchy_reference_does_not_snap_at_decade_boundaries() {
        let size = Vec2::new(800., 600.);
        let camera = OrbitCamera::default().camera(size).unwrap();
        for exponent in -6..=10 {
            let crossing = 10_f64.powi(exponent);
            let mut settings = StaticEnvironment::editor(size, 5.);
            settings.spacing = crossing * (1. - 1e-4);
            let before = settings.prepare(camera, (800, 600)).unwrap();
            settings.spacing = crossing * (1. + 1e-4);
            let after = settings.prepare(camera, (800, 600)).unwrap();
            let ordinal = (exponent - MIN_GRID_EXPONENT) as f32;
            assert!(before.phase[3] < ordinal && after.phase[3] > ordinal);
            assert!(after.phase[3] - before.phase[3] < 0.001);
            assert_eq!(before.grid_levels, after.grid_levels);
        }
    }

    #[test]
    fn decimal_subdivision_phases_preserve_large_origin_fraction() {
        let small = 0.2501220703125;
        for exponent in MIN_GRID_EXPONENT..=0 {
            assert_eq!(
                grid_phase(1e12 + small, exponent),
                grid_phase(small, exponent)
            );
            assert_eq!(
                grid_phase(-1e12 - small, exponent),
                grid_phase(-small, exponent)
            );
        }
        assert_eq!(grid_phase(1e12 + 0.25, -2), 0.);
        assert_eq!(grid_phase(1e12 + 0.25, -1), 0.5);
    }

    #[test]
    fn plane_projection_matches_source_points_across_projection_and_origin_changes() {
        use crate::three_d::StandardView;
        let size = Vec2::new(800., 600.);
        for standard in std::iter::once(None).chain(StandardView::ALL.into_iter().map(Some)) {
            let mut orbit = OrbitCamera::default();
            if let Some(view) = standard {
                orbit.set_standard_view(view);
            }
            let mut camera = orbit.camera_with_minimum_far(size, 1e10).unwrap();
            for plane in [GridPlane::Xz, GridPlane::Xy, GridPlane::Yz] {
                let (u, v, n) = match plane {
                    GridPlane::Xz => (0, 2, 1),
                    GridPlane::Xy => (0, 1, 2),
                    GridPlane::Yz => (2, 1, 0),
                };
                for normal_origin in [-0.25, 0., 0.5] {
                    camera.origin[n] = normal_origin;
                    let Some(rows) =
                        plane_homography(camera.view_projection, u, v, n, -normal_origin)
                    else {
                        continue;
                    };
                    let mut position = [0.; 4];
                    position[u] = 0.37;
                    position[v] = -0.64;
                    position[n] = -normal_origin;
                    position[3] = 1.;
                    let clip: [f64; 4] = std::array::from_fn(|row| {
                        (0..4)
                            .map(|col| f64::from(camera.view_projection[col][row]) * position[col])
                            .sum()
                    });
                    if clip[3].abs() < 1e-10 {
                        continue;
                    }
                    let ndc = [clip[0] / clip[3], clip[1] / clip[3], 1.];
                    let mapped: [f64; 3] =
                        rows.map(|row| (0..3).map(|i| f64::from(row[i]) * ndc[i]).sum());
                    assert!(
                        (mapped[0] / mapped[2] - position[u]).abs() < 1e-5,
                        "{standard:?} {plane:?}"
                    );
                    assert!(
                        (mapped[1] / mapped[2] - position[v]).abs() < 1e-5,
                        "{standard:?} {plane:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn reference_plane_fill_and_lines_are_independent() {
        let size = Vec2::new(800., 600.);
        let camera = OrbitCamera::default().camera(size).unwrap();
        let mut env = StaticEnvironment::editor(size, 5.);
        assert!(env.grid && !env.plane_fill);
        for (grid, fill) in [(false, false), (true, false), (false, true), (true, true)] {
            env.grid = grid;
            env.plane_fill = fill;
            let uniform = env.prepare(camera, (800, 600)).unwrap();
            assert_eq!(uniform.grid[2] > 0.5, grid);
            assert_eq!(uniform.phase[0] > 0.5, fill);
        }
    }

    #[test]
    fn edge_on_plane_disables_lines_and_fill_and_preserves_valid_sky() {
        let size = Vec2::new(800., 600.);
        let camera = StaticCamera {
            view_projection: Mat4::IDENTITY.to_cols_array_2d(),
            origin: [0.; 3],
            forward: [0., 0., -1.],
        };
        let mut settings = StaticEnvironment::editor(size, 5.);
        settings.plane_fill = true;
        let result = settings.prepare(camera, (800, 600)).unwrap();
        assert_eq!(result.grid[2], 0.);
        assert_eq!(result.phase[0], 0.);
        assert!(
            bytemuck::cast_slice::<EnvironmentUniform, f32>(&[result])
                .iter()
                .all(|v| v.is_finite())
        );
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
