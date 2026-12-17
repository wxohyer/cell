//! Frozen component bindings to the shared audio device. The VM remains on the main thread.
use super::*;
use crate::audio_device::{AudioDevice, SharedAudioDevice, listener_pose, source_config};
use cell_audio::{AudioClip, EndReason, ListenerPose, OwnerKey, PlaybackEvent, SourceKey};

struct Slot {
    local: LocalSource,
    entity: ProjectedEntityId,
    key: Option<SourceKey>,
    active: bool,
    autoplay: bool,
    enabled: bool,
    pending_autoplay: bool,
}
pub(super) struct AudioState {
    pub(super) device: SharedAudioDevice,
    owners: BTreeMap<OwnerHandle, OwnerKey>,
    sources: BTreeMap<(OwnerHandle, ProjectedComponentId), Slot>,
    clips: BTreeMap<ResourceVersion, std::sync::Weak<AudioClip>>,
    pending: VecDeque<(OwnerHandle, LocalSource, PlaybackEvent)>,
    fallback: Option<ListenerPose>,
}
impl Default for AudioState {
    fn default() -> Self {
        Self {
            device: AudioDevice::shared(),
            owners: BTreeMap::new(),
            sources: BTreeMap::new(),
            clips: BTreeMap::new(),
            pending: VecDeque::new(),
            fallback: None,
        }
    }
}
impl RuntimeSceneHost {
    pub(crate) fn audio_device(&self) -> SharedAudioDevice {
        self.audio.device.clone()
    }
    pub fn set_audio_device(&mut self, device: SharedAudioDevice) {
        debug_assert!(self.audio.owners.is_empty());
        self.audio.device = device;
    }
    pub fn set_audio_listener_fallback(&mut self, pose: ListenerPose) {
        self.audio.fallback = Some(pose);
    }
    fn audio_listener(&self) -> Result<Option<ListenerPose>> {
        let Some(owner) = self.active else {
            return Ok(self.audio.fallback);
        };
        let state = self.state(owner)?;
        let scene = &state.source().scene;
        if let Some(id) = scene.main_audio_listener {
            let stored = scene
                .components
                .get(&id)
                .ok_or(RuntimeSceneHostError::InvalidHandle)?;
            let SceneComponentKind::AudioListener(listener) = stored.kind else {
                return Err(RuntimeSceneHostError::InvalidHandle);
            };
            if !listener.enabled {
                return Ok(None);
            }
            let Some(entity) = state
                .projection()
                .entities
                .iter()
                .find(|e| e.id == ProjectedEntityId::Author(stored.entity) && e.active)
            else {
                return Ok(None);
            };
            return listener_pose(entity.world).map(Some).map_err(runtime);
        }
        if scene.main_camera.is_some() {
            let camera = crate::scene::camera::resolve_main_camera(scene, state.projection())
                .map_err(runtime)?
                .ok_or(RuntimeSceneHostError::NotReady)?;
            let pose = crate::scene::camera::authored_pose(camera, math::Vec2::new(512., 512.))
                .map_err(runtime)?;
            return Ok(Some(ListenerPose {
                position: pose.eye,
                right: pose.right,
            }));
        }
        Ok(self.audio.fallback)
    }
    pub(super) fn install_owner_audio(&mut self, owner: OwnerHandle) -> Result<()> {
        if self.audio.owners.contains_key(&owner) {
            return Ok(());
        }
        let record = self
            .records
            .get(&owner)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        let document = if record.state.is_none() {
            &record
                .prepared
                .source
                .resources
                .prefabs
                .get(&record.key.asset)
                .ok_or(RuntimeSceneHostError::InvalidHandle)?
                .document
                .scene
        } else {
            &record.prepared.source.scene
        };
        let source = self.state(record.model_owner)?.source().clone();
        let entities = self
            .state(record.model_owner)?
            .projection()
            .entities
            .clone();
        let count = record
            .targets
            .values()
            .filter(|target| matches!(target, Target::AudioSource(_)))
            .count();
        if self
            .audio
            .sources
            .len()
            .checked_add(count)
            .is_none_or(|n| n > 256)
        {
            return Err(RuntimeSceneHostError::Budget);
        }
        let mut retained = self
            .audio
            .clips
            .iter()
            .filter_map(|(version, clip)| {
                clip.upgrade()
                    .map(|clip| (*version, clip.metadata.decoded_bytes))
            })
            .collect::<BTreeMap<_, _>>();
        let mut plans = Vec::new();
        for (local, target) in &record.targets {
            let Target::AudioSource(target) = target else {
                continue;
            };
            let stored = document
                .components
                .get(&SceneComponentId::from_raw(local.object))
                .ok_or(RuntimeSceneHostError::InvalidHandle)?;
            let SceneComponentKind::AudioSource(config) = &stored.kind else {
                return Err(RuntimeSceneHostError::InvalidHandle);
            };
            let entity = match target {
                ProjectedComponentId::Author(_) => ProjectedEntityId::Author(stored.entity),
                ProjectedComponentId::Prefab { instance, .. } => ProjectedEntityId::Prefab {
                    instance: *instance,
                    entity: stored.entity,
                },
            };
            let projected = entities
                .iter()
                .find(|e| e.id == entity)
                .ok_or(RuntimeSceneHostError::NotReady)?;
            let clip = if let Some(reference) = config.clip {
                let version = match reference.revision {
                    Some(revision) => ResourceVersion {
                        asset: reference.asset,
                        revision,
                    },
                    None => *source
                        .current_versions
                        .get(&reference.asset)
                        .ok_or(RuntimeSceneHostError::NotReady)?,
                };
                let bytes = source
                    .audios
                    .get(&version)
                    .ok_or(RuntimeSceneHostError::NotReady)?
                    .clone();
                let clip = match self
                    .audio
                    .clips
                    .get(&version)
                    .and_then(std::sync::Weak::upgrade)
                {
                    Some(clip) => clip,
                    None => {
                        let clip = cell_audio::decode_clip(bytes).map_err(preparation)?;
                        self.audio.clips.insert(version, Arc::downgrade(&clip));
                        clip
                    }
                };
                retained.insert(version, clip.metadata.decoded_bytes);
                if retained.values().sum::<usize>() > 256 * 1024 * 1024 {
                    return Err(RuntimeSceneHostError::Budget);
                }
                Some(clip)
            } else {
                None
            };
            plans.push((
                *local,
                *target,
                entity,
                projected.active,
                projected.world.columns()[3],
                config.clone(),
                clip,
            ));
        }
        if plans.is_empty() {
            return Ok(());
        }
        let mut device = self.audio.device.borrow_mut();
        let id = OwnerKey(device.identity().map_err(runtime)?);
        let mut installed = Vec::new();
        for (local, target, entity, active, position, config, clip) in plans {
            let key = if let Some(clip) = clip {
                let key = SourceKey(device.identity().map_err(runtime)?);
                let mut runtime_config = source_config(&config);
                runtime_config.autoplay &= active;
                let engine = device.engine().map_err(runtime)?;
                if let Err(error) = engine.install_source(key, id, runtime_config, clip, position) {
                    engine.retire_owner(id);
                    return Err(runtime(error));
                }
                Some(key)
            } else {
                None
            };
            installed.push((
                (owner, target),
                Slot {
                    local,
                    entity,
                    key,
                    active,
                    autoplay: config.autoplay,
                    enabled: config.enabled,
                    pending_autoplay: false,
                },
            ));
        }
        self.audio.owners.insert(owner, id);
        self.audio.sources.extend(installed);
        Ok(())
    }
    pub(super) fn activate_owner_audio(&mut self, owner: OwnerHandle) {
        let Some(id) = self.audio.owners.get(&owner).copied() else {
            return;
        };
        let listener = self.audio_listener();
        let mut error = None;
        {
            let mut device = self.audio.device.borrow_mut();
            if let Some(engine) = device.existing() {
                match listener {
                    Ok(Some(pose)) => {
                        engine.set_listener_enabled(true);
                        if let Err(e) = engine.set_listener(pose) {
                            error = Some(e);
                        }
                    }
                    Ok(None) => {
                        engine.set_listener_enabled(false);
                    }
                    Err(e) => {
                        engine.set_listener_enabled(false);
                        error = Some(e.to_string());
                    }
                }
                engine.set_run_paused(self.paused);
                if let Err(e) = engine.mount_owner(id) {
                    error = Some(e);
                }
            }
        }
        if let Some(error) = error {
            self.diagnose(error);
        }
    }
    pub(super) fn activate_audio_tree(&mut self, owner: OwnerHandle) {
        let mut stack = vec![owner];
        while let Some(owner) = stack.pop() {
            self.activate_owner_audio(owner);
            stack.extend(
                self.owners
                    .iter()
                    .filter_map(|(child, meta)| (meta.parent == Some(owner)).then_some(*child)),
            );
        }
    }
    pub(super) fn retire_owner_audio(&mut self, owner: OwnerHandle) {
        if let Some(id) = self.audio.owners.remove(&owner)
            && let Some(engine) = self.audio.device.borrow_mut().existing()
        {
            engine.retire_owner(id);
        }
        self.audio
            .sources
            .retain(|(identity, _), _| *identity != owner);
        self.audio
            .pending
            .retain(|(identity, _, _)| *identity != owner);
        self.audio.clips.retain(|_, clip| clip.strong_count() != 0);
    }
    fn audio_source_pose(
        &self,
        owner: OwnerHandle,
        target: ProjectedComponentId,
    ) -> Result<(bool, [f64; 3])> {
        let slot = self
            .audio
            .sources
            .get(&(owner, target))
            .ok_or(RuntimeSceneHostError::NotReady)?;
        let record = self
            .records
            .get(&owner)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        let entity = self
            .state(record.model_owner)?
            .projection()
            .entities
            .iter()
            .find(|entity| entity.id == slot.entity)
            .ok_or(RuntimeSceneHostError::NotReady)?;
        Ok((slot.enabled && entity.active, entity.world.columns()[3]))
    }
    pub(super) fn audio_query(
        &mut self,
        scope: &InvocationScope,
        operation: HostOperation,
        args: &HostValues,
    ) -> Result<HostValues> {
        let (_, target) = self.object_target(scope, &args["target"], ObjectKind::AudioSource)?;
        let Target::AudioSource(target) = target else {
            return Err(RuntimeSceneHostError::InvalidHandle);
        };
        if operation == HostOperation::AudioGetPosition {
            let position = self
                .audio
                .sources
                .get(&(scope.owner, target))
                .and_then(|slot| slot.key)
                .and_then(|key| {
                    self.audio
                        .device
                        .borrow_mut()
                        .existing()
                        .and_then(|engine| engine.continuous_position(key))
                });
            let active = self.audio_source_pose(scope.owner, target)?.0;
            return Ok(BTreeMap::from([
                (
                    "seconds".into(),
                    Value::Float(position.map_or(0.0, |p| p.0)),
                ),
                ("valid".into(), Value::Bool(position.is_some())),
                (
                    "playing".into(),
                    Value::Bool(active && position.is_some_and(|p| p.1)),
                ),
            ]));
        }
        let playing = self
            .audio
            .sources
            .get(&(scope.owner, target))
            .filter(|_| {
                self.audio_source_pose(scope.owner, target)
                    .is_ok_and(|(active, _)| active)
            })
            .and_then(|s| s.key)
            .is_some_and(|key| {
                self.audio
                    .device
                    .borrow_mut()
                    .existing()
                    .is_some_and(|e| e.is_playing(key))
            });
        Ok(BTreeMap::from([("value".into(), Value::Bool(playing))]))
    }
    pub(super) fn audio_command(
        &mut self,
        scope: &InvocationScope,
        operation: HostOperation,
        args: &HostValues,
    ) -> Result<HostValues> {
        let (_, target) = self.object_target(scope, &args["target"], ObjectKind::AudioSource)?;
        let Target::AudioSource(target) = target else {
            return Err(RuntimeSceneHostError::InvalidHandle);
        };
        // Earlier Scene setters in this VM tick already changed the frozen runtime
        // projection. Playback must use that position/activity before the next pump.
        let (active, position) = self.audio_source_pose(scope.owner, target)?;
        if !active
            && matches!(
                operation,
                HostOperation::AudioPlay
                    | HostOperation::AudioPlayOneShot
                    | HostOperation::AudioResume
            )
        {
            return Err(runtime("声音源未启用"));
        }
        let key = self
            .audio
            .sources
            .get(&(scope.owner, target))
            .and_then(|slot| slot.key)
            .ok_or_else(|| runtime("声音源没有绑定可播放的资源"))?;
        let listener = self.audio_listener().ok().flatten();
        let mut device = self.audio.device.borrow_mut();
        let engine = device.existing().ok_or(RuntimeSceneHostError::NotReady)?;
        engine.set_listener_enabled(listener.is_some());
        if let Some(pose) = listener {
            engine.set_listener(pose).map_err(runtime)?;
        }
        engine.set_source_position(key, position).map_err(runtime)?;
        if operation == HostOperation::AudioStop {
            let slot = self.audio.sources.get_mut(&(scope.owner, target)).unwrap();
            slot.active = active;
            slot.pending_autoplay = false;
        }
        let mut result = HostValues::new();
        match operation {
            HostOperation::AudioPlay | HostOperation::AudioPlayOneShot => {
                let serial = engine
                    .play(key, operation == HostOperation::AudioPlayOneShot)
                    .map_err(runtime)?;
                result.insert(
                    "serial".into(),
                    Value::Int(i64::try_from(serial).map_err(|_| RuntimeSceneHostError::Budget)?),
                );
            }
            HostOperation::AudioPause => engine.pause(key).map_err(runtime)?,
            HostOperation::AudioResume => engine.resume(key).map_err(runtime)?,
            HostOperation::AudioStop => engine.stop(key).map_err(runtime)?,
            HostOperation::AudioSeek => {
                engine.seek(key, number(&args["time"])?).map_err(runtime)?
            }
            HostOperation::AudioSetVolume => engine
                .set_volume(key, number(&args["value"])?)
                .map_err(runtime)?,
            HostOperation::AudioSetPitch => engine
                .set_pitch(key, number(&args["value"])?)
                .map_err(runtime)?,
            HostOperation::AudioFade => engine
                .fade(key, number(&args["value"])?, number(&args["duration"])?)
                .map_err(runtime)?,
            _ => return Err(RuntimeSceneHostError::Unsupported),
        }
        Ok(result)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn observe_audio(&self) -> serde_json::Value {
        let mut device = self.audio.device.borrow_mut();
        let status = device
            .existing()
            .map(|engine| format!("{:?}", engine.device_status()));
        let sources = self.audio.sources.iter().map(|((owner, target), slot)| {
            let position = self.records.get(owner).and_then(|record| self.state(record.model_owner).ok())
                .and_then(|state| state.projection().entities.iter().find(|entity| entity.id == slot.entity))
                .map(|entity| entity.world.columns()[3]);
            let playing = slot.key.is_some_and(|key| device.existing().is_some_and(|engine| engine.is_playing(key)));
            let cursor = slot.key.and_then(|key| device.existing().and_then(|engine| engine.playback_position(key)));
            serde_json::json!({"owner":serde_json::json!({"run":owner.run,"owner":owner.owner,"generation":owner.generation}), "component":format!("{target:?}"), "active":slot.active, "enabled":slot.enabled, "bound":slot.key.is_some(), "playing":playing, "cursor_seconds":cursor, "world_position":position})
        }).collect::<Vec<_>>();
        serde_json::json!({"device":status, "listener_available":self.audio_listener().ok().flatten().is_some(), "sources":sources})
    }
    pub fn pump_audio(
        &mut self,
        session: &mut RunSession,
        effect_audio_active: bool,
    ) -> Result<()> {
        if self.audio.sources.is_empty() && !effect_audio_active {
            return Ok(());
        }
        let listener = match self.audio_listener() {
            Ok(pose) => pose,
            Err(error) => {
                self.diagnose(error.to_string());
                None
            }
        };
        let updates = self
            .audio
            .sources
            .iter()
            .filter_map(|((owner, target), slot)| {
                let record = self.records.get(owner)?;
                let projected = self
                    .state(record.model_owner)
                    .ok()?
                    .projection()
                    .entities
                    .iter()
                    .find(|e| e.id == slot.entity)?;
                Some((
                    *owner,
                    *target,
                    slot.key,
                    projected.active,
                    projected.world.columns()[3],
                ))
            })
            .collect::<Vec<_>>();
        let events = {
            let mut device = self.audio.device.borrow_mut();
            let Some(engine) = device.existing() else {
                return Ok(());
            };
            if let cell_audio::DeviceStatus::Failed(error) = engine.device_status() {
                return Err(runtime(format!("声音输出设备失败：{error}")));
            }
            engine.set_run_paused(session.observe().state != RunState::Running);
            engine.set_listener_enabled(listener.is_some());
            if let Some(listener) = listener {
                engine.set_listener(listener).map_err(runtime)?;
            }
            for (owner, target, key, active, position) in updates {
                let slot = self.audio.sources.get_mut(&(owner, target)).unwrap();
                if let Some(key) = key {
                    engine.set_source_position(key, position).map_err(runtime)?;
                    if slot.active && !active {
                        engine.stop(key).map_err(runtime)?;
                        slot.pending_autoplay = false;
                    }
                    if !slot.active && active && slot.autoplay && slot.enabled {
                        slot.pending_autoplay = true;
                    }
                    if slot.pending_autoplay
                        && active
                        && session.observe().state == RunState::Running
                    {
                        match engine.play(key, false) {
                            Ok(_) => slot.pending_autoplay = false,
                            Err(_)
                                if engine.device_status() == cell_audio::DeviceStatus::Locked => {}
                            Err(error) => return Err(runtime(error)),
                        }
                    }
                }
                slot.active = active;
            }
            engine.poll_events()
        };
        for event in events {
            if let Some(((owner, _), slot)) = self
                .audio
                .sources
                .iter()
                .find(|(_, slot)| slot.key == Some(event.key))
            {
                if self.audio.pending.len() >= 256 {
                    return Err(RuntimeSceneHostError::Budget);
                }
                self.audio.pending.push_back((*owner, slot.local, event));
                if let Some(instance) = self.records.get(owner).and_then(|r| r.instance) {
                    session.invalidate_host_state(instance).map_err(runtime)?;
                }
            }
        }
        while let Some((owner, target, event)) = self.audio.pending.front().copied() {
            let Some(instance) = self
                .records
                .get(&owner)
                .filter(|r| r.mounted)
                .and_then(|r| r.instance)
            else {
                self.audio.pending.pop_front();
                continue;
            };
            let routes = session
                .host_event_routes(instance, "audio.ended", Some(target))
                .map_err(runtime)?;
            let mut values = NamedValues::new();
            let reason = match event.reason {
                EndReason::Natural => "finished",
                EndReason::Stopped => "stopped",
                EndReason::Replaced => "replaced",
                EndReason::Stolen => "stolen",
            };
            for route in routes {
                for parameter in route.parameters {
                    let value = match parameter.name.as_str() {
                        "serial" => Value::Int(
                            i64::try_from(event.serial)
                                .map_err(|_| RuntimeSceneHostError::Budget)?,
                        ),
                        "reason" => Value::Text(reason.into()),
                        _ => return Err(RuntimeSceneHostError::InvalidValue),
                    };
                    values.insert(
                        parameter.id,
                        value
                            .cast_to(&parameter.ty)
                            .ok_or(RuntimeSceneHostError::InvalidValue)?,
                    );
                }
            }
            session
                .emit_host_event(instance, "audio.ended", Some(target), values)
                .map_err(runtime)?;
            self.audio.pending.pop_front();
        }
        Ok(())
    }
}
