//! Single-pass instanced GPU pipeline for EUI `Surface` primitives.
//!
//! Uses a read-only storage buffer for `SurfaceInstance` records so the
//! vertex-to-fragment interface only consumes 2 inter-stage variables
//! (`localPx` + flat `instIdx`), staying well within the 14-variable WebGPU
//! inter-stage limit on all native and browser adapters.

use std::ops::Range;

use cell_graphics::{SurfaceGlobals, SurfaceInstance};
use wgpu::TextureFormat;

pub const SURFACE_WGSL_SOURCE: &str = include_str!("surface.wgsl");

const INITIAL_INSTANCE_CAPACITY: usize = 64;

/// Single-pass instanced renderer for [`SurfaceInstance`] batches.
///
/// Renders any number of contiguous `Surface` instances in 1 Render Pass and
/// 1 instanced draw call (`draw(0..6, range)`) with zero offscreen blur RTs.
pub struct SurfacePipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    globals_buffer: wgpu::Buffer,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    bind_group: wgpu::BindGroup,
    format_is_srgb: bool,
}

impl SurfacePipeline {
    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        let byte_size = (capacity.max(1) * std::mem::size_of::<SurfaceInstance>()) as u64;
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.surface.instances.storage"),
            size: byte_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals_buffer: &wgpu::Buffer,
        instance_buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.surface.bind_group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: instance_buffer.as_entire_binding(),
                },
            ],
        })
    }

    pub fn new(device: &wgpu::Device, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.surface.shader"),
            source: wgpu::ShaderSource::Wgsl(SURFACE_WGSL_SOURCE.into()),
        });

        let bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.ui.surface.bind_group.layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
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
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<SurfaceInstance>() as u64,
                            ),
                        },
                        count: None,
                    },
                ],
            });

        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.surface.globals.buffer"),
            size: std::mem::size_of::<SurfaceGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let instance_capacity = INITIAL_INSTANCE_CAPACITY;
        let instance_buffer = Self::create_instance_buffer(device, instance_capacity);
        let bind_group = Self::create_bind_group(
            device,
            &bind_group_layout,
            &globals_buffer,
            &instance_buffer,
        );

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.surface.pipeline.layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.surface.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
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
            bind_group_layout,
            globals_buffer,
            instance_buffer,
            instance_capacity,
            bind_group,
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

    /// Uploads `instances` into the persistent GPU storage buffer (grows monotonically, zero per-frame realloc).
    pub fn upload_instances(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[SurfaceInstance],
    ) -> u64 {
        if instances.is_empty() {
            return 0;
        }
        if instances.len() > self.instance_capacity {
            let next_cap = instances
                .len()
                .next_power_of_two()
                .max(INITIAL_INSTANCE_CAPACITY);
            self.instance_buffer = Self::create_instance_buffer(device, next_cap);
            self.bind_group = Self::create_bind_group(
                device,
                &self.bind_group_layout,
                &self.globals_buffer,
                &self.instance_buffer,
            );
            self.instance_capacity = next_cap;
        }
        let bytes = bytemuck::cast_slice(instances);
        queue.write_buffer(&self.instance_buffer, 0, bytes);
        bytes.len() as u64
    }

    /// Encodes an instanced draw for `range` (`0..6` vertices × `range` instances) inside an existing `RenderPass`.
    pub fn draw_range<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, range: Range<u32>) {
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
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

        // Verify vertex-to-fragment inter-stage variable count stays <= 2
        // (WebGPU / wgpu default limit is 14 0-based locations).
        let vs = module
            .entry_points
            .iter()
            .find(|ep| ep.name == "vs_main")
            .expect("vs_main entry point");
        let result_ty = vs.function.result.as_ref().expect("vs_main return type").ty;
        if let wgpu::naga::TypeInner::Struct { members, .. } = &module.types[result_ty].inner {
            let max_loc = members
                .iter()
                .filter_map(|m| match m.binding {
                    Some(wgpu::naga::Binding::Location { location, .. }) => Some(location),
                    _ => None,
                })
                .max()
                .unwrap_or(0);
            assert!(
                max_loc <= 1,
                "vs_main inter-stage location {max_loc} must stay well below 14"
            );
        } else {
            panic!("vs_main must return SurfaceVsOutput struct");
        }
    }

    #[test]
    fn surface_wgsl_has_no_reverse_smoothstep_or_unprotected_pow() {
        assert!(
            !SURFACE_WGSL_SOURCE.contains("smoothstep(1.4, -1.4"),
            "reverse smoothstep forbidden"
        );
        assert!(
            !SURFACE_WGSL_SOURCE.contains("smoothstep(0.75, -0.75"),
            "reverse smoothstep forbidden"
        );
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
}
