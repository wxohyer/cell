//! Single-pass instanced GPU pipeline for EUI `Surface` primitives.

use std::ops::Range;

use cell_graphics::{SurfaceGlobals, SurfaceInstance};
use wgpu::TextureFormat;

pub const SURFACE_WGSL_SOURCE: &str = include_str!("surface.wgsl");

/// Single-pass instanced renderer for [`SurfaceInstance`] batches.
///
/// Renders any number of contiguous `Surface` instances in 1 Render Pass and
/// 1 instanced draw call (`draw(0..6, range)`) with zero offscreen blur RTs.
pub struct SurfacePipeline {
    pipeline: wgpu::RenderPipeline,
    globals_buffer: wgpu::Buffer,
    globals_bind_group: wgpu::BindGroup,
    instance_buffer: Option<wgpu::Buffer>,
    instance_capacity: usize,
    format_is_srgb: bool,
}

impl SurfacePipeline {
    /// Vertex buffer layout for `VertexStepMode::Instance` (15 × `Float32x4` = 240 bytes).
    pub fn instance_layout() -> wgpu::VertexBufferLayout<'static> {
        const ATTRS: [wgpu::VertexAttribute; 15] = wgpu::vertex_attr_array![
            0 => Float32x4,
            1 => Float32x4,
            2 => Float32x4,
            3 => Float32x4,
            4 => Float32x4,
            5 => Float32x4,
            6 => Float32x4,
            7 => Float32x4,
            8 => Float32x4,
            9 => Float32x4,
            10 => Float32x4,
            11 => Float32x4,
            12 => Float32x4,
            13 => Float32x4,
            14 => Float32x4,
        ];
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SurfaceInstance>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &ATTRS,
        }
    }

    pub fn new(device: &wgpu::Device, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.surface.shader"),
            source: wgpu::ShaderSource::Wgsl(SURFACE_WGSL_SOURCE.into()),
        });

        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.surface.globals.layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<SurfaceGlobals>() as u64,
                    ),
                },
                count: None,
            }],
        });

        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.surface.globals.buffer"),
            size: std::mem::size_of::<SurfaceGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let globals_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.surface.globals.bind_group"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.surface.pipeline.layout"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.surface.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(Self::instance_layout())],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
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
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            globals_buffer,
            globals_bind_group,
            instance_buffer: None,
            instance_capacity: 0,
            format_is_srgb: format.is_srgb(),
        }
    }

    /// Updates global uniform parameters (32 bytes).
    pub fn write_globals(
        &self,
        queue: &wgpu::Queue,
        viewport_size: [f32; 2],
        dpr: f32,
        time_sec: f32,
        translation: [f32; 2],
        reduced_motion: bool,
    ) {
        let pma_mode = if self.format_is_srgb { 2.0 } else { 1.0 };
        let globals = SurfaceGlobals {
            viewport: [
                viewport_size[0].max(1.0),
                viewport_size[1].max(1.0),
                dpr.max(1.0),
                time_sec,
            ],
            flags: [
                pma_mode,
                if reduced_motion { 1.0 } else { 0.0 },
                translation[0],
                translation[1],
            ],
        };
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));
    }

    /// Uploads `instances` into the persistent GPU instance buffer (grows monotonically, zero per-frame realloc).
    pub fn upload_instances(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[SurfaceInstance],
    ) -> u64 {
        if instances.is_empty() {
            return 0;
        }
        if instances.len() > self.instance_capacity || self.instance_buffer.is_none() {
            let next_cap = instances.len().next_power_of_two().max(64);
            let byte_size = (next_cap * std::mem::size_of::<SurfaceInstance>()) as u64;
            self.instance_buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.ui.surface.instances.buffer"),
                size: byte_size,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.instance_capacity = next_cap;
        }
        let bytes = bytemuck::cast_slice(instances);
        if let Some(buffer) = &self.instance_buffer {
            queue.write_buffer(buffer, 0, bytes);
        }
        bytes.len() as u64
    }

    /// Encodes an instanced draw for `range` (`0..6` vertices × `range` instances) inside an existing `RenderPass`.
    pub fn draw_range<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, range: Range<u32>) {
        if range.is_empty() {
            return;
        }
        let Some(buffer) = &self.instance_buffer else {
            return;
        };
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.globals_bind_group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..6, range);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_wgsl_parses_and_validates_with_naga() {
        let module = wgpu::naga::front::wgsl::parse_str(SURFACE_WGSL_SOURCE)
            .expect("surface.wgsl must parse cleanly as valid WGSL");
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .expect("surface.wgsl must pass full naga validation");
    }

    #[test]
    fn surface_wgsl_has_no_reverse_smoothstep_or_unprotected_pow() {
        // Verify no smoothstep(high, low, x) with numeric literals where high > low
        assert!(
            !SURFACE_WGSL_SOURCE.contains("smoothstep(1.4, -1.4"),
            "reverse smoothstep forbidden"
        );
        assert!(
            !SURFACE_WGSL_SOURCE.contains("smoothstep(0.75, -0.75"),
            "reverse smoothstep forbidden"
        );
        // Every pow( call must protect its base with max(
        for (idx, line) in SURFACE_WGSL_SOURCE.lines().enumerate() {
            if let Some(pos) = line.find("pow(") {
                let after = &line[pos + 4..];
                assert!(
                    after.trim_start().starts_with("max("),
                    "line {} has unprotected pow(): {}",
                    idx + 1,
                    line.trim()
                );
            }
        }
    }

    #[test]
    fn instance_layout_covers_all_15_vec4_attributes() {
        let layout = SurfacePipeline::instance_layout();
        assert_eq!(layout.array_stride, 240);
        assert_eq!(layout.step_mode, wgpu::VertexStepMode::Instance);
        assert_eq!(layout.attributes.len(), 15);
        assert_eq!(layout.attributes[14].offset, 224);
    }
}
