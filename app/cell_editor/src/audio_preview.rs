//! Explicit editor audition. Its temporary playback never executes author Blueprint or writes Project.
mod timeline;
use crate::audio_device::{SharedAudioDevice, source_config};
use cell_3d::{
    document::{SceneComponentId, SceneComponentKind},
    projection::{ProjectedEntityId, ResourceVersion},
};
use cell_audio::{ListenerPose, OwnerKey, SourceKey};
use scene_editor::SceneResourceSnapshot;
pub(crate) type SceneVersion = (
    db::ProjectId,
    db::AssetId,
    cell_project::ProjectRevision,
    u64,
    SceneComponentId,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct AssetVersion {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub pinned: Option<db::AssetRevisionId>,
    pub revision: cell_project::ProjectRevision,
    pub binding: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Version {
    Scene(SceneVersion),
    Asset(AssetVersion),
    Audition(AssetVersion),
    Effect(eui::WidgetId),
}

#[derive(Default)]
pub(crate) struct AudioPreview {
    target: Option<(Version, OwnerKey, SourceKey)>,
    timeline: timeline::Transport,
    device_deadline: Option<web_time::Instant>,
}
impl AudioPreview {
    pub(crate) fn start(
        &mut self,
        device: &SharedAudioDevice,
        snapshot: &SceneResourceSnapshot,
        component: SceneComponentId,
        listener: ListenerPose,
    ) -> Result<(), String> {
        let version = Version::Scene((
            snapshot.project,
            snapshot.scene_asset,
            snapshot.project_revision,
            snapshot.author_revision,
            component,
        ));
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
        self.start_clip(
            device,
            version,
            config,
            clip,
            entity.world.columns()[3],
            listener,
        )
    }

    pub(crate) fn start_asset(
        &mut self,
        device: &SharedAudioDevice,
        version: AssetVersion,
        clip: std::sync::Arc<cell_audio::AudioClip>,
    ) -> Result<(), String> {
        self.retire(device);
        self.start_clip(
            device,
            Version::Asset(version),
            cell_audio::SourceConfig {
                spatial_mode: cell_audio::AudioSpatialMode::TwoD,
                max_voices: 1,
                ..Default::default()
            },
            clip,
            [0.; 3],
            ListenerPose::default(),
        )
    }

    pub(crate) fn auditioning_effect(&self) -> bool {
        matches!(self.target, Some((Version::Audition(_), _, _)))
    }

    pub(crate) fn audition_effect(
        &mut self,
        device: &SharedAudioDevice,
        version: AssetVersion,
        clip: std::sync::Arc<cell_audio::AudioClip>,
        volume: f32,
        looping: bool,
    ) -> Result<(), String> {
        self.retire(device);
        self.start_clip(
            device,
            Version::Audition(version),
            cell_audio::SourceConfig {
                spatial_mode: cell_audio::AudioSpatialMode::TwoD,
                volume: volume.into(),
                looping,
                max_voices: 1,
                ..Default::default()
            },
            clip,
            [0.; 3],
            ListenerPose::default(),
        )
    }

    fn start_clip(
        &mut self,
        device: &SharedAudioDevice,
        version: Version,
        config: cell_audio::SourceConfig,
        clip: std::sync::Arc<cell_audio::AudioClip>,
        position: [f64; 3],
        listener: ListenerPose,
    ) -> Result<(), String> {
        let mut device = device.borrow_mut();
        let owner = OwnerKey(device.identity()?);
        let key = SourceKey(device.identity()?);
        let engine = device.engine()?;
        engine.unlock()?;
        engine.set_run_paused(false);
        engine.set_listener_enabled(true);
        engine.set_listener(listener)?;
        engine.install_source(key, owner, config, clip, position)?;
        if let Err(error) = engine.mount_owner(owner) {
            engine.retire_owner(owner);
            return Err(error);
        }
        if matches!(version, Version::Effect(_))
            && let Err(error) = engine.seek(key, self.timeline.seconds)
        {
            engine.retire_owner(owner);
            return Err(error);
        }
        if matches!(
            version,
            Version::Asset(_) | Version::Audition(_) | Version::Effect(_)
        ) && engine.device_status() == cell_audio::DeviceStatus::Locked
        {
            // WebAudio may finish resuming after the click handler returns.
            self.device_deadline =
                Some(web_time::Instant::now() + std::time::Duration::from_secs(2));
        } else if let Err(error) = engine.play(key, false) {
            engine.retire_owner(owner);
            return Err(error);
        }
        self.target = Some((version, owner, key));
        Ok(())
    }
    pub(crate) fn stop(&mut self, device: &SharedAudioDevice) {
        self.retire(device);
    }
    pub(crate) fn retire(&mut self, device: &SharedAudioDevice) {
        self.device_deadline = None;
        if let Some((_, owner, _)) = self.target.take()
            && let Some(engine) = device.borrow_mut().existing()
        {
            engine.retire_owner(owner);
        }
    }
    pub(crate) fn tick(
        &mut self,
        device: &SharedAudioDevice,
        scene: Option<SceneVersion>,
        asset: Option<AssetVersion>,
        effect: Option<eui::WidgetId>,
        listener: Option<ListenerPose>,
    ) -> Result<bool, String> {
        if self.target.as_ref().is_some_and(|(old, _, _)| match old {
            Version::Scene(version) => Some(*version) != scene,
            Version::Asset(version) => Some(*version) != asset,
            Version::Audition(_) => effect.is_none(),
            Version::Effect(view) => Some(*view) != effect,
        }) {
            self.retire(device);
            return Ok(false);
        }
        let mut finished = false;
        let mut start_error = None;
        if let Some((version, _, key)) = self.target
            && let Some(engine) = device.borrow_mut().existing()
        {
            if let Some(deadline) = self.device_deadline {
                match engine.device_status() {
                    cell_audio::DeviceStatus::Running => {
                        self.device_deadline = None;
                        let position = if matches!(version, Version::Effect(_)) {
                            engine.seek(key, self.timeline.seconds)
                        } else {
                            Ok(())
                        };
                        start_error = position.and_then(|()| engine.play(key, false)).err();
                    }
                    cell_audio::DeviceStatus::Locked if web_time::Instant::now() < deadline => {
                        return Ok(false);
                    }
                    cell_audio::DeviceStatus::Locked => {
                        start_error = Some("声音设备尚未启动，请再次点击播放".into());
                    }
                    cell_audio::DeviceStatus::Failed(error) => start_error = Some(error),
                }
            }
            if matches!(version, Version::Scene(_))
                && let Some(listener) = listener
            {
                engine.set_listener_enabled(true);
                let _ = engine.set_listener(listener);
            }
            // The effect mixer drains this queue once for all concurrent objects.
            if !matches!(version, Version::Effect(_)) {
                finished = engine.poll_events().iter().any(|event| event.key == key);
            }
        }
        let soundtrack = matches!(self.target, Some((Version::Effect(_), _, _)));
        if soundtrack && (finished || start_error.is_some()) {
            self.timeline.finished();
        }
        if finished || start_error.is_some() {
            self.retire(device);
        }
        start_error.map_or(Ok(finished && !soundtrack), Err)
    }
    pub(crate) fn needs_frame(&self, device: &SharedAudioDevice) -> bool {
        // Keep polling asset audition until its end event clears the button,
        // including clips that finish between two frames.
        matches!(
            self.target,
            Some((
                Version::Asset(_) | Version::Audition(_) | Version::Effect(_),
                _,
                _
            ))
        ) || self.target.is_some_and(|(_, _, key)| {
            device
                .borrow_mut()
                .existing()
                .is_some_and(|engine| engine.is_playing(key))
        })
    }
    pub(crate) fn effect_finished(&mut self, device: &SharedAudioDevice, ended: SourceKey) {
        if matches!(self.target, Some((Version::Effect(_), _, key)) if key == ended) {
            self.timeline.finished();
            self.retire(device);
        }
    }
    pub(crate) fn active(&self) -> bool {
        self.target.is_some()
    }
    pub(crate) fn component(&self) -> Option<SceneComponentId> {
        match self.target?.0 {
            Version::Scene(version) => Some(version.4),
            Version::Asset(_) | Version::Audition(_) | Version::Effect(_) => None,
        }
    }

    pub(crate) fn asset(&self) -> Option<AssetVersion> {
        match self.target?.0 {
            Version::Asset(version) => Some(version),
            Version::Scene(_) | Version::Audition(_) | Version::Effect(_) => None,
        }
    }
}
