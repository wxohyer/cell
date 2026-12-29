//! 共享 Dual Kawase 模糊金字塔与自适应稳帧调节器（Adaptive Quality Governor）。
//!
//! 同时服务 Phase 2（`LayerBlur` 局部离屏模糊）与 Phase 3（`BackgroundBlur` / `Glass` 背景快照）。
//! 无活跃特效时零纹理分配、零额外 RenderPass；兼容 Desktop、WebGPU 与 WebGL2。

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;
use wgpu::{
    BindGroup, BindGroupLayout, Buffer, CommandEncoder, RenderPassColorAttachment,
    RenderPassDescriptor, RenderPipeline, Sampler, Texture, TextureDescriptor, TextureDimension,
    TextureFormat, TextureUsages, TextureView, TextureViewDescriptor,
};

use super::resources::UiResourceScope;
use crate::core::resource_budget::{FramePins, ResourceBudgetError, ResourceClass, ResourceLease};

pub const MAX_EFFECT_TARGET_DIM: u32 = 4096;

/// 特效画质档位偏好。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EffectQuality {
    /// 根据帧时间自动在 Full / Fast / Minimal 间平滑切换。
    #[default]
    Auto,
    /// 始终最高画质（1/2 分辨率起步 + 完整 RGB 色散）。
    High,
    /// 均衡档位（1/4 分辨率起步 + 单通道折射）。
    Balanced,
    /// 性能优先（跳过实时 Backdrop/LayerBlur，走轻量半透明退化）。
    Performance,
}

/// 自适应稳帧调节器当前生效档位。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EffectiveQualityTier {
    /// 1/2 分辨率起步 Dual Kawase + 完整 RGB 色散。
    #[default]
    Full,
    /// 1/4 分辨率起步 Dual Kawase + 单通道折射（纹理带宽降低 ~66%）。
    Fast,
    /// 暂停实时模糊/折射抓取，退化为半透明质感底 + 菲涅尔边。
    Minimal,
}

/// 基于 EMA 帧时的轻量稳帧阀（仅在连续交互重绘帧统计，空闲不触发）。
#[derive(Debug)]
pub struct AdaptiveQualityGovernor {
    preference: EffectQuality,
    tier: EffectiveQualityTier,
    target_budget_ms: f32,
    ema_ms: f32,
    over_budget_streak: u32,
    under_budget_streak: u32,
    gesture_active: bool,
}

impl Default for AdaptiveQualityGovernor {
    fn default() -> Self {
        Self::new(60)
    }
}

impl AdaptiveQualityGovernor {
    pub fn new(target_fps: u32) -> Self {
        let budget = match target_fps {
            0..=60 => 11.0,
            61..=90 => 7.5,
            _ => 5.5,
        };
        Self {
            preference: EffectQuality::Auto,
            tier: EffectiveQualityTier::Full,
            target_budget_ms: budget,
            ema_ms: 0.0,
            over_budget_streak: 0,
            under_budget_streak: 0,
            gesture_active: false,
        }
    }

    pub fn set_preference(&mut self, preference: EffectQuality) {
        self.preference = preference;
        self.tier = match preference {
            EffectQuality::Auto | EffectQuality::High => EffectiveQualityTier::Full,
            EffectQuality::Balanced => EffectiveQualityTier::Fast,
            EffectQuality::Performance => EffectiveQualityTier::Minimal,
        };
        self.over_budget_streak = 0;
        self.under_budget_streak = 0;
    }

    pub fn preference(&self) -> EffectQuality {
        self.preference
    }

    /// 连续高速缩放 / 窗口调整大小期间可临时压至 Fast 档位。
    pub fn set_gesture_active(&mut self, active: bool) {
        self.gesture_active = active;
    }

    pub fn effective_tier(&self) -> EffectiveQualityTier {
        match self.preference {
            EffectQuality::High => EffectiveQualityTier::Full,
            EffectQuality::Balanced => EffectiveQualityTier::Fast,
            EffectQuality::Performance => EffectiveQualityTier::Minimal,
            EffectQuality::Auto => {
                if self.gesture_active && self.tier == EffectiveQualityTier::Full {
                    EffectiveQualityTier::Fast
                } else {
                    self.tier
                }
            }
        }
    }

