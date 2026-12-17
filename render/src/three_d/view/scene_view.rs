//! StaticSceneView 视口目标管理、缓冲区校验与渲染批次键定义。

use super::*;

impl StaticSceneView {
    pub fn new(renderer: &StaticSceneRenderer, limits: StaticViewLimits) -> Self {
        Self::try_new(renderer, limits).expect("view constant-buffer admission")
    }
    pub fn try_new(
        renderer: &StaticSceneRenderer,
        limits: StaticViewLimits,
    ) -> Result<Self, StaticRenderError> {
        let transaction = renderer.resources.allocation_transaction();
        let camera_reservation = renderer.resources.budget().reserve(
            renderer.consumer(),
            view_key(),
            ResourceInfo {
                class: ResourceClass::Instance,
                bytes: CAMERA_BYTES,
            },
        )?;
        let environment_reservation = renderer.resources.budget().reserve(
            renderer.consumer(),
            view_key(),
            ResourceInfo {
                class: ResourceClass::Instance,
                bytes: super::super::environment::UNIFORM_BYTES,
            },
        )?;
        let device = Arc::clone(&renderer.device);
        let uniform = charged(
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.three_d.view.camera"),
                size: CAMERA_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            camera_reservation,
        )?;
        let bind_group =
            renderer
                .builtins
                .black_studio
                .binding(&device, &renderer.view_layout, &uniform);
        let environment_uniform = charged(
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.three_d.view.environment"),
                size: super::super::environment::UNIFORM_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            environment_reservation,
        )?;
        let environment_binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.three_d.view.environment-binding"),
            layout: &renderer.environment_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: environment_uniform.as_entire_binding(),
            }],
        });
        drop(transaction);
        Ok(Self {
            device,
            owner: renderer.consumer().id(),
            fluid: None,
            limits,
            uniform,
            bind_group,
            environment_uniform,
            environment_binding,
            instances: None,
            instance_capacity: 0,
            rigid_pages: Vec::new(),
            uploads: Vec::new(),
            gizmo_vertices: None,
            gizmo_capacity: 0,
            depth: None,
            overlay_depth: None,
            hdr: None,
            aa_target: None,
            bloom_enabled: false,
            optics: Default::default(),
            heat_sources: Vec::new(),
            heat_target: None,
            bloom_target: None,
            timing_pool: Vec::new(),
            transmission: None,
            outline: None,
            graph: None,
            imported_target: None,
            pending_frame_leases: vec![],
            frame_unpinned: false,
            shadow_settings: None,
            shadow_status: DirectionalShadowStatus::Disabled,
            shadow: None,
            shading: ShadingSettings::default(),
            mesh_preview_shading: None,
            viewport_palette: None,
            preview_display: Default::default(),
            studio_backdrop_intensity: None,
            quality: None,
            edge_antialiasing_override: None,
            scene_lights_enabled: true,
            gpu_light_batches: Vec::new(),
            smoke_volumes: Vec::new(),
            volume_receivers: Vec::new(),
            transient_lights: None,
            preview_lights: None,
            studio: None,
            environment_image: None,
            preview_light_intensity: 1.,
            stats: StaticViewStats::default(),
        })
    }
    pub(crate) fn fluid_quality(&self) -> cell_3d::display::QualityProfile {
        self.quality
            .unwrap_or(cell_3d::display::QualityProfile::High)
    }

    /// Select the same post and material filters for policy-driven and direct views.
    /// Direct callers still own their light rig, shadow settings and target budget.
    pub fn set_raster_quality(&mut self, quality: cell_3d::display::QualityProfile) {
        self.quality = Some(quality);
        self.edge_antialiasing_override = None;
    }

    pub(crate) fn applied_raster_quality(&self) -> Option<cell_3d::display::QualityProfile> {
        self.quality
    }

    /// Smooth high-contrast edges during display mapping, after linear scene overlays.
    pub fn set_edge_antialiasing(&mut self, enabled: bool) {
        self.edge_antialiasing_override = Some(enabled);
    }

    pub(super) fn resolved_filters(&self) -> RasterFilters {
        let mut filters = self
            .quality
            .map(RasterFilters::for_quality)
            .unwrap_or_default();
        if let Some(enabled) = self.edge_antialiasing_override {
            filters.edge_antialiasing = enabled;
        }
        filters.for_shading(self.shading.mode)
    }

    /// Call after every successful encode, before another encode/release on this view.
    /// Also retains targets retired by resize until the encoder's tracked submission completes.
    pub fn pin_frame(&mut self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        for lease in &self.pending_frame_leases {
            pins.retain_resource(lease)?;
        }
        for lease in [
            Some(&self.uniform.lease),
            Some(&self.environment_uniform.lease),
            self.instances.as_ref().map(|v| &v.lease),
            self.gizmo_vertices.as_ref().map(|v| &v.lease),
            self.hdr.as_ref().map(|v| &v.lease),
            self.aa_target.as_ref().map(|v| &v.lease),
            self.heat_target.as_ref().map(|v| &v.lease),
            self.bloom_target.as_ref().map(|v| &v.lease),
            self.transmission.as_ref().map(|v| &v.lease),
            self.depth.as_ref().map(|v| &v.lease),
            self.overlay_depth.as_ref().map(|v| &v.lease),
            self.outline.as_ref().map(|v| &v.lease),
            self.shadow.as_ref().map(|v| &v.lease),
            self.imported_target.as_ref(),
            self.environment_image.as_ref().map(|v| &v.lease),
        ]
        .into_iter()
        .flatten()
        {
            pins.retain_resource(lease)?;
        }
        self.pending_frame_leases.clear();
        self.frame_unpinned = false;
        Ok(())
    }
    /// Current fixed-buffer residency, including before the first encoded frame.
    pub fn constant_buffer_bytes(&self) -> u64 {
        self.uniform.lease.info().bytes + self.environment_uniform.lease.info().bytes
    }
    pub fn owner_consumer(&self) -> ConsumerId {
        self.owner
    }
    pub(in super::super) fn validate_renderer(
        &self,
        renderer: &StaticSceneRenderer,
    ) -> Result<(), StaticRenderError> {
        if !Arc::ptr_eq(&self.device, &renderer.device) {
            return Err(StaticRenderError::WrongDevice);
        }
        if self.owner != renderer.consumer().id() {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        Ok(())
    }
    /// Yield optional model copies before the next resource admission. Existing
    /// submitted frames keep their own leases until their completion callbacks.
    pub fn release_model_cache(&mut self) {
        self.rigid_pages.clear();
        self.uploads.clear();
    }

    pub fn set_directional_shadows(
        &mut self,
        settings: Option<DirectionalShadowSettings>,
    ) -> Result<(), StaticRenderError> {
        if let Some(s) = settings {
            s.validate()?;
        }
        self.shadow_settings = settings;
        Ok(())
    }
    pub(super) fn environment_visibility(&self) -> Option<[f32; 4]> {
        if self.quality != Some(cell_3d::display::QualityProfile::High)
            || !matches!(
                self.shading.mode,
                ShadingMode::Scene | ShadingMode::MaterialPreview
            )
        {
            return None;
        }
        let studio = self.studio.filter(|studio| studio.intensity > 0.)?;
        let [x, y, z, weight] = match &self.environment_image {
            Some(binding) => binding.dominant_visibility,
            None => super::super::studio_environment::studio_dominant_visibility(),
        }?;
        // Inverse of WGSL studio_direction, which maps world rays to the HDR.
        let (s, c) = studio.rotation_radians.sin_cos();
        Some([c * x - s * z, y, s * x + c * z, weight])
    }

    pub fn shadow_status(&self) -> DirectionalShadowStatus {
        self.shadow_status
    }
    pub fn graph_signature(&self) -> Option<crate::graph::GraphSignature> {
        self.graph.as_ref().map(|g| g.compiled.signature)
    }
    pub fn graph_pass_names(&self) -> Vec<&str> {
        self.graph.as_ref().map_or_else(Vec::new, |g| {
            g.compiled.passes.iter().map(|p| p.name.as_str()).collect()
        })
    }
    pub(super) fn retain_retired_targets(&mut self) {
        if !self.frame_unpinned {
            return;
        }
        for lease in [
            Some(&self.uniform.lease),
            Some(&self.environment_uniform.lease),
            self.instances.as_ref().map(|v| &v.lease),
            self.gizmo_vertices.as_ref().map(|v| &v.lease),
            self.hdr.as_ref().map(|v| &v.lease),
            self.aa_target.as_ref().map(|v| &v.lease),
            self.heat_target.as_ref().map(|v| &v.lease),
            self.bloom_target.as_ref().map(|v| &v.lease),
            self.transmission.as_ref().map(|v| &v.lease),
            self.depth.as_ref().map(|v| &v.lease),
            self.overlay_depth.as_ref().map(|v| &v.lease),
            self.outline.as_ref().map(|v| &v.lease),
            self.shadow.as_ref().map(|v| &v.lease),
            self.imported_target.as_ref(),
            self.environment_image.as_ref().map(|v| &v.lease),
        ]
        .into_iter()
        .flatten()
        {
            self.pending_frame_leases.push(lease.clone());
        }
    }
    /// Successful encode only. The Host owns submission/presentation receipts.
    pub fn last_encoded_stats(&self) -> Option<StaticViewStats> {
        (self.stats.display_draw_calls > 0).then_some(self.stats)
    }

    pub fn stats(&self) -> StaticViewStats {
        self.stats
    }
    pub fn set_shading(&mut self, settings: ShadingSettings) {
        self.shading = settings;
    }
    /// Opt into editor colors per view. None preserves the original renderer defaults.
    pub fn set_viewport_palette(&mut self, palette: Option<ViewportPalette>) {
        self.viewport_palette = palette;
    }

    pub fn set_mesh_preview_shading(
        &mut self,
        shading: Option<(ResourceVersion, MeshPreviewShading)>,
    ) {
        self.mesh_preview_shading = shading;
    }

    /// Camera-visible HDR gain only. None preserves legacy shared environment intensity.
    pub fn set_studio_backdrop_intensity(
        &mut self,
        value: Option<f32>,
    ) -> Result<(), StaticRenderError> {
        if value.is_some_and(|v| !(0. ..=16.).contains(&v)) {
            return Err(StaticRenderError::NonFinite);
        }
        self.studio_backdrop_intensity = value;
        Ok(())
    }

    pub fn set_preview_display(
        &mut self,
        display: super::super::PreviewDisplay,
    ) -> Result<(), StaticRenderError> {
        display.validate()?;
        self.preview_display = display;
        Ok(())
    }
    /// One frame's unpublished editor candidate; None restores the accepted renderer rig.
    pub fn set_transient_lights(
        &mut self,
        lights: Option<Vec<cell_3d::projection::ProjectedLight>>,
    ) -> Result<(), StaticRenderError> {
        if let Some(lights) = &lights {
            if lights.len() > super::super::area_lighting::MAX_RENDER_LIGHTS {
                return Err(StaticRenderError::Budget("lights"));
            }
            for light in lights {
                light.light.validate()?;
                if !light.world.is_finite() {
                    return Err(StaticRenderError::NonFinite);
                }
            }
        }
        self.transient_lights = lights;
        self.preview_lights = None;
        Ok(())
    }
    /// Replace only this view's temporary rig. None restores the accepted renderer lights.
    /// Prepared inputs are immutable and bounded; this operation does not upload or write a document.
    pub fn set_preview_lights(&mut self, lights: Option<PreparedPreviewLights>) {
        self.preview_lights = lights;
        self.transient_lights = None;
    }
    pub(super) fn lights<'a>(
        &'a self,
        accepted: &'a [cell_3d::projection::ProjectedLight],
    ) -> LightSlice<'a> {
        self.preview_lights.as_ref().map_or_else(
            || LightSlice::Author(self.transient_lights.as_deref().unwrap_or(accepted)),
            LightSlice::Preview,
        )
    }
    pub(crate) fn clear_effect_lighting(&mut self) {
        self.gpu_light_batches.clear();
        self.smoke_volumes.clear();
        self.volume_receivers.clear();
        self.heat_sources.clear();
    }

    /// Dynamic effect lights accompany both the Scene and studio rigs.
    /// Explicitly unlit inspection and lighting-off views remain unchanged.
    pub(crate) fn accepts_effect_lights(&self) -> bool {
        self.shading.mode == ShadingMode::MaterialPreview
            || (self.shading.mode == ShadingMode::Scene && self.scene_lights_enabled)
    }
    pub fn shading(&self) -> ShadingSettings {
        self.shading
    }
    pub fn studio_environment(&self) -> Option<StudioEnvironment> {
        self.studio
    }
    pub fn environment_image_digest(&self) -> Option<[u8; 32]> {
        self.environment_image
            .as_ref()
            .map(|v| v.resource.key().digest)
    }
    /// Scale only the MaterialPreview profile's fixed pair of lights; zero disables them.
    /// Scene-projected author lights remain unchanged.
    pub fn set_preview_light_intensity(&mut self, intensity: f32) -> Result<(), StaticRenderError> {
        if !intensity.is_finite() || !(0. ..=16.).contains(&intensity) {
            return Err(StaticRenderError::NonFinite);
        }
        self.preview_light_intensity = intensity;
        Ok(())
    }
    pub fn preview_light_intensity(&self) -> f32 {
        self.preview_light_intensity
    }
    /// Linear premultiplied Rgba16Float output before exposure/display, for diagnostics/readback.
    pub fn linear_color(&self) -> Option<&wgpu::Texture> {
        self.hdr.as_ref().map(|v| &v.0)
    }
    /// Release hidden-view targets and instances; the small camera binding remains reusable.
    pub fn release_targets(&mut self) {
        self.retain_retired_targets();
        self.release_model_cache();
        self.fluid = None;
        self.imported_target = None;
        self.graph = None;
        self.shadow = None;
        self.shadow_status = DirectionalShadowStatus::Disabled;
        self.instances = None;
        self.instance_capacity = 0;
        self.gizmo_vertices = None;
        self.gizmo_capacity = 0;
        self.depth = None;
        self.overlay_depth = None;
        self.hdr = None;
        self.aa_target = None;
        self.heat_sources.clear();
        self.heat_target = None;
        self.bloom_target = None;
        self.timing_pool.clear();
        self.transmission = None;
        self.outline = None;
        self.stats = StaticViewStats::default();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct BatchKey {
    pub(super) cast_shadow: bool,
    pub(super) geometry: GeometrySourceKey,
    pub(super) material: super::super::scene::MaterialSourceKey,
    pub(super) dynamic_material: Option<usize>,
    pub(super) pipeline: usize,
    pub(super) skin: usize,
    pub(super) highlight: Option<SceneHighlight>,
}
pub(super) struct Batch {
    pub(super) key: BatchKey,
    pub(super) start: u32,
    pub(super) count: u32,
}
