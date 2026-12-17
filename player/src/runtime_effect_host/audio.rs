use super::*;
use cell_3d::asset::AssetRef;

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
    pub(super) fn normalize(&mut self, duration: Option<f64>) {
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

    pub(super) fn stop(&mut self) {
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

    pub(super) fn command(
        &mut self,
        operation: HostOperation,
        arguments: &HostValues,
    ) -> Result<(), String> {
        use HostOperation::*;
        let value = arguments.get("value");
        match operation {
            EffectPlayAudio => self.play_at(if self.paused {
                self.position_seconds
            } else {
                0.
            }),
            EffectPauseAudio => {
                self.paused |= self.playing;
                self.playing = false;
            }
            EffectStopAudio => self.stop(),
            EffectSeekAudio => match value {
                Some(Value::Float(seconds)) if seconds.is_finite() && *seconds >= 0. => {
                    self.play_at(*seconds)
                }
                _ => return Err("声音播放位置必须是非负有限秒数".into()),
            },
            EffectSetAudioVolume => match value {
                Some(Value::Float(volume)) if (0.0..=1.0).contains(volume) => {
                    self.volume = *volume as f32
                }
                _ => return Err("声音音量必须在 0 到 1 之间".into()),
            },
            EffectSetAudioLooping => match value {
                Some(Value::Bool(looping)) => self.looping = *looping,
                _ => return Err("声音循环开关必须是布尔值".into()),
            },
            _ => return Err("未知特效声音操作".into()),
        }
        Ok(())
    }
}

impl EffectOwnerRecord {
    fn audio_sample(&self) -> Option<(AssetRef, EffectAudioState)> {
        if !self.mounted {
            return None;
        }
        let source = self.effect.as_ref()?.preview_audio?;
        let mut state = self.audio;
        if !self.playback.playing || self.playback.paused {
            state.paused |= state.playing;
            state.playing = false;
        }
        Some((source, state))
    }
}

impl RuntimeEffectHost {
    /// Resolve the duration on first playback, without exposing the owner's state
    /// to the device. Subsequent commands and debug steps use the same clock.
    pub(crate) fn sync_audio(
        &mut self,
        mut sync: impl FnMut(OwnerHandle, AssetRef, EffectAudioState) -> Result<Option<f64>, String>,
    ) -> Result<(), String> {
        for (&owner, record) in &mut self.owners {
            let Some((source, state)) = record.audio_sample() else {
                continue;
            };
            if let Some(duration) = sync(owner, source, state)? {
                record.audio_duration = Some(duration);
                record.audio.normalize(record.audio_duration);
            }
        }
        Ok(())
    }

    pub fn audio_state(&self, owner: OwnerHandle) -> Option<EffectAudioState> {
        Some(self.owners.get(&owner)?.audio_sample()?.1)
    }

    pub fn audio_states(
        &self,
    ) -> impl Iterator<Item = (OwnerHandle, AssetRef, EffectAudioState)> + '_ {
        self.owners.iter().filter_map(|(&owner, record)| {
            let (source, state) = record.audio_sample()?;
            Some((owner, source, state))
        })
    }
}
