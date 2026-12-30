//! UI 网格渲染器的外部图像批次、矢量图元与离屏表面渲染支持。

use super::*;

impl UiMeshRenderer {
    pub(super) fn prepare_image_batches(
        &mut self,
        ctx: &RenderContext,
        paint_images: &[cell_graphics::paint_image::PaintImage],
        vertices: &[GpuVertex],
        vertex_data: &[[f32; 4]],
        indices: &[u32],
        transparent_indices: &[u32],
        live_index_ranges: &[Range<u32>],
    ) {
        self.draw_images.clear();
        self.draw_ranges.clear();
        self.transparent_draw_images.clear();
        self.transparent_draw_ranges.clear();
        self.live_draw_mask.clear();
        self.vector_errors.clear();
        if paint_images.is_empty() {
            if !indices.is_empty() {
                self.draw_ranges.push(0..indices.len() as u32);
                self.draw_images.push(DrawImage::Atlas);
            }
            if !transparent_indices.is_empty() {
                self.transparent_draw_ranges
                    .push(0..transparent_indices.len() as u32);
                self.transparent_draw_images.push(DrawImage::Atlas);
            }
            if let Some(vectors) = &mut self.vectors {
                vectors.clear_unused();
            }
            self.apply_live_index_splits(live_index_ranges);
            return;
        }
        let scale = ctx.surface_config().map_or(1.0, |c| {
            (c.width as f32 / self.logical_size.x).max(c.height as f32 / self.logical_size.y)
        });
        let mut draw_ranges = std::mem::take(&mut self.draw_ranges);
        let mut draw_images = std::mem::take(&mut self.draw_images);
        let _ = self.collect_draw_image_batches(
            ctx,
            vertices,
            vertex_data,
            indices,
            paint_images,
            scale,
            "render.ui.raster-batch",
            false,
            &mut draw_ranges,
            &mut draw_images,
        );
        self.draw_ranges = draw_ranges;
        self.draw_images = draw_images;
        self.invalidate_render_bundle();
        if !transparent_indices.is_empty() {
            let mut t_ranges = std::mem::take(&mut self.transparent_draw_ranges);
            let mut t_images = std::mem::take(&mut self.transparent_draw_images);
            let _ = self.collect_draw_image_batches(
                ctx,
                vertices,
                vertex_data,
                transparent_indices,
                paint_images,
                scale,
                "render.ui.raster-batch",
                false,
                &mut t_ranges,
                &mut t_images,
            );
            self.transparent_draw_ranges = t_ranges;
            self.transparent_draw_images = t_images;
        }
        self.apply_live_index_splits(live_index_ranges);
        for error in &self.vector_errors {
            log::warn!("vector preparation: {error}");
        }
    }

    fn apply_live_index_splits(&mut self, live_index_ranges: &[Range<u32>]) {
        if live_index_ranges.is_empty() {
            self.live_draw_mask.resize(self.draw_ranges.len(), false);
            return;
        }
        let old_ranges = std::mem::take(&mut self.draw_ranges);
        let old_images = std::mem::take(&mut self.draw_images);
        let mut live_cursor = 0usize;
        for (range, image) in old_ranges.into_iter().zip(old_images) {
            let mut pos = range.start;
            let end = range.end;
            while live_cursor < live_index_ranges.len() && live_index_ranges[live_cursor].end <= pos
            {
                live_cursor += 1;
            }
            let mut scan = live_cursor;
            while pos < end {
                if scan < live_index_ranges.len() {
                    let live = &live_index_ranges[scan];
                    if live.start >= end {
                        self.draw_ranges.push(pos..end);
                        self.draw_images.push(image.clone());
                        self.live_draw_mask.push(false);
                        break;
                    }
                    if pos < live.start {
                        let static_end = live.start.min(end);
                        self.draw_ranges.push(pos..static_end);
                        self.draw_images.push(image.clone());
                        self.live_draw_mask.push(false);
                        pos = static_end;
                    }
                    if pos < end && pos < live.end {
                        let live_end = live.end.min(end);
                        self.draw_ranges.push(pos..live_end);
                        self.draw_images.push(image.clone());
                        self.live_draw_mask.push(true);
                        pos = live_end;
                    }
                    if pos >= live.end {
                        scan += 1;
                    }
                } else {
                    self.draw_ranges.push(pos..end);
                    self.draw_images.push(image.clone());
                    self.live_draw_mask.push(false);
                    break;
                }
            }
        }
    }

