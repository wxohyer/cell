//! UI 网格渲染器初始化、字体图集与顶点/索引缓冲上传管理。

use super::*;

impl UiMeshRenderer {
    pub fn new(ctx: &RenderContext) -> Self {
        let format = ctx
            .surface_config()
            .map(|config| config.format)
            .expect("UiMeshRenderer requires a configured surface");
        Self::new_with_format(ctx, format)
    }

    /// Creates a renderer for an explicit render-target format.
    ///
    /// This is the entry point for offscreen rendering where no surface exists.
    pub fn new_with_format(ctx: &RenderContext, format: TextureFormat) -> Self {
        Self::try_new_with_format(ctx, format).expect("UI device resource admission")
    }

    pub fn try_new_with_format(
        ctx: &RenderContext,
        format: TextureFormat,
    ) -> Result<Self, ResourceBudgetError> {
        let consumer = ctx
            .device_resources()
            .budget()
            .register_consumer(ConsumerKind::Workbench, ConsumerBudgetLimits::default())?;
        Self::with_consumer(ctx, format, consumer)
    }

    pub fn with_consumer(
        ctx: &RenderContext,
        format: TextureFormat,
        consumer: ConsumerLease,
    ) -> Result<Self, ResourceBudgetError> {
        let scope = UiResourceScope::new(ctx.device_resources().clone(), consumer)?;
        let base_allocation = scope.allocate(
            ResourceClass::PipelineAuxiliary,
            std::mem::size_of::<ScreenUniform>() as u64,
        )?;
        let glyph_allocation = scope.allocate(ResourceClass::Texture, 1)?;
        let image_allocation = scope.allocate(ResourceClass::Texture, 4)?;
        let device = ctx.device();

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/ui.wgsl").into()),
        });

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.uniform.layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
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
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<cell_graphics::UiTransformSlot>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });

        let vertex_tables_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.ui.vertex_tables.layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<UiVertexClip>() as u64,
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(16),
                        },
                        count: None,
                    },
                ],
            });

        let glyph_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.glyph.layout"),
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

        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.image.layout"),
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
            label: Some("render.ui.pipeline.layout"),
            bind_group_layouts: &[
                Some(&uniform_layout),
                Some(&glyph_layout),
                Some(&image_layout),
                Some(&vertex_tables_layout),
            ],
            immediate_size: 0,
        });

        let pipeline_cache = ctx.pipeline_cache();
        let (pipeline_main, pipeline_external_srgb) =
            create_ui_pipelines(device, &shader, &pipeline_layout, format, pipeline_cache);
        let (pipeline_opaque_depth, pipeline_main_depth, pipeline_external_srgb_depth) =
            create_ui_depth_pipelines(device, &shader, &pipeline_layout, format, pipeline_cache);
        let mut surface_pipeline =
            crate::ui::surface::SurfacePipeline::new_with_cache(device, format, pipeline_cache);
        let border_beam_pipeline =
            crate::ui::surface::BorderBeamPipeline::new_with_cache(device, format, pipeline_cache);
        let glyph_pipeline = crate::ui::glyph_pipeline::GlyphPipeline::new_with_cache(
            device,
            format,
            &uniform_layout,
            &glyph_layout,
            pipeline_cache,
        );
        let _ = ctx.persist_pipeline_cache();

        let wireframe_supported = ctx
            .caps()
            .features
            .contains(wgpu::Features::POLYGON_MODE_LINE);

        // These buffers have never been submitted. Initialize through the creation mapping,
        // not a queue write/empty tracked submission: construction can happen inside a Host
        // producer while all prior frame slots are occupied. Allocation admission still applies.
        let viewport = ctx
            .surface_config()
            .map(|config| (config.width.max(1), config.height.max(1)))
            .unwrap_or((1, 1));
        let logical_size = Vec2::new(viewport.0 as f32, viewport.1 as f32);
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.uniform.buffer"),
            contents: bytemuck::bytes_of(&ScreenUniform {
                size: [logical_size.x, logical_size.y],
                output_encoding: [u8::from(!format.is_srgb()) as f32, 0.0],
                translation: [0.; 2],
                _padding: [0.; 2],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let effect_params_allocation = scope.allocate(ResourceClass::Texture, 4 * 16)?;
        let effect_params_texture = device.create_texture(&TextureDescriptor {
            label: Some("render.ui.effect_params.texture"),
            size: wgpu::Extent3d {
                width: 4,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba32Float,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let effect_params_view =
            effect_params_texture.create_view(&TextureViewDescriptor::default());

        const INITIAL_TRANSFORM_SLOTS: usize = 64;
        let initial_transforms = vec![cell_graphics::UiTransformSlot::IDENTITY; INITIAL_TRANSFORM_SLOTS];
        let transform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.transform_slots.storage"),
            contents: bytemuck::cast_slice(&initial_transforms),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        surface_pipeline.rebind_transform_buffer(device, &transform_buffer);

        const INITIAL_VERTEX_CLIPS: usize = 64;
        let initial_clips = vec![UiVertexClip::UNCLIPPED; INITIAL_VERTEX_CLIPS];
        let vertex_clip_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.vertex_clips.storage"),
            contents: bytemuck::cast_slice(&initial_clips),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        const INITIAL_VERTEX_DATA: usize = 64;
        let initial_data = vec![[0.0f32; 4]; INITIAL_VERTEX_DATA];
        let vertex_data_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.vertex_data.storage"),
            contents: bytemuck::cast_slice(&initial_data),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.uniform.bindgroup"),
            layout: &uniform_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&effect_params_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: transform_buffer.as_entire_binding(),
                },
            ],
        });

        let vertex_tables_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.vertex_tables.bindgroup"),
            layout: &vertex_tables_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: vertex_clip_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: vertex_data_buffer.as_entire_binding(),
                },
            ],
        });

        let glyph_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.glyph.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let glyph_texture = device.create_texture(&TextureDescriptor {
            label: Some("render.ui.glyph.texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let glyph_view = glyph_texture.create_view(&TextureViewDescriptor::default());
        let glyph_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.glyph.bindgroup"),
            layout: &glyph_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&glyph_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&glyph_sampler),
                },
            ],
        });

        let image_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.image.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let image_texture = device.create_texture(&TextureDescriptor {
            label: Some("render.ui.image.texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let image_view = image_texture.create_view(&TextureViewDescriptor::default());
        let image_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.image.bindgroup"),
            layout: &image_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&image_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&image_sampler),
                },
            ],
        });

        let vectors = None;
        Ok(Self {
            vectors,
            external_images: ExternalImageRegistry::with_consumer(
                ctx.device_resources().clone(),
                scope.consumer.clone(),
                &image_layout,
                &image_sampler,
                Default::default(),
            )
            .map_err(|error| match error {
                super::super::external_image::ExternalImageError::Resources(error) => error,
                _ => ResourceBudgetError::WrongDomain,
            })?,
            surface_targets: UiTargetPool::with_consumer(
                ctx.device_resources().clone(),
                scope.consumer.clone(),
                &image_layout,
                &image_sampler,
                Default::default(),
            )
            .map_err(|error| match error {
                super::super::external_image::ExternalImageError::Resources(error) => error,
                _ => ResourceBudgetError::WrongDomain,
            })?,
            retained_layer: RetainedUiLayer::new(device, format),
            retained_prepare_scratch: RetainedPrepareScratch::default(),
            compile_scratch: CompiledUiMesh::default(),
            post_process: UiPostProcessStack::new(),
            mesh_content_revision: 0,
            bundle_state_version: 0,
            render_bundle_cache: std::sync::Mutex::new(UiRenderBundleCache::default()),
            draw_images: Vec::new(),
            vector_errors: Vec::new(),
            ui_shader: shader,
            ui_pipeline_layout: pipeline_layout,
            pipeline_main,
            pipeline_external_srgb,
            pipeline_opaque_depth,
            pipeline_main_depth,
            pipeline_external_srgb_depth,
            early_z_depth: None,
            extra_surface_pipelines: HashMap::new(),
            offscreen_surface_pipelines: HashMap::new(),
            offscreen_border_beam_pipelines: HashMap::new(),
            offscreen_glyph_pipelines: HashMap::new(),
            mipmap_generator: MipmapGenerator::new(device),
            debug_wireframe: None,
            debug_overlay: None,
            target_format: format,
            #[cfg(test)]
            debug_creations: (0, 0),
            uniform_buffer,
            transform_buffer,
            transform_slot_capacity: INITIAL_TRANSFORM_SLOTS,
            transform_slots_cpu: vec![cell_graphics::UiTransformSlot::IDENTITY],
            vertex_clip_buffer,
            vertex_clip_capacity: INITIAL_VERTEX_CLIPS,
            vertex_data_buffer,
            vertex_data_capacity: INITIAL_VERTEX_DATA,
            uniform_bind_group,
            uniform_layout,
            vertex_tables_layout,
            vertex_tables_bind_group,
            effect_params_texture,
            effect_params_view,
            effect_params_size: (4, 1),
            effect_params_allocation,
            uploaded_effect_params: Vec::new(),
            filter_layers: Vec::new(),
            backdrop_requests: Vec::new(),
            effect_steps: Vec::new(),
            effect_segments: Vec::new(),
            blur_pipeline: None,
            backdrop_renderer: None,
            quality_governor: AdaptiveQualityGovernor::default(),
            surface_pipeline,
            surface_instances: Vec::new(),
            surface_clips: Vec::new(),
            surface_depths: Vec::new(),
            surface_transform_ids: Vec::new(),
            border_beam_pipeline,
            border_beam_instances: Vec::new(),
            border_beam_depths: Vec::new(),
            glyph_pipeline,
            glyph_instances: Vec::new(),
            glyph_clips: Vec::new(),
            glyph_depths: Vec::new(),
            painter_steps: Vec::new(),
            transparent_painter_steps: Vec::new(),
            opaque_vertex_buffer: None,
            opaque_index_buffer: None,
            transparent_index_buffer: None,
            opaque_vertex_capacity: 0,
            opaque_index_capacity: 0,
            transparent_index_capacity: 0,
            num_opaque_indices: 0,
            num_transparent_indices: 0,
            early_z_stats: mesh_compile::EarlyZStats::default(),
            glyph_layout,
            glyph_bind_group,
            glyph_sampler,
            glyph_texture,
            glyph_view,
            glyph_size: (1, 1),
            image_layout,
            image_bind_group,
            image_sampler,
            image_texture,
            image_view,
            image_size: (1, 1),
            staging_belt: wgpu::util::StagingBelt::new(device.clone(), 256 * 1024),
            vertex_buffer: None,
            index_buffer: None,
            vertex_buffer_capacity: 0,
            index_buffer_capacity: 0,
            uploaded_vertices: Vec::new(),
            uploaded_indices: Vec::new(),
            primitive_ranges: Vec::new(),
            draw_ranges: Vec::new(),
            transparent_draw_ranges: Vec::new(),
            transparent_draw_images: Vec::new(),
            live_draw_mask: Vec::new(),
            paint_range_count: 0,
            mesh_upload_bytes: 0,
            atlas_upload_bytes: 0,
            uploaded_font: None,
            uploaded_images: None,
            num_vertices: 0,
            num_indices: 0,
            logical_size,
            translation: Vec2::ZERO,
            output_needs_srgb_encoding: !format.is_srgb(),
            debug_mode: UiDebugMode::Normal,
            wireframe_supported,
            scope,
            base_allocation,
            glyph_allocation,
            image_allocation,
            vertex_allocation: None,
            index_allocation: None,
            resource_error: None,
        })
    }

    /// Atomically publish atlas/mesh preparation. Changed atlas pixels go to candidate textures,
    /// because normalized old mesh UVs must keep sampling the previous atlas after any failure.
    /// A size change requires a mesh from the same CPU atlas generation.
    pub fn prepare_frame(
        &mut self,
        ctx: &RenderContext,
        font: &SharedFontAtlas,
        images: &SharedImageAtlas,
        mesh: Option<&UiMesh>,
    ) -> Result<(), ResourceBudgetError> {
        self.prepare_frame_with_overlay(ctx, font, images, mesh, None)
    }

    /// Atomically publish atlas and split `(base, overlay)` mesh preparation without
    /// cloning `base` into a combined CPU `UiMesh`.
    pub fn prepare_frame_with_overlay(
        &mut self,
        ctx: &RenderContext,
        font: &SharedFontAtlas,
        images: &SharedImageAtlas,
        mesh: Option<&UiMesh>,
        overlay: Option<&UiMesh>,
    ) -> Result<(), ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let (font_changed, font_resized) = {
            let font = font.borrow();
            (
                self.uploaded_font != Some(font.texture_version()),
                font.texture_dimensions() != self.glyph_size,
            )
        };
        let (images_changed, images_resized) = {
            let images = images.borrow();
            (
                self.uploaded_images != Some(images.texture_version()),
                images.texture_dimensions() != self.image_size,
            )
        };
        if mesh.is_none() && (font_resized || images_resized) {
            return Err(ResourceBudgetError::LimitExceeded(
                "atlas resize requires matching UI mesh",
            ));
        }
        if !font_changed && !images_changed && !font_resized && !images_resized {
            // The normal geometry-only update can keep both committed atlas
            // bindings in place, with no rollback handles to clone or retire.
            let result = mesh.map_or(Ok(()), |mesh| {
                self.try_upload_mesh_with_overlay(ctx, mesh, overlay)
            });
            self.resource_error = result.as_ref().err().copied();
            return result;
        }
        let old_font = (
            self.glyph_texture.clone(),
            self.glyph_view.clone(),
            self.glyph_bind_group.clone(),
            self.glyph_size,
            self.uploaded_font,
            self.glyph_allocation.clone(),
        );
        let old_images = (
            self.image_texture.clone(),
            self.image_view.clone(),
            self.image_bind_group.clone(),
            self.image_size,
            self.uploaded_images,
            self.image_allocation.clone(),
        );
        // Force full candidate uploads, including same-size pixel changes. Taking a dirty record
        // cannot lose another renderer's update: revision mismatch always supports a full upload.
        if font_changed {
            self.glyph_size = (0, 0);
        }
        if images_changed {
            self.image_size = (0, 0);
        }
        let result = (|| {
            self.try_update_font_atlas(ctx, font)?;
            self.try_update_image_atlas(ctx, images)?;
            if let Some(mesh) = mesh {
                self.try_upload_mesh_with_overlay(ctx, mesh, overlay)?;
            }
            Ok(())
        })();
        if result.is_err() {
            (
                self.glyph_texture,
                self.glyph_view,
                self.glyph_bind_group,
                self.glyph_size,
                self.uploaded_font,
                self.glyph_allocation,
            ) = old_font;
            (
                self.image_texture,
                self.image_view,
                self.image_bind_group,
                self.image_size,
                self.uploaded_images,
                self.image_allocation,
            ) = old_images;
            self.invalidate_render_bundle();
        }
        self.resource_error = result.as_ref().err().copied();
        result
    }

    pub fn consumer(&self) -> &ConsumerLease {
        &self.scope.consumer
    }
    pub fn resource_error(&self) -> Option<ResourceBudgetError> {
        self.resource_error
    }
    /// Reserve the host mesh before optional producer caches use frame pins.
    /// Dynamic image bindings still need the final pin after producers run.
    pub fn pin_mesh(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        for allocation in [
            &self.base_allocation,
            &self.effect_params_allocation,
            &self.glyph_allocation,
            &self.image_allocation,
        ] {
            pins.retain_resource(allocation)?;
        }
        for allocation in [&self.vertex_allocation, &self.index_allocation]
            .into_iter()
            .flatten()
        {
            pins.retain_resource(allocation)?;
        }
        match self.debug_mode {
            UiDebugMode::Normal => {}
            UiDebugMode::Wireframe => {
                if let Some(debug) = &self.debug_wireframe {
                    pins.retain_resource(&debug.allocation)?;
                }
            }
            UiDebugMode::Overlay if self.wireframe_supported => {
                if let Some(debug) = &self.debug_wireframe {
                    pins.retain_resource(&debug.allocation)?;
                }
            }
            UiDebugMode::Overlay => {
                if let Some(debug) = &self.debug_overlay {
                    pins.retain_resource(&debug.allocation)?;
                }
            }
        }
        Ok(())
    }

    /// Call before submitting any encoder that samples this UI. Pending uploads are included.
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        self.pin_mesh(pins)?;
        for image in &self.draw_images {
            match image {
                DrawImage::Prepared(image) => image.pin_frame(pins)?,
                DrawImage::External(id) => self.pin_image_target(*id, pins)?,
                DrawImage::Atlas => {}
            }
        }
        self.retained_layer.pin_active_segments(pins)?;
        self.post_process.pin_frame(pins)?;
        if let Some(blur) = &self.blur_pipeline {
            blur.pin_all(pins)?;
        }
        Ok(())
    }

    pub fn update_viewport(&mut self, ctx: &RenderContext, width: u32, height: u32) {
        self.update_viewport_translated(
            ctx,
            Vec2::new(width.max(1) as f32, height.max(1) as f32),
            Vec2::ZERO,
        );
    }

    /// Places retained source geometry into an independently rendered viewport.
    /// `logical_size` describes the target in UI coordinates, independently of
    /// its physical texture resolution. Only uniforms change: callers can retain
    /// the uploaded vertex/index buffers while updating `translation` per frame.
    /// Source clips move with the geometry; the target attachment clips its edges.
    /// Invalid values leave the previous viewport and translation unchanged.
    pub fn update_viewport_translated(
        &mut self,
        ctx: &RenderContext,
        logical_size: Vec2,
        translation: Vec2,
    ) -> bool {
        if !valid_viewport_translation(logical_size, translation) {
            return false;
        }
        if self.logical_size == logical_size && self.translation == translation {
            return true;
        }
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            self.resource_error = Some(ResourceBudgetError::WrongDomain);
            return false;
        }
        let domain = self.scope.domain.clone();
        let transaction = domain.allocation_transaction();
        let mut pins = match transaction.new_upload_frame() {
            Ok(pins) => pins,
            Err(error) => {
                self.resource_error = Some(error);
                return false;
            }
        };
        if let Err(error) = pins.retain_resource(&self.base_allocation) {
            self.resource_error = Some(error);
            return false;
        }
        for allocation in [
            self.debug_wireframe.as_ref().map(|d| &d.allocation),
            self.debug_overlay.as_ref().map(|d| &d.allocation),
        ]
        .into_iter()
        .flatten()
        {
            if let Err(error) = pins.retain_resource(allocation) {
                self.resource_error = Some(error);
                return false;
            }
        }
        self.logical_size = logical_size;
        self.translation = translation;
        let uniform = ScreenUniform {
            size: [logical_size.x, logical_size.y],
            output_encoding: [u8::from(self.output_needs_srgb_encoding) as f32, 0.0],
            translation: [translation.x, translation.y],
            _padding: [0.; 2],
        };
        ctx.queue()
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        self.surface_pipeline.write_globals(
            ctx.queue(),
            [self.logical_size.x, self.logical_size.y],
            1.0,
            0.0,
            [self.translation.x, self.translation.y],
            false,
        );
        let pma_mode = if self.target_format.is_srgb() { 2.0 } else { 1.0 };
        self.border_beam_pipeline.upload_globals(
            ctx.queue(),
            cell_graphics::SurfaceGlobals {
                viewport: [self.logical_size.x, self.logical_size.y, 1.0, 0.0],
                flags: [pma_mode, 0.0, self.translation.x, self.translation.y],
            },
        );
        if let Some(debug) = &self.debug_wireframe {
            self.write_wireframe_uniform(ctx, &debug.fill_buffer, WIREFRAME_FILL_COLOR);
            self.write_wireframe_uniform(ctx, &debug.stroke_buffer, WIREFRAME_STROKE_COLOR);
        }
        if let Some(debug) = &self.debug_overlay {
            self.write_wireframe_overlay_uniform(ctx, &debug.uniform_buffer);
        }
        let encoder = ctx
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("render.ui.viewport-uniforms"),
            });
        if let Err(error) = transaction.submit_tracked(encoder.finish(), pins) {
            self.resource_error = Some(error);
            return false;
        }
        true
    }

    /// Updates elapsed animation time (seconds) for `Surface` & sparse `BorderBeam` GPU shaders.
    pub fn set_animation_time(&self, queue: &wgpu::Queue, time_sec: f32) {
        let t = if time_sec.is_finite() { time_sec } else { 0.0 };
        self.surface_pipeline.write_globals(
            queue,
            [self.logical_size.x, self.logical_size.y],
            1.0,
            t,
            [self.translation.x, self.translation.y],
            false,
        );
        let pma_mode = if self.target_format.is_srgb() { 2.0 } else { 1.0 };
        self.border_beam_pipeline.upload_globals(
            queue,
            cell_graphics::SurfaceGlobals {
                viewport: [self.logical_size.x, self.logical_size.y, 1.0, t],
                flags: [pma_mode, 0.0, self.translation.x, self.translation.y],
            },
        );
    }

    fn write_wireframe_uniform(&self, ctx: &RenderContext, buffer: &Buffer, color: [f32; 4]) {
        let uniform = WireframeUniform {
            size: [self.logical_size.x, self.logical_size.y],
            translation: [self.translation.x, self.translation.y],
            color,
        };
        ctx.queue()
            .write_buffer(buffer, 0, bytemuck::bytes_of(&uniform));
    }

    pub(super) fn surface_encoded_clear_color(&self, color: Color) -> Color {
        surface_encoded_clear_color(color, self.output_needs_srgb_encoding)
    }

    fn write_wireframe_overlay_uniform(&self, ctx: &RenderContext, buffer: &Buffer) {
        let uniform = WireframeOverlayUniform {
            size_line: [
                self.logical_size.x,
                self.logical_size.y,
                OVERLAY_LINE_WIDTH,
                0.0,
            ],
            line_color: OVERLAY_LINE_COLOR,
            fill_color: OVERLAY_FILL_COLOR,
            translation: [self.translation.x, self.translation.y],
            _padding: [0.; 2],
        };
        ctx.queue()
            .write_buffer(buffer, 0, bytemuck::bytes_of(&uniform));
    }

    /// Zero-recompile fast path: updates a single GPU [`UiTransformSlot`] in place via
    /// `queue.write_buffer` without recompiling `UiMesh`, re-uploading vertices/instances,
    /// or invalidating the cached `wgpu::RenderBundle`.
    ///
    /// Slot `0` is permanently reserved as [`UiTransformSlot::IDENTITY`] and ignored.
    /// Returns `true` when the slot was updated.
    pub fn update_transform_slot(
        &mut self,
        ctx: &RenderContext,
        slot_id: u32,
        slot: cell_graphics::UiTransformSlot,
    ) -> bool {
        let idx = slot_id as usize;
        if idx == 0 || idx >= self.transform_slot_capacity || !slot.is_valid() {
            return false;
        }
        if idx >= self.transform_slots_cpu.len() {
            self.transform_slots_cpu
                .resize(idx + 1, cell_graphics::UiTransformSlot::IDENTITY);
        }
        if self.transform_slots_cpu[idx] == slot {
            return true;
        }
        self.transform_slots_cpu[idx] = slot;
        let byte_offset =
            (idx * std::mem::size_of::<cell_graphics::UiTransformSlot>()) as wgpu::BufferAddress;
        ctx.queue()
            .write_buffer(&self.transform_buffer, byte_offset, bytemuck::bytes_of(&slot));
        true
    }

    /// Batch version of [`Self::update_transform_slot`] for updating multiple scroll/drag slots
    /// without mesh recompilation or `RenderBundle` invalidation.
    pub fn update_transform_slots(
        &mut self,
        ctx: &RenderContext,
        updates: &[(u32, cell_graphics::UiTransformSlot)],
    ) -> usize {
        let mut applied = 0usize;
        for &(slot_id, slot) in updates {
            if self.update_transform_slot(ctx, slot_id, slot) {
                applied += 1;
            }
        }
        applied
    }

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
            self.glyph_allocation = allocation.unwrap();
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
            self.image_allocation = allocation.unwrap();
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
            if self.transform_slots_cpu.len() > self.transform_slot_capacity {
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
            if let Some(size) = wgpu::BufferSize::new(
                (self.transform_slots_cpu.len()
                    * std::mem::size_of::<cell_graphics::UiTransformSlot>()) as u64,
            ) {
                belt_guard
                    .belt_mut()
                    .write_buffer(&mut encoder, &self.transform_buffer, 0, size)
                    .copy_from_slice(bytemuck::cast_slice(&self.transform_slots_cpu));
            }
            let clips_slice = if compiled.vertex_clips.is_empty() {
                &[UiVertexClip::UNCLIPPED][..]
            } else {
                &compiled.vertex_clips[..]
            };
            if clips_slice.len() > self.vertex_clip_capacity {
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
            if let Some(size) = wgpu::BufferSize::new(
                (clips_slice.len() * std::mem::size_of::<UiVertexClip>()) as u64,
            ) {
                belt_guard
                    .belt_mut()
                    .write_buffer(&mut encoder, &self.vertex_clip_buffer, 0, size)
                    .copy_from_slice(bytemuck::cast_slice(clips_slice));
            }
            let data_slice = if compiled.vertex_data.is_empty() {
                &[[0.0f32; 4]][..]
            } else {
                &compiled.vertex_data[..]
            };
            if data_slice.len() > self.vertex_data_capacity {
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
            if let Some(size) = wgpu::BufferSize::new((data_slice.len() * 16) as u64) {
                belt_guard
                    .belt_mut()
                    .write_buffer(&mut encoder, &self.vertex_data_buffer, 0, size)
                    .copy_from_slice(bytemuck::cast_slice(data_slice));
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
pub(super) fn pack_effect_params_texture(params: &[[f32; 4]]) -> (u32, u32, Vec<[f32; 4]>) {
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

/// RAII guard for [`wgpu::util::StagingBelt`] writes within a single upload frame.
/// Ensures `finish()` + `recall()` run exactly once on both normal submission and
/// early-error/panic exits so mapped staging slices are never stranded across frames.
trait BeltLifecycle {
    fn finish_belt(&mut self);
    fn recall_belt(&mut self);
}

impl BeltLifecycle for wgpu::util::StagingBelt {
    fn finish_belt(&mut self) {
        self.finish();
    }

    fn recall_belt(&mut self) {
        self.recall();
    }
}

struct StagingBeltGuard<'a, B: BeltLifecycle = wgpu::util::StagingBelt> {
    belt: &'a mut B,
    dirty: bool,
    finished: bool,
    recalled: bool,
}

impl<'a, B: BeltLifecycle> StagingBeltGuard<'a, B> {
    fn new(belt: &'a mut B) -> Self {
        Self {
            belt,
            dirty: false,
            finished: false,
            recalled: false,
        }
    }

    fn belt_mut(&mut self) -> &mut B {
        self.dirty = true;
        self.belt
    }

    fn finish_and_recall<R>(mut self, submit: impl FnOnce() -> R) -> R {
        if self.dirty && !self.finished {
            self.belt.finish_belt();
            self.finished = true;
        }
        let result = submit();
        if self.finished && !self.recalled {
            self.belt.recall_belt();
            self.recalled = true;
        }
        self.dirty = false;
        result
    }
}

impl<B: BeltLifecycle> Drop for StagingBeltGuard<'_, B> {
    fn drop(&mut self) {
        if self.dirty && !self.finished {
            self.belt.finish_belt();
            self.finished = true;
        }
        if self.finished && !self.recalled {
            self.belt.recall_belt();
            self.recalled = true;
        }
    }
}

#[cfg(test)]
mod staging_belt_guard_tests {
    use super::{BeltLifecycle, StagingBeltGuard};

    #[derive(Default)]
    struct MockBelt {
        events: Vec<&'static str>,
    }

    impl BeltLifecycle for MockBelt {
        fn finish_belt(&mut self) {
            self.events.push("finish");
        }

        fn recall_belt(&mut self) {
            self.events.push("recall");
        }
    }

    #[test]
    fn early_error_return_finishes_and_recalls_dirty_belt_once() {
        let mut belt = MockBelt::default();
        let res: Result<(), &'static str> = (|| {
            let mut guard = StagingBeltGuard::new(&mut belt);
            let _ = guard.belt_mut();
            Err("simulated budget error")
        })();
        assert_eq!(res, Err("simulated budget error"));
        assert_eq!(belt.events, vec!["finish", "recall"]);
    }

    #[test]
    fn clean_guard_without_writes_is_noop_on_drop() {
        let mut belt = MockBelt::default();
        {
            let _guard = StagingBeltGuard::new(&mut belt);
        }
        assert!(belt.events.is_empty());
    }

    #[test]
    fn normal_submit_runs_finish_before_submit_and_recall_after_once() {
        let mut belt = MockBelt::default();
        let mut submit_saw_finish = false;
        let out = {
            let mut guard = StagingBeltGuard::new(&mut belt);
            let _ = guard.belt_mut();
            guard.finish_and_recall(|| {
                submit_saw_finish = true;
                42
            })
        };
        assert!(submit_saw_finish);
        assert_eq!(out, 42);
        assert_eq!(belt.events, vec!["finish", "recall"]);
    }
}
