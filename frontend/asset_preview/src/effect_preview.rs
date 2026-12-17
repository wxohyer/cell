//! 窗口持有的不可变特效资源与采样帧组合。
mod model_pick;
use crate::fire_effect_preview::{FireEffectPreview, MAX_SIZE};
use crate::particle_editor::{
    ParticleSelection, ParticleTransformTarget, ParticleVisibilityFilter,
    guides::build_particle_guides_with_palette,
};
#[cfg(test)]
use cell_3d::asset::*;
use cell_3d::projection::{ModelProjection, ProjectionLimits, project_static_model_from_asset};
use cell_3d::{effects::*, projection::WorldBounds, runtime::TimeSample};
use cell_graphics::paint_image::ExternalImageId;
use effect_render_shared::{
    build_render_resources, fluid_bounds, program_bounds, resolve, simulation_bounds,
    transformed_bounds, union,
};
use eui_winit::UiGpuFrame;
use math::{Rect, Vec2, core::Affine3d};
use render::{effects::*, three_d::*};
use scene_editor::AssetResourceSnapshot;
use scene_view::scene_gizmo::ViewportMoveGizmo;
use std::{sync::Arc, time::Duration};
use web_time::Instant;

/// All simulations follow the same document clock. Only a successfully
/// encoded frame may consume a presentation receipt, at most once.
#[derive(Default)]
struct SimulationPlayback {
    encoded: bool,
    last_present: Option<Instant>,
    accrued: Duration,
}

impl SimulationPlayback {
    fn step_due(&mut self, now: Instant, running: bool) -> bool {
        const STEP: Duration = Duration::from_nanos(16_666_667);
        let elapsed = self
            .last_present
            .replace(now)
            .map_or(Duration::ZERO, |last| now - last);
        if !running {
            self.accrued = Duration::ZERO;
            return false;
        }
        self.accrued = (self.accrued + elapsed.min(STEP * 2)).min(STEP * 2);
        if self.accrued < STEP {
            return false;
        }
        self.accrued -= STEP;
        true
    }
}

/// 将授权特效资源及采样帧投影到共享 GPU 的预览器，缓存最近成功样本。
pub struct EffectPreview {
    pub orbit: OrbitCamera,
    pub fit_requested: bool,
    /// 参考网格和坐标轴。
    pub ground: bool,
    /// XZ 参考平面底色，独立于网格。
    pub floor: bool,
    pub shadows: bool,
    pub axes: bool,
    pub white_background: bool,
    pub guides: bool,
    pub(super) viewport_palette: ViewportPalette,
    pub(super) gizmo_pose: Option<(EffectTransform, Affine3d)>,
    pub(super) curve_gizmo: Option<(ParticleTransformTarget, Option<Vec2>)>,
    pub(super) drawn_gizmo: Option<ViewportMoveGizmo>,
    pub(super) source: Option<Arc<AssetResourceSnapshot>>,
    references: Vec<ModelProjection>,
    reference_poses: Vec<ReferencePose>,
    references_dirty: bool,
    drawn_camera: Option<(cell_3d::picking::PickCamera, [f32; 2])>,
    program: Option<EffectProgram>,
    spatial_draft: Option<EffectProgram>,
    resources: EffectRenderResources,
    frame: EffectFrame,
    guide_palette: ViewportPalette,
    guide_frame: EffectFrame,
    guide_resources: EffectRenderResources,
    bounds: Option<WorldBounds>,
    gpu: Option<PreviewGpu>,
    deferred: bool,
    candidate_key: Option<(crate::effect_author_inspector::EffectAuthorVersion, u64)>,
    pub(super) builtin_author: Option<crate::effect_author_inspector::EffectAuthorVersion>,
    behavior: Option<Arc<[EffectControls]>>,
    sampled: Option<(TimeSample, f64, usize)>,
    visibility: ParticleVisibilityFilter,
    selected: ParticleSelection,
    playback: SimulationPlayback,
    pub(super) soundtrack_cursor: Option<f64>,
    pub(super) fire: FireEffectPreview,
    frozen: bool,
    #[cfg(test)]
    sample_evaluations: u64,
}
/// 参考模型的原始姿态与当前应用的编辑变换。
struct ReferencePose {
    visible: bool,
    slot: usize,
    transform: EffectTransform,
    bounds: Option<WorldBounds>,
    rest: Vec<math::core::Affine3d>,
    sampled_clip: Option<(cell_3d::projection::ResourceVersion, f64)>,
    limits: ProjectionLimits,
}

#[derive(PartialEq)]
struct EffectPicture {
    camera: StaticCamera,
    size: Vec2,
    palette: ViewportPalette,
    clear: [f64; 4],
    quality: cell_3d::display::QualityProfile,
    environment: Option<StaticEnvironment>,
    guides: bool,
    overlay: GizmoMesh,
}

