//! One frozen Scene/Prefab instance's runtime state. No writer, author revision,
//! persistence or second Scene document is owned here.
use crate::scene::scene_effects::{SceneEffects, SceneEffectsFrame};
use cell_3d::{asset::AssetRef, document::*, projection::*, runtime::*};
use cell_resources::{
    scene::{IntoSceneRuntimeSource, SceneRuntimeSnapshot as SceneResourceSnapshot},
    scene_effects::SceneSnapshotView,
};
use std::{collections::BTreeMap, sync::Arc};
#[path = "runtime_camera_controller.rs"]
mod camera_controller;
pub use math::camera_navigation::NavigationIntent as CameraNavigationIntent;

/// Typed failure for the original Animator seek transaction. Callers classify
/// source/input/budget failures without interpreting a rendered error message.
#[derive(Debug)]
pub enum RuntimeAnimatorSeekError {
    Unavailable,
    Asset(cell_3d::asset::AssetError),
    SampleEpoch,
    Sampling(String),
}
impl std::fmt::Display for RuntimeAnimatorSeekError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable => f.write_str("Animator未绑定有效动画或不属于当前实例"),
            Self::Asset(error) => std::fmt::Display::fmt(error, f),
            Self::SampleEpoch => f.write_str("运行采样代际耗尽"),
            Self::Sampling(reason) => f.write_str(reason),
        }
    }
}
impl std::error::Error for RuntimeAnimatorSeekError {}

