//! Plan, admit and encode one static scene view.

mod passes;
mod targets;

use super::*;
use passes::PassContext;

fn budget_pressure(error: &ResourceBudgetError) -> bool {
    matches!(
        error,
        ResourceBudgetError::DeviceBudgetExceeded
            | ResourceBudgetError::ConsumerBudgetExceeded
            | ResourceBudgetError::LimitExceeded(_)
    )
}

/// Optional optical targets never displace the main image or an admitted AA pass.
fn optional_optics<T>(
    renderer: &StaticSceneRenderer,
    available: &mut u64,
    wanted: bool,
    bytes: u64,
    cached: Option<&Arc<Charged<T>>>,
    allocate: impl FnOnce() -> T,
) -> Result<Option<Arc<Charged<T>>>, StaticRenderError> {
    if !wanted || bytes > *available {
        return Ok(None);
    }
    let target = if let Some(cached) = cached {
        Arc::clone(cached)
    } else {
        let reservation = match renderer.resources.budget().reserve(
            renderer.consumer(),
            view_key(),
            ResourceInfo {
                class: ResourceClass::ViewTarget,
                bytes,
            },
        ) {
            Ok(reservation) => reservation,
            Err(e) if budget_pressure(&e) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        charged(allocate(), reservation)?
    };
    *available -= bytes;
    Ok(Some(target))
}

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
        let fluid = view.fluid.take();
        if !target.belongs_to(&self.device) {
            return Err(StaticRenderError::WrongDevice);
        }
        if target.format() != wgpu::TextureFormat::Rgba8UnormSrgb {
            return Err(StaticRenderError::TargetFormat);
        }
        let studio_shadows =
            environment.is_some_and(|v| v.studio_shadows && v.plane == GridPlane::Xz);
        let reference_plane = studio_shadows
            || environment.is_some_and(|v| v.grid || v.axes == Some(true) || v.plane_fill);
        if view.preview_display.content_size.is_some()
            && (overlay.is_some()
                || linear_overlay.is_some()
                || depth_overlay.is_some()
                || reference_plane)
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
        let first_gpu_light = camera_data.light_count();
        let mut light_offset = camera_data.reserve_gpu_lights(&mut view.gpu_light_batches);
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
        camera_data.grounded_center[2] = view
            .studio_backdrop_intensity
            .unwrap_or_else(|| view.studio.map_or(0., |s| s.intensity));
        camera_data.grounded_center[3] = if view
            .environment_image
            .as_ref()
            .is_some_and(|i| i.has_backdrop)
        {
            1.
        } else {
            0.
        };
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
                        .ok_or(StaticRenderError::Missing("editor overlay environment"))?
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
        let (mut directional, mut shadow_status) = match shadow_settings {
            None => (None, DirectionalShadowStatus::Disabled),
            Some(settings) => match super::super::shadow::prepare(
                self,
                view.lights(&self.lights),
                camera,
                settings,
                super::super::shadow::ShadowLighting {
                    volume_receiver: !view.volume_receivers.is_empty(),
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
        // Fire uses the view's explicit shadow request, independently of a
        // directional light or the optional high-quality environment fallback.
        let casters = batches[..opaque_batches].iter().any(|b| b.key.cast_shadow);
        // Reuse a real directional map when available. A preview without a
        // main light still has a receiver, but must not introduce a scene light.
        if studio_shadows
            && casters
            && matches!(
                shadow_status,
                DirectionalShadowStatus::Disabled
                    | DirectionalShadowStatus::NoDirectionalLight
                    | DirectionalShadowStatus::NoReceivers
            )
        {
            let settings = shadow_settings.unwrap_or_else(|| DirectionalShadowSettings {
                resolution: 512,
                ..Default::default()
            });
            match super::super::shadow::prepare_studio(
                self,
                camera,
                settings,
                overlay.map(|o| o.transforms),
            ) {
                Ok(plan) => directional = Some(plan),
                Err(status) => shadow_status = status,
            }
        }
        let surface_receiver = self.draws.iter().any(|(draw, _, _)| draw.receive_shadows);
        // The surface smoke atlas is independent of the transport lattice. A
        // volume-only view may need geometry depth, never a surface atlas.
        let mut smoke = std::mem::take(&mut view.smoke_volumes);
        if !surface_receiver {
            smoke.clear();
        }
        let lamps = if view.volume_receivers.is_empty() || !view.accepts_effect_lights() {
            Default::default()
        } else {
            camera_data.smoke_lamps(first_gpu_light)
        };
        let point_settings = view.shadow_settings.filter(|_| {
            view.accepts_effect_lights()
                && (!view.gpu_light_batches.is_empty() || !lamps.selected.is_empty())
                && (casters || !smoke.is_empty())
                && (!view.volume_receivers.is_empty() || surface_receiver)
        });
        let mut shadow_plan = super::super::shadow::ShadowPlan::new(
            directional,
            point_settings,
            &self.device.limits(),
            first_gpu_light,
            &view.gpu_light_batches,
            &lamps,
            casters,
            smoke,
        );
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
        let studio_background = view
            .studio
            .is_some_and(|v| v.background)
            .then(|| self.auxiliary_pipeline(7, 0))
            .transpose()?;
        let sky_pipeline = (studio_background.is_none() && environment.is_some_and(|v| v.sky))
            .then(|| self.auxiliary_pipeline(6, 0))
            .transpose()?;
        // Pipeline acquisition takes its own allocation transaction. Have
        // the unshadowed variant ready if later map admission is declined.
        let plain_grid = reference_plane
            .then(|| self.auxiliary_pipeline(6, 1))
            .transpose()?;
        let shadow_grid = if studio_shadows
            && shadow_plan
                .as_ref()
                .and_then(|p| p.directional.as_ref())
                .is_some_and(|d| d.direction[1] < -0.01)
        {
            match self.auxiliary_pipeline(6, 2) {
                Ok(pipeline) => Some(pipeline),
                Err(StaticRenderError::ResourceBudget(e)) if budget_pressure(&e) => None,
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        let gizmo_pipeline = (gizmo_bytes > 0)
            .then(|| self.auxiliary_pipeline(8, 0))
            .transpose()?;
        let outline_renderer = highlights
            .is_some()
            .then(|| self.outline_renderer())
            .transpose()?;
        let glass = transmission_end > opaque_batches;
        let fluid_snapshot = fluid.as_ref().is_some_and(|f| !f.is_empty())
            && view.fluid_quality() != cell_3d::display::QualityProfile::Low;
        let fluid_mips =
            fluid_snapshot && view.fluid_quality() == cell_3d::display::QualityProfile::High;
        let mip_count = if glass || fluid_mips {
            32 - width.max(height).leading_zeros()
        } else {
            1
        };
        let transmission_shared = (glass || fluid_snapshot)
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
        if let Some(plan) = &shadow_plan {
            let shades_scene = plan.shades_scene();
            for batch in &batches {
                if batch.key.pipeline & 16 != 0 {
                    continue;
                }
                let index = batch.key.pipeline;
                if shades_scene
                    && let std::collections::btree_map::Entry::Vacant(slot) =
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
        let want_split = filters.edge_antialiasing
            && view.quality == Some(cell_3d::display::QualityProfile::High);
        let reuse_aa = view
            .aa_target
            .as_ref()
            .is_some_and(|t| t.3 == (width, height));
        let mut features = Features {
            split_aa: want_split && reuse_aa,
            heat: depth_overlay.is_some()
                && !view.heat_sources.is_empty()
                && view.heat_target.is_some(),
            bloom: view.bloom_enabled && view.bloom_target.is_some(),
            size: (width, height),
            shadows: shadow_plan.as_ref().map_or_default(|p| p.maps),
            background: studio_background.is_some() || sky_pipeline.is_some(),
            opaque: opaque_batches > 0 || fluid.is_some(),
            grid: reference_plane,
            fluid_snapshot,
            fluid_mips,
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
        let plan = graph_candidate
            .as_ref()
            .or(view.graph.as_ref())
            .ok_or(StaticRenderError::Missing("view graph plan"))?;
        let target_bytes = plan.target_bytes();
        // Admission includes all mip texels and both additional depth targets.
        let base_color_bytes = target_bytes[0] + target_bytes[2] + target_bytes[3];
        if base_color_bytes > view.limits.max_hdr_bytes
            || target_bytes[1]
                + target_bytes[4]
                + if glass {
                    depth_bytes * 2
                } else if fluid_snapshot {
                    depth_bytes
                } else {
                    0
                }
                > view.limits.max_depth_bytes
        {
            return Err(StaticRenderError::Budget("view transmission targets"));
        }
        let replace_transmission = transmission_shared.is_some()
            && view.transmission.as_ref().is_none_or(|v| {
                v.size != (width, height)
                    || v.back_view.is_some() != glass
                    || v.mip_count != mip_count
            });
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
        if !view.frame_unpinned {
            if replace_hdr || !view.bloom_enabled || view.optics.bloom_intensity == 0. {
                view.bloom_target = None;
            }
            if replace_hdr || !features.depth_overlay || view.heat_sources.is_empty() {
                view.heat_target = None;
            }
        }
        if packing.is_none()
            || replace_hdr
            || replace_depth
            || instance_bytes > view.instance_capacity
        {
            view.rigid_pages.clear();
        }
        if packing.is_none() || replace_hdr || replace_depth {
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
            let reserve = || {
                self.resources.budget().reserve(
                    self.consumer(),
                    view_key(),
                    ResourceInfo {
                        class: ResourceClass::Instance,
                        bytes: instance_bytes,
                    },
                )
            };
            Some(match reserve() {
                Err(e) if budget_pressure(&e) && !view.uploads.is_empty() => {
                    view.uploads.clear();
                    reserve()?
                }
                result => result?,
            })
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
        let reserve_upload = |bytes| {
            self.resources.budget().reserve(
                self.consumer(),
                view_key(),
                ResourceInfo {
                    class: ResourceClass::Upload,
                    bytes,
                },
            )
        };
        // Only recyclable buffers have spare capacity. Selection style bytes are
        // charged to the same reservation but uploaded by the outline renderer.
        let mut upload_alloc_bytes = base_upload_bytes;
        let mut upload_reservation = if cached.is_some() {
            None
        } else if recycle {
            let capacity = upload::bucket_upload_size(base_upload_bytes)
                .min(self.device.limits().max_buffer_size);
            debug_assert_eq!(dynamic_upload_bytes, base_upload_bytes);
            match reserve_upload(capacity) {
                Ok(r) => {
                    upload_alloc_bytes = capacity;
                    Some(r)
                }
                Err(e) if capacity > base_upload_bytes && budget_pressure(&e) => {
                    Some(reserve_upload(base_upload_bytes)?)
                }
                Err(e) => return Err(e.into()),
            }
        } else {
            Some(reserve_upload(dynamic_upload_bytes)?)
        };
        let mut shadow_reservation = None;
        let mut shadow_upload_reservation = None;
        if let Some(plan) = &mut shadow_plan {
            let lamp_bytes = plan.lamp_faces.len() as u64 * super::super::shadow::MATRIX_BYTES;
            let reserve = |view: &StaticSceneView, maps: super::super::shadow::ShadowMaps| -> Result<(Option<Reservation>, Reservation), ResourceBudgetError> {
                let target = if view
                    .shadow
                    .as_ref()
                    .is_none_or(|t| t.maps != maps)
                {
                    Some(self.resources.budget().reserve(
                        self.consumer(),
                        view_key(),
                        ResourceInfo {
                            class: ResourceClass::ViewTarget,
                            bytes: maps.bytes()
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
                        bytes: CAMERA_BYTES + super::super::shadow::SHADOW_UNIFORM_BYTES + if maps.point_size > 0 { lamp_bytes } else { 0 },
                    },
                )?;
                Ok((target, upload))
            };
            let mut admission = reserve(view, plan.maps);
            if upload_alloc_bytes > base_upload_bytes
                && admission.as_ref().is_err_and(budget_pressure)
            {
                // Never lose shadows to padding in a newly allocated upload.
                drop(upload_reservation.take());
                upload_alloc_bytes = base_upload_bytes;
                upload_reservation = Some(reserve_upload(dynamic_upload_bytes)?);
                admission = reserve(view, plan.maps);
            }
            if admission.as_ref().is_err_and(budget_pressure) {
                view.release_model_cache();
                admission = reserve(view, plan.maps);
            }
            if admission.as_ref().is_err_and(budget_pressure)
                && plan
                    .directional
                    .as_ref()
                    .is_some_and(|p| p.uniform.params[3] == 0.)
                && !plan.points.is_empty()
            {
                // A reference-only map is lower priority than actual scene shadows.
                plan.directional = None;
                plan.maps.directional = 0;
                admission = reserve(view, plan.maps);
                features.shadows = plan.maps;
                graph_candidate = Some(ViewGraph::compile(features).map_err(|_| {
                    StaticRenderError::Unsupported("invalid studio shadow fallback graph")
                })?);
            }
            if admission.as_ref().is_err_and(budget_pressure)
                && plan.maps.smoke != 0
                && plan.maps.point_size != 0
            {
                // Preserve existing geometry shadows if the atlas cannot fit.
                plan.drop_smoke();
                admission = reserve(view, plan.maps);
                features.shadows = plan.maps;
                graph_candidate = Some(ViewGraph::compile(features).map_err(|_| {
                    StaticRenderError::Unsupported("invalid smoke shadow fallback graph")
                })?);
            }
            if admission.as_ref().is_err_and(budget_pressure)
                && plan.directional.is_some()
                && !plan.points.is_empty()
            {
                // Prefer preserving the existing main map to dropping both.
                plan.drop_points();
                admission = reserve(view, plan.maps);
                features.shadows = plan.maps;
                graph_candidate = Some(ViewGraph::compile(features).map_err(|_| {
                    StaticRenderError::Unsupported("invalid point shadow fallback graph")
                })?);
            }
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
                    features.shadows = Default::default();
                    graph_candidate = Some(ViewGraph::compile(features).map_err(|_| {
                        StaticRenderError::Unsupported("invalid shadow fallback graph")
                    })?);
                }
            }
        }
        // Choose the sampling variant only after final shadow admission. A
        // point-only target aliases its first face at the directional binding.
        let grid_shadow = shadow_grid.is_some() && features.shadows.directional != 0;
        let grid_pipeline = if grid_shadow { shadow_grid } else { plain_grid };
        // Optional AA is admitted last. A cached target must still fit the
        // current view (selection and transmission may change at fixed size).
        let aa_bytes = target_bytes[0];
        let eligible = want_split && aa_bytes <= view.limits.max_hdr_bytes - base_color_bytes;
        let mut aa_reservation = match reserve_target(eligible && !reuse_aa, aa_bytes) {
            Ok(reservation) => reservation,
            Err(e) if budget_pressure(&e) => None,
            Err(error) => return Err(error.into()),
        };
        let new_hdr = hdr_reservation
            .map(|r| {
                self.create_color_target(
                    width,
                    height,
                    "render.three_d.linear-hdr",
                    wgpu::TextureUsages::COPY_SRC,
                    r,
                )
            })
            .transpose()?;
        let new_depth = depth_reservation
            .map(|reservation| {
                self.create_depth_target(
                    width,
                    height,
                    "render.three_d.view.depth",
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    reservation,
                )
            })
            .transpose()?;
        let new_outline = if let Some(reservation) = outline_reservation {
            Some(charged(
                outline_renderer
                    .as_ref()
                    .ok_or(StaticRenderError::Missing("outline renderer"))?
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
                    .ok_or(StaticRenderError::Missing("transmission shared"))?
                    .targets(&self.device, (width, height), mip_count, glass),
                reservation,
            )?)
        } else {
            None
        };
        let new_overlay_depth = overlay_depth_reservation
            .map(|reservation| {
                self.create_depth_target(
                    width,
                    height,
                    "render.three_d.opaque-depth-overlay",
                    wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    reservation,
                )
            })
            .transpose()?;
        let new_shadow = if let Some(reservation) = shadow_reservation {
            Some(charged(
                super::super::shadow::ShadowTargets::new(
                    self,
                    shadow_shared
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("shadow shared"))?,
                    shadow_plan
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("shadow plan"))?
                        .maps,
                ),
                reservation,
            )?)
        } else {
            None
        };
        let shadow_upload =
            if let (Some(plan), Some(reservation)) = (&shadow_plan, shadow_upload_reservation) {
                let shadow_camera = if let Some(main) = &plan.directional {
                    camera_uniform(
                        StaticCamera {
                            view_projection: main.uniform.matrix,
                            origin: camera.origin,
                            forward: main.direction,
                        },
                        view.shading,
                        LightSlice::Author(&[]),
                        None,
                        0.,
                    )?
                } else {
                    // Each face overwrites the projection in encoder order.
                    camera_data
                };
                let mut bytes = bytemuck::bytes_of(&shadow_camera).to_vec();
                bytes.extend_from_slice(bytemuck::bytes_of(&plan.uniform()));
                bytes.extend_from_slice(bytemuck::cast_slice(&plan.lamp_faces));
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
        let upload = self.stage_frame_upload(
            cached,
            recycle,
            &packed,
            base_upload_bytes,
            upload_alloc_bytes,
            upload_reservation,
        )?;
        drop(transaction);
        // Pipeline acquisition takes its own allocation transaction.
        let split_pipelines = if eligible && (reuse_aa || aa_reservation.is_some()) {
            match self
                .auxiliary_pipeline(5, pipelines::TONEMAP_FP16)
                .and_then(|map| Ok((map, self.auxiliary_pipeline(5, pipelines::RESOLVE_AA)?)))
            {
                Ok(pair) => Some(pair),
                Err(StaticRenderError::ResourceBudget(e)) if budget_pressure(&e) => None,
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        let split_aa = split_pipelines.is_some();
        let (tonemap, display) = if let Some((map, resolve)) = split_pipelines {
            (Some(map), resolve)
        } else {
            drop(aa_reservation.take());
            let variant = if filters.edge_antialiasing {
                pipelines::FUSED_AA
            } else {
                pipelines::DIRECT
            };
            (None, self.auxiliary_pipeline(5, variant)?)
        };
        let heat_requested = features.depth_overlay && !view.heat_sources.is_empty();
        let bloom_requested = view.bloom_enabled && view.optics.bloom_intensity > 0.;
        let mut available =
            view.limits.max_hdr_bytes - base_color_bytes - if split_aa { aa_bytes } else { 0 };
        let size = (width, height);
        let (bloom, heat) = {
            let _transaction = self.resources.allocation_transaction();
            let bloom = optional_optics(
                self,
                &mut available,
                bloom_requested,
                optics::bloom_bytes(size),
                view.bloom_target.as_ref().filter(|v| v.size == size),
                || optics::Bloom::new(&self.device, size),
            )?;
            let heat = optional_optics(
                self,
                &mut available,
                heat_requested,
                optics::heat_bytes(size),
                view.heat_target.as_ref().filter(|v| v.size == size),
                || optics::Heat::new(&self.device, size),
            )?;
            (bloom, heat)
        };
        if features.split_aa != split_aa
            || features.bloom != bloom.is_some()
            || features.heat != heat.is_some()
        {
            features.bloom = bloom.is_some();
            features.heat = heat.is_some();
            features.split_aa = split_aa;
            graph_candidate = Some(
                ViewGraph::compile(features)
                    .map_err(|_| StaticRenderError::Unsupported("invalid display graph"))?,
            );
        }
        let new_aa = aa_reservation
            .map(|r| {
                self.create_color_target(
                    width,
                    height,
                    "render.three_d.display-linear",
                    wgpu::TextureUsages::empty(),
                    r,
                )
            })
            .transpose()?;
        view.retain_retired_targets();
        view.bloom_target = bloom;
        view.heat_target = heat;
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
        if let Some(aa) = new_aa {
            view.aa_target = Some(aa);
        } else if !split_aa {
            view.aa_target = None;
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
        if transmission_shared.is_none() {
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
        Self::copy_frame_uploads(
            encoder,
            view,
            &upload,
            shadow_upload.as_ref(),
            line_bytes,
            gizmo_bytes,
            environment_bytes,
            instance_bytes,
        )?;
        // Only stage the light records here. The depth overlay consumes the shadow
        // textures in its compute passes, after every face has been written.
        view.encode_scattering(
            &self.queue,
            encoder,
            &camera_data,
            first_gpu_light,
            &lamps,
            shadow_plan.as_ref().filter(|plan| plan.shades_scene()),
        );
        // The regular camera upload clears every slot. Patch this frame's
        // additional lights afterwards, before the first geometry pass.
        for GpuLightBatch { buffer, count, .. } in view.gpu_light_batches.drain(..) {
            let bytes = (count * size_of::<super::super::lighting::LightUniform>()) as u64;
            if bytes != 0 {
                encoder.copy_buffer_to_buffer(&buffer, 0, &view.uniform, light_offset, bytes);
                light_offset += bytes;
            }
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
            aa_bytes: view.aa_target.as_ref().map_or(0, |t| t.lease.info().bytes),
            bloom_bytes: view
                .bloom_target
                .as_ref()
                .map_or(0, |t| t.lease.info().bytes),
            heat_bytes: view
                .heat_target
                .as_ref()
                .map_or(0, |t| t.lease.info().bytes),
            bloom_budget_limited: bloom_requested && !features.bloom,
            heat_budget_limited: heat_requested && !features.heat,
            transmission_bytes: target_bytes[3],
            environment_upload_bytes: environment_bytes,
            constant_bytes: CAMERA_BYTES + super::super::environment::UNIFORM_BYTES,
            dynamic_upload_bytes,
            gizmo_bytes: view.gizmo_capacity,
            gizmo_upload_bytes: gizmo_bytes,
            volume_scene_lights: lamps.selected.len() as u32,
            volume_scene_lights_dropped: lamps.dropped as u32,
            volume_scene_shadow_lights: shadow_plan
                .as_ref()
                .map_or(0, |p| (p.lamp_faces.len() / 6) as u32),
            point_shadow_lights: features.shadows.points
                - shadow_plan
                    .as_ref()
                    .map_or(0, |p| (p.lamp_faces.len() / 6) as u32),
            smoke_shadow_volumes: features.shadows.smoke,
            point_shadow_resolution: features.shadows.point_size,
            shadow_bytes: view.shadow.as_ref().map_or(0, |s| s.lease.info().bytes),
            shadow_upload_bytes: shadow_upload.as_ref().map_or(0, |s| s.lease.info().bytes),
            ..Default::default()
        };
        let heat_sources = std::mem::take(&mut view.heat_sources);
        let bloom_params = view
            .bloom_target
            .as_ref()
            .map(|b| b.params(&self.device, view.optics, content_rect));
        let mut linear_overlay = linear_overlay;
        let mut depth_overlay = depth_overlay;
        let stages: Vec<_> = view
            .graph
            .as_ref()
            .ok_or(StaticRenderError::Missing("view graph"))?
            .stages()
            .collect();
        let is_hdr_stage = |s: Stage| {
            matches!(
                s,
                Stage::Clear
                    | Stage::Background
                    | Stage::Opaque
                    | Stage::Fluid
                    | Stage::Grid
                    | Stage::Transparent
                    | Stage::LinearOverlay
            )
        };
        let is_output_stage =
            |s: Stage| matches!(s, Stage::Display | Stage::SelectionComposite | Stage::Gizmo);
        let mut timing = timing::Sample::begin(self, view);
        let pass_ctx = PassContext {
            fluid: fluid.as_ref(),
            width,
            height,
            clear,
            content_rect,
            batches: &batches,
            opaque_batches,
            transmission_end,
            pipelines: &pipelines,
            palettes: &palettes,
            rigid: &rigid,
            shadow_plan: shadow_plan.as_ref(),
            shadow_upload: shadow_upload.as_deref().map(|b| &b.value),
            sky_pipeline: sky_pipeline.as_ref(),
            grid_pipeline: grid_pipeline.as_ref(),
            grid_shadow,
            studio_background: studio_background.as_ref(),
            line_pipeline: line_pipeline.as_ref(),
            line_bytes,
            line_count: lines.len() as u32,
            upload: &upload,
            transmission_shared: transmission_shared.as_ref(),
            outline_renderer: outline_renderer.as_ref(),
            environment,
            gizmo_pipeline: gizmo_pipeline.as_ref(),
            gizmo_count: gizmo.len() as u32,
            gizmo_bytes,
            tonemap: tonemap.as_deref(),
            display: &display,
        };
        let mut stage_index = 0;
        while stage_index < stages.len() {
            let stage = stages[stage_index];
            match stage {
                Stage::DepthSnapshot => {
                    encoder.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &view
                                .depth
                                .as_ref()
                                .ok_or(StaticRenderError::Missing("depth target"))?
                                .0,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::DepthOnly,
                        },
                        wgpu::TexelCopyTextureInfo {
                            texture: &view
                                .overlay_depth
                                .as_ref()
                                .ok_or(StaticRenderError::Missing("overlay depth"))?
                                .0,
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
                            &view
                                .hdr
                                .as_ref()
                                .ok_or(StaticRenderError::Missing("hdr target"))?
                                .1,
                            &view
                                .overlay_depth
                                .as_ref()
                                .ok_or(StaticRenderError::Missing("overlay depth"))?
                                .1,
                        );
                    }
                    stage_index += 1;
                }
                Stage::SmokeDensity => {
                    let shared = shadow_shared
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("shadow shared"))?;
                    let target = view
                        .shadow
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("smoke target"))?;
                    let plan = shadow_plan
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("smoke plan"))?;
                    shared.pack_smoke(&self.device, encoder, plan, target);
                    stage_index += 1;
                }
                Stage::ShadowDepth | Stage::PointShadowDepth => {
                    self.encode_shadow_pass(
                        view,
                        encoder,
                        &pass_ctx,
                        &mut timing,
                        &mut stats,
                        stages[stage_index],
                    )?;
                    stage_index += 1;
                }
                Stage::Clear
                | Stage::Background
                | Stage::Opaque
                | Stage::Fluid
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
                    self.encode_hdr_run(
                        view,
                        encoder,
                        &pass_ctx,
                        &stages[stage_index..run_end],
                        &mut linear_overlay,
                        &mut timing,
                        &mut stats,
                    )?;
                    stage_index = run_end;
                }
                Stage::OpaqueSnapshot | Stage::FluidBaseSnapshot => {
                    let generate_mips = stage == Stage::OpaqueSnapshot;
                    pass_ctx
                        .transmission_shared
                        .ok_or(StaticRenderError::Missing("transmission shared"))?
                        .snapshot(
                            encoder,
                            view.transmission
                                .as_ref()
                                .ok_or(StaticRenderError::Missing("transmission target"))?,
                            &view
                                .hdr
                                .as_ref()
                                .ok_or(StaticRenderError::Missing("hdr target"))?
                                .0,
                            &view
                                .depth
                                .as_ref()
                                .ok_or(StaticRenderError::Missing("depth target"))?
                                .0,
                            generate_mips,
                        );
                    if generate_mips {
                        stats.transmission_mip_draw_calls += (mip_count - 1) as usize;
                    }
                    stage_index += 1;
                }
                Stage::Transmission(index) | Stage::TransmissionBackface(index) => {
                    self.encode_transmission_stage(
                        view,
                        encoder,
                        &pass_ctx,
                        stage,
                        index,
                        &mut timing,
                        &mut stats,
                    )?;
                    stage_index += 1;
                }
                Stage::HeatProject | Stage::HeatSnapshot | Stage::HeatRefract => {
                    let heat = view
                        .heat_target
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("thermal targets"))?;
                    let depth = &view
                        .overlay_depth
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("thermal depth"))?
                        .1;
                    let hdr = &view
                        .hdr
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("thermal HDR"))?
                        .1;
                    match stages[stage_index] {
                        Stage::HeatProject => {
                            heat.project(&self.device, encoder, &heat_sources, depth)
                        }
                        Stage::HeatSnapshot => heat.snapshot(encoder, hdr),
                        _ => heat.refract(&self.device, encoder, hdr, depth),
                    }
                    stage_index += 1;
                }
                Stage::BloomDownsample | Stage::BloomUpsample => {
                    let bloom = view
                        .bloom_target
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("bloom targets"))?;
                    bloom.encode(
                        &self.device,
                        encoder,
                        &view
                            .hdr
                            .as_ref()
                            .ok_or(StaticRenderError::Missing("bloom HDR"))?
                            .1,
                        bloom_params
                            .as_ref()
                            .ok_or(StaticRenderError::Missing("bloom parameters"))?,
                        stages[stage_index] == Stage::BloomDownsample,
                    );
                    stage_index += 1;
                }
                Stage::SelectionMask => {
                    self.encode_selection_mask(view, encoder, &pass_ctx, &mut timing, &mut stats)?;
                    stage_index += 1;
                }
                Stage::SelectionFilter => {
                    pass_ctx
                        .outline_renderer
                        .ok_or(StaticRenderError::Missing("outline renderer"))?
                        .filter(
                            &self.device,
                            encoder,
                            view.outline
                                .as_ref()
                                .ok_or(StaticRenderError::Missing("outline target"))?,
                            pass_ctx
                                .environment
                                .ok_or(StaticRenderError::Missing("editor environment"))?
                                .logical_size,
                            view.viewport_palette,
                        );
                    stats.highlight_draw_calls += 1;
                    stage_index += 1;
                }
                Stage::Tonemap => {
                    self.encode_tonemap(view, encoder, &pass_ctx, &mut timing)?;
                    stats.display_draw_calls += 1;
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
                    self.encode_output_run(
                        view,
                        encoder,
                        &pass_ctx,
                        target,
                        &stages[stage_index..run_end],
                        &mut timing,
                        &mut stats,
                    )?;
                    stage_index = run_end;
                }
            }
        }
        if recycle {
            view.recycle_upload(encoder, upload);
        }
        if let Some(sample) = timing {
            sample.finish(view, encoder, self.resources.queue().get_timestamp_period());
        }
        stats.highlight_bytes = view
            .outline
            .as_ref()
            .map_or(0, |o| u64::from(o.size.0) * u64::from(o.size.1) * 8);
        if view.stats.bloom_bytes != stats.bloom_bytes
            || view.stats.heat_bytes != stats.heat_bytes
            || view.stats.bloom_budget_limited != stats.bloom_budget_limited
            || view.stats.heat_budget_limited != stats.heat_budget_limited
        {
            log::debug!(target: "cell_scene_quality",
                "stage=optics bloom_bytes={} heat_bytes={} bloom_budget_limited={} heat_budget_limited={}",
                stats.bloom_bytes, stats.heat_bytes, stats.bloom_budget_limited, stats.heat_budget_limited);
        }
        if view.stats.quality != stats.quality
            || view.stats.filters != filters
            || view.stats.target_size != stats.target_size
            || view.stats.aa_bytes != stats.aa_bytes
            || view.stats.studio_ibl != stats.studio_ibl
            || view.stats.point_shadow_lights != stats.point_shadow_lights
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
                "stage=encoded quality={} target={}x{} edge_aa={} aa_bytes={} high_pbr={} ibl={} shadow={:?} point_shadows={}x{}",
                quality, width, height, filters.edge_antialiasing, stats.aa_bytes, filters.high_quality_pbr,
                stats.studio_ibl, shadow_status, stats.point_shadow_lights, stats.point_shadow_resolution
            );
        }
        view.stats = stats;
        view.frame_unpinned = !pinned;
        Ok(())
    }
}
