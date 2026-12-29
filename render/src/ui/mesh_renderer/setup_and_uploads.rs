//! UI 网格渲染器初始化、字体图集与顶点/索引缓冲上传管理。

use super::*;

mod atlas_and_mesh_upload;
mod staging_belt;

pub(super) use atlas_and_mesh_upload::pack_effect_params_texture;
use staging_belt::StagingBeltGuard;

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
            uploaded_vertex_clips: Vec::new(),
            vertex_data_buffer,
            vertex_data_capacity: INITIAL_VERTEX_DATA,
            uploaded_vertex_data: Vec::new(),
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

}
