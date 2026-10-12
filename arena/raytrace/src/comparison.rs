//! Native same-time comparison policy. The window begins when the Host starts
//! its sampling pump, excludes source/compile setup, and includes Host waiting.
//! Expiration requests the next full sweep; it is not GPU-time preemption.
use std::time::{Duration, Instant};

const MIN_SECONDS: f64 = 0.001;
const MAX_SECONDS: f64 = 3600.;

pub fn parse_comparison_seconds(value: &str) -> Result<Duration, String> {
    let seconds = value
        .parse::<f64>()
        .map_err(|_| "comparison seconds must be a finite number in 0.001..=3600".to_string())?;
    if !seconds.is_finite() || !(MIN_SECONDS..=MAX_SECONDS).contains(&seconds) {
        return Err("comparison seconds must be a finite number in 0.001..=3600".into());
    }
    Duration::try_from_secs_f64(seconds).map_err(|error| error.to_string())
}

/// Fixed-size Host state; no Scene, Job, device, callbacks or author parameters.
pub struct ComparisonBudget {
    limit: Duration,
    started: Instant,
    last_observed: Instant,
    expired: bool,
    stop_snapshot: Option<u64>,
}
impl ComparisonBudget {
    /// The Host supplies its sampling-stage start, after source/pipeline setup.
    pub fn new(limit: Duration, sampling_started: Instant) -> Result<Self, String> {
        if limit < Duration::from_millis(1) || limit > Duration::from_secs(3600) {
            return Err("comparison duration must be in 0.001..=3600 seconds".into());
        }
        Ok(Self {
            limit,
            started: sampling_started,
            last_observed: sampling_started,
            expired: false,
            stop_snapshot: None,
        })
    }
    pub fn limit(&self) -> Duration {
        self.limit
    }
    pub fn elapsed(&self) -> Duration {
        // Every update is checked against the previous monotonic observation.
        self.last_observed.duration_since(self.started)
    }
    /// Remains requested until a full-sweep snapshot is recorded. Expiration
    /// before the first sweep must not publish a partial image or cancel the Job.
    pub fn stop_requested(&mut self, now: Instant) -> Result<bool, String> {
        if now.checked_duration_since(self.last_observed).is_none() {
            return Err("comparison clock moved backwards".into());
        }
        self.last_observed = now;
        self.expired |= self.elapsed() >= self.limit;
        Ok(self.expired && self.stop_snapshot.is_none())
    }
    /// Record only the serial actually returned by advance_for_comparison.
    /// Target completion produces no comparison serial and needs no recording.
    pub fn record_stop_snapshot(&mut self, serial: u64) -> Result<(), String> {
        if !self.expired || self.stop_snapshot.is_some() || serial == 0 {
            return Err("comparison stop snapshot is premature, repeated or invalid".into());
        }
        self.stop_snapshot = Some(serial);
        Ok(())
    }
    pub fn stop_snapshot(&self) -> Option<u64> {
        self.stop_snapshot
    }
}

/// Optional-budget convenience; ordinary runs never request comparison stops.
pub fn stop_requested(budget: Option<&mut ComparisonBudget>, now: Instant) -> Result<bool, String> {
    budget.map_or(Ok(false), |budget| budget.stop_requested(now))
}

/// Public completed_spp increments only when a complete GPU sweep is retired.
/// Reaching the original target retains the ordinary final readback schedule.
pub(crate) fn should_stop_after_sweep(before: u32, completed: u32, target: u32) -> bool {
    completed > before && completed > 0 && completed < target
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_bounds_reject_nonfinite_and_invalid_values() {
        assert_eq!(
            parse_comparison_seconds("0.001").unwrap(),
            Duration::from_millis(1)
        );
        assert_eq!(
            parse_comparison_seconds("3600").unwrap(),
            Duration::from_secs(3600)
        );
        for value in [
            "", "no", "NaN", "inf", "-inf", "0", "-1", "0.000999", "3600.001",
        ] {
            assert!(parse_comparison_seconds(value).is_err(), "{value}");
        }
        let now = Instant::now();
        assert!(ComparisonBudget::new(Duration::ZERO, now).is_err());
        assert!(ComparisonBudget::new(Duration::from_secs(3601), now).is_err());
    }

    #[test]
    fn ordinary_none_never_requests_a_stop() {
        let now = Instant::now();
        assert!(!stop_requested(None, now).unwrap());
        assert!(!stop_requested(None, now + Duration::from_secs(4000)).unwrap());
    }

    #[test]
    fn expiration_is_sticky_until_exactly_one_stop_snapshot() {
        let start = Instant::now();
        let mut budget = ComparisonBudget::new(Duration::from_secs(1), start).unwrap();
        assert_eq!(budget.limit(), Duration::from_secs(1));
        assert!(
            !budget
                .stop_requested(start + Duration::from_millis(999))
                .unwrap()
        );
        assert!(budget.record_stop_snapshot(1).is_err());
        assert!(
            budget
                .stop_requested(start + Duration::from_secs(1))
                .unwrap()
        );
        assert!(
            budget
                .stop_requested(start + Duration::from_secs(2))
                .unwrap()
        );
        assert!(budget.record_stop_snapshot(0).is_err());
        budget.record_stop_snapshot(7).unwrap();
        assert_eq!(budget.stop_snapshot(), Some(7));
        assert!(budget.record_stop_snapshot(7).is_err());
        assert!(
            !budget
                .stop_requested(start + Duration::from_secs(3))
                .unwrap()
        );
        assert_eq!(budget.elapsed(), Duration::from_secs(3));
    }

    #[test]
    fn expired_budget_waits_for_a_new_full_sweep_and_keeps_target_completion_normal() {
        let start = Instant::now();
        let mut budget = ComparisonBudget::new(Duration::from_millis(1), start).unwrap();
        assert!(
            budget
                .stop_requested(start + Duration::from_secs(1))
                .unwrap()
        );
        assert!(!should_stop_after_sweep(0, 0, 64));
        assert!(!should_stop_after_sweep(1, 1, 64));
        assert!(should_stop_after_sweep(0, 1, 64));
        assert!(should_stop_after_sweep(62, 63, 64));
        assert!(!should_stop_after_sweep(63, 64, 64));
        assert!(!should_stop_after_sweep(0, 1, 1));
        assert!(!should_stop_after_sweep(0, 1, 0));
        assert!(!should_stop_after_sweep(4, 3, 64));
        // Partial/target cases do not pretend to have emitted a stop snapshot.
        assert_eq!(budget.stop_snapshot(), None);
    }

    #[test]
    fn backwards_clock_is_rejected_without_mutating_elapsed_or_expiration() {
        let start = Instant::now();
        let mut budget = ComparisonBudget::new(Duration::from_secs(1), start).unwrap();
        assert!(
            !budget
                .stop_requested(start + Duration::from_millis(500))
                .unwrap()
        );
        assert!(
            budget
                .stop_requested(start + Duration::from_millis(499))
                .is_err()
        );
        assert_eq!(budget.elapsed(), Duration::from_millis(500));
        assert!(
            budget
                .stop_requested(start + Duration::from_secs(1))
                .unwrap()
        );
        assert!(
            budget
                .stop_requested(start + Duration::from_millis(999))
                .is_err()
        );
        assert!(
            budget
                .stop_requested(start + Duration::from_secs(1))
                .unwrap()
        );
    }
}
