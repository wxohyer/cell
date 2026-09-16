//! Window-owned preview composition. Author state and resource IO stay in ProjectSession.
use cell_3d::{asset::*, projection::ResourceVersion};
use cell_3d::{
    document::SceneEntityId,
    projection::{DrawIdentity, ProjectedEntityId, SceneProjection},
};
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::Rect;
use math::Vec2;
use render::three_d::{
    OrbitCamera, SceneRenderSource, StaticEnvironment, StaticSceneLimits, StaticSceneRenderer,
    StaticSceneView, StaticViewLimits,
};
use render::three_d::{SceneHighlight, StaticCamera};
use scene_editor::{SceneResourceSnapshot, SnapshotPickGeometry};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Default)]
pub struct ScenePreview {
    #[cfg(test)]
    pub(crate) scene_evaluations: usize,
    gpu: Option<PreviewGpu>,
    display_request: Option<cell_3d::display::DisplayRequest>,
    pub selected: Option<SceneEntityId>,
    pub hover_probe: Option<(Vec2, Rect)>,
    hover_key: Option<(Vec2, Rect, StaticCamera)>,
    hovered: Option<SceneEntityId>,
    pub orbit: OrbitCamera,
    pub fit_requested: bool,
    pub interaction: crate::scene_interaction::SceneInteraction,
    playback: Option<cell_3d::runtime::PlaybackGroup>,
    playback_clip: Option<ResourceVersion>,
    clock_source: Option<(
        db::ProjectId,
        db::AssetId,
        cell_project::ProjectRevision,
        u64,
        Option<ResourceVersion>,
    )>,
    picker: cell_3d::picking::PickService,
    picker_scope: Option<(db::ProjectId, db::AssetId)>,
    effects: crate::scene_effects::SceneEffects,
}
type SceneSourceKey = (
    db::ProjectId,
    db::AssetId,
    cell_project::ProjectRevision,
    u64,
);
#[derive(Clone, Debug, PartialEq)]
enum SceneEvaluationKey {
    Empty,
    Scene {
        source: SceneSourceKey,
        clip: Option<ResourceVersion>,
        sample: cell_3d::runtime::TimeSample,
        looping: bool,
        draft: Option<(SceneEntityId, cell_3d::document::SceneTransform)>,
    },
}
struct PreviewGpu {
    scope: Option<(db::ProjectId, db::AssetId)>,
    device: Arc<wgpu::Device>,
    renderer: StaticSceneRenderer,
    effects_renderer: render::effects::EffectRenderer,
    view: StaticSceneView,
    projection: SceneProjection,
    ready_projection: SceneProjection,
    prepared_residency: Option<u64>,
    evaluation: Option<SceneEvaluationKey>,
    prepared_demand: Option<cell_3d::display::ResourceDemand>,
    version: Option<(
        db::ProjectId,
        db::AssetId,
        cell_project::ProjectRevision,
        u64,
    )>,
}
impl ScenePreview {
    pub fn set_display_request(
        &mut self,
        request: cell_3d::display::DisplayRequest,
    ) -> Result<(), String> {
        render::three_d::ResolvedRenderPlan::resolve(
            request,
            Default::default(),
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
        self.display_request = Some(request);
        Ok(())
    }
    pub fn resolved_display_plan(&self) -> Result<render::three_d::ResolvedRenderPlan, String> {
        let request = self.display_request.unwrap_or_else(|| {
            render::three_d::ResolvedRenderPlan::legacy_request(
                Default::default(),
                None,
                cell_3d::display::ViewPurpose::SceneEdit,
            )
        });
        render::three_d::ResolvedRenderPlan::resolve(
            request,
            Default::default(),
            Default::default(),
        )
        .map_err(|e| e.to_string())
    }
    pub(crate) fn accept_snapshot(&mut self, snapshot: &SceneResourceSnapshot) {
        let scope = (snapshot.project, snapshot.scene_asset);
        if self.picker_scope != Some(scope) {
            self.picker.clear();
            self.picker_scope = Some(scope);
        }
        self.picker.retain_for_projection(&snapshot.projection);
    }
    #[cfg(test)]
    pub(crate) fn resource_update_generation(&self) -> u64 {
        self.gpu
            .as_ref()
            .map_or(0, |g| g.renderer.stats().update_generation)
    }
    #[cfg(test)]
    pub(crate) fn pick_cache_stats(&self) -> cell_3d::picking::PickStats {
        self.picker.stats()
    }

    #[cfg(test)]
    pub(crate) fn hovered_for_test(&self) -> Option<SceneEntityId> {
        self.hovered
    }

    #[cfg(test)]
    pub(crate) fn animation_time_for_test(&self) -> Option<f64> {
        self.playback
            .as_ref()
            .map(|playback| playback.time_seconds())
    }

    pub fn pick(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        viewport: Vec2,
        point: Vec2,
    ) -> Result<cell_3d::picking::PickResult, String> {
        let camera = self
            .orbit
            .camera_with_minimum_far(viewport, 0.)
            .map_err(|error| error.to_string())?;
        let request = cell_3d::picking::PickRequest {
            viewport: [viewport.x, viewport.y],
            screen_point: [point.x, point.y],
            camera: cell_3d::picking::PickCamera {
                view_projection: camera.view_projection,
                origin: camera.origin,
            },
            backface: cell_3d::picking::PickBackfaceMode::IncludeBackFaces,
            max_hits: 64,
        };
        self.picker
            .pick(
                &snapshot.ready_projection(),
                &request,
                &SnapshotPickGeometry::new(snapshot),
            )
            .map_err(|error| error.to_string())
    }

    pub fn set_animation_clip(&mut self, clip: Option<ResourceVersion>) {
        self.playback_clip = clip;
        self.clock_source = None;
        let old = self.playback.take();
        self.playback = clip.map(|_| {
            let mut c = cell_3d::runtime::PlaybackGroup::new(1.).unwrap();
            if let Some(old) = old {
                c.speed = old.speed;
                c.looping = old.looping;
            }
            c
        });
    }
    pub fn play_animation(&mut self) {
        if let Some(playback) = &mut self.playback {
            if !playback.looping && playback.time_seconds() >= playback.last_frame_seconds() {
                playback.reset();
            }
            playback.playing = true;
        }
    }
    pub fn is_animation_playing(&self) -> bool {
        self.playback
            .as_ref()
            .is_some_and(|playback| playback.playing)
    }
    pub fn pause_animation(&mut self) {
        if let Some(playback) = &mut self.playback {
            playback.playing = false;
        }
    }
    pub fn ensure_first_animation(
        &mut self,
        snapshot: &SceneResourceSnapshot,
    ) -> Result<(), String> {
        if snapshot.animations.is_empty() && !snapshot.effects.is_empty() {
            self.playback_clip = None;
            return self.configure_clock(snapshot);
        }
        if self
            .playback_clip
            .is_none_or(|clip| !snapshot.animations.contains_key(&clip))
        {
            let clip = available_animation_clips(snapshot)
                .first()
                .map(|(id, _)| *id)
                .ok_or("当前 Scene 没有 Animation 资源")?;
            self.set_animation_clip(Some(clip));
        }
        self.configure_clock(snapshot)
    }

    pub fn animation_name<'a>(&self, snapshot: &'a SceneResourceSnapshot) -> Option<&'a str> {
        self.playback_clip
            .and_then(|clip| snapshot.animations.get(&clip))
            .map(|animation| animation.clip.name.as_str())
            .or_else(|| (!snapshot.effects.is_empty()).then_some("特效周期"))
    }

    pub fn next_animation_clip(
        &mut self,
        snapshot: &SceneResourceSnapshot,
    ) -> Result<String, String> {
        let available = available_animation_clips(snapshot);
        if available.is_empty() && !snapshot.effects.is_empty() {
            self.ensure_first_animation(snapshot)?;
            return Ok("特效周期".into());
        }
        if available.is_empty() {
            return Err("当前 Scene 没有 Animation 资源".into());
        }
        let next = self
            .playback_clip
            .and_then(|current| available.iter().position(|(id, _)| *id == current))
            .map_or(0, |index| (index + 1) % available.len());
        let (clip, name) = &available[next];
        self.set_animation_clip(Some(*clip));
        self.configure_clock(snapshot)?;
        Ok(name.clone())
    }
    fn configure_clock(&mut self, snapshot: &SceneResourceSnapshot) -> Result<(), String> {
        let key = (
            snapshot.project,
            snapshot.scene_asset,
            snapshot.project_revision,
            snapshot.author_revision,
            self.playback_clip,
        );
        if self.clock_source == Some(key) && self.playback.is_some() {
            return Ok(());
        }
        let duration = crate::scene_effects::group_duration(snapshot, self.playback_clip);
        if duration <= 0. {
            return Ok(());
        }
        if self
            .playback
            .as_ref()
            .is_none_or(|c| c.duration_seconds() != duration)
        {
            let old = self.playback.take();
            let mut clock =
                cell_3d::runtime::PlaybackGroup::new(duration).map_err(|e| e.to_string())?;
            if let Some(old) = old {
                clock.playing = old.playing;
                clock.looping = old.looping;
                clock.speed = old.speed;
                clock.seek(old.phase_seconds()).map_err(|e| e.to_string())?;
            }
            self.playback = Some(clock);
        }
        self.clock_source = Some(key);
        Ok(())
    }
    pub fn seek_animation(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        time: f64,
    ) -> Result<(), String> {
        self.configure_clock(snapshot)?;
        if let Some(c) = &mut self.playback {
            c.playing = false;
            c.seek(time).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn update_animation(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        dt: f64,
    ) -> Result<(), String> {
        if self.playback.is_none() {
            return Ok(());
        }
        self.configure_clock(snapshot)?;
        if let Some(c) = &mut self.playback {
            c.advance(dt).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn step_animation(&mut self, snapshot: &SceneResourceSnapshot) -> Result<(), String> {
        self.step_frame(snapshot, true)
    }
    pub fn step_frame(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        forward: bool,
    ) -> Result<(), String> {
        self.configure_clock(snapshot)?;
        if let Some(c) = &mut self.playback {
            c.step_frame(forward);
        }
        Ok(())
    }
    pub fn playback_warning(&self) -> Option<&str> {
        self.effects.warning.as_deref()
    }
    pub fn feedback_pending(&self) -> bool {
        self.effects.warning_changed
    }
    pub fn acknowledge_feedback(&mut self) {
        self.effects.warning_changed = false;
    }
    pub fn playback_position(&self) -> (f64, f64) {
        self.playback
            .as_ref()
            .map_or((0., 0.), |c| (c.phase_seconds(), c.duration_seconds()))
    }
    pub fn set_looping(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        value: bool,
    ) -> Result<(), String> {
        self.ensure_first_animation(snapshot)?;
        if let Some(c) = &mut self.playback {
            let phase = c.phase_seconds();
            c.looping = value;
            c.seek(phase).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn set_speed(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        value: f64,
    ) -> Result<(), String> {
        if ![0.25, 0.5, 1., 2.].contains(&value) {
            return Err("无效播放速度".into());
        }
        self.ensure_first_animation(snapshot)?;
        if let Some(c) = &mut self.playback {
            c.speed = value;
        }
        Ok(())
    }
    pub fn stop_animation(&mut self) {
        if let Some(c) = &mut self.playback {
            c.playing = false;
            c.reset();
        }
    }
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        snapshot: Option<&Arc<SceneResourceSnapshot>>,
    ) -> Result<(), String> {
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. {
            return Ok(());
        }
        let plan = self.resolved_display_plan()?;
        let device = frame.context.shared_device();
        let scope = snapshot.map(|s| (s.project, s.scene_asset));
        if self
            .gpu
            .as_ref()
            .is_none_or(|gpu| !Arc::ptr_eq(&gpu.device, &device) || gpu.scope != scope)
        {
            let mut limits = StaticSceneLimits::default();
            if !cfg!(target_arch = "wasm32") {
                limits.max_texture_bytes = 768 * 1024 * 1024;
                limits.max_decode_bytes = 768 * 1024 * 1024;
            }
            let consumer = match scope {
                Some((project, scene)) => frame.context.device_resources().scoped_consumer(
                    &format!("scene:{project}:{scene}"),
                    render::core::resource_budget::ConsumerKind::Scene,
                    Default::default(),
                ),
                None => frame.context.device_resources().budget().register_consumer(
                    render::core::resource_budget::ConsumerKind::Other,
                    Default::default(),
                ),
            }
            .map_err(|e| e.to_string())?;
            let renderer = StaticSceneRenderer::with_consumer(frame.context, limits, consumer)
                .map_err(|e| e.to_string())?;
            let view = StaticSceneView::new(&renderer, StaticViewLimits::default());
            let effects_renderer = render::effects::EffectRenderer::with_consumer(
                frame.context.device_resources().clone(),
                Default::default(),
                renderer.consumer().clone(),
            )
            .map_err(|e| e.to_string())?;
            self.gpu = Some(PreviewGpu {
                scope,
                device,
                effects_renderer,
                renderer,
                view,
                projection: Default::default(),
                ready_projection: Default::default(),
                prepared_residency: None,
                evaluation: None,
                prepared_demand: None,
                version: None,
            });
            self.fit_requested = true;
        }
        let gpu = self.gpu.as_mut().unwrap();
        plan.apply_to_view(&gpu.renderer, &mut gpu.view)
            .map_err(|e| e.to_string())?;
        let version = snapshot.map(|s| {
            (
                s.project,
                s.scene_asset,
                s.project_revision,
                s.author_revision,
            )
        });
        let draft = self.interaction.visual_edit();
        let sample = self
            .playback
            .as_ref()
            .map(|c| c.sample())
            .unwrap_or(cell_3d::runtime::TimeSample::from_ticks(0., 0).unwrap());
        let looping = self.playback.as_ref().is_none_or(|c| c.looping);
        let requested = version.map_or(SceneEvaluationKey::Empty, |source| {
            SceneEvaluationKey::Scene {
                source,
                clip: self.playback_clip,
                sample,
                looping,
                draft,
            }
        });
        // Camera/highlight changes still run the view path below, but do not resample a frozen
        // scene. Fit is a one-shot bounds request, not a true/false component of the saved key.
        if gpu.evaluation.as_ref() != Some(&requested) || self.fit_requested {
            if let Some(snapshot) = snapshot {
                #[cfg(test)]
                {
                    self.scene_evaluations += 1;
                }
                let projection = self.effects.sample(
                    snapshot,
                    self.playback_clip,
                    sample,
                    looping,
                    self.fit_requested || gpu.version != version,
                    draft,
                )?;
                let mut ready_projection = projection.clone();
                snapshot.retain_ready_draws(&mut ready_projection);
                gpu.renderer
                    .update(&ready_projection, &SnapshotSource(snapshot))
                    .map_err(|e| e.to_string())?;
                gpu.prepared_demand = Some(snapshot.demand);
                gpu.prepared_residency = Some(snapshot.residency_generation);
                gpu.ready_projection = ready_projection;
                gpu.projection = projection;
            } else {
                self.effects = Default::default();
                gpu.projection = Default::default();
                gpu.ready_projection = Default::default();
                gpu.prepared_residency = None;
                gpu.renderer
                    .update(&Default::default(), &EmptySource)
                    .map_err(|e| e.to_string())?;
                gpu.prepared_demand = None;
            }
            if gpu.version.map(|v| (v.0, v.1)) != version.map(|v| (v.0, v.1)) {
                self.fit_requested = true;
            }
            gpu.version = version;
            gpu.evaluation = Some(requested);
            self.hover_key = None;
        }
        // A visual payload upgrade does not change animation or FX time. Prepare resources
        // from the new authorized snapshot without evaluating the frozen projection again.
        if let Some(snapshot) = snapshot {
            if gpu.prepared_demand != Some(snapshot.demand)
                || gpu.prepared_residency != Some(snapshot.residency_generation)
            {
                self.effects.refresh_resources(snapshot)?;
                let mut ready_projection = gpu.projection.clone();
                snapshot.retain_ready_draws(&mut ready_projection);
                if gpu.prepared_demand != Some(snapshot.demand)
                    || ready_projection != gpu.ready_projection
                {
                    gpu.renderer
                        .update(&ready_projection, &SnapshotSource(snapshot))
                        .map_err(|e| e.to_string())?;
                }
                gpu.prepared_demand = Some(snapshot.demand);
                gpu.prepared_residency = Some(snapshot.residency_generation);
                gpu.ready_projection = ready_projection;
                self.hover_key = None;
            }
        }
        if self.fit_requested {
            self.orbit
                .fit(
                    self.effects
                        .bounds
                        .or_else(|| snapshot.and_then(|s| s.projection.bounds)),
                    size,
                )
                .map_err(|e| e.to_string())?;
            self.fit_requested = false;
        }
        let mut environment = StaticEnvironment::editor(size, self.orbit.distance());
        use render::three_d::{GridPlane, StandardView};
        environment.plane = match self.orbit.standard_view() {
            Some(StandardView::Front | StandardView::Back) => GridPlane::Xy,
            Some(StandardView::Left | StandardView::Right) => GridPlane::Yz,
            _ => GridPlane::Xz,
        };
        let camera = self
            .orbit
            .camera_with_minimum_far(size, (environment.fade_distance * 1.2).min(1e12))
            .map_err(|e| e.to_string())?;
        let width = (size.x * frame.scale_factor).ceil().clamp(1., 4096.) as u32;
        let height = (size.y * frame.scale_factor).ceil().clamp(1., 4096.) as u32;
        let target = match frame.images.get(image) {
            Some(target) if target.size() == (width, height) => target.clone(),
            _ => frame
                .images
                .create_target(image, width, height, wgpu::TextureFormat::Rgba8UnormSrgb)
                .map_err(|e| e.to_string())?,
        };
        self.interaction
            .prepare(snapshot, camera, bounds, frame.scale_factor)?;
        let probe = self
            .hover_probe
            .filter(|(_, b)| *b == bounds)
            .filter(|_| self.interaction.visual_transform().is_none())
            .filter(|(p, _)| !self.interaction.hovers_gizmo(*p));
        if let Some((point, bounds)) = probe {
            let key = (point, bounds, camera);
            if self.hover_key != Some(key) {
                self.hover_key = Some(key);
                self.hovered = snapshot.and_then(|snapshot| {
                    let request = cell_3d::picking::PickRequest {
                        viewport: [size.x, size.y],
                        screen_point: [point.x, point.y],
                        camera: cell_3d::picking::PickCamera {
                            view_projection: camera.view_projection,
                            origin: camera.origin,
                        },
                        backface: cell_3d::picking::PickBackfaceMode::IncludeBackFaces,
                        max_hits: 1,
                    };
                    self.picker
                        .pick(
                            &gpu.ready_projection,
                            &request,
                            &SnapshotPickGeometry::new(snapshot),
                        )
                        .ok()
                        .and_then(|r| {
                            r.nearest()
                                .and_then(|hit| author_owner(&gpu.projection, hit.entity))
                        })
                });
            }
        } else {
            self.hovered = None;
            self.hover_key = None;
        }
        let highlights = highlight_draws(&gpu.ready_projection, self.selected, self.hovered);
        let no_overrides = Default::default();
        let overlay = render::three_d::StaticEditorOverlay {
            highlights: Some(&highlights),
            transforms: &no_overrides,
            gizmo: Some(&self.interaction.mesh),
        };
        let basis = self.orbit.basis();
        let prepared = gpu
            .effects_renderer
            .prepare_managed(
                &self.effects.inputs(),
                render::effects::EffectCamera {
                    scene: camera,
                    right: basis.right,
                    up: basis.up,
                },
            )
            .map_err(|e| e.to_string())?;
        prepared.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        let result = gpu
            .renderer
            .encode_with_editor_and_linear_overlay(
                &mut gpu.view,
                frame.encoder,
                &target,
                camera,
                [0.018, 0.021, 0.028, 1.],
                &environment,
                &overlay,
                |pass| gpu.effects_renderer.encode(&prepared, pass),
            )
            .map_err(|e| e.to_string());
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        gpu.view.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        result
    }
}

fn available_animation_clips(snapshot: &SceneResourceSnapshot) -> Vec<(ResourceVersion, String)> {
    let mut clips: Vec<_> = snapshot
        .animations
        .iter()
        .map(|(id, animation)| (*id, animation.clip.name.clone()))
        .collect();
    let rank = |name: &str| match name {
        "Cycle_720" => 0,
        "Intake" => 1,
        "Compression" => 2,
        "Power" => 3,
        "Exhaust" => 4,
        _ => 5,
    };
    clips.sort_by(|a, b| {
        rank(&a.1)
            .cmp(&rank(&b.1))
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.0.cmp(&b.0))
    });
    clips
}

pub(crate) struct SnapshotSource<'a>(pub(crate) &'a SceneResourceSnapshot);
impl SceneRenderSource for SnapshotSource<'_> {
    fn decoded_primitive(
        &self,
        key: &cell_3d::projection::PrimitiveKey,
    ) -> Option<Arc<VerifiedPrimitive>> {
        self.0.prepared.primitive(key, self.model(key.model)?)
    }
    fn decoded_mips(&self, version: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.0.prepared.mips(version, self.texture(version)?)
    }

    fn resource_demand(&self) -> cell_3d::display::ResourceDemand {
        self.0.demand
    }
    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        reference
            .revision
            .map(|revision| ResourceVersion {
                asset: reference.asset,
                revision,
            })
            .or_else(|| self.0.current_versions.get(&reference.asset).copied())
    }
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset> {
        self.0
            .resources
            .models
            .get(&version.asset)
            .filter(|model| model.version == version)
            .map(|model| &model.document)
    }
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset> {
        self.0.materials.get(&version).map(AsRef::as_ref)
    }
    fn texture(&self, version: ResourceVersion) -> Option<&TextureAsset> {
        self.0.textures.get(&version).map(AsRef::as_ref)
    }
    fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        self.0.blocks.get(&block.blob).map(AsRef::as_ref)
    }
}
struct EmptySource;
impl SceneRenderSource for EmptySource {
    fn resolve(&self, _: &AssetRef) -> Option<ResourceVersion> {
        None
    }
    fn model(&self, _: ResourceVersion) -> Option<&ModelAsset> {
        None
    }
    fn material(&self, _: ResourceVersion) -> Option<&MaterialAsset> {
        None
    }
    fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
        None
    }
    fn block(&self, _: &DataBlock) -> Option<&[u8]> {
        None
    }
}

