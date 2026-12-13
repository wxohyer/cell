//! StaticSceneRenderer 核心帧编码、阴影/透射/多采样通道与叠加层渲染实现。

use super::*;

impl StaticSceneRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_internal(
        &self,
        mut packing: Option<rigid::Packing<'_>>,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: Option<&StaticEnvironment>,
        overlay: Option<&StaticEditorOverlay<'_>>,
        linear_overlay: Option<impl FnOnce(&mut wgpu::RenderPass<'_>)>,
        depth_overlay: Option<
            impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView),
        >,
    ) -> Result<(), StaticRenderError> {
        let StaticSceneFrame {
            target,
            camera,
            clear,
        } = frame;
        view.validate_renderer(self)?;
        if !target.belongs_to(&self.device) {
            return Err(StaticRenderError::WrongDevice);
        }
        if target.format() != wgpu::TextureFormat::Rgba8UnormSrgb {
            return Err(StaticRenderError::TargetFormat);
        }
        if view.preview_display.content_size.is_some()
            && (overlay.is_some()
                || linear_overlay.is_some()
                || depth_overlay.is_some()
                || environment.is_some_and(|v| v.grid))
        {
            return Err(StaticRenderError::Unsupported(
                "fitted preview with editor/grid/effect overlay",
            ));
        }
        if view.preview_display.background.is_some() && clear[3] != 0. {
            return Err(StaticRenderError::Unsupported(
                "display background requires transparent HDR clear",
            ));
        }
        let required = match view.shading.mode {
            ShadingMode::FlatColor => cell_3d::display::ResourceDemand::FLAT,
            ShadingMode::BaseColor => cell_3d::display::ResourceDemand {
                pbr_maps: false,
                ..cell_3d::display::ResourceDemand::FULL
            },
            _ => cell_3d::display::ResourceDemand::FULL,
        };
        if !self.prepared_demand.covers(required) {
            return Err(StaticRenderError::Missing(
                "view requires unprepared visual payloads",
            ));
        }
        camera.validate()?;
        let mut camera_data = camera_uniform(
            camera,
            view.shading,
            if view.scene_lights_enabled {
                view.lights(&self.lights)
            } else {
                LightSlice::Author(&[])
            },
            view.studio,
            view.preview_light_intensity,
        )?;
        view.preview_display.validate()?;
        camera_data.apply_display_profile(view.preview_display.display_profile);
        let filters = view.resolved_filters();
        camera_data.apply_raster_filters(filters);
        let content_rect = view.preview_display.rect(target.size());
        camera_data.display_background = view.preview_display.background_uniform();
        let dome = view
            .preview_display
            .grounded_environment
            .map_or([[0.; 4]; 2], |d| d.uniforms());
        camera_data.grounded_dome = dome[0];
        camera_data.grounded_center = dome[1];
        camera_data.content_rect = content_rect.unwrap_or([0., 0., -1., -1.]);
        if !clear
            .iter()
            .all(|v| v.is_finite() && (0. ..=1.).contains(v))
        {
            return Err(StaticRenderError::NonFinite);
        }
        let (width, height) = target.size();
        let logical = environment
            .map(|e| [e.logical_size.x, e.logical_size.y])
            .unwrap_or([width as f32, height as f32]);
        let lines = super::super::lines::prepare(
            &self.lines,
            camera,
            (width, height),
            logical,
            overlay.and_then(|o| o.highlights),
        )?;
        let line_bytes =
            lines.len() as u64 * std::mem::size_of::<super::super::lines::LineVertex>() as u64;
        let line_pipeline = if line_bytes > 0 {
            Some(self.auxiliary_pipeline(13, 0)?)
        } else {
            None
        };
        let mut environment_data = environment
            .map(|settings| settings.prepare(camera, (width, height)))
            .transpose()?;
        if let Some(palette) = view.viewport_palette {
            let profile = view.preview_display.display_profile;
            camera_data.wire_color =
                super::super::viewport_palette::scene_ink(palette.wire, view.shading, profile);
            if let Some(data) = &mut environment_data {
                data.apply_palette(palette, view.shading, profile);
            }
        }
        let gizmo = overlay
            .and_then(|overlay| overlay.gizmo)
            .map(|mesh| {
                mesh.prepare(
                    environment
                        .expect("editor overlay requires environment")
                        .logical_size,
                )
            })
            .transpose()?
            .unwrap_or_default();
        let gizmo_bytes = gizmo.len() as u64 * std::mem::size_of::<GizmoVertex>() as u64;
        if gizmo_bytes > self.device.limits().max_buffer_size {
            return Err(StaticRenderError::Budget("gizmo buffer"));
        }
        if let Some(overlay) = overlay {
            if overlay.transforms.len() > self.draws.len() {
                return Err(StaticRenderError::Missing("editor transform draw identity"));
            }
            let mut remaining: std::collections::BTreeSet<_> = overlay.transforms.keys().collect();
            for (draw, _, _) in &self.draws {
                if let Some(id) = &draw.scene_id {
                    remaining.remove(id);
                }
            }
            if !remaining.is_empty() {
                return Err(StaticRenderError::Missing("editor transform draw identity"));
            }
            for world in overlay.transforms.values() {
                if !world.is_finite() || !world.determinant().is_finite() {
                    return Err(StaticRenderError::NonFinite);
                }
            }
        }
        let highlights = overlay.and_then(|o| o.highlights).filter(|h| !h.is_empty());
        if let Some(highlights) = highlights {
            if highlights.len() > self.draws.len() + self.lines.len() {
                return Err(StaticRenderError::Missing("highlight draw identity"));
            }
            let mut remaining: std::collections::BTreeSet<_> = highlights.keys().collect();
            for (draw, _, _) in &self.draws {
                if let Some(id) = &draw.scene_id {
                    remaining.remove(id);
                }
            }
            for line in &self.lines {
                remaining.remove(&line.draw.id);
            }
            if !remaining.is_empty() {
                return Err(StaticRenderError::Missing("highlight draw identity"));
            }
        }
        let depth_bytes = u64::from(width) * u64::from(height) * 4;
        let instance_bytes = self.draws.len() as u64 * std::mem::size_of::<Instance>() as u64;
        if width > view.limits.max_dimension
            || height > view.limits.max_dimension
            || depth_bytes > view.limits.max_depth_bytes
            || u64::from(width) * u64::from(height) * if highlights.is_some() { 16 } else { 8 }
                > view.limits.max_hdr_bytes
        {
            return Err(StaticRenderError::Budget("view depth"));
        }
        if instance_bytes > view.limits.max_instance_bytes
            || instance_bytes > self.device.limits().max_buffer_size
        {
            return Err(StaticRenderError::Budget("view instances"));
        }
        let mut opaque: BTreeMap<BatchKey, Vec<Instance>> = BTreeMap::new();
        let mut transparent = Vec::new();
        let mut transmitted = Vec::new();
        let mut palettes = BTreeMap::<usize, &super::super::scene::SkinPalette>::new();
        let mut palette_ids = BTreeMap::<usize, usize>::new();
        palettes.insert(0, &self.identity_skin);
        for (draw_index, (draw, material_key, skin)) in self.draws.iter().enumerate() {
            let material = &self.materials[material_key];
            let world = draw
                .scene_id
                .as_ref()
                .and_then(|id| overlay.and_then(|overlay| overlay.transforms.get(id)))
                .unwrap_or(&draw.world);
            let mut matrix = Instance::new(*world, camera.origin)?;
            matrix.set_section_plane(draw.section_plane, camera.origin)?;
            // normal0.w retains mirror handedness; normal1.w was padding. Keep the 16-attribute ABI.
            matrix.normal[1][3] = if draw.receive_shadows { 1. } else { 0. };
            let mirror = world.determinant() < 0.;
            let skin_id = if Arc::ptr_eq(skin, &self.identity_skin) {
                0
            } else {
                let next = palette_ids.len() + 1;
                let id = *palette_ids
                    .entry(Arc::as_ptr(skin) as usize)
                    .or_insert(next);
                palettes.entry(id).or_insert(skin.as_ref());
                id
            };
            let override_shading = view.mesh_preview_shading.and_then(|(model, shading)| {
                draw.geometry
                    .model()
                    .filter(|key| key.model == model)
                    .map(|_| shading)
            });
            let blend = override_shading.is_none() && material.blend;
            let is_transmission = override_shading.is_none()
                && material.transmission
                && matches!(
                    view.shading.mode,
                    ShadingMode::Scene | ShadingMode::MaterialPreview
                );
            let pipeline = match override_shading {
                Some(MeshPreviewShading::Wireframe) => {
                    if self.geometries[&draw.geometry].wire_indices.is_none() {
                        return Err(StaticRenderError::Missing("prepared mesh wire indices"));
                    }
                    WIREFRAME_PIPELINE_BIT
                }
                Some(MeshPreviewShading::Clay) => {
                    CLAY_PIPELINE_BIT | pipeline_index(false, false, true, mirror)
                }
                None => {
                    pipeline_index(blend, material.mask, material.double_sided, mirror)
                        | if is_transmission {
                            16 | if material.solid_transmission { 64 } else { 0 }
                        } else {
                            0
                        }
                }
            };
            let key = BatchKey {
                cast_shadow: override_shading.is_none()
                    && draw.cast_shadows
                    && !blend
                    && !is_transmission,
                geometry: draw.geometry.clone(),
                material: *material_key,
                dynamic_material: self.dynamic_ui_draw_map.get(&draw_index).copied(),
                pipeline,
                skin: skin_id,
                highlight: draw
                    .scene_id
                    .as_ref()
                    .and_then(|id| overlay.and_then(|o| o.highlights).and_then(|h| h.get(id)))
                    .copied(),
            };
            if blend || is_transmission {
                // Rebase translation before adding the local center, matching GPU conversion.
                // At a huge world origin, (translation + local) - origin loses local precision.
                let center = world.transform_vector(self.geometries[&draw.geometry].center);
                let translation = world.columns()[3];
                let depth: f64 = (0..3)
                    .map(|i| (center[i] + (translation[i] - camera.origin[i])) * camera.forward[i])
                    .sum();
                if !depth.is_finite() {
                    return Err(StaticRenderError::NonFinite);
                }
                if is_transmission {
                    transmitted.push((depth, key, matrix));
                } else {
                    transparent.push((depth, key, matrix));
                }
            } else {
                opaque.entry(key).or_default().push(matrix);
            }
        }
        // Stable far-to-near order. Intersecting transparent geometry needs a later OIT profile.
        transparent.sort_by(|a, b| b.0.total_cmp(&a.0));
        transmitted.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut matrices = Vec::with_capacity(self.draws.len());
        let mut batches = Vec::new();
        for (key, instances) in opaque {
            batches.push(Batch {
                key,
                start: matrices.len() as u32,
                count: instances.len() as u32,
            });
            matrices.extend(instances);
        }
        let opaque_batches = batches.len();
        for (_, key, matrix) in transmitted {
            batches.push(Batch {
                key,
                start: matrices.len() as u32,
                count: 1,
            });
            matrices.push(matrix);
        }
        let transmission_end = batches.len();
        for (_, key, matrix) in transparent {
            batches.push(Batch {
                key,
                start: matrices.len() as u32,
                count: 1,
            });
            matrices.push(matrix);
        }
        // A stale or culled selection does not need mask/filter/composition pipelines.
        let highlights =
            highlights.filter(|_| batches.iter().any(|batch| batch.key.highlight.is_some()));
        let environment_visibility = view.environment_visibility();
        let shadow_settings = view
            .shadow_settings
            .or_else(|| environment_visibility.map(|_| DirectionalShadowSettings::default()));
        let (mut shadow_plan, mut shadow_status) = match shadow_settings {
            None => (None, DirectionalShadowStatus::Disabled),
            Some(settings) => match super::super::shadow::prepare(
                self,
                view.lights(&self.lights),
                camera,
                settings,
                super::super::shadow::ShadowLighting {
                    mode: view.shading.mode,
                    scene_lights: view.shadow_settings.is_some() && view.scene_lights_enabled,
                    studio_intensity: if view.shadow_settings.is_some() {
                        view.preview_light_intensity
                    } else {
                        0.
                    },
                    environment_visibility,
                },
                overlay.map(|o| o.transforms),
            ) {
                Ok(plan) => {
                    let status = if plan.uniform.params[0] < 0. {
                        DirectionalShadowStatus::EnvironmentVisibility {
                            resolution: settings.resolution,
                        }
                    } else {
                        DirectionalShadowStatus::Active {
                            resolution: settings.resolution,
                        }
                    };
                    (Some(plan), status)
                }
                Err(status) => (None, status),
            },
        };
        let shadow_shared = if shadow_plan.is_some() {
            match self.shadow_shared() {
                Ok(v) => Some(v),
                Err(StaticRenderError::ResourceBudget(_)) => {
                    shadow_plan = None;
                    shadow_status = DirectionalShadowStatus::Budget;
                    None
                }
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        // All fallible input checks precede changes to view resources or encoder contents.
        let tonemap = self.auxiliary_pipeline(5, usize::from(filters.edge_antialiasing))?;
        let studio_background = view
            .studio
            .is_some_and(|v| v.background)
            .then(|| self.auxiliary_pipeline(7, 0))
            .transpose()?;
        let sky_pipeline = (studio_background.is_none() && environment.is_some_and(|v| v.sky))
            .then(|| self.auxiliary_pipeline(6, 0))
            .transpose()?;
        let grid_pipeline = environment
            .is_some_and(|v| v.grid)
            .then(|| self.auxiliary_pipeline(6, 1))
            .transpose()?;
        let gizmo_pipeline = (gizmo_bytes > 0)
            .then(|| self.auxiliary_pipeline(8, 0))
            .transpose()?;
        let outline_renderer = highlights
            .is_some()
            .then(|| self.outline_renderer())
            .transpose()?;
        let transmission_shared = (transmission_end > opaque_batches)
            .then(|| self.transmission_shared())
            .transpose()?;
        // Keep batch order unchanged. A discard-free entry point lets the GPU
        // reject hidden opaque fragments before running material lighting.
        let unclipped = self
            .draws
            .iter()
            .all(|(draw, _, _)| draw.section_plane.is_none());
        let color_variant = |index: usize| {
            if unclipped && index & !3 == 0 {
                index | pipelines::UNCLIPPED_OPAQUE
            } else {
                index
            }
        };
        let mut pipelines = std::collections::BTreeMap::new();
        for batch in &batches {
            let index = batch.key.pipeline;
            if let std::collections::btree_map::Entry::Vacant(slot) = pipelines.entry((2, index)) {
                slot.insert(self.auxiliary_pipeline(2, color_variant(index))?);
            }
            if index & 16 != 0 {
                pipelines
                    .entry((2, index | 32))
                    .or_insert(self.auxiliary_pipeline(2, index | 32)?);
            }
            if let Some(highlight) = batch.key.highlight {
                let family = match highlight {
                    SceneHighlight::Selected => 3,
                    SceneHighlight::Hovered => 4,
                };
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    pipelines.entry((family, index))
                {
                    slot.insert(self.auxiliary_pipeline(family, index)?);
                }
            }
        }
        if shadow_plan.is_some() {
            for batch in &batches {
                if batch.key.pipeline & 16 != 0 {
                    continue;
                }
                let index = batch.key.pipeline;
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    pipelines.entry((2, index | 8))
                {
                    match self.auxiliary_pipeline(2, color_variant(index) | 8) {
                        Ok(p) => {
                            slot.insert(p);
                        }
                        Err(StaticRenderError::ResourceBudget(_)) => {
                            shadow_plan = None;
                            shadow_status = DirectionalShadowStatus::Budget;
                            break;
                        }
                        Err(e) => return Err(e),
                    }
                }
                if batch.key.cast_shadow
                    && let std::collections::btree_map::Entry::Vacant(slot) =
                        pipelines.entry((12, index))
                {
                    match self.auxiliary_pipeline(12, index) {
                        Ok(p) => {
                            slot.insert(p);
                        }
                        Err(StaticRenderError::ResourceBudget(_)) => {
                            shadow_plan = None;
                            shadow_status = DirectionalShadowStatus::Budget;
                            break;
                        }
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        let mut features = Features {
            size: (width, height),
            shadow_resolution: shadow_plan.as_ref().map(|p| p.settings.resolution),
            background: studio_background.is_some() || sky_pipeline.is_some(),
            opaque: opaque_batches > 0,
            grid: grid_pipeline.is_some(),
            transmission_count: transmission_end - opaque_batches,
            transparent: batches.len() > transmission_end,
            linear: linear_overlay.is_some() || line_bytes > 0,
            depth_overlay: depth_overlay.is_some(),
            selection: highlights.is_some(),
            gizmo: gizmo_bytes > 0,
        };
        let mut graph_candidate = if view.graph.as_ref().is_none_or(|g| g.features != features) {
            Some(
                ViewGraph::compile(features)
                    .map_err(|_| StaticRenderError::Unsupported("invalid static render graph"))?,
            )
        } else {
            None
        };
        let plan = graph_candidate.as_ref().or(view.graph.as_ref()).unwrap();
        let target_bytes = plan.target_bytes();
        // Admission includes all mip texels and both additional depth targets.
        if target_bytes[0] + target_bytes[2] + target_bytes[3] > view.limits.max_hdr_bytes
            || target_bytes[1]
                + target_bytes[4]
                + if features.transmission_count > 0 {
                    depth_bytes * 2
                } else {
                    0
                }
                > view.limits.max_depth_bytes
        {
            return Err(StaticRenderError::Budget("view transmission targets"));
        }
        let replace_transmission = features.transmission_count > 0
            && view
                .transmission
                .as_ref()
                .is_none_or(|v| v.size != (width, height));
        // Imported output is charged to this scene without creating a second physical allocation.
        let imported = target.bind_consumer(&self.resources, self.consumer())?;
        let replace_hdr = view.hdr.as_ref().is_none_or(|v| v.3 != (width, height));
        let replace_depth = view.depth.as_ref().is_none_or(|v| v.2 != (width, height));
        let replace_overlay_depth = features.depth_overlay
            && view
                .overlay_depth
                .as_ref()
                .is_none_or(|v| v.2 != (width, height));
        let replace_outline = target_bytes[2] > 0
            && view
                .outline
                .as_ref()
                .is_none_or(|v| v.size != (width, height));
        // Optional cached copies yield to resized targets and larger base uploads.
        // Previously submitted pages are retained independently by their frame pins.
        if packing.is_none()
            || replace_hdr
            || replace_depth
            || instance_bytes > view.instance_capacity
        {
            view.rigid_pages.clear();
            view.uploads.clear();
        }
        // Reserve every candidate before creating a target. Old accepted targets remain intact
        // on any admission failure, including a resize that exceeds the simultaneous peak.
        let transaction = self.resources.allocation_transaction();
        let reserve_target =
            |needed: bool, bytes: u64| -> Result<Option<Reservation>, ResourceBudgetError> {
                if needed {
                    Ok(Some(self.resources.budget().reserve(
                        self.consumer(),
                        view_key(),
                        ResourceInfo {
                            class: ResourceClass::ViewTarget,
                            bytes,
                        },
                    )?))
                } else {
                    Ok(None)
                }
            };
        let hdr_reservation = reserve_target(replace_hdr, target_bytes[0])?;
        let depth_reservation = reserve_target(replace_depth, target_bytes[1])?;
        let outline_reservation = reserve_target(
            replace_outline,
            target_bytes[2] + super::super::outline::UNIFORM_BYTES,
        )?;
        let transmission_reservation = reserve_target(replace_transmission, target_bytes[3])?;
        let overlay_depth_reservation = reserve_target(replace_overlay_depth, target_bytes[4])?;
        let instance_reservation = if instance_bytes > view.instance_capacity {
            Some(self.resources.budget().reserve(
                self.consumer(),
                view_key(),
                ResourceInfo {
                    class: ResourceClass::Instance,
                    bytes: instance_bytes,
                },
            )?)
        } else {
            None
        };
        let gizmo_reservation = if gizmo_bytes > view.gizmo_capacity {
            Some(self.resources.budget().reserve(
                self.consumer(),
                view_key(),
                ResourceInfo {
                    class: ResourceClass::Instance,
                    bytes: gizmo_bytes,
                },
            )?)
        } else {
            None
        };
        let environment_bytes = environment_data
            .as_ref()
            .map_or(0, |_| super::super::environment::UNIFORM_BYTES);
        let base_upload_bytes =
            CAMERA_BYTES + line_bytes + gizmo_bytes + environment_bytes + instance_bytes;
        let dynamic_upload_bytes = base_upload_bytes
            + if features.selection {
                super::super::outline::UNIFORM_BYTES
            } else {
                0
            };
        if base_upload_bytes > self.device.limits().max_buffer_size {
            return Err(StaticRenderError::Budget("view staging buffer"));
        }
        // MAP_WRITE can only be combined with COPY_SRC. Lines use the upload
        // as a vertex buffer, and selection has separate style accounting.
        let reusable = packing.is_some()
            && line_bytes == 0
            && !features.selection
            && base_upload_bytes <= 256 * 1024;
        let cached = if reusable {
            view.take_upload(base_upload_bytes)
        } else {
            view.uploads.clear();
            None
        };
        let recycle = reusable && view.uploads.len() < 6;
        let upload_reservation = if cached.is_some() {
            None
        } else {
            Some(self.resources.budget().reserve(
                self.consumer(),
                view_key(),
                ResourceInfo {
                    class: ResourceClass::Upload,
                    bytes: dynamic_upload_bytes,
                },
            )?)
        };
        let mut shadow_reservation = None;
        let mut shadow_upload_reservation = None;
        if let Some(plan) = &shadow_plan {
            let reserve = |view: &StaticSceneView| -> Result<(Option<Reservation>, Reservation), ResourceBudgetError> {
                let target = if view
                    .shadow
                    .as_ref()
                    .is_none_or(|t| t.resolution != plan.settings.resolution)
                {
                    Some(self.resources.budget().reserve(
                        self.consumer(),
                        view_key(),
                        ResourceInfo {
                            class: ResourceClass::ViewTarget,
                            bytes: u64::from(plan.settings.resolution).pow(2) * 4
                                + CAMERA_BYTES
                                + super::super::shadow::SHADOW_UNIFORM_BYTES,
                        },
                    )?)
                } else {
                    None
                };
                let upload = self.resources.budget().reserve(
                    self.consumer(),
                    view_key(),
                    ResourceInfo {
                        class: ResourceClass::Upload,
                        bytes: CAMERA_BYTES + super::super::shadow::SHADOW_UNIFORM_BYTES,
                    },
                )?;
                Ok((target, upload))
            };
            let admission = match reserve(view) {
                Err(
                    ResourceBudgetError::DeviceBudgetExceeded
                    | ResourceBudgetError::ConsumerBudgetExceeded,
                ) => {
                    view.release_model_cache();
                    reserve(view)
                }
                other => other,
            };
            match admission {
                Ok((target, upload)) => {
                    shadow_reservation = target;
                    shadow_upload_reservation = Some(upload);
                }
                Err(ResourceBudgetError::DeviceLost) => {
                    return Err(ResourceBudgetError::DeviceLost.into());
                }
                Err(_) => {
                    shadow_plan = None;
                    shadow_status = DirectionalShadowStatus::Budget;
                    features.shadow_resolution = None;
                    graph_candidate = Some(ViewGraph::compile(features).map_err(|_| {
                        StaticRenderError::Unsupported("invalid shadow fallback graph")
                    })?);
                }
            }
        }
        let new_hdr = if let Some(reservation) = hdr_reservation {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.three_d.linear-hdr"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let hdr_view = texture.create_view(&Default::default());
            let binding = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.three_d.hdr.binding"),
                layout: &self.hdr_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&hdr_view),
                }],
            });
            Some(charged(
                (texture, hdr_view, binding, (width, height)),
                reservation,
            )?)
        } else {
            None
        };
        let new_depth = if let Some(reservation) = depth_reservation {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.three_d.view.depth"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let depth_view = texture.create_view(&Default::default());
            Some(charged(
                (texture, depth_view, (width, height)),
                reservation,
            )?)
        } else {
            None
        };
        let new_outline = if let Some(reservation) = outline_reservation {
            Some(charged(
                outline_renderer
                    .as_ref()
                    .unwrap()
                    .targets(&self.device, (width, height)),
                reservation,
            )?)
        } else {
            None
        };
        let new_transmission = if let Some(reservation) = transmission_reservation {
            Some(charged(
                transmission_shared
                    .as_ref()
                    .unwrap()
                    .targets(&self.device, (width, height)),
                reservation,
            )?)
        } else {
            None
        };
        let new_overlay_depth = if let Some(reservation) = overlay_depth_reservation {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.three_d.opaque-depth-overlay"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let sampled = texture.create_view(&Default::default());
            Some(charged((texture, sampled, (width, height)), reservation)?)
        } else {
            None
        };
        let new_shadow = if let Some(reservation) = shadow_reservation {
            Some(charged(
                super::super::shadow::ShadowTargets::new(
                    self,
                    shadow_shared.as_ref().unwrap(),
                    shadow_plan.as_ref().unwrap().settings.resolution,
                ),
                reservation,
            )?)
        } else {
            None
        };
        let shadow_upload =
            if let (Some(plan), Some(reservation)) = (&shadow_plan, shadow_upload_reservation) {
                let shadow_camera = camera_uniform(
                    StaticCamera {
                        view_projection: plan.uniform.matrix,
                        origin: camera.origin,
                        forward: plan.direction,
                    },
                    view.shading,
                    LightSlice::Author(&[]),
                    None,
                    0.,
                )?;
                let mut bytes = bytemuck::bytes_of(&shadow_camera).to_vec();
                bytes.extend_from_slice(bytemuck::bytes_of(&plan.uniform));
                Some(charged(
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("shadow.frame.upload"),
                            contents: &bytes,
                            usage: wgpu::BufferUsages::COPY_SRC,
                        }),
                    reservation,
                )?)
            } else {
                None
            };
        let new_instances = if let Some(reservation) = instance_reservation {
            Some(charged(
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("render.three_d.view.instances"),
                    size: instance_bytes,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                reservation,
            )?)
        } else {
            None
        };
        let new_gizmo = if let Some(reservation) = gizmo_reservation {
            Some(charged(
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("render.three_d.gizmo.vertices"),
                    size: gizmo_bytes,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                reservation,
            )?)
        } else {
            None
        };
        let mut packed = Vec::with_capacity(base_upload_bytes as usize);
        packed.extend_from_slice(bytemuck::bytes_of(&camera_data));
        packed.extend_from_slice(bytemuck::cast_slice(&lines));
        packed.extend_from_slice(bytemuck::cast_slice(&gizmo));
        if let Some(data) = &environment_data {
            packed.extend_from_slice(bytemuck::bytes_of(data));
        }
        packed.extend_from_slice(bytemuck::cast_slice(&matrices));
        debug_assert_eq!(packed.len() as u64, base_upload_bytes);
        // The same admission also covers OutlineRenderer::filter's style upload.
        let reused_frame_upload = cached.is_some();
        let upload = if let Some(upload) = cached {
            upload
                .get_mapped_range_mut(..)
                .map_err(|_| StaticRenderError::Unsupported("mapped frame upload"))?
                .copy_from_slice(&packed);
            upload.unmap();
            upload
        } else {
            let usage = if recycle {
                wgpu::BufferUsages::MAP_WRITE
            } else {
                wgpu::BufferUsages::VERTEX
            };
            charged(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("render.three_d.view.frame-upload"),
                        contents: &packed,
                        usage: wgpu::BufferUsages::COPY_SRC | usage,
                    }),
                upload_reservation.expect("fresh staging buffer requires admission"),
            )?
        };
        drop(transaction);
        view.retain_retired_targets();
        if let Some(instances) = new_instances {
            view.instances = Some(instances);
            view.instance_capacity = instance_bytes;
        }
        if let Some(gizmo) = new_gizmo {
            view.gizmo_vertices = Some(gizmo);
            view.gizmo_capacity = gizmo_bytes;
        }
        if new_shadow.is_some() || (shadow_plan.is_none() && view.shadow.is_some()) {
            view.invalidate_rigid_commands();
        }
        if let Some(shadow) = new_shadow {
            view.shadow = Some(shadow);
        }
        if shadow_plan.is_none() {
            view.shadow = None;
        }
        let previous_shadow = view.shadow_status;
        view.shadow_status = shadow_status;

        if let Some(hdr) = new_hdr {
            view.hdr = Some(hdr);
        }
        if let Some(depth) = new_depth {
            view.depth = Some(depth);
        }
        if let Some(depth) = new_overlay_depth {
            view.overlay_depth = Some(depth);
        }
        if !features.depth_overlay {
            view.overlay_depth = None;
        }
        if let Some(outline) = new_outline {
            view.outline = Some(outline);
        }
        if target_bytes[2] == 0 {
            view.outline = None;
        }
        if let Some(transmission) = new_transmission {
            view.transmission = Some(transmission);
        }
        if features.transmission_count == 0 {
            view.transmission = None;
        }
        view.imported_target = Some(imported);
        if let Some(graph) = graph_candidate {
            view.graph = Some(graph);
        }
        let pinned = packing.is_some();
        if let Some(model) = &mut packing {
            self.pin_frame(model.pins)?;
            model.pins.retain_resource(&upload.lease)?;
            if let Some(shadow) = &shadow_upload {
                model.pins.retain_resource(&shadow.lease)?;
            }
            view.pin_frame(model.pins)?;
        } else {
            view.pending_frame_leases.push(upload.lease.clone());
            if let Some(shadow) = &shadow_upload {
                view.pending_frame_leases.push(shadow.lease.clone());
            }
        }
        if let Some(upload) = &shadow_upload {
            let target = view.shadow.as_ref().unwrap();
            encoder.copy_buffer_to_buffer(&upload.value, 0, &target.camera, 0, CAMERA_BYTES);
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES,
                &target.uniform,
                0,
                super::super::shadow::SHADOW_UNIFORM_BYTES,
            );
        }
        encoder.copy_buffer_to_buffer(&upload.value, 0, &view.uniform.value, 0, CAMERA_BYTES);
        if gizmo_bytes > 0 {
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES + line_bytes,
                &view.gizmo_vertices.as_ref().unwrap().value,
                0,
                gizmo_bytes,
            );
        }
        if environment_bytes > 0 {
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES + line_bytes + gizmo_bytes,
                &view.environment_uniform.value,
                0,
                environment_bytes,
            );
        }
        if instance_bytes > 0 {
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES + line_bytes + gizmo_bytes + environment_bytes,
                &view.instances.as_ref().unwrap().value,
                0,
                instance_bytes,
            );
        }
        let rigid = rigid::prepare(
            self,
            view,
            &batches[..opaque_batches],
            &matrices,
            &camera,
            content_rect.map_or([width, height], |[_, _, w, h]| [w as u32, h as u32]),
            packing,
            encoder,
            &upload.value,
            base_upload_bytes - instance_bytes,
        );
        let mut stats = StaticViewStats {
            reused_frame_upload,
            target_size: (width, height),
            quality: view.quality,
            filters,
            studio_ibl: view.studio.is_some()
                && matches!(
                    view.shading.mode,
                    ShadingMode::Scene | ShadingMode::MaterialPreview
                ),
            instances: matrices.len(),
            draw_calls: batches.len(),
            instance_bytes: view.instance_capacity + rigid.palette_bytes,
            rigid_geometry_bytes: rigid.geometry_bytes,
            rigid_upload_bytes: rigid.upload_bytes,
            depth_bytes: depth_bytes + target_bytes[4],
            instance_upload_bytes: instance_bytes,
            camera_upload_bytes: CAMERA_BYTES,
            hdr_bytes: u64::from(width) * u64::from(height) * 8,
            display_draw_calls: 1,
            transmission_bytes: target_bytes[3],
            environment_upload_bytes: environment_bytes,
            constant_bytes: CAMERA_BYTES + super::super::environment::UNIFORM_BYTES,
            dynamic_upload_bytes,
            gizmo_bytes: view.gizmo_capacity,
            gizmo_upload_bytes: gizmo_bytes,
            shadow_bytes: view.shadow.as_ref().map_or(0, |s| s.lease.info().bytes),
            shadow_upload_bytes: shadow_upload.as_ref().map_or(0, |s| s.lease.info().bytes),
            ..Default::default()
        };
        let mut linear_overlay = linear_overlay;
        let mut depth_overlay = depth_overlay;
        let stages: Vec<_> = view.graph.as_ref().unwrap().stages().collect();
        let is_hdr_stage = |s: Stage| {
            matches!(
                s,
                Stage::Clear
                    | Stage::Background
                    | Stage::Opaque
                    | Stage::Grid
                    | Stage::Transparent
                    | Stage::LinearOverlay
            )
        };
        let is_output_stage =
            |s: Stage| matches!(s, Stage::Display | Stage::SelectionComposite | Stage::Gizmo);
        let mut timing = timing::Sample::begin(self);
        let mut stage_index = 0;
        while stage_index < stages.len() {
            let stage = stages[stage_index];
            match stage {
                Stage::DepthSnapshot => {
                    encoder.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &view.depth.as_ref().unwrap().0,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::DepthOnly,
                        },
                        wgpu::TexelCopyTextureInfo {
                            texture: &view.overlay_depth.as_ref().unwrap().0,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::DepthOnly,
                        },
                        wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                    );
                    stage_index += 1;
                }
                Stage::DepthOverlay => {
                    if let Some(overlay) = depth_overlay.take() {
                        overlay(
                            encoder,
                            &view.hdr.as_ref().unwrap().1,
                            &view.overlay_depth.as_ref().unwrap().1,
                        );
                    }
                    stage_index += 1;
                }
                Stage::ShadowDepth => {
                    let shadow = view.shadow.as_ref().unwrap();
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("graph.directional-shadow"),
                        color_attachments: &[],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &shadow.view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: timing.as_mut().and_then(|t| t.pass("shadow")),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_vertex_buffer(1, view.instances.as_ref().unwrap().slice(..));
                    let mut next = 0;
                    for (i, batch) in batches[..opaque_batches].iter().enumerate() {
                        if i < next || !batch.key.cast_shadow {
                            continue;
                        }
                        let geometry = &self.geometries[&batch.key.geometry];
                        pass.set_pipeline(&pipelines[&(12, batch.key.pipeline)].0);
                        pass.set_bind_group(0, &shadow.camera_binding, &[]);
                        pass.set_bind_group(1, self.material_bind_group_for_batch(&batch.key), &[]);
                        if let Some(&slot) = rigid.pages.get(&i) {
                            // Fully opaque depth is independent of material and order.
                            let page = &view.rigid_pages[slot];
                            page.bind(&mut pass);
                            pass.draw_indexed(0..page.index_count, 0, 0..1);
                            next = i + page.len();
                            stats.shadow_draw_calls += 1;
                            continue;
                        }
                        pass.set_bind_group(2, &palettes[&batch.key.skin].bind_group, &[]);
                        pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                        pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                        pass.set_index_buffer(
                            geometry.indices.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.draw_indexed(
                            0..geometry.index_count,
                            0,
                            batch.start..batch.start + batch.count,
                        );
                        stats.shadow_draw_calls += 1;
                    }
                    stage_index += 1;
                }
                Stage::Clear
                | Stage::Background
                | Stage::Opaque
                | Stage::Grid
                | Stage::Transparent
                | Stage::LinearOverlay => {
                    let mut run_end = stage_index + 1;
                    while run_end < stages.len()
                        && is_hdr_stage(stages[run_end])
                        && stages[run_end] != Stage::Clear
                    {
                        run_end += 1;
                    }
                    let run = &stages[stage_index..run_end];
                    let clear_stage = run[0] == Stage::Clear;
                    let writes_depth = run
                        .iter()
                        .any(|s| matches!(s, Stage::Clear | Stage::Opaque));
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some(if run.len() > 1 {
                            "graph.hdr-coalesced"
                        } else {
                            match stage {
                                Stage::Clear => "graph.clear",
                                Stage::Background => "graph.background",
                                Stage::Opaque => "graph.opaque",
                                Stage::Grid => "graph.grid",
                                Stage::Transparent => "graph.transparent",
                                _ => "graph.linear-overlay",
                            }
                        }),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view.hdr.as_ref().unwrap().1,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: if clear_stage {
                                    wgpu::LoadOp::Clear(wgpu::Color {
                                        r: clear[0] * clear[3],
                                        g: clear[1] * clear[3],
                                        b: clear[2] * clear[3],
                                        a: clear[3],
                                    })
                                } else {
                                    wgpu::LoadOp::Load
                                },
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &view.depth.as_ref().unwrap().1,
                            depth_ops: writes_depth.then_some(wgpu::Operations {
                                load: if clear_stage {
                                    wgpu::LoadOp::Clear(1.)
                                } else {
                                    wgpu::LoadOp::Load
                                },
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: timing.as_mut().and_then(|t| t.pass("linear")),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    for &sub_stage in run {
                        match sub_stage {
                            Stage::Background => {
                                if let Some([x, y, width, height]) = content_rect {
                                    pass.set_viewport(x, y, width, height, 0., 1.);
                                }
                                if let Some(pipeline) = &studio_background {
                                    pass.set_pipeline(&pipeline.0);
                                    pass.set_bind_group(0, &view.bind_group, &[]);
                                } else {
                                    pass.set_pipeline(&sky_pipeline.as_ref().unwrap().0);
                                    pass.set_bind_group(0, &view.environment_binding, &[]);
                                }
                                pass.draw(0..3, 0..1);
                                stats.environment_draw_calls += 1;
                            }
                            Stage::Grid => {
                                if content_rect.is_some() {
                                    pass.set_viewport(0., 0., width as f32, height as f32, 0., 1.);
                                }
                                pass.set_pipeline(&grid_pipeline.as_ref().unwrap().0);
                                pass.set_bind_group(0, &view.environment_binding, &[]);
                                pass.draw(0..3, 0..1);
                                stats.environment_draw_calls += 1;
                            }
                            Stage::Opaque | Stage::Transparent => {
                                if let Some([x, y, width, height]) = content_rect {
                                    pass.set_viewport(x, y, width, height, 0., 1.);
                                }
                                // Executing a bundle clears all render-pass bindings.
                                let mut instances_bound = false;
                                let range = if sub_stage == Stage::Opaque {
                                    0..opaque_batches
                                } else {
                                    transmission_end..batches.len()
                                };
                                let mut next = 0;
                                for i in range {
                                    if i < next {
                                        continue;
                                    }
                                    let batch = &batches[i];
                                    let pipeline = &pipelines[&(
                                        2,
                                        batch.key.pipeline
                                            | if shadow_plan.is_some() { 8 } else { 0 },
                                    )]
                                        .0;
                                    if let Some(&slot) = rigid.pages.get(&i) {
                                        let page = &mut view.rigid_pages[slot];
                                        if page.draw_color(
                                            self,
                                            &mut pass,
                                            &batches[i..],
                                            pipeline,
                                            &view.bind_group,
                                            view.shadow.as_ref().map(|s| &s.binding),
                                            view.instances.as_ref().unwrap(),
                                        ) {
                                            stats.rigid_bundle_hits += 1;
                                        } else {
                                            stats.rigid_bundle_builds += 1;
                                        }
                                        instances_bound = false;
                                        next = i + page.len();
                                        stats.draw_calls -= page.len() - page.color.len();
                                        stats.triangles += u64::from(page.index_count / 3);
                                        continue;
                                    }
                                    if !instances_bound {
                                        pass.set_vertex_buffer(
                                            1,
                                            view.instances.as_ref().unwrap().slice(..),
                                        );
                                        instances_bound = true;
                                    }
                                    let geometry = &self.geometries[&batch.key.geometry];
                                    pass.set_pipeline(pipeline);
                                    if let Some(shadow) = &view.shadow {
                                        pass.set_bind_group(3, &shadow.binding, &[]);
                                    }
                                    pass.set_bind_group(0, &view.bind_group, &[]);
                                    pass.set_bind_group(
                                        1,
                                        self.material_bind_group_for_batch(&batch.key),
                                        &[],
                                    );
                                    pass.set_bind_group(
                                        2,
                                        &palettes[&batch.key.skin].bind_group,
                                        &[],
                                    );
                                    pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                                    let (indices, count) =
                                        if batch.key.pipeline & WIREFRAME_PIPELINE_BIT != 0 {
                                            (
                                                geometry
                                                    .wire_indices
                                                    .as_ref()
                                                    .expect("validated wire indices"),
                                                geometry.index_count * 2,
                                            )
                                        } else {
                                            stats.triangles += u64::from(geometry.index_count / 3)
                                                * u64::from(batch.count);
                                            (&geometry.indices, geometry.index_count)
                                        };
                                    pass.set_index_buffer(
                                        indices.slice(..),
                                        wgpu::IndexFormat::Uint32,
                                    );
                                    pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                                    pass.draw_indexed(
                                        0..count,
                                        0,
                                        batch.start..batch.start + batch.count,
                                    );
                                }
                            }
                            Stage::LinearOverlay => {
                                if content_rect.is_some() {
                                    pass.set_viewport(0., 0., width as f32, height as f32, 0., 1.);
                                }
                                if let Some(pipeline) = &line_pipeline {
                                    pass.set_pipeline(&pipeline.0);
                                    pass.set_vertex_buffer(
                                        0,
                                        upload.value.slice(CAMERA_BYTES..CAMERA_BYTES + line_bytes),
                                    );
                                    pass.draw(0..lines.len() as u32, 0..1);
                                    stats.draw_calls += 1;
                                }
                                if let Some(overlay) = linear_overlay.take() {
                                    overlay(&mut pass);
                                }
                            }
                            _ => {}
                        }
                    }
                    stage_index = run_end;
                }
                Stage::OpaqueSnapshot => {
                    transmission_shared.as_ref().unwrap().snapshot(
                        encoder,
                        view.transmission.as_ref().unwrap(),
                        &view.hdr.as_ref().unwrap().0,
                        &view.depth.as_ref().unwrap().0,
                    );
                    stats.transmission_mip_draw_calls =
                        (31 - width.max(height).leading_zeros()) as usize;
                    stage_index += 1;
                }
                Stage::Transmission(index) | Stage::TransmissionBackface(index) => {
                    let target = view.transmission.as_ref().unwrap();
                    let batch = &batches[opaque_batches + index];
                    {
                        let geometry = &self.geometries[&batch.key.geometry];
                        // One exit map per draw: neighboring/nested objects can never supply its thickness.
                        {
                            let backface = matches!(stage, Stage::TransmissionBackface(_));
                            let colors = [Some(wgpu::RenderPassColorAttachment {
                                view: &view.hdr.as_ref().unwrap().1,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Load,
                                    store: wgpu::StoreOp::Store,
                                },
                            })];
                            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: Some(if backface {
                                    "static.transmission.exit-depth"
                                } else {
                                    "static.transmission.front"
                                }),
                                color_attachments: if backface { &[] } else { &colors },
                                depth_stencil_attachment: Some(
                                    wgpu::RenderPassDepthStencilAttachment {
                                        view: if backface {
                                            &target.back_view
                                        } else {
                                            &view.depth.as_ref().unwrap().1
                                        },
                                        depth_ops: Some(wgpu::Operations {
                                            load: if backface {
                                                wgpu::LoadOp::Clear(1.)
                                            } else {
                                                wgpu::LoadOp::Load
                                            },
                                            store: wgpu::StoreOp::Store,
                                        }),
                                        stencil_ops: None,
                                    },
                                ),
                                timestamp_writes: timing
                                    .as_mut()
                                    .and_then(|t| t.pass("transmission")),
                                occlusion_query_set: None,
                                multiview_mask: None,
                            });
                            if let Some([x, y, w, h]) = content_rect {
                                pass.set_viewport(x, y, w, h, 0., 1.);
                            }
                            pass.set_pipeline(
                                &pipelines
                                    [&(2, batch.key.pipeline | if backface { 32 } else { 0 })]
                                    .0,
                            );
                            pass.set_bind_group(0, &view.bind_group, &[]);
                            pass.set_bind_group(
                                1,
                                self.material_bind_group_for_batch(&batch.key),
                                &[],
                            );
                            pass.set_bind_group(2, &palettes[&batch.key.skin].bind_group, &[]);
                            if !backface {
                                pass.set_bind_group(3, &target.binding, &[]);
                            }
                            pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                            pass.set_vertex_buffer(1, view.instances.as_ref().unwrap().slice(..));
                            pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                            pass.set_index_buffer(
                                geometry.indices.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            pass.draw_indexed(
                                0..geometry.index_count,
                                0,
                                batch.start..batch.start + batch.count,
                            );
                            stats.transmission_draw_calls += 1;
                        }
                        if matches!(stage, Stage::Transmission(_)) {
                            stats.triangles +=
                                u64::from(geometry.index_count / 3) * u64::from(batch.count);
                        }
                    }
                    stage_index += 1;
                }
                Stage::SelectionMask => {
                    let outline = view.outline.as_ref().unwrap();
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("scene.outline.geometry-mask"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &outline.mask,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &view.depth.as_ref().unwrap().1,
                            depth_ops: None,
                            stencil_ops: None,
                        }),
                        timestamp_writes: timing.as_mut().and_then(|t| t.pass("mask")),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_vertex_buffer(1, view.instances.as_ref().unwrap().slice(..));
                    for batch in &batches {
                        let family = match batch.key.highlight {
                            Some(SceneHighlight::Selected) => 3,
                            Some(SceneHighlight::Hovered) => 4,
                            None => continue,
                        };
                        let geometry = &self.geometries[&batch.key.geometry];
                        pass.set_pipeline(&pipelines[&(family, batch.key.pipeline)].0);
                        pass.set_bind_group(0, &view.bind_group, &[]);
                        pass.set_bind_group(1, self.material_bind_group_for_batch(&batch.key), &[]);
                        pass.set_bind_group(2, &palettes[&batch.key.skin].bind_group, &[]);
                        pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                        pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                        pass.set_index_buffer(
                            geometry.indices.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.draw_indexed(
                            0..geometry.index_count,
                            0,
                            batch.start..batch.start + batch.count,
                        );
                        stats.highlight_draw_calls += 1;
                    }
                    drop(pass);
                    stage_index += 1;
                }
                Stage::SelectionFilter => {
                    outline_renderer.as_ref().unwrap().filter(
                        &self.device,
                        encoder,
                        view.outline.as_ref().unwrap(),
                        environment.unwrap().logical_size,
                        view.viewport_palette,
                    );
                    stats.highlight_draw_calls += 1;
                    stage_index += 1;
                }
                Stage::Display | Stage::SelectionComposite | Stage::Gizmo => {
                    let mut run_end = stage_index + 1;
                    while run_end < stages.len()
                        && is_output_stage(stages[run_end])
                        && stages[run_end] != Stage::Display
                    {
                        run_end += 1;
                    }
                    let run = &stages[stage_index..run_end];
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some(if run.len() > 1 {
                            "graph.output-coalesced"
                        } else {
                            match stage {
                                Stage::Display => "graph.display",
                                Stage::SelectionComposite => "graph.selection-composite",
                                _ => "graph.gizmo",
                            }
                        }),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: target.view(),
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: if run[0] == Stage::Display {
                                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                                } else {
                                    wgpu::LoadOp::Load
                                },
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: timing.as_mut().and_then(|t| t.pass("output")),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    for &sub_stage in run {
                        match sub_stage {
                            Stage::Display => {
                                pass.set_pipeline(&tonemap.0);
                                pass.set_bind_group(0, &view.bind_group, &[]);
                                pass.set_bind_group(1, &view.hdr.as_ref().unwrap().2, &[]);
                                pass.draw(0..3, 0..1);
                            }
                            Stage::SelectionComposite => {
                                outline_renderer
                                    .as_ref()
                                    .unwrap()
                                    .composite(view.outline.as_ref().unwrap(), &mut pass);
                                stats.highlight_draw_calls += 1;
                            }
                            Stage::Gizmo => {
                                pass.set_pipeline(&gizmo_pipeline.as_ref().unwrap().0);
                                pass.set_vertex_buffer(
                                    0,
                                    view.gizmo_vertices.as_ref().unwrap().slice(..gizmo_bytes),
                                );
                                pass.draw(0..gizmo.len() as u32, 0..1);
                                stats.gizmo_draw_calls = 1;
                                stats.gizmo_triangles = gizmo.len() as u64 / 3;
                            }
                            _ => {}
                        }
                    }
                    stage_index = run_end;
                }
            }
        }
        if recycle {
            view.recycle_upload(encoder, upload);
        }
        if let Some(sample) = timing {
            sample.finish(
                encoder,
                &self.device,
                self.resources.queue().get_timestamp_period(),
            );
        }
        stats.highlight_bytes = view
            .outline
            .as_ref()
            .map_or(0, |o| u64::from(o.size.0) * u64::from(o.size.1) * 8);
        if view.stats.quality != stats.quality
            || view.stats.filters != filters
            || view.stats.target_size != stats.target_size
            || view.stats.studio_ibl != stats.studio_ibl
            || previous_shadow != shadow_status
        {
            use cell_3d::display::QualityProfile;
            let quality = match stats.quality {
                Some(QualityProfile::Low) => "Low",
                Some(QualityProfile::Balanced) => "Balanced",
                Some(QualityProfile::High) => "High",
                None => "custom",
            };
            log::debug!(
                target: "cell_scene_quality",
                "stage=encoded quality={} target={}x{} edge_aa={} high_pbr={} ibl={} shadow={:?}",
                quality, width, height, filters.edge_antialiasing, filters.high_quality_pbr,
                stats.studio_ibl, shadow_status
            );
        }
        view.stats = stats;
        view.frame_unpinned = !pinned;
        Ok(())
    }
}
