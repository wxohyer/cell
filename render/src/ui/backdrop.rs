//! Phase 3 背景模糊与液态玻璃渲染管线（消费 `DualKawaseBlur` 生成的局部背景金字塔）。

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;
use wgpu::{
    BindGroup, BindGroupLayout, Buffer, RenderPipeline, Sampler, TextureFormat, TextureView,
};

use super::mesh_renderer::GpuVertex;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct BackdropUniform {
    pub crop_rect_px: [f32; 4],
    pub params: [f32; 4],
    pub uv_bounds: [f32; 4],
}

/// 独立于主 UI 的背景采样管线（仅在存在 `BackgroundBlur` / `Glass` 时懒创建）。
pub(super) struct BackdropRenderer {
    layout: BindGroupLayout,
    sampler: Sampler,
    pipeline: RenderPipeline,
    pipeline_depth: RenderPipeline,
    cached_slots: Vec<Option<([u64; 4], Buffer, BindGroup)>>,
}

impl BackdropRenderer {
    pub fn new(
        device: &wgpu::Device,
        screen_and_effects_layout: &BindGroupLayout,
        vertex_tables_layout: &BindGroupLayout,
        format: TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.backdrop.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ui_backdrop.wgsl").into()),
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
            label: Some("render.ui.backdrop.layout"),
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
            label: Some("render.ui.backdrop.pipeline_layout"),
            bind_group_layouts: &[
                Some(screen_and_effects_layout),
                Some(&layout),
                Some(vertex_tables_layout),
            ],
            immediate_size: 0,
        });
        let make_pipeline = |label: &'static str, depth_stencil: Option<wgpu::DepthStencilState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(GpuVertex::desc())],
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
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make_pipeline("render.ui.backdrop.pipeline", None);
        let pipeline_depth = make_pipeline(
            "render.ui.backdrop.pipeline.depth",
            Some(wgpu::DepthStencilState {
                format: crate::ui::surface::EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.backdrop.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            layout,
            sampler,
            pipeline,
            pipeline_depth,
            cached_slots: Vec::new(),
        }
    }

    pub fn pipeline(&self) -> &RenderPipeline {
        &self.pipeline
    }

    pub fn pipeline_depth(&self) -> &RenderPipeline {
        &self.pipeline_depth
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot_idx: usize,
        uniform: &BackdropUniform,
        tex_gens: [u64; 4],
        src: &TextureView,
        mip1: &TextureView,
        mip2: &TextureView,
        mip3: &TextureView,
    ) {
        if self.cached_slots.len() <= slot_idx {
            self.cached_slots.resize_with(slot_idx + 1, || None);
        }
        let needs_rebuild = self.cached_slots[slot_idx]
            .as_ref()
            .is_none_or(|(gens, _, _)| *gens != tex_gens);
        if needs_rebuild {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.backdrop.uniform"),
                contents: bytemuck::bytes_of(uniform),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.ui.backdrop.bindgroup"),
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
                        resource: wgpu::BindingResource::TextureView(mip1),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(mip2),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(mip3),
                    },
                ],
            });
            self.cached_slots[slot_idx] = Some((tex_gens, buf, bg));
        } else if let Some((_, buf, _)) = &self.cached_slots[slot_idx] {
            queue.write_buffer(buf, 0, bytemuck::bytes_of(uniform));
        }
    }

    pub fn cached_bind_group(&self, slot_idx: usize) -> Option<&BindGroup> {
        self.cached_slots
            .get(slot_idx)
            .and_then(|s| s.as_ref())
            .map(|(_, _, bg)| bg)
    }

    pub fn create_bind_group(
        &self,
        device: &wgpu::Device,
        uniform: &BackdropUniform,
        src: &TextureView,
        mip1: &TextureView,
        mip2: &TextureView,
        mip3: &TextureView,
    ) -> (Buffer, BindGroup) {
        let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.backdrop.uniform"),
            contents: bytemuck::bytes_of(uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.backdrop.bindgroup"),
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
                    resource: wgpu::BindingResource::TextureView(mip1),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(mip2),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(mip3),
                },
            ],
        });
        (buf, bg)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use eui::{
        BackdropEffect, BlurEffect, FontAtlas, InnerShadow, NoiseEffect, NoiseMode, Renderer,
        Shadow, StrokeStyle, SurfaceEffects, TextureEffect, TextureKind, UiTextureAtlas,
    };
    use math::{Color32, CornerRadii, Rect, Vec2};
    use wgpu::TextureFormat;

    use crate::{RenderContext, UiMeshRenderer};

    #[test]
    #[ignore = "requires a real GPU adapter"]
    fn all_7_effects_render_on_gpu_and_match_expectations() {
        pollster::block_on(async {
            const W: u32 = 1024;
            const H: u32 = 512;
            const LOGICAL: Vec2 = Vec2::new(W as f32, H as f32);

            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
            let ctx = RenderContext::new(instance, device, queue, None, None);

            let font = FontAtlas::default_shared();
            let images = Rc::new(RefCell::new(UiTextureAtlas::new(1, 1)));
            let mut renderer = UiMeshRenderer::new_with_format(&ctx, TextureFormat::Rgba8UnormSrgb);
            renderer.update_viewport_translated(&ctx, LOGICAL, Vec2::ZERO);

            let mesh = {
                let mut f = font.borrow_mut();
                let mut r = Renderer::new(&mut f, None);

                // High-contrast striped + orb background so blur, refraction & cutout are unmistakable.
                r.draw_rect(
                    Rect::from_min_max(Vec2::ZERO, LOGICAL),
                    Some(Color32::from_rgb(16, 22, 38)),
                    None,
                );
                for i in 0..26 {
                    let x = i as f32 * 40.0;
                    let col = if i % 2 == 0 {
                        Color32::from_rgba_unmultiplied(56, 189, 248, 95)
                    } else {
                        Color32::from_rgba_unmultiplied(244, 63, 94, 70)
                    };
                    r.draw_rect(
                        Rect::from_min_max(Vec2::new(x, 0.0), Vec2::new(x + 14.0, H as f32)),
                        Some(col),
                        None,
                    );
                }
                for (cx, cy, rad, col) in [
                    (220.0, 150.0, 95.0, Color32::from_rgb(99, 102, 241)),
                    (520.0, 190.0, 110.0, Color32::from_rgb(236, 72, 153)),
                    (820.0, 170.0, 95.0, Color32::from_rgb(34, 211, 238)),
                    (280.0, 380.0, 90.0, Color32::from_rgb(250, 204, 21)),
                    (660.0, 380.0, 105.0, Color32::from_rgb(16, 185, 129)),
                ] {
                    r.draw_rounded_rect(
                        Rect::from_min_max(
                            Vec2::new(cx - rad, cy - rad),
                            Vec2::new(cx + rad, cy + rad),
                        ),
                        rad,
                        Some(col),
                        None,
                    );
                }

                let card_rect = |col: usize, row: usize| -> Rect {
                    let x = 28.0 + col as f32 * 250.0;
                    let y = 32.0 + row as f32 * 238.0;
                    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + 224.0, y + 198.0))
                };
                let stroke = Some(StrokeStyle::new(
                    Color32::from_rgba_unmultiplied(255, 255, 255, 90),
                    1.2,
                ));

                // 1. DropShadow (cutout transparent card so behind stripes stay clean inside)
                r.draw_rounded_surface(
                    card_rect(0, 0),
                    CornerRadii::same(22.0),
                    Some(Color32::from_rgba_unmultiplied(15, 23, 42, 95)),
                    stroke,
                    Some(Shadow {
                        offset: Vec2::new(0.0, 14.0),
                        blur: 26.0,
                        spread: 0.0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 210),
                    }),
                    Some(SurfaceEffects::default().with_drop_shadow_show_behind(false)),
                );

                // 2. InnerShadow
                let mut eff_inner = SurfaceEffects::default();
                eff_inner.inner_shadow = Some(InnerShadow {
                    offset: Vec2::new(0.0, 8.0),
                    spread: 2.0,
                    blur: 22.0,
                    color: Color32::from_rgba_unmultiplied(255, 255, 255, 195),
                });
                r.draw_rounded_surface(
                    card_rect(1, 0),
                    CornerRadii::same(22.0),
                    Some(Color32::from_rgba_unmultiplied(30, 41, 59, 230)),
                    stroke,
                    None,
                    Some(eff_inner),
                );

                // 3. LayerBlur (Progressive!)
                let lb_rect = card_rect(2, 0);
                let fid = r.begin_filter_layer(
                    lb_rect,
                    BlurEffect::Progressive {
                        start: 0.0,
                        end: 20.0,
                        angle_deg: 180.0,
                    },
                );
                r.draw_rounded_surface(
                    lb_rect,
                    CornerRadii::same(22.0),
                    Some(Color32::from_rgba_unmultiplied(255, 255, 255, 210)),
                    stroke,
                    None,
                    None,
                );
                r.draw_rounded_rect(
                    Rect::from_min_max(
                        lb_rect.min + Vec2::new(34.0, 36.0),
                        lb_rect.min + Vec2::new(190.0, 74.0),
                    ),
                    8.0,
                    Some(Color32::from_rgb(15, 23, 42)),
                    None,
                );
                r.draw_rounded_rect(
                    Rect::from_min_max(
                        lb_rect.min + Vec2::new(34.0, 120.0),
                        lb_rect.min + Vec2::new(190.0, 162.0),
                    ),
                    8.0,
                    Some(Color32::from_rgb(239, 68, 68)),
                    None,
                );
                if let Some(id) = fid {
                    r.end_filter_layer(id);
                }

                // 4. BackgroundBlur (Uniform + saturation)
                let mut eff_bg = SurfaceEffects::default();
                eff_bg.backdrop = Some(BackdropEffect::BackgroundBlur {
                    blur: BlurEffect::Uniform { radius: 22.0 },
                    saturation: 1.5,
                });
                r.draw_rounded_surface(
                    card_rect(3, 0),
                    CornerRadii::same(22.0),
                    Some(Color32::from_rgba_unmultiplied(255, 255, 255, 36)),
                    stroke,
                    None,
                    Some(eff_bg),
                );

                // 5. Glass (refraction + dispersion + frost + Fresnel rim)
                let mut eff_glass = SurfaceEffects::default();
                eff_glass.backdrop = Some(BackdropEffect::Glass {
                    refraction: 0.85,
                    depth: 0.65,
                    dispersion: 0.8,
                    frost: 0.08,
                    angle_deg: 315.0,
                });
                r.draw_rounded_surface(
                    card_rect(0, 1),
                    CornerRadii::same(38.0),
                    Some(Color32::from_rgba_unmultiplied(255, 255, 255, 24)),
                    stroke,
                    None,
                    Some(eff_glass),
                );

                // 6. Noise (MultiColor)
                let mut eff_noise = SurfaceEffects::default();
                eff_noise.noise = Some(NoiseEffect {
                    mode: NoiseMode::MultiColor,
                    size: 2.0,
                    opacity: 0.55,
                });
                r.draw_rounded_surface(
                    card_rect(1, 1),
                    CornerRadii::same(22.0),
                    Some(Color32::from_rgba_unmultiplied(30, 41, 59, 235)),
                    stroke,
                    None,
                    Some(eff_noise),
                );

                // 7. Texture (Linen)
                let mut eff_tex = SurfaceEffects::default();
                eff_tex.texture = Some(TextureEffect {
                    kind: TextureKind::Linen,
                    opacity: 0.78,
                    scale: 1.0,
                    roughness: 0.7,
                });
                r.draw_rounded_surface(
                    card_rect(2, 1),
                    CornerRadii::same(22.0),
                    Some(Color32::from_rgba_unmultiplied(20, 30, 50, 235)),
                    stroke,
                    None,
                    Some(eff_tex),
                );

                // 8. Combined LayerBlur + Glass (regression check for active_filter + BackdropDraw!)
                let combo_rect = card_rect(3, 1);
                let fid2 = r.begin_filter_layer(combo_rect, BlurEffect::Uniform { radius: 8.0 });
                let mut eff_combo = SurfaceEffects::default();
                eff_combo.backdrop = Some(BackdropEffect::Glass {
                    refraction: 0.75,
                    depth: 0.55,
                    dispersion: 0.5,
                    frost: 0.15,
                    angle_deg: 315.0,
                });
                r.draw_rounded_surface(
                    combo_rect,
                    CornerRadii::same(24.0),
                    Some(Color32::from_rgba_unmultiplied(255, 255, 255, 36)),
                    stroke,
                    None,
                    Some(eff_combo),
                );
                if let Some(id) = fid2 {
                    r.end_filter_layer(id);
                }

                r.into_mesh()
            };

            let size = wgpu::Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            };
            let output = ctx.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("effects_test_output"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("effects_test_readback"),
                size: u64::from(W * H * 4),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });

            renderer
                .prepare_frame(&ctx, &font, &images, Some(&mesh))
                .expect("prepare_frame");
            let mut pins = ctx.device_resources().new_frame().unwrap();
            let effects_active = renderer
                .prepare_effects_frame(&ctx, &mut pins, (W, H))
                .expect("prepare_effects_frame");
            assert!(effects_active, "expected segmented effects to activate");

            let mut encoder = ctx
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            renderer.encode_to_view_with_work(
                &mut encoder,
                &output.create_view(&Default::default()),
                wgpu::Color::BLACK,
                None,
            );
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

            let (tx, rx) = std::sync::mpsc::channel();
            readback
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |res| tx.send(res).unwrap());
            let _ = ctx.device().poll(wgpu::PollType::wait_indefinitely());
            rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
            let data = readback.slice(..).get_mapped_range().unwrap().to_vec();
            readback.unmap();

            assert!(data.iter().any(|&b| b > 0), "rendered image must not be empty");
            if let Ok(path) = std::env::var("CELL_EFFECTS_SHOT_PATH") {
                let img = image::RgbaImage::from_raw(W, H, data).unwrap();
                img.save(&path).unwrap();
            }
        });
    }

    #[test]
    fn ui_backdrop_wgsl_parses_and_validates_with_naga() {
        let src = include_str!("../shaders/ui_backdrop.wgsl");
        let module = wgpu::naga::front::wgsl::parse_str(src)
            .expect("ui_backdrop.wgsl must parse cleanly");
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .expect("ui_backdrop.wgsl must validate under baseline WebGPU capabilities");
    }
}
