use super::*;
use cell_3d::asset::AssetRef;
use cell_3d::effects::EffectSound;

/// Logical playhead shared by the device and silent Blueprint sampling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectAudioState {
    pub playing: bool,
    pub paused: bool,
    pub position_seconds: f64,
    pub volume: f32,
    pub looping: bool,
    /// Changes even when a new play or seek lands at the same position.
    pub generation: u64,
}

impl Default for EffectAudioState {
    fn default() -> Self {
        Self {
            playing: false,
            paused: false,
            position_seconds: 0.,
            volume: 1.,
            looping: false,
            generation: 0,
        }
    }
}

impl EffectAudioState {
    fn normalize(&mut self, duration: Option<f64>) {
        let Some(duration) = duration else { return };
        if self.playing && self.position_seconds >= duration {
            if self.looping {
                self.position_seconds %= duration;
            } else {
                self.position_seconds = duration;
                self.playing = false;
            }
        }
    }

    fn stop(&mut self) {
        self.playing = false;
        self.paused = false;
        self.position_seconds = 0.;
        self.generation = self.generation.wrapping_add(1);
    }

    fn play_at(&mut self, seconds: f64) {
        self.position_seconds = seconds;
        self.playing = true;
        self.paused = false;
        self.generation = self.generation.wrapping_add(1);
    }

    fn command(&mut self, operation: HostOperation, arguments: &HostValues) -> Result<(), String> {
        use HostOperation::*;
        let value = arguments.get("value");
        match operation {
            EffectSoundPlay => self.play_at(if self.paused {
                self.position_seconds
            } else {
                0.
            }),
            EffectSoundPause => {
                self.paused |= self.playing;
                self.playing = false;
            }
            EffectSoundStop => self.stop(),
            EffectSoundSeek => match value {
                Some(Value::Float(seconds)) if seconds.is_finite() && *seconds >= 0. => {
                    self.play_at(*seconds)
                }
                _ => return Err("声音播放位置必须是非负有限秒数".into()),
            },
            EffectSoundSetVolume => match value {
                Some(Value::Float(volume)) if (0.0..=1.0).contains(volume) => {
                    self.volume = *volume as f32
                }
                _ => return Err("声音音量必须在 0 到 1 之间".into()),
            },
            EffectSoundSetLooping => match value {
                Some(Value::Bool(looping)) => self.looping = *looping,
                _ => return Err("声音循环开关必须是布尔值".into()),
            },
            _ => return Err("未知特效声音操作".into()),
        }
        Ok(())
    }
}

pub(super) struct SoundPlayback {
    clip: AssetRef,
    initial_volume: f32,
    initial_looping: bool,
    duration: Option<f64>,
    state: EffectAudioState,
}

impl SoundPlayback {
    pub(super) fn new(sound: &EffectSound) -> Self {
        Self {
            clip: sound.clip,
            initial_volume: sound.volume,
            initial_looping: sound.looping,
            duration: None,
            state: EffectAudioState {
                volume: sound.volume,
                looping: sound.looping,
                ..Default::default()
            },
        }
    }

    pub(super) fn stop(&mut self) {
        self.state.stop();
    }

    pub(super) fn reset(&mut self) {
        self.stop();
        self.state.volume = self.initial_volume;
        self.state.looping = self.initial_looping;
    }

    pub(super) fn advance(&mut self, delta_seconds: f64, stepping: bool) {
        if self.state.playing {
            self.state.position_seconds += delta_seconds;
            self.state.normalize(self.duration);
            if stepping {
                // A debug step advances the logical clock, not the paused device.
                self.state.generation = self.state.generation.wrapping_add(1);
            }
        }
    }

    fn sample(&self, playback: &EffectPlaybackState) -> EffectAudioState {
        let mut state = self.state;
        if !playback.playing || playback.paused {
            state.paused |= state.playing;
            state.playing = false;
        }
        state
    }
}

impl EffectOwnerRecord {
    pub(super) fn bind_sound(
        &mut self,
        owner: OwnerHandle,
        object: cell_id::CellId,
        handle: RuntimeObjectHandle,
    ) -> Result<(), String> {
        let id = self
            .sound_ids
            .get(&object)
            .ok_or("声音对象不属于当前特效")?;
        if handle.kind != ObjectKind::EffectSound
            || handle.owner != owner
            || self
                .sound_handles
                .get(&handle)
                .is_some_and(|bound| bound != id)
        {
            return Err("特效声音对象句柄不匹配".into());
        }
        self.sound_handles.insert(handle, id.clone());
        Ok(())
    }

    pub(super) fn sound_command(
        &mut self,
        target: RuntimeObjectHandle,
        operation: HostOperation,
        arguments: &HostValues,
    ) -> Result<(), String> {
        let sound = self
            .sound_handles
            .get(&target)
            .and_then(|id| self.audio.get_mut(id))
            .ok_or("目标句柄不是有效的特效声音对象")?;
        sound.state.command(operation, arguments)?;
        sound.state.normalize(sound.duration);
        Ok(())
    }
}

impl RuntimeEffectHost {
    /// Resolve the duration on first playback, without exposing the owner's state
    /// to the device. Subsequent commands and debug steps use the same clock.
    pub(crate) fn sync_audio(
        &mut self,
        mut sync: impl FnMut(
            OwnerHandle,
            &LocalId,
            AssetRef,
            EffectAudioState,
        ) -> Result<Option<f64>, String>,
    ) -> Result<(), String> {
        for (&owner, record) in &mut self.owners {
            if !record.mounted {
                continue;
            }
            for (id, sound) in &mut record.audio {
                if let Some(duration) = sync(owner, id, sound.clip, sound.sample(&record.playback))?
                {
                    sound.duration = Some(duration);
                    sound.state.normalize(sound.duration);
                }
            }
        }
        Ok(())
    }

    pub fn audio_state(&self, owner: OwnerHandle, id: &LocalId) -> Option<EffectAudioState> {
        let record = self.owners.get(&owner).filter(|record| record.mounted)?;
        Some(record.audio.get(id)?.sample(&record.playback))
    }

    pub fn audio_states(
        &self,
    ) -> impl Iterator<Item = (OwnerHandle, &LocalId, AssetRef, EffectAudioState)> + '_ {
        self.owners
            .iter()
            .filter(|(_, record)| record.mounted)
            .flat_map(|(&owner, record)| {
                record
                    .audio
                    .iter()
                    .map(move |(id, sound)| (owner, id, sound.clip, sound.sample(&record.playback)))
            })
    }
}