/// 特效预览的共享设备、静态场景及特效渲染器状态，不自行提交。
struct PreviewGpu {
    picture: Option<(EffectPicture, render::ui::external_image::QueuedImage)>,
    device: Arc<wgpu::Device>,
    scene: StaticSceneRenderer,
    view: StaticSceneView,
    effects: EffectRenderer,
    fluid: render::fluid_scene::SceneFluidRenderer,
    runtime_fire: render::fire_scene::SceneFireRenderer,
    fire_lighting: render::fire_scene::FirePreviewLighting,
}
impl Default for EffectPreview {
    fn default() -> Self {
        Self {
            orbit: Default::default(),
            fit_requested: true,
            ground: true,
            floor: false,
            shadows: false,
            axes: false,
            white_background: false,
            guides: false,
            viewport_palette: ViewportPalette::dark(),
            gizmo_pose: None,
            curve_gizmo: None,
            drawn_gizmo: None,
            source: None,
            references: Vec::new(),
            reference_poses: Vec::new(),
            references_dirty: false,
            drawn_camera: None,
            program: None,
            spatial_draft: None,
            resources: Default::default(),
            frame: Default::default(),
            guide_palette: ViewportPalette::dark(),
            guide_frame: Default::default(),
            guide_resources: Default::default(),
            bounds: None,
            gpu: None,
            deferred: false,
            candidate_key: None,
            builtin_author: None,
            behavior: None,
            sampled: None,
            visibility: ParticleVisibilityFilter::default(),
            selected: ParticleSelection::Global,
            playback: Default::default(),
            soundtrack_cursor: None,
            fire: FireEffectPreview::default(),
            frozen: false,
            #[cfg(test)]
            sample_evaluations: 0,
        }
    }
}
impl EffectPreview {
    /// Install render data from the runtime's frozen, supplied Effect. This
    /// path never advances time or reads the author's currently open document.
    pub fn set_frozen_builtin_effect(&mut self, asset: &EffectAsset) -> Result<(), String> {
        if asset.has_fluid() || !Self::uses_builtin_resources(asset) {
            return Err("当前独立蓝图试跑只支持内置粒子资源；资产引用与浅水请使用作者预览".into());
        }
        self.install_builtin_program(asset)?;
        // Frozen samples already contain the host's controlled FireDraws.
        // The author solver must never run alongside the runtime renderer.
        self.fire = FireEffectPreview::default();
        self.frozen = true;
        Ok(())
    }

    pub fn frozen_frame_presented(&mut self) {
        if let Some(gpu) = &mut self.gpu {
            gpu.runtime_fire.presented();
        }
    }

