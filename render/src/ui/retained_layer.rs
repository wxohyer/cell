//! Whole-window retained UI layer compositor for zero-update UI compositing during 3D rendering.
//!
//! When a 3D scene or pathtracer drives continuous redraws while the UI mesh and atlases are
//! unchanged, static UI segments (pre-viewport chrome and post-viewport overlays) are baked once
//! into offscreen textures matching the swapchain format and blitted in 1 fullscreen triangle each,
//! while live `ExternalImage` viewports still draw directly at full resolution in exact painter order.

use std::{
    ops::Range,
    sync::{Arc, Weak},
};

use cell_graphics::paint_image::ExternalImageId;
use eui::TextureVersion;
use math::Vec2;
use wgpu::{
    BindGroup, BindGroupLayout, Color, RenderPipeline, Sampler, Texture, TextureFormat, TextureView,
};

use super::{
    external_image::ExternalImageTarget, resources::UiResourceScope, target_pool::UiTargetPool,
};
use crate::core::resource_budget::{FramePins, ResourceBudgetError, ResourceClass, ResourceLease};

pub(super) const MAX_RETAINED_SEGMENTS: usize = 4;
const MAX_RETAINED_TEXTURE_DIM: u32 = 8192;
const MAX_RETAINED_BYTES_PER_SEGMENT: u64 = 64 * 1024 * 1024;

const BLIT_SHADER: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blit(@builtin(vertex_index) idx: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var uv = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(2.0, 1.0),
        vec2<f32>(0.0, -1.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(pos[idx], 0.0, 1.0);
    out.uv = uv[idx];
    return out;
}

@group(0) @binding(0) var layer_tex: texture_2d<f32>;
@group(0) @binding(1) var layer_sampler: sampler;

@fragment
fn fs_blit(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(layer_tex, layer_sampler, in.uv);
}
"#;

/// Draw commands encoded for one normal window pass, not logical mesh ranges.
/// Excludes separately counted UI surface producers, grid and post-processing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UiWindowWork {
    /// Static UI draws, either direct or into retained layer targets.
    pub repaints: usize,
    /// Fullscreen retained segment blits.
    pub composites: usize,
    /// Live external draws in original painter order.
    pub live_draws: usize,
}

/// A live viewport has no UI-owned target; its pixels/binding may change at any
/// time. A UI surface is different: its sampled pixels are baked into a layer.
/// A weak reference prevents allocator-address reuse without keeping GPU data alive.
pub(super) type SurfaceBinding = (ExternalImageId, Option<Weak<ExternalImageTarget>>);

/// Diagnostics for the whole-window retained UI layer compositor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetainedUiStats {
    pub bakes: u64,
    pub composite_hits: u64,
    pub direct_frames: u64,
    pub skipped_ui_indices: u64,
    pub active_segments: usize,
    pub cached_bytes: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct RetainedUiKey {
    pub static_content_hash: u64,
    pub physical_size: (u32, u32),
    pub logical_size_bits: [u32; 2],
    pub translation_bits: [u32; 2],
    pub clear_color_bits: [u64; 4],
    pub format: TextureFormat,
    pub font_version: Option<TextureVersion>,
    pub image_version: Option<TextureVersion>,
}

