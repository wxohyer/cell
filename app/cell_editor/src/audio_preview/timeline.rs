//! The effect clock owns transport. Audio can finish early, but never loops by itself.
use super::{AudioPreview, SharedAudioDevice, Version};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Transport {
    pub(super) seconds: f64,
    ended: bool,
    awaiting_rewind: bool,
    held: bool,
}

#[derive(Debug, PartialEq)]
enum Action {
    Start,
    Keep,
    Seek,
    Hold,
    Resume,
    SeekAndResume,
    Silence,
}

impl Transport {
    pub(super) fn finished(&mut self, failed: bool) {
        // The audio thread may have consumed the old clip endpoint before it
        // processes a rewind. Its late completion must not silence the next pass.
        self.ended = failed || !self.awaiting_rewind;
        self.awaiting_rewind = false;
    }

    fn update(
        &mut self,
        seconds: f64,
        duration: f64,
        position: Option<f64>,
        installed: bool,
    ) -> Action {
        let wrapped = seconds < self.seconds;
        self.seconds = seconds;
        if wrapped {
            self.ended = false;
        }
        if self.ended || seconds >= duration {
            return Action::Silence;
        }
        if !installed {
            self.awaiting_rewind = false;
            self.held = false;
            return Action::Start;
        }
        const TOLERANCE: f64 = 0.080;
        if wrapped {
            self.awaiting_rewind = true;
            return if std::mem::take(&mut self.held) {
                Action::SeekAndResume
            } else {
                Action::Seek
            };
        }
        let Some(cursor) = position else {
            return Action::Keep;
        };
        let lead = cursor - seconds;
        if lead.abs() <= TOLERANCE {
            self.awaiting_rewind = false;
        }
        // Never rewind already emitted samples within a pass. Even a clock
        // that advances every frame can lag the device during heavy simulation.
        if self.held {
            if lead > 0.0 {
                return Action::Keep;
            }
            self.held = false;
            return if lead < -TOLERANCE {
                Action::SeekAndResume
            } else {
                Action::Resume
            };
        }
        if lead > TOLERANCE && !self.awaiting_rewind {
            self.held = true;
            return Action::Hold;
        }
        if lead < -TOLERANCE {
            return Action::Seek;
        }
        Action::Keep
    }
}

impl AudioPreview {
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
        seconds: f64,
        clip: &Arc<cell_audio::AudioClip>,
        authorize: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let key = match self.target {
            Some((Version::Effect(id), _, key)) if id == viewport => Some(key),
            Some((Version::Effect(_), _, _)) => {
                self.stop_effect(device);
                None
            }
            Some(_) => return Ok(()), // Explicit inspector auditions take precedence.
            None => None,
        };
        let cursor = key.and_then(|key| device.borrow_mut().existing()?.playback_position(key));
        let action = self.timeline.update(
            seconds,
            clip.metadata.duration_seconds,
            cursor,
            key.is_some(),
        );
        let result = match action {
            Action::Start => authorize().and_then(|()| {
                self.start_clip(
                    device,
                    Version::Effect(viewport),
                    cell_audio::SourceConfig {
                        spatial_mode: cell_audio::AudioSpatialMode::TwoD,
                        volume: 1.,
                        max_voices: 1,
                        ..Default::default()
                    },
                    clip.clone(),
                    [0.; 3],
                    cell_audio::ListenerPose::default(),
                )
            }),
            Action::Silence => {
                if key.is_some() {
                    self.retire(device);
                }
                Ok(())
            }
            Action::Keep => Ok(()),
            Action::Seek | Action::Hold | Action::Resume | Action::SeekAndResume => {
                let key = key.expect("installed effect soundtrack");
                let mut device = device.borrow_mut();
                let engine = device.engine()?;
                match action {
                    Action::Hold => engine.pause(key),
                    Action::Resume => engine.resume(key),
                    Action::SeekAndResume => {
                        engine.seek(key, seconds).and_then(|()| engine.resume(key))
                    }
                    _ => engine.seek(key, seconds),
                }
            }
        };
        if result.is_err() {
            self.retire(device);
            self.timeline.ended = true;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_decode_pause_seek_and_loop_follow_the_effect_clock() {
        let mut t = Transport::default();
        assert_eq!(t.update(2.4, 8., None, false), Action::Start);
        assert_eq!(t.seconds, 2.4);
        assert_eq!(t.update(2.42, 8., Some(2.4), true), Action::Keep);
        assert_eq!(t.update(2.42, 8., Some(2.56), true), Action::Hold);
        assert_eq!(t.update(2.42, 8., Some(2.56), true), Action::Keep);
        assert_eq!(t.update(2.44, 8., Some(2.56), true), Action::Keep);
        assert_eq!(t.update(2.56, 8., Some(2.56), true), Action::Resume);
        assert_eq!(t.update(5., 8., Some(2.46), true), Action::Seek);
        assert_eq!(t.update(0., 8., Some(7.99), true), Action::Seek);
    }

    #[test]
    fn advancing_slow_frames_must_not_replay_an_explosion() {
        let mut t = Transport::default();
        assert_eq!(t.update(3.90, 8., None, false), Action::Start);
        // The device has already emitted the transient at 4s, while the GPU
        // made a little progress. Rewinding to 3.95 would emit it again.
        assert_eq!(t.update(3.95, 8., Some(4.08), true), Action::Hold);
        assert_eq!(t.update(3.98, 8., Some(4.09), true), Action::Keep);
        assert_eq!(t.update(4.09, 8., Some(4.09), true), Action::Resume);
        assert_eq!(t.update(4.12, 8., Some(4.12), true), Action::Keep);
    }

    #[test]
    fn held_audio_can_skip_forward_or_restart_on_a_new_loop() {
        let mut t = Transport::default();
        assert_eq!(t.update(3.9, 8., None, false), Action::Start);
        assert_eq!(t.update(3.9, 8., Some(4.1), true), Action::Hold);
        assert_eq!(t.update(5., 8., Some(4.1), true), Action::SeekAndResume);
        assert_eq!(t.update(7.8, 8., Some(7.95), true), Action::Hold);
        assert_eq!(t.update(0., 8., Some(7.95), true), Action::SeekAndResume);
        // The device can still report the preceding pass for one callback.
        assert_eq!(t.update(0.01, 8., Some(7.95), true), Action::Keep);
        assert_eq!(t.update(0.02, 8., Some(0.02), true), Action::Keep);
    }

    #[test]
    fn late_completion_racing_a_loop_restarts_at_the_current_frame() {
        let mut t = Transport::default();
        assert_eq!(t.update(7.98, 8., None, false), Action::Start);
        assert_eq!(t.update(0., 8., Some(7.999), true), Action::Seek);
        t.finished(false);
        assert_eq!(t.update(0.02, 8., None, false), Action::Start);
        assert_eq!(t.seconds, 0.02);
        assert_eq!(t.update(0.04, 8., Some(0.03), true), Action::Keep);
        t.finished(true);
        assert_eq!(t.update(0.06, 8., None, false), Action::Silence);
    }

    #[test]
    fn short_track_stays_silent_until_a_new_pass() {
        let mut t = Transport::default();
        assert_eq!(t.update(3., 3., Some(2.99), true), Action::Silence);
        assert_eq!(t.update(4., 3., None, false), Action::Silence);
        assert_eq!(t.update(0.01, 3., None, false), Action::Start);
        t.finished(false);
        assert_eq!(t.update(2.99, 3., None, false), Action::Silence);
        assert_eq!(t.update(0., 3., None, false), Action::Start);
    }
}
