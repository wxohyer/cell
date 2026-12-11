//! 全屏 UI 后处理管线（类 Unity3D URP Post-Processing Stack / Ping-Pong RT 结构）。
//!
//! 架构分层：
//! - `FullscreenTarget` / `PingPongTargetPool`：按需分配的全屏双缓冲离屏 RT（类似 Unity `RTHandle`），
//!   无活跃后处理效果时零分配、零额外 RenderPass，主 UI 直接渲染到 swapchain。
//! - `UiPostProcessPass`：可插拔的全屏后处理 Pass 接口（类似 Unity `ScriptableRenderPass`），
//!   支持按顺序串联任意数量的全屏效果（如 Liquify、Bloom、Vignette、Blur 等）。
//! - `UiPostProcessStack`：后处理栈调度器，负责单 Pass 直出（`Scene -> A -> Final`）与
//!   多 Pass Ping-Pong 交替（`Scene -> A -> B -> ... -> Final`）。

pub mod liquify;

pub use liquify::{MAX_LIQUIFY_BRUSHES, UiLiquifyPass};

use cell_graphics::post_process::{UiPostProcessEffect, UiPostProcessStack as CpuPostProcessStack};
use math::Vec2;
use wgpu::{Texture, TextureFormat, TextureView};

use super::resources::UiResourceScope;
use crate::core::context::RenderContext;
use crate::core::resource_budget::{FramePins, ResourceBudgetError, ResourceClass, ResourceLease};

const MAX_POST_PROCESS_TEXTURE_DIM: u32 = 8192;
const MAX_POST_PROCESS_TARGET_BYTES: u64 = 64 * 1024 * 1024;

/// 传递给每个全屏后处理 Pass 的当前帧视口元信息。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiPostProcessFrameInfo {
    pub logical_size: Vec2,
    pub physical_size: (u32, u32),
    pub target_format: TextureFormat,
}

/// 单个全屏离屏颜色目标（对应 Unity URP `RTHandle`）。
pub struct FullscreenTarget {
    _texture: Texture,
    view: TextureView,
    size: (u32, u32),
    format: TextureFormat,
    bytes: u64,
    allocation: ResourceLease,
    generation: u64,
}

impl FullscreenTarget {
    pub fn view(&self) -> &TextureView {
        &self.view
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn format(&self) -> TextureFormat {
        self.format
    }

    /// 目标重建代号，供 Pass 缓存 `BindGroup` 避免每帧重新分配。
    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn allocate(
        device: &wgpu::Device,
        scope: &UiResourceScope,
        label: &'static str,
        size: (u32, u32),
        format: TextureFormat,
        bytes: u64,
        generation: u64,
    ) -> Result<Self, ResourceBudgetError> {
        let allocation = scope.allocate(ResourceClass::ViewTarget, bytes)?;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Self {
            _texture: texture,
            view,
            size,
            format,
            bytes,
            allocation,
            generation,
        })
    }
}

/// 按需分配的全屏双缓冲 RT 池（对应 Unity URP `m_TempTarget0` / `m_TempTarget1`）。
struct PingPongTargetPool {
    target_a: Option<FullscreenTarget>,
    target_b: Option<FullscreenTarget>,
    next_generation: u64,
}

impl Default for PingPongTargetPool {
    fn default() -> Self {
        Self {
            target_a: None,
            target_b: None,
            next_generation: 1,
        }
    }
}

impl PingPongTargetPool {
    /// 按活跃 Pass 数量确保离屏 RT 就绪：
    /// - 1 个活跃 Pass：仅分配 `target_a`（`Scene -> A -> Final`）
    /// - 2+ 个活跃 Pass：分配 `target_a` 与 `target_b`（`Scene -> A -> B -> ... -> Final`）
    fn ensure_targets(
        &mut self,
        device: &wgpu::Device,
        scope: &UiResourceScope,
        need_ping_pong: bool,
        size: (u32, u32),
        format: TextureFormat,
    ) -> Result<bool, ResourceBudgetError> {
        if size.0 == 0
            || size.1 == 0
            || size.0 > MAX_POST_PROCESS_TEXTURE_DIM
            || size.1 > MAX_POST_PROCESS_TEXTURE_DIM
        {
            return Ok(false);
        }
        let bpp = format_bytes_per_pixel(format);
        let bytes = u64::from(size.0)
            .saturating_mul(u64::from(size.1))
            .saturating_mul(bpp);
        if bytes == 0 || bytes > MAX_POST_PROCESS_TARGET_BYTES {
            return Ok(false);
        }

        let need_alloc_a = self
            .target_a
            .as_ref()
            .is_none_or(|t| t.size != size || t.format != format);
        if need_alloc_a {
            let generation = self.next_generation;
            self.next_generation = self.next_generation.wrapping_add(1).max(1);
            self.target_a = Some(FullscreenTarget::allocate(
                device,
                scope,
                "render.ui.post_process.target_a",
                size,
                format,
                bytes,
                generation,
            )?);
        }

        if need_ping_pong {
            let need_alloc_b = self
                .target_b
                .as_ref()
                .is_none_or(|t| t.size != size || t.format != format);
            if need_alloc_b {
                let generation = self.next_generation;
                self.next_generation = self.next_generation.wrapping_add(1).max(1);
                self.target_b = Some(FullscreenTarget::allocate(
                    device,
                    scope,
                    "render.ui.post_process.target_b",
                    size,
                    format,
                    bytes,
                    generation,
                )?);
            }
        }
        Ok(true)
    }

