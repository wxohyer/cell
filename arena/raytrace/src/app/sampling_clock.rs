//! Elapsed wall time while the Host reports active sampling, not GPU timestamps.
//! The Host owns job interpretation and must pass `!fatal && job.active()` (or
//! false when no job exists). Snapshot/export/derived-image work is not sampling.
//! Keep this as the sole sampling-duration authority instead of a second start time.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SamplingClock {
    accumulated: Duration,
    running_since: Option<Instant>,
}

impl SamplingClock {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            accumulated: Duration::ZERO,
            running_since: Some(now),
        }
    }

    /// Begin a new sampling measurement. The Host then synchronizes running state.
    pub(super) fn reset_at(&mut self, now: Instant) {
        *self = Self::new(now);
    }

    /// Repeated reports of the same state are no-ops. Resuming preserves all
    /// previously accumulated active intervals and excludes the idle interval.
    pub(super) fn set_running_at(&mut self, now: Instant, running: bool) {
        match (self.running_since, running) {
            (Some(start), false) => {
                self.accumulated = self
                    .accumulated
                    .saturating_add(now.saturating_duration_since(start));
                self.running_since = None;
            }
            (None, true) => self.running_since = Some(now),
            _ => {}
        }
    }

    pub(super) fn elapsed_at(&self, now: Instant) -> Duration {
        self.accumulated.saturating_add(
            self.running_since
                .map(|start| now.saturating_duration_since(start))
                .unwrap_or(Duration::ZERO),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn completion_and_derived_idle_freeze_then_continuation_adds_only_active_time() {
        let start = Instant::now();
        let mut clock = SamplingClock::new(start);
        clock.set_running_at(at(start, 3), false);
        let completed = clock;
        assert_eq!(clock.elapsed_at(at(start, 3)), Duration::from_secs(3));
        // The completed job stays inactive during snapshots, exports, OIDN,
        // display changes and a long idle. These actions never restart the clock.
        for (action, time) in [
            ("snapshot", 10),
            ("export", 40),
            ("derived image", 200),
            ("display change", 600),
            ("870 seconds idle", 873),
        ] {
            clock.set_running_at(at(start, time), false);
            assert_eq!(clock, completed, "{action}");
            assert_eq!(clock.elapsed_at(at(start, time)), Duration::from_secs(3));
        }
        // A raised target actually makes the Host's job active again.
        clock.set_running_at(at(start, 873), true);
        assert_eq!(clock.elapsed_at(at(start, 873)), Duration::from_secs(3));
        clock.set_running_at(at(start, 878), false);
        assert_eq!(clock.elapsed_at(at(start, 900)), Duration::from_secs(8));
    }

    #[test]
    fn pause_cancel_and_fatal_host_states_stop_accumulating() {
        let start = Instant::now();
        for reason in ["pause", "cancel", "fatal", "job removed"] {
            let mut clock = SamplingClock::new(start);
            // The Host resolves these distinct states to running=false; the
            // clock intentionally has no cancellation/error/Job interpretation.
            clock.set_running_at(at(start, 2), false);
            let stopped = clock;
            clock.set_running_at(at(start, 200), false);
            assert_eq!(clock, stopped, "{reason}");
            assert_eq!(clock.elapsed_at(at(start, 200)), Duration::from_secs(2));
        }
        let mut paused = SamplingClock::new(start);
        paused.set_running_at(at(start, 2), false);
        paused.set_running_at(at(start, 100), true);
        assert_eq!(paused.elapsed_at(at(start, 105)), Duration::from_secs(7));
    }

    #[test]
    fn reset_discards_previous_running_or_stopped_intervals_and_starts_at_zero() {
        let start = Instant::now();
        for stopped in [false, true] {
            let mut clock = SamplingClock::new(start);
            if stopped {
                clock.set_running_at(at(start, 3), false);
            }
            clock.reset_at(at(start, 100));
            assert_eq!(clock, SamplingClock::new(at(start, 100)));
            assert_eq!(clock.elapsed_at(at(start, 100)), Duration::ZERO);
            assert_eq!(clock.elapsed_at(at(start, 104)), Duration::from_secs(4));
        }
    }

    #[test]
    fn loader_failure_can_restore_old_activity_without_charging_loader_idle() {
        let start = Instant::now();
        let mut clock = SamplingClock::new(start);
        clock.set_running_at(at(start, 3), false);
        // Failed loading preserves the old render measurement. If that old job
        // still has work, the Host restores running=true only after loading ends.
        clock.set_running_at(at(start, 873), true);
        clock.set_running_at(at(start, 878), false);
        assert_eq!(clock.elapsed_at(at(start, 900)), Duration::from_secs(8));

        // If the retained old job was complete, a loader failure does not revive it.
        let mut completed = SamplingClock::new(start);
        completed.set_running_at(at(start, 3), false);
        completed.set_running_at(at(start, 873), false);
        assert_eq!(completed.elapsed_at(at(start, 900)), Duration::from_secs(3));
    }

    #[test]
    fn completed_preview_can_resume_formal_sampling_without_counting_the_gap() {
        let start = Instant::now();
        let mut clock = SamplingClock::new(start);
        clock.set_running_at(at(start, 1), false);
        assert_eq!(clock.elapsed_at(at(start, 10)), Duration::from_secs(1));
        // Restoring formal resolution has actually made the job active again.
        clock.set_running_at(at(start, 10), true);
        assert_eq!(clock.elapsed_at(at(start, 14)), Duration::from_secs(5));
    }

    #[test]
    fn same_or_lower_completed_target_does_not_start_an_inactive_job() {
        let start = Instant::now();
        let mut clock = SamplingClock::new(start);
        clock.set_running_at(at(start, 3), false);
        let completed = clock;
        // Target values belong to the Host. Neither action changes job.active().
        for action in ["same target", "lower target"] {
            clock.set_running_at(at(start, 100), false);
            assert_eq!(clock, completed, "{action}");
            assert_eq!(clock.elapsed_at(at(start, 110)), Duration::from_secs(3));
        }
    }

    #[test]
    fn redundant_running_updates_keep_the_original_interval_start() {
        let start = Instant::now();
        let mut clock = SamplingClock::new(start);
        let original = clock;
        for seconds in [1, 2, 10] {
            clock.set_running_at(at(start, seconds), true);
            assert_eq!(clock, original);
        }
        assert_eq!(clock.elapsed_at(at(start, 10)), Duration::from_secs(10));
    }

    #[test]
    fn earlier_timestamps_saturate_without_panicking_or_subtracting_accumulated_time() {
        let start = Instant::now();
        let mut clock = SamplingClock::new(at(start, 10));
        assert_eq!(clock.elapsed_at(at(start, 9)), Duration::ZERO);
        clock.set_running_at(at(start, 9), false);
        assert_eq!(clock.elapsed_at(at(start, 8)), Duration::ZERO);

        clock.reset_at(start);
        clock.set_running_at(at(start, 3), false);
        clock.set_running_at(at(start, 10), true);
        assert_eq!(clock.elapsed_at(at(start, 9)), Duration::from_secs(3));
        clock.set_running_at(at(start, 9), false);
        assert_eq!(clock.elapsed_at(at(start, 100)), Duration::from_secs(3));
    }
}
