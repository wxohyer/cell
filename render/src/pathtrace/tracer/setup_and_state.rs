//! PathTracer 初始化、管线准备、静态配方校验、尺寸重置与实例/材质/降噪更新队列。

use super::*;

impl PathTracer {
    /// Charge the SDK's image buffer and requested scratch space to this view.
    /// Keep the lease until the synchronous filter and its buffers are destroyed.
    #[cfg(all(feature = "pathtrace-denoise-oidn", target_os = "macos"))]
    pub fn reserve_metal_denoise(&self, size: [u32; 2]) -> Result<ResourceLease, String> {
        use crate::pathtrace::denoise_oidn::MetalViewport;
        let bytes = MetalViewport::buffer_bytes(size)?
            .checked_add(u64::from(MetalViewport::MAX_MEMORY_MB) * 1024 * 1024)
            .ok_or("Metal OIDN allocation overflow")?;
        // Resizing allocates the replacement accumulation and sample count
        // before dropping the old targets. Leave room for a same-size swap
        // while an asynchronous filter is still winding down.
        let headroom =
            u64::from(size[0]) * u64::from(size[1]) * (u64::from(self.targets.layers) + 1) * 4;
        let budget = self.domain.budget();
        let device = budget.usage_summary();
        let required = bytes + headroom;
        if self
            .consumer
            .stats()
            .working_set_bytes
            .saturating_add(required)
            > self.consumer.limits().max_working_set_bytes
            || device.physical_bytes.saturating_add(required) > budget.limits().max_physical_bytes
        {
            return Err("Metal OIDN would displace viewport targets".into());
        }
        lease(&self.domain, &self.consumer, ResourceClass::Other, bytes)
    }

    pub fn prepare_pipeline(
        domain: Arc<DeviceResources>,
        scene: &PreparedScene,
        abi: TraceAbi,
    ) -> Result<TracePipelinePreparation, String> {
        let budget = domain.budget().clone();
        let cache = domain.shared(move || PipelineCache::new(budget));
        cache.prepare(
            &domain,
            TraceTransportSpecialization::for_prepared(scene, abi),
        )
    }

    pub fn pipeline_pool_stats(domain: &DeviceResources) -> super::super::TracePipelinePoolStats {
        let budget = domain.budget().clone();
        let cache = domain.shared(move || PipelineCache::new(budget));
        cache.stats()
    }

    pub fn interactive_geometry_busy(_error: &str) -> bool {
        false
    }

    pub fn new(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        Self::new_with_abi(domain, scene, width, height, TraceAbi::Compact4)
    }