    fn pin_active(&self, pins: &mut FramePins, need_ping_pong: bool) -> Result<(), ResourceBudgetError> {
        if let Some(a) = &self.target_a {
            pins.retain_resource(&a.allocation)?;
        }
        if need_ping_pong
            && let Some(b) = &self.target_b
        {
            pins.retain_resource(&b.allocation)?;
        }
        Ok(())
    }

    fn release_all(&mut self) {
        self.target_a = None;
        self.target_b = None;
    }

    fn cached_bytes(&self) -> u64 {
        self.target_a.as_ref().map_or(0, |t| t.bytes)
            + self.target_b.as_ref().map_or(0, |t| t.bytes)
    }
}

/// 可插拔的全屏后处理 Pass 接口（对应 Unity URP `ScriptableRenderPass`）。
pub trait UiPostProcessPass {
    /// Pass 调试名称（用于 RenderPass Label 与诊断）。
    fn name(&self) -> &'static str;

    /// 当前帧该 Pass 是否处于激活状态。
    fn is_active(&self) -> bool;

    /// 在主 UI 编码之前准备管线、更新 Uniform 并绑定当前 Ping-Pong 源纹理。
    fn prepare(
        &mut self,
        ctx: &RenderContext,
        scope: &UiResourceScope,
        src_target: &FullscreenTarget,
        frame: UiPostProcessFrameInfo,
    ) -> Result<(), ResourceBudgetError>;

    /// 将本 Pass 持有的 GPU 资源租约钉入当前帧 `FramePins`。
    fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError>;

    /// 将全屏后处理 RenderPass 编码到 `encoder`，从已绑定的源纹理输出到 `dst_view`。
    fn encode(&self, encoder: &mut wgpu::CommandEncoder, dst_view: &TextureView);
}

/// 后处理管线诊断统计。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiPostProcessStats {
    pub active_pass_count: usize,
    pub cached_target_bytes: u64,
}

/// 全局全屏 UI 后处理栈（对应 Unity URP Post-Processing Volume + ScriptableRendererFeature 栈）。
pub struct UiPostProcessStack {
    enabled: bool,
    targets: PingPongTargetPool,
    liquify: UiLiquifyPass,
    custom_passes: Vec<Box<dyn UiPostProcessPass>>,
    active_for_frame: bool,
    active_pass_indices: Vec<ActivePassSlot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivePassSlot {
    Liquify,
    Custom(usize),
}

impl Default for UiPostProcessStack {
    fn default() -> Self {
        Self::new()
    }
}

impl UiPostProcessStack {
    pub fn new() -> Self {
        Self {
            enabled: true,
            targets: PingPongTargetPool::default(),
            liquify: UiLiquifyPass::new(),
            custom_passes: Vec::new(),
            active_for_frame: false,
            active_pass_indices: Vec::new(),
        }
    }

    /// 全局开关：禁用时释放离屏 RT 并直出。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.active_for_frame = false;
                self.active_pass_indices.clear();
                self.targets.release_all();
            }
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// 注册自定义全屏后处理 Pass（按注册顺序串联执行，类似 Unity `AddRenderPasses`）。
    pub fn register_pass(&mut self, pass: Box<dyn UiPostProcessPass>) {
        self.custom_passes.push(pass);
    }

    /// 从 `UiMesh::post_process` 同步本帧内置效果参数。
    pub fn sync_from_mesh(&mut self, stack: &CpuPostProcessStack) {
        let mut liquify_effect = None;
        let mut bulges = &[][..];
        for effect in &stack.effects {
            match effect {
                UiPostProcessEffect::Liquify(effect) if !effect.is_empty() => {
                    liquify_effect = Some(effect);
                }
                UiPostProcessEffect::LiquifyBulge(brushes) if !brushes.is_empty() => {
                    bulges = brushes.as_slice();
                }
                _ => {}
            }
        }
        self.liquify.set_effect(liquify_effect);
        self.liquify.set_bulges(bulges);
    }

    /// 清空内置效果（例如空网格帧）。
    pub fn clear_mesh_effects(&mut self) {
        self.liquify.set_effect(None);
    }