    /// 记录一帧实际 UI 渲染耗时（毫秒），按防抖阈值平滑升降级。
    pub fn record_frame_ms(&mut self, frame_ms: f32) {
        if self.preference != EffectQuality::Auto || !frame_ms.is_finite() || frame_ms < 0.0 {
            return;
        }
        if self.ema_ms <= 0.0 {
            self.ema_ms = frame_ms;
        } else {
            self.ema_ms = self.ema_ms * 0.8 + frame_ms * 0.2;
        }
        if self.ema_ms > self.target_budget_ms {
            self.over_budget_streak = self.over_budget_streak.saturating_add(1);
            self.under_budget_streak = 0;
            if self.over_budget_streak >= 3 {
                self.tier = match self.tier {
                    EffectiveQualityTier::Full => EffectiveQualityTier::Fast,
                    EffectiveQualityTier::Fast | EffectiveQualityTier::Minimal => {
                        EffectiveQualityTier::Minimal
                    }
                };
                self.over_budget_streak = 0;
            }
        } else if self.ema_ms < self.target_budget_ms * 0.6 {
            self.under_budget_streak = self.under_budget_streak.saturating_add(1);
            self.over_budget_streak = 0;
            if self.under_budget_streak >= 30 {
                self.tier = match self.tier {
                    EffectiveQualityTier::Minimal => EffectiveQualityTier::Fast,
                    EffectiveQualityTier::Fast | EffectiveQualityTier::Full => {
                        EffectiveQualityTier::Full
                    }
                };
                self.under_budget_streak = 0;
            }
        } else {
            self.over_budget_streak = 0;
            self.under_budget_streak = 0;
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct BlurUniform {
    pub texel_params: [f32; 4],
    pub prog_params: [f32; 4],
    pub dst_rect: [f32; 4],
}

/// 可复用的单张离屏颜色目标（附带租约）。
pub(super) struct EffectTexture {
    pub texture: Texture,
    pub view: TextureView,
    pub size: (u32, u32),
    pub format: TextureFormat,
    pub allocation: ResourceLease,
    pub generation: u64,
}

static NEXT_EFFECT_TEXTURE_GEN: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);

impl EffectTexture {
    pub fn ensure(
        slot: &mut Option<Self>,
        device: &wgpu::Device,
        scope: &UiResourceScope,
        label: &'static str,
        size: (u32, u32),
        format: TextureFormat,
        usage: TextureUsages,
    ) -> Result<bool, ResourceBudgetError> {
        let w = size.0.clamp(1, MAX_EFFECT_TARGET_DIM);
        let h = size.1.clamp(1, MAX_EFFECT_TARGET_DIM);
        if slot
            .as_ref()
            .is_some_and(|t| t.size == (w, h) && t.format == format)
        {
            return Ok(false);
        }
        let bpp = format_bpp(format);
        let bytes = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(bpp);
        let allocation = scope.allocate(ResourceClass::ViewTarget, bytes)?;
        let texture = device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        let generation =
            NEXT_EFFECT_TEXTURE_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        *slot = Some(Self {
            texture,
            view,
            size: (w, h),
            format,
            allocation,
            generation,
        });
        Ok(true)
    }

    pub fn pin(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        pins.retain_resource(&self.allocation)
    }
}

/// 共享 Dual Kawase 模糊金字塔管线（延迟初始化：无模糊/玻璃帧零创建）。
pub(super) struct DualKawaseBlur {
    format: TextureFormat,
    layout: BindGroupLayout,
    sampler: Sampler,
    down_pipeline: RenderPipeline,
    #[allow(dead_code)]
    up_pipeline: RenderPipeline,
    composite_pipeline: RenderPipeline,
    blit_pipeline: RenderPipeline,
    /// 供 `BackdropSnapshot` 复用的源与 3 级金字塔。
    pub src: Option<EffectTexture>,
    /// 供 `FilterLayer`（`BeginFilter`/`EndFilter`）独占使用的离屏源，防止内部 `CaptureBackdrop` 互相覆盖。
    pub filter_src: Option<EffectTexture>,
    pub mip1: Option<EffectTexture>,
    pub mip2: Option<EffectTexture>,
    pub mip3: Option<EffectTexture>,
    /// 主 UI 分段离屏目标（仅在存在 `FilterLayer` 或 `BackdropSnapshot` 时按需分配）。
    pub main_rt: Option<EffectTexture>,
    blit_slot: Option<(u64, Buffer, BindGroup)>,
    pyramid_slots: Vec<[Option<(u64, Buffer, BindGroup)>; 3]>,
    composite_slots: Vec<Option<([u64; 4], Buffer, BindGroup)>>,
}

impl DualKawaseBlur {
    pub fn new(device: &wgpu::Device, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.blur.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ui_blur.wgsl").into()),
        });
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                multisampled: false,
                view_dimension: wgpu::TextureViewDimension::D2,
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.blur.layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex_entry(2),
                tex_entry(3),
                tex_entry(4),
                tex_entry(5),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.blur.pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make_pipeline = |label, vs, fs, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.blur.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            format,
            layout,
            sampler,
            down_pipeline: make_pipeline("render.ui.blur.down", "vs_fullscreen", "fs_downsample", None),
            up_pipeline: make_pipeline("render.ui.blur.up", "vs_fullscreen", "fs_upsample", None),
            composite_pipeline: make_pipeline(
                "render.ui.blur.composite",
                "vs_rect",
                "fs_composite_layer",
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
            blit_pipeline: make_pipeline("render.ui.blur.blit", "vs_fullscreen", "fs_blit", None),
            src: None,
            filter_src: None,
            mip1: None,
            mip2: None,
            mip3: None,
            main_rt: None,
            blit_slot: None,
            pyramid_slots: Vec::new(),
            composite_slots: Vec::new(),
        }
    }

