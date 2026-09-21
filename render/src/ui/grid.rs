use bytemuck::{Pod, Zeroable, bytes_of};
use math::{Color32, Rect, Rgba, Vec2};
use wgpu::util::DeviceExt;

use super::resources::UiResourceScope;
use crate::core::context::RenderContext;
use crate::core::resource_budget::{
    ConsumerBudgetLimits, ConsumerKind, ConsumerLease, FramePins, ResourceBudgetError,
    ResourceClass, ResourceLease,
};

/// Describes the state required to render the 2D workspace grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiGridState {
    /// Viewport in screen space where the grid should be visible.
    pub viewport: Rect,
    /// Top-left corner of the visible region expressed in canvas space.
    pub view_origin: Vec2,
    /// Scale factor from canvas space to screen space (pixels per unit).
    pub zoom: f32,
    /// Physical pixels per logical UI pixel.
    pub device_scale_factor: f32,
    /// Visual treatment for the workspace background and grid hierarchy.
    pub style: UiGridStyle,
}

impl UiGridState {
    pub fn new(viewport: Rect, view_origin: Vec2, zoom: f32) -> Self {
        Self {
            viewport,
            view_origin,
            zoom,
            device_scale_factor: 1.0,
            style: UiGridStyle::default(),
        }
    }

    pub fn with_style(mut self, style: UiGridStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_device_scale_factor(mut self, scale_factor: f32) -> Self {
        self.device_scale_factor = scale_factor.max(1.0e-3);
        self
    }
}

/// Colors and hierarchy controls for a 2D workspace grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiGridStyle {
    pub background: Color32,
    pub minor_line: Color32,
    pub major_line: Color32,
    pub axis_x: Color32,
    pub axis_y: Color32,
    pub minor_opacity: f32,
    pub major_opacity: f32,
    pub axis_opacity: f32,
    pub major_interval: f32,
    /// 细网格实心中心宽度（单位：像素），其余按 `minor_line_width` 渐变过渡。
    pub minor_line_width: f32,
    /// 细网格总宽度（单位：像素），`minor_line_width` + 羽化带宽度决定整体羽化范围。
    pub minor_line_total_width: f32,
    /// 主网格实心中心宽度（单位：像素），其余按 `major_line_width` 渐变过渡。
    pub major_line_width: f32,
    /// 主网格总宽度（单位：像素）。
    pub major_line_total_width: f32,
}

