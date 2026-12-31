//! Infinite analytic `fwidth(worldPos)` graph background grid GPU pipeline.
//!
//! Uses a single fullscreen triangle (`draw(0..3, 0..1)`, zero Vertex Buffer),
//! unified Premultiplied Alpha blending, and `EARLY_Z_DEPTH_FORMAT` read-only depth test
//! so opaque node bodies rendered earlier reject background grid fragments in hardware Early-Z.

use bytemuck::bytes_of;
use cell_graphics::{GraphCameraUniform, GridUniform};
use wgpu::util::DeviceExt;

use crate::ui::surface::EARLY_Z_DEPTH_FORMAT;

pub const GRAPH_GRID_WGSL_SOURCE: &str = include_str!("grid.wgsl");

/// Fullscreen analytic grid pipeline for node-graph canvases.
pub struct GraphGridPipeline {
    pipeline_depth: wgpu::RenderPipeline,
    pipeline_no_depth: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    camera_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    last_uniform: Option<GridUniform>,
    last_camera: Option<GraphCameraUniform>,
}

impl GraphGridPipeline {
    fn build_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        depth_stencil: Option<wgpu::DepthStencilState>,
        label: &'static str,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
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
            depth_stencil,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.graph.grid.shader"),
            source: wgpu::ShaderSource::Wgsl(GRAPH_GRID_WGSL_SOURCE.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.graph.grid.bind_group_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<GridUniform>() as u64
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<
                            GraphCameraUniform,
                        >() as u64),
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.graph.grid.pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline_depth = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            Some(wgpu::DepthStencilState {
                format: EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            "render.ui.graph.grid.pipeline.depth",
        );

        let pipeline_no_depth = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            None,
            "render.ui.graph.grid.pipeline.no_depth",
        );

        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.graph.grid.uniform"),
            contents: bytes_of(&GridUniform::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.graph.grid.camera"),
            contents: bytes_of(&GraphCameraUniform::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.graph.grid.bind_group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: camera_buffer.as_entire_binding(),
                },
            ],
        });

        Self {
            pipeline_depth,
            pipeline_no_depth,
            uniform_buffer,
            camera_buffer,
            bind_group,
            last_uniform: None,
            last_camera: None,
        }
    }

    /// 仅在网格参数变更时上传 uniform。
    pub fn write_uniform(&mut self, queue: &wgpu::Queue, uniform: &GridUniform) -> bool {
        if self
            .last_uniform
            .is_some_and(|prev| bytes_of(&prev) == bytes_of(uniform))
        {
            return false;
        }
        queue.write_buffer(&self.uniform_buffer, 0, bytes_of(uniform));
        self.last_uniform = Some(*uniform);
        true
    }

    /// 仅在相机/拉伸参数变更时上传 `GraphCameraUniform`，保证背景网格与节点/连线同步拉伸。
    pub fn write_camera(&mut self, queue: &wgpu::Queue, camera: &GraphCameraUniform) -> bool {
        if self
            .last_camera
            .is_some_and(|prev| bytes_of(&prev) == bytes_of(camera))
        {
            return false;
        }
        queue.write_buffer(&self.camera_buffer, 0, bytes_of(camera));
        self.last_camera = Some(*camera);
        true
    }

    /// Draws the single fullscreen triangle into a `Depth24Plus` pass (Early-Z tested).
    pub fn draw_depth<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> u32 {
        pass.set_pipeline(&self.pipeline_depth);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..3, 0..1);
        1
    }

    /// Draws the single fullscreen triangle into a depthless pass.
    pub fn draw_no_depth<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> u32 {
        pass.set_pipeline(&self.pipeline_no_depth);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..3, 0..1);
        1
    }
}

#[cfg(test)]
mod tests {
    use super::GRAPH_GRID_WGSL_SOURCE;

    #[test]
    fn grid_wgsl_passes_naga_validation() {
        let module = wgpu::naga::front::wgsl::parse_str(GRAPH_GRID_WGSL_SOURCE)
            .expect("grid.wgsl must parse cleanly");
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .expect("grid.wgsl must pass full Naga validation");

        let names: Vec<&str> = module
            .entry_points
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        for expected in ["vs_main", "fs_main"] {
            assert!(
                names.contains(&expected),
                "grid.wgsl missing entry point {expected}"
            );
        }
    }
}
