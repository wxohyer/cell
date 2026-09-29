//! Per-Animator phase integrator. It never reads a wall clock or author Widget.
use crate::{
    asset::{AssetError, AssetResult},
    projection::ResourceVersion,
};
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimatorTime {
    pub clip: ResourceVersion,
    pub seconds: f64,
    pub cycles: i64,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimatorPlaybackState {
    Stopped,
    Playing,
    Paused,
}
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatorPlayback {
    clip: ResourceVersion,
    duration: f64,
    phase: f64,
    cycles: i64,
    speed: f64,
    looping: bool,
    state: AnimatorPlaybackState,
    generation: u64,
}
fn invalid(field: &'static str) -> AssetError {
    AssetError::Invalid(field)
}
fn duration(value: f64) -> AssetResult<()> {
    if !value.is_finite() || value <= 0. || value > 1e6 {
        Err(invalid("animator duration"))
    } else {
        Ok(())
    }
}
fn phase(value: f64, duration: f64) -> AssetResult<()> {
    if !value.is_finite() || value < 0. || value > duration {
        Err(invalid("animator seek outside clip"))
    } else {
        Ok(())
    }
}
impl AnimatorPlayback {
    pub fn new(
        clip: ResourceVersion,
        clip_duration: f64,
        speed: f64,
        looping: bool,
        autoplay: bool,
    ) -> AssetResult<Self> {
        duration(clip_duration)?;
        if !speed.is_finite() || speed < 0. {
            return Err(invalid("animator speed"));
        }
        Ok(Self {
            clip,
            duration: clip_duration,
            phase: 0.,
            cycles: 0,
            speed,
            looping,
            state: if autoplay {
                AnimatorPlaybackState::Playing
            } else {
                AnimatorPlaybackState::Stopped
            },
            generation: 0,
        })
    }
    pub fn sample(&self) -> AnimatorTime {
        AnimatorTime {
            clip: self.clip,
            seconds: self.phase,
            cycles: self.cycles,
            generation: self.generation,
        }
    }
    pub fn state(&self) -> AnimatorPlaybackState {
        self.state
    }
    pub fn speed(&self) -> f64 {
        self.speed
    }
    pub fn looping(&self) -> bool {
        self.looping
    }
    pub fn duration(&self) -> f64 {
        self.duration
    }
    fn changed(&mut self) -> AssetResult<()> {
        self.generation = self.generation.checked_add(1).ok_or(AssetError::Budget)?;
        Ok(())
    }
    pub fn play(
        &mut self,
        clip: ResourceVersion,
        clip_duration: f64,
        start_time: f64,
    ) -> AssetResult<()> {
        duration(clip_duration)?;
        phase(start_time, clip_duration)?;
        let mut next = self.clone();
        next.changed()?;
        next.clip = clip;
        next.duration = clip_duration;
        next.phase = start_time;
        next.cycles = 0;
        next.state = AnimatorPlaybackState::Playing;
        *self = next;
        Ok(())
    }
    pub fn pause(&mut self) {
        if self.state == AnimatorPlaybackState::Playing {
            self.state = AnimatorPlaybackState::Paused;
        }
    }
    pub fn resume(&mut self) {
        if self.state == AnimatorPlaybackState::Paused {
            self.state = AnimatorPlaybackState::Playing;
        }
    }
    pub fn stop(&mut self) -> AssetResult<()> {
        let mut next = self.clone();
        next.changed()?;
        next.state = AnimatorPlaybackState::Stopped;
        next.phase = 0.;
        next.cycles = 0;
        *self = next;
        Ok(())
    }
    /// Seek preserves accumulated cycles and playback state. The exact end key
    /// is sampled at D; only a subsequent positive advance wraps a looping clip.
    pub fn seek(&mut self, seconds: f64) -> AssetResult<()> {
        phase(seconds, self.duration)?;
        let mut next = self.clone();
        next.changed()?;
        next.phase = seconds;
        *self = next;
        Ok(())
    }
    pub fn set_speed(&mut self, speed: f64) -> AssetResult<()> {
        if !speed.is_finite() || speed < 0. {
            return Err(invalid("animator speed"));
        }
        self.speed = speed;
        Ok(())
    }
    pub fn set_loop(&mut self, looping: bool) {
        self.looping = looping;
    }
    pub fn advance(&mut self, elapsed: f64) -> AssetResult<bool> {
        if !elapsed.is_finite() || elapsed < 0. {
            return Err(invalid("animator elapsed"));
        }
        if self.state != AnimatorPlaybackState::Playing || self.speed == 0. || elapsed == 0. {
            return Ok(false);
        }
        let value = self.phase + elapsed * self.speed;
        if !value.is_finite() || value * 120. > 1e12 {
            return Err(AssetError::Budget);
        }
        let mut next = self.clone();
        if next.looping {
            let cycles = (value / next.duration).floor();
            if cycles > i64::MAX as f64 {
                return Err(AssetError::Budget);
            }
            next.cycles = next
                .cycles
                .checked_add(cycles as i64)
                .ok_or(AssetError::Budget)?;
            next.phase = value.rem_euclid(next.duration);
        } else {
            next.phase = value.min(next.duration);
            if value >= next.duration {
                next.state = AnimatorPlaybackState::Stopped;
            }
        }
        *self = next;
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    fn clock() -> AnimatorPlayback {
        AnimatorPlayback::new(
            ResourceVersion {
                asset: SystemIdGenerator.generate(),
                revision: SystemIdGenerator.generate(),
            },
            4.,
            1.,
            true,
            true,
        )
        .unwrap()
    }
    #[test]
    fn pause_resume_and_speed_integrate_future_elapsed_only() {
        let mut a = clock();
        let mut b = a.clone();
        a.advance(1.25).unwrap();
        a.pause();
        a.advance(10.).unwrap();
        assert_eq!(a.sample().seconds, 1.25);
        a.resume();
        a.set_speed(2.).unwrap();
        a.advance(0.5).unwrap();
        assert_eq!(a.sample().seconds, 2.25);
        b.advance(0.5).unwrap();
        assert_eq!(b.sample().seconds, 0.5);
        a.set_speed(0.).unwrap();
        a.advance(10.).unwrap();
        assert_eq!(a.sample().seconds, 2.25);
        assert_eq!(a.state(), AnimatorPlaybackState::Playing);
    }
    #[test]
    fn endpoint_loop_and_seek_do_not_silently_clamp_or_jump() {
        let mut a = clock();
        a.seek(4.).unwrap();
        assert_eq!(a.sample().seconds, 4.);
        a.advance(0.).unwrap();
        assert_eq!(a.sample().seconds, 4.);
        a.advance(0.25).unwrap();
        assert_eq!((a.sample().seconds, a.sample().cycles), (0.25, 1));
        a.set_loop(false);
        a.advance(10.).unwrap();
        assert_eq!(a.sample().seconds, 4.);
        let old = a.clone();
        assert!(a.seek(4.01).is_err());
        assert_eq!(a, old);
        assert!(a.set_speed(f64::NAN).is_err());
        a.stop().unwrap();
        assert_eq!(a.sample().seconds, 0.);
        assert_eq!(a.sample().cycles, 0);
    }
    #[test]
    fn same_clip_play_restarts_and_failed_switch_retains_configuration() {
        let mut a = clock();
        a.advance(9.).unwrap();
        a.set_speed(2.).unwrap();
        let phase = a.sample();
        a.set_loop(false);
        assert_eq!(a.sample(), phase);
        let clip = a.sample().clip;
        a.play(clip, 4., 2.).unwrap();
        assert_eq!((a.sample().seconds, a.sample().cycles), (2., 0));
        assert_eq!(a.speed(), 2.);
        assert!(!a.looping());
        let before = a.clone();
        assert!(a.play(clip, 4., 4.01).is_err());
        assert_eq!(a, before);
        a.stop().unwrap();
        assert_eq!(a.speed(), 2.);
        assert!(!a.looping());
        assert_eq!(a.sample().clip, clip);
    }
}