impl RetainedUiKey {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        static_content_hash: u64,
        physical_size: (u32, u32),
        logical_size: Vec2,
        translation: Vec2,
        clear_color: Color,
        format: TextureFormat,
        font_version: Option<TextureVersion>,
        image_version: Option<TextureVersion>,
    ) -> Self {
        Self {
            static_content_hash,
            physical_size,
            logical_size_bits: [logical_size.x.to_bits(), logical_size.y.to_bits()],
            translation_bits: [translation.x.to_bits(), translation.y.to_bits()],
            clear_color_bits: [
                clear_color.r.to_bits(),
                clear_color.g.to_bits(),
                clear_color.b.to_bits(),
                clear_color.a.to_bits(),
            ],
            format,
            font_version,
            image_version,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RetainedCompositeStep {
    BlitSegment {
        segment_index: usize,
        opaque_replace: bool,
    },
    LiveDrawRange {
        start: usize,
        end: usize,
    },
}

pub(super) struct RetainedSegmentPlan {
    pub draw_indices: Range<usize>,
    pub opaque_clear: bool,
    pub index_count: u64,
}

pub(super) struct RetainedSegmentTarget {
    _texture: Texture,
    pub view: TextureView,
    pub bind_group: BindGroup,
    pub size: (u32, u32),
    pub format: TextureFormat,
    pub bytes: u64,
    pub allocation: ResourceLease,
}

pub(super) struct RetainedUiLayer {
    enabled: bool,
    pipeline_replace: RenderPipeline,
    pipeline_premultiplied: RenderPipeline,
    bind_group_layout: BindGroupLayout,
    sampler: Sampler,
    last_seen_key: Option<RetainedUiKey>,
    ready_key: Option<RetainedUiKey>,
    staged_key: Option<RetainedUiKey>,
    active_frame: bool,
    steps: Vec<RetainedCompositeStep>,
    segments: Vec<RetainedSegmentTarget>,
    static_index_count: u64,
    surface_bindings: Vec<SurfaceBinding>,
    pub(super) baked_draws: usize,
    stats: RetainedUiStats,
}

impl RetainedUiLayer {
    pub(super) fn new(device: &wgpu::Device, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.retained_layer.shader"),
            source: wgpu::ShaderSource::Wgsl(BLIT_SHADER.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.retained_layer.layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.retained_layer.pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let make_pipeline = |label: &str, blend: wgpu::BlendState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_blit"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_blit"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(blend),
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
        let pipeline_replace = make_pipeline(
            "render.ui.retained_layer.replace",
            wgpu::BlendState::REPLACE,
        );
        let pipeline_premultiplied = make_pipeline(
            "render.ui.retained_layer.premultiplied",
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.retained_layer.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        Self {
            enabled: true,
            pipeline_replace,
            pipeline_premultiplied,
            bind_group_layout,
            sampler,
            last_seen_key: None,
            ready_key: None,
            staged_key: None,
            active_frame: false,
            steps: Vec::new(),
            segments: Vec::new(),
            static_index_count: 0,
            surface_bindings: Vec::new(),
            baked_draws: 0,
            stats: RetainedUiStats::default(),
        }
    }

    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.invalidate_and_release();
            }
        }
    }

    pub(super) fn stats(&self) -> RetainedUiStats {
        let cached_bytes = self.segments.iter().map(|s| s.bytes).sum();
        RetainedUiStats {
            active_segments: if self.ready_key.is_some() || self.staged_key.is_some() {
                self.segments.len()
            } else {
                0
            },
            cached_bytes,
            ..self.stats
        }
    }

    pub(super) fn invalidate_and_release(&mut self) {
        self.last_seen_key = None;
        self.ready_key = None;
        self.staged_key = None;
        self.active_frame = false;
        self.steps.clear();
        self.segments.clear();
        self.surface_bindings.clear();
        self.baked_draws = 0;
        self.static_index_count = 0;
    }

    pub(super) fn clear_frame_activation(&mut self) {
        self.active_frame = false;
    }

    pub(super) fn is_active_for_frame(&self) -> bool {
        self.active_frame
    }

    pub(super) fn steps(&self) -> &[RetainedCompositeStep] {
        &self.steps
    }

    pub(super) fn segment_target(&self, index: usize) -> Option<&RetainedSegmentTarget> {
        self.segments.get(index)
    }

    pub(super) fn pipeline_replace(&self) -> &RenderPipeline {
        &self.pipeline_replace
    }

    pub(super) fn pipeline_premultiplied(&self) -> &RenderPipeline {
        &self.pipeline_premultiplied
    }

    pub(super) fn pin_active_segments(
        &self,
        pins: &mut FramePins,
    ) -> Result<(), ResourceBudgetError> {
        if !self.active_frame {
            return Ok(());
        }
        for segment in &self.segments {
            pins.retain_resource(&segment.allocation)?;
        }
        Ok(())
    }

    /// A warm camera-only frame neither allocates a painter plan nor walks static
    /// ranges. Validate only bindings whose ownership or baked pixels can change
    /// without a mesh revision. Keep the same pin/admission rules as a cold frame.
    pub(super) fn try_reuse(
        &mut self,
        pins: &mut FramePins,
        key: &RetainedUiKey,
        targets: &UiTargetPool,
    ) -> Result<bool, ResourceBudgetError> {
        self.active_frame = false;
        self.staged_key = None;
        self.baked_draws = 0;
        let unchanged = self.last_seen_key.as_ref() == Some(key)
            && self.surface_bindings.iter().all(|(id, previous)| {
                previous.as_ref().map(Weak::as_ptr) == targets.get(*id).map(Arc::as_ptr)
            });
        if !unchanged {
            self.last_seen_key = None;
            self.ready_key = None;
            return Ok(false);
        }
        if self.ready_key.as_ref() != Some(key) {
            return Ok(false);
        }
        for segment in &self.segments {
            pins.retain_resource(&segment.allocation)?;
        }
        self.active_frame = true;
        self.stats.composite_hits = self.stats.composite_hits.saturating_add(1);
        self.stats.skipped_ui_indices = self
            .stats
            .skipped_ui_indices
            .saturating_add(self.static_index_count);
        Ok(true)
    }

    /// Cold path after try_reuse: draw directly (frame 0) or bake once (frame 1).
    ///
    /// Returns `Some(segment_plans)` if the caller should bake the static segments into
    /// `self.segments` before the swapchain pass; otherwise fall back to direct draw.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn begin_prepare(
        &mut self,
        device: &wgpu::Device,
        scope: &UiResourceScope,
        pins: &mut FramePins,
        key: RetainedUiKey,
        surface_bindings: &[SurfaceBinding],
        segment_plans: &[RetainedSegmentPlan],
        steps: &[RetainedCompositeStep],
    ) -> Result<bool, ResourceBudgetError> {
        self.active_frame = false;
        self.staged_key = None;

        if !self.enabled
            || segment_plans.is_empty()
            || segment_plans.len() > MAX_RETAINED_SEGMENTS
            || key.physical_size.0 == 0
            || key.physical_size.1 == 0
            || key.physical_size.0 > MAX_RETAINED_TEXTURE_DIM
            || key.physical_size.1 > MAX_RETAINED_TEXTURE_DIM
        {
            self.ready_key = None;
            self.last_seen_key = None;
            self.stats.direct_frames = self.stats.direct_frames.saturating_add(1);
            return Ok(false);
        }

        let static_indices: u64 = segment_plans.iter().map(|s| s.index_count).sum();
        if static_indices == 0 {
            self.ready_key = None;
            self.last_seen_key = Some(key);
            self.stats.direct_frames = self.stats.direct_frames.saturating_add(1);
            return Ok(false);
        }

        self.surface_bindings.clear();
        self.surface_bindings.extend_from_slice(surface_bindings);
        // 1-frame settle rule: on the first frame after UI changes (e.g., resizing/dragging),
        // draw directly to the swapchain without spending an extra offscreen bake pass.
        if self.last_seen_key.as_ref() != Some(&key) {
            self.last_seen_key = Some(key);
            self.ready_key = None;
            self.stats.direct_frames = self.stats.direct_frames.saturating_add(1);
            return Ok(false);
        }

        // Frame 1 with identical UI state (e.g., 3D scene / pathtracer driving continuous redraws):
        // allocate/reuse offscreen segment textures and request a one-time bake.
        let bpp = format_bytes_per_pixel(key.format);
        let segment_bytes = u64::from(key.physical_size.0)
            .saturating_mul(u64::from(key.physical_size.1))
            .saturating_mul(bpp);
        if segment_bytes == 0 || segment_bytes > MAX_RETAINED_BYTES_PER_SEGMENT {
            self.ready_key = None;
            self.stats.direct_frames = self.stats.direct_frames.saturating_add(1);
            return Ok(false);
        }

        self.ensure_segment_targets(
            device,
            scope,
            segment_plans.len(),
            key.physical_size,
            key.format,
            segment_bytes,
        )?;
        for segment in &self.segments {
            pins.retain_resource(&segment.allocation)?;
        }
        self.staged_key = Some(key);
        self.steps.clear();
        self.steps.extend_from_slice(steps);
        self.static_index_count = static_indices;
        self.active_frame = true;
        self.stats.bakes = self.stats.bakes.saturating_add(1);
        Ok(true)
    }

    pub(super) fn finish_frame(&mut self, submitted: bool) {
        self.active_frame = false;
        if let Some(key) = self.staged_key.take() {
            if submitted {
                self.ready_key = Some(key);
            } else {
                self.ready_key = None;
            }
        }
    }

    fn ensure_segment_targets(
        &mut self,
        device: &wgpu::Device,
        scope: &UiResourceScope,
        count: usize,
        size: (u32, u32),
        format: TextureFormat,
        bytes: u64,
    ) -> Result<(), ResourceBudgetError> {
        let reusable = self.segments.len() == count
            && self
                .segments
                .iter()
                .all(|seg| seg.size == size && seg.format == format);
        if reusable {
            return Ok(());
        }
        let mut next = Vec::with_capacity(count);
        for _ in 0..count {
            let allocation = scope.allocate(ResourceClass::ViewTarget, bytes)?;
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.ui.retained_layer.target"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.ui.retained_layer.bind_group"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            next.push(RetainedSegmentTarget {
                _texture: texture,
                view,
                bind_group,
                size,
                format,
                bytes,
                allocation,
            });
        }
        self.segments = next;
        Ok(())
    }
}

