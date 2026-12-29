//! 字体/图片图集上传与 UI 网格/特效参数缓冲同步。

use super::*;

impl UiMeshRenderer {
    pub fn update_font_atlas(&mut self, ctx: &RenderContext, atlas: &SharedFontAtlas) {
        if let Err(error) = self.try_update_font_atlas(ctx, atlas) {
            self.resource_error = Some(error);
        }
    }

    pub fn try_update_font_atlas(
        &mut self,
        ctx: &RenderContext,
        atlas: &SharedFontAtlas,
    ) -> Result<(), ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let mut atlas_ref = atlas.borrow_mut();
        let (width, height) = atlas_ref.texture_dimensions();
        let needs_resize = self.glyph_size != (width, height);
        if !needs_resize && self.uploaded_font == Some(atlas_ref.texture_version()) {
            return Ok(());
        }
        let allocation = if needs_resize {
            Some(self.scope.allocate(
                ResourceClass::Texture,
                u64::from(width.max(1)) * u64::from(height.max(1)),
            )?)
        } else {
            None
        };
        let domain = self.scope.domain.clone();
        let transaction = domain.allocation_transaction();
        let mut pins = transaction.new_upload_frame()?;
        pins.retain_resource(allocation.as_ref().unwrap_or(&self.glyph_allocation))?;
        let dirty_region = atlas_ref.take_dirty_region_since(if needs_resize {
            None
        } else {
            self.uploaded_font
        });

