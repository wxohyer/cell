//! GPU pipeline for compact rotated OBB capsule wire segments with dual-stage depth deduplication.
//!
//! - Sub-pass A (`pipeline_core`): solid core, `depth_write_enabled: true`, `CompareFunction::Less`.
//! - Sub-pass B (`pipeline_feather`): AA feather + teardrop pulse orb glow,
//!   `depth_write_enabled: false`, `CompareFunction::LessEqual`, Premultiplied Alpha blending.
//!
//! Supports full uploads and incremental dirty-slice uploads (`k / N` wires) via byte-offset
//! `queue.write_buffer` calls.

use std::ops::Range;

use bytemuck::{bytes_of, cast_slice};
use cell_graphics::{GraphCameraUniform, WireSegInstance, WireThemeUniform};
use wgpu::util::DeviceExt;

use crate::ui::surface::EARLY_Z_DEPTH_FORMAT;

pub const GRAPH_WIRE_WGSL_SOURCE: &str = include_str!("wire.wgsl");

const INITIAL_SEGMENT_CAPACITY: usize = 256;
const INITIAL_ORB_CAPACITY: usize = 64;

/// Upload telemetry returned by [`GraphWirePipeline`] upload operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WireUploadStats {
    pub dirty_ranges: usize,
    pub dirty_segments: usize,
    pub total_core_segments: usize,
    pub total_orb_segments: usize,
    pub uploaded_bytes: u64,
    pub full_reupload: bool,
}

/// Instanced wire GPU pipeline supporting zero-seam `BlendOperation::Max` wire-layer rendering
/// as well as dual-stage Early-Z / PMA fallback modes.
pub struct GraphWirePipeline {
    pipeline_core: wgpu::RenderPipeline,
    pipeline_feather: wgpu::RenderPipeline,
    pipeline_feather_max: wgpu::RenderPipeline,
    pipeline_max_depth: wgpu::RenderPipeline,
    pipeline_feather_no_depth: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    camera_buffer: wgpu::Buffer,
    theme_buffer: wgpu::Buffer,
    core_buffer: wgpu::Buffer,
    core_capacity: usize,
    core_count: u32,
    core_uploaded_once: bool,
    core_bind_group: wgpu::BindGroup,
    orb_buffer: wgpu::Buffer,
    orb_capacity: usize,
    orb_count: u32,
    orb_bind_group: wgpu::BindGroup,
    last_theme: Option<WireThemeUniform>,
}