impl Default for UiGridStyle {
    fn default() -> Self {
        Self {
            background: Color32::from_rgb(15, 19, 24),
            minor_line: Color32::from_rgb(48, 59, 77),
            major_line: Color32::from_rgb(79, 92, 112),
            axis_x: Color32::from_rgb(242, 59, 59),
            axis_y: Color32::from_rgb(36, 209, 82),
            minor_opacity: 0.55,
            major_opacity: 0.85,
            axis_opacity: 1.0,
            major_interval: 5.0,
            minor_line_width: 0.52,
            minor_line_total_width: 0.92,
            major_line_width: 0.72,
            major_line_total_width: 1.42,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GridUniform {
    viewport_min: [f32; 2],
    viewport_size: [f32; 2],
    view_origin: [f32; 2],
    _padding0: [f32; 2],
    params0: [f32; 4],
    params1: [f32; 4],
    params2: [f32; 4],
    background_color: [f32; 4],
    minor_color: [f32; 4],
    major_color: [f32; 4],
    axis_x_color: [f32; 4],
    axis_y_color: [f32; 4],
}

impl Default for GridUniform {
    fn default() -> Self {
        Self {
            viewport_min: [0.0; 2],
            viewport_size: [0.0; 2],
            view_origin: [0.0; 2],
            _padding0: [0.0; 2],
            params0: [1.0, 5.0, 1.0, 1.5],
            params1: [0.55, 0.8, 1.0, 1.0],
            params2: [0.52, 0.92, 0.72, 1.42],
            background_color: color_uniform(Color32::from_rgb(15, 19, 24)),
            minor_color: color_uniform(Color32::from_rgb(48, 59, 77)),
            major_color: color_uniform(Color32::from_rgb(79, 92, 112)),
            axis_x_color: color_uniform(Color32::from_rgb(242, 59, 59)),
            axis_y_color: color_uniform(Color32::from_rgb(36, 209, 82)),
        }
    }
}

/// GPU renderer responsible for drawing the 2D editor grid.
pub struct UiGridRenderer {
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    uniform: GridUniform,
    enabled: bool,
    allocation: ResourceLease,
    scope: UiResourceScope,
}

impl UiGridRenderer {
    pub fn new(ctx: &RenderContext) -> Self {
        let consumer = ctx
            .device_resources()
            .budget()
            .register_consumer(ConsumerKind::Workbench, ConsumerBudgetLimits::default())
            .expect("UI grid consumer");
        Self::with_consumer(ctx, consumer).expect("UI grid allocation")
    }
    pub fn with_consumer(
        ctx: &RenderContext,
        consumer: ConsumerLease,
    ) -> Result<Self, ResourceBudgetError> {
        let scope = UiResourceScope::new(ctx.device_resources().clone(), consumer)?;
        let allocation = scope.allocate(
            ResourceClass::PipelineAuxiliary,
            std::mem::size_of::<GridUniform>() as u64,
        )?;
        let device = ctx.device();
        let format = ctx
            .surface_config()
            .map(|config| config.format)
            .expect("UiGridRenderer requires a configured surface");

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.grid.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ui_grid.wgsl").into()),
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.grid.bind_group_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let uniform = GridUniform::default();
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.grid.uniform_buffer"),
            contents: bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.grid.bind_group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.grid.pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.grid.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Ok(Self {
            pipeline,
            uniform_buffer,
            bind_group,
            uniform,
            enabled: false,
            allocation,
            scope,
        })
    }
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        pins.retain_resource(&self.allocation)
    }

    /// Encode only for an explicitly tagged opaque display-encoded intermediate.
    /// Default false preserves all existing linear/sRGB-attachment grid producers.
    pub fn set_srgb_encoded_output(&mut self, enabled: bool) {
        self.uniform._padding0[0] = if enabled { 1.0 } else { 0.0 };
    }

    /// Update the grid parameters based on the current canvas transform.
    pub fn update_state(&mut self, ctx: &RenderContext, state: UiGridState) {
        let viewport = state.viewport;
        let size = viewport.size();
        if size.x <= f32::EPSILON || size.y <= f32::EPSILON {
            self.enabled = false;
            return;
        }

        if !std::sync::Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return;
        }
        let domain = self.scope.domain.clone();
        let transaction = domain.allocation_transaction();
        let Ok(mut pins) = transaction.new_upload_frame() else {
            return;
        };
        if pins.retain_resource(&self.allocation).is_err() {
            return;
        }
        let zoom = state.zoom.max(0.0001);
        let style = state.style;
        let (minor_spacing, major_spacing) =
            compute_spacing(zoom, state.device_scale_factor, style.major_interval);

        self.uniform.viewport_min = [viewport.min.x, viewport.min.y];
        self.uniform.viewport_size = [size.x, size.y];
        self.uniform.view_origin = [state.view_origin.x, state.view_origin.y];
        self.uniform.params0 = [minor_spacing, major_spacing, zoom, 2.0];
        self.uniform.params1 = [
            style.minor_opacity.clamp(0.0, 1.0),
            style.major_opacity.clamp(0.0, 1.0),
            style.axis_opacity.clamp(0.0, 1.0),
            1.0,
        ];
        self.uniform.params2 = [
            style.minor_line_width.max(0.0),
            style
                .minor_line_total_width
                .max(style.minor_line_width)
                .max(0.001),
            style.major_line_width.max(0.0),
            style
                .major_line_total_width
                .max(style.major_line_width)
                .max(0.001),
        ];
        self.uniform.background_color = color_uniform(style.background);
        self.uniform.minor_color = color_uniform(style.minor_line);
        self.uniform.major_color = color_uniform(style.major_line);
        self.uniform.axis_x_color = color_uniform(style.axis_x);
        self.uniform.axis_y_color = color_uniform(style.axis_y);

        ctx.queue()
            .write_buffer(&self.uniform_buffer, 0, bytes_of(&self.uniform));
        let encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("render.ui.grid-uniforms"),
            });
        if transaction.submit_tracked(encoder.finish(), pins).is_err() {
            return;
        }
        self.enabled = true;
    }

    /// Disable rendering until a new state is provided.
    pub fn clear_state(&mut self) {
        self.enabled = false;
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if !self.enabled {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn compute_spacing(zoom: f32, device_scale_factor: f32, major_interval: f32) -> (f32, f32) {
    const TARGET_MINOR_PIXELS: f32 = 24.0;

    let target_physical_pixels = TARGET_MINOR_PIXELS * device_scale_factor.max(1.0e-3);
    let mut raw_minor = target_physical_pixels / zoom.max(1.0e-3);
    if !raw_minor.is_finite() {
        raw_minor = 1.0;
    }

    let exponent = raw_minor.abs().log10().floor();
    let base = 10_f32.powf(exponent);
    let normalized = raw_minor / base;
    let nice = if normalized < 2.0 {
        1.0
    } else if normalized < 5.0 {
        2.0
    } else {
        5.0
    };

    let minor = (nice * base).max(1.0e-3);
    let major = (minor * major_interval.max(1.0)).max(minor);
    (minor, major)
}

fn color_uniform(color: Color32) -> [f32; 4] {
    Rgba::from(color).to_array()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn major_grid_interval_is_configurable() {
        let (minor, major) = compute_spacing(1.0, 1.0, 4.0);
        assert_eq!(major, minor * 4.0);
    }

    #[test]
    fn grid_density_is_stable_across_device_scale_factors() {
        let standard = compute_spacing(1.0, 1.0, 4.0);
        let retina = compute_spacing(2.0, 2.0, 4.0);
        assert_eq!(retina, standard);
    }

    #[test]
    fn grid_state_keeps_default_style_until_overridden() {
        let state = UiGridState::new(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO), Vec2::ZERO, 1.0);
        assert_eq!(state.style, UiGridStyle::default());
    }
}
