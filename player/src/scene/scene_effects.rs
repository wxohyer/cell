//! Scene frame assembly: mechanical poses, attachment transforms and FX share one sample.
use cell_3d::{asset::*, document::*, effects::*, projection::*, runtime::TimeSample};
use cell_resources::{
    scene::SceneSourceIdentity,
    scene_effects::{SceneEffectInstance, SceneEffectView, SceneSnapshotView},
};
use render::effects::{EffectRenderInput, EffectRenderResources};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

mod fire_colliders;
pub use fire_colliders::freeze_fire_colliders;

/// Runtime-only choices. These never alter Animator author components.
#[derive(Default)]
pub struct ExecutionAnimationSampling {
    pub clips: BTreeMap<ProjectedComponentId, ResourceVersion>,
    pub held: BTreeSet<ProjectedComponentId>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct SceneEffectControl {
    pub(crate) version: ResourceVersion,
    pub(crate) controls: EffectControls,
    pub(crate) origin: TimeSample,
    pub(crate) scene_tick: f64,
    pub(crate) paused: bool,
}

#[derive(Clone, Default)]
pub struct SceneEffects {
    cache_owner: Option<std::sync::Arc<cell_resources::resource_cache::ResourceCache>>,
    pub warning: Option<String>,
    pub warning_changed: bool,
    pub bounds: Option<WorldBounds>,
    key: Option<(db::ProjectId, db::AssetId, Option<SceneSourceIdentity>)>,
    instances: Vec<SceneEffectInstance>,
    pub(super) controls: BTreeMap<ProjectedComponentId, SceneEffectControl>,
    programs: BTreeMap<ResourceVersion, EffectProgram>,
    resources: Arc<BTreeMap<ResourceVersion, EffectRenderResources>>,
    residency: Option<(u64, cell_3d::display::ResourceDemand)>,
    frames: Arc<Vec<(u64, ResourceVersion, EffectFrame)>>,
}
struct SceneSample<'a> {
    projection: Option<SceneProjection>,
    selected: Option<ResourceVersion>,
    time: TimeSample,
    looping: bool,
    fit: bool,
    draft: Option<(SceneEntityId, SceneTransform)>,
    execution: Option<&'a ExecutionAnimationSampling>,
    runtime: Option<(
        &'a RuntimeProjectionOverrides,
        &'a BTreeMap<ProjectedComponentId, cell_3d::runtime::AnimatorTime>,
    )>,
}
struct AnimatorSample {
    clip: ResourceVersion,
    seconds: f64,
    cycles: i64,
    renderer: ProjectedComponentId,
}
impl SceneEffects {
    fn sync(
        &mut self,
        snapshot: &impl SceneSnapshotView,
        projection: Option<&SceneProjection>,
        retired: &BTreeSet<PrefabInstanceId>,
    ) -> Result<(), String> {
        let key = (
            snapshot.scene_snapshot().project,
            snapshot.scene_snapshot().scene_asset,
            snapshot.scene_source_identity(),
        );
        let instances = if let Some(projection) = projection {
            SceneEffectView::new(snapshot)
                .effect_instances_for_runtime_projection(projection, retired)
        } else {
            SceneEffectView::new(snapshot).effect_instances()
        }
        .map_err(|e| e.to_string())?;
        if self.key != Some(key) {
            self.controls.clear();
        }
        self.controls.retain(|component, control| {
            !matches!(component, ProjectedComponentId::Prefab { instance, .. } if retired.contains(instance))
                && snapshot.scene_snapshot().effects.contains_key(&control.version)
        });
        if self.key == Some(key)
            && self
                .instances
                .iter()
                .map(|i| (i.component, i.effect))
                .eq(instances.iter().map(|i| (i.component, i.effect)))
        {
            return self.refresh_resources(snapshot);
        }
        let mut programs = BTreeMap::new();
        for instance in &instances {
            if programs.contains_key(&instance.effect) {
                continue;
            }
            let asset = snapshot
                .scene_snapshot()
                .effects
                .get(&instance.effect)
                .ok_or("Scene特效资源缺失")?;
            let program = asset.compile().map_err(|e| e.to_string())?;
            programs.insert(instance.effect, program);
        }
        let resources = ready_effect_resources(snapshot, &instances, None)?;
        self.cache_owner = snapshot.scene_snapshot().prepared.cache.clone();
        self.instances = instances;
        self.programs = programs;
        self.resources = Arc::new(resources);
        self.residency = Some((
            snapshot.scene_snapshot().residency_generation,
            snapshot.scene_snapshot().demand,
        ));
        self.frames = Default::default();
        self.key = Some(key);
        Ok(())
    }
    /// Refresh residency for already evaluated FX frames without resampling time or poses.
    pub fn refresh_resources(&mut self, snapshot: &impl SceneSnapshotView) -> Result<(), String> {
        let generation = (
            snapshot.scene_snapshot().residency_generation,
            snapshot.scene_snapshot().demand,
        );
        if self.residency == Some(generation) {
            return Ok(());
        }
        let resources = ready_effect_resources(snapshot, &self.instances, Some(&self.resources))?;
        self.resources = Arc::new(resources);
        self.cache_owner = snapshot.scene_snapshot().prepared.cache.clone();
        self.residency = Some(generation);
        Ok(())
    }
    pub fn sample(
        &mut self,
        snapshot: &impl SceneSnapshotView,
        selected: Option<ResourceVersion>,
        time: TimeSample,
        looping: bool,
        fit: bool,
        draft: Option<(SceneEntityId, SceneTransform)>,
    ) -> Result<SceneProjection, String> {
        self.sample_inner(
            snapshot,
            SceneSample {
                projection: None,
                selected,
                time,
                looping,
                fit,
                draft,
                execution: None,
                runtime: None,
            },
        )
    }
    pub fn sample_execution(
        &mut self,
        snapshot: &impl SceneSnapshotView,
        time: TimeSample,
        fit: bool,
        animation: &ExecutionAnimationSampling,
    ) -> Result<SceneProjection, String> {
        self.sample_inner(
            snapshot,
            SceneSample {
                projection: None,
                selected: None,
                time,
                looping: true,
                fit,
                draft: None,
                execution: Some(animation),
                runtime: None,
            },
        )
    }
    /// Atomic runtime sampling. Local entity overrides are applied before poses
    /// and FX attachment evaluation; each Animator uses its own captured phase.
    pub fn sample_runtime(
        &mut self,
        snapshot: &impl SceneSnapshotView,
        time: TimeSample,
        overrides: &RuntimeProjectionOverrides,
        animators: &BTreeMap<ProjectedComponentId, cell_3d::runtime::AnimatorTime>,
        fit: bool,
    ) -> Result<SceneProjection, String> {
        let mut candidate = self.clone();
        let projection = candidate.sample_inner(
            snapshot,
            SceneSample {
                projection: None,
                selected: None,
                time,
                looping: true,
                fit,
                draft: None,
                execution: None,
                runtime: Some((overrides, animators)),
            },
        )?;
        *self = candidate;
        Ok(projection)
    }
    /// Finish the caller's already checked runtime projection at the same sample.
    /// The projection is moved, so activation validation and FX assembly share
    /// exactly one expansion rather than independently traversing the source.
    pub(crate) fn sample_runtime_from_projection(
        &mut self,
        snapshot: &impl SceneSnapshotView,
        projection: SceneProjection,
        time: TimeSample,
        overrides: &RuntimeProjectionOverrides,
        animators: &BTreeMap<ProjectedComponentId, cell_3d::runtime::AnimatorTime>,
    ) -> Result<SceneProjection, String> {
        let mut candidate = self.clone();
        let projection = candidate.sample_inner(
            snapshot,
            SceneSample {
                projection: Some(projection),
                selected: None,
                time,
                looping: true,
                fit: false,
                draft: None,
                execution: None,
                runtime: Some((overrides, animators)),
            },
        )?;
        *self = candidate;
        Ok(projection)
    }
    fn sample_inner(
        &mut self,
        snapshot: &impl SceneSnapshotView,
        sample: SceneSample<'_>,
    ) -> Result<SceneProjection, String> {
        let SceneSample {
            projection,
            selected,
            time,
            looping,
            fit,
            draft,
            execution,
            runtime,
        } = sample;
        let mut projection = if let Some(projection) = projection {
            projection
        } else if let Some((overrides, _)) = runtime {
            project_runtime_scene(
                &snapshot.scene_snapshot().scene,
                &snapshot.scene_snapshot().resources,
                overrides,
                ProjectionLimits::default(),
                &|| false,
            )
            .map_err(|error| error.to_string())?
        } else {
            snapshot.scene_snapshot().projection.clone()
        };
        self.sync(
            snapshot,
            runtime.map(|_| &projection),
            &runtime
                .map(|(o, _)| o.retired_prefabs.clone())
                .unwrap_or_default(),
        )?;
        apply_draft(
            &mut projection,
            &snapshot.scene_snapshot().scene,
            &snapshot.scene_snapshot().resources,
            draft,
        )?;
        let mut animators = BTreeMap::new();
        let mut configs = Vec::new();
        append_animators(
            &snapshot.scene_snapshot().scene,
            None,
            &projection,
            &mut configs,
        );
        for c in snapshot.scene_snapshot().scene.components.values() {
            if let SceneComponentKind::PrefabInstance {
                prefab, instance, ..
            } = &c.kind
                && let Some(p) = snapshot.scene_snapshot().resources.prefabs.get(prefab)
            {
                append_animators(
                    &p.document.scene,
                    Some(*instance),
                    &projection,
                    &mut configs,
                );
            }
        }
        let mut rendered = BTreeMap::new();
        for (id, clips, speed) in configs {
            let captured = runtime.and_then(|(_, states)| states.get(&id));
            let selected = captured
                .map(|state| state.clip)
                .or_else(|| execution.and_then(|a| a.clips.get(&id).copied()))
                .or(selected);
            let speed = if execution.is_some_and(|a| a.held.contains(&id)) {
                0.
            } else {
                speed
            };
            let chosen = selected.filter(|v| clips.contains(&v.asset)).or_else(|| {
                clips.iter().find_map(|asset| {
                    snapshot
                        .scene_snapshot()
                        .current_versions
                        .get(asset)
                        .copied()
                        .filter(|v| snapshot.scene_snapshot().animations.contains_key(v))
                })
            });
            let Some(clip) = chosen else {
                continue;
            };
            let asset = snapshot
                .scene_snapshot()
                .animations
                .get(&clip)
                .ok_or("Animator动画不在快照中")?;
            let d = asset.clip.duration;
            if !d.is_finite() || d <= 0. {
                continue;
            }
            let target = SceneEffectView::new(snapshot)
                .resolve_animator_renderer_for_projection(
                    id,
                    AssetRef {
                        asset: clip.asset,
                        revision: Some(clip.revision),
                    },
                    &projection,
                )
                .map_err(|e| e.to_string())?;
            if rendered.insert(target.component, id).is_some() {
                return Err("多个Animator试图驱动同一模型实例".into());
            }
            let absolute = time.seconds() * speed;
            let (seconds, cycles) = if let Some(captured) = captured {
                (captured.seconds, captured.cycles)
            } else if looping {
                (absolute.rem_euclid(d), (absolute / d).floor() as i64)
            } else {
                (absolute.clamp(0., ((d * 60.).ceil() - 1.).max(0.) / 60.), 0)
            };
            let model = snapshot
                .scene_snapshot()
                .resources
                .models
                .get(&target.model.asset)
                .filter(|m| m.version == target.model)
                .ok_or("Animator模型版本已失效")?;
            projection = apply_node_animation_to_instance(
                &projection,
                model,
                &asset.clip,
                seconds,
                target.component,
            )
            .map_err(|e| e.to_string())?;
            animators.insert(
                id,
                AnimatorSample {
                    clip,
                    seconds,
                    cycles,
                    renderer: target.component,
                },
            );
        }
        let mut warnings = Vec::new();
        if runtime.is_some_and(|(o, _)| !o.retired_prefabs.is_empty()) {
            warnings.push("已销毁Prefab的组件及特效依赖已停止输出".into());
        }
        let mut frames = Vec::new();
        let limits = render::effects::EffectRenderLimits::default();
        let mut particles = 0usize;
        let mut surfaces = 0usize;
        let mut fire = 0usize;
        let mut fluid = 0usize;
        let mut volumes = 0usize;
        let mut volume_ray_steps = 0usize;
        let mut frame_bytes = 0usize;
        let mut bounds = projection.bounds;
        for instance in &self.instances {
            if runtime.is_some()
                && !projection
                    .entities
                    .iter()
                    .any(|entity| entity.id == instance.entity && entity.active)
            {
                continue;
            }
            // A deactivated dependency retires this effect output for the same frame.
            if runtime.is_some()
                && (instance.anchors.values().any(|anchor| {
                    !projection
                        .entities
                        .iter()
                        .any(|e| e.id == anchor.entity && e.active)
                }) || instance
                    .animator
                    .is_some_and(|id| !animators.contains_key(&id)))
            {
                continue;
            }
            let program = &self.programs[&instance.effect];
            let a = program.asset();
            let mut evaluated = EffectInstance {
                enabled: instance.binding.enabled,
                seed_override: instance.binding.seed_override,
                tint: instance.binding.tint.map(f64::from),
                intensity: f64::from(instance.binding.intensity),
                anchors: BTreeMap::new(),
            };
            for (name, anchor) in &instance.anchors {
                let entity = projection
                    .entities
                    .iter()
                    .find(|e| e.id == anchor.entity && e.active)
                    .ok_or("特效锚点实体不存在或未启用")?;
                let node_world = if let Some(node) = &anchor.model_node {
                    let version = crate::scene::effect_render::resolve(
                        &node.model,
                        &snapshot.scene_snapshot().current_versions,
                    )
                    .ok_or("锚点模型版本不存在")?;
                    let model = snapshot
                        .scene_snapshot()
                        .resources
                        .models
                        .get(&version.asset)
                        .filter(|m| m.version == version)
                        .ok_or("锚点模型身份失效")?;
                    let animation = animators
                        .values()
                        .find(|a| a.renderer == anchor.component)
                        .and_then(|a| {
                            snapshot
                                .scene_snapshot()
                                .animations
                                .get(&a.clip)
                                .map(|clip| (&clip.clip, a.seconds))
                        });
                    sample_model_node_transform(&model.document, &node.node, animation)
                        .map_err(|e| e.to_string())?
                } else {
                    math::core::Affine3d::IDENTITY
                };
                let offset = math::core::Affine3d::from_scale_rotation_translation(
                    anchor.offset.scale,
                    anchor.offset.rotation,
                    anchor.offset.translation,
                );
                evaluated
                    .anchors
                    .insert(name.clone(), matrix(entity.world * node_world * offset));
            }
            if evaluated.anchors.len() != a.anchors.len() {
                return Err("Scene特效锚点绑定不完整".into());
            }
            let ticks = if let Some(animator) = instance.animator {
                let runtime = animators.get(&animator).ok_or("特效机械时间源尚未就绪")?;
                let mut mapping = None;
                for candidate in &instance.binding.clip_phase_maps {
                    let view = snapshot
                        .resolve_effect_version(candidate.clip)
                        .map_err(|error| error.to_string())?;
                    if view == runtime.clip {
                        mapping = Some(candidate);
                        break;
                    }
                }
                let Some(mapping) = mapping else {
                    warnings.push(format!(
                        "{} 未绑定 {}，已跳过",
                        a.name,
                        snapshot.scene_snapshot().animations[&runtime.clip]
                            .clip
                            .name
                    ));
                    continue;
                };
                let clip = &snapshot.scene_snapshot().animations[&runtime.clip];
                let phase = f64::from(mapping.phase_start_tick)
                    + runtime.seconds / clip.clip.duration
                        * f64::from(mapping.phase_end_tick - mapping.phase_start_tick);
                phase
                    + if a.play_mode == PlayMode::Periodic {
                        runtime.cycles as f64 * f64::from(a.duration_ticks)
                    } else {
                        0.
                    }
            } else if runtime.is_none() && looping && a.play_mode == PlayMode::Once {
                time.ticks().rem_euclid(f64::from(a.duration_ticks))
            } else {
                time.ticks()
            };
            let sample = TimeSample::from_ticks(
                ticks + instance.binding.phase_offset_ticks as f64,
                runtime
                    .and_then(|(_, states)| instance.animator.and_then(|id| states.get(&id)))
                    .map_or(time.request_generation, |state| state.generation),
            )
            .map_err(|e| e.to_string())?;
            if fit
                && let Some(resources) = self.resources.get(&instance.effect)
                && let Some(b) = crate::scene::effect_render::program_bounds_instance(
                    program, resources, &evaluated,
                )?
            {
                if let Some(previous) = &mut bounds {
                    for i in 0..3 {
                        previous.min[i] = previous.min[i].min(b.min[i]);
                        previous.max[i] = previous.max[i].max(b.max[i]);
                    }
                } else {
                    bounds = Some(b);
                }
            }
            let frame = if let Some(c) = self.controls.get(&instance.component).filter(|c| {
                c.version == instance.effect
                    && instance.animator.is_none()
                    && instance.binding.phase_offset_ticks == 0
            }) {
                // Playback time is anchored only when a VM write occurs. Between
                // writes it advances with the scene, not with the render FPS.
                let delta = if c.paused {
                    0.
                } else {
                    time.ticks() - c.scene_tick
                };
                let local =
                    TimeSample::from_ticks(c.origin.ticks() + delta, c.origin.request_generation)
                        .map_err(|e| e.to_string())?;
                program.evaluate_controlled(local, &evaluated, &c.controls)
            } else {
                program.evaluate(sample, &evaluated)
            }
            .map_err(|e| e.to_string())?;
            let budget_error = || "场景特效累计样本超过预算".to_owned();
            fluid = fluid
                .checked_add(frame.fluid.len())
                .ok_or_else(budget_error)?;
            frame_bytes = frame_bytes
                .checked_add(
                    frame
                        .fluid
                        .len()
                        .checked_mul(std::mem::size_of::<cell_3d::effects::FluidDraw>())
                        .ok_or_else(budget_error)?,
                )
                .ok_or_else(budget_error)?;
            fire = fire
                .checked_add(frame.fire.len())
                .ok_or_else(budget_error)?;
            particles = particles
                .checked_add(frame.particles.len())
                .ok_or_else(budget_error)?;
            surfaces = surfaces
                .checked_add(frame.surfaces.len())
                .ok_or_else(budget_error)?;
            volumes = volumes
                .checked_add(frame.volumes.len())
                .ok_or_else(budget_error)?;
            frame_bytes = frame_bytes
                .checked_add(
                    frame
                        .particles
                        .len()
                        .checked_mul(std::mem::size_of::<cell_3d::effects::ParticleDraw>())
                        .ok_or_else(budget_error)?,
                )
                .and_then(|bytes| {
                    bytes.checked_add(
                        frame
                            .surfaces
                            .len()
                            .checked_mul(std::mem::size_of::<cell_3d::effects::SurfaceDraw>())?,
                    )
                })
                .ok_or_else(budget_error)?;
            for volume in &frame.volumes {
                volume_ray_steps = volume_ray_steps
                    .checked_add(volume.ray_steps as usize)
                    .ok_or_else(budget_error)?;
                frame_bytes = frame_bytes
                    .checked_add(std::mem::size_of::<cell_3d::effects::VolumeDraw>())
                    .and_then(|bytes| bytes.checked_add(volume.direct_heap_bytes()?))
                    .ok_or_else(budget_error)?;
            }
            if frames.len() >= limits.max_instances
                || fire > render::fire_scene::MAX_SCENE_FIRE_SYSTEMS
                || fluid > render::fluid_scene::MAX_SCENE_FLUID_SYSTEMS
                || particles > limits.max_particles
                || surfaces > limits.max_surfaces
                || volumes > limits.max_volumes
                || volume_ray_steps > limits.max_volume_ray_steps as usize
                || frame_bytes as u64 > limits.max_frame_bytes
            {
                return Err(budget_error());
            }
            append_volume_lights(&mut projection, instance.component, &frame)?;
            let mut id = 14695981039346656037u64;
            for b in format!("{:?}", instance.component).bytes() {
                id = (id ^ u64::from(b)).wrapping_mul(1099511628211);
            }
            if frames.iter().any(|(existing, _, _)| *existing == id) {
                return Err("特效运行实例身份冲突".into());
            }
            frames.push((id, instance.effect, frame));
        }
        // Commit one complete CPU frame; a failed pose/binding/evaluation keeps the previous frame.
        let warning = (!warnings.is_empty()).then(|| warnings.join("；"));
        self.warning_changed |= self.warning != warning;
        self.warning = warning;
        self.frames = Arc::new(frames);
        if fit {
            self.bounds = bounds;
        }
        Ok(projection)
    }
    /// Cheap immutable frame for a GPU-accepted mechanical projection. A newer CPU sample can
    /// prepare in parallel without moving effects relative to the still-displayed old pose.
    pub fn freeze_frame(&self) -> SceneEffectsFrame {
        SceneEffectsFrame {
            frames: self.frames.clone(),
            resources: self.resources.clone(),
            _cache_owner: self.cache_owner.clone(),
        }
    }
    pub fn inputs(&self) -> Vec<EffectRenderInput<'_>> {
        self.frames
            .iter()
            .filter_map(|(id, v, frame)| {
                self.resources.get(v).map(|resources| EffectRenderInput {
                    instance_id: *id,
                    frame,
                    resources,
                })
            })
            .collect()
    }
}
#[derive(Clone, Default)]
pub struct SceneEffectsFrame {
    frames: Arc<Vec<(u64, ResourceVersion, EffectFrame)>>,
    resources: Arc<BTreeMap<ResourceVersion, EffectRenderResources>>,
    _cache_owner: Option<Arc<cell_resources::resource_cache::ResourceCache>>,
}
impl SceneEffectsFrame {
    pub fn shares_samples_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.frames, &other.frames)
    }

    pub fn inputs(&self) -> Vec<EffectRenderInput<'_>> {
        self.frames
            .iter()
            .filter_map(|(id, version, frame)| {
                self.resources
                    .get(version)
                    .map(|resources| EffectRenderInput {
                        instance_id: *id,
                        frame,
                        resources,
                    })
            })
            .collect()
    }
}
fn ready_effect_resources(
    snapshot: &impl SceneSnapshotView,
    instances: &[SceneEffectInstance],
    previous: Option<&BTreeMap<ResourceVersion, EffectRenderResources>>,
) -> Result<BTreeMap<ResourceVersion, EffectRenderResources>, String> {
    let mut result = BTreeMap::new();
    for instance in instances {
        if result.contains_key(&instance.effect)
            || !snapshot
                .scene_snapshot()
                .effect_resources_are_ready(instance.effect)
        {
            continue;
        }
        if let Some(old) = previous.and_then(|old| old.get(&instance.effect)) {
            result.insert(instance.effect, old.clone());
            continue;
        }
        let asset = snapshot
            .scene_snapshot()
            .effects
            .get(&instance.effect)
            .ok_or("Scene特效资源缺失")?;
        let resources = crate::scene::effect_render::build_render_resources(
            asset,
            |r| {
                crate::scene::effect_render::resolve(r, &snapshot.scene_snapshot().current_versions)
            },
            |v| {
                snapshot
                    .scene_snapshot()
                    .textures
                    .get(&v)
                    .map(AsRef::as_ref)
            },
            |v| {
                snapshot
                    .scene_snapshot()
                    .effect_models
                    .get(&v)
                    .map(AsRef::as_ref)
            },
            |b| {
                snapshot
                    .scene_snapshot()
                    .blocks
                    .get(&b.blob)
                    .map(AsRef::as_ref)
            },
            &snapshot.scene_snapshot().prepared,
        )?;
        result.insert(instance.effect, resources);
    }
    Ok(result)
}
fn matrix(value: math::core::Affine3d) -> [[f64; 4]; 4] {
    let columns = value.columns();
    let mut result = [[0.; 4]; 4];
    for c in 0..4 {
        result[c][..3].copy_from_slice(&columns[c]);
    }
    result[3][3] = 1.;
    result
}
fn append_animators(
    scene: &SceneDocument,
    instance: Option<PrefabInstanceId>,
    projection: &SceneProjection,
    result: &mut Vec<(ProjectedComponentId, Vec<db::AssetId>, f64)>,
) {
    for c in scene.components.values() {
        if let SceneComponentKind::Animator { clips, speed, .. } = &c.kind {
            let entity = instance.map_or(ProjectedEntityId::Author(c.entity), |instance| {
                ProjectedEntityId::Prefab {
                    instance,
                    entity: c.entity,
                }
            });
            if !projection
                .entities
                .iter()
                .any(|e| e.id == entity && e.active)
            {
                continue;
            }
            let id = instance.map_or(ProjectedComponentId::Author(c.id), |instance| {
                ProjectedComponentId::Prefab {
                    instance,
                    component: c.id,
                }
            });
            result.push((id, clips.clone(), *speed));
        }
    }
}

