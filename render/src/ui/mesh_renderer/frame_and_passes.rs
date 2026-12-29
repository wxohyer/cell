//! UI 网格渲染器的帧生命周期、绘制计划统计与渲染通道编码。

use super::super::retained_layer::UiWindowWork;
use super::*;

mod draw_and_bundles;
mod segmented_effects;

use segmented_effects::effect_clamp_crop;

impl UiMeshRenderer {
    /// Resets counters which describe data transferred during one host frame.
    pub fn begin_frame(&mut self) {
        self.mesh_upload_bytes = 0;
        self.atlas_upload_bytes = 0;
    }

    /// Returns the exact UI draw plan used by the current renderer state.
    ///
    /// Call this only after a successful render. `includes_grid` must match the
    /// render entry point used for that frame.
    pub fn current_frame_stats(&self, includes_grid: bool) -> UiRenderStats {
        let mut stats = ui_render_stats(UiRenderPlanStats {
            mode: self.debug_mode,
            wireframe_supported: self.wireframe_supported,
            includes_grid,
            buffers_ready: self.vertex_buffer.is_some() && self.index_buffer.is_some(),
            vertices: self.num_vertices,
            indices: self.num_indices,
            primitive_ranges: &self.primitive_ranges,
            draw_range_count: self
                .draw_images
                .iter()
                .filter(|i| self.image_available(i))
                .count(),
            normal_indices: self
                .draw_ranges
                .iter()
                .zip(&self.draw_images)
                .filter(|(_, image)| self.image_available(image))
                .map(|(range, _)| u64::from(range.end - range.start))
                .sum(),
            paint_range_count: self.paint_range_count,
            mesh_upload_bytes: self.mesh_upload_bytes,
            atlas_upload_bytes: self.atlas_upload_bytes,
            early_z: mesh_compile::EarlyZStats {
                gpu_early_z_active: self.can_use_early_z_gpu(includes_grid),
                ..self.early_z_stats
            },
        });
        stats.vector = self.vector_stats();
        stats
    }

    pub fn render_to_surface(
        &self,
        ctx: &RenderContext,
        clear_color: Color,
    ) -> Result<(), CurrentSurfaceTexture> {
        self.render_to_surface_with_grid(ctx, clear_color, None)
    }

