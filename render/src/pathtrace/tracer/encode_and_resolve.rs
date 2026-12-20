//! PathTracer 分块光线追踪编码、快照分块回读编码与最终解析/降噪输出通道。

use super::*;

impl PathTracer {
    #[allow(clippy::too_many_arguments)]
    pub(in super::super::super) fn encode_tile(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        camera: TraceCamera,
        settings: TraceSettings,
        tile: TraceTile,
        adaptive_sweep: Option<u32>,
        write_guides: bool,
        publish_on_complete: bool,
        work: &mut super::super::job_work::EncodedJobWork,
    ) -> Result<(), String> {
        validate_scene_settings(&self.scene, settings)?;
        self.ensure_target_layers(settings)?;
        if self.flush_material_patches(budget)? {
            work.unclassified_work_path = true;
        }

        let spec = TraceTransportSpecialization::for_prepared(&self.scene, self.abi);
        let pipeline = self
            .cache
            .acquire_trace(self.domain.device(), &self.consumer, spec)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&pipeline.lease)
            .map_err(|e| e.to_string())?;

        let width = self.targets.width;
        let height = self.targets.height;
        let cam_frame = super::super::camera::frame(camera, width, height)?;

        let uniform_upload = size_of::<TraceParamsGpu>() as u64
            + if self.needs_gpu_clear {
                size_of::<UtilityParamsGpu>() as u64
            } else {
                0
            };
        budget
            .reserve_dynamic_upload(uniform_upload)
            .map_err(|e| e.to_string())?;

        if !self.initial_upload_reported {
            work.scene_upload_bytes = self.initial_scene_bytes;
            self.initial_upload_reported = true;
        }

        let queue = self.domain.queue();
        let device = self.domain.device();

