use bytemuck::{Pod, Zeroable, bytes_of};
use math::{Rect, Vec2};
use wgpu::util::DeviceExt;

use crate::core::context::RenderContext;

/// Describes the state required to render the 2D workspace grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiGridState {
    /// Viewport in screen space where the grid should be visible.
    pub viewport: Rect,
    /// Top-left corner of the visible region expressed in canvas space.
    pub view_origin: Vec2,
    /// Scale factor from canvas space to screen space (pixels per unit).
    pub zoom: f32,
}

impl UiGridState {
    pub fn new(viewport: Rect, view_origin: Vec2, zoom: f32) -> Self {
        Self {
            viewport,
            view_origin,
            zoom,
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
}

impl UiGridRenderer {
    pub fn new(ctx: &RenderContext) -> Self {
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

        Self {
            pipeline,
            uniform_buffer,
            bind_group,
            uniform,
            enabled: false,
        }
    }

    /// Update the grid parameters based on the current canvas transform.
    pub fn update_state(&mut self, ctx: &RenderContext, state: UiGridState) {
        let viewport = state.viewport;
        let size = viewport.size();
        if size.x <= f32::EPSILON || size.y <= f32::EPSILON {
            self.enabled = false;
            return;
        }

        let zoom = state.zoom.max(0.0001);
        let (minor_spacing, major_spacing) = compute_spacing(zoom);

        self.uniform.viewport_min = [viewport.min.x, viewport.min.y];
        self.uniform.viewport_size = [size.x, size.y];
        self.uniform.view_origin = [state.view_origin.x, state.view_origin.y];
        self.uniform.params0 = [minor_spacing, major_spacing, zoom, 2.0];
        self.uniform.params1 = [0.55, 0.85, 1.0, 1.0];

        ctx.queue()
            .write_buffer(&self.uniform_buffer, 0, bytes_of(&self.uniform));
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

fn compute_spacing(zoom: f32) -> (f32, f32) {
    const TARGET_MINOR_PIXELS: f32 = 24.0;
    const MAJOR_MULTIPLIER: f32 = 5.0;

    let mut raw_minor = TARGET_MINOR_PIXELS / zoom.max(1.0e-3);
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
    let major = (minor * MAJOR_MULTIPLIER).max(minor);
    (minor, major)
}
