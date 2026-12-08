//! EffectRenderer 托管资源域模式的帧准备、资源租约预留与渲染编码实现。

use super::*;

impl EffectRenderer {
    /// Synchronous compatibility preparation; source uploads are immediate and do not consume
    /// a host frame allowance. Formal hosts use prepare_managed_with_budget instead.
    /// Camera/order/instances remain frozen and private; immutable texture/proxy data share.
    pub fn prepare_managed(
        &mut self,
        inputs: &[EffectRenderInput<'_>],
        camera: EffectCamera,
    ) -> Result<PreparedEffects, EffectRenderError> {
        if inputs.iter().any(|i| !i.frame.volumes.is_empty()) {
            return Err(EffectRenderError::Invalid(
                "volume effects require frame-budgeted preparation",
            ));
        }
        let (cpu, particles, surfaces) = self.collect_cpu_frame(inputs, camera, false)?;
        self.prepare_cpu_frame(cpu, particles, surfaces, camera)
    }
    pub(super) fn collect_cpu_frame(
        &self,
        inputs: &[EffectRenderInput<'_>],
        camera: EffectCamera,
        defer_geometry: bool,
    ) -> Result<(CpuFrame, usize, usize), EffectRenderError> {
        validate_camera(camera)?;
        let managed = self.managed.as_ref().ok_or(EffectRenderError::Invalid(
            "managed prepare requires a device resource domain",
        ))?;
        if !managed.consumer.is_valid() {
            return Err(ResourceBudgetError::DeviceLost.into());
        }
        if inputs.len() > self.limits.max_instances {
            return Err(EffectRenderError::Budget("instances"));
        }
        let mut instance_ids = BTreeSet::new();
        let mut particles = 0usize;
        let mut surfaces = 0usize;
        let mut volumes = 0usize;
        let mut volume_steps = 0u32;
        for input in inputs {
            if !instance_ids.insert(input.instance_id) {
                return Err(EffectRenderError::Invalid("duplicate instance identity"));
            }
            if input.frame.particles.len() > 4096
                || input.frame.surfaces.len() > 4
                || input.frame.volumes.len() > cell_3d::effects::MAX_VOLUMES
            {
                return Err(EffectRenderError::Budget(
                    "per-effect particles or surfaces",
                ));
            }
            volumes = volumes
                .checked_add(input.frame.volumes.len())
                .ok_or(EffectRenderError::Budget("volumes"))?;
            for volume in &input.frame.volumes {
                volume_steps = volume_steps
                    .checked_add(volume.ray_steps)
                    .ok_or(EffectRenderError::Budget("volume ray steps"))?;
            }
            particles = particles
                .checked_add(input.frame.particles.len())
                .ok_or(EffectRenderError::Budget("particles"))?;
            surfaces = surfaces
                .checked_add(input.frame.surfaces.len())
                .ok_or(EffectRenderError::Budget("surfaces"))?;
        }
        if particles > self.limits.max_particles || surfaces > self.limits.max_surfaces {
            return Err(EffectRenderError::Budget("scene particles or surfaces"));
        }
        if volumes > self.limits.max_volumes || volume_steps > self.limits.max_volume_ray_steps {
            return Err(EffectRenderError::Budget(
                "scene volumes or total volume ray steps",
            ));
        }
        if volumes != 0
            && volume::UNIFORM_BYTES > self.device.limits().max_uniform_buffer_binding_size
        {
            return Err(EffectRenderError::Budget("volume uniform size"));
        }
        let instance_bytes =
            (particles + surfaces).max(1) as u64 * std::mem::size_of::<Instance>() as u64;
        let frame_bytes = instance_bytes
            .checked_add(64 + volumes as u64 * volume::UNIFORM_BYTES)
            .ok_or(EffectRenderError::Budget("frame upload"))?;
        if frame_bytes > self.limits.max_frame_bytes
            || instance_bytes > self.device.limits().max_buffer_size
        {
            return Err(EffectRenderError::Budget("frame upload"));
        }
        let mut cpu = CpuFrame::new(defer_geometry);
        for input in inputs {
            let mut texture_keys = BTreeSet::new();
            let mut particle_ids = BTreeSet::new();
            let mut surface_ids = BTreeSet::new();
            for particle in &input.frame.particles {
                if !particle_ids.insert(&particle.id) {
                    return Err(EffectRenderError::Invalid("duplicate particle identity"));
                }
                if !particle.size.is_finite() || particle.size < 0. {
                    return Err(EffectRenderError::Invalid("particle size"));
                }
                let mut matrix = identity();
                matrix[0][..3].copy_from_slice(&camera.right.map(|v| v * particle.size));
                matrix[1][..3].copy_from_slice(&camera.up.map(|v| v * particle.size));
                matrix[2][..3].copy_from_slice(&camera.scene.forward.map(|v| -v * particle.size));
                matrix[3][..3].copy_from_slice(&particle.position);
                texture_keys.insert(cpu.push(
                    &SurfaceGeometry::Quad { size: [1., 1.] },
                    &particle.output,
                    matrix,
                    particle.color,
                    (input.instance_id, SortId::Particle(particle.id.clone())),
                    CpuDrawContext {
                        resources: input.resources,
                        camera,
                        limits: self.limits,
                        managed,
                    },
                )?);
            }
            for surface in &input.frame.surfaces {
                if !surface_ids.insert(&surface.id) {
                    return Err(EffectRenderError::Invalid("duplicate surface identity"));
                }
                texture_keys.insert(cpu.push(
                    &surface.geometry,
                    &surface.output,
                    surface.transform,
                    surface.color,
                    (input.instance_id, SortId::Surface(surface.id.clone())),
                    CpuDrawContext {
                        resources: input.resources,
                        camera,
                        limits: self.limits,
                        managed,
                    },
                )?);
            }
            let mut volume_ids = BTreeSet::new();
            for draw in &input.frame.volumes {
                if !volume_ids.insert(&draw.id) {
                    return Err(EffectRenderError::Invalid("duplicate volume identity"));
                }
                let texture = cpu.texture(
                    input.resources,
                    &draw.mask.texture,
                    self.limits,
                    &self.device,
                )?;
                let volume = volume::collect(
                    draw,
                    texture,
                    input.instance_id,
                    camera,
                    &cpu.textures[&texture],
                )?;
                texture_keys.insert(texture);
                cpu.volumes.push(volume);
            }
            let bytes = texture_keys
                .iter()
                .map(|key| cpu.textures[key].bytes)
                .sum::<u64>();
            if texture_keys.len() > 32 || bytes > 64 * 1024 * 1024 {
                return Err(EffectRenderError::Budget("per-effect full mip textures"));
            }
        }
        cpu.draws
            .sort_unstable_by(|a, b| b.depth.total_cmp(&a.depth).then(a.id.cmp(&b.id)));
        cpu.volumes
            .sort_unstable_by(|a, b| b.depth.total_cmp(&a.depth).then(a.id.cmp(&b.id)));
        Ok((cpu, particles, surfaces))
    }
    pub(super) fn prepare_cpu_frame(
        &mut self,
        cpu: CpuFrame,
        particles: usize,
        surfaces: usize,
        camera: EffectCamera,
    ) -> Result<PreparedEffects, EffectRenderError> {
        let managed = self
            .managed
            .as_ref()
            .ok_or(EffectRenderError::Invalid("managed resource domain"))?;
        let instance_bytes =
            (particles + surfaces).max(1) as u64 * std::mem::size_of::<Instance>() as u64;
        let frame_bytes = instance_bytes + 64 + cpu.volumes.len() as u64 * volume::UNIFORM_BYTES;
        let mut instances: Vec<_> = cpu.draws.iter().map(|draw| draw.instance).collect();
        if instances.is_empty() {
            instances.push(bytemuck::Zeroable::zeroed());
        }
        let resources = managed.resources.clone();
        let consumer = managed.consumer.clone();
        let texture_pool = managed.textures.clone();
        let geometry_pool = managed.geometries.clone();
        let auxiliary = managed.auxiliary.clone();
        let _volume_hold = (!cpu.volumes.is_empty())
            .then(|| auxiliary.volumes.peek(volume::support_key()))
            .flatten();
        let variants: BTreeSet<_> = cpu
            .draws
            .iter()
            .map(|draw| auxiliary::variant(draw.blend))
            .collect();
        // Protect existing dependencies through validation and any admission-pressure cleanup.
        let cached_support = auxiliary.support.peek(auxiliary::key(None));
        let cached_pipelines: Vec<_> = variants
            .iter()
            .filter_map(|v| {
                auxiliary
                    .pipelines
                    .peek(auxiliary::key(Some(auxiliary::blend(*v))))
            })
            .collect();
        // This may release only unused view-local bindings. Older PreparedEffects retain theirs;
        // physical pools additionally honor lease-only pins from submitted frames.
        self.managed
            .as_mut()
            .unwrap()
            .bindings
            .retain(|key, value| cpu.textures.contains_key(key) || Arc::strong_count(value) > 1);
        let transaction = resources.allocation_transaction();
        let mut upload_pins = transaction.new_upload_frame()?;
        if cpu.textures.len() > resources.budget().limits().max_frame_pins {
            return Err(ResourceBudgetError::LimitExceeded("FX upload pin count").into());
        }
        let camera_key = private_frame_key(b"cell.fx.camera.v1")?;
        let instances_key = private_frame_key(b"cell.fx.instances.v1")?;
        let mut requests = BTreeMap::new();
        for (&key, value) in &cpu.textures {
            requests.insert(
                key,
                ResourceInfo {
                    class: ResourceClass::Texture,
                    bytes: value.bytes,
                },
            );
        }
        for (&key, value) in &cpu.geometries {
            requests.insert(
                key,
                ResourceInfo {
                    class: ResourceClass::Geometry,
                    bytes: value.bytes,
                },
            );
        }
        requests.insert(
            camera_key,
            ResourceInfo {
                class: ResourceClass::Instance,
                bytes: 64,
            },
        );
        requests.insert(
            instances_key,
            ResourceInfo {
                class: ResourceClass::Instance,
                bytes: instance_bytes,
            },
        );
        for item in &cpu.volumes {
            requests.insert(
                item.key,
                ResourceInfo {
                    class: ResourceClass::Instance,
                    bytes: volume::UNIFORM_BYTES,
                },
            );
        }
        if !cpu.volumes.is_empty() {
            requests.insert(volume::support_key(), auxiliary::info());
        }
        requests.insert(auxiliary::key(None), auxiliary::info());
        for variant in &variants {
            requests.insert(
                auxiliary::key(Some(auxiliary::blend(*variant))),
                auxiliary::info(),
            );
        }
        if requests.len() > resources.budget().limits().max_frame_pins {
            return Err(ResourceBudgetError::LimitExceeded("FX prepared pin count").into());
        }
        let mut reservations = reserve_managed_frame(
            resources.budget(),
            &consumer,
            &texture_pool,
            &geometry_pool,
            &auxiliary,
            &requests,
        )?;
        let mut leases = Vec::new();
        let volume_support = if cpu.volumes.is_empty() {
            None
        } else {
            let acquired = auxiliary
                .volumes
                .acquire_reserved(reservations.remove(&volume::support_key()).unwrap(), || {
                    Ok::<_, EffectRenderError>(volume::Support::new(&self.device))
                })?;
            leases.push(acquired.lease);
            Some(acquired.resource)
        };
        let support = auxiliary
            .support
            .acquire_reserved(reservations.remove(&auxiliary::key(None)).unwrap(), || {
                Ok::<_, EffectRenderError>(auxiliary::Support::new(&self.device))
            })?;
        leases.push(support.lease);
        let support = support.resource;
        let mut pipelines = BTreeMap::new();
        for variant in variants {
            let blend = auxiliary::blend(variant);
            let acquired = auxiliary.pipelines.acquire_reserved(
                reservations.remove(&auxiliary::key(Some(blend))).unwrap(),
                || auxiliary::Pipeline::new(&self.device, support.clone(), blend),
            )?;
            leases.push(acquired.lease);
            pipelines.insert(variant, acquired.resource);
        }
        drop(cached_pipelines);
        drop(cached_support);
        let mut textures = BTreeMap::new();
        let mut geometries = BTreeMap::new();
        let mut stats = EffectRenderStats {
            particles,
            surfaces,
            volumes: cpu.volumes.len(),
            texture_bytes: cpu.texture_bytes,
            geometry_bytes: cpu.geometry_bytes,
            frame_upload_bytes: frame_bytes,
            ..Default::default()
        };
        // All geometry and private buffers are allocated before queue writes. Any failure before
        // the texture loop therefore has no unsubmitted upload to retire.
        for (key, mut value) in cpu.geometries {
            let acquired = geometry_pool.acquire_reserved(
                reservations.remove(&key).unwrap(),
                || -> Result<Geometry, EffectRenderError> {
                    let (vertices, indices) = value
                        .data
                        .take()
                        .ok_or(EffectRenderError::Invalid("missing prepared proxy"))?;
                    Ok(Geometry {
                        _source: value.source.clone(),
                        vertices: self.device.create_buffer_init(
                            &wgpu::util::BufferInitDescriptor {
                                label: Some("effects.shared.proxy.vertices"),
                                contents: bytemuck::cast_slice(&vertices),
                                usage: wgpu::BufferUsages::VERTEX,
                            },
                        ),
                        indices: self.device.create_buffer_init(
                            &wgpu::util::BufferInitDescriptor {
                                label: Some("effects.shared.proxy.indices"),
                                contents: bytemuck::cast_slice(&indices),
                                usage: wgpu::BufferUsages::INDEX,
                            },
                        ),
                        vertex_range: 0..vertices.len() as u64
                            * std::mem::size_of::<Vertex>() as u64,
                        index_range: 0..indices.len() as u64 * 4,
                        count: indices.len() as u32,
                        center: value.center,
                        bytes: value.bytes,
                    })
                },
            )?;
            if acquired.created {
                stats.geometry_upload_bytes += acquired.resource.bytes;
            }
            leases.push(acquired.lease);
            geometries.insert(key, acquired.resource);
            drop(value.cached);
        }
        let mut instance_reservation = reservations.remove(&instances_key).unwrap();
        let mut camera_reservation = reservations.remove(&camera_key).unwrap();
        let instances = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("effects.frozen.instances"),
                contents: bytemuck::cast_slice(&instances),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let camera_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("effects.frozen.camera"),
                contents: bytemuck::cast_slice(&camera.scene.view_projection),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let camera_binding = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effects.frozen.camera.binding"),
            layout: &support.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        leases.push(instance_reservation.try_commit()?);
        leases.push(camera_reservation.try_commit()?);
        let mut uploaded = false;
        for (key, source) in cpu.textures {
            let acquired = texture_pool.acquire_reserved(
                reservations.remove(&key).unwrap(),
                || -> Result<TextureAllocation, EffectRenderError> {
                    Ok(if let Some(mips) = &source.verified {
                        upload_texture(
                            &self.device,
                            resources.queue(),
                            mips.iter().map(AsRef::as_ref),
                        )
                    } else {
                        upload_texture(
                            &self.device,
                            resources.queue(),
                            std::iter::once(source.base.as_ref()),
                        )
                    })
                },
            )?;
            if acquired.created {
                stats.texture_upload_bytes += acquired.resource.bytes;
                upload_pins.retain_resource(&acquired.lease)?;
                uploaded = true;
            }
            let binding = if let Some(binding) = self.managed.as_ref().unwrap().bindings.get(&key) {
                binding.clone()
            } else {
                let binding = Arc::new(ManagedTexture {
                    binding: self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("effects.shared.texture.binding"),
                        layout: &support.texture_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(
                                    &acquired.resource.view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(&support.sampler),
                            },
                        ],
                    }),
                    _source: source.base,
                    _verified: source.verified,
                    _allocation: acquired.resource,
                    _support: support.clone(),
                });
                self.managed
                    .as_mut()
                    .unwrap()
                    .bindings
                    .insert(key, binding.clone());
                binding
            };
            leases.push(acquired.lease);
            textures.insert(key, binding);
        }
        if uploaded {
            transaction.submit_tracked(
                self.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("effects.resource.upload"),
                    })
                    .finish(),
                upload_pins,
            )?;
        }
        let mut draws: Vec<ManagedDraw> = Vec::new();
        for (index, draw) in cpu.draws.into_iter().enumerate() {
            let texture = textures[&draw.texture].clone();
            let geometry = geometries[&draw.geometry].clone();
            if let Some(previous) = draws.last_mut().filter(|last| {
                last.blend == draw.blend
                    && Arc::ptr_eq(&last.texture, &texture)
                    && Arc::ptr_eq(&last.geometry, &geometry)
            }) {
                previous.range.end = index as u32 + 1;
            } else {
                draws.push(ManagedDraw {
                    texture,
                    geometry,
                    blend: draw.blend,
                    range: index as u32..index as u32 + 1,
                });
            }
        }
        let mut volumes = Vec::with_capacity(cpu.volumes.len());
        for item in cpu.volumes {
            let texture = textures[&item.texture].clone();
            let reservation = reservations.remove(&item.key).unwrap();
            let (draw, lease) = volume::prepare(
                &self.device,
                item,
                texture,
                volume_support.as_ref().unwrap(),
                reservation,
            )?;
            volumes.push(draw);
            leases.push(lease);
        }
        stats.draw_calls = draws.len() + volumes.len();
        Ok(PreparedEffects {
            camera: camera_binding,
            _camera_buffer: camera_buffer,
            instances,
            draws: Vec::new(),
            stats,
            managed: Some(ManagedFrame {
                budget: resources.budget().clone(),
                draws,
                pipelines,
                volumes,
                volume_support,
                _support: support,
                leases,
            }),
        })
    }
}

