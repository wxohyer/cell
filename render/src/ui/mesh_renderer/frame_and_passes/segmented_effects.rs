//! 分段特效（BackdropBlur / GlassRefraction / FilterLayer / BorderBeam）多 Pass 编码。

use super::*;

impl UiMeshRenderer {
    pub(super) fn encode_segmented_effects_to_target(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        blur: &DualKawaseBlur,
        main_rt: &EffectTexture,
        final_view: &TextureView,
        clear_color: Color,
    ) -> UiWindowWork {
        let mut work = UiWindowWork::default();
        let (Some(vertex), Some(index)) = (&self.vertex_buffer, &self.index_buffer) else {
            return work;
        };
        let device = self.scope.domain.device();
        let phys_w = main_rt.size.0.max(1);
        let phys_h = main_rt.size.1.max(1);
        let sx = phys_w as f32 / self.logical_size.x.max(1.0);
        let sy = phys_h as f32 / self.logical_size.y.max(1.0);
        let dpr = sx.max(sy).max(1.0);
        let encoded_clear = self.surface_encoded_clear_color(clear_color);
        let mut cleared = false;
        let mut active_backdrop_slot: Option<usize> = None;
        let mut active_backdrop_fallback: Option<(BackdropUniform, BindGroup)> = None;
        let mut active_filter: Option<(usize, u32)> = None;
        let mut pyramid_slot = 0usize;
        let mut composite_slot = 0usize;
        let mut next_backdrop_slot = 0usize;

        let draw_ordinary_slice =
            |pass: &mut wgpu::RenderPass<'_>, start: u32, end: u32, use_depth: bool| {
                let main_pipe = if use_depth {
                    &self.pipeline_main_depth
                } else {
                    &self.pipeline_main
                };
                let ext_pipe = if use_depth {
                    &self.pipeline_external_srgb_depth
                } else {
                    &self.pipeline_external_srgb
                };
                pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                pass.set_bind_group(1, &self.glyph_bind_group, &[]);
                pass.set_bind_group(3, &self.vertex_tables_bind_group, &[]);
                pass.set_vertex_buffer(0, vertex.slice(..));
                pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
                for (range, image) in self.draw_ranges.iter().zip(&self.draw_images) {
                    let lo = range.start.max(start);
                    let hi = range.end.min(end);
                    if hi <= lo {
                        continue;
                    }
                    let binding = match image {
                        DrawImage::Atlas => &self.image_bind_group,
                        DrawImage::Prepared(img) => &img.bind_group,
                        DrawImage::External(id) => match self.resolve_image_bind_group(*id) {
                            Some(bg) => bg,
                            None => continue,
                        },
                    };
                    let encoded = matches!(image, DrawImage::External(id)
                        if self.resolve_image_target(*id).is_some_and(|t|
                            t.encoding() != ExternalImageEncoding::LinearPremultiplied));
                    pass.set_pipeline(if encoded { ext_pipe } else { main_pipe });
                    pass.set_bind_group(2, binding, &[]);
                    pass.draw_indexed(lo..hi, 0, 0..1);
                }
            };

