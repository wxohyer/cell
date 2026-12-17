//! Continuous playback uses the device clock. Rendering a slow frame must
//! never pause, restart, or seek a voice within the current pass.
use super::{AudioPreview, SharedAudioDevice, Version};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Transport {
    pub(super) seconds: f64,
    ended: bool,
    generation: Option<u64>,
    volume: Option<f32>,
    device_loop: bool,
}

#[derive(Debug, PartialEq)]
enum Action {
    Start,
    Keep,
    Silence,
}

impl Transport {
    pub(super) fn finished(&mut self) {
        self.ended = true;
    }

    fn update(
        &mut self,
        seconds: f64,
        duration: f64,
        device_loop: bool,
        installed: bool,
    ) -> Action {
        let wrapped = seconds < self.seconds;
        let changed = self.device_loop != device_loop;
        self.seconds = seconds;
        self.device_loop = device_loop;
        if wrapped || changed {
            self.ended = false;
        }
        if self.ended || seconds >= duration {
            return Action::Silence;
        }
        if !installed || changed || (wrapped && !device_loop) {
            return Action::Start;
        }
        Action::Keep
    }
}

impl AudioPreview {
    pub(crate) fn playing_effect(&self, viewport: eui::WidgetId) -> bool {
        matches!(self.target, Some((Version::Effect(id), _, _)) if id == viewport)
    }

    pub(crate) fn stop_effect(&mut self, device: &SharedAudioDevice) {
        if matches!(self.target, Some((Version::Effect(_), _, _))) {
            self.retire(device);
        }
        self.timeline = Transport::default();
    }

    pub(crate) fn sync_effect(
        &mut self,
        device: &SharedAudioDevice,
        viewport: eui::WidgetId,
        state: cell_player::runtime_effect_host::EffectAudioState,
        loop_duration: Option<f64>,
        clip: &Arc<cell_audio::AudioClip>,
        authorize: impl FnOnce() -> Result<(), String>,
    ) -> Result<Option<f64>, String> {
        let key = match self.target {
            Some((Version::Effect(id), _, key)) if id == viewport => Some(key),
            Some((Version::Effect(_), _, _)) => {
                self.stop_effect(device);
                None
            }
            Some(_) => return Ok(None), // Explicit inspector auditions take precedence.
            None => None,
        };
        let duration = clip.metadata.duration_seconds;
        // Only a Blueprint Play can open a voice. A cue or seek invalidates
        // an old voice even when the new playhead is ahead of the last one.
        if !state.playing || duration <= 0. {
            self.stop_effect(device);
            return Ok(None);
        }
        let device_loop = state.looping;
        let seconds = if device_loop {
            state.position_seconds.rem_euclid(duration)
        } else {
            state.position_seconds
        };
        let changed = self.timeline.generation != Some(state.generation);
        if changed {
            self.timeline.ended = false;
        }
        self.timeline.generation = Some(state.generation);
        let aligned = loop_duration.is_some_and(|period| (period - duration).abs() < 1e-6);
        let action =
            self.timeline
                .update(seconds, duration, device_loop, key.is_some() && !changed);
        if action != Action::Keep && key.is_some() {
            self.retire(device);
        }
        match action {
            Action::Start => {
                let result = authorize().and_then(|()| {
                    self.start_clip(
                        device,
                        Version::Effect(viewport),
                        cell_audio::SourceConfig {
                            spatial_mode: cell_audio::AudioSpatialMode::TwoD,
                            volume: state.volume.into(),
                            max_voices: 1,
                            looping: device_loop,
                            ..Default::default()
                        },
                        clip.clone(),
                        [0.; 3],
                        cell_audio::ListenerPose::default(),
                    )
                });
                if result.is_err() {
                    self.timeline.finished();
                }
                self.timeline.volume = Some(state.volume);
                result.map(|()| aligned.then_some(seconds))
            }
            Action::Silence => Ok(None),
            Action::Keep => {
                if self.timeline.volume != Some(state.volume)
                    && let Some(key) = key
                    && let Some(engine) = device.borrow_mut().existing()
                {
                    engine.set_volume(key, state.volume.into())?;
                    self.timeline.volume = Some(state.volume);
                }
                if !aligned {
                    return Ok(None);
                }
                let cursor =
                    key.and_then(|key| device.borrow_mut().existing()?.playback_position(key));
                // A newly installed voice can report zero before its first
                // callback, even when it is starting at a non-zero offset.
                Ok(Some(
                    cursor
                        .filter(|t| t.is_finite() && *t > 0.)
                        .unwrap_or(seconds),
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_or_repeated_frames_leave_the_same_voice_running() {
        let mut t = Transport::default();
        assert_eq!(t.update(3.9, 8., true, false), Action::Start);
        for phase in [3.95, 3.95, 3.95, 4.08, 4.48, 5.9, 7.98, 0.02, 0.1] {
            assert_eq!(t.update(phase, 8., true, true), Action::Keep);
        }
    }

    #[test]
    fn short_track_stays_silent_until_the_next_pass() {
        let mut t = Transport::default();
        assert_eq!(t.update(1., 3., false, false), Action::Start);
        t.finished();
        assert_eq!(t.update(2.99, 3., false, false), Action::Silence);
        assert_eq!(t.update(4., 3., false, false), Action::Silence);
        assert_eq!(t.update(0.01, 3., false, false), Action::Start);
    }

    #[test]
    fn long_track_restarts_only_at_effect_wrap() {
        let mut t = Transport::default();
        assert_eq!(t.update(7.5, 10., false, false), Action::Start);
        assert_eq!(t.update(7.99, 10., false, true), Action::Keep);
        assert_eq!(t.update(0.01, 10., false, true), Action::Start);
        assert_eq!(t.seconds, 0.01);
    }

    #[test]
    fn pause_then_seek_starts_at_new_position() {
        let mut t = Transport::default();
        assert_eq!(t.update(2., 8., true, false), Action::Start);
        assert_eq!(t.update(5.2, 8., true, false), Action::Start);
        assert_eq!(t.seconds, 5.2);
        assert_eq!(t.update(5.21, 8., false, true), Action::Start);
        assert_eq!(t.update(5.22, 8., false, true), Action::Keep);
    }
}
