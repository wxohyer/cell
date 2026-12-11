//! 全屏像素级液化后处理 Pass。
//!
//! 实现 [`UiPostProcessPass`]，在全局全屏后处理链中直接对已渲染的主 UI 离屏帧缓冲
//! 按屏幕逻辑坐标的向前推和径向鼓胀笔刷逆向采样。

use bytemuck::{Pod, Zeroable, bytes_of};
use cell_graphics::post_process::{UiLiquifyBrush, UiLiquifyBulgeBrush, UiLiquifyEffect};
use wgpu::util::DeviceExt;

use super::{FullscreenTarget, UiPostProcessFrameInfo, UiPostProcessPass};
use crate::core::context::RenderContext;
use crate::core::resource_budget::{FramePins, ResourceBudgetError, ResourceClass, ResourceLease};
use crate::ui::resources::UiResourceScope;

/// 单帧全屏液化 Pass 最多叠加的笔刷数量。
pub const MAX_LIQUIFY_BRUSHES: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuLiquifyBrush {
    pos: [f32; 2],
    dir: [f32; 2],
    radius: f32,
    pressure: f32,
    coefficient: f32,
    iterations: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuLiquifyUniform {
    screen_size: [f32; 2],
    max_warp: f32,
    brush_count: u32,
    brushes: [GpuLiquifyBrush; MAX_LIQUIFY_BRUSHES],
}

struct LiquifyGpuResources {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buffer: wgpu::Buffer,
    allocation: ResourceLease,
    cached_bind_group: Option<(u64, wgpu::BindGroup)>,
}

impl LiquifyGpuResources {
    fn new(
        device: &wgpu::Device,
        scope: &UiResourceScope,
        format: wgpu::TextureFormat,
    ) -> Result<Self, ResourceBudgetError> {
        let allocation = scope.allocate(
            ResourceClass::PipelineAuxiliary,
            std::mem::size_of::<GpuLiquifyUniform>() as u64,
        )?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.post_process.liquify.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/ui_liquify.wgsl").into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.post_process.liquify.bind_group_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.post_process.liquify.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let default_uniform = GpuLiquifyUniform::default();
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.post_process.liquify.uniform"),
            contents: bytes_of(&default_uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.post_process.liquify.pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.post_process.liquify.pipeline"),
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
                    blend: Some(wgpu::BlendState::REPLACE),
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
            format,
            pipeline,
            bind_group_layout,
            sampler,
            uniform_buffer,
            allocation,
            cached_bind_group: None,
        })
    }

    fn ensure_bind_group(&mut self, device: &wgpu::Device, src_target: &FullscreenTarget) {
        let generation = src_target.generation();
        if self
            .cached_bind_group
            .as_ref()
            .is_some_and(|(cached_gen, _)| *cached_gen == generation)
        {
            return;
        }
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.post_process.liquify.bind_group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(src_target.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.cached_bind_group = Some((generation, bind_group));
    }
}

/// 全屏液化后处理 Pass。首次激活时才惰性创建 GPU 管线，闲置时零开销。
#[derive(Default)]
pub struct UiLiquifyPass {
    brushes: Vec<UiLiquifyBrush>,
    bulges: Vec<UiLiquifyBulgeBrush>,
    max_warp: f32,
    gpu: Option<LiquifyGpuResources>,
}

impl UiLiquifyPass {
    pub fn new() -> Self {
        Self::default()
    }

    /// 同步本帧来自 `UiMesh::post_process` 的液化效果参数。
    pub fn set_effect(&mut self, effect: Option<&UiLiquifyEffect>) {
        self.brushes.clear();
        self.bulges.clear();
        self.max_warp = 0.0;
        let Some(effect) = effect else {
            return;
        };
        for &brush in effect.brushes.iter().take(MAX_LIQUIFY_BRUSHES) {
            if brush.is_effective() {
                self.brushes.push(brush);
            }
        }
        self.max_warp = if effect.max_warp.is_finite() && effect.max_warp > 0.0 {
            effect.max_warp
        } else {
            self.brushes
                .iter()
                .map(|b| b.pressure)
                .fold(0.0_f32, f32::max)
        };
    }

    pub(super) fn set_bulges(&mut self, brushes: &[UiLiquifyBulgeBrush]) {
        self.bulges.clear();
        let remaining = MAX_LIQUIFY_BRUSHES - self.brushes.len();
        self.bulges.extend(
            brushes
                .iter()
                .copied()
                .filter(UiLiquifyBulgeBrush::is_effective)
                .take(remaining),
        );
    }

    pub fn brush_count(&self) -> usize {
        self.brushes.len() + self.bulges.len()
    }
}

impl UiPostProcessPass for UiLiquifyPass {
    fn name(&self) -> &'static str {
        "render.ui.post_process.liquify"
    }

    fn is_active(&self) -> bool {
        self.brush_count() != 0
    }

    fn prepare(
        &mut self,
        ctx: &RenderContext,
        scope: &UiResourceScope,
        src_target: &FullscreenTarget,
        frame: UiPostProcessFrameInfo,
    ) -> Result<(), ResourceBudgetError> {
        let need_rebuild = self
            .gpu
            .as_ref()
            .is_none_or(|gpu| gpu.format != frame.target_format);
        if need_rebuild {
            self.gpu = Some(LiquifyGpuResources::new(
                ctx.device(),
                scope,
                frame.target_format,
            )?);
        }
        let brush_count = self.brush_count() as u32;
        let gpu = self.gpu.as_mut().expect("liquify GPU resources initialized");
        gpu.ensure_bind_group(ctx.device(), src_target);

        let mut gpu_brushes = [GpuLiquifyBrush::default(); MAX_LIQUIFY_BRUSHES];
        let (directional, radial) = gpu_brushes.split_at_mut(self.brushes.len());
        for (dst, src) in directional.iter_mut().zip(&self.brushes) {
            *dst = GpuLiquifyBrush {
                pos: [src.pos.x, src.pos.y],
                dir: [src.dir.x, src.dir.y],
                radius: src.radius,
                pressure: src.pressure,
                ..GpuLiquifyBrush::default()
            };
        }
        for (dst, src) in radial.iter_mut().zip(&self.bulges) {
            *dst = GpuLiquifyBrush {
                pos: [src.pos.x, src.pos.y],
                radius: src.radius,
                pressure: src.pressure,
                coefficient: src.coefficient,
                iterations: src.iterations,
                ..GpuLiquifyBrush::default()
            };
        }
        let uniform = GpuLiquifyUniform {
            screen_size: [frame.logical_size.x.max(1.0), frame.logical_size.y.max(1.0)],
            max_warp: self.max_warp.max(0.001),
            brush_count,
            brushes: gpu_brushes,
        };
        ctx.queue()
            .write_buffer(&gpu.uniform_buffer, 0, bytes_of(&uniform));
        Ok(())
    }

    fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        if let Some(gpu) = &self.gpu {
            pins.retain_resource(&gpu.allocation)?;
        }
        Ok(())
    }

    fn encode(&self, encoder: &mut wgpu::CommandEncoder, dst_view: &wgpu::TextureView) {
        let Some(gpu) = &self.gpu else {
            return;
        };
        let Some((_, bind_group)) = &gpu.cached_bind_group else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(self.name()),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&gpu.pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquify_uniform_matches_wgsl_std140_layout() {
        assert_eq!(std::mem::size_of::<GpuLiquifyBrush>(), 32);
        assert_eq!(std::mem::offset_of!(GpuLiquifyBrush, coefficient), 24);
        assert_eq!(std::mem::offset_of!(GpuLiquifyBrush, iterations), 28);
        // 16 bytes header + 16 * 32 bytes brushes = 528 bytes
        assert_eq!(std::mem::size_of::<GpuLiquifyUniform>(), 528);
    }
}