    pub fn render_to_surface_with_grid(
        &self,
        ctx: &RenderContext,
        clear_color: Color,
        grid: Option<&UiGridRenderer>,
    ) -> Result<(), CurrentSurfaceTexture> {
        let surface = ctx
            .surface()
            .expect("UiMeshRenderer requires an active surface");
        let output = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            error => return Err(error),
        };
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.render_to_view_with_grid(ctx, &view, clear_color, grid);
        ctx.queue().present(output);
        Ok(())
    }

    pub fn render_to_view(&self, ctx: &RenderContext, view: &TextureView, clear_color: Color) {
        self.render_to_view_with_grid(ctx, view, clear_color, None);
    }

    pub fn render_to_view_with_grid(
        &self,
        ctx: &RenderContext,
        view: &TextureView,
        clear_color: Color,
        grid: Option<&UiGridRenderer>,
    ) {
        let mut encoder = ctx
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("render.ui.encoder"),
            });

        let mut pins = match ctx.device_resources().new_frame() {
            Ok(pins) => pins,
            Err(_) => return,
        };
        if self.pin_frame(&mut pins).is_err()
            || grid.is_some_and(|grid| grid.pin_frame(&mut pins).is_err())
        {
            return;
        }
        self.encode_to_view_with_grid(&mut encoder, view, clear_color, grid);
        let _ = ctx
            .device_resources()
            .submit_tracked(encoder.finish(), pins);
    }

    /// Toggle whole-window retained UI layer compositing (default: enabled).
    pub fn set_retained_layer_enabled(&mut self, enabled: bool) {
        self.retained_layer.set_enabled(enabled);
    }

    pub fn retained_layer_enabled(&self) -> bool {
        self.retained_layer.enabled()
    }

    pub fn retained_layer_stats(&self) -> RetainedUiStats {
        self.retained_layer.stats()
    }

    /// 全局全屏后处理栈开关（默认开启；无活跃效果时零开销直出）。
    pub fn set_post_process_enabled(&mut self, enabled: bool) {
        self.post_process.set_enabled(enabled);
    }

    pub fn post_process_enabled(&self) -> bool {
        self.post_process.enabled()
    }

    pub fn post_process_stats(&self) -> UiPostProcessStats {
        self.post_process.stats()
    }

    /// 设置表面特效画质偏好（`Auto` / `High` / `Balanced` / `Performance`）。
    pub fn set_effect_quality(&mut self, quality: EffectQuality) {
        self.quality_governor.set_preference(quality);
    }

    pub fn effect_quality(&self) -> EffectQuality {
        self.quality_governor.preference()
    }

    pub fn effective_effect_tier(&self) -> EffectiveQualityTier {
        self.quality_governor.effective_tier()
    }

    /// 连续高速缩放 / 调整窗口大小时临时压至 Fast 档位。
    pub fn set_effect_gesture_active(&mut self, active: bool) {
        self.quality_governor.set_gesture_active(active);
    }

    /// 记录连续重绘帧的 UI 耗时（毫秒）以驱动自适应稳帧阀。
    pub fn record_effect_frame_ms(&mut self, frame_ms: f32) {
        self.quality_governor.record_frame_ms(frame_ms);
    }

    /// 当前上传网格是否包含需要分段 Pass 的 `LayerBlur` 或 `BackdropSnapshot`。
    pub fn has_segmented_effects(&self) -> bool {
        !self.effect_steps.is_empty()
    }

    /// 为本帧按需懒初始化 Dual Kawase 模糊与 Backdrop 管线及离屏 RT。
    /// 无分段特效时立即返回 `Ok(false)`，零分配、零额外开销。
    /// Returns per-frame Early-Z Opaque/Transparent bucketing statistics.
    pub fn early_z_stats(&self) -> mesh_compile::EarlyZStats {
        mesh_compile::EarlyZStats {
            gpu_early_z_active: self.can_use_early_z_gpu(false),
            ..self.early_z_stats
        }
    }

    /// Returns true when the frame executes `Depth24Plus` Early-Z (either full-frame 2-pass or
    /// per-segment Early-Z inside `encode_segmented_effects_to_target`).
    fn can_use_early_z_gpu(&self, includes_grid: bool) -> bool {
        if self.debug_mode != UiDebugMode::Normal
            || includes_grid
            || self.retained_layer.is_active_for_frame()
            || self.opaque_vertex_buffer.is_none()
            || self.opaque_index_buffer.is_none()
            || self.early_z_depth.is_none()
        {
            return false;
        }
        if self.has_segmented_effects() {
            if self.quality_governor.effective_tier() == EffectiveQualityTier::Minimal {
                return self.num_opaque_indices > 0;
            }
            return self
                .effect_segments
                .iter()
                .any(|seg| !seg.is_filter && !seg.opaque_range.is_empty());
        }
        self.num_opaque_indices > 0
    }

    pub fn early_z_bypass_reason(&self, includes_grid: bool) -> &'static str {
        if self.can_use_early_z_gpu(includes_grid) {
            "none"
        } else if self.debug_mode != UiDebugMode::Normal {
            "debug_mode"
        } else if includes_grid {
            "includes_grid"
        } else if self.retained_layer.is_active_for_frame() {
            "retained_layer"
        } else if self.has_segmented_effects()
            && self.quality_governor.effective_tier() != EffectiveQualityTier::Minimal
            && !self
                .effect_segments
                .iter()
                .any(|seg| !seg.is_filter && !seg.opaque_range.is_empty())
        {
            "segmented_effects"
        } else if self.num_opaque_indices == 0 {
            "no_opaque_quads"
        } else if self.opaque_vertex_buffer.is_none() || self.opaque_index_buffer.is_none() {
            "no_opaque_buffers"
        } else if self.early_z_depth.is_none() {
            "no_depth_target"
        } else {
            "unknown"
        }
    }

    /// Lazily prepares or resizes the transient TBDR-friendly `Depth24Plus` attachment
    /// (`LoadOp::Clear(1.0)` + `StoreOp::Discard`) for two-pass Early-Z UI rendering.
    pub fn prepare_early_z_depth(
        &mut self,
        ctx: &RenderContext,
        pins: &mut FramePins,
        physical_size: (u32, u32),
    ) -> Result<bool, ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        if self.num_opaque_indices == 0
            || self.debug_mode != UiDebugMode::Normal
            || self.retained_layer.is_active_for_frame()
        {
            return Ok(false);
        }
        let w = physical_size.0.max(1);
        let h = physical_size.1.max(1);
        let needs_alloc = self
            .early_z_depth
            .as_ref()
            .is_none_or(|t| t.size != (w, h));
        if needs_alloc {
            let bytes = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4);
            let allocation = self.scope.allocate(ResourceClass::ViewTarget, bytes)?;
            let texture = ctx.device().create_texture(&TextureDescriptor {
                label: Some("render.ui.early_z.depth24plus"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: crate::ui::surface::EARLY_Z_DEPTH_FORMAT,
                usage: TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&TextureViewDescriptor::default());
            self.early_z_depth = Some(EarlyZDepthTarget {
                _texture: texture,
                view,
                size: (w, h),
                _allocation: allocation,
            });
        }
        if let Some(depth) = &self.early_z_depth {
            pins.retain_resource(&depth._allocation)?;
        }
        Ok(true)
    }

    pub fn prepare_effects_frame(
        &mut self,
        ctx: &RenderContext,
        pins: &mut FramePins,
        physical_size: (u32, u32),
    ) -> Result<bool, ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let _ = self.prepare_early_z_depth(ctx, pins, physical_size)?;
        if !self.has_segmented_effects()
            || self.debug_mode != UiDebugMode::Normal
            || self.quality_governor.effective_tier() == EffectiveQualityTier::Minimal
        {
            return Ok(false);
        }
        let tier = self.quality_governor.effective_tier();
        let (max_w, max_h) = self.max_effect_crop_physical_size(physical_size);
        let device = ctx.device();
        let format = self.target_format;
        let has_filters = !self.filter_layers.is_empty();
        let blur = self
            .blur_pipeline
            .get_or_insert_with(|| DualKawaseBlur::new(device, format));
        blur.ensure_main_rt(device, &self.scope, physical_size)?;
        if has_filters {
            blur.ensure_filter_src(device, &self.scope, physical_size)?;
        }
        blur.ensure_pyramid(device, &self.scope, (max_w, max_h), tier)?;
        blur.pin_all(pins)?;
        if !self.backdrop_requests.is_empty() && self.backdrop_renderer.is_none() {
            self.backdrop_renderer = Some(BackdropRenderer::new(
                device,
                &self.uniform_layout,
                &self.vertex_tables_layout,
                format,
            ));
        }
        // Pre-prepare cached uniform buffers & bind groups so encoding performs zero GPU allocs.
        let queue = ctx.queue();
        let phys_w = physical_size.0.max(1);
        let phys_h = physical_size.1.max(1);
        let sx = phys_w as f32 / self.logical_size.x.max(1.0);
        let sy = phys_h as f32 / self.logical_size.y.max(1.0);
        let dpr = sx.max(sy).max(1.0);
        let tier_f = match tier {
            EffectiveQualityTier::Full => 0.0,
            EffectiveQualityTier::Fast => 1.0,
            EffectiveQualityTier::Minimal => 2.0,
        };
        let mut active_filter: Option<(usize, u32)> = None;
        let mut pyramid_slot = 0usize;
        let mut composite_slot = 0usize;
        let mut backdrop_slot = 0usize;
        for step in &self.effect_steps {
            match *step {
                mesh_compile::CompiledEffectStep::BeginFilter { layer_index } => {
                    if active_filter.is_none() && layer_index < self.filter_layers.len() {
                        active_filter = Some((layer_index, 1));
                    } else if let Some((_, depth)) = active_filter.as_mut() {
                        *depth += 1;
                    }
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
                        if let Some(layer) = self.filter_layers.get(layer_index) {
                            let max_r = layer.blur.max_radius();
                            let blur_scale = (max_r * 0.09).clamp(0.55, 3.4);
                            blur.prepare_pyramid_slot(
                                device,
                                queue,
                                pyramid_slot,
                                true,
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
                            blur.prepare_composite_slot(
                                device,
                                queue,
                                composite_slot,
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
                }
                mesh_compile::CompiledEffectStep::CaptureBackdrop { request_index } => {
                    if let (
                        Some(req),
                        Some(bd_renderer),
                        Some(src),
                        Some(m1),
                        Some(m2),
                        Some(m3),
                    ) = (
                        self.backdrop_requests.get(request_index),
                        self.backdrop_renderer.as_mut(),
                        blur.src.as_ref(),
                        blur.mip1.as_ref(),
                        blur.mip2.as_ref(),
                        blur.mip3.as_ref(),
                    ) {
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
                        let blur_scale = (req.max_blur_px * 0.085).clamp(0.55, 3.5);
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
                        bd_renderer.prepare_slot(
                            device,
                            queue,
                            backdrop_slot,
                            &uniform,
                            [src.generation, m1.generation, m2.generation, m3.generation],
                            &src.view,
                            &m1.view,
                            &m2.view,
                            &m3.view,
                        );
                        backdrop_slot += 1;
                        blur.prepare_pyramid_slot(
                            device,
                            queue,
                            pyramid_slot,
                            false,
                            [valid_u, valid_v],
                            blur_scale,
                        );
                        pyramid_slot += 1;
                    }
                }
                _ => {}
            }
        }
        blur.prepare_blit_slot(device);
        Ok(true)
    }

    fn max_effect_crop_physical_size(&self, physical_size: (u32, u32)) -> (u32, u32) {
        // 若存在 LayerBlur，复用与 main_rt 等尺寸的局部源以保证 ScreenUniform 1:1 对齐；
        // 纯 BackdropSnapshot 帧仅分配受影响联合包围盒尺寸，大幅节省填充率。
        if !self.filter_layers.is_empty() {
            return (physical_size.0.max(1), physical_size.1.max(1));
        }
        let sx = physical_size.0.max(1) as f32 / self.logical_size.x.max(1.0);
        let sy = physical_size.1.max(1) as f32 / self.logical_size.y.max(1.0);
        let mut mw = 1u32;
        let mut mh = 1u32;
        for req in &self.backdrop_requests {
            let w = (req.bounds.width() * sx).ceil().max(1.0) as u32;
            let h = (req.bounds.height() * sy).ceil().max(1.0) as u32;
            mw = mw.max(w.min(physical_size.0.max(1)));
            mh = mh.max(h.min(physical_size.1.max(1)));
        }
        (mw, mh)
    }

    /// 注册自定义全屏后处理 Pass（类 Unity URP `ScriptableRenderPass` 顺序串联）。
    pub fn register_post_process_pass(&mut self, pass: Box<dyn UiPostProcessPass>) {
        self.post_process.register_pass(pass);
    }

    /// 为本帧准备全屏后处理离屏 RT 与活跃 Pass 的 Uniform/BindGroup。
    ///
    /// 无活跃后处理效果时直接返回 `Ok(false)`，零分配、零额外 RenderPass。
    pub fn prepare_post_process(
        &mut self,
        ctx: &RenderContext,
        pins: &mut FramePins,
        physical_size: (u32, u32),
    ) -> Result<bool, ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        if self.debug_mode != UiDebugMode::Normal {
            return Ok(false);
        }
        let frame = UiPostProcessFrameInfo {
            logical_size: self.logical_size,
            physical_size,
            target_format: self.target_format,
        };
        self.post_process.prepare(ctx, &self.scope, pins, frame)
    }

    /// Prepare the whole-window retained UI layer for the upcoming swapchain pass.
    ///
    /// - Frame 0 after any UI change: draws directly (zero extra pass during resize/drag).
    /// - Frame 1 with unchanged UI: bakes static UI segment(s) once into offscreen textures.
    /// - Frames 2+ with unchanged UI (e.g. continuous 3D/pathtrace rendering): skips all UI
    ///   rasterization and composites via 1 fullscreen triangle per static segment + live
    ///   `ExternalImage` viewport quad(s).
    pub fn prepare_retained_layer(
        &mut self,
        ctx: &RenderContext,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        physical_size: (u32, u32),
        clear_color: Color,
    ) -> Result<bool, ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        if !self.retained_layer.enabled()
            || self.has_segmented_effects()
            || !self.surface_instances.is_empty()
            || !self.border_beam_instances.is_empty()
            || !self.glyph_instances.is_empty()
            || self.transform_slots_cpu.len() > 1
            || self.debug_mode != UiDebugMode::Normal
            || self.num_indices == 0
            || self.vertex_buffer.is_none()
            || self.index_buffer.is_none()
        {
            self.retained_layer.clear_frame_activation();
            return Ok(false);
        }

        let mut scratch = std::mem::take(&mut self.retained_prepare_scratch);
        scratch.clear();
        let segment_plans = &mut scratch.segment_plans;
        let steps = &mut scratch.steps;
        let surface_bindings = &mut scratch.surface_bindings;
        let mut current_start: Option<usize> = None;
        let mut current_indices: u64 = 0;

        let flush_static = |start: &mut Option<usize>,
                            end: usize,
                            index_count: &mut u64,
                            segment_plans: &mut Vec<RetainedSegmentPlan>,
                            steps: &mut Vec<RetainedCompositeStep>| {
            if let Some(s) = start.take() {
                let segment_index = segment_plans.len();
                let opaque_clear = steps.is_empty();
                segment_plans.push(RetainedSegmentPlan {
                    draw_indices: s..end,
                    opaque_clear,
                    index_count: *index_count,
                });
                steps.push(RetainedCompositeStep::BlitSegment {
                    segment_index,
                    opaque_replace: opaque_clear,
                });
                *index_count = 0;
            }
        };

        for (draw_index, (range, image)) in
            self.draw_ranges.iter().zip(&self.draw_images).enumerate()
        {
            let marked_live = self
                .live_draw_mask
                .get(draw_index)
                .copied()
                .unwrap_or(false);
            let is_live = if marked_live {
                true
            } else {
                match image {
                    DrawImage::External(id) => {
                        let target = self.surface_targets.get(*id);
                        surface_bindings.push((*id, target.map(Arc::downgrade)));
                        target.is_none()
                    }
                    DrawImage::Atlas | DrawImage::Prepared(_) => false,
                }
            };
            if is_live {
                flush_static(
                    &mut current_start,
                    draw_index,
                    &mut current_indices,
                    segment_plans,
                    steps,
                );
                if let Some(RetainedCompositeStep::LiveDrawRange { end, .. }) = steps.last_mut()
                    && *end == draw_index
                {
                    *end = draw_index + 1;
                } else {
                    steps.push(RetainedCompositeStep::LiveDrawRange {
                        start: draw_index,
                        end: draw_index + 1,
                    });
                }
            } else {
                if current_start.is_none() {
                    current_start = Some(draw_index);
                }
                current_indices =
                    current_indices.saturating_add(u64::from(range.end - range.start));
            }
        }
        flush_static(
            &mut current_start,
            self.draw_ranges.len(),
            &mut current_indices,
            segment_plans,
            steps,
        );

        let result = (|| -> Result<bool, ResourceBudgetError> {
            if scratch.segment_plans.is_empty()
                || scratch.segment_plans.len() > MAX_RETAINED_SEGMENTS
            {
                self.retained_layer.clear_frame_activation();
                return Ok(false);
            }

            let key = RetainedUiKey::new(
                self.hash_static_segments(&scratch.segment_plans),
                physical_size,
                self.logical_size,
                self.translation,
                clear_color,
                self.target_format,
                self.uploaded_font,
                self.uploaded_images,
            );

            if self
                .retained_layer
                .try_reuse(pins, &key, &self.surface_targets)?
            {
                return Ok(true);
            }

            let should_bake = self.retained_layer.begin_prepare(
                ctx.device(),
                &self.scope,
                pins,
                key,
                &scratch.surface_bindings,
                &scratch.segment_plans,
                &scratch.steps,
            )?;
            if should_bake {
                let encoded_clear = self.surface_encoded_clear_color(clear_color);
                let mut baked_draws = 0;
                for (seg_index, plan) in scratch.segment_plans.iter().enumerate() {
                    let target_view = &self
                        .retained_layer
                        .segment_target(seg_index)
                        .expect("allocated retained UI segment")
                        .view;
                    let load_color = if plan.opaque_clear {
                        encoded_clear
                    } else {
                        Color::TRANSPARENT
                    };
                    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                        label: Some("render.ui.retained_layer.bake"),
                        color_attachments: &[Some(RenderPassColorAttachment {
                            view: target_view,
                            resolve_target: None,
                            depth_slice: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(load_color),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    baked_draws += self
                        .draw_main_range(&mut pass, plan.draw_indices.clone())
                        .repaints;
                }
                self.retained_layer.baked_draws = baked_draws;
            }
            Ok(self.retained_layer.is_active_for_frame())
        })();
        scratch.shrink_if_oversized();
        self.retained_prepare_scratch = scratch;
        result
    }

    /// Resolve whether the encoder carrying any newly baked retained UI layer entered the GPU queue.
    pub fn finish_retained_layer_frame(&mut self, submitted: bool) {
        self.retained_layer.finish_frame(submitted);
    }

    /// Appends the UI pass after producer passes in the same command encoder.
    /// The caller owns submission and presentation.
    pub fn encode_to_view_with_grid(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &TextureView,
        clear_color: Color,
        grid: Option<&UiGridRenderer>,
    ) {
        let _ = self.encode_to_view_with_work(encoder, view, clear_color, grid);
    }

    /// Converts logical-pixel damage rectangles into clamped physical-pixel `[x, y, w, h]`
    /// scissor rects. Returns `None` if any rect is invalid or total coverage exceeds 50% of
    /// the physical target (signaling automatic fallback to a full-screen pass).
    pub fn resolve_damage_scissor_rects(
        logical_rects: &[math::Rect],
        logical_size: Vec2,
        physical_size: (u32, u32),
    ) -> Option<Vec<[u32; 4]>> {
        let (pw, ph) = physical_size;
        if pw == 0 || ph == 0 || logical_rects.is_empty() {
            return None;
        }
        if !logical_size.x.is_finite()
            || !logical_size.y.is_finite()
            || logical_size.x <= 0.0
            || logical_size.y <= 0.0
        {
            return None;
        }
        let sx = pw as f32 / logical_size.x;
        let sy = ph as f32 / logical_size.y;
        let mut out = Vec::with_capacity(logical_rects.len());
        let mut covered_area: u64 = 0;
        let total_area = u64::from(pw) * u64::from(ph);
        for r in logical_rects {
            if !r.min.x.is_finite()
                || !r.min.y.is_finite()
                || !r.max.x.is_finite()
                || !r.max.y.is_finite()
            {
                return None;
            }
            let x0 = (r.min.x * sx).floor().clamp(0.0, pw as f32) as u32;
            let y0 = (r.min.y * sy).floor().clamp(0.0, ph as f32) as u32;
            let x1 = (r.max.x * sx).ceil().clamp(0.0, pw as f32) as u32;
            let y1 = (r.max.y * sy).ceil().clamp(0.0, ph as f32) as u32;
            if x1 > x0 && y1 > y0 {
                let w = x1 - x0;
                let h = y1 - y0;
                covered_area = covered_area.saturating_add(u64::from(w) * u64::from(h));
                out.push([x0, y0, w, h]);
            }
        }
        if out.is_empty() || covered_area.saturating_mul(2) > total_area {
            return None;
        }
        Some(out)
    }

    /// Same entry point with actual normal-mode draw counts. A report describes
    /// encoding only; the host publishes it only after a successful presentation.
    pub fn encode_to_view_with_work(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &TextureView,
        clear_color: Color,
        grid: Option<&UiGridRenderer>,
    ) -> Option<UiWindowWork> {
        self.encode_to_view_with_damage(encoder, view, clear_color, grid, None, false)
    }

    /// Encodes the UI pass, optionally using dynamic `set_scissor_rect` partial redraws
    /// when `backbuffer_preserved` is `true` and no full-screen effects/grid/debug/retained
    /// layer are active. Never invalidates or modifies the cached full-screen `RenderBundle`.
    pub fn encode_to_view_with_damage(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &TextureView,
        clear_color: Color,
        grid: Option<&UiGridRenderer>,
        damage_scissors: Option<&[[u32; 4]]>,
        backbuffer_preserved: bool,
    ) -> Option<UiWindowWork> {
        let mut work = None;
        let post_process_target = if self.debug_mode == UiDebugMode::Normal {
            self.post_process.scene_target_view()
        } else {
            None
        };
        let ui_target_view = post_process_target.unwrap_or(view);
        if self.debug_mode == UiDebugMode::Normal
            && grid.is_none()
            && self.has_segmented_effects()
            && self.quality_governor.effective_tier() != EffectiveQualityTier::Minimal
            && let Some(blur) = &self.blur_pipeline
            && let Some(main_rt) = &blur.main_rt
        {
            work = Some(self.encode_segmented_effects_to_target(
                encoder,
                blur,
                main_rt,
                ui_target_view,
                clear_color,
            ));
            if post_process_target.is_some() {
                self.post_process.encode_chain(encoder, view);
            }
            return work;
        }
        {
            let early_z_view = if self.can_use_early_z_gpu(grid.is_some()) {
                self.early_z_depth.as_ref().map(|d| &d.view)
            } else {
                None
            };
            let use_retained_composite =
                grid.is_none() && self.retained_layer.is_active_for_frame();
            let active_damage = if backbuffer_preserved
                && self.debug_mode == UiDebugMode::Normal
                && !use_retained_composite
                && grid.is_none()
                && post_process_target.is_none()
            {
                damage_scissors.filter(|rects| !rects.is_empty())
            } else {
                None
            };
            let cached_main_bundle = if active_damage.is_none()
                && self.debug_mode == UiDebugMode::Normal
                && !use_retained_composite
            {
                Some(self.get_or_record_main_bundle(early_z_view.is_some()))
            } else {
                None
            };
            let depth_stencil_attachment = early_z_view.map(|dview| {
                wgpu::RenderPassDepthStencilAttachment {
                    view: dview,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }
            });
            let color_load = if active_damage.is_some() {
                wgpu::LoadOp::Load
            } else {
                wgpu::LoadOp::Clear(self.surface_encoded_clear_color(clear_color))
            };
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some(if active_damage.is_some() {
                    "render.ui.pass.damage_scissor"
                } else {
                    "render.ui.pass"
                }),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: ui_target_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: color_load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            if let Some(grid_renderer) = grid {
                grid_renderer.draw(&mut pass);
            }

            match self.debug_mode {
                UiDebugMode::Normal => {
                    let mut draws = if let Some(scissors) = active_damage {
                        // Direct encoding path for dynamic `set_scissor_rect` (RenderBundle does
                        // not support dynamic scissor). Cached RenderBundle stays untouched.
                        let mut total = UiWindowWork::default();
                        for &[x, y, w, h] in scissors {
                            if w == 0 || h == 0 {
                                continue;
                            }
                            pass.set_scissor_rect(x, y, w, h);
                            let d = if early_z_view.is_some() {
                                self.draw_main_early_z(&mut pass)
                            } else {
                                self.draw_main(&mut pass)
                            };
                            total.repaints += d.repaints;
                            total.composites += d.composites;
                            total.live_draws += d.live_draws;
                        }
                        total
                    } else if use_retained_composite {
                        self.draw_retained_composite(&mut pass)
                    } else if let Some((bundle, bundle_work)) = &cached_main_bundle {
                        pass.execute_bundles(std::iter::once(bundle.as_ref()));
                        *bundle_work
                    } else if early_z_view.is_some() {
                        self.draw_main_early_z(&mut pass)
                    } else {
                        self.draw_main(&mut pass)
                    };
                    if self.retained_layer.is_active_for_frame() {
                        draws.repaints += self.retained_layer.baked_draws;
                    }
                    work = Some(draws);
                }
                UiDebugMode::Wireframe => {
                    self.draw_wireframe(&mut pass);
                }
                UiDebugMode::Overlay => {
                    self.draw_main(&mut pass);
                    if self.wireframe_supported {
                        self.draw_wireframe(&mut pass);
                    } else {
                        self.draw_wireframe_overlay(&mut pass);
                    }
                }
            }
        }
        if post_process_target.is_some() {
            self.post_process.encode_chain(encoder, view);
        }
        work
    }

}