pub(super) fn reserve_managed_frame(
    budget: &DeviceBudget,
    consumer: &ConsumerLease,
    textures: &TexturePool,
    geometry: &SharedGpuPool<Geometry>,
    auxiliary: &auxiliary::Auxiliary,
    requests: &BTreeMap<PhysicalKey, ResourceInfo>,
) -> Result<BTreeMap<PhysicalKey, Reservation>, EffectRenderError> {
    let attempt = || -> Result<BTreeMap<PhysicalKey, Reservation>, ResourceBudgetError> {
        let mut result = BTreeMap::new();
        for (&key, &info) in requests {
            let reservation = budget.reserve(consumer, key, info)?;
            if reservation.allocation_state()?
                == crate::core::resource_budget::AllocationState::Waiting
            {
                return Err(ResourceBudgetError::Busy);
            }
            result.insert(key, reservation);
        }
        Ok(result)
    };
    match attempt() {
        Ok(result) => return Ok(result),
        Err(error) => {
            if !matches!(
                error,
                ResourceBudgetError::DeviceBudgetExceeded | ResourceBudgetError::LimitExceeded(_)
            ) {
                return Err(error.into());
            }
            let logical = consumer.stats();
            let extra_logical = requests
                .iter()
                .filter(|(key, _)| !consumer.contains_resource(**key))
                .try_fold(0u64, |n, (_, info)| {
                    n.checked_add(info.bytes)
                        .ok_or(ResourceBudgetError::Overflow)
                })?;
            let extra_count = requests
                .keys()
                .filter(|key| !consumer.contains_resource(**key))
                .count();
            if logical
                .working_set_bytes
                .checked_add(extra_logical)
                .is_none_or(|n| n > consumer.limits().max_working_set_bytes)
                || logical.resources.saturating_add(extra_count) > consumer.limits().max_resources
            {
                return Err(ResourceBudgetError::ConsumerBudgetExceeded.into());
            }
            let state = budget.stats();
            let extra = requests
                .iter()
                .filter(|(key, _)| budget.resource_info(**key).is_none())
                .try_fold(0u64, |n, (_, info)| {
                    n.checked_add(info.bytes)
                        .ok_or(ResourceBudgetError::Overflow)
                })?;
            let count = requests
                .keys()
                .filter(|key| budget.resource_info(**key).is_none())
                .count();
            let reclaim = textures
                .reclaimable_bytes()
                .saturating_add(geometry.reclaimable_bytes());
            let reclaim_count = textures
                .reclaimable_entries()
                .saturating_add(geometry.reclaimable_entries())
                .saturating_add(auxiliary.reclaimable_entries());
            if state
                .physical_bytes
                .saturating_sub(reclaim)
                .checked_add(extra)
                .is_none_or(|n| n > budget.limits().max_physical_bytes)
                || state
                    .physical_resources
                    .saturating_sub(reclaim_count)
                    .saturating_add(count)
                    > budget.limits().max_resources
                || reclaim_count == 0
            {
                return Err(error.into());
            }
            textures.clear_unused();
            geometry.clear_unused();
            auxiliary.clear_unused();
        }
    }
    attempt().map_err(Into::into)
}