#[derive(Clone)]
pub struct RuntimeSceneState {
    source: Arc<SceneResourceSnapshot>,
    prepared_projection: Arc<PreparedRuntimeProjection>,
    overrides: RuntimeProjectionOverrides,
    local: BTreeMap<ProjectedEntityId, (SceneTransform, bool)>,
    animator_entities: BTreeMap<ProjectedComponentId, ProjectedEntityId>,
    animators: BTreeMap<ProjectedComponentId, AnimatorPlayback>,
    presentation_waiting: std::collections::BTreeSet<ProjectedComponentId>,
    clock: PlaybackGroup,
    effects: SceneEffects,
    projection: SceneProjection,
    sample_epoch: u64,
    diagnostics: Vec<String>,
    camera_controller: Option<camera_controller::CameraControllerRuntime>,
}
impl RuntimeSceneState {
    /// Authored autoplay, with no guessed clips outside the declared Animator inventory.
    pub fn new<S: IntoSceneRuntimeSource>(source: Arc<S>) -> Result<Self, String> {
        Self::new_with_options(source, BTreeMap::new(), false)
    }
    pub fn new_with_options<S: IntoSceneRuntimeSource>(
        source: Arc<S>,
        clips: BTreeMap<ProjectedComponentId, ResourceVersion>,
        preview_autoplay: bool,
    ) -> Result<Self, String> {
        let source = source
            .into_runtime_source()
            .map_err(|cause| cause.to_string())?;
        source.scene.validate().map_err(|e| e.to_string())?;
        for p in source.resources.prefabs.values() {
            p.document.validate().map_err(|e| e.to_string())?;
        }
        let mut local = BTreeMap::new();
        inventory(&source.scene, None, &mut local);
        for c in source.scene.components.values() {
            if let SceneComponentKind::PrefabInstance {
                prefab, instance, ..
            } = c.kind
            {
                let p = source
                    .resources
                    .prefabs
                    .get(&prefab)
                    .ok_or("Prefab定义缺失")?;
                inventory(&p.document.scene, Some(instance), &mut local);
            }
        }
        let mut animators = BTreeMap::new();
        let mut animator_entities = BTreeMap::new();
        let mut diagnostics = Vec::new();
        for (document, instance) in documents(&source) {
            for c in document.components.values() {
                let SceneComponentKind::Animator {
                    controller,
                    clips: declared,
                    autoplay,
                    speed,
                } = &c.kind
                else {
                    continue;
                };
                let id = component_id(c.id, instance);
                let entity = entity_id(c.entity, instance);
                let active = source
                    .projection
                    .entities
                    .iter()
                    .any(|e| e.id == entity && e.active);
                animator_entities.insert(id, entity);
                if controller.is_some() || !speed.is_finite() || *speed < 0. {
                    if active {
                        return Err("运行Animator Controller不支持或速度无效".into());
                    }
                    continue;
                }
                let validation = animator_validation_projection(
                    &source,
                    &RuntimeProjectionOverrides::default(),
                    entity,
                );
                let valid = |v: ResourceVersion| {
                    declared.contains(&v.asset)
                        && source
                            .resolve_animator_renderer_for_projection(
                                id,
                                AssetRef {
                                    asset: v.asset,
                                    revision: Some(v.revision),
                                },
                                match &validation {
                                    Ok(p) => p,
                                    Err(_) => return false,
                                },
                            )
                            .is_ok()
                };
                let selected = if let Some(&v) = clips.get(&id) {
                    if !active || !valid(v) {
                        return Err("指定动画与运行Animator/模型身份不匹配".into());
                    }
                    Some(v)
                } else {
                    declared
                        .iter()
                        .filter_map(|a| source.current_versions.get(a).copied())
                        .find(|&v| valid(v))
                };
                if let Some(v) = selected {
                    let duration = source
                        .animations
                        .get(&v)
                        .ok_or("动画资源缺失")?
                        .clip
                        .duration;
                    animators.insert(
                        id,
                        AnimatorPlayback::new(
                            v,
                            duration,
                            *speed,
                            true,
                            preview_autoplay || *autoplay,
                        )
                        .map_err(|e| e.to_string())?,
                    );
                } else if declared.is_empty() {
                    diagnostics.push("Animator未指定动画片段".into());
                } else if active {
                    return Err("Animator没有有效且唯一匹配模型的动画片段".into());
                }
            }
        }
        if clips.keys().any(|id| !animator_entities.contains_key(id)) {
            return Err("指定的运行Animator不属于当前实例".into());
        }
        if animator_entities.is_empty() && !source.animations.is_empty() {
            diagnostics.push("存在动画资源，但没有可验证的Animator关联；未猜测目标".into());
        }
        let mut clock = PlaybackGroup::new(1.).map_err(|e| e.to_string())?;
        clock.playing = true;
        let projection = source.projection.clone();
        let prepared_projection = Arc::new(
            PreparedRuntimeProjection::new(
                source.scene.clone(),
                source.resources.clone(),
                ProjectionLimits::default(),
                &|| false,
            )
            .map_err(|error| error.to_string())?,
        );
        let mut result = Self {
            source,
            prepared_projection,
            local,
            animator_entities,
            animators,
            presentation_waiting: Default::default(),
            clock,
            overrides: Default::default(),
            effects: Default::default(),
            projection,
            sample_epoch: 0,
            diagnostics,
            camera_controller: None,
        };
        result.resample()?;
        if let Some(main) = result.source.scene.main_camera {
            result.install_camera_controller(ProjectedComponentId::Author(main))?;
        }
        Ok(result)
    }
    pub fn source(&self) -> &Arc<SceneResourceSnapshot> {
        &self.source
    }
    pub fn projection(&self) -> &SceneProjection {
        &self.projection
    }
    pub fn sample(&self) -> TimeSample {
        self.clock.sample()
    }
    pub fn sample_epoch(&self) -> u64 {
        self.sample_epoch
    }
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }
    pub fn effect_inputs(&self) -> Vec<render::effects::EffectRenderInput<'_>> {
        self.effects.inputs()
    }
    pub fn freeze_effect_frame(&self) -> SceneEffectsFrame {
        self.effects.freeze_frame()
    }
    pub fn is_playing(&self) -> bool {
        self.clock.playing
    }
    pub fn pause(&mut self) {
        self.cancel_camera_input();
        self.clock.playing = false;
    }
    pub fn resume(&mut self) {
        self.clock.playing = true;
    }
    pub fn animator(&self, id: ProjectedComponentId) -> Option<&AnimatorPlayback> {
        self.animators.get(&id)
    }
    /// Local TRS, never a decomposed world matrix or mutable author component.
    pub fn get_transform(&self, id: ProjectedEntityId) -> Result<SceneTransform, String> {
        let base = self.local.get(&id).ok_or("运行实体不存在")?;
        Ok(self
            .overrides
            .transforms
            .get(&id)
            .copied()
            .unwrap_or(base.0))
    }
    /// The entity's local active flag; its parent's disabled subtree still suppresses output.
    pub fn get_active(&self, id: ProjectedEntityId) -> Result<bool, String> {
        let base = self.local.get(&id).ok_or("运行实体不存在")?;
        Ok(self.overrides.active.get(&id).copied().unwrap_or(base.1))
    }
    pub fn set_transform(
        &mut self,
        id: ProjectedEntityId,
        value: SceneTransform,
    ) -> Result<bool, String> {
        value.validate().map_err(|e| e.to_string())?;
        if self.camera_owns_transform(id) {
            return Err("相机Transform由启用的控制器持有".into());
        }
        if self.get_transform(id)? == value {
            return Ok(false);
        }
        self.transaction(|candidate| {
            candidate.overrides.transforms.insert(id, value);
            Ok(true)
        })
    }
    pub fn set_active(&mut self, id: ProjectedEntityId, value: bool) -> Result<bool, String> {
        if self.get_active(id)? == value {
            return Ok(false);
        }
        self.transaction(|candidate| {
            candidate.overrides.active.insert(id, value);
            Ok(true)
        })
    }
    pub fn animator_play(
        &mut self,
        id: ProjectedComponentId,
        clip: ResourceVersion,
        start: f64,
    ) -> Result<bool, String> {
        let entity = *self
            .animator_entities
            .get(&id)
            .ok_or("Animator不属于运行实例")?;
        let projection = animator_validation_projection(&self.source, &self.overrides, entity)?;
        self.source
            .resolve_animator_renderer_for_projection(
                id,
                AssetRef {
                    asset: clip.asset,
                    revision: Some(clip.revision),
                },
                &projection,
            )
            .map_err(|e| e.to_string())?;
        let duration = self
            .source
            .animations
            .get(&clip)
            .ok_or("动画不属于冻结资源")?
            .clip
            .duration;
        self.edit_animator(id, |a| a.play(clip, duration, start))
    }
    pub fn animator_pause(&mut self, id: ProjectedComponentId) -> Result<bool, String> {
        self.edit_animator(id, |a| {
            a.pause();
            Ok(())
        })
    }
    pub fn animator_resume(&mut self, id: ProjectedComponentId) -> Result<bool, String> {
        self.edit_animator(id, |a| {
            a.resume();
            Ok(())
        })
    }
    pub fn animator_stop(&mut self, id: ProjectedComponentId) -> Result<bool, String> {
        self.edit_animator(id, AnimatorPlayback::stop)
    }
    pub fn animator_seek(&mut self, id: ProjectedComponentId, value: f64) -> Result<bool, String> {
        self.animator_seek_checked(id, value)
            .map_err(|error| error.to_string())
    }
    /// Same AnimatorPlayback::seek and atomic sampling as the ordinary Host
    /// operation, retaining the typed cause until the application boundary.
    pub fn animator_seek_checked(
        &mut self,
        id: ProjectedComponentId,
        value: f64,
    ) -> Result<bool, RuntimeAnimatorSeekError> {
        self.transaction_with_error(
            |candidate| {
                let animator = candidate
                    .animators
                    .get_mut(&id)
                    .ok_or(RuntimeAnimatorSeekError::Unavailable)?;
                let old = animator.clone();
                animator
                    .seek(value)
                    .map_err(RuntimeAnimatorSeekError::Asset)?;
                Ok(*animator != old)
            },
            RuntimeAnimatorSeekError::Sampling,
            || RuntimeAnimatorSeekError::SampleEpoch,
        )
    }
    pub fn animator_set_speed(
        &mut self,
        id: ProjectedComponentId,
        value: f64,
    ) -> Result<bool, String> {
        self.edit_animator(id, |a| a.set_speed(value))
    }
    pub fn animator_set_loop(
        &mut self,
        id: ProjectedComponentId,
        value: bool,
    ) -> Result<bool, String> {
        self.edit_animator(id, |a| {
            a.set_loop(value);
            Ok(())
        })
    }
    fn edit_animator(
        &mut self,
        id: ProjectedComponentId,
        op: impl FnOnce(&mut AnimatorPlayback) -> cell_3d::asset::AssetResult<()>,
    ) -> Result<bool, String> {
        self.transaction(|candidate| {
            let a = candidate
                .animators
                .get_mut(&id)
                .ok_or("Animator未绑定有效动画或不属于当前实例")?;
            let old = a.clone();
            op(a).map_err(|e| e.to_string())?;
            Ok(*a != old)
        })
    }
    /// Permanently retire one authored static instance from this runtime owner.
    /// The frozen source and author local_to_entity map are never changed.
    pub fn retire_prefab(&mut self, instance: PrefabInstanceId) -> Result<bool, String> {
        if self.overrides.retired_prefabs.contains(&instance) {
            return Ok(false);
        }
        if !self.source.scene.components.values().any(
            |c| matches!(c.kind,SceneComponentKind::PrefabInstance {instance:i,..} if i==instance),
        ) {
            return Err("运行Prefab实例不属于场景".into());
        }
        self.transaction(|candidate| {
            candidate.overrides.retired_prefabs.insert(instance);
            let entity=|id:&ProjectedEntityId| !matches!(id,ProjectedEntityId::Prefab {instance:i,..} if *i==instance);
            let component=|id:&ProjectedComponentId| !matches!(id,ProjectedComponentId::Prefab {instance:i,..} if *i==instance);
            candidate.local.retain(|id,_|entity(id));
            candidate.overrides.transforms.retain(|id,_|entity(id));
            candidate.overrides.active.retain(|id,_|entity(id));
            candidate.animators.retain(|id,_|component(id));
            candidate.animator_entities.retain(|id,_|component(id));
            Ok(true)
        })
    }
    /// GUI-only first-presentation gate for explicitly Animator-bound effects.
    /// Unrelated clocks and animations continue; headless hosts never enable it.
    pub fn defer_effect_animators_until_presented(&mut self) -> Result<(), String> {
        self.presentation_waiting = self
            .source
            .effect_instances()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|instance| instance.binding.enabled)
            .filter_map(|instance| instance.animator)
            .collect();
        Ok(())
    }
    pub fn waiting_presentation_animators(&self) -> usize {
        self.presentation_waiting.len()
    }
    pub fn effects_presented(&mut self) {
        self.presentation_waiting.clear();
    }
    #[cfg(feature = "hosts")]
    pub(crate) fn set_effect_controls(
        &mut self,
        updates: crate::runtime_effect_host::SceneControlBatch,
    ) -> Result<bool, String> {
        self.transaction(|candidate| {
            let mut changed = false;
            for (component, control) in updates {
                if let Some(mut control) = control {
                    control.scene_tick = candidate.sample().ticks();
                    if candidate.effects.controls.get(&component) != Some(&control) {
                        candidate.effects.controls.insert(component, control);
                        changed = true;
                    }
                } else {
                    changed |= candidate.effects.controls.remove(&component).is_some();
                }
            }
            Ok(changed)
        })
    }

    pub fn advance(&mut self, elapsed: f64) -> Result<bool, String> {
        if !elapsed.is_finite() || elapsed < 0. {
            return Err("运行时间必须为非负有限数".into());
        }
        if !self.clock.playing || elapsed == 0. {
            return Ok(false);
        }
        self.transaction(|candidate| {
            candidate
                .clock
                .advance(elapsed)
                .map_err(|e| e.to_string())?;
            for (&id, a) in &mut candidate.animators {
                if candidate.presentation_waiting.contains(&id) {
                    continue;
                }
                if candidate
                    .projection
                    .entities
                    .iter()
                    .any(|e| e.id == candidate.animator_entities[&id] && e.active)
                {
                    a.advance(elapsed).map_err(|e| e.to_string())?;
                }
            }
            if candidate.camera_controller.is_some() {
                candidate.resample()?;
                candidate.update_camera_controller(elapsed, None)?;
            }
            Ok(true)
        })
    }
    fn transaction(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<bool, String>,
    ) -> Result<bool, String> {
        self.transaction_with_error(operation, |error| error, || "运行采样代际耗尽".into())
    }
    fn transaction_with_error<E>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<bool, E>,
        sampling_error: impl FnOnce(String) -> E,
        epoch_error: impl FnOnce() -> E,
    ) -> Result<bool, E> {
        let mut candidate = self.clone();
        if !operation(&mut candidate)? {
            return Ok(false);
        }
        candidate.resample().map_err(sampling_error)?;
        candidate.sample_epoch = self.sample_epoch.checked_add(1).ok_or_else(epoch_error)?;
        *self = candidate;
        Ok(true)
    }
    fn resample(&mut self) -> Result<(), String> {
        // Unsupported or unresolved components cannot be enabled by an override.
        let active = self
            .prepared_projection
            .project(&self.overrides, &|| false)
            .map_err(|e| e.to_string())?;
        for (doc, instance) in documents(&self.source) {
            for c in doc.components.values() {
                let entity = entity_id(c.entity, instance);
                if !active.entities.iter().any(|e| e.id == entity && e.active) {
                    continue;
                }
                match &c.kind {
                    SceneComponentKind::Custom { type_name, .. } => {
                        return Err(format!("运行尚不支持组件{type_name}"));
                    }
                    SceneComponentKind::Animator {
                        controller,
                        clips,
                        speed,
                        ..
                    } if controller.is_some()
                        || !speed.is_finite()
                        || *speed < 0.
                        || (!clips.is_empty()
                            && !self.animators.contains_key(&component_id(c.id, instance))) =>
                    {
                        return Err("运行Animator未绑定有效动画/模型或Controller不支持".into());
                    }
                    _ => {}
                }
            }
        }
        let samples = self
            .animators
            .iter()
            .map(|(&id, a)| (id, a.sample()))
            .collect();
        self.projection = self.effects.sample_runtime_from_projection(
            &self.source,
            active,
            self.clock.sample(),
            &self.overrides,
            &samples,
        )?;
        self.apply_camera_optics();
        self.validate_camera_driver_projection()?;
        Ok(())
    }
    /// Payload-only refresh. It cannot reseed a phase or replace a frozen source.
    pub fn update_resources<S: IntoSceneRuntimeSource>(
        &mut self,
        source: Arc<S>,
    ) -> Result<bool, String> {
        let source = source
            .into_runtime_source()
            .map_err(|cause| cause.to_string())?;
        if !same_frozen_scene_source(&self.source, &source) {
            return Err("运行资源不属于冻结的场景或依赖版本".into());
        }
        if source.residency_generation <= self.source.residency_generation {
            return Ok(false);
        }
        if !source.demand.covers(self.source.demand)
            || self
                .source
                .blocks
                .keys()
                .any(|id| !source.blocks.contains_key(id))
            || self.source.readiness.iter().any(|(v, state)| {
                matches!(state, cell_resources::scene::SceneResourceReadiness::Ready)
                    && !source.resource_is_ready(*v)
            })
            || (self.source.readiness.is_empty()
                && source
                    .readiness
                    .values()
                    .any(|s| !matches!(s, cell_resources::scene::SceneResourceReadiness::Ready)))
        {
            return Err("运行资源批次不能撤回已就绪资源".into());
        }
        let mut next = self.clone();
        next.effects.refresh_resources(&source)?;
        next.prepared_projection = Arc::new(
            PreparedRuntimeProjection::new(
                source.scene.clone(),
                source.resources.clone(),
                ProjectionLimits::default(),
                &|| false,
            )
            .map_err(|error| error.to_string())?,
        );
        next.source = source;
        next.sample_epoch = self.sample_epoch.checked_add(1).ok_or("运行采样代际耗尽")?;
        *self = next;
        Ok(true)
    }
}

