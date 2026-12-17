//! Bridge mounted effect owners to the same device as Scene. Sampling and baking remain silent.
use super::*;
use crate::{
    audio_device::SharedAudioDevice,
    prepared::{PlayerResourceDirectory, frozen_asset},
    runtime_effect_host::EffectAudioState,
};
use cell_3d::asset::LocalId;
use cell_audio::{
    AudioClip, AudioEngine, AudioSpatialMode, DeviceStatus, OwnerKey, SourceConfig, SourceKey,
};

#[derive(Default)]
pub(super) struct Tracks {
    muted: bool,
    // A clip can be bound to several independently controlled sound objects.
    voices: BTreeMap<OwnerHandle, BTreeMap<LocalId, Track>>,
    clips: BTreeMap<FrozenResourceRef, ClipEntry>,
}

struct ClipEntry {
    duration: f64,
    clip: std::sync::Weak<AudioClip>,
}

struct Track {
    device: SharedAudioDevice,
    owner: OwnerKey,
    key: SourceKey,
    clip: Arc<AudioClip>,
    last: Option<EffectAudioState>,
}

impl Drop for Track {
    fn drop(&mut self) {
        if let Some(engine) = self.device.borrow_mut().existing() {
            engine.retire_owner(self.owner);
        }
    }
}

impl ApplicationRuntimeHost {
    /// Disable output before advancing a preview bake. Blueprint state remains queryable.
    pub fn set_effect_audio_enabled(&mut self, enabled: bool) {
        self.effect_audio.muted = !enabled;
        if !enabled {
            self.effect_audio.voices.clear();
        }
    }
}

impl Tracks {
    pub(super) fn retire(&mut self, owner: OwnerHandle) {
        self.voices.remove(&owner);
    }

    pub(super) fn sync(
        &mut self,
        host: &mut RuntimeEffectHost,
        directory: &PlayerResourceDirectory,
        scene: &RuntimeSceneHost,
    ) -> Result<(), String> {
        host.sync_audio(|owner, sound, reference, state| {
            if let Some(track) = self
                .voices
                .get_mut(&owner)
                .and_then(|voices| voices.get_mut(sound))
            {
                track.sync(state)?;
                return Ok(None);
            }
            if !state.playing {
                return Ok(None);
            }
            let (asset, source) = frozen_asset(directory, reference.asset, reference.revision)?;
            if asset.kind != db::AssetKind::Audio || source.kind != ResourceKind::Audio {
                return Err("特效音轨未绑定冻结的声音资源".into());
            }
            let device = scene.audio_device();
            let available = !self.muted
                && match device.borrow_mut().engine()?.device_status() {
                    DeviceStatus::Running => true,
                    DeviceStatus::Locked => false,
                    DeviceStatus::Failed(error) => return Err(error),
                };
            if !available && let Some(entry) = self.clips.get(&source) {
                return Ok(Some(entry.duration));
            }
            let clip = match self
                .clips
                .get(&source)
                .and_then(|entry| entry.clip.upgrade())
            {
                Some(clip) => clip,
                None => {
                    let clip = asset
                        .audio
                        .as_ref()
                        .ok_or("特效音轨缺少声音数据")?
                        .decode()?;
                    self.clips.insert(
                        source,
                        ClipEntry {
                            duration: clip.metadata.duration_seconds,
                            clip: Arc::downgrade(&clip),
                        },
                    );
                    clip
                }
            };
            let duration = clip.metadata.duration_seconds;
            // Silent bakes and locked browsers retain only the timing metadata.
            if !available || start_time(state.position_seconds, duration, state.looping).is_none() {
                return Ok(Some(duration));
            }
            let (id, key) = {
                let mut output = device.borrow_mut();
                (OwnerKey(output.identity()?), SourceKey(output.identity()?))
            };
            let mut track = Track {
                owner: id,
                key,
                device: device.clone(),
                clip,
                last: None,
            };
            // Commit only after successful installation. Drop retires even a
            // partially installed source on error, after the borrow ends.
            {
                let mut output = device.borrow_mut();
                track.apply(output.engine()?, state)?;
            }
            self.voices
                .entry(owner)
                .or_default()
                .insert(sound.clone(), track);
            Ok(Some(duration))
        })
    }

    pub(super) fn active(&self) -> bool {
        !self.voices.is_empty()
    }
}

