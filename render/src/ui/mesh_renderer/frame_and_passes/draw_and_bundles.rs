//! 调试模式、RenderBundle 录制复用缓存与主通道/Early-Z/线框绘制编码。

use super::*;

impl UiMeshRenderer {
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
                &self.uniform_layout,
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
                &self.uniform_layout,
                &self.vertex_tables_layout,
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
    pub(in super::super) fn invalidate_render_bundle(&mut self) {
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

    pub(super) fn get_or_record_main_bundle(&self, early_z: bool) -> (Arc<wgpu::RenderBundle>, UiWindowWork) {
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
    pub(super) fn draw_main_early_z<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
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

    pub(super) fn draw_main<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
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

    pub(super) fn draw_geometry_index_slice<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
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

    pub(super) fn draw_main_range<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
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

    pub(super) fn hash_static_segments(&self, segment_plans: &[RetainedSegmentPlan]) -> u64 {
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

    pub(super) fn draw_retained_composite<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> UiWindowWork {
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

    pub(super) fn draw_wireframe<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.primitive_ranges.is_empty() {
            return;
        }
        if let (Some(vertex), Some(index), Some(debug)) = (
            &self.vertex_buffer,
            &self.index_buffer,
            &self.debug_wireframe,
        ) {
            pass.set_pipeline(&debug.pipeline);
            pass.set_bind_group(1, &self.uniform_bind_group, &[]);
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

    pub(super) fn draw_wireframe_overlay<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.num_indices == 0 {
            return;
        }
        if let (Some(vertex), Some(index), Some(debug)) =
            (&self.vertex_buffer, &self.index_buffer, &self.debug_overlay)
        {
            pass.set_pipeline(&debug.pipeline);
            pass.set_bind_group(0, &debug.bind_group, &[]);
            pass.set_bind_group(1, &self.uniform_bind_group, &[]);
            pass.set_bind_group(2, &self.vertex_tables_bind_group, &[]);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            pass.draw_indexed(0..self.num_indices, 0, 0..1);
        }
    }
}