    #[allow(dead_code)]
    pub fn format(&self) -> TextureFormat {
        self.format
    }

    pub fn ensure_main_rt(
        &mut self,
        device: &wgpu::Device,
        scope: &UiResourceScope,
        size: (u32, u32),
    ) -> Result<(), ResourceBudgetError> {
        EffectTexture::ensure(
            &mut self.main_rt,
            device,
            scope,
            "render.ui.effects.main_rt",
            size,
            self.format,
            TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC,
        )?;
        Ok(())
    }

    /// 仅当帧内存在 `FilterLayer` 时分配，避免与 `CaptureBackdrop` 抢占同一张 `src` 纹理。
    pub fn ensure_filter_src(
        &mut self,
        device: &wgpu::Device,
        scope: &UiResourceScope,
        size: (u32, u32),
    ) -> Result<(), ResourceBudgetError> {
        EffectTexture::ensure(
            &mut self.filter_src,
            device,
            scope,
            "render.ui.effects.filter_src",
            size,
            self.format,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        )?;
        Ok(())
    }

    /// 按需确保 `src` 及三级 Dual Kawase 金字塔（`1/2`, `1/4`, `1/8`）就绪。
    pub fn ensure_pyramid(
        &mut self,
        device: &wgpu::Device,
        scope: &UiResourceScope,
        size: (u32, u32),
        tier: EffectiveQualityTier,
    ) -> Result<(), ResourceBudgetError> {
        let w = size.0.clamp(1, MAX_EFFECT_TARGET_DIM);
        let h = size.1.clamp(1, MAX_EFFECT_TARGET_DIM);
        let usage = TextureUsages::RENDER_ATTACHMENT
            | TextureUsages::TEXTURE_BINDING
            | TextureUsages::COPY_DST;
        EffectTexture::ensure(
            &mut self.src,
            device,
            scope,
            "render.ui.blur.src",
            (w, h),
            self.format,
            usage,
        )?;
        let shift = if tier == EffectiveQualityTier::Fast { 2 } else { 1 };
        let m1 = ((w >> shift).max(1), (h >> shift).max(1));
        let m2 = ((m1.0 >> 1).max(1), (m1.1 >> 1).max(1));
        let m3 = ((m2.0 >> 1).max(1), (m2.1 >> 1).max(1));
        EffectTexture::ensure(
            &mut self.mip1,
            device,
            scope,
            "render.ui.blur.mip1",
            m1,
            self.format,
            usage,
        )?;
        EffectTexture::ensure(
            &mut self.mip2,
            device,
            scope,
            "render.ui.blur.mip2",
            m2,
            self.format,
            usage,
        )?;
        EffectTexture::ensure(
            &mut self.mip3,
            device,
            scope,
            "render.ui.blur.mip3",
            m3,
            self.format,
            usage,
        )?;
        Ok(())
    }