    pub fn frozen_frame_pending(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|gpu| gpu.runtime_fire.pending())
    }

    /// Present an already evaluated runtime sample without resampling defaults.
    pub fn set_frozen_effect_frame(&mut self, sample: EffectFrame) -> bool {
        if self.frame == sample {
            return false;
        }
        self.frame = sample;
        self.sampled = None;
        true
    }

    pub(super) fn has_source(&self, snapshot: &Arc<AssetResourceSnapshot>) -> bool {
        self.source
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(s, snapshot))
    }

    pub fn clear_resources(&mut self) {
        self.frozen = false;
        self.builtin_author = None;
        self.source = None;
        self.sampled = None;
        self.candidate_key = None;
        self.drawn_camera = None;
        self.references.clear();
        self.reference_poses.clear();
        self.references_dirty = false;
        self.program = None;
        self.spatial_draft = None;
        self.resources = Default::default();
        self.frame = Default::default();
        self.guide_frame = Default::default();
        self.guide_resources = Default::default();
        self.gpu = None;
        self.playback = Default::default();
        self.fire = FireEffectPreview::default();
        self.bounds = None;
    }
    pub fn volume_count(&self) -> usize {
        self.frame.volumes.len()
    }
    pub fn surface_count(&self) -> usize {
        self.frame.surfaces.len()
    }
    pub fn peak_particle_candidates(&self) -> usize {
        self.program
            .as_ref()
            .and_then(|p| p.asset().max_particle_candidates().ok())
            .unwrap_or(0)
    }
    pub fn asset(&self) -> Option<&EffectAsset> {
        self.program.as_ref().map(|p| p.asset())
    }
    pub(super) fn has_author_version(
        &self,
        version: crate::effect_author_inspector::EffectAuthorVersion,
    ) -> bool {
        self.builtin_author == Some(version)
            || self
                .candidate_key
                .is_some_and(|(current, _)| current == version)
    }
    pub(super) fn sampled_phase(&self) -> f64 {
        self.sampled.map_or(0., |(_, phase, _)| phase)
    }

    pub(super) fn frame_selection(&mut self, size: Vec2) -> Result<(), StaticRenderError> {
        let phase = self.sampled_phase();
        let bounds = self
            .spatial_draft
            .as_ref()
            .or(self.program.as_ref())
            .map(EffectProgram::asset)
            .and_then(|asset| {
                if let ParticleSelection::Resource(i) = self.selected {
                    let index = self
                        .reference_poses
                        .iter()
                        .position(|pose| pose.slot == i)?;
                    return self.references[index].bounds;
                }
                if let ParticleSelection::System(i) = self.selected {
                    let system = asset.systems.get(i)?;
                    if let Some(fluid) = system.fluid() {
                        let anchor = asset.anchors.iter().find(|a| a.id == fluid.anchor)?;
                        return Some(transformed_bounds(
                            fluid_bounds(fluid),
                            anchor.preview_transform.matrix(),
                        ));
                    }
                    if let Some(fire) = system.fire() {
                        let anchor = asset.anchors.iter().find(|a| a.id == fire.anchor)?;
                        return Some(transformed_bounds(
                            simulation_bounds(fire)?,
                            anchor.preview_transform.matrix(),
                        ));
                    }
                    return system
                        .particles()?
                        .emitters
                        .iter()
                        .filter_map(|e| {
                            ParticleTransformTarget::Emitter(e.id.clone()).focus_bounds(
                                asset,
                                self.bounds,
                                phase,
                            )
                        })
                        .reduce(union);
                }
                ParticleTransformTarget::selected(asset, &self.selected)?.focus_bounds(
                    asset,
                    self.bounds,
                    phase,
                )
            })
            .or(self.bounds);
        self.orbit.fit(bounds, size)?;
        self.fit_requested = false;
        Ok(())
    }

    pub(super) fn set_spatial_draft(&mut self, asset: Option<&EffectAsset>) -> Result<(), String> {
        let asset = asset.filter(|asset| Some(*asset) != self.asset());
        let program = match asset {
            Some(asset) => {
                if self
                    .spatial_draft
                    .as_ref()
                    .is_some_and(|active| active.asset() == asset)
                {
                    return Ok(());
                }
                Some(asset.compile().map_err(|error| error.to_string())?)
            }
            None if self.spatial_draft.is_none() => return Ok(()),
            None => None,
        };
        // 移动过程复用已授权的资源和取景范围，只重新采样当前播放时刻。
        if let Some(active) = program.as_ref().or(self.program.as_ref()) {
            self.fire.update(active.asset())?;
        }
        self.spatial_draft = program;
        self.refresh_reference_transforms();
        self.sampled = None;
        self.refresh_guides();
        Ok(())
    }
    fn refresh_guides(&mut self) {
        if let Some(gpu) = &mut self.gpu {
            gpu.picture = None;
        }
        if let Some(program) = self.spatial_draft.as_ref().or(self.program.as_ref()) {
            for pose in &mut self.reference_poses {
                let visible = self.visibility.is_visible(
                    &ParticleSelection::Resource(pose.slot),
                    &self.selected,
                    program.asset(),
                );
                if pose.visible != visible {
                    pose.visible = visible;
                    self.references_dirty = true;
                }
            }
            self.fire
                .set_visibility(program.asset(), &self.visibility, &self.selected);
            (self.guide_frame, self.guide_resources) = build_particle_guides_with_palette(
                program.asset(),
                self.bounds,
                &self.selected,
                self.guide_palette,
                &self.visibility,
            );
        }
    }
    pub fn set_visibility_and_selection(
        &mut self,
        visibility: ParticleVisibilityFilter,
        selected: ParticleSelection,
    ) {
        if self.visibility != visibility || self.selected != selected {
            self.visibility = visibility;
            self.selected = selected;
            self.sampled = None;
            self.refresh_guides();
        }
    }
    pub(super) fn selected_texture(&self) -> Option<&Arc<cell_3d::asset::DecodedTextureMip>> {
        let ParticleSelection::Resource(index) = self.selected else {
            return None;
        };
        let resource = self.asset()?.resources.get(index)?;
        self.resources.textures.get(&resource.id)
    }

    pub fn is_ready(&self) -> bool {
        self.program.is_some()
    }
    pub fn is_once(&self) -> bool {
        self.program
            .as_ref()
            .is_some_and(|p| p.asset().play_mode == PlayMode::Once)
    }
    pub fn name(&self) -> &str {
        self.program
            .as_ref()
            .map_or("特效", |p| p.asset().name.as_str())
    }
    pub fn mode_label(&self) -> &str {
        if self
            .program
            .as_ref()
            .is_some_and(|p| p.asset().play_mode == PlayMode::Periodic)
        {
            "周期预热 · 教学示意"
        } else {
            "有限播放 · 教学示意"
        }
    }
    pub fn set_source(
        &mut self,
        snapshot: Arc<AssetResourceSnapshot>,
    ) -> Result<(f64, bool), String> {
        if self.has_source(&snapshot) {
            let a = self.program.as_ref().ok_or("特效尚未编译")?.asset();
            return Ok((
                f64::from(a.duration_ticks) / 120.,
                a.play_mode == PlayMode::Periodic,
            ));
        }
        let asset = snapshot
            .effects
            .get(&snapshot.root)
            .ok_or("特效描述不在授权快照中")?;
        let metadata = (
            f64::from(asset.duration_ticks) / 120.,
            asset.play_mode == PlayMode::Periodic,
        );
        if self.source.as_ref().map(|s| s.root.asset) != Some(snapshot.root.asset) {
            self.fit_requested = true;
        }
        if self
            .source
            .as_ref()
            .is_some_and(|s| s.project != snapshot.project || s.root.asset != snapshot.root.asset)
        {
            self.clear_resources();
        }
        self.install_authorized_asset(&snapshot, asset)?;
        self.candidate_key = None;
        self.source = Some(snapshot);
        self.builtin_author = None;
        Ok(metadata)
    }

    fn install_authorized_asset(
        &mut self,
        snapshot: &AssetResourceSnapshot,
        asset: &EffectAsset,
    ) -> Result<(), String> {
        let program = asset.compile().map_err(|e| e.to_string())?;
        let resources = build_render_resources(
            asset,
            |r| resolve(r, &snapshot.current_versions),
            |v| snapshot.textures.get(&v).map(AsRef::as_ref),
            |v| snapshot.models.get(&v).map(AsRef::as_ref),
            |b| snapshot.blocks.get(&b.blob).map(AsRef::as_ref),
            &snapshot.prepared,
        )?;
        // Slots used by a surface already draw through the effect renderer.
        // Only unbound model slots are editor reference geometry.
        let mut references = Vec::<ModelProjection>::new();
        let mut poses = Vec::new();
        let mut limits = ProjectionLimits {
            max_model_nodes: 16_384,
            max_depth: 256,
            max_name_bytes: 1024 * 1024,
            max_draws: StaticSceneLimits::default().max_draws,
            ..Default::default()
        };
        for (index, slot) in asset.resources.iter().enumerate() {
            if slot.kind != ResourceKind::Model || asset.surfaces.iter().any(|surface| {
                matches!(&surface.geometry, SurfaceGeometry::ModelPrimitive { model, .. } if model == &slot.id)
            }) {
                continue;
            }
            let EffectResourceSource::Asset(reference) = &slot.source else {
                continue;
            };
            let version =
                resolve(reference, &snapshot.current_versions).ok_or("参考模型版本未解析")?;
            let model = snapshot.models.get(&version).ok_or("参考模型未加载")?;
            let pose_limits = limits;
            let projection = project_static_model_from_asset(version, model, limits, &|| false)
                .map_err(|e| e.to_string())?;
            limits.max_draws = limits.max_draws.saturating_sub(projection.draws.len());
            limits.max_model_nodes = limits
                .max_model_nodes
                .saturating_sub(projection.model_nodes);
            poses.push(ReferencePose {
                visible: true,
                slot: index,
                sampled_clip: None,
                limits: pose_limits,
                transform: EffectTransform::default(),
                bounds: projection.bounds,
                rest: projection.draws.iter().map(|draw| draw.world).collect(),
            });
            references.push(projection);
        }
        self.install_program(program, Some(resources), Some((references, poses)))
    }

    // A draft can remove slots, but cannot acquire a new dependency, change a pin
    // or reorder the saved slots. The complete source remains available for undo.
    fn authorized_resource_subset(saved: &EffectAsset, candidate: &EffectAsset) -> bool {
        let mut slots = saved.resources.iter();
        candidate.resources.iter().all(|slot| {
            slots.any(|s| s.id == slot.id && s.kind == slot.kind && s.source == slot.source)
        })
    }

    pub(super) fn same_resource_bindings(saved: &EffectAsset, candidate: &EffectAsset) -> bool {
        saved.resources.len() == candidate.resources.len()
            && Self::authorized_resource_subset(saved, candidate)
    }

    // The simulation may use unbounded ticks for periodic pre-roll. The model
    // follows the visible playhead instead, even when seeking backwards.
    fn sample_references(&mut self, phase: f64) -> Result<(), String> {
        let Some(source) = &self.source else {
            return Ok(());
        };
        let Some(program) = self.spatial_draft.as_ref().or(self.program.as_ref()) else {
            return Ok(());
        };
        let mut changes = Vec::new();
        let mut draws = 0usize;
        for (index, (pose, projection)) in self
            .reference_poses
            .iter()
            .zip(&self.references)
            .enumerate()
        {
            let version = projection.model;
            let clip = program
                .asset()
                .resources
                .get(pose.slot)
                .and_then(|slot| slot.preview_animation)
                .and_then(|selected| {
                    source
                        .model_animations
                        .get(&version)?
                        .iter()
                        .find(|(id, _)| {
                            id.asset == selected.asset && Some(id.revision) == selected.revision
                        })
                });
            let key = clip.map(|(id, a)| (*id, phase.clamp(0., a.clip.duration)));
            if pose.sampled_clip == key {
                draws += projection.draws.len();
                continue;
            }
            let model = source.models.get(&version).ok_or("缺少参考模型")?;
            let next = match (clip, key) {
                (Some((_, a)), Some((_, seconds))) => {
                    crate::model_preview::pose::project_asset_pose(
                        version,
                        model,
                        &a.clip,
                        seconds,
                        pose.limits,
                    )?
                }
                _ => project_static_model_from_asset(version, model, pose.limits, &|| false)
                    .map_err(|e| e.to_string())?,
            };
            draws += next.draws.len();
            changes.push((index, key, next));
        }
        if draws > StaticSceneLimits::default().max_draws {
            return Err("参考模型动画超出绘制预算".into());
        }
        if changes.is_empty() {
            return Ok(());
        }
        for (index, key, next) in changes {
            let pose = &mut self.reference_poses[index];
            pose.sampled_clip = key;
            pose.bounds = next.bounds;
            pose.rest = next.draws.iter().map(|draw| draw.world).collect();
            pose.transform = EffectTransform::default();
            self.references[index] = next;
        }
        self.references_dirty = true;
        self.drawn_camera = None;
        self.refresh_reference_transforms();
        Ok(())
    }

    // Always derive from the original pose to avoid drift during long drags and cancellation.
    fn refresh_reference_transforms(&mut self) {
        let Some(program) = self.spatial_draft.as_ref().or(self.program.as_ref()) else {
            return;
        };
        for (pose, projection) in self.reference_poses.iter_mut().zip(&mut self.references) {
            let Some(slot) = program.asset().resources.get(pose.slot) else {
                continue;
            };
            let transform = slot.preview_transform.unwrap_or_default();
            if pose.transform == transform {
                continue;
            }
            let world = math::core::Affine3d::from_scale_rotation_translation(
                transform.scale,
                transform.rotation,
                transform.translation,
            );
            for (draw, rest) in projection.draws.iter_mut().zip(&pose.rest) {
                draw.world = world * *rest;
            }
            projection.bounds = pose
                .bounds
                .map(|bounds| transformed_bounds(bounds, transform.matrix()));
            pose.transform = transform;
            self.drawn_camera = None;
            self.references_dirty = true;
        }
    }

    pub(super) fn uses_builtin_resources(asset: &EffectAsset) -> bool {
        asset
            .resources
            .iter()
            .all(|resource| matches!(resource.source, EffectResourceSource::Builtin { .. }))
    }

    pub(super) fn set_builtin_author(
        &mut self,
        version: crate::effect_author_inspector::EffectAuthorVersion,
        asset: &EffectAsset,
    ) -> Result<(), String> {
        if self
            .builtin_author
            .is_some_and(|old| old.asset != version.asset || old.project != version.project)
        {
            self.clear_resources();
            self.fit_requested = true;
        }
        if self.builtin_author.is_none() || self.asset() != Some(asset) {
            self.install_builtin_program(asset)?;
        }
        self.source = None;
        self.candidate_key = None;
        self.builtin_author = Some(version);
        Ok(())
    }

    fn install_builtin_program(&mut self, asset: &EffectAsset) -> Result<(), String> {
        if !Self::uses_builtin_resources(asset) {
            return Err("粒子特效的项目资源引用需要先授权加载".into());
        }
        asset
            .validate_committed()
            .map_err(|error| error.to_string())?;
        let program = asset.compile().map_err(|error| error.to_string())?;
        let reuse_resources = self.builtin_author.is_some()
            && self
                .asset()
                .is_some_and(|current| current.resources == asset.resources);
        let resources = if reuse_resources {
            None
        } else {
            Some(build_render_resources(
                asset,
                |_| None,
                |_| None,
                |_| None,
                |_| None,
                &Default::default(),
            )?)
        };
        self.install_program(program, resources, Some(Default::default()))
    }

    fn install_program(
        &mut self,
        program: EffectProgram,
        resources: Option<EffectRenderResources>,
        references: Option<(Vec<ModelProjection>, Vec<ReferencePose>)>,
    ) -> Result<(), String> {
        let bounds = program_bounds(&program, resources.as_ref().unwrap_or(&self.resources))?;
        let asset = program.asset();
        self.fit_requested |=
            asset.has_fluid() && !self.asset().is_some_and(EffectAsset::has_fluid);
        let had_fire = self.fire.is_active();
        self.fire.update(asset)?;
        self.spatial_draft = None;
        self.fit_requested |=
            self.bounds.is_none() && bounds.is_some() || !had_fire && self.fire.is_active();
        if let Some((models, poses)) = references {
            if !self.references.is_empty() || !models.is_empty() {
                self.gpu = None;
            }
            self.drawn_camera = None;
            self.references_dirty = false;
            self.references = models;
            self.reference_poses = poses;
        }
        self.program = Some(program);
        self.refresh_reference_transforms();
        if let Some(resources) = resources {
            self.resources = resources;
        }
        self.bounds = bounds
            .into_iter()
            .chain(self.references.iter().filter_map(|p| p.bounds))
            .reduce(union);
        self.refresh_guides();
        self.sampled = None;
        Ok(())
    }
    /// 在同一资源闭包上覆盖已授权作者参数或可丢弃 Draft。
    /// 不改变 ResourceVersion，也不发布派生描述符。
    pub fn set_author_candidate(
        &mut self,
        version: crate::effect_author_inspector::EffectAuthorVersion,
        generation: u64,
        candidate: &EffectAsset,
    ) -> Result<(), String> {
        let key = (version, generation);
        if self.candidate_key == Some(key)
            && self
                .asset()
                .is_some_and(|active| Self::same_resource_bindings(active, candidate))
        {
            return Ok(());
        }
        if self.builtin_author == Some(version) {
            if self.asset() != Some(candidate) {
                self.install_builtin_program(candidate)?;
            }
            self.candidate_key = Some(key);
            return Ok(());
        }
        let source = self.source.as_ref().ok_or("正在准备 Effect 预览资源")?;
        if source.project != version.project
            || source.root.asset != version.asset
            || source.project_revision != version.project_revision
        {
            return Err("Effect 作者参数与预览资源基线不一致，等待刷新".into());
        }
        let saved = source
            .effects
            .get(&source.root)
            .ok_or("Effect 预览缺少已授权来源")?;
        if !Self::authorized_resource_subset(saved, candidate) {
            return Err("Effect 资源引用已改变，等待重新授权加载；未套用旧纹理".into());
        }
        // Remounting the inspector renews its generation even if its complete
        // authorized draft and the compiled program are identical.
        if self
            .candidate_key
            .is_some_and(|(prior, _)| prior == version)
            && self.asset() == Some(candidate)
        {
            self.candidate_key = Some(key);
            return Ok(());
        }
        if self
            .asset()
            .is_some_and(|active| Self::same_resource_bindings(active, candidate))
        {
            let program = candidate.compile().map_err(|e| e.to_string())?;
            self.install_program(program, None, None)?;
        } else {
            let snapshot = Arc::clone(source);
            self.install_authorized_asset(&snapshot, candidate)?;
        }
        self.candidate_key = Some(key);
        Ok(())
    }
    pub(super) fn set_behavior_samples(&mut self, samples: Option<Arc<[EffectControls]>>) -> bool {
        if self.behavior.is_none() && samples.is_none() {
            return false;
        }
        self.behavior = samples;
        self.sampled = None;
        self.fire.restart_playback();
        true
    }

    pub fn sample(&mut self, time: TimeSample) -> Result<usize, String> {
        self.sample_at_phase(time, time.seconds())
    }

    pub(super) fn sample_at_phase(
        &mut self,
        time: TimeSample,
        phase: f64,
    ) -> Result<usize, String> {
        if let Some((sample, previous_phase, count)) = self.sampled
            && sample == time
            && previous_phase == phase
        {
            return Ok(count);
        }
        let program = self
            .spatial_draft
            .as_ref()
            .or(self.program.as_ref())
            .ok_or("特效尚未就绪")?;
        #[cfg(test)]
        {
            self.sample_evaluations += 1;
        }
        let mut frame = if let Some(controls) = self
            .behavior
            .as_ref()
            .and_then(|samples| samples.get((phase * 60. + 1e-7).floor() as usize))
        {
            // Each cached run begins at local zero. Burst timestamps and rate
            // histories must sample that same origin after a natural wrap.
            let local = TimeSample::from_ticks(
                phase * f64::from(program.asset().tick_rate),
                time.request_generation,
            )
            .map_err(|e| e.to_string())?;
            program.evaluate_controlled(local, &EffectInstance::default(), controls)
        } else {
            program.evaluate(time, &EffectInstance::default())
        }
        .map_err(|e| e.to_string())?;
        self.visibility
            .filter_frame(&mut frame, &self.selected, program.asset());
        let count = frame.particles.len();
        if let Some(gpu) = &mut self.gpu {
            gpu.picture = None;
        }
        self.sample_references(phase)?;
        self.frame = frame;
        self.sampled = Some((time, phase, count));
        Ok(count)
    }
    pub(super) fn has_simulation(&self) -> bool {
        self.fire.is_active() || !self.frame.fluid.is_empty()
    }

    pub(super) fn fluid_diagnostics(&self, index: usize) -> Option<String> {
        let id = &self.asset()?.systems.get(index)?.id;
        self.gpu.as_ref()?.fluid.diagnostics(0, id)
    }

    pub(super) fn fluid_pending(&self) -> bool {
        self.gpu.as_ref().is_some_and(|gpu| gpu.fluid.pending())
    }

    pub(super) fn fluid_warning(&self) -> Option<&str> {
        self.gpu.as_ref()?.fluid.warning()
    }

    // Consume mixer time without calling seek: seek would invalidate the
    // simulation generation and reset continuous emitters on every frame.
    pub(super) fn soundtrack_delta(&self, clock: &cell_3d::runtime::PlaybackGroup) -> Option<f64> {
        let mut delta = self.soundtrack_cursor? - clock.phase_seconds();
        if clock.looping && delta < -clock.duration_seconds() * 0.5 {
            delta += clock.duration_seconds();
        }
        Some(delta.max(0.) / clock.speed)
    }

    pub(super) fn suspend_presentation(&mut self) {
        self.soundtrack_cursor = None;
        self.playback = Default::default();
        self.fire.suspend();
        if let Some(gpu) = &mut self.gpu {
            gpu.fluid.mark_encoded(false);
        }
    }

    pub(super) fn presented(
        &mut self,
        foreground: bool,
        clock: &mut cell_3d::runtime::PlaybackGroup,
    ) -> Result<bool, String> {
        // A frame that hides the last water surface must still retire its state.
        let replaying = self.fluid_pending();
        if let Some(gpu) = &mut self.gpu {
            gpu.fluid.presented();
        }
        if !std::mem::take(&mut self.playback.encoded) {
            return Ok(false);
        }
        let now = Instant::now();
        let playing = foreground && clock.playing;
        let audio = self.soundtrack_delta(clock).filter(|_| playing);
        let running = playing && audio.is_none() && !replaying && !self.fire.needs_present(clock);
        let step = self.playback.step_due(now, running);
        let elapsed = audio.unwrap_or(if step { 1. / 60. } else { 0. });
        if elapsed > 0. {
            clock.advance(elapsed).map_err(|e| e.to_string())?;
        }
        let fire_changed = self.fire.presented(
            now,
            foreground,
            clock,
            audio.is_some(),
            self.spatial_draft
                .as_ref()
                .or(self.program.as_ref())
                .zip(self.behavior.as_deref()),
        )?;
        Ok(elapsed > 0. || fire_changed || replaying)
    }

    pub fn suspend_gpu_preparation(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.effects.cancel_pending_uploads();
        }
        self.deferred = false;
        self.suspend_presentation();
    }
    pub fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        eui_winit::FrameDemand {
            cpu_preparation_pending: self.gpu.as_ref().is_some_and(|gpu| {
                gpu.effects.cpu_preparation_pending()
                    || gpu.scene.streamed_cpu_preparation_pending()
            }),
            budget_deferred: self.deferred
                || self.gpu.as_ref().is_some_and(|gpu| {
                    gpu.effects.budget_deferred() || gpu.effects.pending_resources() > 0
                }),
            ..Default::default()
        }
    }
    pub(super) fn pick_wire(&self, position: Vec2, size: Vec2) -> Option<usize> {
        if !self.guides {
            return None;
        }
        let program = self.spatial_draft.as_ref().or(self.program.as_ref())?;
        crate::particle_editor::collider_wire::pick_collider_wire_at_phase(
            program.asset(),
            &self.selected,
            &self.visibility,
            self.orbit.camera(size).ok()?,
            size,
            position,
            self.sampled_phase(),
        )
    }

    fn curve_mesh(
        state: Option<&(ParticleTransformTarget, Option<Vec2>)>,
        program: Option<&EffectProgram>,
        camera: StaticCamera,
        size: Vec2,
    ) -> Option<GizmoMesh> {
        // The mesh contains camera-dependent screen offsets. Never reuse it
        // across orbit, pan, zoom, viewport resize or a new draft.
        state.and_then(|(target, pointer)| {
            let asset = program?.asset();
            let ParticleTransformTarget::PathPoint { path, .. } = target else {
                return None;
            };
            let index = asset.paths.iter().position(|p| p.id == *path)?;
            let geometry = ParticleTransformTarget::curve_geometry(asset, index, camera, size)?
                .with_curve_controls(true);
            Some(geometry.mesh(
                None,
                pointer.and_then(|p| geometry.hit(p)),
                target.active_handle(asset),
            ))
        })
    }

    fn prepare_viewport(&mut self) -> (ViewportPalette, [f64; 4]) {
        let (palette, clear) = if self.white_background {
            (ViewportPalette::light(), [0.9, 0.9, 0.9, 1.])
        } else {
            let palette = self.viewport_palette;
            (
                palette,
                ViewportPalette::linear(palette.particle).map(f64::from),
            )
        };
        // 换肤也适用于暂停帧，保留当前空间草稿、采样与播放时刻。
        if self.guide_palette != palette {
            self.guide_palette = palette;
            self.refresh_guides();
        }
        (palette, clear)
    }
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
    ) -> Result<(), String> {
        self.deferred = false;
        self.playback.encoded = false;
        if let Some(gpu) = &mut self.gpu {
            gpu.fluid.mark_encoded(false);
        }
        self.drawn_camera = None;
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. {
            return Ok(());
        }
        if self.fit_requested {
            self.orbit
                .fit(self.bounds, size)
                .map_err(|e| e.to_string())?;
            self.fit_requested = false;
        }
        let device = frame.context.shared_device();
        if self
            .gpu
            .as_ref()
            .is_none_or(|g| !Arc::ptr_eq(&g.device, &device))
        {
            let consumer = frame
                .context
                .device_resources()
                .budget()
                .register_consumer(
                    render::core::resource_budget::ConsumerKind::Asset,
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let Some(scene) = StaticSceneRenderer::with_consumer_and_frame_budget(
                frame.context,
                StaticSceneLimits::default(),
                consumer,
                frame.resources,
            )
            .map_err(|e| e.to_string())?
            else {
                self.deferred = true;
                return Ok(());
            };
            self.references_dirty = !self.references.is_empty();
            let view = StaticSceneView::try_new(&scene, StaticViewLimits::default())
                .map_err(|e| e.to_string())?;
            let effects = EffectRenderer::with_consumer(
                frame.context.device_resources().clone(),
                EffectRenderLimits::default(),
                scene.consumer().clone(),
            )
            .map_err(|e| e.to_string())?;
            self.gpu = Some(PreviewGpu {
                picture: None,
                device,
                scene,
                view,
                effects,
                fluid: Default::default(),
                runtime_fire: Default::default(),
                fire_lighting: Default::default(),
            });
        }
        let (palette, clear) = self.prepare_viewport();
        let phase = self.sampled_phase();
        let program = self.spatial_draft.as_ref().or(self.program.as_ref());
        let gpu = self.gpu.as_mut().unwrap();
        if !self.references.is_empty() {
            if self.references_dirty {
                gpu.picture = None;
                // Keep the authorized projections intact for undo, picking and changes of Solo.
                let visible: std::borrow::Cow<'_, [ModelProjection]> =
                    if self.reference_poses.iter().all(|p| p.visible) {
                        std::borrow::Cow::Borrowed(&self.references)
                    } else {
                        std::borrow::Cow::Owned(
                            self.references
                                .iter()
                                .zip(&self.reference_poses)
                                .filter(|(_, pose)| pose.visible)
                                .map(|(model, _)| model.clone())
                                .collect(),
                        )
                    };
                if !gpu
                    .scene
                    .try_update_rigid_model_transforms(&visible)
                    .map_err(|error| error.to_string())?
                {
                    let source = crate::asset_thumbnail::SnapshotSource::scene(
                        self.source.as_deref().ok_or("缺少参考模型快照")?,
                    );
                    gpu.scene
                        .begin_streamed_models(&visible, &source)
                        .map_err(|error| error.to_string())?;
                }
                self.references_dirty = false;
            }
            let preparation = crate::preview_resource_frame::prepare(&mut gpu.scene, frame)?;
            if !preparation.ready {
                self.deferred = true;
                return Ok(());
            }
        }
        gpu.view.set_viewport_palette(Some(palette));
        let raw = size * frame.scale_factor;
        self.fire
            .prepare(frame.context, self.guides && self.visibility.show_fire_grid)?;
        gpu.view.set_raster_quality(self.fire.quality());
        // Keep a stable studio rig through prewarm, rewinds and dark intervals.
        let lit = self.reference_poses.iter().any(|p| p.visible) && self.fire.lights_references();
        if !gpu
            .scene
            .set_studio_environment_with_budget(
                &mut gpu.view,
                lit.then_some(render::three_d::StudioEnvironment {
                    intensity: 1.45,
                    ..Default::default()
                }),
                frame.resources,
            )
            .map_err(|e| e.to_string())?
        {
            self.deferred = true;
            return Ok(());
        }
        gpu.view.set_shading(if lit {
            ShadingSettings {
                mode: ShadingMode::MaterialPreview,
                ..Default::default()
            }
        } else {
            ShadingSettings::default()
        });
        let down = if self.fire.is_active() || (self.frozen && !self.frame.fire.is_empty()) {
            (MAX_SIZE[0] / raw.x.max(1.))
                .min(MAX_SIZE[1] / raw.y.max(1.))
                .min(1.)
        } else {
            (2048. / raw.x.max(raw.y).max(1.)).min(1.)
        };
        let width = (raw.x * down).ceil().clamp(1., 2048.) as u32;
        let height = (raw.y * down).ceil().clamp(1., 2048.) as u32;
        let camera = self
            .orbit
            .camera(Vec2::new(width as f32, height as f32))
            .map_err(|e| e.to_string())?;
        let basis = self.orbit.basis();
        let mut inputs = vec![EffectRenderInput {
            instance_id: 0,
            frame: &self.frame,
            resources: &self.resources,
        }];
        if self.guides {
            inputs.push(EffectRenderInput {
                instance_id: u64::MAX,
                frame: &self.guide_frame,
                resources: &self.guide_resources,
            });
        }
        let gizmo = self.gizmo_pose.and_then(|(pose, parent)| {
            let (pose, parent) = if let ParticleSelection::Collider(_) = self.selected {
                let asset = program?.asset();
                ParticleTransformTarget::selected(asset, &self.selected)?
                    .preview_pose(asset, phase)?
            } else {
                (pose, parent)
            };
            let transform = cell_3d::document::SceneTransform {
                translation: pose.translation,
                rotation: pose.rotation,
                scale: pose.scale,
            };
            ViewportMoveGizmo::new(transform, parent, camera, size).ok()
        });
        let move_mesh = gizmo.as_ref().map(|gizmo| gizmo.mesh(palette));
        let transforms = std::collections::BTreeMap::new();
        let curve_mesh = Self::curve_mesh(self.curve_gizmo.as_ref(), program, camera, size);
        // Draw object wires first. Preserve the complete active tool even at the
        // overlay budget, and never submit an incomplete triangle.
        let mut overlay = GizmoMesh::default();
        if self.guides
            && let Some(program) = program
        {
            crate::particle_editor::collider_wire::append_collider_wire_at_phase(
                &mut overlay,
                program.asset(),
                &self.selected,
                &self.visibility,
                camera,
                size,
                palette,
                phase,
            );
        }
        if let Some(mut handles) = curve_mesh.or(move_mesh) {
            overlay
                .vertices
                .truncate(MAX_GIZMO_VERTICES.saturating_sub(handles.vertices.len()));
            overlay.vertices.append(&mut handles.vertices);
        }
        let studio = !self.frozen && self.orbit.projection() == CameraProjection::Perspective;
        let studio_shadows =
            studio && self.shadows && self.reference_poses.iter().any(|p| p.visible);
        let environment = (self.ground
            || self.axes
            || self.floor
            || studio_shadows
            || !overlay.vertices.is_empty())
        .then(|| StaticEnvironment {
            sky: false,
            grid: self.ground,
            axes: Some(self.axes),
            studio,
            studio_shadows,
            plane_fill: self.floor,
            ..StaticEnvironment::editor(size, self.orbit.distance())
        });
        // Reuse only an identical evaluated sample. Fire and fluid own separate
        // presentation histories and must always pass through their renderers.
        let picture = (self.sampled.is_some()
            && !self.frozen
            && !self.fire.is_active()
            && self.frame.fire.is_empty()
            && self.frame.fluid.is_empty()
            && !self.references.is_empty()
            && !gpu.fluid.needs_redraw())
        .then(|| EffectPicture {
            camera,
            size,
            palette,
            clear,
            quality: self.fire.quality(),
            environment,
            guides: self.guides,
            overlay: overlay.clone(),
        });
        if let (Some(current), Some((old, queued)), Some(target)) =
            (&picture, &gpu.picture, frame.images.get(image))
            && current == old
            && target.size() == (width, height)
            && queued.matches(target)
        {
            self.drawn_gizmo = gizmo;
            self.drawn_camera = Some((
                cell_3d::picking::PickCamera {
                    view_projection: camera.view_projection,
                    origin: camera.origin,
                },
                [size.x, size.y],
            ));
            return Ok(());
        }
        gpu.picture = None;
        let editor = (!overlay.vertices.is_empty()).then_some(StaticEditorOverlay {
            transforms: &transforms,
            highlights: None,
            gizmo: Some(&overlay),
        });
        let dynamic = gpu
            .scene
            .estimated_dynamic_upload_bytes(&gpu.view, environment.as_ref(), editor.as_ref())
            .map_err(|e| e.to_string())?;
        if !crate::preview_resource_frame::reserve_draw(frame, dynamic)? {
            self.deferred = true;
            return Ok(());
        }
        let Some(prepared) = gpu
            .effects
            .prepare_managed_with_budget(
                &inputs,
                EffectCamera {
                    scene: camera,
                    right: basis.right,
                    up: basis.up,
                },
                frame.resources,
            )
            .map_err(|e| e.to_string())?
        else {
            self.deferred = true;
            return Ok(());
        };
        if let Some(warning) = gpu
            .effects
            .resource_warnings()
            .iter()
            .find(|w| w.instance_id == 0)
        {
            return Err(format!("粒子渲染资源异常：{}", warning.message));
        }
        let target = match frame.images.get(image) {
            Some(t) if t.size() == (width, height) => t.clone(),
            _ => frame
                .images
                .create_target(image, width, height, wgpu::TextureFormat::Rgba8UnormSrgb)
                .map_err(|e| e.to_string())?,
        };

        prepared.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        gpu.scene.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        let scene_frame = render::three_d::StaticSceneFrame {
            target: &target,
            camera,
            clear,
        };
        let Some(fluid) = gpu.fluid.prepare(
            frame.context,
            &inputs,
            camera,
            &mut gpu.view,
            frame.resources,
            frame.pins,
            gpu.scene.consumer(),
        )?
        else {
            self.deferred = true;
            return Ok(());
        };
        let runtime_fire = if self.frozen {
            gpu.runtime_fire.configure_history(
                frame.context,
                gpu.scene.consumer(),
                render::fire_scene::FireViewOptions::interactive(),
                None,
                self.frame
                    .fire
                    .first()
                    .map_or(0, |draw| draw.request_generation),
            );
            gpu.runtime_fire.prepare(
                frame.context,
                &inputs,
                frame.encoder,
                camera,
                &mut gpu.view,
                self.fire.quality(),
            )?
        } else {
            gpu.fire_lighting.prepare(
                frame.context,
                frame.encoder,
                camera,
                &mut gpu.view,
                self.fire.lighting_fields(),
            )?;
            false
        };
        let mut overlay_error = None;
        let result = if prepared.has_volumes() || self.fire.is_active() || runtime_fire {
            let encode_effects = |encoder: &mut wgpu::CommandEncoder,
                                  hdr: &wgpu::TextureView,
                                  depth: &wgpu::TextureView| {
                // 依系统顺序叠加烟火，随后再画粒子、表面与选中轮廓。
                if runtime_fire
                    && let Err(error) = gpu.runtime_fire.encode(encoder, camera, hdr, depth)
                {
                    overlay_error = Some(error);
                    return;
                }
                if self.fire.is_active()
                    && let Err(error) = self.fire.encode(encoder, camera, hdr, depth)
                {
                    overlay_error = Some(error);
                    return;
                }
                if let Err(error) = gpu
                    .effects
                    .encode_with_depth(&prepared, encoder, hdr, depth)
                {
                    overlay_error = Some(error.to_string());
                }
            };
            if let (Some(editor), Some(environment)) = (editor.as_ref(), environment.as_ref()) {
                gpu.scene.encode_with_editor_and_linear_depth_overlay(
                    &mut gpu.view,
                    frame.encoder,
                    scene_frame,
                    environment,
                    editor,
                    encode_effects,
                )
            } else {
                gpu.scene.encode_with_linear_depth_overlay(
                    &mut gpu.view,
                    frame.encoder,
                    scene_frame,
                    environment.as_ref(),
                    encode_effects,
                )
            }
        } else if let (Some(editor), Some(environment)) = (editor.as_ref(), environment.as_ref()) {
            gpu.scene.encode_with_editor_and_linear_overlay(
                &mut gpu.view,
                frame.encoder,
                scene_frame,
                environment,
                editor,
                |pass| gpu.effects.encode(&prepared, pass),
            )
        } else {
            gpu.scene.encode_with_linear_overlay(
                &mut gpu.view,
                frame.encoder,
                scene_frame,
                environment.as_ref(),
                |pass| gpu.effects.encode(&prepared, pass),
            )
        }
        .map_err(|e| e.to_string())
        .and_then(|()| overlay_error.map_or(Ok(()), Err));
        self.drawn_gizmo = if result.is_ok() { gizmo } else { None };
        gpu.scene.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        gpu.view.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        if self.frozen {
            gpu.runtime_fire.pin_history(frame.pins)?;
            gpu.runtime_fire.mark_encoded(result.is_ok());
        }
        gpu.fluid.mark_encoded(result.is_ok());
        if result.is_ok() && !self.references.is_empty() {
            gpu.picture = picture.map(|key| {
                (
                    key,
                    render::ui::external_image::QueuedImage::record(&target, frame.pins),
                )
            });
            self.drawn_camera = Some((
                cell_3d::picking::PickCamera {
                    view_projection: camera.view_projection,
                    origin: camera.origin,
                },
                [size.x, size.y],
            ));
        }
        self.playback.encoded = result.is_ok() && (self.fire.is_active() || fluid);
        if !self.playback.encoded {
            self.playback = Default::default();
        }
        result
    }
}
#[cfg(test)]
#[path = "effect_preview_tests.rs"]
pub(crate) mod tests;