fn entity_id(id: SceneEntityId, instance: Option<PrefabInstanceId>) -> ProjectedEntityId {
    instance.map_or(ProjectedEntityId::Author(id), |instance| {
        ProjectedEntityId::Prefab {
            instance,
            entity: id,
        }
    })
}
fn component_id(id: SceneComponentId, instance: Option<PrefabInstanceId>) -> ProjectedComponentId {
    instance.map_or(ProjectedComponentId::Author(id), |instance| {
        ProjectedComponentId::Prefab {
            instance,
            component: id,
        }
    })
}
fn inventory(
    doc: &SceneDocument,
    instance: Option<PrefabInstanceId>,
    out: &mut BTreeMap<ProjectedEntityId, (SceneTransform, bool)>,
) {
    for (&id, e) in &doc.entities {
        out.insert(
            entity_id(id, instance),
            (*doc.transform(id).expect("validated source"), e.active),
        );
    }
}
fn documents(source: &SceneResourceSnapshot) -> Vec<(&SceneDocument, Option<PrefabInstanceId>)> {
    let mut docs = vec![(&source.scene, None)];
    for c in source.scene.components.values() {
        if let SceneComponentKind::PrefabInstance {
            prefab, instance, ..
        } = c.kind
            && let Some(p) = source.resources.prefabs.get(&prefab)
        {
            docs.push((&p.document.scene, Some(instance)));
        }
    }
    docs
}
/// Compare frozen author/dependency identities; residency is deliberately excluded.
pub fn same_frozen_scene_source(a: &impl SceneSnapshotView, b: &impl SceneSnapshotView) -> bool {
    let same_identity = a.scene_source_identity() == b.scene_source_identity();
    let (a, b) = (a.scene_snapshot(), b.scene_snapshot());
    same_identity
        && a.project == b.project
        && a.scene_asset == b.scene_asset
        && a.scene == b.scene
        && a.current_versions == b.current_versions
        && a.resources
            .models
            .iter()
            .map(|(id, v)| (id, v.version))
            .eq(b.resources.models.iter().map(|(id, v)| (id, v.version)))
        && a.resources
            .prefabs
            .iter()
            .map(|(id, v)| (id, v.version))
            .eq(b.resources.prefabs.iter().map(|(id, v)| (id, v.version)))
        && a.effects.keys().eq(b.effects.keys())
        && a.effect_models.keys().eq(b.effect_models.keys())
        && a.animations.keys().eq(b.animations.keys())
        && a.materials.keys().eq(b.materials.keys())
        && a.textures.keys().eq(b.textures.keys())
        && a.gaussians.keys().eq(b.gaussians.keys())
}