impl Track {
    fn sync(&mut self, state: EffectAudioState) -> Result<(), String> {
        let device = self.device.clone();
        let mut output = device.borrow_mut();
        let engine = output.engine()?;
        match engine.device_status() {
            DeviceStatus::Running => self.apply(engine, state)?,
            DeviceStatus::Locked => {
                // Do not let the old voice leak out when the browser unlocks.
                if let Some(last) = &mut self.last
                    && last.playing
                {
                    engine.pause(self.key)?;
                    last.playing = false;
                    last.paused = true;
                }
            }
            DeviceStatus::Failed(error) => return Err(error),
        }
        Ok(())
    }

    fn apply(&mut self, engine: &mut AudioEngine, state: EffectAudioState) -> Result<(), String> {
        let install = self.last.is_none_or(|last| last.looping != state.looping);
        if install {
            engine.install_source(
                self.key,
                self.owner,
                SourceConfig {
                    spatial_mode: AudioSpatialMode::TwoD,
                    volume: f64::from(state.volume),
                    looping: state.looping,
                    fade_out_seconds: 0.,
                    ..Default::default()
                },
                self.clip.clone(),
                [0.; 3],
            )?;
            engine.mount_owner(self.owner)?;
        } else if self.last.is_some_and(|last| last.volume != state.volume) {
            engine.set_volume(self.key, f64::from(state.volume))?;
        }
        if state.playing {
            if should_start(self.last, state) {
                if let Some(seconds) = start_time(
                    state.position_seconds,
                    self.clip.metadata.duration_seconds,
                    state.looping,
                ) {
                    engine.seek(self.key, seconds)?;
                    engine.resume(self.key)?;
                    engine.play(self.key, false)?;
                } else {
                    engine.stop(self.key)?;
                }
            }
        } else if self
            .last
            .is_some_and(|last| last.playing || last.paused != state.paused)
        {
            if state.paused {
                engine.pause(self.key)?;
            } else {
                engine.stop(self.key)?;
            }
        }
        self.last = Some(state);
        Ok(())
    }
}

fn should_start(last: Option<EffectAudioState>, state: EffectAudioState) -> bool {
    state.playing
        && last.is_none_or(|last| {
            !last.playing || last.looping != state.looping || last.generation != state.generation
        })
}

/// The logical clock can outlive the clip. Only an explicit request may restart a finished voice.
fn start_time(seconds: f64, duration: f64, looping: bool) -> Option<f64> {
    if !seconds.is_finite() || seconds < 0. || !duration.is_finite() || duration <= 0. {
        return None;
    }
    if looping {
        Some(seconds % duration)
    } else {
        (seconds < duration).then_some(seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_audio_decodes_the_same_frozen_and_published_clip() {
        use crate::prepared::EncodedAudio;
        // Mono PCM16, 8 kHz, 80 samples.
        let mut wav = b"RIFF\xc4\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\xa0\0\0\0".to_vec();
        wav.resize(204, 0);
        let published = EncodedAudio::Shared(Arc::from(wav.as_slice()))
            .decode()
            .unwrap();
        let trial = EncodedAudio::Frozen(Arc::new(wav)).decode().unwrap();
        assert_eq!(trial.metadata, published.metadata);
        assert_eq!(trial.metadata.duration_seconds, 0.01);
        assert!(
            EncodedAudio::Shared(Arc::from(&b"RIFF"[..]))
                .decode()
                .is_err()
        );
    }

    #[test]
    fn effect_audio_starts_only_on_a_cue_or_resume() {
        let silent = EffectAudioState::default();
        assert!(!should_start(None, silent));
        let cue = EffectAudioState {
            playing: true,
            generation: 1,
            ..silent
        };
        assert!(should_start(None, cue));
        let next = EffectAudioState {
            position_seconds: 25.,
            volume: 0.4,
            ..cue
        };
        assert!(!should_start(Some(cue), next));
        assert!(should_start(
            Some(next),
            EffectAudioState {
                generation: 2,
                ..next
            }
        ));
        assert!(should_start(
            Some(next),
            EffectAudioState {
                looping: true,
                ..next
            }
        ));
        let paused = EffectAudioState {
            playing: false,
            paused: true,
            ..next
        };
        assert!(!should_start(Some(next), paused));
        assert!(should_start(Some(paused), next));
        assert!(!should_start(Some(next), silent));
    }

    #[test]
    fn effect_audio_loop_and_endpoints() {
        assert_eq!(start_time(0., 2., false), Some(0.));
        assert_eq!(start_time(2., 2., false), None);
        assert_eq!(start_time(2., 2., true), Some(0.));
        assert_eq!(start_time(8.75, 2., true), Some(0.75));
        assert_eq!(start_time(8.75, 2., false), None);
        for invalid in [f64::NAN, -1., f64::INFINITY] {
            assert_eq!(start_time(invalid, 2., true), None);
            assert_eq!(start_time(1., invalid, false), None);
        }
    }
}