        if needs_resize {
            self.glyph_texture = ctx.device().create_texture(&TextureDescriptor {
                label: Some("render.ui.glyph.texture"),
                size: wgpu::Extent3d {
                    width: width.max(1),
                    height: height.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::R8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.glyph_view = self
                .glyph_texture
                .create_view(&TextureViewDescriptor::default());
            self.invalidate_render_bundle();
            self.glyph_bind_group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.ui.glyph.bindgroup"),
                layout: &self.glyph_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.glyph_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.glyph_sampler),
                    },
                ],
            });
            self.glyph_size = (width, height);
            if let Some(alloc) = allocation {
                self.glyph_allocation = alloc;
            }
        }

        if let Some(region) = dirty_region {
            let (data, bytes_per_row) =
                atlas_region_bytes(atlas_ref.texture_data(), width, 1, region);
            if !data.is_empty() {
                self.atlas_upload_bytes = self.atlas_upload_bytes.saturating_add(data.len() as u64);
                ctx.queue().write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.glyph_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: region.x,
                            y: region.y,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(region.height),
                    },
                    wgpu::Extent3d {
                        width: region.width.max(1),
                        height: region.height.max(1),
                        depth_or_array_layers: 1,
                    },
                );
            }
            let encoder = ctx
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("render.ui.atlas-upload"),
                });
            transaction.submit_tracked(encoder.finish(), pins)?;
            self.uploaded_font = Some(atlas_ref.texture_version());
        }
        Ok(())
    }

    pub fn update_image_atlas(&mut self, ctx: &RenderContext, atlas: &SharedImageAtlas) {
        if let Err(error) = self.try_update_image_atlas(ctx, atlas) {
            self.resource_error = Some(error);
        }
    }

    pub fn try_update_image_atlas(
        &mut self,
        ctx: &RenderContext,
        atlas: &SharedImageAtlas,
    ) -> Result<(), ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let mut atlas_ref = atlas.borrow_mut();
        let (width, height) = atlas_ref.texture_dimensions();
        let needs_resize = self.image_size != (width, height);
        if !needs_resize && self.uploaded_images == Some(atlas_ref.texture_version()) {
            return Ok(());
        }
        let allocation = if needs_resize {
            Some(self.scope.allocate(
                ResourceClass::Texture,
                u64::from(width.max(1)) * u64::from(height.max(1)) * 4,
            )?)
        } else {
            None
        };
        let domain = self.scope.domain.clone();
        let transaction = domain.allocation_transaction();
        let mut pins = transaction.new_upload_frame()?;
        pins.retain_resource(allocation.as_ref().unwrap_or(&self.image_allocation))?;
        let dirty_region = atlas_ref.take_dirty_region_since(if needs_resize {
            None
        } else {
            self.uploaded_images
        });

        if needs_resize {
            self.image_texture = ctx.device().create_texture(&TextureDescriptor {
                label: Some("render.ui.image.texture"),
                size: wgpu::Extent3d {
                    width: width.max(1),
                    height: height.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8UnormSrgb,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.image_view = self
                .image_texture
                .create_view(&TextureViewDescriptor::default());
            self.invalidate_render_bundle();
            self.image_bind_group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.ui.image.bindgroup"),
                layout: &self.image_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.image_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.image_sampler),
                    },
                ],
            });
            self.image_size = (width, height);
            if let Some(alloc) = allocation {
                self.image_allocation = alloc;
            }
        }

        if let Some(region) = dirty_region {
            let (data, bytes_per_row) =
                atlas_region_bytes(atlas_ref.texture_data(), width, 4, region);
            if !data.is_empty() {
                self.atlas_upload_bytes = self.atlas_upload_bytes.saturating_add(data.len() as u64);
                ctx.queue().write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.image_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: region.x,
                            y: region.y,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(region.height.max(1)),
                    },
                    wgpu::Extent3d {
                        width: region.width.max(1),
                        height: region.height.max(1),
                        depth_or_array_layers: 1,
                    },
                );
            }
            let encoder = ctx
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("render.ui.atlas-upload"),
                });
            transaction.submit_tracked(encoder.finish(), pins)?;
            self.uploaded_images = Some(atlas_ref.texture_version());
        }
        Ok(())
    }

    pub fn upload_mesh(&mut self, ctx: &RenderContext, mesh: &UiMesh) {
        if let Err(error) = self.try_upload_mesh(ctx, mesh) {
            self.resource_error = Some(error);
        }
    }
    pub fn try_upload_mesh(
        &mut self,
        ctx: &RenderContext,
        mesh: &UiMesh,
    ) -> Result<(), ResourceBudgetError> {
        self.try_upload_mesh_with_overlay(ctx, mesh, None)
    }

    pub fn try_upload_mesh_with_overlay(
        &mut self,
        ctx: &RenderContext,
        mesh: &UiMesh,
        overlay: Option<&UiMesh>,
    ) -> Result<(), ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let overlay = overlay
            .filter(|overlay| !overlay.is_empty() || !overlay.post_process.effects.is_empty());
        if let Some(overlay) = overlay {
            if !overlay.post_process.effects.is_empty() {
                let mut merged = mesh.post_process.clone();
                merged.merge(&overlay.post_process);
                self.post_process.sync_from_mesh(&merged);
            } else {
                self.post_process.sync_from_mesh(&mesh.post_process);
            }
        } else {
            self.post_process.sync_from_mesh(&mesh.post_process);
        }
        let overlay_empty = overlay.is_none_or(UiMesh::is_empty);
        if mesh.vertices.is_empty()
            && mesh.indices.is_empty()
            && mesh.glyphs.is_empty()
            && mesh.surfaces.is_empty()
            && overlay_empty
        {
            self.post_process.clear_mesh_effects();
            self.draw_images.clear();
            self.vector_errors.clear();
            if let Some(vectors) = &mut self.vectors {
                vectors.clear_unused();
            }
            self.num_vertices = 0;
            self.num_indices = 0;
            self.mesh_content_revision = self.mesh_content_revision.wrapping_add(1);
            self.invalidate_render_bundle();
            self.primitive_ranges.clear();
            self.draw_ranges.clear();
            self.transparent_draw_ranges.clear();
            self.transparent_draw_images.clear();
            self.live_draw_mask.clear();
            self.filter_layers.clear();
            self.backdrop_requests.clear();
            self.effect_steps.clear();
            self.effect_segments.clear();
            self.surface_instances.clear();
            self.surface_clips.clear();
            self.surface_depths.clear();
            self.border_beam_instances.clear();
            self.border_beam_depths.clear();
            self.glyph_instances.clear();
            self.glyph_clips.clear();
            self.glyph_depths.clear();
            self.num_opaque_indices = 0;
            self.num_transparent_indices = 0;
            self.early_z_stats = mesh_compile::EarlyZStats::default();
            self.painter_steps.clear();
            self.transparent_painter_steps.clear();
            self.paint_range_count = 0;
            self.mesh_upload_bytes = 0;
            self.resource_error = None;
            return Ok(());
        }

        let mut compiled = std::mem::take(&mut self.compile_scratch);
        match overlay {
            Some(overlay) => compile_ui_mesh_pair_into(mesh, overlay, &mut compiled),
            None => compile_ui_mesh_into(mesh, &mut compiled),
        }
        let result = (|| -> Result<(), ResourceBudgetError> {
            let combined_images: std::borrow::Cow<'_, [cell_graphics::paint_image::PaintImage]> =
                match overlay {
                    Some(overlay) if !overlay.paint_images.is_empty() => {
                        let mut all = Vec::with_capacity(
                            mesh.paint_images.len() + overlay.paint_images.len(),
                        );
                        all.extend_from_slice(&mesh.paint_images);
                        all.extend_from_slice(&overlay.paint_images);
                        std::borrow::Cow::Owned(all)
                    }
                    _ => std::borrow::Cow::Borrowed(&mesh.paint_images),
                };
            let vertices = &compiled.vertices;
            let indices = &compiled.indices;
            let effect_params = &compiled.effect_params;
            let filter_layers = &compiled.filter_layers;
            let backdrop_requests = &compiled.backdrop_requests;
            let effect_steps = &compiled.effect_steps;
            // Admit both growth allocations before either old buffer or painter plan is mutated.
            let vertex_bytes = std::mem::size_of_val(vertices.as_slice()) as u64;
            let index_bytes = std::mem::size_of_val(indices.as_slice()) as u64;
            let vertex_allocation = if vertex_bytes > self.vertex_buffer_capacity {
                Some(
                    self.scope
                        .allocate(ResourceClass::Geometry, buffer_capacity(vertex_bytes))?,
                )
            } else {
                None
            };
            let index_allocation = if index_bytes > self.index_buffer_capacity {
                Some(
                    self.scope
                        .allocate(ResourceClass::Geometry, buffer_capacity(index_bytes))?,
                )
            } else {
                None
            };

            let old_images = std::mem::take(&mut self.draw_images);
            let old_ranges = std::mem::take(&mut self.draw_ranges);
            let old_transparent_images = std::mem::take(&mut self.transparent_draw_images);
            let old_transparent_ranges = std::mem::take(&mut self.transparent_draw_ranges);
            let old_live_mask = std::mem::take(&mut self.live_draw_mask);
            self.resource_error = None;
            self.prepare_image_batches(
                ctx,
                combined_images.as_ref(),
                vertices,
                &compiled.vertex_data,
                indices,
                &compiled.transparent_indices,
                &compiled.live_index_ranges,
            );
            if let Some(error) = self.resource_error {
                self.draw_images = old_images;
                self.draw_ranges = old_ranges;
                self.transparent_draw_images = old_transparent_images;
                self.transparent_draw_ranges = old_transparent_ranges;
                self.live_draw_mask = old_live_mask;
                return Err(error);
            }
            let effects_changed = *effect_params != self.uploaded_effect_params;
            let steps_changed = *effect_steps != self.effect_steps
                || *filter_layers != self.filter_layers
                || *backdrop_requests != self.backdrop_requests;
            let surfaces_changed = compiled.surface_instances != self.surface_instances
                || compiled.surface_clips != self.surface_clips
                || compiled.surface_depths != self.surface_depths
                || compiled.border_beam_instances != self.border_beam_instances
                || compiled.border_beam_depths != self.border_beam_depths
                || compiled.glyph_instances != self.glyph_instances
                || compiled.glyph_clips != self.glyph_clips
                || compiled.glyph_depths != self.glyph_depths
                || compiled.painter_steps != self.painter_steps
                || compiled.transparent_painter_steps != self.transparent_painter_steps;
            if *vertices == self.uploaded_vertices
                && *indices == self.uploaded_indices
                && !effects_changed
                && !steps_changed
                && !surfaces_changed
            {
                // An empty frame disables drawing without discarding resident buffers. Restoring
                // those same bytes must restore their active counts even though no upload is needed.
                self.num_vertices = vertices.len() as u32;
                self.num_indices = indices.len() as u32;
                self.num_opaque_indices = compiled.opaque_indices.len() as u32;
                self.num_transparent_indices = compiled.transparent_indices.len() as u32;
                self.early_z_stats = compiled.early_z_stats;
                // Re-submitting an equivalent projection (e.g. a camera-only update)
                // must not evict the static UI. Geometry equality alone is insufficient:
                // identical vertex bytes can refer to different images in the paint list.
                let same_batches = old_ranges == self.draw_ranges
                    && old_images.len() == self.draw_images.len()
                    && old_images
                        .iter()
                        .zip(&self.draw_images)
                        .all(|(old, new)| old.same_binding(new));
                if !same_batches {
                    self.mesh_content_revision = self.mesh_content_revision.wrapping_add(1);
            self.invalidate_render_bundle();
                }
                self.primitive_ranges.clone_from(&compiled.primitive_ranges);
                self.effect_segments.clone_from(&compiled.effect_segments);
                self.paint_range_count = compiled.paint_range_count;
                self.mesh_upload_bytes = 0;
                return Ok(());
            }
            let domain = self.scope.domain.clone();
            let transaction = domain.allocation_transaction();
            let mut pins = match transaction.new_upload_frame() {
                Ok(pins) => pins,
                Err(error) => {
                    self.draw_images = old_images;
                    self.draw_ranges = old_ranges;
                    self.transparent_draw_images = old_transparent_images;
                    self.transparent_draw_ranges = old_transparent_ranges;
                    self.live_draw_mask = old_live_mask;
                    return Err(error);
                }
            };
            // Invalidate before fallible pin/write/submit steps. A retry can see the
            // candidate bytes and bindings already installed; that must never make a
            // previous baked projection look current.
            self.mesh_content_revision = self.mesh_content_revision.wrapping_add(1);
            self.invalidate_render_bundle();
            // Pin the complete candidate before writes. Old buffers remain charged until replacement
            // and any earlier submission have both released them.
            for allocation in [
                &self.base_allocation,
                &self.effect_params_allocation,
                &self.glyph_allocation,
                &self.image_allocation,
            ] {
                pins.retain_resource(allocation)?;
            }
            for allocation in [
                vertex_allocation
                    .as_ref()
                    .or(self.vertex_allocation.as_ref()),
                index_allocation.as_ref().or(self.index_allocation.as_ref()),
            ]
            .into_iter()
            .flatten()
            {
                pins.retain_resource(allocation)?;
            }
            let mut effect_upload_bytes = 0u64;
            if effects_changed {
                let (width, height, padded) = pack_effect_params_texture(effect_params);
                let tex_bytes = u64::from(width) * u64::from(height) * 16;
                if width > self.effect_params_size.0 || height > self.effect_params_size.1 {
                    let new_w = width.max(self.effect_params_size.0);
                    let new_h = height.max(self.effect_params_size.1);
                    let new_alloc = self.scope.allocate(
                        ResourceClass::Texture,
                        u64::from(new_w) * u64::from(new_h) * 16,
                    )?;
                    let new_tex = ctx.device().create_texture(&TextureDescriptor {
                        label: Some("render.ui.effect_params.texture"),
                        size: wgpu::Extent3d {
                            width: new_w,
                            height: new_h,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: TextureDimension::D2,
                        format: TextureFormat::Rgba32Float,
                        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                        view_formats: &[],
                    });
                    let new_view = new_tex.create_view(&TextureViewDescriptor::default());
                    let new_bg = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("render.ui.uniform.bindgroup"),
                        layout: &self.uniform_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: self.uniform_buffer.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&new_view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: self.transform_buffer.as_entire_binding(),
                            },
                        ],
                    });
                    pins.retain_resource(&new_alloc)?;
                    self.effect_params_texture = new_tex;
                    self.effect_params_view = new_view;
                    self.uniform_bind_group = new_bg;
                    self.invalidate_render_bundle();
                    self.effect_params_size = (new_w, new_h);
                    self.effect_params_allocation = new_alloc;
                }
                if !padded.is_empty() {
                    ctx.queue().write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &self.effect_params_texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        bytemuck::cast_slice(&padded),
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(width * 16),
                            rows_per_image: Some(height),
                        },
                        wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                    );
                    effect_upload_bytes = tex_bytes;
                }
                self.uploaded_effect_params.clear();
                self.uploaded_effect_params.extend_from_slice(effect_params);
            }
            let mut encoder = ctx
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("render.ui.mesh-upload"),
                });
            // RAII guard ensures any early return or panic after writing to the belt
            // still finishes and recalls mapped slices instead of leaking across frames.
            let mut belt_guard = StagingBeltGuard::new(&mut self.staging_belt);
            let vertex_upload_bytes = write_buffer_delta(
                ctx,
                belt_guard.belt_mut(),
                &mut encoder,
                &mut self.vertex_buffer,
                &mut self.vertex_buffer_capacity,
                &mut self.uploaded_vertices,
                "render.ui.vertex.buffer",
                vertices,
                wgpu::BufferUsages::VERTEX,
            );
            let index_upload_bytes = write_buffer_delta(
                ctx,
                belt_guard.belt_mut(),
                &mut encoder,
                &mut self.index_buffer,
                &mut self.index_buffer_capacity,
                &mut self.uploaded_indices,
                "render.ui.index.buffer",
                indices,
                wgpu::BufferUsages::INDEX,
            );

            self.surface_instances.clear();
            self.surface_instances
                .extend_from_slice(&compiled.surface_instances);
            self.surface_clips.clear();
            self.surface_clips.extend_from_slice(&compiled.surface_clips);
            self.surface_depths.clear();
            self.surface_depths.extend_from_slice(&compiled.surface_depths);
            self.surface_transform_ids.clear();
            self.surface_transform_ids
                .extend_from_slice(&compiled.surface_transform_ids);

            let prev_transforms_match = if compiled.transform_slots.is_empty() {
                self.transform_slots_cpu.len() == 1
                    && self.transform_slots_cpu[0] == cell_graphics::UiTransformSlot::IDENTITY
            } else {
                self.transform_slots_cpu.len() == compiled.transform_slots.len()
                    && self.transform_slots_cpu[0] == cell_graphics::UiTransformSlot::IDENTITY
                    && self.transform_slots_cpu[1..] == compiled.transform_slots[1..]
            };
            self.transform_slots_cpu.clear();
            if compiled.transform_slots.is_empty() {
                self.transform_slots_cpu
                    .push(cell_graphics::UiTransformSlot::IDENTITY);
            } else {
                self.transform_slots_cpu
                    .extend_from_slice(&compiled.transform_slots);
                self.transform_slots_cpu[0] = cell_graphics::UiTransformSlot::IDENTITY;
            }
            let mut rebind_uniform_bg = false;
            let mut rebind_vertex_tables_bg = false;
            let mut transform_upload_bytes = 0u64;
            let transform_resized = self.transform_slots_cpu.len() > self.transform_slot_capacity;
            if transform_resized {
                let next_cap = self.transform_slots_cpu.len().next_power_of_two().max(64);
                self.transform_buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some("render.ui.transform_slots.storage"),
                    size: (next_cap * std::mem::size_of::<cell_graphics::UiTransformSlot>()) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.transform_slot_capacity = next_cap;
                self.surface_pipeline
                    .rebind_transform_buffer(ctx.device(), &self.transform_buffer);
                rebind_uniform_bg = true;
            }
            if transform_resized || !prev_transforms_match {
                let byte_len = (self.transform_slots_cpu.len()
                    * std::mem::size_of::<cell_graphics::UiTransformSlot>())
                    as u64;
                if let Some(size) = wgpu::BufferSize::new(byte_len) {
                    belt_guard
                        .belt_mut()
                        .write_buffer(&mut encoder, &self.transform_buffer, 0, size)
                        .copy_from_slice(bytemuck::cast_slice(&self.transform_slots_cpu));
                    transform_upload_bytes = byte_len;
                }
            }
            let clips_slice = if compiled.vertex_clips.is_empty() {
                &[UiVertexClip::UNCLIPPED][..]
            } else {
                &compiled.vertex_clips[..]
            };
            let mut clip_upload_bytes = 0u64;
            let clips_resized = clips_slice.len() > self.vertex_clip_capacity;
            if clips_resized {
                let next_cap = clips_slice.len().next_power_of_two().max(64);
                self.vertex_clip_buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some("render.ui.vertex_clips.storage"),
                    size: (next_cap * std::mem::size_of::<UiVertexClip>()) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.vertex_clip_capacity = next_cap;
                rebind_vertex_tables_bg = true;
            }
            if clips_resized || self.uploaded_vertex_clips.as_slice() != clips_slice {
                let byte_len = (clips_slice.len() * std::mem::size_of::<UiVertexClip>()) as u64;
                if let Some(size) = wgpu::BufferSize::new(byte_len) {
                    belt_guard
                        .belt_mut()
                        .write_buffer(&mut encoder, &self.vertex_clip_buffer, 0, size)
                        .copy_from_slice(bytemuck::cast_slice(clips_slice));
                    clip_upload_bytes = byte_len;
                }
                self.uploaded_vertex_clips.clear();
                self.uploaded_vertex_clips.extend_from_slice(clips_slice);
            }
            let data_slice = if compiled.vertex_data.is_empty() {
                &[[0.0f32; 4]][..]
            } else {
                &compiled.vertex_data[..]
            };
            let mut data_upload_bytes = 0u64;
            let data_resized = data_slice.len() > self.vertex_data_capacity;
            if data_resized {
                let next_cap = data_slice.len().next_power_of_two().max(64);
                self.vertex_data_buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some("render.ui.vertex_data.storage"),
                    size: (next_cap * 16) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.vertex_data_capacity = next_cap;
                rebind_vertex_tables_bg = true;
            }
            if data_resized || self.uploaded_vertex_data.as_slice() != data_slice {
                let byte_len = (data_slice.len() * 16) as u64;
                if let Some(size) = wgpu::BufferSize::new(byte_len) {
                    belt_guard
                        .belt_mut()
                        .write_buffer(&mut encoder, &self.vertex_data_buffer, 0, size)
                        .copy_from_slice(bytemuck::cast_slice(data_slice));
                    data_upload_bytes = byte_len;
                }
                self.uploaded_vertex_data.clear();
                self.uploaded_vertex_data.extend_from_slice(data_slice);
            }
            if rebind_uniform_bg {
                self.uniform_bind_group =
                    ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("render.ui.uniform.bindgroup"),
                        layout: &self.uniform_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: self.uniform_buffer.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(
                                    &self.effect_params_view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: self.transform_buffer.as_entire_binding(),
                            },
                        ],
                    });
            }
            if rebind_vertex_tables_bg {
                self.vertex_tables_bind_group =
                    ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("render.ui.vertex_tables.bindgroup"),
                        layout: &self.vertex_tables_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: self.vertex_clip_buffer.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: self.vertex_data_buffer.as_entire_binding(),
                            },
                        ],
                    });
            }
            if rebind_uniform_bg || rebind_vertex_tables_bg {
                self.bundle_state_version = self.bundle_state_version.wrapping_add(1);
                if let Ok(mut cache) = self.render_bundle_cache.lock() {
                    cache.entry = None;
                }
            }
            self.border_beam_instances.clear();
            self.border_beam_instances
                .extend_from_slice(&compiled.border_beam_instances);
            self.border_beam_depths.clear();
            self.border_beam_depths
                .extend_from_slice(&compiled.border_beam_depths);
            self.glyph_instances.clear();
            self.glyph_instances
                .extend_from_slice(&compiled.glyph_instances);
            self.glyph_clips.clear();
            self.glyph_clips.extend_from_slice(&compiled.glyph_clips);
            self.glyph_depths.clear();
            self.glyph_depths.extend_from_slice(&compiled.glyph_depths);

            let device = ctx.device();
            let surface_upload_bytes = self.surface_pipeline.upload_instances_staged(
                device,
                belt_guard.belt_mut(),
                &mut encoder,
                &self.surface_instances,
                &self.surface_clips,
                &self.surface_depths,
                &self.surface_transform_ids,
            );
            let beam_upload_bytes = self.border_beam_pipeline.upload_instances_staged(
                device,
                belt_guard.belt_mut(),
                &mut encoder,
                &self.border_beam_instances,
                &self.border_beam_depths,
            );
            let glyph_upload_bytes = self.glyph_pipeline.upload_instances_staged(
                device,
                belt_guard.belt_mut(),
                &mut encoder,
                &self.glyph_instances,
                &self.glyph_clips,
                &self.glyph_depths,
            );

            // Upload Pass 1 Opaque & Pass 2 Transparent Early-Z buffers via shared StagingBelt (grow-only, zero per-frame realloc).
            if !compiled.opaque_vertices.is_empty() && !compiled.opaque_indices.is_empty() {
                let ov_bytes = bytemuck::cast_slice(&compiled.opaque_vertices);
                let ov_len = ov_bytes.len() as u64;
                if ov_len > self.opaque_vertex_capacity || self.opaque_vertex_buffer.is_none() {
                    let cap = ov_len.next_power_of_two().max(4096);
                    self.opaque_vertex_buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("render.ui.early_z.opaque.vertices"),
                        size: cap,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }));
                    self.opaque_vertex_capacity = cap;
                }
                if let Some(buf) = &self.opaque_vertex_buffer {
                    write_buffer_staged(belt_guard.belt_mut(), &mut encoder, buf, 0, ov_bytes);
                }

                let oi_bytes = bytemuck::cast_slice(&compiled.opaque_indices);
                let oi_len = oi_bytes.len() as u64;
                if oi_len > self.opaque_index_capacity || self.opaque_index_buffer.is_none() {
                    let cap = oi_len.next_power_of_two().max(2048);
                    self.opaque_index_buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("render.ui.early_z.opaque.indices"),
                        size: cap,
                        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }));
                    self.opaque_index_capacity = cap;
                }
                if let Some(buf) = &self.opaque_index_buffer {
                    write_buffer_staged(belt_guard.belt_mut(), &mut encoder, buf, 0, oi_bytes);
                }
                self.num_opaque_indices = compiled.opaque_indices.len() as u32;
            } else {
                self.num_opaque_indices = 0;
            }

            if !compiled.transparent_indices.is_empty() {
                let ti_bytes = bytemuck::cast_slice(&compiled.transparent_indices);
                let ti_len = ti_bytes.len() as u64;
                if ti_len > self.transparent_index_capacity || self.transparent_index_buffer.is_none() {
                    let cap = ti_len.next_power_of_two().max(4096);
                    self.transparent_index_buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("render.ui.early_z.transparent.indices"),
                        size: cap,
                        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }));
                    self.transparent_index_capacity = cap;
                }
                if let Some(buf) = &self.transparent_index_buffer {
                    write_buffer_staged(belt_guard.belt_mut(), &mut encoder, buf, 0, ti_bytes);
                }
                self.num_transparent_indices = compiled.transparent_indices.len() as u32;
            } else {
                self.num_transparent_indices = 0;
            }

            // StagingBelt lifecycle: finish() before submit, recall() immediately after submit.
            let submit_result = belt_guard.finish_and_recall(|| {
                transaction.submit_tracked(encoder.finish(), pins)
            });
            if let Err(err) = submit_result {
                // `write_buffer_delta` already updated CPU shadow copies before submission;
                // invalidate them so the next frame does not skip re-uploading.
                self.uploaded_vertices.clear();
                self.uploaded_indices.clear();
                self.uploaded_vertex_clips.clear();
                self.uploaded_vertex_data.clear();
                self.transform_slots_cpu.clear();
                return Err(err);
            }

            if let Some(allocation) = vertex_allocation {
                self.vertex_allocation = Some(allocation);
            }
            if let Some(allocation) = index_allocation {
                self.index_allocation = Some(allocation);
            }
            self.primitive_ranges.clone_from(&compiled.primitive_ranges);
            self.filter_layers.clone_from(filter_layers);
            self.backdrop_requests.clone_from(backdrop_requests);
            self.effect_steps.clone_from(effect_steps);
            self.effect_segments.clone_from(&compiled.effect_segments);
            self.painter_steps.clear();
            self.painter_steps.extend_from_slice(&compiled.painter_steps);
            self.transparent_painter_steps.clear();
            self.transparent_painter_steps
                .extend_from_slice(&compiled.transparent_painter_steps);
            self.early_z_stats = compiled.early_z_stats;
            let surface_upload_bytes = surface_upload_bytes
                .saturating_add(beam_upload_bytes)
                .saturating_add(glyph_upload_bytes);
            self.paint_range_count = compiled.paint_range_count;
            self.mesh_upload_bytes = vertex_upload_bytes
                .saturating_add(index_upload_bytes)
                .saturating_add(effect_upload_bytes)
                .saturating_add(transform_upload_bytes)
                .saturating_add(clip_upload_bytes)
                .saturating_add(data_upload_bytes)
                .saturating_add(surface_upload_bytes);
            self.num_vertices = vertices.len() as u32;
            self.num_indices = indices.len() as u32;
            self.resource_error = None;
            Ok(())
        })();
        compiled.shrink_if_oversized();
        self.compile_scratch = compiled;
        result
    }

    pub fn vector_stats(&self) -> VectorGpuStats {
        self.vectors
            .as_ref()
            .map_or_else(VectorGpuStats::default, VectorRenderer::stats)
    }
    pub fn vector_errors(&self) -> &[String] {
        &self.vector_errors
    }
}

/// 将扁平 `effect_params`（每条目 4 个 `vec4<f32>`）打包为按 `256` 对齐行宽的 `Rgba32Float` 纹理数据。
/// 行宽 `256 * 16B = 4096B`（或空时 `4 * 16B = 64B`）满足对齐与跨平台 `textureLoad` 读取。
pub(in super::super) fn pack_effect_params_texture(params: &[[f32; 4]]) -> (u32, u32, Vec<[f32; 4]>) {
    if params.is_empty() {
        return (4, 1, Vec::new());
    }
    const ROW_TEXELS: u32 = 256;
    let width = if params.len() <= 4 {
        4
    } else if params.len() <= 16 {
        16
    } else {
        ROW_TEXELS
    };
    let rows = (params.len() as u32).div_ceil(width).max(1);
    let mut padded = vec![[0.0_f32; 4]; (width * rows) as usize];
    padded[..params.len()].copy_from_slice(params);
    (width, rows, padded)
}

