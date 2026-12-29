//! UI 网格渲染器的帧生命周期、绘制计划统计与渲染通道编码。

use super::super::retained_layer::UiWindowWork;
use super::*;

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

    fn encode_segmented_effects_to_target(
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

    /// Compatibility setter. Failure retains the last complete mode and records the normal
    /// renderer resource error; Hosts should use try_set_debug_mode to reject that render turn.
    pub fn set_debug_mode(&mut self, mode: UiDebugMode) {
        if let Err(error) = self.try_set_debug_mode(mode) {
            self.resource_error = Some(error);
        }
    }

    /// The mutable demand boundary prepares only the representation actually requested.
    /// Creation mapping initializes uniforms without queue writes or a tracked submission.
    /// Drawing/encoding stays &self and never creates resources inside an active render pass.
    pub fn try_set_debug_mode(&mut self, mode: UiDebugMode) -> Result<(), ResourceBudgetError> {
        if !self.scope.consumer.is_valid() {
            return Err(ResourceBudgetError::DeviceLost);
        }
        let needs_wireframe = mode == UiDebugMode::Wireframe
            || (mode == UiDebugMode::Overlay && self.wireframe_supported);
        if needs_wireframe && self.debug_wireframe.is_none() {
            let debug = WireframeResources::new(
                &self.scope,
                self.target_format,
                self.wireframe_supported,
                self.logical_size,
                self.translation,
            )?;
            self.debug_wireframe = Some(debug);
            #[cfg(test)]
            {
                self.debug_creations.0 += 1;
            }
        } else if mode == UiDebugMode::Overlay
            && !self.wireframe_supported
            && self.debug_overlay.is_none()
        {
            let debug = OverlayResources::new(
                &self.scope,
                self.target_format,
                self.logical_size,
                self.translation,
            )?;
            self.debug_overlay = Some(debug);
            #[cfg(test)]
            {
                self.debug_creations.1 += 1;
            }
        }
        self.debug_mode = mode;
        Ok(())
    }

    pub fn debug_mode(&self) -> UiDebugMode {
        self.debug_mode
    }

    #[inline]
    pub(super) fn invalidate_render_bundle(&mut self) {
        self.bundle_state_version = self.bundle_state_version.wrapping_add(1);
        if let Ok(mut cache) = self.render_bundle_cache.lock() {
            cache.entry = None;
        }
    }

    /// Returns `(hits, misses)` for the cached main-pass `wgpu::RenderBundle`.
    pub fn render_bundle_cache_stats(&self) -> (u64, u64) {
        self.render_bundle_cache
            .lock()
            .map(|c| (c.hits, c.misses))
            .unwrap_or((0, 0))
    }

    fn get_or_record_main_bundle(&self, early_z: bool) -> (Arc<wgpu::RenderBundle>, UiWindowWork) {
        let key = UiRenderBundleKey {
            state_version: self.bundle_state_version,
            external_revision: self.external_images.revision(),
            surface_revision: self.surface_targets.revision(),
            target_format: self.target_format,
            early_z,
        };
        if let Ok(mut cache) = self.render_bundle_cache.lock() {
            if let Some((bundle, work)) = cache
                .entry
                .as_ref()
                .filter(|entry| entry.key == key)
                .map(|entry| (Arc::clone(&entry.bundle), entry.work))
            {
                cache.hits = cache.hits.saturating_add(1);
                return (bundle, work);
            }
        }
        let device = self.scope.domain.device();
        let color_formats = [Some(self.target_format)];
        let depth_stencil = early_z.then_some(wgpu::RenderBundleDepthStencil {
            format: TextureFormat::Depth24Plus,
            depth_read_only: false,
            stencil_read_only: false,
        });
        let mut bundle_encoder =
            device.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                label: Some("render.ui.main-bundle-encoder"),
                color_formats: &color_formats,
                depth_stencil,
                sample_count: 1,
                multiview: None,
            });
        let work = if early_z {
            self.draw_main_early_z(&mut bundle_encoder)
        } else {
            self.draw_main(&mut bundle_encoder)
        };
        let bundle = Arc::new(bundle_encoder.finish(&wgpu::RenderBundleDescriptor {
            label: Some("render.ui.main-bundle"),
        }));
        if let Ok(mut cache) = self.render_bundle_cache.lock() {
            cache.misses = cache.misses.saturating_add(1);
            cache.entry = Some(CachedUiRenderBundle {
                key,
                bundle: Arc::clone(&bundle),
                work,
            });
        }
        (bundle, work)
    }

    /// Two-pass Early-Z UI execution:
    /// - Pass 1 (Opaque, front-to-back): `blend = None`, `CompareFunction::Less`, `depth_write = true`, zero-`discard` `fs_opaque_solid`.
    /// - Pass 2 (Transparent + Surface, back-to-front): `PREMULTIPLIED_ALPHA_BLENDING`, `CompareFunction::LessEqual`, `depth_write = false`.
    fn draw_main_early_z<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
        &'a self,
        pass: &mut P,
    ) -> UiWindowWork {
        let mut work = UiWindowWork::default();

        // Pass 1: Opaque solid quads (front-to-back, hardware Early-Z / TBDR HSR).
        if self.num_opaque_indices > 0 {
            if let (Some(ov), Some(oi)) = (&self.opaque_vertex_buffer, &self.opaque_index_buffer) {
                pass.set_pipeline(&self.pipeline_opaque_depth);
                pass.set_bind_group(0, Some(&self.uniform_bind_group), &[]);
                pass.set_bind_group(1, Some(&self.glyph_bind_group), &[]);
                pass.set_bind_group(2, Some(&self.image_bind_group), &[]);
                pass.set_bind_group(3, Some(&self.vertex_tables_bind_group), &[]);
                pass.set_vertex_buffer(0, Some(ov.slice(..)));
                pass.set_index_buffer(oi.slice(..), IndexFormat::Uint32);
                pass.draw_indexed(0..self.num_opaque_indices, 0, 0..1);
                work.repaints += 1;
            }
        }

        // Pass 2: Transparent geometry, glyphs, Surfaces, and BorderBeams interleaved strictly
        // in ascending painter order (`LessEqual`, depth_write = false) so Surfaces never paint
        // over their own child text/icons.
        for &step in &self.transparent_painter_steps {
            match step {
                mesh_compile::CompiledPainterStep::Geometry { start, end } => {
                    if start < end {
                        if let (Some(vertex), Some(ti)) =
                            (&self.vertex_buffer, &self.transparent_index_buffer)
                        {
                            pass.set_bind_group(0, Some(&self.uniform_bind_group), &[]);
                            pass.set_bind_group(1, Some(&self.glyph_bind_group), &[]);
                            pass.set_bind_group(3, Some(&self.vertex_tables_bind_group), &[]);
                            pass.set_vertex_buffer(0, Some(vertex.slice(..)));
                            pass.set_index_buffer(ti.slice(..), IndexFormat::Uint32);
                            for (range, image) in self
                                .transparent_draw_ranges
                                .iter()
                                .zip(&self.transparent_draw_images)
                            {
                                let lo = range.start.max(start);
                                let hi = range.end.min(end);
                                if hi <= lo {
                                    continue;
                                }
                                let binding = match image {
                                    DrawImage::Atlas => &self.image_bind_group,
                                    DrawImage::Prepared(image) => &image.bind_group,
                                    DrawImage::External(id) => {
                                        let Some(binding) = self.resolve_image_bind_group(*id)
                                        else {
                                            continue;
                                        };
                                        binding
                                    }
                                };
                                let encoded = matches!(image, DrawImage::External(id)
                                    if self.resolve_image_target(*id).is_some_and(|target|
                                        target.encoding() != ExternalImageEncoding::LinearPremultiplied));
                                pass.set_pipeline(if encoded {
                                    &self.pipeline_external_srgb_depth
                                } else {
                                    &self.pipeline_main_depth
                                });
                                pass.set_bind_group(2, Some(binding), &[]);
                                pass.draw_indexed(lo..hi, 0, 0..1);
                                if matches!(image, DrawImage::External(id) if self.surface_targets.get(*id).is_none())
                                {
                                    work.live_draws += 1;
                                } else {
                                    work.repaints += 1;
                                }
                            }
                        }
                    }
                }
                mesh_compile::CompiledPainterStep::Surface { start, end } => {
                    if start < end {
                        self.surface_pipeline
                            .encode_range_with_depth(pass, start..end);
                        work.repaints += 1;
                    }
                }
                mesh_compile::CompiledPainterStep::BorderBeam { start, end } => {
                    if start < end {
                        self.border_beam_pipeline
                            .encode_range_with_depth(pass, start..end);
                        work.repaints += 1;
                    }
                }
                mesh_compile::CompiledPainterStep::Glyph { start, end } => {
                    if start < end {
                        self.glyph_pipeline.encode_range_with_depth(
                            pass,
                            &self.uniform_bind_group,
                            &self.glyph_bind_group,
                            start..end,
                        );
                        work.repaints += 1;
                    }
                }
            }
        }

        work
    }

    fn draw_main<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
        &'a self,
        pass: &mut P,
    ) -> UiWindowWork {
        if self.surface_instances.is_empty()
            && self.border_beam_instances.is_empty()
            && self.glyph_instances.is_empty()
        {
            return self.draw_main_range(pass, 0..self.draw_ranges.len());
        }
        let mut work = UiWindowWork::default();
        for &step in &self.painter_steps {
            match step {
                mesh_compile::CompiledPainterStep::Geometry { start, end } => {
                    let part = self.draw_geometry_index_slice(pass, start, end);
                    work.repaints += part.repaints;
                    work.composites += part.composites;
                    work.live_draws += part.live_draws;
                }
                mesh_compile::CompiledPainterStep::Surface { start, end } => {
                    self.surface_pipeline.encode_range(pass, start..end);
                    work.repaints += 1;
                }
                mesh_compile::CompiledPainterStep::BorderBeam { start, end } => {
                    self.border_beam_pipeline.encode_range(pass, start..end);
                    work.repaints += 1;
                }
                mesh_compile::CompiledPainterStep::Glyph { start, end } => {
                    self.glyph_pipeline.encode_range(
                        pass,
                        &self.uniform_bind_group,
                        &self.glyph_bind_group,
                        start..end,
                    );
                    work.repaints += 1;
                }
            }
        }
        work
    }

    fn draw_geometry_index_slice<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
        &'a self,
        pass: &mut P,
        start: u32,
        end: u32,
    ) -> UiWindowWork {
        let mut work = UiWindowWork::default();
        if self.num_indices == 0 || end <= start {
            return work;
        }
        if let (Some(vertex), Some(index)) = (&self.vertex_buffer, &self.index_buffer) {
            pass.set_pipeline(&self.pipeline_main);
            pass.set_bind_group(0, Some(&self.uniform_bind_group), &[]);
            pass.set_bind_group(1, Some(&self.glyph_bind_group), &[]);
            pass.set_bind_group(3, Some(&self.vertex_tables_bind_group), &[]);
            pass.set_bind_group(2, Some(&self.image_bind_group), &[]);
            pass.set_vertex_buffer(0, Some(vertex.slice(..)));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            for (range, image) in self.draw_ranges.iter().zip(&self.draw_images) {
                let lo = range.start.max(start);
                let hi = range.end.min(end);
                if hi <= lo {
                    continue;
                }
                let binding = match image {
                    DrawImage::Atlas => &self.image_bind_group,
                    DrawImage::Prepared(image) => &image.bind_group,
                    DrawImage::External(id) => {
                        let Some(binding) = self.resolve_image_bind_group(*id) else {
                            continue;
                        };
                        binding
                    }
                };
                let encoded = matches!(image, DrawImage::External(id)
                    if self.resolve_image_target(*id).is_some_and(|target|
                        target.encoding() != ExternalImageEncoding::LinearPremultiplied));
                pass.set_pipeline(if encoded {
                    &self.pipeline_external_srgb
                } else {
                    &self.pipeline_main
                });
                pass.set_bind_group(2, Some(binding), &[]);
                pass.draw_indexed(lo..hi, 0, 0..1);
                if matches!(image, DrawImage::External(id) if self.surface_targets.get(*id).is_none())
                {
                    work.live_draws += 1;
                } else {
                    work.repaints += 1;
                }
            }
        }
        work
    }

    fn draw_main_range<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
        &'a self,
        pass: &mut P,
        range_slice: Range<usize>,
    ) -> UiWindowWork {
        let mut work = UiWindowWork::default();
        if self.num_indices == 0 || range_slice.is_empty() {
            return work;
        }
        if let (Some(vertex), Some(index)) = (&self.vertex_buffer, &self.index_buffer) {
            pass.set_pipeline(&self.pipeline_main);
            pass.set_bind_group(0, Some(&self.uniform_bind_group), &[]);
            pass.set_bind_group(1, Some(&self.glyph_bind_group), &[]);
            pass.set_bind_group(3, Some(&self.vertex_tables_bind_group), &[]);
            pass.set_bind_group(2, Some(&self.image_bind_group), &[]);
            pass.set_vertex_buffer(0, Some(vertex.slice(..)));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            for (range, image) in self.draw_ranges[range_slice.clone()]
                .iter()
                .zip(&self.draw_images[range_slice])
            {
                let binding = match image {
                    DrawImage::Atlas => &self.image_bind_group,
                    DrawImage::Prepared(image) => &image.bind_group,
                    DrawImage::External(id) => {
                        let Some(binding) = self.resolve_image_bind_group(*id) else {
                            continue;
                        };
                        binding
                    }
                };
                // The ID can be registered/replaced after mesh upload. Representation
                // belongs to the live target, never to stale vertex data or a global flag.
                let encoded = matches!(image, DrawImage::External(id)
                    if self.resolve_image_target(*id).is_some_and(|target|
                        target.encoding() != ExternalImageEncoding::LinearPremultiplied));
                pass.set_pipeline(if encoded {
                    &self.pipeline_external_srgb
                } else {
                    &self.pipeline_main
                });
                pass.set_bind_group(2, Some(binding), &[]);
                pass.draw_indexed(range.clone(), 0, 0..1);
                if matches!(image, DrawImage::External(id) if self.surface_targets.get(*id).is_none())
                {
                    work.live_draws += 1;
                } else {
                    work.repaints += 1;
                }
            }
        }
        work
    }

    fn hash_static_segments(&self, segment_plans: &[RetainedSegmentPlan]) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mix = |hash: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *hash ^= u64::from(b);
                *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        mix(&mut hash, &(segment_plans.len() as u64).to_le_bytes());
        mix(&mut hash, &(self.uploaded_effect_params.len() as u64).to_le_bytes());
        for param in &self.uploaded_effect_params {
            mix(&mut hash, bytemuck::bytes_of(param));
        }
        // Reused composite steps also retain the live draw ranges.
        mix(&mut hash, &self.draw_ranges.len().to_le_bytes());
        for plan in segment_plans {
            mix(&mut hash, &plan.draw_indices.start.to_le_bytes());
            mix(&mut hash, &[u8::from(plan.opaque_clear)]);
            mix(&mut hash, &(plan.draw_indices.len() as u64).to_le_bytes());
            for draw_index in plan.draw_indices.clone() {
                match &self.draw_images[draw_index] {
                    DrawImage::Atlas => mix(&mut hash, &[0u8]),
                    DrawImage::External(id) => {
                        mix(&mut hash, &[1u8]);
                        mix(&mut hash, &id.raw().to_le_bytes());
                    }
                    DrawImage::Prepared(img) => {
                        mix(&mut hash, &[2u8]);
                        mix(&mut hash, &(Arc::as_ptr(img) as usize as u64).to_le_bytes());
                    }
                }
                let range = &self.draw_ranges[draw_index];
                mix(&mut hash, &((range.end - range.start) as u64).to_le_bytes());
                let start = range.start as usize;
                let end = (range.end as usize).min(self.uploaded_indices.len());
                for &vertex_idx in &self.uploaded_indices[start..end] {
                    if let Some(vertex) = self.uploaded_vertices.get(vertex_idx as usize) {
                        mix(&mut hash, bytemuck::bytes_of(vertex));
                    }
                }
            }
        }
        hash
    }

    fn draw_retained_composite<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> UiWindowWork {
        let mut work = UiWindowWork::default();
        for &step in self.retained_layer.steps() {
            match step {
                RetainedCompositeStep::BlitSegment {
                    segment_index,
                    opaque_replace,
                } => {
                    let Some(segment) = self.retained_layer.segment_target(segment_index) else {
                        continue;
                    };
                    pass.set_pipeline(if opaque_replace {
                        self.retained_layer.pipeline_replace()
                    } else {
                        self.retained_layer.pipeline_premultiplied()
                    });
                    pass.set_bind_group(0, &segment.bind_group, &[]);
                    pass.draw(0..3, 0..1);
                    work.composites += 1;
                }
                RetainedCompositeStep::LiveDrawRange { start, end } => {
                    let draws = self.draw_main_range(pass, start..end);
                    work.live_draws += draws.live_draws + draws.repaints;
                }
            }
        }
        work
    }

    fn draw_wireframe<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.primitive_ranges.is_empty() {
            return;
        }
        if let (Some(vertex), Some(index), Some(debug)) = (
            &self.vertex_buffer,
            &self.index_buffer,
            &self.debug_wireframe,
        ) {
            pass.set_pipeline(&debug.pipeline);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            let mut current_kind: Option<UiPrimitiveKind> = None;
            for range in &self.primitive_ranges {
                if current_kind != Some(range.kind) {
                    match range.kind {
                        UiPrimitiveKind::Fill => {
                            pass.set_bind_group(0, &debug.fill_bind_group, &[]);
                        }
                        UiPrimitiveKind::Stroke => {
                            pass.set_bind_group(0, &debug.stroke_bind_group, &[]);
                        }
                    }
                    current_kind = Some(range.kind);
                }
                let start = range.index_start;
                let end = range.index_start + range.index_count;
                pass.draw_indexed(start..end, 0, 0..1);
            }
        }
    }

    fn draw_wireframe_overlay<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.num_indices == 0 {
            return;
        }
        if let (Some(vertex), Some(index), Some(debug)) =
            (&self.vertex_buffer, &self.index_buffer, &self.debug_overlay)
        {
            pass.set_pipeline(&debug.pipeline);
            pass.set_bind_group(0, &debug.bind_group, &[]);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            pass.draw_indexed(0..self.num_indices, 0, 0..1);
        }
    }
}

#[inline]
fn effect_clamp_crop(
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
