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
            || self.debug_mode != UiDebugMode::Normal
            || self.num_indices == 0
            || self.vertex_buffer.is_none()
            || self.index_buffer.is_none()
        {
            self.retained_layer.clear_frame_activation();
            return Ok(false);
        }

        let mut segment_plans: Vec<RetainedSegmentPlan> = Vec::new();
        let mut steps: Vec<RetainedCompositeStep> = Vec::new();
        let mut surface_bindings = Vec::new();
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
                    &mut segment_plans,
                    &mut steps,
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
            &mut segment_plans,
            &mut steps,
        );

        if segment_plans.is_empty() || segment_plans.len() > MAX_RETAINED_SEGMENTS {
            self.retained_layer.clear_frame_activation();
            return Ok(false);
        }

        let key = RetainedUiKey::new(
            self.hash_static_segments(&segment_plans),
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

        let bake_plans = self.retained_layer.begin_prepare(
            ctx.device(),
            &self.scope,
            pins,
            key,
            surface_bindings,
            segment_plans,
            steps,
        )?;
        if let Some(plans) = bake_plans {
            let encoded_clear = self.surface_encoded_clear_color(clear_color);
            let mut baked_draws = 0;
            for (seg_index, plan) in plans.iter().enumerate() {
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

    /// Same entry point with actual normal-mode draw counts. A report describes
    /// encoding only; the host publishes it only after a successful presentation.
    pub fn encode_to_view_with_work(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &TextureView,
        clear_color: Color,
        grid: Option<&UiGridRenderer>,
    ) -> Option<UiWindowWork> {
        let mut work = None;
        let post_process_target = if self.debug_mode == UiDebugMode::Normal {
            self.post_process.scene_target_view()
        } else {
            None
        };
        let ui_target_view = post_process_target.unwrap_or(view);
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("render.ui.pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: ui_target_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.surface_encoded_clear_color(clear_color)),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            if let Some(grid_renderer) = grid {
                grid_renderer.draw(&mut pass);
            }

            match self.debug_mode {
                UiDebugMode::Normal => {
                    let mut draws = if grid.is_none() && self.retained_layer.is_active_for_frame() {
                        self.draw_retained_composite(&mut pass)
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

    fn draw_main<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> UiWindowWork {
        self.draw_main_range(pass, 0..self.draw_ranges.len())
    }

    fn draw_main_range<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        range_slice: Range<usize>,
    ) -> UiWindowWork {
        let mut work = UiWindowWork::default();
        if self.num_indices == 0 || range_slice.is_empty() {
            return work;
        }
        if let (Some(vertex), Some(index)) = (&self.vertex_buffer, &self.index_buffer) {
            pass.set_pipeline(&self.pipeline_main);
            pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            pass.set_bind_group(1, &self.glyph_bind_group, &[]);
            pass.set_bind_group(2, &self.image_bind_group, &[]);
            pass.set_vertex_buffer(0, vertex.slice(..));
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
                pass.set_bind_group(2, binding, &[]);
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