/// Reveal only the target Animator's hierarchy for strict renderer validation.
/// Unrelated hidden renderers and their budgets cannot prevent a valid Run.
fn animator_validation_projection(
    source: &SceneResourceSnapshot,
    current: &RuntimeProjectionOverrides,
    root: ProjectedEntityId,
) -> Result<SceneProjection, String> {
    let parents: BTreeMap<_, _> = source
        .projection
        .entities
        .iter()
        .filter(|e| !matches!(e.id,ProjectedEntityId::Prefab {instance,..} if current.retired_prefabs.contains(&instance)))
        .map(|e| (e.id, e.parent))
        .collect();
    if !parents.contains_key(&root) {
        return Err("Animator运行实体不存在".into());
    }
    let mut enabled = std::collections::BTreeSet::from([root]);
    let mut cursor = root;
    for _ in 0..=parents.len() {
        match parents.get(&cursor) {
            Some(Some(parent)) => {
                enabled.insert(*parent);
                cursor = *parent
            }
            _ => break,
        }
    }
    let mut descendants = std::collections::BTreeSet::from([root]);
    loop {
        let len = descendants.len();
        for (&id, parent) in &parents {
            if parent.is_some_and(|p| descendants.contains(&p)) {
                descendants.insert(id);
            }
        }
        if descendants.len() == len {
            break;
        }
    }
    enabled.extend(descendants);
    let mut overrides = current.clone();
    overrides.active = parents
        .keys()
        .map(|&id| (id, enabled.contains(&id)))
        .collect();
    project_runtime_scene(
        &source.scene,
        &source.resources,
        &overrides,
        ProjectionLimits::default(),
        &|| false,
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod effect_fit_tests {
    use super::*;

    #[test]
    fn payload_refresh_rebuilds_exact_model_preparation_without_mutating_previous_source() {
        let (source, _) = crate::scene::test_support::parameter_source();
        let mut source = source.as_ref().clone();
        let version = crate::scene::test_support::version();
        let (model, _) = crate::scene::test_support::tiny_model();
        source.resources.models.insert(
            version.asset,
            Arc::new(Versioned {
                version,
                document: model,
            }),
        );
        let mut ids = cell_id::SequenceIdGenerator::new(945_789);
        let entity = source.scene.create_entity(&mut ids, None, "Model").unwrap();
        source
            .scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model: version.asset,
                    material_bindings: Vec::new(),
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
        source.projection = project_static_scene(
            &source.scene,
            &source.resources,
            Default::default(),
            &|| false,
        )
        .unwrap();
        let source = Arc::new(source);
        let mut runtime = RuntimeSceneState::new(source.clone()).unwrap();
        let old_projection = runtime.projection.clone();
        let old_preparation = runtime.prepared_projection.clone();
        let mut refreshed = source.as_ref().clone();
        refreshed.residency_generation += 1;
        Arc::make_mut(refreshed.resources.models.get_mut(&version.asset).unwrap())
            .document
            .nodes[0]
            .transform
            .translation[0] += 7.;
        let expected = project_static_scene(
            &refreshed.scene,
            &refreshed.resources,
            Default::default(),
            &|| false,
        )
        .unwrap();
        assert_ne!(expected, old_projection);
        runtime.update_resources(Arc::new(refreshed)).unwrap();
        assert!(!Arc::ptr_eq(&runtime.prepared_projection, &old_preparation));
        runtime.advance(0.125).unwrap();
        assert_eq!(runtime.projection, expected);
        assert_eq!(
            old_preparation
                .project(&Default::default(), &|| false)
                .unwrap(),
            old_projection
        );
        assert_eq!(
            project_static_scene(
                &source.scene,
                &source.resources,
                Default::default(),
                &|| false
            )
            .unwrap(),
            old_projection
        );
    }

    #[test]
    fn failed_resource_refresh_retains_source_preparation_projection_and_time() {
        let (source, _) = crate::scene::test_support::parameter_source();
        let mut runtime = RuntimeSceneState::new(source.clone()).unwrap();
        runtime.sample_epoch = u64::MAX;
        let proof = runtime.prepared_projection.clone();
        let projection = runtime.projection.clone();
        let sample = runtime.sample();
        let mut refreshed = source.as_ref().clone();
        refreshed.residency_generation += 1;
        assert!(runtime.update_resources(Arc::new(refreshed)).is_err());
        assert!(Arc::ptr_eq(&runtime.source, &source));
        assert!(Arc::ptr_eq(&runtime.prepared_projection, &proof));
        assert_eq!(runtime.projection, projection);
        assert_eq!(runtime.sample(), sample);
    }

    #[test]
    fn navigation_preserves_animator_phase_and_unrelated_model_effect_frame() {
        let mut fixture = crate::scene::test_support::fixture(true, true);
        let mut ids = cell_id::SequenceIdGenerator::new(945_790);
        let entity = fixture
            .snapshot
            .scene
            .create_entity(&mut ids, None, "Camera")
            .unwrap();
        fixture
            .snapshot
            .scene
            .set_transform(
                entity,
                SceneTransform {
                    translation: [0., 2., 5.],
                    ..Default::default()
                },
            )
            .unwrap();
        let camera = fixture
            .snapshot
            .scene
            .add_component(
                &mut ids,
                entity,
                SceneCamera::perspective_default().into_component(),
            )
            .unwrap();
        fixture
            .snapshot
            .scene
            .add_component(
                &mut ids,
                entity,
                cell_3d::camera_controller::CameraControllerKind::Orbit
                    .default_config()
                    .into_component(),
            )
            .unwrap();
        fixture
            .snapshot
            .scene
            .set_main_camera(Some(camera))
            .unwrap();
        fixture.snapshot.projection = project_static_scene(
            &fixture.snapshot.scene,
            &fixture.snapshot.resources,
            Default::default(),
            &|| false,
        )
        .unwrap();
        let source = Arc::new(fixture.snapshot);
        let author = serde_json::to_vec(&source.scene).unwrap();
        let mut runtime = RuntimeSceneState::new(source.clone()).unwrap();
        runtime.advance(0.125).unwrap();
        let animator = ProjectedComponentId::Author(fixture.animator.unwrap());
        let phase = runtime.animator(animator).unwrap().sample();
        let frames = runtime
            .effect_inputs()
            .into_iter()
            .map(|input| input.frame.clone())
            .collect::<Vec<_>>();
        let projection = runtime.projection.clone();
        runtime
            .camera_intent(
                ProjectedComponentId::Author(camera),
                CameraNavigationIntent::Orbit { delta: [12., 3.] },
            )
            .unwrap();
        assert_ne!(
            runtime.projection.cameras[0].world,
            projection.cameras[0].world
        );
        assert_eq!(runtime.projection.draws, projection.draws);
        assert_eq!(runtime.animator(animator).unwrap().sample(), phase);
        assert_eq!(
            runtime
                .effect_inputs()
                .into_iter()
                .map(|input| input.frame.clone())
                .collect::<Vec<_>>(),
            frames
        );
        assert_eq!(serde_json::to_vec(&source.scene).unwrap(), author);
    }

    #[test]
    fn presentation_wait_holds_only_effect_animator_without_catchup_or_cross_instance_state() {
        let fixture = crate::scene::test_support::fixture(true, true);
        let source = Arc::new(fixture.snapshot);
        let mut a = RuntimeSceneState::new(source.clone()).unwrap();
        let mut b = RuntimeSceneState::new(source).unwrap();
        let id = *a.animators.keys().next().unwrap();
        let before = a.animator(id).unwrap().sample();
        a.defer_effect_animators_until_presented().unwrap();
        assert!(a.presentation_waiting.contains(&id));
        a.advance(0.5).unwrap();
        b.advance(0.5).unwrap();
        assert_eq!(a.animator(id).unwrap().sample(), before);
        assert_ne!(b.animator(id).unwrap().sample(), before);
        assert_eq!(
            a.sample(),
            b.sample(),
            "unrelated Scene clock keeps advancing"
        );
        a.effects_presented();
        a.advance(0.125).unwrap();
        assert_eq!(a.animator(id).unwrap().sample().seconds, 0.125);
        assert_eq!(b.animator(id).unwrap().sample().seconds, 0.5);
        a.pause();
        let stopped = a.animator(id).unwrap().sample();
        a.advance(1.).unwrap();
        assert_eq!(a.animator(id).unwrap().sample(), stopped);
    }
    #[test]
    fn runtime_samples_current_effect_frame_without_editor_whole_cycle_fit() {
        let fixture = crate::scene::test_support::fixture(true, true);
        let source = Arc::new(fixture.snapshot);
        let mut runtime = RuntimeSceneState::new(source.clone()).unwrap();
        runtime.advance(0.25).unwrap();
        assert!(runtime.effects.bounds.is_none());
        let frames: Vec<_> = runtime
            .effect_inputs()
            .into_iter()
            .map(|input| input.frame)
            .collect();
        assert!(!frames.is_empty());
        let samples = runtime
            .animators
            .iter()
            .map(|(&id, animator)| (id, animator.sample()))
            .collect();
        let mut fitted = SceneEffects::default();
        let projection = fitted
            .sample_runtime(
                &source,
                runtime.clock.sample(),
                &runtime.overrides,
                &samples,
                true,
            )
            .unwrap();
        assert!(
            fitted.bounds.is_some(),
            "explicit viewport fit still computes bounds"
        );
        let fitted_frames: Vec<_> = fitted
            .inputs()
            .into_iter()
            .map(|input| input.frame)
            .collect();
        assert_eq!(
            fitted_frames, frames,
            "fitting does not change the current FX frame"
        );
        assert_eq!(projection, runtime.projection);
    }
}

#[cfg(test)]
#[path = "runtime_overrides/library_animator_tests.rs"]
mod library_animator_tests;
