//! EffectRenderer 传统独立设备模式的管线初始化、准备与编码实现。

use super::*;

impl EffectRenderer {
    pub fn new(device: Arc<wgpu::Device>, limits: EffectRenderLimits) -> Self {
        let support = auxiliary::Support::new(&device);
        let alpha = pipeline(&device, &support.layout, &support.shader, BlendMode::Alpha);
        let additive = pipeline(
            &device,
            &support.layout,
            &support.shader,
            BlendMode::Additive,
        );
        Self {
            device,
            limits,
            legacy: Some(LegacyPipelines {
                alpha,
                additive,
                support,
            }),
            textures: BTreeMap::new(),
            geometries: BTreeMap::new(),
            managed: None,
        }
    }
    /// Managed production entry: constructor creates no GPU objects. Preparation lazily creates
    /// only used blend variants after whole-candidate admission and uses the domain's own queue.
    /// The device-only constructor is eager compatibility and does not share/charge a domain.
    pub fn with_consumer(
        resources: Arc<DeviceResources>,
        limits: EffectRenderLimits,
        consumer: ConsumerLease,
    ) -> Result<Self, EffectRenderError> {
        if !resources.budget().owns_consumer(&consumer) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        if !consumer.is_valid() {
            return Err(ResourceBudgetError::DeviceLost.into());
        }
        let textures = resources.shared(|| TexturePool::new(resources.budget().clone()));
        let geometries =
            resources.shared(|| SharedGpuPool::<Geometry>::new(resources.budget().clone()));
        let auxiliary = resources.shared(|| auxiliary::Auxiliary::new(resources.budget().clone()));
        let streamed = streamed::StreamedEffects::new(&resources)?;
        Ok(Self {
            device: resources.shared_device(),
            limits,
            legacy: None,
            textures: BTreeMap::new(),
            geometries: BTreeMap::new(),
            managed: Some(ManagedRenderer {
                resources,
                consumer,
                textures,
                geometries,
                auxiliary,
                streamed,
                bindings: BTreeMap::new(),
            }),
        })
    }
    pub fn shared_auxiliary_stats(&self) -> Option<EffectAuxiliaryStats> {
        self.managed.as_ref().map(|managed| {
            let support = managed.auxiliary.support.stats().allocations;
            let volumes = managed.auxiliary.volumes.stats().allocations;
            EffectAuxiliaryStats {
                pipeline_creations: managed.auxiliary.pipelines.stats().allocations + volumes,
                layout_creations: (support + volumes) * 3,
                sampler_creations: support + volumes,
                shader_creations: support + volumes,
            }
        })
    }
    pub fn shared_pool_stats(&self) -> Option<(SharedGpuPoolStats, SharedGpuPoolStats)> {
        self.managed
            .as_ref()
            .map(|m| (m.geometries.stats(), m.textures.stats()))
    }
    /// Releases only cache entries no prepared frame still uses. Live older frames remain counted.
    pub fn clear_unused(&mut self) {
        if let Some(managed) = &mut self.managed {
            managed.bindings.retain(|_, v| Arc::strong_count(v) > 1);
            managed.textures.clear_unused();
            managed.geometries.clear_unused();
            managed.auxiliary.clear_unused();
        }
        self.textures.retain(|_, v| Arc::strong_count(v) > 1);
        self.geometries.retain(|_, v| Arc::strong_count(v) > 1);
    }
    /// Texture/proxy pool residency. For managed renderers this is device-wide shared residency
    /// (including compatible Static textures), not this consumer's working set or private buffers.
    /// Use PreparedEffects::stats for this sample and ConsumerLease::stats for consumer admission.
    pub fn resident_bytes(&self) -> (u64, u64) {
        if let Some(managed) = &self.managed {
            return (
                managed.textures.stats().bytes,
                managed.geometries.stats().bytes,
            );
        }
        (
            self.textures.values().map(|v| v.bytes).sum(),
            self.geometries.values().map(|v| v.bytes).sum(),
        )
    }
    /// Preparation is fallible; complete it before entering encode_with_linear_overlay.
    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        inputs: &[EffectRenderInput<'_>],
        camera: EffectCamera,
    ) -> Result<PreparedEffects, EffectRenderError> {
        if inputs.iter().any(|i| !i.frame.volumes.is_empty()) {
            return Err(EffectRenderError::Invalid(
                "volume effects require frame-budgeted preparation",
            ));
        }
        if self.managed.is_some() {
            return self.prepare_managed(inputs, camera);
        }
        validate_camera(camera)?;
        if inputs.len() > self.limits.max_instances {
            return Err(EffectRenderError::Budget("instances"));
        }
        let mut ids = BTreeSet::new();
        let mut particles = 0usize;
        let mut surfaces = 0usize;
        for input in inputs {
            if !ids.insert(input.instance_id) {
                return Err(EffectRenderError::Invalid("duplicate instance identity"));
            }
            particles = particles
                .checked_add(input.frame.particles.len())
                .ok_or(EffectRenderError::Budget("particles"))?;
            surfaces = surfaces
                .checked_add(input.frame.surfaces.len())
                .ok_or(EffectRenderError::Budget("surfaces"))?;
            let mut texture_keys = BTreeSet::new();
            let mut texture_bytes = 0u64;
            for output in input
                .frame
                .particles
                .iter()
                .map(|p| &p.output)
                .chain(input.frame.surfaces.iter().map(|s| &s.output))
            {
                if let Some(source) = input.resources.textures.get(&output.texture)
                    && texture_keys.insert(Arc::as_ptr(source) as usize)
                {
                    let bytes = u64::from(source.width)
                        .checked_mul(u64::from(source.height))
                        .and_then(|n| n.checked_mul(4))
                        .ok_or(EffectRenderError::Budget("texture dimensions"))?;
                    texture_bytes = texture_bytes
                        .checked_add(bytes)
                        .ok_or(EffectRenderError::Budget("effect textures"))?;
                }
            }
            if texture_keys.len() > 32 || texture_bytes > 64 * 1024 * 1024 {
                return Err(EffectRenderError::Budget("per-effect textures"));
            }
            if input.frame.particles.len() > 4096 || input.frame.surfaces.len() > 4 {
                return Err(EffectRenderError::Budget(
                    "per-effect particles or surfaces",
                ));
            }
        }
        if particles > self.limits.max_particles || surfaces > self.limits.max_surfaces {
            return Err(EffectRenderError::Budget("scene particles or surfaces"));
        }
        let frame_bytes =
            ((particles + surfaces).max(1) * std::mem::size_of::<Instance>()) as u64 + 64;
        if frame_bytes > self.limits.max_frame_bytes
            || frame_bytes > self.device.limits().max_buffer_size
        {
            return Err(EffectRenderError::Budget("frame upload"));
        }
        // Do not evict resources held by any previously committed frame. Idle cache entries whose
        // source is not part of this snapshot can be removed before admitting replacement resources.
        let wanted: BTreeSet<usize> = inputs
            .iter()
            .flat_map(|i| {
                i.resources
                    .textures
                    .values()
                    .map(|a| Arc::as_ptr(a) as usize)
            })
            .collect();
        self.textures
            .retain(|key, v| wanted.contains(key) || Arc::strong_count(v) > 1);
        let model_keys: BTreeSet<usize> = inputs
            .iter()
            .flat_map(|i| {
                i.resources
                    .primitives
                    .values()
                    .map(|a| Arc::as_ptr(a) as usize)
            })
            .collect();
        self.geometries.retain(|key, v| {
            !matches!(key,GeometryKey::Model(p) if !model_keys.contains(p))
                || Arc::strong_count(v) > 1
        });
        let result = self.prepare_inner(queue, inputs, camera, particles, surfaces, frame_bytes);
        if result.is_err() {
            self.clear_unused();
        }
        result
    }
    pub(super) fn prepare_inner(
        &mut self,
        queue: &wgpu::Queue,
        inputs: &[EffectRenderInput<'_>],
        camera: EffectCamera,
        particles: usize,
        surfaces: usize,
        frame_bytes: u64,
    ) -> Result<PreparedEffects, EffectRenderError> {
        let mut pending = Vec::with_capacity(particles + surfaces);
        let mut stats = EffectRenderStats {
            particles,
            surfaces,
            frame_upload_bytes: frame_bytes,
            ..Default::default()
        };
        for input in inputs {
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
                let texture = self.texture(queue, &particle.output, input.resources, &mut stats)?;
                let geometry = self.geometry(
                    &SurfaceGeometry::Quad { size: [1., 1.] },
                    input.resources,
                    &mut stats,
                )?;
                let instance = gpu_instance(
                    matrix,
                    particle.color,
                    &particle.output,
                    &texture.source,
                    camera.scene.origin,
                )?;
                pending.push(Pending {
                    depth: depth(matrix[3], camera.scene),
                    key: (input.instance_id, SortId::Particle(particle.id.clone())),
                    instance,
                    texture,
                    geometry,
                    blend: particle.output.blend,
                });
            }
            for surface in &input.frame.surfaces {
                if !surface_ids.insert(&surface.id) {
                    return Err(EffectRenderError::Invalid("duplicate surface identity"));
                }
                let texture = self.texture(queue, &surface.output, input.resources, &mut stats)?;
                let geometry = self.geometry(&surface.geometry, input.resources, &mut stats)?;
                let mut matrix = surface.transform;
                if let SurfaceGeometry::Quad { size } = surface.geometry {
                    for (row, scale) in matrix[..2].iter_mut().zip(size) {
                        for value in &mut row[..3] {
                            *value *= scale;
                        }
                    }
                }
                let instance = gpu_instance(
                    matrix,
                    surface.color,
                    &surface.output,
                    &texture.source,
                    camera.scene.origin,
                )?;
                pending.push(Pending {
                    depth: geometry_depth(matrix, geometry.center, camera.scene),
                    key: (input.instance_id, SortId::Surface(surface.id.clone())),
                    instance,
                    texture,
                    geometry,
                    blend: surface.output.blend,
                });
            }
        }
        pending.sort_unstable_by(|a, b| b.depth.total_cmp(&a.depth).then(a.key.cmp(&b.key)));
        let mut instances = Vec::with_capacity(pending.len().max(1));
        let mut draws: Vec<Draw> = Vec::new();
        for (index, item) in pending.into_iter().enumerate() {
            instances.push(item.instance);
            if let Some(last) = draws.last_mut().filter(|last| {
                last.blend == item.blend
                    && Arc::ptr_eq(&last.texture, &item.texture)
                    && Arc::ptr_eq(&last.geometry, &item.geometry)
            }) {
                last.range.end = index as u32 + 1;
            } else {
                draws.push(Draw {
                    texture: item.texture,
                    geometry: item.geometry,
                    blend: item.blend,
                    range: index as u32..index as u32 + 1,
                });
            }
        }
        if instances.is_empty() {
            instances.push(bytemuck::Zeroable::zeroed());
        }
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
        let camera = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effects.frozen.camera.binding"),
            layout: &self.legacy.as_ref().unwrap().support.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        stats.draw_calls = draws.len();
        (stats.texture_bytes, stats.geometry_bytes) = self.resident_bytes();
        Ok(PreparedEffects {
            camera,
            _camera_buffer: camera_buffer,
            instances,
            draws,
            stats,
            managed: None,
        })
    }
    /// Encodes exactly the prepared sample; never uploads, allocates, advances or submits.
    /// Pass must target Rgba16Float + readonly Depth32Float, single sample.
    pub fn encode(&self, prepared: &PreparedEffects, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, &prepared.camera, &[]);
        pass.set_vertex_buffer(1, prepared.instances.slice(..));
        if let Some(managed) = &prepared.managed {
            for draw in &managed.draws {
                pass.set_pipeline(&managed.pipelines[&auxiliary::variant(draw.blend)].pipeline);
                pass.set_bind_group(1, &draw.texture.binding, &[]);
                pass.set_vertex_buffer(
                    0,
                    draw.geometry
                        .vertices
                        .slice(draw.geometry.vertex_range.clone()),
                );
                pass.set_index_buffer(
                    draw.geometry
                        .indices
                        .slice(draw.geometry.index_range.clone()),
                    wgpu::IndexFormat::Uint32,
                );
                pass.draw_indexed(0..draw.geometry.count, 0, draw.range.clone());
            }
            return;
        }
        for draw in &prepared.draws {
            pass.set_pipeline(match draw.blend {
                BlendMode::Alpha => &self.legacy.as_ref().unwrap().alpha,
                BlendMode::Additive => &self.legacy.as_ref().unwrap().additive,
            });
            pass.set_bind_group(1, &draw.texture.binding, &[]);
            pass.set_vertex_buffer(
                0,
                draw.geometry
                    .vertices
                    .slice(draw.geometry.vertex_range.clone()),
            );
            pass.set_index_buffer(
                draw.geometry
                    .indices
                    .slice(draw.geometry.index_range.clone()),
                wgpu::IndexFormat::Uint32,
            );
            pass.draw_indexed(0..draw.geometry.count, 0, draw.range.clone());
        }
    }
    pub(super) fn texture(
        &mut self,
        queue: &wgpu::Queue,
        output: &EvaluatedOutput,
        resources: &EffectRenderResources,
        stats: &mut EffectRenderStats,
    ) -> Result<Arc<Texture>, EffectRenderError> {
        let source = resources
            .textures
            .get(&output.texture)
            .ok_or_else(|| EffectRenderError::Missing(format!("texture {:?}", output.texture)))?;
        let key = Arc::as_ptr(source) as usize;
        if source.format() != cell_3d::asset::PixelFormat::Rgba8Unorm {
            return Err(EffectRenderError::UnsupportedTexture(format!(
                "{:?}: RGBA16F is outside the effect color/alpha profile",
                output.texture
            )));
        }
        atlas_bounds(output.frame.as_ref(), source.width, source.height)?;
        if let Some(found) = self.textures.get(&key) {
            return Ok(found.clone());
        }
        let bytes = u64::from(source.width)
            .checked_mul(u64::from(source.height))
            .and_then(|bytes| bytes.checked_mul(4))
            .ok_or(EffectRenderError::Budget("texture dimensions"))?;
        if source.width == 0 || source.height == 0 || bytes != source.bytes().len() as u64 {
            return Err(EffectRenderError::Invalid("RGBA8 dimensions"));
        }
        if source.width.max(source.height)
            > self
                .limits
                .max_texture_dimension
                .min(self.device.limits().max_texture_dimension_2d)
            || self.textures.len() >= self.limits.max_textures
            || self
                .resident_bytes()
                .0
                .checked_add(bytes)
                .is_none_or(|v| v > self.limits.max_texture_bytes)
        {
            return Err(EffectRenderError::Budget("resident textures"));
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("effects.srgb-straight-alpha"),
            size: wgpu::Extent3d {
                width: source.width,
                height: source.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            source.bytes(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(source.width * 4),
                rows_per_image: Some(source.height),
            },
            wgpu::Extent3d {
                width: source.width,
                height: source.height,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&Default::default());
        let binding = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effects.texture.binding"),
            layout: &self.legacy.as_ref().unwrap().support.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(
                        &self.legacy.as_ref().unwrap().support.sampler,
                    ),
                },
            ],
        });
        let value = Arc::new(Texture {
            source: source.clone(),
            _texture: texture,
            binding,
            bytes,
        });
        self.textures.insert(key, value.clone());
        stats.texture_upload_bytes += bytes;
        Ok(value)
    }
    pub(super) fn geometry(
        &mut self,
        shape: &SurfaceGeometry,
        resources: &EffectRenderResources,
        stats: &mut EffectRenderStats,
    ) -> Result<Arc<Geometry>, EffectRenderError> {
        let (key, source) = match shape {
            SurfaceGeometry::Quad { size } => {
                if !size.iter().all(|v| v.is_finite() && *v > 0. && *v <= 10.) {
                    return Err(EffectRenderError::Invalid("quad size"));
                }
                (GeometryKey::Quad, None)
            }
            SurfaceGeometry::CylinderShell {
                radius,
                height,
                segments,
                pivot,
            } => {
                if ![radius, height]
                    .iter()
                    .all(|v| v.is_finite() && **v > 0. && **v <= 10.)
                    || !(8..=64).contains(segments)
                {
                    return Err(EffectRenderError::Invalid("cylinder dimensions"));
                }
                (
                    GeometryKey::Cylinder(
                        radius.to_bits(),
                        height.to_bits(),
                        *segments,
                        match pivot {
                            CylinderPivot::Center => 0,
                            CylinderPivot::Top => 1,
                            CylinderPivot::Bottom => 2,
                        },
                    ),
                    None,
                )
            }
            SurfaceGeometry::ModelPrimitive {
                model,
                node,
                primitive,
            } => {
                let source = resources
                    .primitives
                    .get(&EffectPrimitiveKey {
                        model: model.clone(),
                        node: node.clone(),
                        primitive: primitive.clone(),
                    })
                    .ok_or_else(|| {
                        EffectRenderError::Missing(format!(
                            "model primitive {model:?}/{node:?}/{primitive:?}"
                        ))
                    })?;
                (
                    GeometryKey::Model(Arc::as_ptr(source) as usize),
                    Some(source.clone()),
                )
            }
        };
        if let Some(found) = self.geometries.get(&key) {
            return Ok(found.clone());
        }
        let (vertices, indices) = geometry_data(shape, source.as_deref())?;
        let bytes = (vertices.len() * std::mem::size_of::<Vertex>() + indices.len() * 4) as u64;
        if bytes > self.device.limits().max_buffer_size
            || self
                .resident_bytes()
                .1
                .checked_add(bytes)
                .is_none_or(|n| n > self.limits.max_geometry_bytes)
        {
            // Procedural shapes may change when a newly authored resource is loaded.
            self.geometries.retain(|_, v| Arc::strong_count(v) > 1);
            if bytes > self.device.limits().max_buffer_size
                || self
                    .resident_bytes()
                    .1
                    .checked_add(bytes)
                    .is_none_or(|n| n > self.limits.max_geometry_bytes)
            {
                return Err(EffectRenderError::Budget("resident proxy geometry"));
            }
        }
        let center = std::array::from_fn(|axis| {
            let lo = vertices
                .iter()
                .map(|v| v.position[axis])
                .fold(f32::INFINITY, f32::min);
            let hi = vertices
                .iter()
                .map(|v| v.position[axis])
                .fold(f32::NEG_INFINITY, f32::max);
            (lo as f64 + hi as f64) * 0.5
        });
        let value = Arc::new(Geometry {
            _source: source,
            vertices: self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("effects.proxy.vertices"),
                    contents: bytemuck::cast_slice(&vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
            indices: self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("effects.proxy.indices"),
                    contents: bytemuck::cast_slice(&indices),
                    usage: wgpu::BufferUsages::INDEX,
                }),
            vertex_range: 0..vertices.len() as u64 * std::mem::size_of::<Vertex>() as u64,
            index_range: 0..indices.len() as u64 * 4,
            count: indices.len() as u32,
            center,
            bytes,
        });
        self.geometries.insert(key, value.clone());
        stats.geometry_upload_bytes += bytes;
        Ok(value)
    }
}