impl GraphWirePipeline {
    fn create_segment_buffer(
        device: &wgpu::Device,
        capacity: usize,
        label: &'static str,
    ) -> wgpu::Buffer {
        let size = (capacity.max(1) * std::mem::size_of::<WireSegInstance>()) as u64;
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        camera_buffer: &wgpu::Buffer,
        theme_buffer: &wgpu::Buffer,
        segment_buffer: &wgpu::Buffer,
        label: &'static str,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: theme_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: segment_buffer.as_entire_binding(),
                },
            ],
        })
    }

    fn build_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        vs_entry: &'static str,
        fs_entry: &'static str,
        blend: wgpu::BlendState,
        depth_stencil: Option<wgpu::DepthStencilState>,
        label: &'static str,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs_entry),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fs_entry),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(blend),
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
            label: Some("render.ui.graph.wire.shader"),
            source: wgpu::ShaderSource::Wgsl(GRAPH_WIRE_WGSL_SOURCE.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.graph.wire.bind_group_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<GraphCameraUniform>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<WireThemeUniform>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<WireSegInstance>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.graph.wire.pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        // Sub-pass A fallback: solid opaque core writes Depth24Plus (`Less`).
        let pipeline_core = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            "vs_core",
            "fs_core",
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
            Some(wgpu::DepthStencilState {
                format: EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            "render.ui.graph.wire.pipeline.core_depth",
        );

        // Sub-pass B：AA 羽化与柔和外发光读取深度（`Less` 拒绝已被 Sub-pass A 写入的实心芯线像素，
        // 避免同线二次着色，且防止底层线羽化穿透上层异色实心芯线）。
        let pipeline_feather = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            "vs_feather_orb",
            "fs_feather_orb",
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
            Some(wgpu::DepthStencilState {
                format: EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            "render.ui.graph.wire.pipeline.feather_depth",
        );

        // Primary zero-seam wire-layer pass: `BlendOperation::Max` performs exact capsule union
        // at every segment joint (zero double-blending, zero core/feather seam) while still
        // Early-Z testing against the opaque node depth prepass.
        let max_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Max,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Max,
            },
        };
        // Offscreen wire-layer Sub-pass B: `BlendOperation::Max` with `CompareFunction::Less`
        // performs exact capsule union across adjacent polyline segment joints (zero outer-glow
        // double-blending beads) while still rejecting pixels already written by Sub-pass A core.
        let pipeline_feather_max = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            "vs_feather_orb",
            "fs_feather_orb",
            max_blend,
            Some(wgpu::DepthStencilState {
                format: EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            "render.ui.graph.wire.pipeline.feather_max_depth",
        );

        let pipeline_max_depth = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            "vs_feather_orb",
            "fs_feather_orb",
            max_blend,
            Some(wgpu::DepthStencilState {
                format: EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            "render.ui.graph.wire.pipeline.max_depth",
        );

        let pipeline_feather_no_depth = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            "vs_feather_orb",
            "fs_feather_orb",
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
            None,
            "render.ui.graph.wire.pipeline.feather_no_depth",
        );

        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.graph.wire.camera"),
            contents: bytes_of(&GraphCameraUniform::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let theme_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.graph.wire.theme"),
            contents: bytes_of(&WireThemeUniform::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let core_capacity = INITIAL_SEGMENT_CAPACITY;
        let core_buffer = Self::create_segment_buffer(
            device,
            core_capacity,
            "render.ui.graph.wire.core_segments",
        );
        let core_bind_group = Self::create_bind_group(
            device,
            &bind_group_layout,
            &camera_buffer,
            &theme_buffer,
            &core_buffer,
            "render.ui.graph.wire.core_bind_group",
        );

        let orb_capacity = INITIAL_ORB_CAPACITY;
        let orb_buffer = Self::create_segment_buffer(
            device,
            orb_capacity,
            "render.ui.graph.wire.orb_segments",
        );
        let orb_bind_group = Self::create_bind_group(
            device,
            &bind_group_layout,
            &camera_buffer,
            &theme_buffer,
            &orb_buffer,
            "render.ui.graph.wire.orb_bind_group",
        );

        Self {
            pipeline_core,
            pipeline_feather,
            pipeline_feather_max,
            pipeline_max_depth,
            pipeline_feather_no_depth,
            bind_group_layout,
            camera_buffer,
            theme_buffer,
            core_buffer,
            core_capacity,
            core_count: 0,
            core_uploaded_once: false,
            core_bind_group,
            orb_buffer,
            orb_capacity,
            orb_count: 0,
            orb_bind_group,
            last_theme: None,
        }
    }

    /// Updates camera uniform (48B).
    pub fn write_camera(&self, queue: &wgpu::Queue, camera: &GraphCameraUniform) {
        queue.write_buffer(&self.camera_buffer, 0, bytes_of(camera));
    }

    /// Updates theme uniform (80B) only when changed — switching Light/Dark theme requires
    /// zero segment buffer rebuilds or reuploads.
    pub fn write_theme(&mut self, queue: &wgpu::Queue, theme: &WireThemeUniform) -> bool {
        if self
            .last_theme
            .is_some_and(|prev| bytes_of(&prev) == bytes_of(theme))
        {
            return false;
        }
        queue.write_buffer(&self.theme_buffer, 0, bytes_of(theme));
        self.last_theme = Some(*theme);
        true
    }

    /// Uploads core wire segments (either full or incremental dirty ranges) and orb wide-quad segments.
    pub fn upload_segments(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        core_segments: &[WireSegInstance],
        dirty_core_ranges: Option<&[Range<usize>]>,
        orb_segments: &[WireSegInstance],
    ) -> WireUploadStats {
        let stride = std::mem::size_of::<WireSegInstance>() as u64;
        let mut stats = WireUploadStats {
            total_core_segments: core_segments.len(),
            total_orb_segments: orb_segments.len(),
            ..Default::default()
        };

        let mut reallocated_core = false;
        if core_segments.len() > self.core_capacity {
            let next_cap = core_segments
                .len()
                .next_power_of_two()
                .max(INITIAL_SEGMENT_CAPACITY);
            self.core_buffer = Self::create_segment_buffer(
                device,
                next_cap,
                "render.ui.graph.wire.core_segments",
            );
            self.core_capacity = next_cap;
            self.core_bind_group = Self::create_bind_group(
                device,
                &self.bind_group_layout,
                &self.camera_buffer,
                &self.theme_buffer,
                &self.core_buffer,
                "render.ui.graph.wire.core_bind_group",
            );
            reallocated_core = true;
        }

        if !core_segments.is_empty() {
            let must_full_upload = reallocated_core
                || !self.core_uploaded_once
                || core_segments.len() != self.core_count as usize;
            match dirty_core_ranges {
                Some(ranges) if !must_full_upload => {
                    for range in ranges {
                        let start = range.start.min(core_segments.len());
                        let end = range.end.min(core_segments.len());
                        if start < end {
                            let slice = &core_segments[start..end];
                            let bytes = cast_slice(slice);
                            queue.write_buffer(&self.core_buffer, start as u64 * stride, bytes);
                            stats.dirty_ranges += 1;
                            stats.dirty_segments += slice.len();
                            stats.uploaded_bytes += bytes.len() as u64;
                        }
                    }
                }
                _ => {
                    let bytes = cast_slice(core_segments);
                    queue.write_buffer(&self.core_buffer, 0, bytes);
                    stats.dirty_ranges = 1;
                    stats.dirty_segments = core_segments.len();
                    stats.uploaded_bytes += bytes.len() as u64;
                    stats.full_reupload = true;
                    self.core_uploaded_once = true;
                }
            }
        }
        self.core_count = core_segments.len() as u32;

        if orb_segments.len() > self.orb_capacity {
            let next_cap = orb_segments
                .len()
                .next_power_of_two()
                .max(INITIAL_ORB_CAPACITY);
            self.orb_buffer = Self::create_segment_buffer(
                device,
                next_cap,
                "render.ui.graph.wire.orb_segments",
            );
            self.orb_capacity = next_cap;
            self.orb_bind_group = Self::create_bind_group(
                device,
                &self.bind_group_layout,
                &self.camera_buffer,
                &self.theme_buffer,
                &self.orb_buffer,
                "render.ui.graph.wire.orb_bind_group",
            );
        }
        if !orb_segments.is_empty() {
            let bytes = cast_slice(orb_segments);
            queue.write_buffer(&self.orb_buffer, 0, bytes);
            stats.uploaded_bytes += bytes.len() as u64;
        }
        self.orb_count = orb_segments.len() as u32;

        stats
    }

    /// Returns total allocated GPU storage buffer capacity in bytes (`core_buffer + orb_buffer`).
    pub fn allocated_buffer_bytes(&self) -> u64 {
        ((self.core_capacity.max(1) + self.orb_capacity.max(1))
            * std::mem::size_of::<WireSegInstance>()) as u64
    }

    /// Returns true if there is at least one core or orb wire segment to render.
    #[inline]
    pub fn has_segments(&self) -> bool {
        self.core_count > 0 || self.orb_count > 0
    }

    /// 连线层主路径（渲染到透明离屏 `wire_att.view`）：
    /// - 主体连线走「Sub-pass A 实心芯线写深度 (`Less` + PMA) + Sub-pass B 羽化/发光/虚线 (`Less` + `BlendOperation::Max`)」，
    ///   既保证异色连线交叉按 `depth_z` 精确覆盖（红绿交叉不变黄），又消除相邻胶囊段接头处外发光重复叠加的串珠感；
    /// - 光球层独立走 `BlendOperation::Max` (`LessEqual`)，保持相邻光球段零接缝并覆盖在所属芯线之上。
    pub fn draw_max_depth<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> u32 {
        let mut draws = 0u32;
        if self.core_count > 0 {
            pass.set_pipeline(&self.pipeline_core);
            pass.set_bind_group(0, &self.core_bind_group, &[]);
            pass.draw(0..6, 0..self.core_count);
            draws += 1;

            pass.set_pipeline(&self.pipeline_feather_max);
            pass.set_bind_group(0, &self.core_bind_group, &[]);
            pass.draw(0..6, 0..self.core_count);
            draws += 1;
        }
        if self.orb_count > 0 {
            pass.set_pipeline(&self.pipeline_max_depth);
            pass.set_bind_group(0, &self.orb_bind_group, &[]);
            pass.draw(0..6, 0..self.orb_count);
            draws += 1;
        }
        draws
    }

    /// 双阶段深度去重连线绘制（无独立离屏连线层时的直接合成路径）。
    pub fn draw_depth<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> u32 {
        let mut draws = 0u32;
        if self.core_count > 0 {
            // Sub-pass A: solid opaque core writes depth (`Less`).
            pass.set_pipeline(&self.pipeline_core);
            pass.set_bind_group(0, &self.core_bind_group, &[]);
            pass.draw(0..6, 0..self.core_count);
            draws += 1;

            // Sub-pass B: AA feather / error halo / preview dashed wire (`Less`, PMA).
            pass.set_pipeline(&self.pipeline_feather);
            pass.set_bind_group(0, &self.core_bind_group, &[]);
            pass.draw(0..6, 0..self.core_count);
            draws += 1;
        }
        if self.orb_count > 0 {
            // Sub-pass B (orb layer): `LessEqual` 骑在所属芯线之上。
            pass.set_pipeline(&self.pipeline_max_depth);
            pass.set_bind_group(0, &self.orb_bind_group, &[]);
            pass.draw(0..6, 0..self.orb_count);
            draws += 1;
        }
        draws
    }

    /// Single-pass depth-tested feather draw (skips Sub-pass A core depth write for A/B comparison).
    pub fn draw_single_pass_depth<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> u32 {
        let mut draws = 0u32;
        if self.core_count > 0 {
            pass.set_pipeline(&self.pipeline_feather);
            pass.set_bind_group(0, &self.core_bind_group, &[]);
            pass.draw(0..6, 0..self.core_count);
            draws += 1;
        }
        if self.orb_count > 0 {
            pass.set_pipeline(&self.pipeline_feather);
            pass.set_bind_group(0, &self.orb_bind_group, &[]);
            pass.draw(0..6, 0..self.orb_count);
            draws += 1;
        }
        draws
    }

    /// Fallback depthless draw path (single-pass AA + orb).
    pub fn draw_no_depth<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> u32 {
        let mut draws = 0u32;
        if self.core_count > 0 {
            pass.set_pipeline(&self.pipeline_feather_no_depth);
            pass.set_bind_group(0, &self.core_bind_group, &[]);
            pass.draw(0..6, 0..self.core_count);
            draws += 1;
        }
        if self.orb_count > 0 {
            pass.set_pipeline(&self.pipeline_feather_no_depth);
            pass.set_bind_group(0, &self.orb_bind_group, &[]);
            pass.draw(0..6, 0..self.orb_count);
            draws += 1;
        }
        draws
    }
}

#[cfg(test)]
mod tests {
    use super::GRAPH_WIRE_WGSL_SOURCE;

    #[test]
    fn wire_wgsl_passes_naga_validation_and_guards_ub() {
        let module = wgpu::naga::front::wgsl::parse_str(GRAPH_WIRE_WGSL_SOURCE)
            .expect("wire.wgsl must parse cleanly");
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .expect("wire.wgsl must pass full Naga validation");

        // Verify all 4 entry points exist.
        let names: Vec<&str> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
        for expected in ["vs_core", "vs_feather_orb", "fs_core", "fs_feather_orb"] {
            assert!(
                names.contains(&expected),
                "wire.wgsl missing entry point {expected}"
            );
        }

        // Static regression guards for analytical AA, erf glow, and Metal/DXC pow() UB safety.
        assert!(
            GRAPH_WIRE_WGSL_SOURCE.contains("fwidth(dist)"),
            "wire.wgsl must use fwidth(dist)-floored symmetric AA"
        );
        assert!(
            GRAPH_WIRE_WGSL_SOURCE.contains("fn approx_erf"),
            "wire.wgsl must provide analytical erf() Gaussian outer glow"
        );
        assert!(
            GRAPH_WIRE_WGSL_SOURCE.contains("max(1.0 - u_tail, 1e-4)"),
            "orb tail pow() input must be clamped >= 1e-4"
        );
    }
}