/// Duration of the controlled group, accounting for authored per-Animator speeds.
pub fn group_duration(snapshot: &impl SceneSnapshotView, selected: Option<ResourceVersion>) -> f64 {
    let mut configs = Vec::new();
    append_animators(
        &snapshot.scene_snapshot().scene,
        None,
        &snapshot.scene_snapshot().projection,
        &mut configs,
    );
    for c in snapshot.scene_snapshot().scene.components.values() {
        if let SceneComponentKind::PrefabInstance {
            prefab, instance, ..
        } = &c.kind
            && let Some(p) = snapshot.scene_snapshot().resources.prefabs.get(prefab)
        {
            append_animators(
                &p.document.scene,
                Some(*instance),
                &snapshot.scene_snapshot().projection,
                &mut configs,
            );
        }
    }
    let mut duration = 0f64;
    for (_, clips, speed) in configs {
        if speed.is_finite() && speed > 0. {
            let chosen = selected.filter(|v| clips.contains(&v.asset)).or_else(|| {
                clips.iter().find_map(|id| {
                    snapshot
                        .scene_snapshot()
                        .current_versions
                        .get(id)
                        .copied()
                        .filter(|v| snapshot.scene_snapshot().animations.contains_key(v))
                })
            });
            if let Some(a) = chosen.and_then(|v| snapshot.scene_snapshot().animations.get(&v)) {
                duration = duration.max(a.clip.duration / speed);
            }
        }
    }
    if let Ok(instances) = SceneEffectView::new(snapshot).effect_instances() {
        for instance in instances {
            if instance.animator.is_none() {
                duration = duration.max(
                    snapshot
                        .scene_snapshot()
                        .effects
                        .get(&instance.effect)
                        .map_or(0., |a| f64::from(a.duration_ticks) / 120.),
                );
            }
        }
    }
    if duration <= 0. {
        duration = selected
            .and_then(|v| snapshot.scene_snapshot().animations.get(&v))
            .map_or(0., |a| a.clip.duration);
    }
    duration
}
fn apply_draft(
    projection: &mut SceneProjection,
    scene: &SceneDocument,
    resources: &SceneProjectionResources,
    draft: Option<(SceneEntityId, SceneTransform)>,
) -> Result<(), String> {
    let Some((entity, value)) = draft else {
        return Ok(());
    };
    let id = ProjectedEntityId::Author(entity);
    let original = projection
        .entities
        .iter()
        .find(|e| e.id == id)
        .ok_or("Draft实体已失效")?;
    let parent = original
        .parent
        .and_then(|id| projection.entities.iter().find(|e| e.id == id))
        .map_or(math::core::Affine3d::IDENTITY, |e| e.world);
    let new = parent
        * math::core::Affine3d::from_scale_rotation_translation(
            value.scale,
            value.rotation,
            value.translation,
        );
    let delta = new * original.world.try_inverse().ok_or("Draft根变换不可逆")?;
    let mut affected = std::collections::BTreeSet::from([id]);
    loop {
        let before = affected.len();
        for e in &projection.entities {
            if e.parent.is_some_and(|p| affected.contains(&p)) {
                affected.insert(e.id);
            }
        }
        if affected.len() == before {
            break;
        }
    }
    let mut affected_components = std::collections::BTreeSet::new();
    for component in scene.components.values() {
        if affected.contains(&ProjectedEntityId::Author(component.entity)) {
            affected_components.insert(ProjectedComponentId::Author(component.id));
        }
        if let SceneComponentKind::PrefabInstance {
            prefab, instance, ..
        } = &component.kind
            && let Some(prefab) = resources.prefabs.get(prefab)
        {
            for child in prefab.document.scene.components.values() {
                if affected.contains(&ProjectedEntityId::Prefab {
                    instance: *instance,
                    entity: child.entity,
                }) {
                    affected_components.insert(ProjectedComponentId::Prefab {
                        instance: *instance,
                        component: child.id,
                    });
                }
            }
        }
    }
    for e in &mut projection.entities {
        if affected.contains(&e.id) {
            e.world = delta * e.world;
        }
    }
    for line in &mut projection.lines {
        if affected.contains(&line.entity) {
            line.world = delta * line.world;
        }
    }
    for d in &mut projection.draws {
        if affected.contains(&d.entity) {
            d.world = delta * d.world;
        }
        if let Some(section) = d.section_plane
            && affected.contains(&section.owner)
        {
            d.section_plane = Some(
                section
                    .transformed(delta)
                    .map_err(|error| error.to_string())?,
            );
        }
    }
    for gaussian in &mut projection.gaussians {
        if affected.contains(&gaussian.entity) {
            gaussian.world = delta * gaussian.world;
        }
    }
    for surface in &mut projection.ui_surfaces {
        if affected.contains(&surface.entity) {
            surface.world = delta * surface.world;
        }
        if let Some(section) = surface.section_plane
            && affected.contains(&section.owner)
        {
            surface.section_plane = Some(
                section
                    .transformed(delta)
                    .map_err(|error| error.to_string())?,
            );
        }
    }
    for light in &mut projection.lights {
        let component = match &light.id {
            ProjectedLightId::Author(component)
            | ProjectedLightId::Effect { component, .. }
            | ProjectedLightId::AreaSample { component, .. }
            | ProjectedLightId::Model { component, .. } => *component,
        };
        if affected_components.contains(&component) {
            light.world = delta * light.world;
        }
    }
    for area_light in &mut projection.area_lights {
        if affected.contains(&area_light.entity) {
            area_light.world = delta * area_light.world;
        }
    }
    for camera in &mut projection.cameras {
        if affected.contains(&camera.entity) {
            camera.world = delta * camera.world;
        }
    }
    Ok(())
}

