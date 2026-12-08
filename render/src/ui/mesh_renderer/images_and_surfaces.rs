//! UI 网格渲染器的外部图像批次、矢量图元与离屏表面渲染支持。

use super::*;

impl UiMeshRenderer {
    pub(super) fn prepare_image_batches(
        &mut self,
        ctx: &RenderContext,
        mesh: &UiMesh,
        vertices: &[GpuVertex],
        indices: &[u32],
    ) {
        self.draw_images.clear();
        self.draw_ranges.clear();
        self.vector_errors.clear();
        if mesh.paint_images.is_empty() {
            if !indices.is_empty() {
                self.draw_ranges.push(0..indices.len() as u32);
                self.draw_images.push(DrawImage::Atlas);
            }
            if let Some(vectors) = &mut self.vectors {
                vectors.clear_unused();
            }
            return;
        }
        if self.vectors.is_none()
            && mesh
                .paint_images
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
                Err(error) => {
                    if let super::super::vector::VectorGpuError::Resources(reason) = &error {
                        self.resource_error = Some(*reason);
                    }
                    self.vector_errors.push(error.to_string());
                    return;
                }
            }
        }
        let scale = ctx.surface_config().map_or(1.0, |c| {
            (c.width as f32 / self.logical_size.x).max(c.height as f32 / self.logical_size.y)
        });
        let mut prepared: HashMap<(u8, usize, u32, u32), Option<Arc<PreparedVector>>> =
            HashMap::new();
        // queue.write_texture is ordered before this one tracked submission. A frame
        // with dozens of thumbnails must not spend one in-flight slot per raster.
        let mut raster_batch: Option<FramePins> = None;
        let flush_rasters = |pins: FramePins| {
            let encoder = ctx
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("render.ui.raster-batch"),
                });
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .map(|_| ())
        };
        for (triangle, face) in indices.as_chunks::<3>().0.iter().enumerate() {
            let vertex = &vertices[face[0] as usize];
            let mut image = DrawImage::Atlas;
            if prepared_image_mode(vertex.mode) {
                let image_index = vertex.data[0] as usize;
                if let Some(PaintImage::External(id)) = mesh.paint_images.get(image_index) {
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
                    let key = match mesh.paint_images.get(image_index) {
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
                    let prepared_image = prepared
                        .entry(key)
                        .or_insert_with(|| {
                            let result = match mesh.paint_images.get(image_index) {
                                Some(PaintImage::Vector(geometry)) => raster_batch
                                    .take()
                                    .map(flush_rasters)
                                    .transpose()
                                    .map_err(super::super::vector::VectorGpuError::Resources)
                                    .and_then(|_| {
                                        self.vectors.as_mut().unwrap().prepare(
                                            ctx,
                                            geometry.clone(),
                                            width,
                                            height,
                                        )
                                    }),
                                Some(PaintImage::Raster {
                                    pixels,
                                    width,
                                    height,
                                }) => {
                                    if let Some(prepared) = self
                                        .vectors
                                        .as_mut()
                                        .unwrap()
                                        .cached_raster(pixels, *width, *height)
                                    {
                                        return Some(prepared);
                                    }
                                    let admission = if raster_batch.is_none() {
                                        ctx.device_resources()
                                            .allocation_transaction()
                                            .new_upload_frame()
                                            .map(|pins| raster_batch = Some(pins))
                                    } else {
                                        Ok(())
                                    };
                                    admission
                                        .map_err(super::super::vector::VectorGpuError::Resources)
                                        .and_then(|_| {
                                            self.vectors.as_mut().unwrap().upload_raster_batched(
                                                ctx,
                                                pixels.clone(),
                                                *width,
                                                *height,
                                                raster_batch.as_mut().unwrap(),
                                            )
                                        })
                                }
                                None | Some(PaintImage::External(_)) => {
                                    if self.vector_errors.len() < 16 {
                                        self.vector_errors
                                            .push("invalid frame image reference".into());
                                    }
                                    return None;
                                }
                            };
                            match result {
                                Ok(image) => Some(image),
                                Err(error) => {
                                    if let super::super::vector::VectorGpuError::Resources(reason) = &error
                                    {
                                        self.resource_error = Some(*reason);
                                    }
                                    if self.vector_errors.len() < 16 {
                                        self.vector_errors.push(error.to_string());
                                    }
                                    None
                                }
                            }
                        })
                        .clone();
                    // Failure is diagnosed, not sampled from an unrelated atlas.
                    let Some(prepared_image) = prepared_image else {
                        continue;
                    };
                    image = DrawImage::Prepared(prepared_image);
                }
            }
            let start = (triangle * 3) as u32;
            let same = self
                .draw_images
                .last()
                .is_some_and(|old| old.same_binding(&image));
            if same && self.draw_ranges.last().is_some_and(|r| r.end == start) {
                self.draw_ranges.last_mut().unwrap().end += 3;
            } else {
                self.draw_ranges.push(start..start + 3);
                self.draw_images.push(image);
            }
        }
        if let Some(pins) = raster_batch.take()
            && let Err(error) = flush_rasters(pins)
        {
            self.resource_error = Some(error);
            if self.vector_errors.len() < 16 {
                self.vector_errors.push(error.to_string());
            }
        }
        for error in &self.vector_errors {
            log::warn!("vector preparation: {error}");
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

    pub(super) fn resolve_image_target(&self, id: ExternalImageId) -> Option<&Arc<ExternalImageTarget>> {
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
                Err(super::super::vector::VectorGpuError::Resources(reason)) => return Err(reason),
                Err(error) => {
                    if self.vector_errors.len() < 16 {
                        self.vector_errors.push(error.to_string());
                    }
                    return Ok((draw_ranges, draw_images));
                }
            }
        }
        let mut prepared: HashMap<(u8, usize, u32, u32), Option<Arc<PreparedVector>>> =
            HashMap::new();
        let mut raster_batch: Option<FramePins> = None;
        let flush_rasters = |pins: FramePins| {
            let encoder = ctx
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("render.ui.surface.raster-batch"),
                });
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .map(|_| ())
        };
        for (triangle, face) in indices.as_chunks::<3>().0.iter().enumerate() {
            let vertex = &vertices[face[0] as usize];
            let mut image = DrawImage::Atlas;
            if prepared_image_mode(vertex.mode) {
                let image_index = vertex.data[0] as usize;
                if let Some(PaintImage::External(id)) = paint_images.get(image_index) {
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
                                Some(PaintImage::Vector(geometry)) => raster_batch
                                    .take()
                                    .map(flush_rasters)
                                    .transpose()
                                    .map_err(super::super::vector::VectorGpuError::Resources)
                                    .and_then(|_| {
                                        self.vectors.as_mut().unwrap().prepare(
                                            ctx,
                                            geometry.clone(),
                                            width,
                                            height,
                                        )
                                    }),
                                Some(PaintImage::Raster {
                                    pixels,
                                    width,
                                    height,
                                }) => {
                                    if let Some(prepared) = self
                                        .vectors
                                        .as_mut()
                                        .unwrap()
                                        .cached_raster(pixels, *width, *height)
                                    {
                                        return Some(prepared);
                                    }
                                    let admission = if raster_batch.is_none() {
                                        ctx.device_resources()
                                            .allocation_transaction()
                                            .new_upload_frame()
                                            .map(|pins| raster_batch = Some(pins))
                                    } else {
                                        Ok(())
                                    };
                                    admission
                                        .map_err(super::super::vector::VectorGpuError::Resources)
                                        .and_then(|_| {
                                            self.vectors.as_mut().unwrap().upload_raster_batched(
                                                ctx,
                                                pixels.clone(),
                                                *width,
                                                *height,
                                                raster_batch.as_mut().unwrap(),
                                            )
                                        })
                                }
                                None | Some(PaintImage::External(_)) => return None,
                            };
                            match result {
                                Ok(image) => Some(image),
                                Err(super::super::vector::VectorGpuError::Resources(reason)) => {
                                    resource_err = Some(reason);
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
            if same && draw_ranges.last().is_some_and(|r| r.end == start) {
                draw_ranges.last_mut().unwrap().end += 3;
            } else {
                draw_ranges.push(start..start + 3);
                draw_images.push(image);
            }
        }
        if let Some(pins) = raster_batch.take() {
            flush_rasters(pins)?;
        }
        Ok((draw_ranges, draw_images))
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
        let buffers = if mesh.indices.is_empty() {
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
            let vertex_lease = self.scope.allocate(
                ResourceClass::Geometry,
                std::mem::size_of_val(mesh.vertices.as_slice()) as u64,
            )?;
            let index_lease = self.scope.allocate(
                ResourceClass::Geometry,
                std::mem::size_of_val(mesh.indices.as_slice()) as u64,
            )?;
            pins.retain_resources(&[
                target_lease,
                &self.glyph_allocation,
                &self.image_allocation,
                &uniform_lease,
                &vertex_lease,
                &index_lease,
            ])?;
            let device = ctx.device();
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.surface.viewport"),
                contents: bytemuck::bytes_of(&viewport),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.ui.surface.viewport.binding"),
                layout: &self.uniform_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                }],
            });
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
            Some((binding, vertices, indices))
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
            );
            self.extra_surface_pipelines
                .insert(target_format, pipelines);
        }
        let (pipeline_main, pipeline_external_srgb) = if target_format == self.target_format {
            (&self.pipeline_main, &self.pipeline_external_srgb)
        } else {
            let (main, ext) = &self.extra_surface_pipelines[&target_format];
            (main, ext)
        };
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
            if let Some((binding, vertices, indices)) = &buffers {
                pass.set_pipeline(pipeline_main);
                pass.set_bind_group(0, binding, &[]);
                pass.set_bind_group(1, &self.glyph_bind_group, &[]);
                pass.set_bind_group(2, &self.image_bind_group, &[]);
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), IndexFormat::Uint32);
                for (range, image) in draw_ranges.iter().zip(&draw_images) {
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
                    pass.draw_indexed(range.clone(), 0, 0..1);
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
