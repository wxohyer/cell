//! Control-layer runtime host for Effect assets with embedded or shared blueprints.
mod fire_properties;
mod particle_properties;
use crate::prepared::{PlayerRunAsset, PreparedPlayerInput};
use blueprint::{
    BindingOwner, EffectCallId, HostOperation, HostOperationSpec, HostValues, InstanceHandle,
    InvocationScope, LocalSource, ObjectKind, OwnerHandle, OwnerLocalSource, RuntimeHandle,
    RuntimeObjectHandle, SourceOwner, Value, builtin_operation_specs,
};
use cell_3d::asset::LocalId;
use cell_3d::effects::{
    EffectAsset, EffectControls, EffectFrame, EffectInstance, EffectProgram, EffectTransform,
    FireObjectKind, PlayMode, TICK_RATE, effect_anchor_object_id, effect_emitter_object_id,
    effect_fire_emitter_object_id, effect_fire_simulation_object_id,
    effect_particle_system_object_id, effect_sound_object_id,
};
use cell_3d::{projection::ProjectedComponentId, runtime::TimeSample};
use cell_resources::RuntimeAssetKey;
use cell_runtime::{OwnerKind, RunSession, RunState};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub struct EffectAnchorTransformOverride {
    pub translation: [f64; 3],
    pub rotation_euler_degrees: [f64; 3],
    pub scale: [f64; 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectPlaybackState {
    pub playing: bool,
    pub paused: bool,
    pub elapsed_seconds: f64,
    pub completed: bool,
    pub anchor_transforms: BTreeMap<LocalId, EffectAnchorTransformOverride>,
    pub emitter_enabled: BTreeMap<LocalId, bool>,
    pub emitter_rates: BTreeMap<LocalId, f64>,
}

mod audio;
pub use audio::EffectAudioState;

#[derive(Default)]
struct EffectOwnerRecord {
    key: Option<RuntimeAssetKey>,
    effect: Option<Arc<EffectAsset>>,
    mounted: bool,
    instance: Option<InstanceHandle>,
    self_object: Option<RuntimeObjectHandle>,
    anchor_ids: BTreeMap<cell_id::CellId, LocalId>,
    emitter_ids: BTreeMap<cell_id::CellId, LocalId>,
    particle_system_ids: BTreeMap<cell_id::CellId, LocalId>,
    fire_simulation_ids: BTreeMap<cell_id::CellId, LocalId>,
    fire_emitter_ids: BTreeMap<cell_id::CellId, (LocalId, LocalId)>,
    anchors: BTreeMap<RuntimeObjectHandle, LocalId>,
    emitters: BTreeMap<RuntimeObjectHandle, LocalId>,
    particle_systems: BTreeMap<RuntimeObjectHandle, LocalId>,
    fire_simulations: BTreeMap<RuntimeObjectHandle, LocalId>,
    fire_emitters: BTreeMap<RuntimeObjectHandle, (LocalId, LocalId)>,
    playback: EffectPlaybackState,
    sound_ids: BTreeMap<cell_id::CellId, LocalId>,
    sound_handles: BTreeMap<RuntimeObjectHandle, LocalId>,
    audio: BTreeMap<LocalId, audio::SoundPlayback>,
    program: Option<Arc<EffectProgram>>,
    controls: EffectControls,
    // Public elapsed_seconds remains cycle-relative. Birth identity must not wrap.
    absolute_seconds: f64,
    generation: u64,
    completion_pending: bool,
    completion_retries: u8,
    scene: Option<(
        OwnerHandle,
        ProjectedComponentId,
        cell_3d::projection::ResourceVersion,
    )>,
    scene_dirty: bool,
}

impl EffectOwnerRecord {
    fn time(&self) -> Result<TimeSample, String> {
        let ticks = self.absolute_seconds * f64::from(TICK_RATE);
        // Snap away arithmetic noise near an integer tick before quantizing writes.
        let ticks = if (ticks - ticks.round()).abs() < 1e-8 {
            ticks.round()
        } else {
            ticks
        };
        TimeSample::from_ticks(ticks, self.generation).map_err(|e| e.to_string())
    }

    fn reset(&mut self) {
        for sound in self.audio.values_mut() {
            sound.reset();
        }
        self.playback.elapsed_seconds = 0.;
        self.playback.completed = false;
        self.playback.paused = false;
        self.playback.anchor_transforms.clear();
        if let Some(effect) = &self.effect {
            for e in effect.emitters() {
                self.playback.emitter_enabled.insert(e.id.clone(), true);
                self.playback
                    .emitter_rates
                    .insert(e.id.clone(), f64::from(e.rate_per_second));
            }
        }
        self.absolute_seconds = 0.;
        self.controls = EffectControls::default();
        self.generation = self.generation.wrapping_add(1);
        self.completion_pending = false;
        self.completion_retries = 0;
    }

    fn emit(&mut self, id: &LocalId, enabled: bool, rate: f64) -> Result<(), String> {
        let time = self.time()?;
        let asset = self.effect.as_ref().ok_or("特效资源未准备")?;
        self.controls
            .set_emission(asset, id, time, enabled, rate)
            .map_err(|e| format!("特效发射器 {id:?} 参数无效：{e}"))
    }
}

pub(crate) type SceneControlBatch =
    BTreeMap<ProjectedComponentId, Option<crate::scene::scene_effects::SceneEffectControl>>;

pub struct RuntimeEffectHost {
    input: Arc<PreparedPlayerInput>,
    owners: BTreeMap<OwnerHandle, EffectOwnerRecord>,
    gate: RunState,
    retiring: BTreeMap<OwnerHandle, SceneControlBatch>,
    programs: BTreeMap<RuntimeAssetKey, std::sync::Weak<EffectProgram>>,
}

impl RuntimeEffectHost {
    pub fn new(input: Arc<PreparedPlayerInput>) -> Self {
        Self {
            input,
            owners: BTreeMap::new(),
            gate: RunState::Running,
            retiring: Default::default(),
            programs: Default::default(),
        }
    }

    pub fn synchronize_gate(&mut self, state: RunState) {
        self.gate = state;
    }

    pub fn owner_asset(&self, owner: OwnerHandle) -> Result<RuntimeAssetKey, String> {
        self.owners
            .get(&owner)
            .and_then(|record| record.key)
            .ok_or_else(|| "特效运行宿主不存在或未准备".into())
    }

    pub fn playback_state(&self, owner: OwnerHandle) -> Option<&EffectPlaybackState> {
        self.owners.get(&owner).map(|record| &record.playback)
    }

    /// Inspect override flags without cloning the live controls on every UI frame.
    pub fn control_overrides(&self, owner: OwnerHandle) -> Option<&EffectControls> {
        self.owners.get(&owner).map(|record| &record.controls)
    }

    /// Read-only: repeated previews never tick the VM, replay events, or change author state.
    pub fn sample_controls(
        &self,
        owner: OwnerHandle,
    ) -> Result<(TimeSample, EffectControls), String> {
        let record = self.owners.get(&owner).ok_or("特效运行宿主已失效")?;
        let mut controls = record.controls.clone();
        controls.stopped = !record.mounted || !record.playback.playing;
        Ok((record.time()?, controls))
    }

    pub fn sample_frame(&self, owner: OwnerHandle) -> Result<EffectFrame, String> {
        let (time, controls) = self.sample_controls(owner)?;
        let program = self.owners[&owner]
            .program
            .as_ref()
            .ok_or("特效快照未准备")?;
        program
            .evaluate_controlled(time, &EffectInstance::default(), &controls)
            .map_err(|e| format!("特效运行采样失败：{e}"))
    }

    pub fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        kind: OwnerKind,
        _parent: Option<OwnerHandle>,
    ) -> Result<(), String> {
        if kind != OwnerKind::Effect {
            return Ok(());
        }
        if self.owners.contains_key(&owner) {
            return Err("特效运行宿主已注册".into());
        }
        self.owners.insert(owner, EffectOwnerRecord::default());
        Ok(())
    }

    pub fn prepare_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &PlayerRunAsset,
    ) -> Result<Vec<LocalSource>, String> {
        let effect = self.stage_effect(owner, asset)?;
        let owner_asset = asset.key.asset.into_raw();
        let source_owner = SourceOwner {
            project: self.input.frozen.project.into_raw(),
            resource: owner_asset,
            definition: blueprint_definition::DefinitionId::from_raw(owner_asset),
        };
        let mut sources = Vec::with_capacity(1 + effect.anchors.len() + effect.emitter_count());
        sources.push(LocalSource {
            owner: source_owner,
            kind: ObjectKind::EffectInstance,
            object: owner_asset,
        });
        sources.extend(
            self.owners[&owner]
                .sound_ids
                .keys()
                .map(|&object| LocalSource {
                    owner: source_owner,
                    kind: ObjectKind::EffectSound,
                    object,
                }),
        );
        for anchor in &effect.anchors {
            sources.push(LocalSource {
                owner: source_owner,
                kind: ObjectKind::EffectAnchor,
                object: effect_anchor_object_id(owner_asset, &anchor.id),
            });
        }
        for emitter in effect.emitters() {
            sources.push(LocalSource {
                owner: source_owner,
                kind: ObjectKind::EffectEmitter,
                object: effect_emitter_object_id(owner_asset, &emitter.id),
            });
        }
        for system in &effect.systems {
            if system.particles().is_some() {
                sources.push(LocalSource {
                    owner: source_owner,
                    kind: ObjectKind::EffectParticleSystem,
                    object: effect_particle_system_object_id(owner_asset, &system.id),
                });
            }
            if let Some(fire) = system.fire() {
                sources.push(LocalSource {
                    owner: source_owner,
                    kind: ObjectKind::EffectFireSimulation,
                    object: effect_fire_simulation_object_id(owner_asset, &system.id),
                });
                for obj in &fire.objects {
                    if matches!(obj.kind, FireObjectKind::Emitter(_)) {
                        sources.push(LocalSource {
                            owner: source_owner,
                            kind: ObjectKind::EffectFireEmitter,
                            object: effect_fire_emitter_object_id(owner_asset, &system.id, &obj.id),
                        });
                    }
                }
            }
        }
        Ok(sources)
    }

    pub fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &PlayerRunAsset,
        site: BindingOwner,
    ) -> Result<Vec<OwnerLocalSource>, String> {
        let effect = self.stage_effect(owner, asset)?;
        let owner_asset = asset.key.asset.into_raw();
        let mut sources = Vec::with_capacity(1 + effect.anchors.len() + effect.emitter_count());
        sources.push(OwnerLocalSource {
            owner: site,
            kind: ObjectKind::EffectInstance,
            object: owner_asset,
        });
        sources.extend(
            self.owners[&owner]
                .sound_ids
                .keys()
                .map(|&object| OwnerLocalSource {
                    owner: site,
                    kind: ObjectKind::EffectSound,
                    object,
                }),
        );
        for anchor in &effect.anchors {
            sources.push(OwnerLocalSource {
                owner: site,
                kind: ObjectKind::EffectAnchor,
                object: effect_anchor_object_id(owner_asset, &anchor.id),
            });
        }
        for emitter in effect.emitters() {
            sources.push(OwnerLocalSource {
                owner: site,
                kind: ObjectKind::EffectEmitter,
                object: effect_emitter_object_id(owner_asset, &emitter.id),
            });
        }
        for system in &effect.systems {
            if system.particles().is_some() {
                sources.push(OwnerLocalSource {
                    owner: site,
                    kind: ObjectKind::EffectParticleSystem,
                    object: effect_particle_system_object_id(owner_asset, &system.id),
                });
            }
            if let Some(fire) = system.fire() {
                sources.push(OwnerLocalSource {
                    owner: site,
                    kind: ObjectKind::EffectFireSimulation,
                    object: effect_fire_simulation_object_id(owner_asset, &system.id),
                });
                for obj in &fire.objects {
                    if matches!(obj.kind, FireObjectKind::Emitter(_)) {
                        sources.push(OwnerLocalSource {
                            owner: site,
                            kind: ObjectKind::EffectFireEmitter,
                            object: effect_fire_emitter_object_id(owner_asset, &system.id, &obj.id),
                        });
                    }
                }
            }
        }
        Ok(sources)
    }

    fn stage_effect(
        &mut self,
        owner: OwnerHandle,
        asset: &PlayerRunAsset,
    ) -> Result<Arc<EffectAsset>, String> {
        let effect = self
            .input
            .effects
            .get(&asset.key)
            .cloned()
            .ok_or_else(|| "特效运行时快照缺失".to_owned())?;
        let record = self
            .owners
            .get_mut(&owner)
            .ok_or_else(|| "特效运行宿主未准备".to_owned())?;
        let owner_asset = asset.key.asset.into_raw();
        let program = if let Some(program) = self
            .programs
            .get(&asset.key)
            .and_then(std::sync::Weak::upgrade)
        {
            program
        } else {
            let program = Arc::new(
                effect
                    .compile()
                    .map_err(|e| format!("特效运行快照无效：{e}"))?,
            );
            self.programs.insert(asset.key, Arc::downgrade(&program));
            program
        };
        *record = EffectOwnerRecord::default();
        record.program = Some(program);
        record.key = Some(asset.key);
        record.effect = Some(effect.clone());
        for sound in effect.sound_objects() {
            let object = effect_sound_object_id(owner_asset, &sound.id);
            record.sound_ids.insert(object, sound.id.clone());
            record
                .audio
                .insert(sound.id.clone(), audio::SoundPlayback::new(&sound));
        }
        for anchor in &effect.anchors {
            record.anchor_ids.insert(
                effect_anchor_object_id(owner_asset, &anchor.id),
                anchor.id.clone(),
            );
        }
        for emitter in effect.emitters() {
            record.emitter_ids.insert(
                effect_emitter_object_id(owner_asset, &emitter.id),
                emitter.id.clone(),
            );
            record
                .playback
                .emitter_enabled
                .insert(emitter.id.clone(), true);
            record
                .playback
                .emitter_rates
                .insert(emitter.id.clone(), f64::from(emitter.rate_per_second));
        }
        for system in &effect.systems {
            if system.particles().is_some() {
                record.particle_system_ids.insert(
                    effect_particle_system_object_id(owner_asset, &system.id),
                    system.id.clone(),
                );
            }
            if let Some(fire) = system.fire() {
                record.fire_simulation_ids.insert(
                    effect_fire_simulation_object_id(owner_asset, &system.id),
                    system.id.clone(),
                );
                for obj in &fire.objects {
                    if matches!(obj.kind, FireObjectKind::Emitter(_)) {
                        record.fire_emitter_ids.insert(
                            effect_fire_emitter_object_id(owner_asset, &system.id, &obj.id),
                            (system.id.clone(), obj.id.clone()),
                        );
                    }
                }
            }
        }
        Ok(effect)
    }

    pub fn bind_binding_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(OwnerLocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        let record = self
            .owners
            .get_mut(&owner)
            .ok_or_else(|| "特效运行宿主未准备".to_owned())?;
        for (source, handle) in objects {
            match source.kind {
                ObjectKind::EffectInstance => {
                    record.self_object = Some(*handle);
                }
                ObjectKind::EffectSound => record.bind_sound(owner, source.object, *handle)?,
                ObjectKind::EffectAnchor => {
                    if let Some(id) = record.anchor_ids.get(&source.object).cloned() {
                        record.anchors.insert(*handle, id);
                    }
                }
                ObjectKind::EffectEmitter => {
                    if let Some(id) = record.emitter_ids.get(&source.object).cloned() {
                        record.emitters.insert(*handle, id);
                    }
                }
                ObjectKind::EffectParticleSystem => {
                    if let Some(id) = record.particle_system_ids.get(&source.object).cloned() {
                        record.particle_systems.insert(*handle, id);
                    }
                }
                ObjectKind::EffectFireSimulation => {
                    if let Some(id) = record.fire_simulation_ids.get(&source.object).cloned() {
                        record.fire_simulations.insert(*handle, id);
                    }
                }
                ObjectKind::EffectFireEmitter => {
                    if let Some(ids) = record.fire_emitter_ids.get(&source.object).cloned() {
                        record.fire_emitters.insert(*handle, ids);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn bind_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        let record = self
            .owners
            .get_mut(&owner)
            .ok_or_else(|| "特效运行宿主未准备".to_owned())?;
        for (source, handle) in objects {
            match source.kind {
                ObjectKind::EffectInstance => {
                    record.self_object = Some(*handle);
                }
                ObjectKind::EffectSound => record.bind_sound(owner, source.object, *handle)?,
                ObjectKind::EffectAnchor => {
                    if let Some(id) = record.anchor_ids.get(&source.object).cloned() {
                        record.anchors.insert(*handle, id);
                    }
                }
                ObjectKind::EffectEmitter => {
                    if let Some(id) = record.emitter_ids.get(&source.object).cloned() {
                        record.emitters.insert(*handle, id);
                    }
                }
                ObjectKind::EffectParticleSystem => {
                    if let Some(id) = record.particle_system_ids.get(&source.object).cloned() {
                        record.particle_systems.insert(*handle, id);
                    }
                }
                ObjectKind::EffectFireSimulation => {
                    if let Some(id) = record.fire_simulation_ids.get(&source.object).cloned() {
                        record.fire_simulations.insert(*handle, id);
                    }
                }
                ObjectKind::EffectFireEmitter => {
                    if let Some(ids) = record.fire_emitter_ids.get(&source.object).cloned() {
                        record.fire_emitters.insert(*handle, ids);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn bind_instance(
        &mut self,
        owner: OwnerHandle,
        instance: Option<InstanceHandle>,
    ) -> Result<(), String> {
        let record = self
            .owners
            .get_mut(&owner)
            .ok_or_else(|| "特效运行宿主未准备".to_owned())?;
        record.instance = instance;
        Ok(())
    }

    pub fn mount_owner(&mut self, owner: OwnerHandle) -> Result<(), String> {
        let record = self
            .owners
            .get_mut(&owner)
            .ok_or_else(|| "特效运行宿主未准备".to_owned())?;
        record.mounted = true;
        record.playback.playing = true;
        record.playback.paused = false;
        record.playback.completed = false;
        Ok(())
    }

    pub fn retire_owner(&mut self, owner: OwnerHandle) {
        self.retiring.remove(&owner);
        if let Some((scene, component, _)) =
            self.owners.remove(&owner).and_then(|record| record.scene)
        {
            self.retiring
                .entry(scene)
                .or_default()
                .insert(component, None);
        }
    }

    pub fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        // The built-in signatures are immutable. A timeline can call several
        // setters per frame, so only clone the selected signature.
        static SPECS: std::sync::LazyLock<BTreeMap<HostOperation, HostOperationSpec>> =
            std::sync::LazyLock::new(|| {
                builtin_operation_specs()
                    .into_iter()
                    .filter(|spec| {
                        matches!(
                            spec.inputs.first().and_then(|param| param.object_kind),
                            Some(
                                ObjectKind::EffectInstance
                                    | ObjectKind::EffectSound
                                    | ObjectKind::EffectAnchor
                                    | ObjectKind::EffectParticleSystem
                                    | ObjectKind::EffectEmitter
                                    | ObjectKind::EffectFireSimulation
                                    | ObjectKind::EffectFireEmitter
                            )
                        )
                    })
                    .map(|spec| (spec.operation, spec))
                    .collect()
            });
        SPECS.get(&operation).cloned()
    }

    /// Advance the effect clock by one frame (e.g. 1/60s) while paused at a Blueprint
    /// breakpoint, without unpausing the VM or firing host completion events.
    pub fn step_frame_while_paused(
        &mut self,
        session: &mut RunSession,
        delta_seconds: f64,
    ) -> Result<bool, String> {
        // A breakpoint can pause the VM between two host pumps. The session
        // owns this transition, including when the most recent gate was Running.
        self.synchronize_gate(session.state());
        if self.gate != RunState::Paused || delta_seconds <= 0.0 || !delta_seconds.is_finite() {
            return Ok(false);
        }
        Ok(self.advance_clocks(delta_seconds))
    }

    pub fn advance(
        &mut self,
        session: &mut RunSession,
        delta_seconds: f64,
    ) -> Result<bool, String> {
        if self.gate != RunState::Running || delta_seconds <= 0.0 {
            return Ok(false);
        }
        if !delta_seconds.is_finite() {
            return Err("特效运行时间必须为有限数".into());
        }
        let changed = self.advance_clocks(delta_seconds);
        self.pump_completions(session)?;
        Ok(changed)
    }

    fn advance_clocks(&mut self, delta_seconds: f64) -> bool {
        let mut changed = false;
        for record in self.owners.values_mut() {
            if !record.mounted
                || !record.playback.playing
                || record.playback.paused
                || record.playback.completed
            {
                continue;
            }
            let Some(effect) = &record.effect else {
                continue;
            };
            for sound in record.audio.values_mut() {
                sound.advance(delta_seconds, self.gate == RunState::Paused);
            }
            record.absolute_seconds += delta_seconds;
            record.playback.elapsed_seconds += delta_seconds;
            changed = true;
            let duration = f64::from(effect.duration_ticks) / f64::from(effect.tick_rate.max(1));
            if duration > 0.0 && record.playback.elapsed_seconds >= duration {
                match effect.play_mode {
                    PlayMode::Once => {
                        for sound in record.audio.values_mut() {
                            sound.stop();
                        }
                        record.playback.elapsed_seconds = duration;
                        record.playback.playing = false;
                        record.playback.completed = true;
                        record.completion_pending = record.instance.is_some();
                    }
                    PlayMode::Periodic => {
                        record.playback.elapsed_seconds %= duration;
                    }
                }
            }
        }
        changed
    }

    pub(crate) fn pump_completions(&mut self, session: &mut RunSession) -> Result<(), String> {
        if self.gate != RunState::Running {
            return Ok(());
        }
        for record in self.owners.values_mut().filter(|r| r.completion_pending) {
            let instance = record.instance.ok_or("特效完成事件缺少实例")?;
            // emit_host_event is all-or-nothing; a rejected group cannot have
            // delivered a partial event. Cancel any pending retry at reset/retire.
            match session.emit_host_event(instance, "effect.completed", None, Default::default()) {
                Ok(_) => record.completion_pending = false,
                Err(error)
                    if error.kind == cell_runtime::RuntimeErrorKind::Budget
                        && record.completion_retries < 4 =>
                {
                    record.completion_retries += 1;
                }
                Err(error) => {
                    return Err(format!("effect.completed 未交付 ({instance:?})：{error}"));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn bind_scene(
        &mut self,
        owner: OwnerHandle,
        scene: OwnerHandle,
        component: ProjectedComponentId,
        version: cell_3d::projection::ResourceVersion,
    ) -> Result<(), String> {
        let record = self.owners.get_mut(&owner).ok_or("特效运行宿主未准备")?;
        if owner.run != scene.run || record.scene.is_some() || record.mounted {
            return Err("特效挂载身份或阶段不合法".into());
        }
        record.scene = Some((scene, component, version));
        Ok(())
    }

    /// One transactional resample per changed Scene per VM turn. Continuous writes
    /// coalesce, but the owner-local birth history has already recorded each tick.
    pub(crate) fn flush_scene_controls(
        &mut self,
        scene_host: &mut crate::runtime_scene_host::RuntimeSceneHost,
    ) -> Result<(), String> {
        let mut batches = std::mem::take(&mut self.retiring);
        for (&owner, record) in self.owners.iter().filter(|(_, record)| record.scene_dirty) {
            let Some((scene, component, version)) = record.scene else {
                continue;
            };
            let (origin, controls) = self.sample_controls(owner)?;
            let control = crate::scene::scene_effects::SceneEffectControl {
                version,
                controls,
                origin,
                paused: record.playback.paused,
                scene_tick: 0.,
            };
            batches
                .entry(scene)
                .or_default()
                .insert(component, Some(control));
        }
        for (scene, controls) in batches {
            scene_host
                .apply_effect_controls(scene, controls)
                .map_err(|e| e.to_string())?;
        }
        for record in self.owners.values_mut() {
            record.scene_dirty = false;
        }
        Ok(())
    }

    fn resolve_target(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        arguments: &HostValues,
    ) -> Result<(&mut EffectOwnerRecord, RuntimeObjectHandle), String> {
        let target = match arguments.get("target") {
            Some(Value::Handle(RuntimeHandle::Object(handle))) => *handle,
            _ => return Err("特效宿主操作缺少有效目标句柄".into()),
        };
        if target.owner != scope.owner {
            return Err("特效操作无权访问其他实例".into());
        }
        Ok((self.resolve_owner(scope, call)?, target))
    }

    fn resolve_owner(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
    ) -> Result<&mut EffectOwnerRecord, String> {
        scope.validate()?;
        if scope.invocation != call.invocation {
            return Err("特效操作无权访问其他实例".into());
        }
        let record = self
            .owners
            .get_mut(&scope.owner)
            .ok_or_else(|| "特效目标所属运行宿主已失效".to_owned())?;
        if !record.mounted || record.instance != Some(scope.instance) {
            return Err("特效运行宿主尚未挂载或实例已失效".into());
        }
        Ok(record)
    }

    pub fn query(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String> {
        let (record, target) = self.resolve_target(scope, call, &arguments)?;
        if record.fire_simulations.contains_key(&target)
            || record.fire_emitters.contains_key(&target)
        {
            fire_properties::query(record, target, operation)
        } else {
            particle_properties::query(record, target, operation, &arguments)
        }
    }

    pub fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String> {
        let (record, target) = self.resolve_target(scope, call, &arguments)?;
        if operation.is_effect_audio() {
            record.sound_command(target, operation, &arguments)?;
            return Ok(HostValues::default());
        }
        match operation {
            HostOperation::EffectPlay => {
                if record.self_object != Some(target) {
                    return Err("目标句柄不是有效的特效实例".into());
                }
                if record.playback.completed {
                    record.reset();
                }
                record.playback.playing = true;
                record.playback.paused = false;
            }
            HostOperation::EffectPause => {
                if record.self_object != Some(target) {
                    return Err("目标句柄不是有效的特效实例".into());
                }
                record.playback.paused = true;
            }
            HostOperation::EffectStop => {
                if record.self_object != Some(target) {
                    return Err("目标句柄不是有效的特效实例".into());
                }
                record.playback.playing = false;
                record.reset();
            }
            HostOperation::EffectRestart => {
                if record.self_object != Some(target) {
                    return Err("目标句柄不是有效的特效实例".into());
                }
                record.playback.playing = true;
                record.reset();
            }
            HostOperation::EffectSetAnchorTransform => {
                let anchor_id = record
                    .anchors
                    .get(&target)
                    .cloned()
                    .ok_or_else(|| "目标句柄不是有效的特效锚点".to_owned())?;
                let translation = expect_vec3(&arguments, "translation")?;
                let rotation_euler_degrees = expect_vec3(&arguments, "rotation_euler_degrees")?;
                let scale = expect_vec3(&arguments, "scale")?;
                let rotation = math::core::quaternion_from_euler_xyz_f64(
                    rotation_euler_degrees.map(f64::to_radians),
                )
                .ok_or("特效锚点旋转无效")?;
                record
                    .controls
                    .set_anchor(
                        record.effect.as_ref().ok_or("特效资源未准备")?,
                        &anchor_id,
                        EffectTransform {
                            translation,
                            rotation,
                            scale,
                        },
                    )
                    .map_err(|e| e.to_string())?;
                record.playback.anchor_transforms.insert(
                    anchor_id,
                    EffectAnchorTransformOverride {
                        translation,
                        rotation_euler_degrees,
                        scale,
                    },
                );
            }
            HostOperation::EffectSetEmitterEnabled => {
                let emitter_id = record
                    .emitters
                    .get(&target)
                    .cloned()
                    .ok_or_else(|| "目标句柄不是有效的特效发射器".to_owned())?;
                let value = match arguments.get("value") {
                    Some(Value::Bool(value)) => *value,
                    _ => return Err("effect.set_emitter_enabled 需要布尔参数 value".into()),
                };
                record.emit(
                    &emitter_id,
                    value,
                    record.playback.emitter_rates[&emitter_id],
                )?;
                record.playback.emitter_enabled.insert(emitter_id, value);
            }
            HostOperation::EffectSetEmitterRate => {
                let emitter_id = record
                    .emitters
                    .get(&target)
                    .cloned()
                    .ok_or_else(|| "目标句柄不是有效的特效发射器".to_owned())?;
                let value = match arguments.get("value") {
                    Some(Value::Float(value)) if value.is_finite() && *value >= 0.0 => *value,
                    _ => return Err("effect.set_emitter_rate 需要非负有限浮点数 value".into()),
                };
                record.emit(
                    &emitter_id,
                    record.playback.emitter_enabled[&emitter_id],
                    value,
                )?;
                record.playback.emitter_rates.insert(emitter_id, value);
            }
            HostOperation::EffectSetEmitterSize | HostOperation::EffectSetEmitterTint => {
                let id = record
                    .emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的特效发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                match operation {
                    HostOperation::EffectSetEmitterSize => {
                        let Some(Value::Float(value)) = arguments.get("size_multiplier") else {
                            return Err(
                                "effect.set_emitter_size 需要浮点参数 size_multiplier".into()
                            );
                        };
                        record
                            .controls
                            .set_emitter_size(asset, id, *value)
                            .map_err(|e| e.to_string())?;
                    }
                    _ => {
                        let Some(Value::Color(tint)) = arguments.get("tint") else {
                            return Err(
                                "effect.set_emitter_tint 需要线性 RGBA 颜色参数 tint".into()
                            );
                        };
                        record
                            .controls
                            .set_emitter_tint(asset, id, *tint)
                            .map_err(|e| e.to_string())?;
                    }
                }
            }
            HostOperation::EffectSetEmitterSpeed => {
                let id = record
                    .emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的特效发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Float(value)) = arguments.get("value") else {
                    return Err("effect.set_emitter_speed 需要浮点参数 value".into());
                };
                record
                    .controls
                    .set_emitter_speed(asset, id, *value)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetEmitterVelocity => {
                let id = record
                    .emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的特效发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let velocity = expect_vec3(&arguments, "velocity")?;
                record
                    .controls
                    .set_emitter_velocity(asset, id, velocity)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetEmitterLifetime => {
                let id = record
                    .emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的特效发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Float(value)) = arguments.get("value") else {
                    return Err("effect.set_emitter_lifetime 需要浮点参数 value".into());
                };
                record
                    .controls
                    .set_emitter_lifetime(asset, id, *value)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetEmitterSizeValue => {
                let id = record
                    .emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的特效发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Float(value)) = arguments.get("value") else {
                    return Err("effect.set_emitter_size_value 需要浮点参数 value".into());
                };
                record
                    .controls
                    .set_emitter_size_value(asset, id, *value)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectEmitterBurst => {
                let id = record
                    .emitters
                    .get(&target)
                    .cloned()
                    .ok_or("目标句柄不是有效的特效发射器")?;
                let Some(Value::Int(count)) = arguments.get("count") else {
                    return Err("effect.emitter_burst 需要整数参数 count".into());
                };
                let count = u32::try_from(*count)
                    .map_err(|_| "effect.emitter_burst 参数 count 必须为非负整数".to_owned())?;
                let time = record.time()?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                record
                    .controls
                    .emitter_burst(asset, &id, time, count)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectEmitterClearOverrides => {
                let id = record
                    .emitters
                    .get(&target)
                    .cloned()
                    .ok_or("目标句柄不是有效的特效发射器")?;
                let time = record.time()?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                record
                    .controls
                    .clear_emitter_overrides(asset, &id, time)
                    .map_err(|e| e.to_string())?;
                if let Some(emitter) = asset.emitters().find(|e| e.id == id) {
                    record.playback.emitter_enabled.insert(id.clone(), true);
                    record
                        .playback
                        .emitter_rates
                        .insert(id, f64::from(emitter.rate_per_second));
                }
            }
            HostOperation::EffectSetParticleSystemEnabled => {
                let id = record
                    .particle_systems
                    .get(&target)
                    .ok_or("目标句柄不是有效的粒子系统")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Bool(value)) = arguments.get("value") else {
                    return Err("effect.set_particle_system_enabled 需要布尔参数 value".into());
                };
                record
                    .controls
                    .set_particle_system_enabled(asset, id, *value)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetParticleSystemTimeScale => {
                let id = record
                    .particle_systems
                    .get(&target)
                    .ok_or("目标句柄不是有效的粒子系统")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Float(value)) = arguments.get("value") else {
                    return Err("effect.set_particle_system_time_scale 需要浮点参数 value".into());
                };
                record
                    .controls
                    .set_particle_system_time_scale(asset, id, *value)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetParticleSystemWind => {
                let id = record
                    .particle_systems
                    .get(&target)
                    .ok_or("目标句柄不是有效的粒子系统")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let wind = expect_vec3(&arguments, "wind")?;
                record
                    .controls
                    .set_particle_system_wind(asset, id, wind)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectParticleSystemClearOverrides => {
                let id = record
                    .particle_systems
                    .get(&target)
                    .ok_or("目标句柄不是有效的粒子系统")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                record
                    .controls
                    .clear_particle_system_overrides(asset, id)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetAnchorPosition => {
                let anchor_id = record
                    .anchors
                    .get(&target)
                    .cloned()
                    .ok_or_else(|| "目标句柄不是有效的特效锚点".to_owned())?;
                let position = expect_vec3(&arguments, "position")?;
                record
                    .controls
                    .set_anchor_position(
                        record.effect.as_ref().ok_or("特效资源未准备")?,
                        &anchor_id,
                        position,
                    )
                    .map_err(|e| e.to_string())?;
                let entry = record
                    .playback
                    .anchor_transforms
                    .entry(anchor_id)
                    .or_insert(EffectAnchorTransformOverride {
                        translation: position,
                        rotation_euler_degrees: [0.0; 3],
                        scale: [1.0; 3],
                    });
                entry.translation = position;
            }
            HostOperation::EffectAnchorClearOverrides => {
                let anchor_id = record
                    .anchors
                    .get(&target)
                    .cloned()
                    .ok_or_else(|| "目标句柄不是有效的特效锚点".to_owned())?;
                record
                    .controls
                    .clear_anchor_overrides(
                        record.effect.as_ref().ok_or("特效资源未准备")?,
                        &anchor_id,
                    )
                    .map_err(|e| e.to_string())?;
                record.playback.anchor_transforms.remove(&anchor_id);
            }
            HostOperation::EffectSetFireSimulationEnabled => {
                let id = record
                    .fire_simulations
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火模拟")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Bool(value)) = arguments.get("value") else {
                    return Err("effect.set_fire_simulation_enabled 需要布尔参数 value".into());
                };
                record
                    .controls
                    .set_fire_simulation_enabled(asset, id, *value)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetFireSimulationWind => {
                let id = record
                    .fire_simulations
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火模拟")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let wind = expect_vec3(&arguments, "wind")?;
                record
                    .controls
                    .set_fire_simulation_wind(asset, id, wind)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetFireSimulationFlameColor
            | HostOperation::EffectSetFireSimulationSmokeColor => {
                let id = record
                    .fire_simulations
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火模拟")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Color([r, g, b, _])) = arguments.get("value") else {
                    return Err("烟火颜色需要颜色参数 value".into());
                };
                let color = [*r, *g, *b].map(f64::from);
                if operation == HostOperation::EffectSetFireSimulationFlameColor {
                    record
                        .controls
                        .set_fire_simulation_flame_color(asset, id, color)
                } else {
                    record
                        .controls
                        .set_fire_simulation_smoke_color(asset, id, color)
                }
                .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetFireSimulationBuoyancy
            | HostOperation::EffectSetFireSimulationVorticity
            | HostOperation::EffectSetFireSimulationDissipation
            | HostOperation::EffectSetFireSimulationIntensity
            | HostOperation::EffectSetFireSimulationBrightness
            | HostOperation::EffectSetFireSimulationLifespan
            | HostOperation::EffectSetFireSimulationCooling
            | HostOperation::EffectSetFireSimulationExpansionRate
            | HostOperation::EffectSetFireSimulationSmokeRate
            | HostOperation::EffectSetFireSimulationSmokeDensity => {
                let id = record
                    .fire_simulations
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火模拟")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Float(value)) = arguments.get("value") else {
                    return Err(format!("{} 需要浮点参数 value", operation.identifier()));
                };
                let controls = &mut record.controls;
                match operation {
                    HostOperation::EffectSetFireSimulationBuoyancy => {
                        controls.set_fire_simulation_buoyancy(asset, id, *value)
                    }
                    HostOperation::EffectSetFireSimulationVorticity => {
                        controls.set_fire_simulation_vorticity(asset, id, *value)
                    }
                    HostOperation::EffectSetFireSimulationDissipation => {
                        controls.set_fire_simulation_dissipation(asset, id, *value)
                    }
                    HostOperation::EffectSetFireSimulationIntensity => {
                        controls.set_fire_simulation_intensity(asset, id, *value)
                    }
                    HostOperation::EffectSetFireSimulationBrightness => {
                        controls.set_fire_simulation_brightness(asset, id, *value)
                    }
                    HostOperation::EffectSetFireSimulationLifespan => {
                        controls.set_fire_simulation_lifespan(asset, id, *value)
                    }
                    HostOperation::EffectSetFireSimulationCooling => {
                        controls.set_fire_simulation_cooling(asset, id, *value)
                    }
                    HostOperation::EffectSetFireSimulationExpansionRate => {
                        controls.set_fire_simulation_expansion_rate(asset, id, *value)
                    }
                    HostOperation::EffectSetFireSimulationSmokeRate => {
                        controls.set_fire_simulation_smoke_rate(asset, id, *value)
                    }
                    HostOperation::EffectSetFireSimulationSmokeDensity => {
                        controls.set_fire_simulation_smoke_density(asset, id, *value)
                    }
                    _ => unreachable!(),
                }
                .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectFireSimulationReset => {
                let id = record
                    .fire_simulations
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火模拟")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                record
                    .controls
                    .reset_fire_simulation(asset, id)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectFireSimulationClearOverrides => {
                let id = record
                    .fire_simulations
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火模拟")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                record
                    .controls
                    .clear_fire_simulation_overrides(asset, id)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetFireEmitterEnabled => {
                let (sys_id, obj_id) = record
                    .fire_emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Bool(value)) = arguments.get("value") else {
                    return Err("effect.set_fire_emitter_enabled 需要布尔参数 value".into());
                };
                record
                    .controls
                    .set_fire_emitter_enabled(asset, sys_id, obj_id, *value)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetFireEmitterTemperature => {
                let (sys_id, obj_id) = record
                    .fire_emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Float(value)) = arguments.get("value") else {
                    return Err("effect.set_fire_emitter_temperature 需要浮点参数 value".into());
                };
                record
                    .controls
                    .set_fire_emitter_temperature(asset, sys_id, obj_id, *value)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetFireEmitterFuelRate => {
                let (sys_id, obj_id) = record
                    .fire_emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Float(value)) = arguments.get("value") else {
                    return Err("effect.set_fire_emitter_fuel_rate 需要浮点参数 value".into());
                };
                record
                    .controls
                    .set_fire_emitter_fuel_rate(asset, sys_id, obj_id, *value)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetFireEmitterSmokeRate => {
                let (sys_id, obj_id) = record
                    .fire_emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let Some(Value::Float(value)) = arguments.get("value") else {
                    return Err("effect.set_fire_emitter_smoke_rate 需要浮点参数 value".into());
                };
                record
                    .controls
                    .set_fire_emitter_smoke_rate(asset, sys_id, obj_id, *value)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetFireEmitterVelocity => {
                let (sys_id, obj_id) = record
                    .fire_emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                let velocity = expect_vec3(&arguments, "velocity")?;
                record
                    .controls
                    .set_fire_emitter_velocity(asset, sys_id, obj_id, velocity)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectFireEmitterIgnite => {
                let (sys_id, obj_id) = record
                    .fire_emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                record
                    .controls
                    .ignite_fire_emitter(asset, sys_id, obj_id)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectFireEmitterExtinguish => {
                let (sys_id, obj_id) = record
                    .fire_emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                record
                    .controls
                    .extinguish_fire_emitter(asset, sys_id, obj_id)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectFireEmitterBurstFuel => {
                let (sys_id, obj_id) = record
                    .fire_emitters
                    .get(&target)
                    .cloned()
                    .ok_or("目标句柄不是有效的烟火发射器")?;
                let Some(Value::Float(amount)) = arguments.get("amount") else {
                    return Err("effect.fire_emitter_burst_fuel 需要浮点参数 amount".into());
                };
                let time = record.time()?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                record
                    .controls
                    .burst_fire_emitter_fuel(asset, &sys_id, &obj_id, time, *amount)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectFireEmitterClearOverrides => {
                let (sys_id, obj_id) = record
                    .fire_emitters
                    .get(&target)
                    .ok_or("目标句柄不是有效的烟火发射器")?;
                let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
                record
                    .controls
                    .clear_fire_emitter_overrides(asset, sys_id, obj_id)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::EffectSetFireSimulationHeatRate
            | HostOperation::EffectSetFireSimulationOpacity
            | HostOperation::EffectSetFireSimulationTemperature
            | HostOperation::EffectSetFireSimulationSootGlow
            | HostOperation::EffectSetFireSimulationScattering
            | HostOperation::EffectSetFireSimulationShadowDensity
            | HostOperation::EffectSetFireSimulationSmokeWeight
            | HostOperation::EffectSetFireSimulationDamping
            | HostOperation::EffectSetFireSimulationFuelEnabled
            | HostOperation::EffectSetFireSimulationIgnitionHeat
            | HostOperation::EffectSetFireSimulationBurnRate
            | HostOperation::EffectSetFireSimulationIlluminateScene
            | HostOperation::EffectSetFireEmitterPosition
            | HostOperation::EffectSetFireEmitterRotation
            | HostOperation::EffectSetFireEmitterRadius
            | HostOperation::EffectSetFireEmitterSize
            | HostOperation::EffectSetFireEmitterFlameRate
            | HostOperation::EffectSetFireEmitterPathProgress => {
                fire_properties::command(record, target, operation, &arguments)?
            }
            HostOperation::EffectSetEmitterPosition
            | HostOperation::EffectSetEmitterScale
            | HostOperation::EffectSetEmitterAcceleration
            | HostOperation::EffectSetEmitterConeDegrees
            | HostOperation::EffectSetEmitterPathRadius
            | HostOperation::EffectSetEmitterFriction
            | HostOperation::EffectSetEmitterRestitution
            | HostOperation::EffectSetEmitterCollisionResponse
            | HostOperation::EffectSetEmitterRotation
            | HostOperation::EffectSetEmitterIntensity => {
                particle_properties::command(record, target, operation, &arguments)?
            }
            _ => return Err("不支持的特效宿主操作".into()),
        }
        record.scene_dirty = record.scene.is_some();
        Ok(HostValues::new())
    }
}

fn expect_vec3(arguments: &HostValues, name: &str) -> Result<[f64; 3], String> {
    match arguments.get(name) {
        Some(Value::Vector(v)) if v.iter().all(|c| c.is_finite()) => Ok(*v),
        _ => Err(format!("特效宿主操作需要有限三维向量参数 {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ApplicationRun,
        application_runtime_host::ApplicationRuntimeHost,
        driver::AdvanceOptions,
        prepared::{PlayerResourceDirectory, PlayerRunAsset, RuntimeEntryPolicy},
    };
    use blueprint::{
        CompiledBindingRequirement, CompiledEntry, CompiledHandler, CompiledProgram,
        DefinitionSourceKey, EntryKey, FrozenResourceRef, Graph, Node, NodeKind, ResolvedBinding,
        ResourceKind, ResourceVersion, ValueType,
    };
    use cell_3d::effects::ops::ParticlePreset;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use std::time::Duration;

    #[test]
    fn standalone_effect_runs_ready_commands_completed_and_closed() {
        let mut ids = SequenceIdGenerator::new(91_000_000);
        let project = ids.generate::<db::ProjectId>();
        let asset_id = ids.generate::<db::AssetId>();
        let slot_id = ids.generate();
        let def_id = ids.generate();
        let key = RuntimeAssetKey {
            asset: asset_id,
            pinned: None,
        };
        let mut effect = ParticlePreset::Fountain.build("Runtime FX");
        effect.play_mode = PlayMode::Once;
        effect.duration_ticks = 60; // 0.5 s, valid 120 Hz analytical effect
        effect.systems[0]
            .particles_mut()
            .unwrap()
            .emitters
            .truncate(1);
        effect.emitter_mut(0).unwrap().window = [0, 30];
        effect.emitter_mut(0).unwrap().lifetime_ticks = [30, 30];
        effect.emitter_mut(0).unwrap().bursts.clear();
        let anchor_id = effect.anchors[0].id.clone();
        let emitter_id = effect.emitter(0).unwrap().id.clone();

        let endpoint_source = FrozenResourceRef {
            project: project.into_raw(),
            resource: asset_id.into_raw(),
            kind: ResourceKind::Effect,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [1; 32],
            },
        };
        let definition_source = DefinitionSourceKey {
            resource: endpoint_source,
            definition: def_id,
        };
        let binding_owner = BindingOwner {
            project: project.into_raw(),
            asset: asset_id.into_raw(),
            slot: slot_id,
        };

        let anchor_binding = ids.generate();
        let emitter_binding = ids.generate();
        let ready_var = ids.generate();
        let completed_var = ids.generate();
        let closed_var = ids.generate();

        let mut program = CompiledProgram::new(SourceOwner {
            project: project.into_raw(),
            resource: asset_id.into_raw(),
            definition: def_id,
        });
        program.definition_source = Some(definition_source);
        program.required_bindings.insert(
            anchor_binding,
            CompiledBindingRequirement::Local {
                object_kind: ObjectKind::EffectAnchor,
            },
        );
        program.required_bindings.insert(
            emitter_binding,
            CompiledBindingRequirement::Local {
                object_kind: ObjectKind::EffectEmitter,
            },
        );
        for spec in builtin_operation_specs() {
            if matches!(
                spec.operation,
                HostOperation::EffectSetAnchorTransform
                    | HostOperation::EffectSetEmitterEnabled
                    | HostOperation::EffectSetEmitterRate
            ) {
                program.required_specs.push(spec);
            }
        }
        program
            .variables
            .insert(ready_var, (ValueType::Int, Value::Int(0)));
        program
            .variables
            .insert(completed_var, (ValueType::Int, Value::Int(0)));
        program
            .variables
            .insert(closed_var, (ValueType::Int, Value::Int(0)));

        // Ready graph: set ready_var = 1, override emitter enabled = false, rate = 25.0, anchor translation = [1, 2, 3]
        let ready_graph_id = ids.generate();
        let ready_entry_key = EntryKey::Handler(ids.generate());
        let mut ready_graph = Graph::new();
        ready_graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        ready_graph.add_node(Node::new(
            "one",
            NodeKind::Const {
                value: Value::Int(1),
            },
        ));
        ready_graph.add_node(Node::new(
            "set_ready",
            NodeKind::SetVariable {
                variable: ready_var,
                ty: ValueType::Int,
            },
        ));
        ready_graph.add_node(Node::new(
            "anchor_ref",
            NodeKind::GetBinding {
                binding: anchor_binding,
                ty: ValueType::Handle,
            },
        ));
        ready_graph.add_node(Node::new(
            "emitter_ref",
            NodeKind::GetBinding {
                binding: emitter_binding,
                ty: ValueType::Handle,
            },
        ));
        ready_graph.add_node(Node::new(
            "trans",
            NodeKind::Const {
                value: Value::Vector([1.0, 2.0, 3.0]),
            },
        ));
        ready_graph.add_node(Node::new(
            "rot",
            NodeKind::Const {
                value: Value::Vector([0.0, 45.0, 0.0]),
            },
        ));
        ready_graph.add_node(Node::new(
            "scale",
            NodeKind::Const {
                value: Value::Vector([2.0, 2.0, 2.0]),
            },
        ));
        ready_graph.add_node(Node::new(
            "set_anchor",
            NodeKind::HostCommand {
                operation: HostOperation::EffectSetAnchorTransform,
                inputs: BTreeMap::from([
                    ("target".into(), ValueType::Handle),
                    ("translation".into(), ValueType::Vector),
                    ("rotation_euler_degrees".into(), ValueType::Vector),
                    ("scale".into(), ValueType::Vector),
                ]),
                outputs: BTreeMap::new(),
            },
        ));
        ready_graph.add_node(Node::new(
            "false_val",
            NodeKind::Const {
                value: Value::Bool(false),
            },
        ));
        ready_graph.add_node(Node::new(
            "set_enabled",
            NodeKind::HostCommand {
                operation: HostOperation::EffectSetEmitterEnabled,
                inputs: BTreeMap::from([
                    ("target".into(), ValueType::Handle),
                    ("value".into(), ValueType::Bool),
                ]),
                outputs: BTreeMap::new(),
            },
        ));
        ready_graph.add_node(Node::new(
            "rate_val",
            NodeKind::Const {
                value: Value::Float(25.0),
            },
        ));
        ready_graph.add_node(Node::new(
            "set_rate",
            NodeKind::HostCommand {
                operation: HostOperation::EffectSetEmitterRate,
                inputs: BTreeMap::from([
                    ("target".into(), ValueType::Handle),
                    ("value".into(), ValueType::Float),
                ]),
                outputs: BTreeMap::new(),
            },
        ));
        ready_graph
            .connect_execution("begin", "then", "set_ready")
            .unwrap();
        ready_graph
            .connect("one", "out", "set_ready", "value")
            .unwrap();
        ready_graph
            .connect_execution("set_ready", "then", "set_anchor")
            .unwrap();
        ready_graph
            .connect("anchor_ref", "out", "set_anchor", "target")
            .unwrap();
        ready_graph
            .connect("trans", "out", "set_anchor", "translation")
            .unwrap();
        ready_graph
            .connect("rot", "out", "set_anchor", "rotation_euler_degrees")
            .unwrap();
        ready_graph
            .connect("scale", "out", "set_anchor", "scale")
            .unwrap();
        ready_graph
            .connect_execution("set_anchor", "then", "set_enabled")
            .unwrap();
        ready_graph
            .connect("emitter_ref", "out", "set_enabled", "target")
            .unwrap();
        ready_graph
            .connect("false_val", "out", "set_enabled", "value")
            .unwrap();
        ready_graph
            .connect_execution("set_enabled", "then", "set_rate")
            .unwrap();
        ready_graph
            .connect("emitter_ref", "out", "set_rate", "target")
            .unwrap();
        ready_graph
            .connect("rate_val", "out", "set_rate", "value")
            .unwrap();
        program.graphs.insert(ready_graph_id, Arc::new(ready_graph));
        program.entries.insert(
            ready_entry_key,
            CompiledEntry {
                graph: ready_graph_id,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        program.startup.push(ready_entry_key);

        // Completed handler: set completed_var = 1
        let completed_graph_id = ids.generate();
        let completed_entry = EntryKey::Handler(ids.generate());
        let completed_event = ids.generate();
        let mut completed_graph = Graph::new();
        completed_graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        completed_graph.add_node(Node::new(
            "one",
            NodeKind::Const {
                value: Value::Int(1),
            },
        ));
        completed_graph.add_node(Node::new(
            "set_done",
            NodeKind::SetVariable {
                variable: completed_var,
                ty: ValueType::Int,
            },
        ));
        completed_graph
            .connect_execution("begin", "then", "set_done")
            .unwrap();
        completed_graph
            .connect("one", "out", "set_done", "value")
            .unwrap();
        program
            .graphs
            .insert(completed_graph_id, Arc::new(completed_graph));
        program.entries.insert(
            completed_entry,
            CompiledEntry {
                graph: completed_graph_id,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        program.event_schemas.insert(completed_event, vec![]);
        program.handlers.push(CompiledHandler {
            event: completed_event,
            entry: completed_entry,
            order: 0,
            host_event: "effect.completed".into(),
            target: None,
        });

        // Closed handler: set closed_var = 1
        let closed_graph_id = ids.generate();
        let closed_entry = EntryKey::Handler(ids.generate());
        let closed_event = ids.generate();
        let mut closed_graph = Graph::new();
        closed_graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        closed_graph.add_node(Node::new(
            "one",
            NodeKind::Const {
                value: Value::Int(1),
            },
        ));
        closed_graph.add_node(Node::new(
            "set_closed",
            NodeKind::SetVariable {
                variable: closed_var,
                ty: ValueType::Int,
            },
        ));
        closed_graph
            .connect_execution("begin", "then", "set_closed")
            .unwrap();
        closed_graph
            .connect("one", "out", "set_closed", "value")
            .unwrap();
        program
            .graphs
            .insert(closed_graph_id, Arc::new(closed_graph));
        program.entries.insert(
            closed_entry,
            CompiledEntry {
                graph: closed_graph_id,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        program.event_schemas.insert(closed_event, vec![]);
        program.handlers.push(CompiledHandler {
            event: closed_event,
            entry: closed_entry,
            order: 0,
            host_event: "effect.closed".into(),
            target: None,
        });

        let plan = blueprint::InstanceBindingPlan {
            binding_owner,
            endpoint_source,
            definition_source,
            bindings: BTreeMap::from([
                (
                    anchor_binding,
                    ResolvedBinding::Local(OwnerLocalSource {
                        owner: binding_owner,
                        kind: ObjectKind::EffectAnchor,
                        object: effect_anchor_object_id(asset_id.into_raw(), &anchor_id),
                    }),
                ),
                (
                    emitter_binding,
                    ResolvedBinding::Local(OwnerLocalSource {
                        owner: binding_owner,
                        kind: ObjectKind::EffectEmitter,
                        object: effect_emitter_object_id(asset_id.into_raw(), &emitter_id),
                    }),
                ),
            ]),
            initial_values: Default::default(),
            variable_bindings: Default::default(),
            imports: Default::default(),
        };

        let input = Arc::new(PreparedPlayerInput {
            published_content_id: None,
            installation: None,
            library_catalog: Arc::new(crate::functions::builtin::catalog().to_vec()),
            function_libraries: Arc::default(),
            sync_functions: Arc::default(),
            frozen: Arc::new(PlayerResourceDirectory {
                project,
                root: key,
                assets: BTreeMap::from([(
                    key,
                    PlayerRunAsset {
                        audio: None,
                        key,
                        path: db::AssetPath::new("Effects/Test.fx").unwrap(),
                        kind: db::AssetKind::Custom("cell.effect".into()),
                        fingerprint: db::BlobId::for_bytes(b"fx"),
                        source: Some(endpoint_source),
                        logical_bytes: 0,
                    },
                )]),
                floating: BTreeMap::from([(asset_id, key)]),
            }),
            entry: cell_resources::RuntimeEntryKind::Effect,
            entry_policy: RuntimeEntryPolicy::StandaloneEffect,
            programs: BTreeMap::from([(key, Arc::new(program))]),
            binding_plans: BTreeMap::from([(key, plan)]),
            resources: vec![endpoint_source],
            library_types: vec![],
            scenes: BTreeMap::new(),
            effects: BTreeMap::from([(key, Arc::new(effect))]),
            ui_documents: BTreeMap::new(),
            constructor_overrides: BTreeMap::new(),
            resource_retention: Vec::new(),
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            native_helper: None,
        });

        let ui = crate::ui::host::RuntimeUiHost::new(
            input.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
        let mut run = ApplicationRun::start(input, &mut host).unwrap();
        let owner = run.root_owner();
        let instance = run.root_instance().unwrap();

        let mut epochs = crate::functions::diagnostics::LibraryAdvanceDriver::default();
        assert!(
            !host
                .effect_host
                .sample_frame(owner)
                .unwrap()
                .particles
                .is_empty()
        );
        epochs.begin_frame();
        run.drive_frame(
            &mut host,
            Duration::ZERO,
            AdvanceOptions::default(),
            epochs.work_epoch(),
        )
        .unwrap();
        epochs.end_frame();
        assert!(
            host.effect_host
                .sample_frame(owner)
                .unwrap()
                .particles
                .is_empty()
        );
        epochs.begin_frame();
        run.drive_frame(
            &mut host,
            Duration::from_millis(600),
            AdvanceOptions::default(),
            epochs.work_epoch(),
        )
        .unwrap();
        epochs.end_frame();

        assert_eq!(
            run.session().variable(instance, ready_var).unwrap(),
            Value::Int(1)
        );
        assert_eq!(
            run.session().variable(instance, completed_var).unwrap(),
            Value::Int(1)
        );
        let state = host.effect_host.playback_state(owner).unwrap();
        assert!(state.completed);
        assert!(!state.playing);
        assert_eq!(state.emitter_enabled.get(&emitter_id), Some(&false));
        assert_eq!(state.emitter_rates.get(&emitter_id), Some(&25.0));
        assert_eq!(
            state.anchor_transforms.get(&anchor_id).unwrap().translation,
            [1.0, 2.0, 3.0]
        );

        let report = run.session_mut().close_owner(owner, &mut host).unwrap();
        assert_eq!(report.handlers, 1);
        assert_eq!(report.faults, 0);
        assert!(host.effect_host.playback_state(owner).is_none());
    }
}

#[cfg(test)]
mod scene_tests;