/// Transient illumination belongs to the same accepted sample as its volume and
/// mechanical pose. The stable effect/layer identity never creates an author light.
fn append_volume_lights(
    projection: &mut SceneProjection,
    component: ProjectedComponentId,
    frame: &EffectFrame,
) -> Result<(), String> {
    for volume in &frame.volumes {
        let Some(light) = volume.light.filter(|light| light.intensity > 0.) else {
            continue;
        };
        if projection.lights.len() + projection.area_lights.len()
            >= cell_3d::light::MAX_PUNCTUAL_LIGHTS
        {
            return Err("体积照明与场景灯光累计超过预算".into());
        }
        let id = ProjectedLightId::Effect {
            component,
            layer: volume.id.clone(),
        };
        if projection.lights.iter().any(|existing| existing.id == id) {
            return Err("体积照明层身份重复".into());
        }
        let punctual = cell_3d::light::PunctualLight::Point {
            color_linear: light.color,
            intensity_candela: light.intensity,
            range_meters: Some(light.range),
        };
        punctual.validate().map_err(|error| error.to_string())?;
        projection.lights.push(ProjectedLight {
            id,
            light: punctual,
            world: math::core::Affine3d::from_scale_rotation_translation(
                [1.; 3],
                [0., 0., 0., 1.],
                light.position,
            ),
        });
    }
    Ok(())
}