    /// GPU-owned images from external producers (3D viewports, pathtracer, thumbnails).
    pub fn external_images(&self) -> &ExternalImageRegistry {
        &self.external_images
    }

    pub fn external_images_mut(&mut self) -> &mut ExternalImageRegistry {
        &mut self.external_images
    }

    /// Dedicated GPU target pool for UI-owned offscreen surfaces and spatial UI targets.
    pub fn surface_targets(&self) -> &UiTargetPool {
        &self.surface_targets
    }

    pub fn surface_targets_mut(&mut self) -> &mut UiTargetPool {
        &mut self.surface_targets
    }

    /// Disjoint mutable borrow of external producer images alongside read-only UI surface targets.
    pub fn external_images_and_surface_targets(
        &mut self,
    ) -> (&mut ExternalImageRegistry, &UiTargetPool) {
        (&mut self.external_images, &self.surface_targets)
    }

    pub(super) fn resolve_image_target(
        &self,
        id: ExternalImageId,
    ) -> Option<&Arc<ExternalImageTarget>> {
        self.surface_targets
            .get(id)
            .or_else(|| self.external_images.get(id))
    }

    pub(super) fn resolve_image_bind_group(&self, id: ExternalImageId) -> Option<&wgpu::BindGroup> {
        self.surface_targets
            .bind_group(id)
            .or_else(|| self.external_images.bind_group(id))
    }

    pub(super) fn pin_image_target(
        &self,
        id: ExternalImageId,
        pins: &mut FramePins,
    ) -> Result<(), ResourceBudgetError> {
        if self.surface_targets.get(id).is_some() {
            self.surface_targets.pin_target(id, pins)
        } else {
            self.external_images.pin_image(id, pins)
        }
    }

    pub(in super::super) fn surface_format(&self) -> TextureFormat {
        self.target_format
    }

    pub(in super::super) fn surface_texture_versions(
        &self,
    ) -> (Option<TextureVersion>, Option<TextureVersion>) {
        (self.uploaded_font, self.uploaded_images)
    }