    /// 是否存在任何活跃的后处理 Pass。
    pub fn has_active_passes(&self) -> bool {
        if !self.enabled {
            return false;
        }
        self.liquify.is_active() || self.custom_passes.iter().any(|p| p.is_active())
    }

    /// 本帧是否已准备好走全屏后处理链。
    pub fn is_active_for_frame(&self) -> bool {
        self.active_for_frame && !self.active_pass_indices.is_empty()
    }

    /// 返回主 UI 应渲染到的全屏离屏颜色视图（未激活时返回 `None`，走零开销直出）。
    pub fn scene_target_view(&self) -> Option<&TextureView> {
        if !self.is_active_for_frame() {
            return None;
        }
        self.targets.target_a.as_ref().map(FullscreenTarget::view)
    }

    /// 准备本帧的全屏离屏 RT、各活跃 Pass 管线与 Uniform，并完成 `FramePins` 钉住。
    ///
    /// 无活跃 Pass 时立即返回 `Ok(false)`，零分配、零 GPU 开销。
    pub fn prepare(
        &mut self,
        ctx: &RenderContext,
        scope: &UiResourceScope,
        pins: &mut FramePins,
        frame: UiPostProcessFrameInfo,
    ) -> Result<bool, ResourceBudgetError> {
        self.active_for_frame = false;
        self.active_pass_indices.clear();

        if !self.enabled {
            return Ok(false);
        }

        if self.liquify.is_active() {
            self.active_pass_indices.push(ActivePassSlot::Liquify);
        }
        for (idx, pass) in self.custom_passes.iter().enumerate() {
            if pass.is_active() {
                self.active_pass_indices.push(ActivePassSlot::Custom(idx));
            }
        }

        if self.active_pass_indices.is_empty() {
            return Ok(false);
        }

        let need_ping_pong = self.active_pass_indices.len() >= 2;
        let ready = self.targets.ensure_targets(
            ctx.device(),
            scope,
            need_ping_pong,
            frame.physical_size,
            frame.target_format,
        )?;
        if !ready {
            self.active_pass_indices.clear();
            return Ok(false);
        }

        // 按 Ping-Pong 顺序（偶数索引读 target_a，奇数索引读 target_b）预准备每个活跃 Pass
        for (step, &slot) in self.active_pass_indices.iter().enumerate() {
            let src_target = if step % 2 == 0 {
                self.targets
                    .target_a
                    .as_ref()
                    .expect("post_process target_a must exist")
            } else {
                self.targets
                    .target_b
                    .as_ref()
                    .expect("post_process target_b must exist for multi-pass chain")
            };
            match slot {
                ActivePassSlot::Liquify => {
                    self.liquify.prepare(ctx, scope, src_target, frame)?;
                }
                ActivePassSlot::Custom(idx) => {
                    self.custom_passes[idx].prepare(ctx, scope, src_target, frame)?;
                }
            }
        }

        self.active_for_frame = true;
        self.pin_frame(pins)?;
        Ok(true)
    }

    /// 钉住当前帧激活的全屏 RT 与 Pass 资源。
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        if !self.is_active_for_frame() {
            return Ok(());
        }
        let need_ping_pong = self.active_pass_indices.len() >= 2;
        self.targets.pin_active(pins, need_ping_pong)?;
        for &slot in &self.active_pass_indices {
            match slot {
                ActivePassSlot::Liquify => self.liquify.pin_frame(pins)?,
                ActivePassSlot::Custom(idx) => self.custom_passes[idx].pin_frame(pins)?,
            }
        }
        Ok(())
    }

    /// 按顺序编码所有活跃全屏后处理 Pass（单 Pass 直出，多 Pass Ping-Pong 交替），最终写入 `final_view`。
    pub fn encode_chain(&self, encoder: &mut wgpu::CommandEncoder, final_view: &TextureView) {
        if !self.is_active_for_frame() {
            return;
        }
        let last_step = self.active_pass_indices.len() - 1;
        for (step, &slot) in self.active_pass_indices.iter().enumerate() {
            let dst_view = if step == last_step {
                final_view
            } else if step % 2 == 0 {
                self.targets
                    .target_b
                    .as_ref()
                    .expect("post_process target_b must exist")
                    .view()
            } else {
                self.targets
                    .target_a
                    .as_ref()
                    .expect("post_process target_a must exist")
                    .view()
            };
            match slot {
                ActivePassSlot::Liquify => self.liquify.encode(encoder, dst_view),
                ActivePassSlot::Custom(idx) => self.custom_passes[idx].encode(encoder, dst_view),
            }
        }
    }

    pub fn stats(&self) -> UiPostProcessStats {
        UiPostProcessStats {
            active_pass_count: self.active_pass_indices.len(),
            cached_target_bytes: self.targets.cached_bytes(),
        }
    }
}

fn format_bytes_per_pixel(format: TextureFormat) -> u64 {
    match format {
        TextureFormat::Rgba16Float => 8,
        _ => 4,
    }
}