        if self.needs_gpu_clear {
            let clear_u = UtilityParamsGpu {
                dims: [width, height, self.targets.layers, 0],
                chunk: [0, 0, self.epoch, 0],
            };
            queue.write_buffer(&self.clear_uniform.buffer, 0, bytemuck::bytes_of(&clear_u));
            let clear_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.pathtrace.clear_bg"),
                layout: &pipeline.resource.util_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.clear_uniform.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.targets.output_tex.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(
                            &self.targets.sample_count_tex.view,
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.dummy_pack_storage.buffer.as_entire_binding(),
                    },
                ],
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("render.pathtrace.clear_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline.resource.clear_pipeline);
            pass.set_bind_group(0, &clear_bg, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
            drop(pass);
            pins.retain_resource(&self.clear_uniform.lease)
                .map_err(|e| e.to_string())?;
            pins.retain_resource(&self.dummy_pack_storage.lease)
                .map_err(|e| e.to_string())?;
            self.needs_gpu_clear = false;
        }

        let sampling_mode = match settings.sampling {
            RecipeSampling::CounterHash => 0u32,
            RecipeSampling::Sobol4 => 1u32,
        };
        // Box subpixel filter preserves exact primary coverage and OIDN guide conditioning.
        let sampling_bits = sampling_mode | (1u32 << 2);
        let mode_bits = (settings.background_mode & 7)
            | ((settings.debug_mode & 7) << 3)
            | (u32::from(settings.hide_rect_lights_from_camera) << 6)
            | (u32::from(settings.conservative_roulette) << 7)
            | (u32::from(adaptive_sweep.is_some()) << 8)
            | (u32::from(adaptive_sweep == Some(31)) << 10)
            | (u32::from(adaptive_sweep.is_some_and(|sweep| sweep >= 32 && sweep % 8 != 7)) << 9);
        let total_rot = self.scene.env_rotation + settings.environment_rotation;
        let (sin_rot, cos_rot) = total_rot.sin_cos();
        let env_gain = self.scene.env_intensity * settings.environment_intensity;
        let filter_glossy_floor = match settings.normal_filter {
            RecipeNormalFilter::Renormalize => 0.0f32,
            RecipeNormalFilter::UnitMeanVmfGgx => 0.35f32,
        };
        let filter_glossy = settings.filter_glossy.max(filter_glossy_floor);
        let catcher = if settings.debug_mode == 0 && settings.background_mode != 0 {
            settings
                .shadow_catcher
                .map_or([0.0; 4], |c| [c.ground_height, 0.0, 1e18, 1.0])
        } else {
            [0.0; 4]
        };
        let [dome_params, dome_center] = settings
            .grounded_background
            .map_or([[0.0; 4]; 2], |d| d.uniforms());

        let params_gpu = TraceParamsGpu {
            cam_pos_ortho: [
                camera.position[0],
                camera.position[1],
                camera.position[2],
                if cam_frame.orthographic { 1.0 } else { 0.0 },
            ],
            cam_right_near: [
                cam_frame.right[0],
                cam_frame.right[1],
                cam_frame.right[2],
                camera.near,
            ],
            cam_up_far: [
                cam_frame.up[0],
                cam_frame.up[1],
                cam_frame.up[2],
                camera.far.unwrap_or(0.0),
            ],
            cam_forward_clamp_dir: [
                cam_frame.forward[0],
                cam_frame.forward[1],
                cam_frame.forward[2],
                settings.clamp_direct,
            ],
            dims_tile: [width, height, tile.start, tile.count],
            bounces: [
                settings.max_bounces,
                settings.diffuse_bounces,
                settings.glossy_bounces,
                settings.roulette_start,
            ],
            sampling_flags: [
                settings.seed,
                sampling_bits,
                mode_bits,
                u32::from(write_guides && settings.debug_mode == 0),
            ],
            env_and_clamp: [env_gain, cos_rot, sin_rot, settings.clamp_indirect],
            env_cdf_info: [
                self.scene.env_cdf.env_width,
                self.scene.env_cdf.env_height,
                self.scene.env_cdf.cdf_width,
                self.scene.env_cdf.cdf_height,
            ],
            light_offsets: [
                self.tex_info_vec4_offset,
                self.analytic_light_vec4_offset,
                self.analytic_light_count,
                self.emissive_tri_vec4_offset,
            ],
            light_tree_info: [
                self.emissive_tri_count,
                self.light_tree_vec4_offset,
                self.light_tree_node_count,
                self.tlas_node_count,
            ],
            light_weights: [
                self.analytic_light_weight,
                self.emissive_total_power,
                self.scene.env_cdf.total_integral,
                filter_glossy,
            ],
            shadow_catcher: catcher,
            dome_params,
            dome_center,
            pad: [0; 4],
        };
        queue.write_buffer(
            &self.trace_uniform.buffer,
            0,
            bytemuck::bytes_of(&params_gpu),
        );

        let trace_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.pathtrace.trace_bg"),
            layout: &pipeline.resource.trace_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.trace_uniform.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.bvh_buffer.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.geo_buffer.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.mat_light_buffer.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.atlas_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.env_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&self.env_cdf_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&self.luts.turquin_view),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(&self.luts.blue_noise_view),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::Sampler(&self.luts.linear_clamp_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::TextureView(&self.targets.output_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(
                        &self.targets.sample_count_tex.view,
                    ),
                },
            ],
        });

        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("render.pathtrace.megakernel_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline.resource.trace_pipeline);
            pass.set_bind_group(0, &trace_bg, &[]);
            pass.dispatch_workgroups(tile.count.div_ceil(64), 1, 1);
        }

        for r in [
            &self.trace_uniform.lease,
            &self.bvh_buffer.lease,
            &self.geo_buffer.lease,
            &self.mat_light_buffer.lease,
            &self.atlas_tex.lease,
            &self.env_tex.lease,
            &self.env_cdf_tex.lease,
        ] {
            pins.retain_resource(r).map_err(|e| e.to_string())?;
        }
        self.targets.pin_frame(pins)?;
        self.trace_version = self.trace_version.wrapping_add(1);

        work.sampling_tile = Some(tile);
        if publish_on_complete {
            let pub_state = Arc::new(AtomicU8::new(0));
            let state_cb = pub_state.clone();
            struct PubGuard(Arc<AtomicU8>);
            impl Drop for PubGuard {
                fn drop(&mut self) {
                    let _ = self
                        .0
                        .compare_exchange(0, 2, Ordering::Release, Ordering::Relaxed);
                }
            }
            let guard = PubGuard(state_cb);
            encoder.on_submitted_work_done(move || {
                guard.0.store(1, Ordering::Release);
            });
            self.pending_publication = Some((
                PresentedView {
                    size: (width, height),
                    epoch: self.epoch,
                    camera,
                    settings,
                    host_view_tag: self.host_view_tag,
                },
                pub_state,
            ));
        }
        Ok(())
    }

    pub(in super::super::super) fn begin_snapshot_readback(
        &self,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
    ) -> Result<ReadbackTicket, String> {
        if (self.targets.width, self.targets.height) != size || self.needs_gpu_clear {
            return Err("Snapshot requested before current view targets were sampled".into());
        }
        let total_pixels = size
            .0
            .checked_mul(size.1)
            .filter(|&n| n > 0)
            .ok_or("Invalid snapshot dimensions")?;
        let layout = readback::SnapshotLayout::new(settings);
        if self.targets.layers
            < AccumulationTargets::required_layers(settings.debug_mode, layout.catcher)
        {
            return Err("Snapshot requested before all guide layers were sampled".into());
        }
        let chunk_cap = total_pixels.min(layout.chunk_pixels());
        let bytes = u64::from(chunk_cap) * layout.pixel_bytes as u64;
        let pack_lease = lease(&self.domain, &self.consumer, ResourceClass::Readback, bytes)?;
        let pack_buf = self.domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.snapshot_pack_storage"),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let generation = crate::core::frame_resources::FrameDemand::allocate_readback_generation()
            .map_err(|e| e.to_string())?;
        Ok(ReadbackTicket {
            generation,
            width: size.0,
            height: size.1,
            epoch: self.epoch,
            camera,
            settings,
            total_pixels,
            next_offset: 0,
            layout,
            pack_storage: ManagedBuffer {
                buffer: pack_buf,
                lease: pack_lease,
            },
            inflight: None,
            partial: None,
            finished: false,
        })
    }

    pub(in super::super::super) fn validate_readback_origin(
        &self,
        ticket: &ReadbackTicket,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
    ) -> Result<(), String> {
        if ticket.epoch != self.epoch
            || ticket.camera != camera
            || ticket.settings != settings
            || (ticket.width, ticket.height) != size
        {
            return Err("Snapshot readback origin no longer matches active view".into());
        }
        Ok(())
    }

    pub(in super::super::super) fn encode_snapshot_chunk(
        &self,
        ticket: &mut ReadbackTicket,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<(), String> {
        if !ticket.needs_snapshot_chunk() {
            return Err("Snapshot ticket has no pending chunk to encode".into());
        }
        let offset = ticket.next_offset;
        let count = (ticket.total_pixels - offset).min(ticket.layout.chunk_pixels());
        let byte_size = u64::from(count) * ticket.layout.pixel_bytes as u64;

        budget
            .reserve_dynamic_upload(size_of::<UtilityParamsGpu>() as u64)
            .map_err(|e| e.to_string())?;

        let spec = TraceTransportSpecialization::for_prepared(&self.scene, self.abi);
        let pipeline = self
            .cache
            .acquire_trace(self.domain.device(), &self.consumer, spec)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&pipeline.lease)
            .map_err(|e| e.to_string())?;

        let staging_lease = lease(
            &self.domain,
            &self.consumer,
            ResourceClass::Readback,
            byte_size,
        )?;
        let staging = self.domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.snapshot_staging"),
            size: byte_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let flags = u32::from(ticket.layout.guides) | (u32::from(ticket.layout.catcher) << 1);
        let pack_u = UtilityParamsGpu {
            dims: [ticket.width, ticket.height, self.targets.layers, flags],
            chunk: [offset, count, ticket.epoch, 0],
        };
        self.domain
            .queue()
            .write_buffer(&self.pack_uniform.buffer, 0, bytemuck::bytes_of(&pack_u));

        let pack_bg = self
            .domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.pathtrace.pack_bg"),
                layout: &pipeline.resource.util_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.pack_uniform.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.targets.output_tex.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(
                            &self.targets.sample_count_tex.view,
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: ticket.pack_storage.buffer.as_entire_binding(),
                    },
                ],
            });

        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("render.pathtrace.pack_snapshot_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline.resource.pack_pipeline);
            pass.set_bind_group(0, &pack_bg, &[]);
            pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
        }

        encoder.copy_buffer_to_buffer(&ticket.pack_storage.buffer, 0, &staging, 0, byte_size);

        pins.retain_resource(&self.pack_uniform.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&ticket.pack_storage.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&staging_lease)
            .map_err(|e| e.to_string())?;
        self.targets.pin_frame(pins)?;

        let signal = budget.create_readback_signal().map_err(|e| e.to_string())?;
        budget
            .register_readback(signal.clone())
            .map_err(|e| e.to_string())?;
        let generation = crate::core::frame_resources::FrameDemand::allocate_readback_generation()
            .map_err(|e| e.to_string())?;
        let result = Arc::new(Mutex::new(None));
        let guard = MapGuard {
            result: result.clone(),
            signal,
            finished: false,
        };
        let staging_map = staging.clone();
        encoder.map_buffer_on_submit(&staging_map, wgpu::MapMode::Read, .., move |res| {
            guard.finish(res.map_err(ReadbackCompletionError::Map));
        });

        ticket.next_offset = offset + count;
        ticket.generation = generation;
        ticket.inflight = Some(InflightChunk {
            staging,
            _lease: staging_lease,
            result,
            pixel_offset: offset,
            pixel_count: count,
            generation,
        });
        Ok(())
    }

    pub fn encode_resolve(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        target: TraceResolveTarget<'_>,
        exposure: f32,
    ) -> Result<(), String> {
        self.encode_resolve_profile(
            encoder,
            pins,
            budget,
            target,
            exposure,
            RecipeDisplayProfile::default(),
        )
    }

    pub fn encode_resolve_profile(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        target: TraceResolveTarget<'_>,
        exposure: f32,
        profile: RecipeDisplayProfile,
    ) -> Result<(), String> {
        self.encode_resolve_profile_with_denoise(
            encoder,
            pins,
            budget,
            target,
            exposure,
            profile,
            GpuDenoiseMode::Off,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn encode_resolve_profile_with_denoise(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        target: TraceResolveTarget<'_>,
        exposure: f32,
        profile: RecipeDisplayProfile,
        denoise: GpuDenoiseMode,
    ) -> Result<(), String> {
        self.encode_resolve_filtered(
            encoder,
            pins,
            budget,
            target,
            exposure,
            profile,
            TraceResolveFilters {
                denoise,
                ..Default::default()
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn encode_resolve_filtered(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        target: TraceResolveTarget<'_>,
        exposure: f32,
        profile: impl Into<TraceDisplayProfile>,
        filters: TraceResolveFilters,
    ) -> Result<(), String> {
        let TraceResolveFilters {
            denoise,
            sharpness,
            background,
            shadow_opacity,
        } = filters;
        if !(0.0..=1.0).contains(&sharpness) {
            return Err("Resolve sharpness must be in [0, 1]".into());
        }
        if !shadow_opacity.is_finite() || !(0.0..=1.0).contains(&shadow_opacity) {
            return Err("Resolve shadow opacity must be in [0, 1]".into());
        }
        if target.size.0 == 0 || target.size.1 == 0 {
            return Err("Resolve target dimensions must be non-zero".into());
        }
        let scale = crate::display::exposure_gain(exposure)?;
        let Some(presented) = self.presented else {
            return Err("Cannot resolve before first path-traced sweep is presented".into());
        };

        let u_bytes = size_of::<ResolveParamsGpu>() as u64;
        budget
            .reserve_dynamic_upload(u_bytes)
            .map_err(|e| e.to_string())?;

        let device = self.domain.device();
        let display = self
            .cache
            .acquire_display(device, &self.consumer)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&display.lease)
            .map_err(|e| e.to_string())?;

        let active_src = &self.targets;
        let source = if let Some(denoised) = &self.denoised_target {
            pins.retain_resource(&denoised.lease)
                .map_err(|e| e.to_string())?;
            denoised
        } else {
            active_src.pin_frame(pins)?;
            &active_src.output_tex
        };

        let run_gpu_denoise = denoise != GpuDenoiseMode::Off
            && self.denoised_target.is_none()
            && presented.settings.debug_mode == 0
            && active_src.layers >= 10;

        let mut ws_guard = self.gpu_denoise.lock().unwrap_or_else(|e| e.into_inner());
        let mut use_denoised = false;
        if run_gpu_denoise {
            let need_alloc = ws_guard
                .as_ref()
                .is_none_or(|ws| ws.width != active_src.width || ws.height != active_src.height);
            if need_alloc {
                *ws_guard = Some(GpuDenoiseWorkspace::create(
                    &self.domain,
                    &self.consumer,
                    active_src.width,
                    active_src.height,
                )?);
            }
            if let Some(ws) = ws_guard.as_mut() {
                ws.pin_frame(pins)?;
                let cache_key = (
                    presented.epoch,
                    self.trace_version,
                    denoise,
                    presented.settings.background_mode,
                );
                if ws.cached_key != Some(cache_key) {
                    let steps = denoise.steps();
                    let pass_count = (steps.len() + 2) as u64;
                    let dn_u_bytes = size_of::<DenoiseParamsGpu>() as u64;
                    budget
                        .reserve_dynamic_upload(dn_u_bytes * pass_count)
                        .map_err(|e| e.to_string())?;

                    let premult = u32::from(presented.settings.background_mode != 0);
                    // Bit 1 suppresses fireflies. Bit 2 enables line protection and bounded detail recovery.
                    let protect_detail = u32::from(denoise == GpuDenoiseMode::Standard);
                    let dn_flags = premult | (1 << 1) | (protect_detail << 2);
                    let weights = denoise.weights();
                    let gx = active_src.width.div_ceil(8);
                    let gy = active_src.height.div_ceil(8);

                    let dispatch_pass = |encoder: &mut wgpu::CommandEncoder,
                                         pins: &mut FramePins,
                                         pipeline: &wgpu::ComputePipeline,
                                         label: &str,
                                         step_size: u32,
                                         in_view: &wgpu::TextureView,
                                         out_view: &wgpu::TextureView|
                     -> Result<(), String> {
                        let params = DenoiseParamsGpu {
                            dims_step: [active_src.width, active_src.height, step_size, dn_flags],
                            weights,
                        };
                        let u_l = lease(
                            &self.domain,
                            &self.consumer,
                            ResourceClass::Upload,
                            dn_u_bytes,
                        )?;
                        let u_b = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some(label),
                            contents: bytemuck::bytes_of(&params),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });
                        pins.retain_resource(&u_l).map_err(|e| e.to_string())?;
                        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some(label),
                            layout: &display.resource.denoise_layout,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: u_b.as_entire_binding(),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::TextureView(
                                        &active_src.output_tex.view,
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 2,
                                    resource: wgpu::BindingResource::TextureView(
                                        &active_src.sample_count_tex.view,
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 3,
                                    resource: wgpu::BindingResource::TextureView(in_view),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 4,
                                    resource: wgpu::BindingResource::TextureView(out_view),
                                },
                            ],
                        });
                        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some(label),
                            timestamp_writes: None,
                        });
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(0, &bg, &[]);
                        pass.dispatch_workgroups(gx, gy, 1);
                        Ok(())
                    };

                    // Pass 0: prepare + firefly clamp + albedo demodulation -> ping
                    dispatch_pass(
                        encoder,
                        pins,
                        &display.resource.denoise_prepare_pipeline,
                        "render.pathtrace.denoise_prepare",
                        1,
                        &ws.pong.view,
                        &ws.ping.view,
                    )?;
                    let mut current_in_is_pong = false;

                    // Passes 1..N: multi-scale À-Trous wavelet steps
                    for &step in steps {
                        let (in_v, out_v) = if current_in_is_pong {
                            (&ws.pong.view, &ws.ping.view)
                        } else {
                            (&ws.ping.view, &ws.pong.view)
                        };
                        dispatch_pass(
                            encoder,
                            pins,
                            &display.resource.denoise_step_pipeline,
                            "render.pathtrace.denoise_step",
                            step,
                            in_v,
                            out_v,
                        )?;
                        current_in_is_pong = !current_in_is_pong;
                    }

                    // Final pass: albedo remodulation + coverage restore
                    let (in_v, out_v) = if current_in_is_pong {
                        (&ws.pong.view, &ws.ping.view)
                    } else {
                        (&ws.ping.view, &ws.pong.view)
                    };
                    dispatch_pass(
                        encoder,
                        pins,
                        &display.resource.denoise_remodulate_pipeline,
                        "render.pathtrace.denoise_remodulate",
                        1,
                        in_v,
                        out_v,
                    )?;
                    ws.result_is_pong = !current_in_is_pong;
                    ws.cached_key = Some(cache_key);
                }
                use_denoised = true;
            }
        }

        let profile_id = match profile.into() {
            TraceDisplayProfile::Recipe(recipe) => crate::display::profile_index(recipe),
            TraceDisplayProfile::Filmic => 2,
        };
        let has_catcher = presented.settings.debug_mode == 0
            && presented.settings.background_mode != 0
            && presented.settings.shadow_catcher.is_some()
            && source.texture.depth_or_array_layers() >= 13;
        let encode_srgb = !target.format.is_srgb()
            && matches!(
                target.format,
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
            );
        let flags =
            u32::from(has_catcher) | (u32::from(encode_srgb) << 1) | (u32::from(use_denoised) << 2);

        let source_size = (source.texture.width(), source.texture.height());
        let detail = if sharpness > 0.0
            && presented.settings.debug_mode == 0
            && (use_denoised || self.has_denoised_image())
            && target.size == source_size
        {
            sharpness
        } else {
            0.0
        };
        let can_override_bg =
            presented.settings.debug_mode == 0 && presented.settings.background_mode != 0;
        let (effective_bg_mode, bg_top, bg_bottom) = if can_override_bg {
            match background {
                TraceResolveBackground::Default => (
                    presented.settings.background_mode,
                    [0.0, 0.0, 0.0, shadow_opacity],
                    [0.0; 4],
                ),
                TraceResolveBackground::Transparent => (
                    4u32,
                    [0.0, 0.0, 0.0, shadow_opacity],
                    [0.0; 4],
                ),
                TraceResolveBackground::Solid(rgb) => (
                    5u32,
                    [rgb[0].max(0.0), rgb[1].max(0.0), rgb[2].max(0.0), shadow_opacity],
                    [rgb[0].max(0.0), rgb[1].max(0.0), rgb[2].max(0.0), 0.0],
                ),
                TraceResolveBackground::StudioGradient {
                    top,
                    bottom,
                    vignette,
                } => (
                    5u32,
                    [top[0].max(0.0), top[1].max(0.0), top[2].max(0.0), shadow_opacity],
                    [
                        bottom[0].max(0.0),
                        bottom[1].max(0.0),
                        bottom[2].max(0.0),
                        vignette.clamp(0.0, 1.0),
                    ],
                ),
            }
        } else {
            (
                presented.settings.background_mode,
                [0.0, 0.0, 0.0, shadow_opacity],
                [0.0; 4],
            )
        };
        let resolve_u = ResolveParamsGpu {
            sizes: [source_size.0, source_size.1, target.size.0, target.size.1],
            modes: [
                profile_id,
                effective_bg_mode,
                presented.settings.debug_mode,
                flags,
            ],
            exposure: [scale, detail, 0.0, 0.0],
            bg_top,
            bg_bottom,
        };
        let u_lease = lease(&self.domain, &self.consumer, ResourceClass::Upload, u_bytes)?;
        let u_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.pathtrace.resolve_uniform"),
            contents: bytemuck::bytes_of(&resolve_u),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        pins.retain_resource(&u_lease).map_err(|e| e.to_string())?;

        let denoised_view = if use_denoised {
            ws_guard
                .as_ref()
                .map_or(&display.resource.dummy_denoised_view, |ws| ws.result_view())
        } else {
            &display.resource.dummy_denoised_view
        };

        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.pathtrace.resolve_bg"),
            layout: &display.resource.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: u_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&source.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(denoised_view),
                },
            ],
        });
        drop(ws_guard);

        let render_pipeline = display.resource.render_pipeline_for(device, target.format);

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("render.pathtrace.resolve_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&render_pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
}