    fn prepare_draw_images_for_mesh(
        &mut self,
        ctx: &RenderContext,
        vertices: &[GpuVertex],
        vertex_data: &[[f32; 4]],
        indices: &[u32],
        paint_images: &[PaintImage],
        scale: f32,
    ) -> Result<(Vec<Range<u32>>, Vec<DrawImage>), ResourceBudgetError> {
        let mut draw_ranges: Vec<Range<u32>> = Vec::new();
        let mut draw_images: Vec<DrawImage> = Vec::new();
        if paint_images.is_empty() {
            if !indices.is_empty() {
                draw_ranges.push(0..indices.len() as u32);
                draw_images.push(DrawImage::Atlas);
            }
            return Ok((draw_ranges, draw_images));
        }
        self.collect_draw_image_batches(
            ctx,
            vertices,
            vertex_data,
            indices,
            paint_images,
            scale,
            "render.ui.surface.raster-batch",
            true,
            &mut draw_ranges,
            &mut draw_images,
        )?;
        Ok((draw_ranges, draw_images))
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_draw_image_batches(
        &mut self,
        ctx: &RenderContext,
        vertices: &[GpuVertex],
        vertex_data: &[[f32; 4]],
        indices: &[u32],
        paint_images: &[PaintImage],
        scale: f32,
        batch_label: &'static str,
        fail_fast_on_resource_error: bool,
        draw_ranges: &mut Vec<Range<u32>>,
        draw_images: &mut Vec<DrawImage>,
    ) -> Result<(), ResourceBudgetError> {
        if self.vectors.is_none()
            && paint_images
                .iter()
                .any(|image| !matches!(image, PaintImage::External(_)))
        {
            match VectorRenderer::with_consumer(
                ctx,
                &self.image_layout,
                &self.image_sampler,
                self.scope.consumer.clone(),
            ) {
                Ok(renderer) => self.vectors = Some(renderer),
                Err(super::super::vector::VectorGpuError::Resources(reason)) => {
                    if fail_fast_on_resource_error {
                        return Err(reason);
                    }
                    self.resource_error = Some(reason);
                    if self.vector_errors.len() < 16 {
                        self.vector_errors.push(reason.to_string());
                    }
                    return Ok(());
                }
                Err(error) => {
                    if self.vector_errors.len() < 16 {
                        self.vector_errors.push(error.to_string());
                    }
                    return Ok(());
                }
            }
        }
        let mut prepared: HashMap<(u8, usize, u32, u32), Option<Arc<PreparedVector>>> =
            HashMap::new();
        // queue.write_texture is ordered before this one tracked submission. A frame
        // with dozens of thumbnails must not spend one in-flight slot per raster.
        let mut raster_batch: Option<FramePins> = None;
        let flush_rasters = |pins: FramePins| {
            let encoder = ctx
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some(batch_label),
                });
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .map(|_| ())
        };
        for (triangle, face) in indices.as_chunks::<3>().0.iter().enumerate() {
            let vertex = &vertices[face[0] as usize];
            let mut image = DrawImage::Atlas;
            if prepared_image_mode(vertex.mode) {
                let image_index = vertex_data
                    .get(vertex.data_idx as usize)
                    .map_or(0.0, |d| d[0]) as usize;
                if let Some(PaintImage::External(id)) = paint_images.get(image_index) {
                    // Keep the ID even before the producer registers its first texture.
                    // The binding is resolved at draw time, independently of mesh uploads.
                    image = DrawImage::External(*id);
                } else {
                    let a = &vertices[face[0] as usize];
                    let b = &vertices[face[1] as usize];
                    let c = &vertices[face[2] as usize];
                    let uv1 = Vec2::new(b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]);
                    let uv2 = Vec2::new(c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]);
                    let p1 =
                        Vec2::new(b.position[0] - a.position[0], b.position[1] - a.position[1]);
                    let p2 =
                        Vec2::new(c.position[0] - a.position[0], c.position[1] - a.position[1]);
                    let det = uv1.x * uv2.y - uv1.y * uv2.x;
                    if !det.is_finite() || det.abs() < 1e-6 {
                        continue;
                    }
                    let width = (((p1 * uv2.y - p2 * uv1.y) / det).length() * scale - 0.001)
                        .ceil()
                        .max(1.0) as u32;
                    let height = (((p2 * uv1.x - p1 * uv2.x) / det).length() * scale - 0.001)
                        .ceil()
                        .max(1.0) as u32;
                    let key = match paint_images.get(image_index) {
                        Some(PaintImage::Vector(source)) => {
                            (1, Arc::as_ptr(source) as usize, width, height)
                        }
                        Some(PaintImage::Raster {
                            pixels,
                            width,
                            height,
                        }) => (
                            2,
                            Arc::as_ptr(pixels) as *const u8 as usize,
                            *width,
                            *height,
                        ),
                        None | Some(PaintImage::External(_)) => (0, image_index, width, height),
                    };
                    let mut resource_err = None;
                    let prepared_image = prepared
                        .entry(key)
                        .or_insert_with(|| {
                            let result = match paint_images.get(image_index) {
                                Some(PaintImage::Vector(geometry)) => {
                                    let Some(vectors) = self.vectors.as_mut() else {
                                        return None;
                                    };
                                    raster_batch
                                        .take()
                                        .map(flush_rasters)
                                        .transpose()
                                        .map_err(super::super::vector::VectorGpuError::Resources)
                                        .and_then(|_| {
                                            vectors.prepare(ctx, geometry.clone(), width, height)
                                        })
                                }
                                Some(PaintImage::Raster {
                                    pixels,
                                    width,
                                    height,
                                }) => {
                                    let Some(vectors) = self.vectors.as_mut() else {
                                        return None;
                                    };
                                    if let Some(prepared) =
                                        vectors.cached_raster(pixels, *width, *height)
                                    {
                                        return Some(prepared);
                                    }
                                    let pins_result = match raster_batch.as_mut() {
                                        Some(pins) => Ok(pins),
                                        None => ctx
                                            .device_resources()
                                            .allocation_transaction()
                                            .new_upload_frame()
                                            .map(|pins| raster_batch.insert(pins)),
                                    };
                                    pins_result
                                        .map_err(super::super::vector::VectorGpuError::Resources)
                                        .and_then(|pins| {
                                            vectors.upload_raster_batched(
                                                ctx,
                                                pixels.clone(),
                                                *width,
                                                *height,
                                                pins,
                                            )
                                        })
                                }
                                None | Some(PaintImage::External(_)) => {
                                    if !fail_fast_on_resource_error && self.vector_errors.len() < 16
                                    {
                                        self.vector_errors
                                            .push("invalid frame image reference".into());
                                    }
                                    return None;
                                }
                            };
                            match result {
                                Ok(image) => Some(image),
                                Err(super::super::vector::VectorGpuError::Resources(reason)) => {
                                    if fail_fast_on_resource_error {
                                        resource_err = Some(reason);
                                    } else {
                                        self.resource_error = Some(reason);
                                        if self.vector_errors.len() < 16 {
                                            self.vector_errors.push(reason.to_string());
                                        }
                                    }
                                    None
                                }
                                Err(error) => {
                                    if self.vector_errors.len() < 16 {
                                        self.vector_errors.push(error.to_string());
                                    }
                                    None
                                }
                            }
                        })
                        .clone();
                    if let Some(reason) = resource_err {
                        return Err(reason);
                    }
                    // Failure is diagnosed, not sampled from an unrelated atlas.
                    let Some(prepared_image) = prepared_image else {
                        continue;
                    };
                    image = DrawImage::Prepared(prepared_image);
                }
            }
            let start = (triangle * 3) as u32;
            let same = draw_images
                .last()
                .is_some_and(|old| old.same_binding(&image));
            if same && let Some(last) = draw_ranges.last_mut().filter(|r| r.end == start) {
                last.end += 3;
            } else {
                draw_ranges.push(start..start + 3);
                draw_images.push(image);
            }
        }
        if let Some(pins) = raster_batch.take()
            && let Err(error) = flush_rasters(pins)
        {
            if fail_fast_on_resource_error {
                return Err(error);
            }
            self.resource_error = Some(error);
            if self.vector_errors.len() < 16 {
                self.vector_errors.push(error.to_string());
            }
        }
        Ok(())
    }

    /// Share the window's prepared atlas and pipeline, with an immutable viewport
    /// and independent geometry for every encoded surface.
    pub(in super::super) fn encode_surface_mesh(
        &mut self,
        ctx: &RenderContext,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        target: &ExternalImageTarget,
        logical_size: Vec2,
        mesh: CompiledUiMesh,
        paint_images: &[PaintImage],
    ) -> Result<(), ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let target_lease = target
            .allocation()
            .ok_or(ResourceBudgetError::WrongDomain)?;
        let (phys_w, phys_h) = target.size();
        let scale = (phys_w as f32 / logical_size.x.max(1.0))
            .max(phys_h as f32 / logical_size.y.max(1.0))
            .max(1.0);
        let (draw_ranges, draw_images) = self.prepare_draw_images_for_mesh(
            ctx,
            &mesh.vertices,
            &mesh.vertex_data,
            &mesh.indices,
            paint_images,
            scale,
        )?;
        for image in &draw_images {
            match image {
                DrawImage::Atlas => {}
                DrawImage::Prepared(prepared) => prepared.pin_frame(pins)?,
                DrawImage::External(id) => self.pin_image_target(*id, pins)?,
            }
        }
        let has_glyphs = !mesh.glyph_instances.is_empty();
        let buffers = if mesh.indices.is_empty() && !has_glyphs {
            pins.retain_resource(target_lease)?;
            None
        } else {
            let output_needs_srgb = !target.format().is_srgb();
            let viewport = ScreenUniform {
                size: [logical_size.x, logical_size.y],
                output_encoding: [u8::from(output_needs_srgb) as f32, 0.0],
                translation: [0.0; 2],
                _padding: [0.0; 2],
            };
            let uniform_lease = self.scope.allocate(
                ResourceClass::PipelineAuxiliary,
                std::mem::size_of_val(&viewport) as u64,
            )?;
            let vertex_lease = if !mesh.vertices.is_empty() {
                Some(self.scope.allocate(
                    ResourceClass::Geometry,
                    std::mem::size_of_val(mesh.vertices.as_slice()) as u64,
                )?)
            } else {
                None
            };
            let index_lease = if !mesh.indices.is_empty() {
                Some(self.scope.allocate(
                    ResourceClass::Geometry,
                    std::mem::size_of_val(mesh.indices.as_slice()) as u64,
                )?)
            } else {
                None
            };
            pins.retain_resources(&[
                target_lease,
                &self.glyph_allocation,
                &self.image_allocation,
                &uniform_lease,
            ])?;
            if let Some(lease) = &vertex_lease {
                pins.retain_resource(lease)?;
            }
            if let Some(lease) = &index_lease {
                pins.retain_resource(lease)?;
            }
            let device = ctx.device();
            let owned_effect_view = if mesh.effect_params.is_empty() {
                None
            } else {
                let (ew, eh, padded) = super::setup_and_uploads::pack_effect_params_texture(&mesh.effect_params);
                let lease = self
                    .scope
                    .allocate(ResourceClass::Texture, u64::from(ew) * u64::from(eh) * 16)?;
                pins.retain_resource(&lease)?;
                let tex = device.create_texture(&TextureDescriptor {
                    label: Some("render.ui.surface.effect_params"),
                    size: wgpu::Extent3d {
                        width: ew,
                        height: eh,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: TextureFormat::Rgba32Float,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                ctx.queue().write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    bytemuck::cast_slice(&padded),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(ew * 16),
                        rows_per_image: Some(eh),
                    },
                    wgpu::Extent3d {
                        width: ew,
                        height: eh,
                        depth_or_array_layers: 1,
                    },
                );
                Some((tex.create_view(&TextureViewDescriptor::default()), lease))
            };
            let effect_view = owned_effect_view
                .as_ref()
                .map_or(&self.effect_params_view, |(view, _)| view);
            if owned_effect_view.is_none() {
                pins.retain_resource(&self.effect_params_allocation)?;
            }
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.surface.viewport"),
                contents: bytemuck::bytes_of(&viewport),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let transform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.surface.transforms"),
                contents: bytemuck::cast_slice(if mesh.transform_slots.is_empty() {
                    &[cell_graphics::UiTransformSlot::IDENTITY][..]
                } else {
                    &mesh.transform_slots[..]
                }),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let clips_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.surface.vertex_clips"),
                contents: bytemuck::cast_slice(if mesh.vertex_clips.is_empty() {
                    &[UiVertexClip::UNCLIPPED][..]
                } else {
                    &mesh.vertex_clips[..]
                }),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let data_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.surface.vertex_data"),
                contents: bytemuck::cast_slice(if mesh.vertex_data.is_empty() {
                    &[[0.0f32; 4]][..]
                } else {
                    &mesh.vertex_data[..]
                }),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.ui.surface.viewport.binding"),
                layout: &self.uniform_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(effect_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: transform_buf.as_entire_binding(),
                    },
                ],
            });
            let vertex_tables_binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.ui.surface.vertex_tables.binding"),
                layout: &self.vertex_tables_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: clips_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: data_buf.as_entire_binding(),
                    },
                ],
            });
            let geom_buffers = if !mesh.indices.is_empty() {
                let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("render.ui.surface.vertices"),
                    contents: bytemuck::cast_slice(&mesh.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("render.ui.surface.indices"),
                    contents: bytemuck::cast_slice(&mesh.indices),
                    usage: wgpu::BufferUsages::INDEX,
                });
                Some((vertices, indices))
            } else {
                None
            };
            Some((binding, vertex_tables_binding, geom_buffers))
        };
        let target_format = target.format();
        if target_format != self.target_format
            && !self.extra_surface_pipelines.contains_key(&target_format)
        {
            let pipelines = create_ui_pipelines(
                ctx.device(),
                &self.ui_shader,
                &self.ui_pipeline_layout,
                target_format,
                ctx.pipeline_cache(),
            );
            let _ = ctx.persist_pipeline_cache();
            self.extra_surface_pipelines
                .insert(target_format, pipelines);
        }
        let has_surfaces = !mesh.surface_instances.is_empty();
        let has_beams = !mesh.border_beam_instances.is_empty();
        let surface_transform_buf = if has_surfaces && !mesh.transform_slots.is_empty() {
            Some(ctx.device().create_buffer_init(
                &wgpu::util::BufferInitDescriptor {
                    label: Some("render.ui.surface.transient.transforms"),
                    contents: bytemuck::cast_slice(&mesh.transform_slots),
                    usage: wgpu::BufferUsages::STORAGE,
                },
            ))
        } else {
            None
        };
        let offscreen_surface_bg = if has_surfaces {
            let offscreen_surface = self
                .offscreen_surface_pipelines
                .entry(target_format)
                .or_insert_with(|| {
                    crate::ui::surface::SurfacePipeline::new_with_cache(
                        ctx.device(),
                        target_format,
                        ctx.pipeline_cache(),
                    )
                });
            offscreen_surface.create_transient_bind_group(
                ctx.device(),
                [logical_size.x, logical_size.y],
                scale,
                0.0,
                [0.0, 0.0],
                false,
                &mesh.surface_instances,
                &mesh.surface_clips,
                &mesh.surface_depths,
                &mesh.surface_transform_ids,
                surface_transform_buf.as_ref(),
            )
        } else {
            None
        };
        let offscreen_beam_bg = if has_beams {
            let offscreen_beam = self
                .offscreen_border_beam_pipelines
                .entry(target_format)
                .or_insert_with(|| {
                    crate::ui::surface::BorderBeamPipeline::new_with_cache(
                        ctx.device(),
                        target_format,
                        ctx.pipeline_cache(),
                    )
                });
            offscreen_beam.create_transient_bind_group(
                ctx.device(),
                cell_graphics::SurfaceGlobals {
                    viewport: [
                        logical_size.x.max(1.0),
                        logical_size.y.max(1.0),
                        scale.max(1.0),
                        0.0,
                    ],
                    flags: [
                        if target_format.is_srgb() { 2.0 } else { 1.0 },
                        0.0,
                        0.0,
                        0.0,
                    ],
                },
                &mesh.border_beam_instances,
                &mesh.border_beam_depths,
            )
        } else {
            None
        };
        let offscreen_glyph_bg = if has_glyphs {
            let offscreen_glyph = self
                .offscreen_glyph_pipelines
                .entry(target_format)
                .or_insert_with(|| {
                    crate::ui::glyph_pipeline::GlyphPipeline::new_with_cache(
                        ctx.device(),
                        target_format,
                        &self.uniform_layout,
                        &self.glyph_layout,
                        ctx.pipeline_cache(),
                    )
                });
            offscreen_glyph.create_transient_storage_bind_group(
                ctx.device(),
                &mesh.glyph_instances,
                &mesh.glyph_clips,
                &mesh.glyph_depths,
            )
        } else {
            None
        };
        let (pipeline_main, pipeline_external_srgb) = if target_format == self.target_format {
            (&self.pipeline_main, &self.pipeline_external_srgb)
        } else {
            let (main, ext) = &self.extra_surface_pipelines[&target_format];
            (main, ext)
        };
        let offscreen_surface = if has_surfaces {
            self.offscreen_surface_pipelines.get(&target_format)
        } else {
            None
        };
        let offscreen_beam = if has_beams {
            self.offscreen_border_beam_pipelines.get(&target_format)
        } else {
            None
        };
        let offscreen_glyph = if has_glyphs {
            self.offscreen_glyph_pipelines.get(&target_format)
        } else {
            None
        };
        let beam_instance_count = mesh.border_beam_instances.len() as u32;
        let glyph_instance_count = mesh.glyph_instances.len() as u32;
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("render.ui.surface"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.render_view(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let draw_geometry_slice =
                |pass: &mut wgpu::RenderPass<'_>, slice_start: u32, slice_end: u32| {
                    let Some((binding, vertex_tables_binding, Some((vertices, indices)))) = &buffers else {
                        return;
                    };
                    if slice_start >= slice_end {
                        return;
                    }
                    pass.set_pipeline(pipeline_main);
                    pass.set_bind_group(0, binding, &[]);
                    pass.set_bind_group(1, &self.glyph_bind_group, &[]);
                    pass.set_bind_group(2, &self.image_bind_group, &[]);
                    pass.set_bind_group(3, vertex_tables_binding, &[]);
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    pass.set_index_buffer(indices.slice(..), IndexFormat::Uint32);
                    for (range, image) in draw_ranges.iter().zip(&draw_images) {
                        let lo = range.start.max(slice_start);
                        let hi = range.end.min(slice_end);
                        if lo >= hi {
                            continue;
                        }
                        let (bind_group, encoded) = match image {
                            DrawImage::Atlas => (&self.image_bind_group, false),
                            DrawImage::Prepared(prepared) => (&prepared.bind_group, false),
                            DrawImage::External(id) => {
                                let Some(bind_group) = self.resolve_image_bind_group(*id) else {
                                    continue;
                                };
                                let encoded = self.resolve_image_target(*id).is_some_and(|t| {
                                    t.encoding() != ExternalImageEncoding::LinearPremultiplied
                                });
                                (bind_group, encoded)
                            }
                        };
                        pass.set_pipeline(if encoded {
                            pipeline_external_srgb
                        } else {
                            pipeline_main
                        });
                        pass.set_bind_group(2, bind_group, &[]);
                        pass.draw_indexed(lo..hi, 0, 0..1);
                    }
                };
            if !has_surfaces && !has_beams && !has_glyphs {
                if !mesh.indices.is_empty() {
                    draw_geometry_slice(&mut pass, 0, mesh.indices.len() as u32);
                }
            } else {
                for &step in &mesh.painter_steps {
                    match step {
                        super::mesh_compile::CompiledPainterStep::Geometry { start, end } => {
                            draw_geometry_slice(&mut pass, start, end);
                        }
                        super::mesh_compile::CompiledPainterStep::Surface { start, end } => {
                            if start < end {
                                if let (Some(sp), Some(bg)) =
                                    (offscreen_surface, offscreen_surface_bg.as_ref())
                                {
                                    sp.draw_range_with_bind_group(&mut pass, bg, start..end);
                                }
                            }
                        }
                        super::mesh_compile::CompiledPainterStep::BorderBeam { start, end } => {
                            if start < end {
                                if let (Some(bp), Some(bg)) =
                                    (offscreen_beam, offscreen_beam_bg.as_ref())
                                {
                                    bp.draw_range_with_bind_group(
                                        &mut pass,
                                        bg,
                                        beam_instance_count,
                                        start..end,
                                    );
                                }
                            }
                        }
                        super::mesh_compile::CompiledPainterStep::Glyph { start, end } => {
                            if start < end {
                                if let (Some(gp), Some(bg), Some((binding, _, _))) =
                                    (offscreen_glyph, offscreen_glyph_bg.as_ref(), &buffers)
                                {
                                    gp.draw_range_with_bind_group(
                                        &mut pass,
                                        binding,
                                        &self.glyph_bind_group,
                                        bg,
                                        glyph_instance_count,
                                        start..end,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        if target.mip_level_count() > 1 {
            self.mipmap_generator
                .encode_mipmaps(ctx.device(), encoder, target);
        }
        Ok(())
    }

    pub(super) fn image_available(&self, image: &DrawImage) -> bool {
        match image {
            DrawImage::External(id) => self.resolve_image_target(*id).is_some(),
            _ => true,
        }
    }
}