    pub fn new_with_abi(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        width: u32,
        height: u32,
        abi: TraceAbi,
    ) -> Result<Self, String> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err("PathTracer dimensions must be in 1..=8192".into());
        }
        let limits = domain.device().limits();
        let required_slots = match abi {
            TraceAbi::Compact4 => 4,
            TraceAbi::Extended8 => 8,
        };
        if limits.max_storage_buffers_per_shader_stage < required_slots {
            return Err("Device does not satisfy requested storage buffer ABI".into());
        }
        if limits.max_storage_textures_per_shader_stage < 2 {
            return Err("Device does not support two storage textures per compute stage".into());
        }

        let consumer = domain
            .budget()
            .register_consumer(ConsumerKind::Workbench, ConsumerBudgetLimits::default())
            .map_err(|e| e.to_string())?;
        let budget = domain.budget().clone();
        let cache = domain.shared(move || PipelineCache::new(budget));
        let luts = SharedTraceLuts::acquire(&domain);
        let device = domain.device();
        let queue = domain.queue();

        // 1. BVH buffer (pad with extra TLAS headroom for dynamic refits).
        let bvh_bytes_raw: &[u8] = bytemuck::cast_slice(&scene.bvh_nodes);
        let bvh_cap = (bvh_bytes_raw.len() as u64).max(32);
        let bvh_lease = lease(&domain, &consumer, ResourceClass::Geometry, bvh_cap)?;
        let bvh_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.scene_bvh"),
            size: bvh_cap,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !bvh_bytes_raw.is_empty() {
            queue.write_buffer(&bvh_buf, 0, bvh_bytes_raw);
        }

        // 2. Geometry stream buffer (`instances | triangles | vertices`).
        let geo_bytes_raw: &[u8] = bytemuck::cast_slice(&scene.geo_stream);
        let geo_cap = (geo_bytes_raw.len() as u64).max(16);
        let geo_lease = lease(&domain, &consumer, ResourceClass::Geometry, geo_cap)?;
        let geo_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.scene_geo"),
            size: geo_cap,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !geo_bytes_raw.is_empty() {
            queue.write_buffer(&geo_buf, 0, geo_bytes_raw);
        }

        // 3. Material + TextureInfo + Light acceleration buffer.
        let ml_bytes_raw: &[u8] = bytemuck::cast_slice(&scene.mat_light_stream);
        let ml_cap = (ml_bytes_raw.len() as u64 + 4096).max(64);
        let ml_lease = lease(&domain, &consumer, ResourceClass::Material, ml_cap)?;
        let ml_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.scene_mat_light"),
            size: ml_cap,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !ml_bytes_raw.is_empty() {
            queue.write_buffer(&ml_buf, 0, ml_bytes_raw);
        }

        // 4. Skyline material texture atlas (`Rgba8Unorm`, `D2Array`).
        let aw = scene.atlas.width.max(1);
        let ah = scene.atlas.height.max(1);
        let al = scene.atlas.layers.max(1);
        let atlas_bytes = u64::from(aw) * u64::from(ah) * u64::from(al) * 4;
        let atlas_lease = lease(&domain, &consumer, ResourceClass::Texture, atlas_bytes)?;
        let atlas_t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.atlas"),
            size: wgpu::Extent3d {
                width: aw,
                height: ah,
                depth_or_array_layers: al,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if !scene.atlas.data.is_empty() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &atlas_t,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &scene.atlas.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(aw * 4),
                    rows_per_image: Some(ah),
                },
                wgpu::Extent3d {
                    width: aw,
                    height: ah,
                    depth_or_array_layers: al,
                },
            );
        }
        let atlas_view = atlas_t.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        // 5. HDR environment texture (`Rgba32Float`) + 2D marginal/conditional CDF (`R32Float`).
        let ew = scene.env_cdf.env_width.max(1);
        let eh = scene.env_cdf.env_height.max(1);
        let env_bytes_raw: &[u8] = bytemuck::cast_slice(&scene.env_cdf.env_rgba32f);
        let env_lease = lease(
            &domain,
            &consumer,
            ResourceClass::Texture,
            u64::from(ew) * u64::from(eh) * 16,
        )?;
        let env_t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.env_tex"),
            size: wgpu::Extent3d {
                width: ew,
                height: eh,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if !env_bytes_raw.is_empty() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &env_t,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                env_bytes_raw,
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
        }
        let env_view = env_t.create_view(&wgpu::TextureViewDescriptor::default());

        let cw = scene.env_cdf.cdf_width.max(1);
        let ch = scene.env_cdf.cdf_height.max(1);
        let cdf_bytes_raw: &[u8] = bytemuck::cast_slice(&scene.env_cdf.cdf_r32f);
        let cdf_lease = lease(
            &domain,
            &consumer,
            ResourceClass::Texture,
            u64::from(cw) * u64::from(ch) * 4,
        )?;
        let cdf_t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.env_cdf"),
            size: wgpu::Extent3d {
                width: cw,
                height: ch,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if !cdf_bytes_raw.is_empty() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &cdf_t,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                cdf_bytes_raw,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(cw * 4),
                    rows_per_image: Some(ch),
                },
                wgpu::Extent3d {
                    width: cw,
                    height: ch,
                    depth_or_array_layers: 1,
                },
            );
        }
        let cdf_view = cdf_t.create_view(&wgpu::TextureViewDescriptor::default());

        // 6. Uniform buffers and dummy pack storage.
        let u_trace_sz = size_of::<TraceParamsGpu>() as u64;
        let u_util_sz = size_of::<UtilityParamsGpu>() as u64;
        let trace_uniform = ManagedBuffer {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.trace_uniform"),
                size: u_trace_sz,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            lease: lease(&domain, &consumer, ResourceClass::Other, u_trace_sz)?,
        };
        let clear_uniform = ManagedBuffer {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.clear_uniform"),
                size: u_util_sz,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            lease: lease(&domain, &consumer, ResourceClass::Other, u_util_sz)?,
        };
        let pack_uniform = ManagedBuffer {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.pack_uniform"),
                size: u_util_sz,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            lease: lease(&domain, &consumer, ResourceClass::Other, u_util_sz)?,
        };
        let dummy_pack_storage = ManagedBuffer {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.dummy_pack"),
                size: SNAPSHOT_RECORD_BYTES as u64,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            lease: lease(
                &domain,
                &consumer,
                ResourceClass::Other,
                SNAPSHOT_RECORD_BYTES as u64,
            )?,
        };

        let targets = AccumulationTargets::create(&domain, &consumer, width, height, 10)?;
        let initial_scene_bytes = (bvh_bytes_raw.len()
            + geo_bytes_raw.len()
            + ml_bytes_raw.len()
            + scene.atlas.data.len()
            + env_bytes_raw.len()
            + cdf_bytes_raw.len()) as u64;

        let material_records = scene.material_records.clone();
        let tex_info_vec4_offset = scene.tex_info_vec4_offset;
        let analytic_light_vec4_offset = scene.analytic_light_vec4_offset;
        let analytic_light_count = scene.analytic_light_count;
        let analytic_light_weight = scene.analytic_light_weight;
        let emissive_tri_vec4_offset = scene.emissive_tri_vec4_offset;
        let emissive_tri_count = scene.emissive_tri_count;
        let light_tree_vec4_offset = scene.light_tree_vec4_offset;
        let light_tree_node_count = scene.light_tree_node_count;
        let emissive_total_power = scene.emissive_total_power;
        let tlas_node_count = scene.tlas_node_count;

        Ok(Self {
            domain,
            consumer,
            cache,
            luts,
            scene,
            abi,
            identity: Arc::new(AtomicU64::new(
                NEXT_TRACER_IDENTITY.fetch_add(1, Ordering::Relaxed),
            )),
            static_profile: None,
            bvh_buffer: ManagedBuffer {
                buffer: bvh_buf,
                lease: bvh_lease,
            },
            bvh_byte_capacity: bvh_cap,
            geo_buffer: ManagedBuffer {
                buffer: geo_buf,
                lease: geo_lease,
            },
            mat_light_buffer: ManagedBuffer {
                buffer: ml_buf,
                lease: ml_lease,
            },
            mat_light_byte_capacity: ml_cap,
            material_records,
            tex_info_vec4_offset,
            analytic_light_vec4_offset,
            analytic_light_count,
            analytic_light_weight,
            emissive_tri_vec4_offset,
            emissive_tri_count,
            light_tree_vec4_offset,
            light_tree_node_count,
            emissive_total_power,
            tlas_node_count,
            atlas_tex: ManagedTexture {
                texture: atlas_t,
                view: atlas_view,
                lease: atlas_lease,
            },
            env_tex: ManagedTexture {
                texture: env_t,
                view: env_view,
                lease: env_lease,
            },
            env_cdf_tex: ManagedTexture {
                texture: cdf_t,
                view: cdf_view,
                lease: cdf_lease,
            },
            trace_uniform,
            clear_uniform,
            pack_uniform,
            dummy_pack_storage,
            initial_upload_reported: false,
            initial_scene_bytes,
            targets,
            denoised_target: None,
            gpu_denoise: Mutex::new(None),
            trace_version: 0,
            pending_denoised: None,
            pending_refit: None,
            pending_material_patches: BTreeMap::new(),
            epoch: 1,
            host_view_tag: 0,
            needs_gpu_clear: true,
            presented: None,
            pending_publication: None,
        })
    }

    pub fn actual_abi(&self) -> TraceAbi {
        self.abi
    }

    pub fn has_guide_layers(&self) -> bool {
        self.targets.layers >= 10
    }

    pub fn device_resources(&self) -> &Arc<DeviceResources> {
        &self.domain
    }

    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    pub fn set_host_view_tag(&mut self, tag: u64) {
        self.host_view_tag = tag;
    }

    pub fn host_view_tag(&self) -> u64 {
        self.host_view_tag
    }

    pub fn presented_view(&self) -> Option<PresentedView> {
        self.presented
    }

    pub fn presentation_size(&self) -> Option<(u32, u32)> {
        self.presented.map(|v| v.size)
    }

    pub fn has_presentation(&self) -> bool {
        self.presented.is_some()
    }

    pub fn preparation_progress(&self) -> (u64, u64) {
        (1, 1)
    }

    pub fn publication_pending(&self) -> bool {
        self.pending_publication.is_some()
    }

    pub fn discard_pending_publication(&mut self) {
        self.pending_publication = None;
    }

    pub(in super::super::super) fn poll_publication(&mut self) -> bool {
        let Some((view, state)) = &self.pending_publication else {
            return false;
        };
        match state.load(Ordering::Acquire) {
            1 => {
                let v = *view;
                self.pending_publication = None;
                self.presented = Some(v);
                true
            }
            2 => {
                self.pending_publication = None;
                true
            }
            _ => false,
        }
    }

    pub(in super::super::super) fn retire_cancelled_publication(&mut self) -> bool {
        if self
            .pending_publication
            .as_ref()
            .is_some_and(|(_, s)| s.load(Ordering::Acquire) != 0)
        {
            self.pending_publication = None;
            true
        } else {
            false
        }
    }

    pub(in super::super::super) fn static_recipe_identity(&self) -> Arc<AtomicU64> {
        self.identity.clone()
    }

    pub(in super::super) fn validate_static_recipe_pristine(
        &self,
        config: &super::super::job::StaticRecipeConfig,
    ) -> Result<(), String> {
        if self.static_profile.is_some()
            || self.pending_refit.is_some()
            || !self.pending_material_patches.is_empty()
            || self.pending_denoised.is_some()
            || self.denoised_target.is_some()
            || self.epoch != config.epoch
            || (self.targets.width, self.targets.height) != config.size
        {
            return Err("Tracer is not in pristine state for static recipe qualification".into());
        }
        Ok(())
    }

    pub(in super::super) fn attach_static_recipe_profile(
        &mut self,
        profile: Arc<StaticRecipeProfile>,
    ) {
        self.static_profile = Some(profile);
    }

    pub(in super::super) fn matches_static_recipe_profile(
        &self,
        profile: &StaticRecipeProfile,
    ) -> bool {
        Arc::ptr_eq(&self.domain, &profile.domain)
            && Arc::ptr_eq(&self.identity, &profile.tracer_identity)
            && (self.targets.width, self.targets.height) == profile.config.size
    }

    pub(in super::super::super) fn validate_requested_settings(
        &self,
        settings: TraceSettings,
    ) -> Result<(), String> {
        validate_scene_settings(&self.scene, settings)
    }

    pub(super) fn ensure_target_layers(&mut self, settings: TraceSettings) -> Result<(), String> {
        let has_catcher = settings.debug_mode == 0
            && settings.background_mode != 0
            && settings.shadow_catcher.is_some();
        let needed = AccumulationTargets::required_layers(settings.debug_mode, has_catcher);
        if self.targets.layers < needed {
            self.targets = AccumulationTargets::create(
                &self.domain,
                &self.consumer,
                self.targets.width,
                self.targets.height,
                needed,
            )?;
        }
        Ok(())
    }

    pub fn resize(
        &mut self,
        width: u32,
        height: u32,
        settings: TraceSettings,
    ) -> Result<(), String> {
        let has_catcher = settings.debug_mode == 0
            && settings.background_mode != 0
            && settings.shadow_catcher.is_some();
        let layers = AccumulationTargets::required_layers(settings.debug_mode, has_catcher).max(10);
        self.targets =
            AccumulationTargets::create(&self.domain, &self.consumer, width, height, layers)?;
        self.denoised_target = None;
        self.pending_denoised = None;
        self.pending_publication = None;
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.trace_version = self.trace_version.wrapping_add(1);
        if let Ok(mut guard) = self.gpu_denoise.lock() {
            *guard = None;
        }
        self.needs_gpu_clear = true;
        Ok(())
    }

    pub fn reset(&mut self, settings: TraceSettings) -> Result<(), String> {
        self.ensure_target_layers(settings)?;
        self.denoised_target = None;
        self.pending_denoised = None;
        self.pending_publication = None;
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.trace_version = self.trace_version.wrapping_add(1);
        if let Ok(mut guard) = self.gpu_denoise.lock()
            && let Some(ws) = guard.as_mut()
        {
            ws.cached_key = None;
        }
        self.needs_gpu_clear = true;
        Ok(())
    }

    pub fn queue_instance_refit(
        &mut self,
        candidate: Arc<InstanceRefitCandidate>,
    ) -> Result<bool, String> {
        if candidate.instance_records.len()
            != self.scene.instance_count() * GPU_INSTANCE_VEC4_STRIDE
        {
            return Err("Instance refit candidate count does not match prepared scene".into());
        }
        self.pending_refit = Some(candidate);
        Ok(true)
    }

    pub(in super::super::super) fn instance_refit_pending(&self) -> bool {
        self.pending_refit.is_some()
    }

    pub(in super::super::super) fn encode_instance_refit_preparation(
        &mut self,
        _encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        work: &mut super::super::job_work::EncodedJobWork,
    ) -> Result<(), String> {
        let Some(candidate) = self.pending_refit.take() else {
            return Ok(());
        };
        let queue = self.domain.queue();
        let device = self.domain.device();

        // Update TLAS prefix in `bvh_buffer` (keep static BLAS suffix intact).
        let mut new_bvh = Vec::with_capacity(
            candidate.tlas_nodes.len()
                + (self.scene.bvh_nodes.len() - self.scene.tlas_node_count as usize),
        );
        new_bvh.extend_from_slice(&candidate.tlas_nodes);
        let old_blas = &self.scene.bvh_nodes[self.scene.tlas_node_count as usize..];
        let delta = candidate.tlas_nodes.len() as i64 - self.scene.tlas_node_count as i64;
        for n in old_blas {
            let mut shifted = *n;
            if shifted.count == 0 {
                shifted.left_first = (shifted.left_first as i64 + delta) as u32;
            }
            new_bvh.push(shifted);
        }
        let mut inst_records = candidate.instance_records.clone();
        let tlas_cnt = candidate.tlas_nodes.len() as u32;
        for idx in 0..self.scene.instance_count() {
            let base = idx * GPU_INSTANCE_VEC4_STRIDE;
            // Recompute BLAS root for each instance from scene mesh BLAS offsets.
            let mesh_idx = self.scene.instance_meshes[idx].0;
            let blas_off: u32 = self.scene.meshes[..mesh_idx]
                .iter()
                .map(|m| m.bvh_nodes.len() as u32)
                .sum();
            inst_records[base + 9][0] = tlas_cnt + blas_off;
        }

        let bvh_bytes: &[u8] = bytemuck::cast_slice(&new_bvh);
        let inst_bytes: &[u8] = bytemuck::cast_slice(&inst_records);
        let (ml_stream, tex_off, ana_off, emi_off, tree_off) = assemble_mat_light_stream(
            &self.material_records,
            &self.scene.atlas.infos,
            &candidate.light_accel.analytic_lights,
            &candidate.light_accel.emissive_triangles,
            &candidate.light_accel.light_tree,
        );
        let ml_bytes: &[u8] = bytemuck::cast_slice(&ml_stream);

        let upload_total = (bvh_bytes.len() + inst_bytes.len() + ml_bytes.len()) as u64;
        budget
            .reserve_dynamic_upload(upload_total)
            .map_err(|e| e.to_string())?;

        if bvh_bytes.len() as u64 > self.bvh_byte_capacity {
            let cap = (bvh_bytes.len() as u64).max(32);
            let l = lease(&self.domain, &self.consumer, ResourceClass::Geometry, cap)?;
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.scene_bvh.refit"),
                size: cap,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.bvh_buffer = ManagedBuffer {
                buffer: buf,
                lease: l,
            };
            self.bvh_byte_capacity = cap;
        }
        queue.write_buffer(&self.bvh_buffer.buffer, 0, bvh_bytes);
        queue.write_buffer(&self.geo_buffer.buffer, 0, inst_bytes);

        if ml_bytes.len() as u64 > self.mat_light_byte_capacity {
            let cap = (ml_bytes.len() as u64 + 1024).max(64);
            let l = lease(&self.domain, &self.consumer, ResourceClass::Material, cap)?;
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.scene_mat_light.refit"),
                size: cap,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.mat_light_buffer = ManagedBuffer {
                buffer: buf,
                lease: l,
            };
            self.mat_light_byte_capacity = cap;
        }
        queue.write_buffer(&self.mat_light_buffer.buffer, 0, ml_bytes);

        self.tlas_node_count = tlas_cnt;
        self.tex_info_vec4_offset = tex_off;
        self.analytic_light_vec4_offset = ana_off;
        self.analytic_light_count = candidate.light_accel.analytic_lights.len() as u32;
        self.analytic_light_weight = candidate.light_accel.analytic_total_weight;
        self.emissive_tri_vec4_offset = emi_off;
        self.emissive_tri_count = candidate.light_accel.emissive_triangles.len() as u32;
        self.light_tree_vec4_offset = tree_off;
        self.light_tree_node_count = candidate.light_accel.light_tree.len() as u32;
        self.emissive_total_power = candidate.light_accel.emissive_total_power;
        self.needs_gpu_clear = true;
        work.unclassified_work_path = true;

        pins.retain_resource(&self.bvh_buffer.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.geo_buffer.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.mat_light_buffer.lease)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn queue_material_factors(&mut self, updates: &[(usize, f32, f32)]) -> Result<(), String> {
        let mat_count = self.scene.material_count();
        for &(idx, metallic, roughness) in updates {
            if idx >= mat_count
                || !metallic.is_finite()
                || !roughness.is_finite()
                || !(0.0..=1.0).contains(&metallic)
                || !(0.0..=1.0).contains(&roughness)
            {
                return Err(
                    "Material preview factors require a valid index and finite 0–1 values".into(),
                );
            }
        }
        for &(idx, metallic, roughness) in updates {
            self.pending_material_patches
                .insert(idx, (metallic, roughness));
        }
        Ok(())
    }

    pub(super) fn flush_material_patches(
        &mut self,
        budget: &mut FrameResourceBudget,
    ) -> Result<bool, String> {
        if self.pending_material_patches.is_empty() {
            return Ok(false);
        }
        let patch_bytes = (self.pending_material_patches.len() * 16) as u64;
        budget
            .reserve_dynamic_upload(patch_bytes)
            .map_err(|e| e.to_string())?;
        let queue = self.domain.queue();
        let patches = std::mem::take(&mut self.pending_material_patches);
        for (idx, (metallic, roughness)) in patches {
            let rec_off = idx * GPU_MATERIAL_VEC4_STRIDE + 1;
            self.material_records[rec_off][0] = metallic.to_bits();
            self.material_records[rec_off][1] = roughness.to_bits();
            let byte_off = (rec_off * 16) as u64;
            queue.write_buffer(
                &self.mat_light_buffer.buffer,
                byte_off,
                bytemuck::bytes_of(&self.material_records[rec_off]),
            );
        }
        self.needs_gpu_clear = true;
        Ok(true)
    }

    pub fn queue_denoised_image(&mut self, image: Arc<TraceImage>) -> Result<(), String> {
        image.validate_diagnostics()?;
        let count = (image.width as usize)
            .checked_mul(image.height as usize)
            .filter(|&n| n == image.pixels.len() && n > 0)
            .ok_or("Denoised image dimensions do not match pixel array")?;
        if let Some(cat) = &image.shadow_catcher
            && cat.len() != count
        {
            return Err("Denoised shadow catcher dimensions mismatch".into());
        }
        let max_dimension = self
            .domain
            .device()
            .limits()
            .max_texture_dimension_2d
            .min(8192);
        if image.width.max(image.height) > max_dimension {
            return Err("Denoised image exceeds trace target dimensions".into());
        }
        self.pending_denoised = Some(DenoisedUpload {
            image,
            target: None,
            next_pixel: 0,
        });
        Ok(())
    }

    pub fn discard_denoised_image(&mut self) {
        self.pending_denoised = None;
        self.denoised_target = None;
    }

    /// Only complete, retired images are visible to resolve.
    pub fn has_denoised_image(&self) -> bool {
        self.denoised_target.is_some()
    }

    pub(in super::super) fn pending_denoised_cpu_bytes(&self) -> u64 {
        self.pending_denoised.as_ref().map_or(0, |upload| {
            upload
                .image
                .retained_layout_bytes()
                .map_or(u64::MAX, |bytes| {
                    (bytes as u64).saturating_add(4 * size_of::<usize>() as u64)
                })
        })
    }

    pub(in super::super) fn has_pending_denoise(&self) -> bool {
        self.pending_denoised
            .as_ref()
            .is_some_and(|upload| (upload.next_pixel as usize) < upload.image.pixels.len())
    }

    pub(in super::super) fn retire_denoised_image(&mut self) -> bool {
        if let Some(upload) = self
            .pending_denoised
            .take_if(|upload| upload.next_pixel as usize == upload.image.pixels.len())
        {
            self.denoised_target = upload.target;
            return true;
        }
        false
    }

    pub(in super::super) fn encode_denoised_image(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<bool, String> {
        let Some(upload) = &mut self.pending_denoised else {
            return Ok(false);
        };
        let image = &upload.image;
        let planes = if image.shadow_catcher.is_some() { 7 } else { 4 };
        // The previous GPU preview may need all filter passes while the new
        // image is incomplete. Tiny frames can still run an unfiltered resolve.
        let limits = budget.limits();
        let mut reserve = size_of::<ResolveParamsGpu>() as u64;
        let filters = (GpuDenoiseMode::Strong.steps().len() + 2) as u64
            * size_of::<DenoiseParamsGpu>() as u64;
        if limits.upload_bytes >= reserve + filters + u64::from(planes * 4) {
            reserve += filters;
        }
        let cap = budget
            .cpu_prepare_remaining()
            .min(budget.upload_remaining().saturating_sub(reserve))
            .min(4 * 1024 * 1024) as u32;
        let plane_cap = cap / planes;
        if plane_cap < 4 {
            if limits.cpu_prepare_bytes < u64::from(planes * 4)
                || limits.upload_bytes < reserve + u64::from(planes * 4)
            {
                return Err("Frame budget cannot fit a denoised pixel and resolve".into());
            }
            return Ok(false);
        }

        // Multi-row copies include staging padding. A small allowance can still
        // copy a partial row with no row-stride requirement, even on wide images.
        let x = upload.next_pixel % image.width;
        let y = upload.next_pixel / image.width;
        let stride = (image.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let (width, rows, pitch) = if x == 0 && plane_cap >= stride {
            (
                image.width,
                (plane_cap / stride).min(image.height - y),
                stride,
            )
        } else {
            let width = (plane_cap / 4).min(image.width - x);
            (width, 1, width * 4)
        };
        let plane_bytes = pitch * rows;
        let bytes = u64::from(plane_bytes * planes);
        budget
            .reserve_dynamic_upload(bytes)
            .map_err(|e| e.to_string())?;
        if upload.target.is_none() {
            upload.target = Some(denoised_texture(&self.domain, &self.consumer, image)?);
        }
        let target = upload.target.as_ref().unwrap();
        let staging = lease(&self.domain, &self.consumer, ResourceClass::Upload, bytes)?;
        pins.retain_resources(&[&target.lease, &staging])
            .map_err(|e| e.to_string())?;

        // Pack directly into the leased staging buffer. Only the active row
        // width is copied to the texture, so row padding needs no CPU writes.
        let buffer = self.domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.denoised_upload"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: true,
        });
        {
            let mut mapped = buffer
                .get_mapped_range_mut(..)
                .map_err(|e| format!("Denoised staging mapping failed: {e}"))?;
            let mut words = mapped.slice(..).into_chunks::<4>().0;
            for channel in 0..planes {
                for row in 0..rows {
                    let start = (upload.next_pixel + row * image.width) as usize;
                    let source = start..start + width as usize;
                    let offset = ((channel * plane_bytes + row * pitch) / 4) as usize;
                    let dst = words.slice(offset..offset + width as usize);
                    if channel < 4 {
                        dst.write_iter(
                            image.pixels[source]
                                .iter()
                                .map(|p| p[channel as usize].to_ne_bytes()),
                        );
                    } else {
                        let catcher = image.shadow_catcher.as_ref().unwrap();
                        dst.write_iter(
                            catcher[source]
                                .iter()
                                .map(|p| p[(channel - 4) as usize].to_ne_bytes()),
                        );
                    }
                }
            }
        }
        buffer.unmap();
        budget
            .report_cpu_prepared(bytes)
            .map_err(|e| e.to_string())?;
        // Encode copies on the host encoder so abandoning it cannot leak a
        // write into the next submission. Resolve reads catcher layers 10..13.
        for channel in 0..planes {
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: u64::from(channel * plane_bytes),
                        bytes_per_row: (rows > 1).then_some(pitch),
                        rows_per_image: None,
                    },
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &target.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x,
                        y,
                        z: if channel < 4 { channel } else { channel + 6 },
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width,
                    height: rows,
                    depth_or_array_layers: 1,
                },
            );
        }
        upload.next_pixel += width * rows;
        Ok(true)
    }
}

fn denoised_texture(
    domain: &DeviceResources,
    consumer: &ConsumerLease,
    image: &TraceImage,
) -> Result<ManagedTexture, String> {
    let layers = if image.shadow_catcher.is_some() {
        13
    } else {
        4
    };
    let bytes = u64::from(image.width) * u64::from(image.height) * u64::from(layers) * 4;
    let lease = lease(domain, consumer, ResourceClass::ViewTarget, bytes)?;
    let texture = domain.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("render.pathtrace.denoised_target"),
        size: wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    Ok(ManagedTexture {
        texture,
        view,
        lease,
    })
}