    pub fn pin_all(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        for slot in [
            &self.main_rt,
            &self.src,
            &self.filter_src,
            &self.mip1,
            &self.mip2,
            &self.mip3,
        ]
        .into_iter()
        .flatten()
        {
            slot.pin(pins)?;
        }
        Ok(())
    }

    fn make_bind_group(
        &self,
        device: &wgpu::Device,
        uniform: &BlurUniform,
        src: &TextureView,
        m1: &TextureView,
        m2: &TextureView,
        m3: &TextureView,
    ) -> (Buffer, BindGroup) {
        let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.blur.uniform"),
            contents: bytemuck::bytes_of(uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.blur.bindgroup"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(m1),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(m2),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(m3),
                },
            ],
        });
        (buf, bg)
    }

    fn make_cached_bind_group(
        &self,
        device: &wgpu::Device,
        uniform: &BlurUniform,
        src: &TextureView,
        m1: &TextureView,
        m2: &TextureView,
        m3: &TextureView,
    ) -> (Buffer, BindGroup) {
        let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.blur.uniform"),
            contents: bytemuck::bytes_of(uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.blur.bindgroup"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(m1),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(m2),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(m3),
                },
            ],
        });
        (buf, bg)
    }

    pub fn prepare_blit_slot(&mut self, device: &wgpu::Device) {
        let Some(main_rt) = &self.main_rt else {
            return;
        };
        if self
            .blit_slot
            .as_ref()
            .is_some_and(|(g, _, _)| *g == main_rt.generation)
        {
            return;
        }
        let uniform = BlurUniform {
            texel_params: [0.0; 4],
            prog_params: [0.0; 4],
            dst_rect: [0.0, 0.0, 1.0, 1.0],
        };
        let (buf, bg) = self.make_cached_bind_group(
            device,
            &uniform,
            &main_rt.view,
            &main_rt.view,
            &main_rt.view,
            &main_rt.view,
        );
        self.blit_slot = Some((main_rt.generation, buf, bg));
    }

    pub fn prepare_pyramid_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot_idx: usize,
        from_filter_src: bool,
        valid_max_uv: [f32; 2],
        blur_scale: f32,
    ) {
        let (Some(src), Some(m1), Some(m2)) = (
            if from_filter_src {
                self.filter_src.as_ref()
            } else {
                self.src.as_ref()
            },
            self.mip1.as_ref(),
            self.mip2.as_ref(),
        ) else {
            return;
        };
        let offset = blur_scale.clamp(0.5, 4.0);
        let max_u = valid_max_uv[0].clamp(0.0, 1.0);
        let max_v = valid_max_uv[1].clamp(0.0, 1.0);
        let specs = [
            (src.generation, src.size, &src.view),
            (m1.generation, m1.size, &m1.view),
            (m2.generation, m2.size, &m2.view),
        ];
        if self.pyramid_slots.len() <= slot_idx {
            self.pyramid_slots
                .resize_with(slot_idx + 1, || [None, None, None]);
        }
        for (level, (in_gen, in_size, in_view)) in specs.into_iter().enumerate() {
            let uniform = BlurUniform {
                texel_params: [
                    1.0 / in_size.0.max(1) as f32,
                    1.0 / in_size.1.max(1) as f32,
                    offset,
                    0.0,
                ],
                prog_params: [0.0; 4],
                dst_rect: [max_u, max_v, 0.0, 0.0],
            };
            let needs_rebuild = self.pyramid_slots[slot_idx][level]
                .as_ref()
                .is_none_or(|(g, _, _)| *g != in_gen);
            if needs_rebuild {
                let (buf, bg) = self.make_cached_bind_group(
                    device, &uniform, in_view, in_view, in_view, in_view,
                );
                self.pyramid_slots[slot_idx][level] = Some((in_gen, buf, bg));
            } else if let Some((_, buf, _)) = self.pyramid_slots[slot_idx][level].as_ref() {
                queue.write_buffer(buf, 0, bytemuck::bytes_of(&uniform));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_composite_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot_idx: usize,
        dst_rect_uv: [f32; 4],
        mode: f32,
        start_radius: f32,
        end_radius: f32,
        angle_rad: f32,
    ) {
        let (Some(src), Some(m1), Some(m2), Some(m3)) =
            (&self.filter_src, &self.mip1, &self.mip2, &self.mip3)
        else {
            return;
        };
        let max_radius = start_radius.max(end_radius).max(1.0);
        let uniform = BlurUniform {
            texel_params: [0.0, 0.0, 1.0, mode],
            prog_params: [start_radius, end_radius, angle_rad, max_radius],
            dst_rect: dst_rect_uv,
        };
        let gens = [src.generation, m1.generation, m2.generation, m3.generation];
        if self.composite_slots.len() <= slot_idx {
            self.composite_slots.resize_with(slot_idx + 1, || None);
        }
        let needs_rebuild = self.composite_slots[slot_idx]
            .as_ref()
            .is_none_or(|(g, _, _)| *g != gens);
        if needs_rebuild {
            let (buf, bg) = self.make_cached_bind_group(
                device, &uniform, &src.view, &m1.view, &m2.view, &m3.view,
            );
            self.composite_slots[slot_idx] = Some((gens, buf, bg));
        } else if let Some((_, buf, _)) = self.composite_slots[slot_idx].as_ref() {
            queue.write_buffer(buf, 0, bytemuck::bytes_of(&uniform));
        }
    }

    pub fn encode_pyramid_cached(
        &self,
        device: &wgpu::Device,
        encoder: &mut CommandEncoder,
        slot_idx: usize,
        src_view: &TextureView,
        src_size: (u32, u32),
        valid_max_uv: [f32; 2],
        blur_scale: f32,
    ) {
        let (Some(m1), Some(m2), Some(m3)) = (&self.mip1, &self.mip2, &self.mip3) else {
            return;
        };
        let Some(slot) = self.pyramid_slots.get(slot_idx) else {
            self.encode_pyramid_from(device, encoder, src_view, src_size, valid_max_uv, blur_scale);
            return;
        };
        let views = [
            (&m1.view, "render.ui.blur.down1"),
            (&m2.view, "render.ui.blur.down2"),
            (&m3.view, "render.ui.blur.down3"),
        ];
        if slot.iter().any(|s| s.is_none()) {
            self.encode_pyramid_from(device, encoder, src_view, src_size, valid_max_uv, blur_scale);
            return;
        }
        for (level, (out_view, label)) in views.into_iter().enumerate() {
            let Some((_, _, bg)) = &slot[level] else {
                continue;
            };
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: out_view,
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
            pass.set_pipeline(&self.down_pipeline);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    pub fn encode_composite_cached(
        &self,
        device: &wgpu::Device,
        encoder: &mut CommandEncoder,
        slot_idx: usize,
        src_view: &TextureView,
        dst_view: &TextureView,
        dst_rect_uv: [f32; 4],
        mode: f32,
        start_radius: f32,
        end_radius: f32,
        angle_rad: f32,
    ) {
        let Some((_, _, bg)) = self.composite_slots.get(slot_idx).and_then(|s| s.as_ref()) else {
            self.encode_composite_layer(
                device,
                encoder,
                src_view,
                dst_view,
                dst_rect_uv,
                mode,
                start_radius,
                end_radius,
                angle_rad,
            );
            return;
        };
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("render.ui.blur.composite_layer"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: dst_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.composite_pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.draw(0..6, 0..1);
    }

    pub fn encode_blit_cached(
        &self,
        device: &wgpu::Device,
        encoder: &mut CommandEncoder,
        src_view: &TextureView,
        dst_view: &TextureView,
    ) {
        let Some((_, _, bg)) = &self.blit_slot else {
            self.encode_blit(device, encoder, src_view, dst_view);
            return;
        };
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("render.ui.effects.blit"),
            color_attachments: &[Some(RenderPassColorAttachment {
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
        pass.set_pipeline(&self.blit_pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// 编码 `src_view -> mip1 -> mip2 -> mip3` 的三级 Dual Kawase 降采样模糊金字塔，
    /// 并将采样 UV 严格钳位至 `valid_max_uv` 防止子矩形复制外的陈旧像素渗入 mip。
    pub fn encode_pyramid_from(
        &self,
        device: &wgpu::Device,
        encoder: &mut CommandEncoder,
        src_view: &TextureView,
        src_size: (u32, u32),
        valid_max_uv: [f32; 2],
        blur_scale: f32,
    ) {
        let (Some(m1), Some(m2), Some(m3)) = (&self.mip1, &self.mip2, &self.mip3) else {
            return;
        };
        let offset = blur_scale.clamp(0.5, 4.0);
        let max_u = valid_max_uv[0].clamp(0.0, 1.0);
        let max_v = valid_max_uv[1].clamp(0.0, 1.0);
        let steps = [
            (src_view, src_size, &m1.view, "render.ui.blur.down1"),
            (&m1.view, m1.size, &m2.view, "render.ui.blur.down2"),
            (&m2.view, m2.size, &m3.view, "render.ui.blur.down3"),
        ];
        for (in_view, in_size, out_view, label) in steps {
            let uniform = BlurUniform {
                texel_params: [
                    1.0 / in_size.0.max(1) as f32,
                    1.0 / in_size.1.max(1) as f32,
                    offset,
                    0.0,
                ],
                prog_params: [0.0; 4],
                dst_rect: [max_u, max_v, 0.0, 0.0],
            };
            let (_buf, bg) = self.make_bind_group(device, &uniform, in_view, in_view, in_view, in_view);
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: out_view,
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
            pass.set_pipeline(&self.down_pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// 将当前模糊金字塔以单次 Pass（Uniform 或 Progressive）混合贴回 `dst_view`。
    #[allow(clippy::too_many_arguments)]
    pub fn encode_composite_layer(
        &self,
        device: &wgpu::Device,
        encoder: &mut CommandEncoder,
        src_view: &TextureView,
        dst_view: &TextureView,
        dst_rect_uv: [f32; 4],
        mode: f32,
        start_radius: f32,
        end_radius: f32,
        angle_rad: f32,
    ) {
        let (Some(m1), Some(m2), Some(m3)) = (&self.mip1, &self.mip2, &self.mip3) else {
            return;
        };
        let max_radius = start_radius.max(end_radius).max(1.0);
        let uniform = BlurUniform {
            texel_params: [0.0, 0.0, 1.0, mode],
            prog_params: [start_radius, end_radius, angle_rad, max_radius],
            dst_rect: dst_rect_uv,
        };
        let (_buf, bg) = self.make_bind_group(device, &uniform, src_view, &m1.view, &m2.view, &m3.view);
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("render.ui.blur.composite_layer"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: dst_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.composite_pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..6, 0..1);
    }

    pub fn encode_blit(
        &self,
        device: &wgpu::Device,
        encoder: &mut CommandEncoder,
        src_view: &TextureView,
        dst_view: &TextureView,
    ) {
        let uniform = BlurUniform {
            texel_params: [0.0; 4],
            prog_params: [0.0; 4],
            dst_rect: [0.0, 0.0, 1.0, 1.0],
        };
        let (_buf, bg) = self.make_bind_group(device, &uniform, src_view, src_view, src_view, src_view);
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("render.ui.effects.blit"),
            color_attachments: &[Some(RenderPassColorAttachment {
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
        pass.set_pipeline(&self.blit_pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn format_bpp(format: TextureFormat) -> u64 {
    match format {
        TextureFormat::Rgba16Float => 8,
        TextureFormat::Rgba32Float => 16,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_quality_governor_steps_down_and_recovers_with_hysteresis() {
        let mut gov = AdaptiveQualityGovernor::new(60);
        assert_eq!(gov.effective_tier(), EffectiveQualityTier::Full);

        // Two slow frames should not trigger yet
        gov.record_frame_ms(14.0);
        gov.record_frame_ms(14.0);
        assert_eq!(gov.effective_tier(), EffectiveQualityTier::Full);

        // Sustained over-budget drops Full -> Fast
        for _ in 0..8 {
            gov.record_frame_ms(18.0);
        }
        assert_ne!(gov.effective_tier(), EffectiveQualityTier::Full);

        // Active gesture temporarily caps Full -> Fast even on Auto
        gov.set_preference(EffectQuality::Auto);
        gov.set_gesture_active(true);
        assert_eq!(gov.effective_tier(), EffectiveQualityTier::Fast);
        gov.set_gesture_active(false);
        assert_eq!(gov.effective_tier(), EffectiveQualityTier::Full);

        // Manual Performance stays Minimal
        gov.set_preference(EffectQuality::Performance);
        assert_eq!(gov.effective_tier(), EffectiveQualityTier::Minimal);
    }
}
