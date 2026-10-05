//! Explicit editor audition. Its temporary playback never executes author Blueprint or writes Project.
use crate::audio_device::{SharedAudioDevice, source_config};
use cell_3d::{
    document::{SceneComponentId, SceneComponentKind},
    projection::{ProjectedEntityId, ResourceVersion},
};
use cell_audio::{ListenerPose, OwnerKey, SourceKey};
use scene_editor::SceneResourceSnapshot;
type Version = (
    db::ProjectId,
    db::AssetId,
    cell_project::ProjectRevision,
    u64,
    SceneComponentId,
);
#[derive(Default)]
pub(crate) struct AudioPreview {
    target: Option<(Version, OwnerKey, SourceKey)>,
}
impl AudioPreview {
    pub(crate) fn start(
        &mut self,
        device: &SharedAudioDevice,
        snapshot: &SceneResourceSnapshot,
        component: SceneComponentId,
        listener: ListenerPose,
    ) -> Result<(), String> {
        let version = (
            snapshot.project,
            snapshot.scene_asset,
            snapshot.project_revision,
            snapshot.author_revision,
            component,
        );
        if self
            .target
            .as_ref()
            .is_some_and(|(old, _, _)| *old == version)
        {
            let key = self.target.as_ref().unwrap().2;
            let mut device = device.borrow_mut();
            let engine = device.engine()?;
            engine.unlock()?;
            engine.set_run_paused(false);
            engine.set_listener_enabled(true);
            engine.set_listener(listener)?;
            return engine.play(key, false).map(|_| ());
        }
        self.retire(device);
        let stored = snapshot
            .scene
            .components
            .get(&component)
            .ok_or("声音源已不存在")?;
        let SceneComponentKind::AudioSource(source) = &stored.kind else {
            return Err("所选组件不是声音源".into());
        };
        if !source.enabled {
            return Err("声音源已禁用".into());
        }
        let clip = source.clip.ok_or("请先选择声音资源")?;
        let resource = match clip.revision {
            Some(revision) => ResourceVersion {
                asset: clip.asset,
                revision,
            },
            None => *snapshot
                .current_versions
                .get(&clip.asset)
                .ok_or("声音资源尚未加载")?,
        };
        let bytes = snapshot
            .audios
            .get(&resource)
            .ok_or("声音资源未获授权或尚未加载")?;
        let clip = cell_audio::decode_clip(bytes.clone())?;
        let entity = snapshot
            .projection
            .entities
            .iter()
            .find(|e| e.id == ProjectedEntityId::Author(stored.entity) && e.active)
            .ok_or("声音源实体未启用或尚未呈现")?;
        let mut config = source_config(source);
        config.autoplay = false;
        let mut device = device.borrow_mut();
        let owner = OwnerKey(device.identity()?);
        let key = SourceKey(device.identity()?);
        let engine = device.engine()?;
        engine.unlock()?;
        engine.set_run_paused(false);
        engine.set_listener_enabled(true);
        engine.set_listener(listener)?;
        engine.install_source(key, owner, config, clip, entity.world.columns()[3])?;
        if let Err(error) = engine.mount_owner(owner) {
            engine.retire_owner(owner);
            return Err(error);
        }
        self.target = Some((version, owner, key));
        engine.play(key, false).map(|_| ())
    }
    pub(crate) fn stop(&mut self, device: &SharedAudioDevice) {
        self.retire(device);
    }
    pub(crate) fn retire(&mut self, device: &SharedAudioDevice) {
        if let Some((_, owner, _)) = self.target.take() {
            if let Some(engine) = device.borrow_mut().existing() {
                engine.retire_owner(owner);
            }
        }
    }
    pub(crate) fn tick(
        &mut self,
        device: &SharedAudioDevice,
        current: Option<Version>,
        listener: Option<ListenerPose>,
    ) -> bool {
        if self
            .target
            .as_ref()
            .is_some_and(|(old, _, _)| Some(*old) != current)
        {
            self.retire(device);
            return false;
        }
        let mut finished = false;
        if self.target.is_some()
            && let Some(engine) = device.borrow_mut().existing()
        {
            if let Some(listener) = listener {
                engine.set_listener_enabled(true);
                let _ = engine.set_listener(listener);
            }
            let key = self.target.unwrap().2;
            finished = engine.poll_events().iter().any(|event| event.key == key);
        }
        if finished {
            self.retire(device);
        }
        finished
    }
    pub(crate) fn needs_frame(&self, device: &SharedAudioDevice) -> bool {
        self.target.is_some_and(|(_, _, key)| {
            device
                .borrow_mut()
                .existing()
                .is_some_and(|engine| engine.is_playing(key))
        })
    }
    pub(crate) fn component(&self) -> Option<SceneComponentId> {
        self.target.map(|t| t.0.4)
    }
}