fn format_bytes_per_pixel(format: TextureFormat) -> u64 {
    match format {
        TextureFormat::Rgba16Float => 8,
        _ => 4,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

    use cell_graphics::paint_image::{ExternalImageId, PaintImage};
    use eui::{FontAtlas, Renderer, UiTextureAtlas};
    use math::{Color32, Rect, Vec2};
    use wgpu::{Color, TextureFormat};

    use crate::{core::context::RenderContext, ui::mesh_renderer::UiMeshRenderer};

    const W: u32 = 128;
    const H: u32 = 64;
    const LOGICAL: Vec2 = Vec2::new(64.0, 32.0);

    fn wait(ctx: &RenderContext<'_>) {
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })
            .unwrap();
    }

    fn upload_solid_viewport(
        ctx: &RenderContext<'_>,
        target: &crate::ui::external_image::ExternalImageTarget,
        rgba: [u8; 4],
    ) {
        let (w, h) = target.size();
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            pixels.extend_from_slice(&rgba);
        }
        ctx.queue().write_texture(
            target.texture().as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }

    fn render_and_readback(
        ctx: &RenderContext<'_>,
        renderer: &mut UiMeshRenderer,
        use_retained: bool,
        clear: Color,
    ) -> (Vec<u8>, super::UiWindowWork) {
        let size = wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        };
        let output = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("retained_ui_test_output"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: renderer.surface_format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("retained_ui_test_readback"),
            size: u64::from(W * H * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut pins = ctx.device_resources().new_frame().unwrap();
        if use_retained {
            renderer
                .prepare_retained_layer(ctx, &mut encoder, &mut pins, (W, H), clear)
                .unwrap();
        }
        let work = renderer
            .encode_to_view_with_work(
                &mut encoder,
                &output.create_view(&Default::default()),
                clear,
                None,
            )
            .expect("normal UI pass");
        encoder.copy_texture_to_buffer(
            output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(W * 4),
                    rows_per_image: Some(H),
                },
            },
            size,
        );
        renderer.pin_frame(&mut pins).unwrap();
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        if use_retained {
            renderer.finish_retained_layer_frame(true);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |res| tx.send(res).unwrap());
        wait(ctx);
        rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        let data = readback.slice(..).get_mapped_range().unwrap().to_vec();
        readback.unmap();
        (data, work)
    }

    #[test]
    #[ignore = "requires a real GPU adapter"]
    fn retained_ui_layer_composites_live_3d_viewport_with_zero_ui_rerasterization() {
        pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
            let ctx = RenderContext::new(instance, device, queue, None, None);

            for format in [TextureFormat::Bgra8UnormSrgb, TextureFormat::Bgra8Unorm] {
                let font = FontAtlas::default_shared();
                font.borrow_mut().set_scale_factor(2.0);
                let images = Rc::new(RefCell::new(UiTextureAtlas::new(1, 1)));
                let mut renderer = UiMeshRenderer::new_with_format(&ctx, format);
                renderer.update_viewport_translated(&ctx, LOGICAL, Vec2::ZERO);

                let viewport_id = ExternalImageId::new();
                let viewport_tex = renderer
                    .external_images_mut()
                    .create_target(viewport_id, 64, 40, TextureFormat::Rgba8UnormSrgb)
                    .unwrap();

                // Build an editor-like UI: pre-viewport chrome, live 3D viewport quad,
                // and a translucent overlay panel + text on top of the viewport.
                let mesh = {
                    let mut f = font.borrow_mut();
                    let mut paint = Renderer::new(&mut f, None);
                    paint.draw_rect(
                        Rect::from_min_max(Vec2::ZERO, Vec2::new(16.0, 32.0)),
                        Some(Color32::from_rgb(38, 42, 52)),
                        None,
                    );
                    paint.draw_text(Vec2::new(2.0, 6.0), "UI", Color32::white(), 8.0, None);
                    paint.draw_external_image(
                        viewport_id,
                        Rect::from_min_max(Vec2::new(16.0, 4.0), Vec2::new(56.0, 28.0)),
                        Color32::white(),
                    );
                    paint.draw_rounded_rect(
                        Rect::from_min_max(Vec2::new(28.0, 10.0), Vec2::new(52.0, 24.0)),
                        2.5,
                        Some(Color32::from_rgba_unmultiplied(20, 30, 50, 160)),
                        None,
                    );
                    paint.draw_text(Vec2::new(30.0, 13.0), "HUD", Color32::white(), 7.0, None);
                    paint.into_mesh()
                };
                renderer
                    .prepare_frame(&ctx, &font, &images, Some(&mesh))
                    .unwrap();

                let clear = Color {
                    r: 0.08,
                    g: 0.09,
                    b: 0.11,
                    a: 1.0,
                };
                upload_solid_viewport(&ctx, &viewport_tex, [220, 60, 40, 255]);

                // Reference direct paint for red 3D viewport.
                let (direct_red, direct_work) =
                    render_and_readback(&ctx, &mut renderer, false, clear);

                // Frame 0: settles directly without baking yet.
                let (frame0, work0) = render_and_readback(&ctx, &mut renderer, true, clear);
                assert_eq!(frame0, direct_red);
                assert_eq!(work0, direct_work);
                assert_eq!(work0.live_draws, 1);
                assert_eq!(work0.composites, 0);
                assert!(work0.repaints > 0);
                assert_eq!(renderer.retained_layer_stats().direct_frames, 1);
                assert_eq!(renderer.retained_layer_stats().bakes, 0);

                // Frame 1: UI unchanged -> bakes 2 static segments (pre-viewport & post-viewport) once.
                let (frame1, work1) = render_and_readback(&ctx, &mut renderer, true, clear);
                assert_eq!(renderer.retained_layer_stats().bakes, 1);
                assert_eq!(renderer.retained_layer_stats().active_segments, 2);
                assert_eq!(work1.composites, 2);
                assert_eq!(work1.repaints, direct_work.repaints);
                assert_eq!(work1.live_draws, 1);
                let diff1 = frame1
                    .iter()
                    .zip(&direct_red)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap_or(0);
                assert!(diff1 <= 1, "{format:?} bake diff={diff1}");

                // Frame 2: 3D viewport pixels update to bright green while UI stays untouched!
                // Zero UI re-bake; pure retained blit + live viewport draw!
                upload_solid_viewport(&ctx, &viewport_tex, [40, 220, 90, 255]);
                // A caller may conservatively resubmit an equivalent projection.
                renderer
                    .prepare_frame(&ctx, &font, &images, Some(&mesh))
                    .unwrap();
                let (frame2, work2) = render_and_readback(&ctx, &mut renderer, true, clear);
                assert_eq!(
                    work2,
                    super::UiWindowWork {
                        repaints: 0,
                        composites: 2,
                        live_draws: 1,
                    }
                );
                let stats = renderer.retained_layer_stats();
                assert_eq!(stats.bakes, 1);
                assert_eq!(stats.composite_hits, 1);
                assert!(stats.skipped_ui_indices > 0);
                assert_ne!(frame2, frame1);

                // Verify pixels match a fresh direct paint of the updated green 3D viewport.
                let (direct_green, _) = render_and_readback(&ctx, &mut renderer, false, clear);
                let diff2 = frame2
                    .iter()
                    .zip(&direct_green)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap_or(0);
                // Intermediate 8-bit premultiplied quantization over translucent HUD + AA glyphs
                // stays within 1 LSB on sRGB targets and 2 LSB on Unorm display-space targets.
                let tolerance = if format.is_srgb() { 1 } else { 2 };
                assert!(
                    diff2 <= tolerance,
                    "{format:?} composite hit diff={diff2} > {tolerance}"
                );

                // A different external ID leaves compiled vertices and indices
                // identical but must invalidate the cached painter plan.
                let mut rebound = mesh.clone();
                let next_id = ExternalImageId::new();
                let next = renderer
                    .external_images_mut()
                    .create_target(next_id, 64, 40, TextureFormat::Rgba8UnormSrgb)
                    .unwrap();
                upload_solid_viewport(&ctx, &next, [30, 40, 240, 255]);
                rebound.paint_images[0] = PaintImage::External(next_id);
                renderer
                    .prepare_frame(&ctx, &font, &images, Some(&rebound))
                    .unwrap();
                let (blue, rebound_work) = render_and_readback(&ctx, &mut renderer, true, clear);
                assert_ne!(blue, direct_green);
                assert_eq!(rebound_work, direct_work);

                // Abandoned submission safety: a bake whose encoder is dropped (submitted=false)
                // must NOT be treated as ready on the next frame.
                let updated_mesh = {
                    let mut f = font.borrow_mut();
                    let mut paint = Renderer::new(&mut f, None);
                    paint.draw_rect(
                        Rect::from_min_max(Vec2::ZERO, Vec2::new(64.0, 32.0)),
                        Some(Color32::from_rgb(15, 25, 45)),
                        None,
                    );
                    paint.into_mesh()
                };
                renderer
                    .prepare_frame(&ctx, &font, &images, Some(&updated_mesh))
                    .unwrap();
                // Frame 0 after mesh change: direct.
                let _ = render_and_readback(&ctx, &mut renderer, true, clear);
                // Frame 1: bake, then mark abandoned (submitted = false).
                {
                    let mut enc = ctx
                        .device()
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                    let mut pins = ctx.device_resources().new_frame().unwrap();
                    assert!(
                        renderer
                            .prepare_retained_layer(&ctx, &mut enc, &mut pins, (W, H), clear)
                            .unwrap()
                    );
                    drop((enc, pins));
                    renderer.finish_retained_layer_frame(false);
                }
                let bakes_after_abandon = renderer.retained_layer_stats().bakes;
                let hits_before_retry = renderer.retained_layer_stats().composite_hits;
                // Next frame must re-bake rather than hitting the abandoned cache.
                let _ = render_and_readback(&ctx, &mut renderer, true, clear);
                assert_eq!(
                    renderer.retained_layer_stats().bakes,
                    bakes_after_abandon + 1
                );
                assert_eq!(
                    renderer.retained_layer_stats().composite_hits,
                    hits_before_retry
                );
            }
        });
    }
}
