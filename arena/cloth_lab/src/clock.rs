//! Fixed-tick time budget, independent of display cadence.
use std::time::Duration;

pub const STEP_SECONDS: f32 = 1.0 / 60.0;
pub const STEP: Duration = Duration::from_nanos(16_666_667);
const MAX_TICKS_PER_FRAME: u32 = 4;

#[derive(Default)]
pub struct Clock {
    remainder: Duration,
    dropped_ticks: u64,
}

impl Clock {
    pub fn update(&mut self, elapsed: Duration) -> u32 {
        let total = self.remainder.saturating_add(elapsed).as_nanos();
        let step = STEP.as_nanos();
        let due = total / step;
        let ticks = due.min(u128::from(MAX_TICKS_PER_FRAME)) as u32;
        let dropped = (due - u128::from(ticks)).min(u128::from(u64::MAX));
        self.dropped_ticks = self.dropped_ticks.saturating_add(dropped as u64);
        self.remainder = Duration::from_nanos((total % step) as u64);
        ticks
    }

    pub fn clear_fraction(&mut self) {
        self.remainder = Duration::ZERO;
    }

    pub fn dropped_ticks(&self) -> u64 {
        self.dropped_ticks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitting_elapsed_time_leaves_the_same_step_count() {
        let mut a = Clock::default();
        let mut b = Clock::default();
        assert_eq!(a.update(STEP * 3), 3);
        let part = Duration::from_millis(12);
        assert_eq!(b.update(part), 0);
        assert_eq!(b.update(STEP * 3 - part), 3);
    }

    #[test]
    fn long_pauses_or_hitches_cannot_cause_unbounded_work() {
        let mut c = Clock::default();
        assert_eq!(c.update(STEP * 12), 4);
        assert_eq!(c.dropped_ticks(), 8);
        assert_eq!(c.update(Duration::ZERO), 0);
    }

    #[test]
    fn toggling_pause_can_clear_partial_tick() {
        let mut c = Clock::default();
        assert_eq!(c.update(STEP - Duration::from_nanos(1)), 0);
        c.clear_fraction();
        assert_eq!(c.update(Duration::from_nanos(1)), 0);
    }
}
