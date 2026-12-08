//! 静态场景渲染器初始化、资源准入、视图绑定与管线基础配置。

use super::*;

impl StaticSceneRenderer {
    pub fn new(context: &crate::RenderContext<'_>, limits: StaticSceneLimits) -> Self {
        Self::try_new(context, limits).expect("renderer resource consumer admission")
    }
    pub fn try_new(
        context: &crate::RenderContext<'_>,
        limits: StaticSceneLimits,
    ) -> Result<Self, StaticRenderError> {
        let consumer = context
            .device_resources()
            .budget()
            .register_consumer(ConsumerKind::Other, Default::default())?;
        Self::with_consumer(context, limits, consumer)
    }
    /// Compatibility constructor. Formal frame producers use the budgeted entry point below.
    pub fn with_consumer(
        context: &crate::RenderContext<'_>,
        limits: StaticSceneLimits,
        consumer: ConsumerLease,
    ) -> Result<Self, StaticRenderError> {
        Self::with_consumer_inner(context, limits, consumer, None)
            .map(|value| value.expect("unbudgeted initialization cannot defer"))
    }
    /// None is temporary frame exhaustion. A cold defaults bundle larger than the whole frame
    /// limit is an explicit InitializationBudgetExceeded error; a shared cache hit costs zero.
    pub fn with_consumer_and_frame_budget(
        context: &crate::RenderContext<'_>,
        limits: StaticSceneLimits,
        consumer: ConsumerLease,
        budget: &mut crate::core::frame_resources::FrameResourceBudget,
    ) -> Result<Option<Self>, StaticRenderError> {
        Self::with_consumer_inner(context, limits, consumer, Some(budget))
    }
    fn with_consumer_inner(
        context: &crate::RenderContext<'_>,
        limits: StaticSceneLimits,
        consumer: ConsumerLease,
        budget: Option<&mut crate::core::frame_resources::FrameResourceBudget>,
    ) -> Result<Option<Self>, StaticRenderError> {
        let resources = context.device_resources().clone();
        if !resources.budget().owns_consumer(&consumer) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        if !consumer.is_valid() {
            return Err(ResourceBudgetError::DeviceLost.into());
        }
        let geometry_pool = resources.shared(|| GeometryPool::new(resources.budget().clone()));
        let texture_pool = resources.shared(|| TexturePool::new(resources.budget().clone()));
        let material_pool = resources.shared(|| MaterialPool::new(resources.budget().clone()));
        let device = context.shared_device();
        let queue = context.queue().clone();
        let auxiliary =
            resources.shared(|| super::super::auxiliary::StaticAuxiliary::new(resources.budget().clone()));
        let transaction = resources.allocation_transaction();
        let cached_builtins = auxiliary.builtins.peek(super::super::auxiliary::key(1, 0));
        let required = if cached_builtins.is_none() {
            BUILTIN_BYTES
        } else {
            0
        };
        if !super::super::auxiliary::reserve_initialization(budget, required)? {
            return Ok(None);
        }
        let auxiliary_leases = std::sync::Mutex::new(BTreeMap::new());
        let layouts = auxiliary.layouts.acquire::<StaticRenderError, _>(
            &consumer,
            super::super::auxiliary::key(0, 0),
            super::super::auxiliary::info(0),
            || Ok(create_layouts(&device)),
        )?;
        auxiliary_leases
            .lock()
            .unwrap()
            .insert(layouts.lease.key(), layouts.lease);
        let view_layout = layouts.resource.view.clone();
        let material_layout = layouts.resource.material.clone();
        let hdr_layout = layouts.resource.hdr.clone();
        let skin_layout = layouts.resource.skin.clone();
        let environment_layout = layouts.resource.environment.clone();
        let mut upload_pins = if cached_builtins.is_none() {
            Some(transaction.new_upload_frame()?)
        } else {
            None
        };
        let builtins = auxiliary.builtins.acquire::<StaticRenderError, _>(
            &consumer,
            super::super::auxiliary::key(1, 0),
            super::super::auxiliary::info(BUILTIN_BYTES),
            || Ok(create_builtins(&device, &queue, &skin_layout)),
        )?;
        if let Some(pins) = &mut upload_pins {
            pins.retain_resource(&builtins.lease)?;
        }
        auxiliary_leases
            .lock()
            .unwrap()
            .insert(builtins.lease.key(), builtins.lease);
        if builtins.created {
            let encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("static.builtin-upload"),
            });
            transaction.submit_tracked(
                encoder.finish(),
                upload_pins.expect("new builtin upload has frame admission"),
            )?;
        }
        drop(transaction);
        let identity_skin = builtins.resource.identity_skin.clone();
        let streamed_upload_priority = if consumer.stats().kind == ConsumerKind::Thumbnail {
            crate::core::upload_scheduler::UploadPriority::Background
        } else {
            crate::core::upload_scheduler::UploadPriority::Visible
        };
        let dynamic_ui_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.three_d.dynamic_ui.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let dynamic_fallback_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.three_d.dynamic_ui.fallback_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Ok(Some(Self {
            preparation_cache: Default::default(),
            resources,
            consumer,
            geometry_pool,
            texture_pool,
            material_pool,
            resource_leases: Vec::new(),
            material_owner: Arc::new(()),
            material_states: BTreeMap::new(),
            material_source_slots: BTreeMap::new(),
            texture_users: BTreeMap::new(),
            texture_physical_users: BTreeMap::new(),
            prepared_demand: cell_3d::display::ResourceDemand::FULL,
            device,
            queue,
            limits,
            view_layout,
            hdr_layout,
            skin_layout,
            lights: Vec::new(),
            material_layout,
            auxiliary,
            auxiliary_leases,
            environment_layout,
            builtins: builtins.resource,
            identity_skin,
            skin_palettes: BTreeMap::new(),
            geometries: BTreeMap::new(),
            materials: BTreeMap::new(),
            textures: BTreeMap::new(),
            draws: Vec::new(),
            dynamic_ui_materials: Vec::new(),
            dynamic_ui_draw_map: BTreeMap::new(),
            dynamic_ui_sampler,
            dynamic_fallback_sampler,
            lines: Vec::new(),
            stats: StaticSceneStats::default(),
            diagnostics: Vec::new(),
            diagnostic_keys: Vec::new(),
            diagnostic_slots: BTreeMap::new(),
            streamed: None,
            streamed_generation: 0,
            streamed_last_status: Default::default(),
            streamed_upload_priority,
        }))
    }
    pub fn consumer(&self) -> &ConsumerLease {
        &self.consumer
    }

    /// Clear transient per-frame dynamic UI material overrides.
    pub fn clear_dynamic_ui_materials(&mut self) {
        self.dynamic_ui_materials.clear();
        self.dynamic_ui_draw_map.clear();
    }

    /// Bind live offscreen UI textures directly onto committed 3D model material slots for this
    /// frame without mutating any persisted material asset or scene document.
    pub fn set_dynamic_ui_materials(
        &mut self,
        overrides: &[DynamicUiMaterialOverride],
        pins: &mut FramePins,
    ) -> Result<(), StaticRenderError> {
        self.dynamic_ui_materials.clear();
        self.dynamic_ui_draw_map.clear();
        if overrides.is_empty() {
            return Ok(());
        }
        let mut entity_primitive_counts: BTreeMap<cell_3d::projection::ProjectedEntityId, u32> =
            BTreeMap::new();
        for (draw_index, (draw, material_key, _)) in self.draws.iter().enumerate() {
            let Some(entity) = draw.entity else {
                continue;
            };
            let prim_ordinal = {
                let entry = entity_primitive_counts.entry(entity).or_insert(0);
                let current = *entry;
                *entry = entry.saturating_add(1);
                current
            };
            let Some(matched) = overrides.iter().find(|ov| {
                ov.entity == entity
                    && ov
                        .primitive_index
                        .is_none_or(|target| target == prim_ordinal)
            }) else {
                continue;
            };
            matched.texture.pin_frame(pins)?;

            let committed = self.material_states.get(material_key);
            let mut uniform = committed.map_or(
                MaterialUniform {
                    color: [1.; 4],
                    params: [1., 0., 0., 0.],
                    factors: [1.; 4],
                    emission: [0., 0., 0., 1.],
                    map_flags: [0; 4],
                    coordinates: [TextureCoordinates::default(); 7],
                    extension_factors: [0.04, 1., 0., 1.5],
                    specular_f0: [0.04, 0.04, 0.04, 0.],
                    specular_map_flags: [0; 4],
                    coat_factors: [0., 0., 0.04, 1.],
                    coat_tint: [1., 1., 1., 0.],
                    transmission: [0., 0., 1., 0.],
                    volume: [1., 1., 1., 0.],
                    volume_log: [0.; 4],
                },
                |state| state.cpu.uniform,
            );
            let override_base = matches!(
                matched.slot,
                cell_3d::ui_surface::UiMaterialSlot::BaseColor
                    | cell_3d::ui_surface::UiMaterialSlot::BaseColorAndEmissive
            );
            let override_emissive = matches!(
                matched.slot,
                cell_3d::ui_surface::UiMaterialSlot::Emissive
                    | cell_3d::ui_surface::UiMaterialSlot::BaseColorAndEmissive
            );
            if override_emissive {
                uniform.map_flags[3] = 1;
                if uniform.emission[0] == 0.0
                    && uniform.emission[1] == 0.0
                    && uniform.emission[2] == 0.0
                {
                    uniform.emission[0] = 1.0;
                    uniform.emission[1] = 1.0;
                    uniform.emission[2] = 1.0;
                }
                if uniform.emission[3] <= 0.0 {
                    uniform.emission[3] = 1.0;
                }
            }

            let resolve_tex = |version: Option<ResourceVersion>| -> &Texture {
                version
                    .and_then(|v| self.textures.get(&v))
                    .map_or(&self.builtins.white, |t| t.as_ref())
            };
            let base_tex = resolve_tex(committed.and_then(|s| s.cpu.texture));
            let maps: [&Texture; 6] =
                std::array::from_fn(|i| resolve_tex(committed.and_then(|s| s.cpu.maps[i])));

            let (base_view, base_sampler) = if override_base {
                (matched.texture.view(), &self.dynamic_ui_sampler)
            } else {
                (&base_tex.view, &self.dynamic_fallback_sampler)
            };
            let (emissive_view, emissive_sampler) = if override_emissive {
                (matched.texture.view(), &self.dynamic_ui_sampler)
            } else {
                (&maps[3].view, &self.dynamic_fallback_sampler)
            };

            let uniform_buffer =
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("render.three_d.dynamic_ui.material"),
                        contents: bytemuck::bytes_of(&uniform),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.three_d.dynamic_ui.bind_group"),
                layout: &self.material_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(base_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(base_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&maps[0].linear_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.dynamic_fallback_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&maps[1].linear_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::Sampler(&self.dynamic_fallback_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(&maps[2].linear_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 8,
                        resource: wgpu::BindingResource::Sampler(&self.dynamic_fallback_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 9,
                        resource: wgpu::BindingResource::TextureView(emissive_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 10,
                        resource: wgpu::BindingResource::Sampler(emissive_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 11,
                        resource: wgpu::BindingResource::TextureView(&maps[4].linear_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 12,
                        resource: wgpu::BindingResource::Sampler(&self.dynamic_fallback_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 13,
                        resource: wgpu::BindingResource::TextureView(&maps[5].view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 14,
                        resource: wgpu::BindingResource::Sampler(&self.dynamic_fallback_sampler),
                    },
                ],
            });
            let dynamic_index = self.dynamic_ui_materials.len();
            self.dynamic_ui_materials.push(DynamicUiMaterialGpu {
                _uniform: uniform_buffer,
                bind_group,
                _texture: matched.texture.clone(),
            });
            self.dynamic_ui_draw_map.insert(draw_index, dynamic_index);
        }
        Ok(())
    }
    pub fn shared_pool_stats(&self) -> (SharedGpuPoolStats, SharedGpuPoolStats) {
        (self.geometry_pool.stats(), self.texture_pool.stats())
    }
    pub fn material_pool_stats(&self) -> SharedGpuPoolStats {
        self.material_pool.stats()
    }
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), StaticRenderError> {
        if !pins.belongs_to(self.resources.budget()) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        for lease in self.auxiliary_leases.lock().unwrap().values() {
            pins.retain_resource(lease)?;
        }
        for lease in &self.resource_leases {
            pins.retain_resource(lease)?;
        }
        for material in self.materials.values() {
            pins.retain_resource(&material.allocation)?;
            for dependency in &material.dependencies {
                pins.retain_resource(dependency)?;
            }
        }
        for (_, palette) in self.skin_palettes.values().flatten() {
            if let Some(lease) = &palette.allocation {
                pins.retain_resource(lease)?;
            }
        }
        Ok(())
    }
    /// Exact author identities currently accepted for drawing (including the zero-scale filter).
    pub fn scene_draw_identities(&self) -> impl Iterator<Item = &DrawIdentity> {
        self.draws
            .iter()
            .filter_map(|(draw, _, _)| draw.scene_id.as_ref())
    }
    pub fn stats(&self) -> StaticSceneStats {
        self.stats
    }
    /// Diagnostics for the default BaseColor view; lit callers should use
    /// diagnostics_for_shading because the same resources can serve both modes.
    pub fn diagnostics(&self) -> &[PreviewDiagnostic] {
        self.diagnostics_for_shading(ShadingMode::BaseColor)
    }
    pub fn diagnostics_for_shading(&self, mode: ShadingMode) -> &[PreviewDiagnostic] {
        if mode == ShadingMode::BaseColor {
            &self.diagnostics
        } else {
            &[]
        }
    }
    pub fn limits(&self) -> StaticSceneLimits {
        self.limits
    }

}