// Projection parent chains preserve Prefab instance identity; geometry sharing does not imply selection.
fn author_owner(
    projection: &SceneProjection,
    mut entity: ProjectedEntityId,
) -> Option<SceneEntityId> {
    for _ in 0..=projection.entities.len() {
        if let ProjectedEntityId::Author(id) = entity {
            return Some(id);
        }
        entity = projection
            .entities
            .iter()
            .find(|e| e.id == entity)?
            .parent?;
    }
    None
}
fn highlight_draws(
    projection: &SceneProjection,
    selected: Option<SceneEntityId>,
    hovered: Option<SceneEntityId>,
) -> BTreeMap<DrawIdentity, SceneHighlight> {
    if selected.is_none() && hovered.is_none() {
        return BTreeMap::new();
    }
    let mut children: BTreeMap<ProjectedEntityId, Vec<ProjectedEntityId>> = BTreeMap::new();
    for e in &projection.entities {
        if let Some(p) = e.parent {
            children.entry(p).or_default().push(e.id);
        }
    }
    let descendants = |root: Option<SceneEntityId>| {
        let mut found = BTreeSet::new();
        let mut pending: Vec<_> = root.map(ProjectedEntityId::Author).into_iter().collect();
        while let Some(e) = pending.pop() {
            if found.insert(e) {
                if let Some(c) = children.get(&e) {
                    pending.extend(c.iter().copied());
                }
            }
        }
        found
    };
    let selected = descendants(selected);
    let hovered = descendants(hovered);
    projection
        .draws
        .iter()
        .filter_map(|d| {
            if selected.contains(&d.entity) {
                Some((d.id.clone(), SceneHighlight::Selected))
            } else if hovered.contains(&d.entity) {
                Some((d.id.clone(), SceneHighlight::Hovered))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "scene_highlight_tests.rs"]
mod tests;