        let mut seg_cursor = 0usize;
        let mut step_idx = 0usize;
        while step_idx < self.effect_steps.len() {
            match self.effect_steps[step_idx] {
                mesh_compile::CompiledEffectStep::BeginFilter { layer_index } => {
                    if active_filter.is_none()
                        && layer_index < self.filter_layers.len()
                        && let Some(filter_src) = &blur.filter_src
                    {
                        let _pass = encoder.begin_render_pass(&RenderPassDescriptor {
                            label: Some("render.ui.filter_layer.clear"),
                            color_attachments: &[Some(RenderPassColorAttachment {
                                view: &filter_src.view,
                                resolve_target: None,
                                depth_slice: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(Color::TRANSPARENT),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                        active_filter = Some((layer_index, 1));
                    } else if let Some((_, depth)) = active_filter.as_mut() {
                        *depth += 1;
                    }
                    step_idx += 1;
                }
                mesh_compile::CompiledEffectStep::EndFilter { layer_index } => {
                    let close = if let Some((_, depth)) = active_filter.as_mut() {
                        *depth = depth.saturating_sub(1);
                        *depth == 0
                    } else {
                        false
                    };
                    if close {
                        active_filter = None;
                        if let (Some(layer), Some(filter_src)) =
                            (self.filter_layers.get(layer_index), &blur.filter_src)
                        {
                            let max_r = layer.blur.max_radius();
                            let blur_scale = (max_r * 0.09).clamp(0.55, 3.4);
                            blur.encode_pyramid_cached(
                                device,
                                encoder,
                                pyramid_slot,
                                &filter_src.view,
                                filter_src.size,
                                [1.0, 1.0],
                                blur_scale,
                            );
                            pyramid_slot += 1;
                            let (mode, start_r, end_r, angle_rad) = match layer.blur {
                                cell_graphics::UiFilterBlur::Uniform { radius } => {
                                    (0.0, radius, radius, 0.0)
                                }
                                cell_graphics::UiFilterBlur::Progressive {
                                    start,
                                    end,
                                    angle_deg,
                                } => (1.0, start, end, angle_deg.to_radians()),
                            };
                            if !cleared {
                                let _pass = encoder.begin_render_pass(&RenderPassDescriptor {
                                    label: Some("render.ui.effects.init_clear"),
                                    color_attachments: &[Some(RenderPassColorAttachment {
                                        view: &main_rt.view,
                                        resolve_target: None,
                                        depth_slice: None,
                                        ops: wgpu::Operations {
                                            load: wgpu::LoadOp::Clear(encoded_clear),
                                            store: wgpu::StoreOp::Store,
                                        },
                                    })],
                                    depth_stencil_attachment: None,
                                    timestamp_writes: None,
                                    occlusion_query_set: None,
                                    multiview_mask: None,
                                });
                                cleared = true;
                            }
                            let pad = (max_r * 1.5).max(2.0);
                            let min_x = ((layer.bounds.min.x - pad + self.translation.x) * sx
                                / phys_w as f32)
                                .clamp(0.0, 1.0);
                            let min_y = ((layer.bounds.min.y - pad + self.translation.y) * sy
                                / phys_h as f32)
                                .clamp(0.0, 1.0);
                            let max_x = ((layer.bounds.max.x + pad + self.translation.x) * sx
                                / phys_w as f32)
                                .clamp(min_x, 1.0);
                            let max_y = ((layer.bounds.max.y + pad + self.translation.y) * sy
                                / phys_h as f32)
                                .clamp(min_y, 1.0);
                            blur.encode_composite_cached(
                                device,
                                encoder,
                                composite_slot,
                                &filter_src.view,
                                &main_rt.view,
                                [
                                    min_x,
                                    min_y,
                                    (max_x - min_x).max(0.001),
                                    (max_y - min_y).max(0.001),
                                ],
                                mode,
                                start_r,
                                end_r,
                                angle_rad,
                            );
                            composite_slot += 1;
                        }
                    }
                    step_idx += 1;
                }
                mesh_compile::CompiledEffectStep::CaptureBackdrop { request_index } => {
                    if let (Some(req), Some(bd_renderer), Some(src), Some(m1), Some(m2), Some(m3)) = (
                        self.backdrop_requests.get(request_index),
                        &self.backdrop_renderer,
                        &blur.src,
                        &blur.mip1,
                        &blur.mip2,
                        &blur.mip3,
                    ) {
                        if !cleared {
                            let _pass = encoder.begin_render_pass(&RenderPassDescriptor {
                                label: Some("render.ui.effects.init_clear"),
                                color_attachments: &[Some(RenderPassColorAttachment {
                                    view: &main_rt.view,
                                    resolve_target: None,
                                    depth_slice: None,
                                    ops: wgpu::Operations {
                                        load: wgpu::LoadOp::Clear(encoded_clear),
                                        store: wgpu::StoreOp::Store,
                                    },
                                })],
                                depth_stencil_attachment: None,
                                timestamp_writes: None,
                                occlusion_query_set: None,
                                multiview_mask: None,
                            });
                            cleared = true;
                        }
                        let (cx, cy, cw, ch) = effect_clamp_crop(
                            req.bounds,
                            self.translation,
                            (sx, sy),
                            (phys_w, phys_h),
                        );
                        let copy_w = cw.min(src.size.0);
                        let copy_h = ch.min(src.size.1);
                        let valid_u = copy_w as f32 / src.size.0.max(1) as f32;
                        let valid_v = copy_h as f32 / src.size.1.max(1) as f32;
                        encoder.copy_texture_to_texture(
                            wgpu::TexelCopyTextureInfo {
                                texture: &main_rt.texture,
                                mip_level: 0,
                                origin: wgpu::Origin3d { x: cx, y: cy, z: 0 },
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::TexelCopyTextureInfo {
                                texture: &src.texture,
                                mip_level: 0,
                                origin: wgpu::Origin3d::ZERO,
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::Extent3d {
                                width: copy_w,
                                height: copy_h,
                                depth_or_array_layers: 1,
                            },
                        );
                        let blur_scale = (req.max_blur_px * 0.085).clamp(0.55, 3.5);
                        blur.encode_pyramid_cached(
                            device,
                            encoder,
                            pyramid_slot,
                            &src.view,
                            src.size,
                            [valid_u, valid_v],
                            blur_scale,
                        );
                        pyramid_slot += 1;
                        let slot = next_backdrop_slot;
                        next_backdrop_slot += 1;
                        if bd_renderer.cached_bind_group(slot).is_some() {
                            active_backdrop_slot = Some(slot);
                            active_backdrop_fallback = None;
                        } else {
                            let tier_f = match self.quality_governor.effective_tier() {
                                EffectiveQualityTier::Full => 0.0,
                                EffectiveQualityTier::Fast => 1.0,
                                EffectiveQualityTier::Minimal => 2.0,
                            };
                            let uniform = BackdropUniform {
                                crop_rect_px: [
                                    cx as f32,
                                    cy as f32,
                                    src.size.0.max(1) as f32,
                                    src.size.1.max(1) as f32,
                                ],
                                params: [tier_f, req.max_blur_px.max(1.0), dpr, 0.0],
                                uv_bounds: [valid_u, valid_v, 0.0, 0.0],
                            };
                            let (_buf, bg) = bd_renderer.create_bind_group(
                                device, &uniform, &src.view, &m1.view, &m2.view, &m3.view,
                            );
                            active_backdrop_slot = None;
                            active_backdrop_fallback = Some((uniform, bg));
                        }
                    }
                    step_idx += 1;
                }
                _ => {
                    // Coalesce all contiguous barrier-free draw steps into ONE RenderPass,
                    // eliminating TBDR LoadOp::Load + StoreOp::Store thrashing across 25.6 MB main_rt.
                    while seg_cursor < self.effect_segments.len()
                        && self.effect_segments[seg_cursor].step_range.end <= step_idx
                    {
                        seg_cursor += 1;
                    }
                    let (seg_end, seg_opaque) = if let Some(s) = self.effect_segments.get(seg_cursor)
                        && s.step_range.start <= step_idx
                    {
                        seg_cursor += 1;
                        (s.step_range.end, s.opaque_range.clone())
                    } else {
                        (step_idx + 1, 0..0)
                    };

                    let in_filter = active_filter.is_some() && blur.filter_src.is_some();
                    let (target_view, load) = if in_filter
                        && let Some(filter_src) = &blur.filter_src
                    {
                        (&filter_src.view, wgpu::LoadOp::Load)
                    } else {
                        let load = if cleared {
                            wgpu::LoadOp::Load
                        } else {
                            cleared = true;
                            wgpu::LoadOp::Clear(encoded_clear)
                        };
                        (&main_rt.view, load)
                    };

                    // Segment-local Early-Z: only opaque quads belonging STRICTLY to this
                    // `main_rt` segment are written in Pass 1 (`depth_write = true`), so later
                    // `CaptureBackdrop` barriers always sample exact pre-blur pixels.
                    let early_z_view = if !in_filter
                        && seg_opaque.end > seg_opaque.start
                        && self.opaque_vertex_buffer.is_some()
                        && self.opaque_index_buffer.is_some()
                    {
                        self.early_z_depth.as_ref().map(|d| &d.view)
                    } else {
                        None
                    };
                    let use_depth = early_z_view.is_some();
                    let depth_stencil_attachment =
                        early_z_view.map(|dview| wgpu::RenderPassDepthStencilAttachment {
                            view: dview,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.0),
                                store: wgpu::StoreOp::Discard,
                            }),
                            stencil_ops: None,
                        });

                    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                        label: Some(if in_filter {
                            "render.ui.effects.filter_segment"
                        } else if use_depth {
                            "render.ui.effects.main_segment.early_z"
                        } else {
                            "render.ui.effects.main_segment"
                        }),
                        color_attachments: &[Some(RenderPassColorAttachment {
                            view: target_view,
                            resolve_target: None,
                            depth_slice: None,
                            ops: wgpu::Operations {
                                load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });

                    // Pass 1: segment-local front-to-back opaque inscribed quads.
                    if use_depth
                        && let (Some(ov), Some(oi)) =
                            (&self.opaque_vertex_buffer, &self.opaque_index_buffer)
                    {
                        pass.set_pipeline(&self.pipeline_opaque_depth);
                        pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                        pass.set_bind_group(1, &self.glyph_bind_group, &[]);
                        pass.set_bind_group(2, &self.image_bind_group, &[]);
                        pass.set_bind_group(3, &self.vertex_tables_bind_group, &[]);
                        pass.set_vertex_buffer(0, ov.slice(..));
                        pass.set_index_buffer(oi.slice(..), IndexFormat::Uint32);
                        pass.draw_indexed(seg_opaque.start..seg_opaque.end, 0, 0..1);
                        work.repaints += 1;
                    }

                    // Pass 2: all draws in this segment inside the single coalesced RenderPass.
                    for step in &self.effect_steps[step_idx..seg_end] {
                        match *step {
                            mesh_compile::CompiledEffectStep::Draw { start, end } => {
                                if start < end {
                                    draw_ordinary_slice(&mut pass, start, end, use_depth);
                                    work.repaints += 1;
                                }
                            }
                            mesh_compile::CompiledEffectStep::BackdropDraw { start, end } => {
                                if start < end
                                    && let Some(bd_renderer) = &self.backdrop_renderer
                                    && let Some(bg) = active_backdrop_slot
                                        .and_then(|s| bd_renderer.cached_bind_group(s))
                                        .or_else(|| active_backdrop_fallback.as_ref().map(|(_, b)| b))
                                {
                                    pass.set_pipeline(if use_depth {
                                        bd_renderer.pipeline_depth()
                                    } else {
                                        bd_renderer.pipeline()
                                    });
                                    pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                                    pass.set_bind_group(1, bg, &[]);
                                    pass.set_bind_group(2, &self.vertex_tables_bind_group, &[]);
                                    pass.set_vertex_buffer(0, vertex.slice(..));
                                    pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
                                    pass.draw_indexed(start..end, 0, 0..1);
                                    work.repaints += 1;
                                }
                            }
                            mesh_compile::CompiledEffectStep::Surface { start, end } => {
                                if start < end {
                                    if use_depth {
                                        self.surface_pipeline
                                            .draw_range_with_depth(&mut pass, start..end);
                                    } else {
                                        self.surface_pipeline.draw_range(&mut pass, start..end);
                                    }
                                    work.repaints += 1;
                                }
                            }
                            mesh_compile::CompiledEffectStep::BorderBeam { start, end } => {
                                if start < end {
                                    if use_depth {
                                        self.border_beam_pipeline
                                            .draw_range_with_depth(&mut pass, start..end);
                                    } else {
                                        self.border_beam_pipeline.draw_range(&mut pass, start..end);
                                    }
                                    work.repaints += 1;
                                }
                            }
                            mesh_compile::CompiledEffectStep::Glyph { start, end } => {
                                if start < end {
                                    if use_depth {
                                        self.glyph_pipeline.draw_range_with_depth(
                                            &mut pass,
                                            &self.uniform_bind_group,
                                            &self.glyph_bind_group,
                                            start..end,
                                        );
                                    } else {
                                        self.glyph_pipeline.draw_range(
                                            &mut pass,
                                            &self.uniform_bind_group,
                                            &self.glyph_bind_group,
                                            start..end,
                                        );
                                    }
                                    work.repaints += 1;
                                }
                            }
                            mesh_compile::CompiledEffectStep::BeginFilter { .. }
                            | mesh_compile::CompiledEffectStep::EndFilter { .. }
                            | mesh_compile::CompiledEffectStep::CaptureBackdrop { .. } => {}
                        }
                    }

                    step_idx = seg_end;
                }
            }
        }
        blur.encode_blit_cached(device, encoder, &main_rt.view, final_view);
        work
    }

}

#[inline]
pub(super) fn effect_clamp_crop(
    rect: math::Rect,
    translation: Vec2,
    (sx, sy): (f32, f32),
    (phys_w, phys_h): (u32, u32),
) -> (u32, u32, u32, u32) {
    let min_x = ((rect.min.x + translation.x) * sx).floor().max(0.0) as u32;
    let min_y = ((rect.min.y + translation.y) * sy).floor().max(0.0) as u32;
    let max_x = ((rect.max.x + translation.x) * sx)
        .ceil()
        .clamp(0.0, phys_w as f32) as u32;
    let max_y = ((rect.max.y + translation.y) * sy)
        .ceil()
        .clamp(0.0, phys_h as f32) as u32;
    let w = max_x.saturating_sub(min_x).max(1);
    let h = max_y.saturating_sub(min_y).max(1);
    let cx = min_x.min(phys_w.saturating_sub(1));
    let cy = min_y.min(phys_h.saturating_sub(1));
    (cx, cy, w.min(phys_w - cx), h.min(phys_h - cy))
}
