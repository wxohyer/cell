//! Host-owned shared playback clock; never reads wall time or mutates author documents.
use crate::asset::{AssetError, AssetResult};
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeSample {
    pub absolute_tick: i64,
    pub fraction: f64,
    pub request_generation: u64,
}
impl TimeSample {
    pub fn from_ticks(ticks: f64, request_generation: u64) -> AssetResult<Self> {
        if !ticks.is_finite() || ticks.abs() > 1e12 {
            return Err(AssetError::Invalid("effect time"));
        }
        Ok(Self {
            absolute_tick: ticks.floor() as i64,
            fraction: ticks - ticks.floor(),
            request_generation,
        })
    }
    pub fn ticks(self) -> f64 {
        self.absolute_tick as f64 + self.fraction
    }
    pub fn seconds(self) -> f64 {
        self.ticks() / 120.
    }
    pub fn phase(self, duration: u32) -> f64 {
        self.absolute_tick.rem_euclid(duration.max(1) as i64) as f64 + self.fraction
    }
    pub fn cycle(self, duration: u32) -> i64 {
        self.absolute_tick.div_euclid(duration.max(1) as i64)
    }
}
#[derive(Clone, Debug)]
pub struct PlaybackGroup {
    pub playing: bool,
    pub speed: f64,
    pub looping: bool,
    duration_seconds: f64,
    elapsed_seconds: f64,
    generation: u64,
}
impl PlaybackGroup {
    pub fn new(duration_seconds: f64) -> AssetResult<Self> {
        if !duration_seconds.is_finite() || duration_seconds <= 0. || duration_seconds > 1e6 {
            return Err(AssetError::Invalid("playback duration"));
        }
        Ok(Self {
            playing: false,
            speed: 1.,
            looping: true,
            duration_seconds,
            elapsed_seconds: 0.,
            generation: 0,
        })
    }
    pub fn duration_seconds(&self) -> f64 {
        self.duration_seconds
    }
    pub fn sample(&self) -> TimeSample {
        TimeSample::from_ticks(self.time_seconds() * 120., self.generation)
            .expect("validated clock")
    }
    /// Absolute sample time; a finite clip holds its last display frame until elapsed time reaches D.
    pub fn time_seconds(&self) -> f64 {
        if self.looping {
            self.elapsed_seconds
        } else {
            self.elapsed_seconds.min(self.last_frame_seconds())
        }
    }
    pub fn phase_seconds(&self) -> f64 {
        if self.looping {
            self.time_seconds().rem_euclid(self.duration_seconds)
        } else {
            self.time_seconds()
        }
    }
    pub fn seek(&mut self, seconds: f64) -> AssetResult<TimeSample> {
        if !seconds.is_finite() {
            return Err(AssetError::Invalid("playback seek"));
        }
        self.elapsed_seconds = seconds.clamp(0., self.last_frame_seconds());
        self.generation = self.generation.wrapping_add(1);
        Ok(self.sample())
    }
    pub fn reset(&mut self) {
        self.elapsed_seconds = 0.;
        self.generation = self.generation.wrapping_add(1);
    }
    pub fn last_frame_seconds(&self) -> f64 {
        ((self.duration_seconds * 60.).ceil() - 1.).max(0.) / 60.
    }
    pub fn step_frame(&mut self, forward: bool) -> TimeSample {
        self.playing = false;
        let f = self.phase_seconds() * 60.;
        let f = if (f - f.round()).abs() < 1e-9 {
            f.round()
        } else {
            f
        };
        let target = if forward {
            f.floor() + 1.
        } else {
            f.ceil() - 1.
        };
        self.seek(target / 60.).expect("finite frame")
    }
    pub fn advance(&mut self, elapsed_seconds: f64) -> AssetResult<TimeSample> {
        if !elapsed_seconds.is_finite()
            || elapsed_seconds < 0.
            || !self.speed.is_finite()
            || !(0.25..=2.).contains(&self.speed)
        {
            return Err(AssetError::Invalid("playback elapsed/speed"));
        }
        if self.playing {
            let t = self.elapsed_seconds + elapsed_seconds * self.speed;
            if t * 120. > 1e12 {
                return Err(AssetError::Budget);
            }
            if !self.looping && t >= self.duration_seconds {
                self.elapsed_seconds = self.duration_seconds;
                self.playing = false;
            } else {
                self.elapsed_seconds = t;
            }
        }
        Ok(self.sample())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_preserves_fraction_and_step_is_strict() {
        let mut p = PlaybackGroup::new(8.).unwrap();
        p.playing = true;
        p.advance(0.011).unwrap();
        p.playing = false;
        let s = p.sample();
        p.advance(2.).unwrap();
        assert_eq!(p.sample(), s);
        assert_eq!(p.step_frame(true).ticks(), 2.);
        assert_eq!(p.step_frame(false).ticks(), 0.);
    }
    #[test]
    fn non_integer_clip_holds_last_frame_until_elapsed_end() {
        let mut p = PlaybackGroup::new(0.041).unwrap();
        p.looping = false;
        p.playing = true;
        p.advance(0.04).unwrap();
        assert_eq!(p.time_seconds(), 2. / 60.);
        assert!(p.playing);
        p.advance(0.002).unwrap();
        assert!(!p.playing);
        assert_eq!(p.time_seconds(), 2. / 60.);
    }
    #[test]
    fn second_cycle_uses_local_step_grid() {
        let mut p = PlaybackGroup::new(8.).unwrap();
        p.playing = true;
        p.advance(16.51).unwrap();
        assert!(p.sample().ticks() > 1920.);
        assert!((p.step_frame(false).seconds() - 0.5).abs() < 1e-10);
        p.playing = true;
        p.advance(16.01).unwrap();
        assert!((p.step_frame(true).seconds() - 31. / 60.).abs() < 1e-10);
    }
    #[test]
    fn repeated_grid_steps_do_not_stick_due_to_float_roundoff() {
        let mut p = PlaybackGroup::new(8.).unwrap();
        for frame in 1..480 {
            assert!((p.step_frame(true).seconds() - frame as f64 / 60.).abs() < 1e-10);
        }
        for frame in (0..479).rev() {
            assert!((p.step_frame(false).seconds() - frame as f64 / 60.).abs() < 1e-10);
        }
    }
    #[test]
    fn stalls_advance_full_time() {
        let mut p = PlaybackGroup::new(8.).unwrap();
        p.playing = true;
        assert_eq!(p.advance(2.).unwrap().seconds(), 2.);
    }
}

mod animation_state;
pub use animation_state::{AnimatorPlayback, AnimatorPlaybackState, AnimatorTime};

pub mod scene_data;
