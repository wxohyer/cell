//! Optional bounded Native Host timing. These are Instant wall durations, never
//! GPU timestamps. Callbacks retain only this CPU owner and a sequence number.
use crate::cpu_budget::{CpuBudget, CpuOwned, host_cpu_budget};
use crate::cpu_resources::ARC_HEADER;
use crate::work_diagnostics::{WorkDiagnosticsSnapshot, WorkState};
use render::pathtrace::{
    job::EncodedJobWork,
    tracer::{TraceImage, TraceTile},
};
use serde::Serialize;
use std::{
    fmt,
    mem::size_of,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

const HISTOGRAM_BINS: usize = 256;
const DURATIONS: usize = 5;
const ENCODE: usize = 0;
const SUBMIT: usize = 1;
const SUBMIT_CALLBACK: usize = 2;
const CALLBACK_OBSERVED: usize = 3;
const SUBMIT_OBSERVED: usize = 4;

#[derive(Clone)]
pub struct BatchDiagnostics {
    owner: Arc<CpuOwned<Mutex<State>>>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct DurationSummary {
    pub count: u64,
    pub min_seconds: Option<f64>,
    pub mean_seconds: Option<f64>,
    pub max_seconds: Option<f64>,
    /// Inclusive histogram bucket ceilings, not exact sorted percentiles.
    pub p50_upper_seconds: Option<f64>,
    pub p95_upper_seconds: Option<f64>,
    pub p99_upper_seconds: Option<f64>,
    /// Durations beyond the ordinary u64-nanosecond histogram range.
    pub overflow_samples: u64,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct BatchClassSummary {
    pub submitted: u64,
    pub completed: u64,
    pub observed: u64,
    /// Successfully submitted TraceTile pixels; not confirmed completed samples.
    pub sample_pixels: u64,
    pub max_tile: u32,
    /// Encoder/pins setup, encoding and finish scope supplied by the Host.
    pub encode_and_finish: DurationSummary,
    pub submit_call: DurationSummary,
    pub submit_to_callback: DurationSummary,
    pub callback_to_observed: DurationSummary,
    pub submit_to_observed: DurationSummary,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct BatchDiagnosticsSnapshot {
    pub valid: bool,
    pub submitted: u64,
    pub completed: u64,
    pub observed: u64,
    pub sample_pixels: u64,
    pub max_tile: u32,
    pub inconsistent_events: u64,
    pub fallback_observations: u64,
    pub pending_count: u32,
    pub sampling: BatchClassSummary,
    pub non_sampling: BatchClassSummary,
    pub work: WorkDiagnosticsSnapshot,
}

struct Histogram {
    bins: [u64; HISTOGRAM_BINS],
    count: u64,
    total_ns: u128,
    minimum_ns: Option<u128>,
    maximum_ns: u128,
    overflow_samples: u64,
}
impl Histogram {
    fn new() -> Self {
        Self {
            bins: [0; HISTOGRAM_BINS],
            count: 0,
            total_ns: 0,
            minimum_ns: None,
            maximum_ns: 0,
            overflow_samples: 0,
        }
    }
    fn record(&mut self, duration: Duration) -> bool {
        let ns = duration.as_nanos();
        let index = bucket(ns);
        let mut consistent = increment(&mut self.count);
        consistent &= increment(&mut self.bins[index]);
        consistent &= add_u128(&mut self.total_ns, ns);
        self.minimum_ns = Some(self.minimum_ns.map_or(ns, |minimum| minimum.min(ns)));
        self.maximum_ns = self.maximum_ns.max(ns);
        if ns > u64::MAX as u128 {
            consistent &= increment(&mut self.overflow_samples);
        }
        consistent
    }
    fn percentile(&self, percent: u64) -> Option<f64> {
        if self.count == 0 {
            return None;
        }
        let rank = (self.count as u128 * percent as u128).div_ceil(100);
        let mut count = 0u128;
        for (index, &entries) in self.bins.iter().enumerate() {
            count += entries as u128;
            if count >= rank {
                return Some(upper_seconds(bucket_upper_ns(index)));
            }
        }
        // Overflow/inconsistent counters already make the complete snapshot
        // invalid. This defensive fallback never understates an upper bound.
        Some(upper_seconds(Duration::MAX.as_nanos()))
    }
    fn summary(&self) -> DurationSummary {
        DurationSummary {
            count: self.count,
            min_seconds: self.minimum_ns.map(seconds),
            mean_seconds: (self.count != 0).then(|| seconds(self.total_ns) / self.count as f64),
            max_seconds: (self.count != 0).then(|| seconds(self.maximum_ns)),
            p50_upper_seconds: self.percentile(50),
            p95_upper_seconds: self.percentile(95),
            p99_upper_seconds: self.percentile(99),
            overflow_samples: self.overflow_samples,
        }
    }
}

fn bucket(ns: u128) -> usize {
    if ns > u64::MAX as u128 {
        return HISTOGRAM_BINS - 1;
    }
    let ns = ns as u64;
    if ns == 0 {
        return 0;
    }
    let exponent = (63 - ns.leading_zeros()) as usize;
    let base = 1u128 << exponent;
    let quarter = ((ns as u128 - base) * 4 / base) as usize;
    exponent * 4 + quarter.min(3)
}
fn bucket_upper_ns(index: usize) -> u128 {
    // The final open-ended bucket is capped by Duration's representable maximum,
    // so extreme outliers still receive a truthful inclusive upper ceiling.
    if index == HISTOGRAM_BINS - 1 {
        return Duration::MAX.as_nanos();
    }
    let base = 1u128 << (index / 4);
    base + (base * (index as u128 % 4 + 1)).div_ceil(4) - 1
}
fn seconds(ns: u128) -> f64 {
    ns as f64 / 1_000_000_000.
}
fn upper_seconds(ns: u128) -> f64 {
    if ns == 0 {
        0.
    } else {
        // Integer-to-f64 and the division can round down. Two upward ulps cover
        // both conversions without presenting a below-bucket "upper" value.
        seconds(ns).next_up().next_up()
    }
}
fn increment(value: &mut u64) -> bool {
    add_u64(value, 1)
}
fn add_u64(value: &mut u64, amount: u64) -> bool {
    if let Some(next) = value.checked_add(amount) {
        *value = next;
        true
    } else {
        *value = u64::MAX;
        false
    }
}
fn add_u128(value: &mut u128, amount: u128) -> bool {
    if let Some(next) = value.checked_add(amount) {
        *value = next;
        true
    } else {
        *value = u128::MAX;
        false
    }
}

struct ClassState {
    submitted: u64,
    completed: u64,
    observed: u64,
    sample_pixels: u64,
    max_tile: u32,
    durations: [Histogram; DURATIONS],
}
impl ClassState {
    fn new() -> Self {
        Self {
            submitted: 0,
            completed: 0,
            observed: 0,
            sample_pixels: 0,
            max_tile: 0,
            durations: std::array::from_fn(|_| Histogram::new()),
        }
    }
    fn summary(&self) -> BatchClassSummary {
        BatchClassSummary {
            submitted: self.submitted,
            completed: self.completed,
            observed: self.observed,
            sample_pixels: self.sample_pixels,
            max_tile: self.max_tile,
            encode_and_finish: self.durations[ENCODE].summary(),
            submit_call: self.durations[SUBMIT].summary(),
            submit_to_callback: self.durations[SUBMIT_CALLBACK].summary(),
            callback_to_observed: self.durations[CALLBACK_OBSERVED].summary(),
            submit_to_observed: self.durations[SUBMIT_OBSERVED].summary(),
        }
    }
    fn matches(&self) -> bool {
        self.submitted == self.completed
            && self.completed == self.observed
            && self.durations[ENCODE].count == self.submitted
            && self.durations[SUBMIT].count == self.submitted
            && self.durations[SUBMIT_CALLBACK].count == self.completed
            && self.durations[CALLBACK_OBSERVED].count == self.observed
            && self.durations[SUBMIT_OBSERVED].count == self.observed
    }
}

#[derive(Clone, Copy)]
struct Pending {
    sequence: u64,
    class: usize,
    submit_start: Instant,
    completed_at: Option<Instant>,
    work: Option<EncodedJobWork>,
}
struct State {
    work: WorkState,
    classes: [ClassState; 2],
    next_sequence: u64,
    pending: Option<Pending>,
    submitted: u64,
    completed: u64,
    observed: u64,
    inconsistent_events: u64,
    fallback_observations: u64,
}
impl State {
    fn new() -> Self {
        Self {
            work: WorkState::default(),
            classes: std::array::from_fn(|_| ClassState::new()),
            next_sequence: 0,
            pending: None,
            submitted: 0,
            completed: 0,
            observed: 0,
            inconsistent_events: 0,
            fallback_observations: 0,
        }
    }
    fn inconsistent(&mut self) {
        self.inconsistent_events = self.inconsistent_events.saturating_add(1);
    }
    fn elapsed(&mut self, now: Instant, since: Instant) -> Duration {
        match now.checked_duration_since(since) {
            Some(duration) => duration,
            None => {
                self.inconsistent();
                Duration::ZERO
            }
        }
    }
    fn observe(&mut self, now: Instant) -> bool {
        let Some((pending, callback)) = self
            .pending
            .and_then(|pending| pending.completed_at.map(|callback| (pending, callback)))
        else {
            return false;
        };
        // Explicit now may precede mutex acquisition while a callback completed
        // in between. Retain this normal race without fabricating a duration.
        if now < callback {
            return false;
        }
        self.pending = None;
        let callback_delay = self.elapsed(now, callback);
        let total = self.elapsed(now, pending.submit_start);
        let class = &mut self.classes[pending.class];
        let mut consistent = increment(&mut class.observed);
        consistent &= class.durations[CALLBACK_OBSERVED].record(callback_delay);
        consistent &= class.durations[SUBMIT_OBSERVED].record(total);
        consistent &= increment(&mut self.observed);
        if !consistent {
            self.inconsistent();
        }
        if let Some(work) = pending.work {
            self.work.observed(work, pending.sequence, now);
        }
        true
    }
    fn snapshot(&self) -> BatchDiagnosticsSnapshot {
        BatchDiagnosticsSnapshot {
            valid: self.pending.is_none()
                && self.inconsistent_events == 0
                && self.submitted == self.completed
                && self.completed == self.observed
                && self.classes.iter().all(ClassState::matches)
                && self.work.snapshot().valid,
            submitted: self.submitted,
            completed: self.completed,
            observed: self.observed,
            sample_pixels: self.classes[0].sample_pixels,
            max_tile: self.classes[0].max_tile,
            inconsistent_events: self.inconsistent_events,
            fallback_observations: self.fallback_observations,
            pending_count: u32::from(self.pending.is_some()),
            sampling: self.classes[0].summary(),
            non_sampling: self.classes[1].summary(),
            work: self.work.snapshot(),
        }
    }
}

impl BatchDiagnostics {
    pub fn managed_bytes() -> usize {
        size_of::<CpuOwned<Mutex<State>>>() + ARC_HEADER
    }
    pub fn new() -> Result<Self, String> {
        Self::with_budget(host_cpu_budget())
    }
    fn with_budget(budget: &CpuBudget) -> Result<Self, String> {
        let bytes = Self::managed_bytes();
        let mut phase = budget.reserve(bytes).map_err(|error| error.to_string())?;
        let owned = phase
            .own(Mutex::new(State::new()), bytes)
            .map_err(|error| error.to_string())?;
        Ok(Self {
            owner: Arc::new(owned),
        })
    }
    fn state(&self) -> MutexGuard<'_, State> {
        match self.owner.lock() {
            Ok(state) => state,
            Err(poisoned) => {
                let mut state = poisoned.into_inner();
                state.inconsistent();
                state
            }
        }
    }
    /// Convenience registration using the explicit submit-return boundary. Host
    /// code should prefer _at with its actual current observation Instant.
    pub fn on_submitted(
        &self,
        meta: Option<TraceTile>,
        encode_duration: Duration,
        submit_duration: Duration,
        submit_start: Instant,
    ) -> u64 {
        let now = match submit_start.checked_add(submit_duration) {
            Some(now) => now,
            None => {
                self.state().inconsistent();
                submit_start
            }
        };
        self.on_submitted_at(meta, encode_duration, submit_duration, submit_start, now)
    }
    pub fn on_submitted_at(
        &self,
        meta: Option<TraceTile>,
        encode_duration: Duration,
        submit_duration: Duration,
        submit_start: Instant,
        observation_now: Instant,
    ) -> u64 {
        self.on_submitted_inner(
            meta,
            None,
            encode_duration,
            submit_duration,
            submit_start,
            observation_now,
        )
    }
    /// Copy actual Core work into the existing completion mailbox, without
    /// adding another callback or retaining a Job/resource owner.
    pub fn on_submitted_work_at(
        &self,
        work: EncodedJobWork,
        encode_duration: Duration,
        submit_duration: Duration,
        submit_start: Instant,
        observation_now: Instant,
    ) -> u64 {
        self.on_submitted_inner(
            work.sampling_tile,
            Some(work),
            encode_duration,
            submit_duration,
            submit_start,
            observation_now,
        )
    }
    fn on_submitted_inner(
        &self,
        meta: Option<TraceTile>,
        work: Option<EncodedJobWork>,
        encode_duration: Duration,
        submit_duration: Duration,
        submit_start: Instant,
        observation_now: Instant,
    ) -> u64 {
        let mut state = self.state();
        if let Some(callback) = state.pending.and_then(|pending| pending.completed_at) {
            // Use at least the already-visible callback stamp when the supplied
            // clock is stale. These fallback observations are counted explicitly.
            state.observe(observation_now.max(callback));
            if !increment(&mut state.fallback_observations) {
                state.inconsistent();
            }
        } else if state.pending.take().is_some() {
            // Lost/crossed submissions cannot be repaired into valid statistics.
            state.inconsistent();
        }
        if observation_now < submit_start {
            state.inconsistent();
        }
        let sequence = match state.next_sequence.checked_add(1) {
            Some(sequence) => {
                state.next_sequence = sequence;
                sequence
            }
            None => {
                state.inconsistent();
                u64::MAX
            }
        };
        let class_index = usize::from(meta.is_none());
        let class = &mut state.classes[class_index];
        let mut consistent = increment(&mut class.submitted);
        consistent &= class.durations[ENCODE].record(encode_duration);
        consistent &= class.durations[SUBMIT].record(submit_duration);
        if let Some(tile) = meta {
            consistent &= tile.count != 0;
            consistent &= add_u64(&mut class.sample_pixels, tile.count as u64);
            class.max_tile = class.max_tile.max(tile.count);
        }
        consistent &= increment(&mut state.submitted);
        if !consistent {
            state.inconsistent();
        }
        if let Some(work) = work {
            state.work.submitted(work, sequence, submit_start);
        }
        state.pending = Some(Pending {
            work,
            sequence,
            class: class_index,
            submit_start,
            completed_at: None,
        });
        sequence
    }
    pub fn on_completed(&self, sequence: u64, now: Instant) {
        let mut state = self.state();
        let Some(mut pending) = state.pending else {
            state.inconsistent();
            return;
        };
        if pending.sequence != sequence || pending.completed_at.is_some() {
            state.inconsistent();
            return;
        }
        let duration = state.elapsed(now, pending.submit_start);
        pending.completed_at = Some(now);
        state.pending = Some(pending);
        let class = &mut state.classes[pending.class];
        let mut consistent = increment(&mut class.completed);
        consistent &= class.durations[SUBMIT_CALLBACK].record(duration);
        consistent &= increment(&mut state.completed);
        if !consistent {
            state.inconsistent();
        }
        if let Some(work) = pending.work {
            state.work.completed(work, sequence, now);
        }
    }
    pub fn observe(&self, now: Instant) -> bool {
        self.state().observe(now)
    }
    /// Production Host clock is sampled after acquiring the mutex. Synthetic
    /// tests retain the explicit observe(Instant) entry above.
    pub fn observe_now(&self) -> bool {
        let mut state = self.state();
        state.observe(Instant::now())
    }
    pub fn on_preparation_progress(&self, completed: u64, total: u64, now: Instant) {
        self.state()
            .work
            .preparation_progress(completed, total, now);
    }
    pub fn on_image_accepted(&self, serial: u64, image: &TraceImage, now: Instant) {
        let min_spp = image.min_spp();
        let max_spp = image.samples.iter().copied().max().unwrap_or(0);
        self.state().work.image_accepted(
            serial,
            image.epoch,
            image.width,
            image.height,
            min_spp,
            max_spp,
            now,
        );
    }
    pub fn snapshot(&self) -> BatchDiagnosticsSnapshot {
        self.state().snapshot()
    }
}
impl fmt::Debug for BatchDiagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BatchDiagnostics")
            .field("snapshot", &self.snapshot())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }
    fn collector() -> BatchDiagnostics {
        BatchDiagnostics::with_budget(&CpuBudget::new(BatchDiagnostics::managed_bytes())).unwrap()
    }
    #[test]
    fn histogram_quarter_exponent_bounds_empty_and_extreme_outliers() {
        let empty = Histogram::new().summary();
        assert_eq!(empty.count, 0);
        assert_eq!(empty.p95_upper_seconds, None);
        assert_eq!(empty.mean_seconds, None);
        let mut histogram = Histogram::new();
        for ns in 0..4096u128 {
            let index = bucket(ns);
            assert!(index < HISTOGRAM_BINS);
            assert!(bucket_upper_ns(index) >= ns);
        }
        for exponent in 0..64 {
            let base = 1u128 << exponent;
            for ns in [
                base,
                base + base / 4,
                base + base / 2,
                base + base * 3 / 4,
                base * 2 - 1,
            ] {
                assert!(bucket_upper_ns(bucket(ns)) >= ns);
            }
        }
        assert_eq!(bucket(8), 12);
        assert_eq!(bucket(10), 13);
        assert_eq!(bucket(12), 14);
        assert_eq!(bucket(14), 15);
        for ms in 1..=100 {
            assert!(histogram.record(Duration::from_millis(ms)));
        }
        let summary = histogram.summary();
        assert!(summary.p50_upper_seconds.unwrap() >= 0.05);
        assert!(summary.p95_upper_seconds.unwrap() >= 0.095);
        assert!(summary.p99_upper_seconds.unwrap() >= 0.099);
        assert!(summary.p50_upper_seconds <= summary.p95_upper_seconds);
        assert_eq!(summary.min_seconds, Some(0.001));
        assert_eq!(summary.max_seconds, Some(0.1));
        assert!((summary.mean_seconds.unwrap() - 0.0505).abs() < 1e-12);
        let mut outlier = Histogram::new();
        assert!(outlier.record(Duration::MAX));
        let extreme = outlier.summary();
        assert_eq!(extreme.overflow_samples, 1);
        assert!(extreme.p99_upper_seconds.unwrap() >= Duration::MAX.as_secs_f64());
        assert!(serde_json::to_string(&extreme).is_ok());
    }
    #[test]
    fn cycles_keep_sampling_and_non_sampling_durations_and_callback_delay_separate() {
        let diagnostics = collector();
        assert!(diagnostics.snapshot().valid);
        let start = Instant::now();
        let sampling = diagnostics.on_submitted_at(
            Some(TraceTile {
                start: 17,
                count: 128,
            }),
            Duration::from_millis(2),
            Duration::from_millis(1),
            start,
            at(start, 1),
        );
        assert!(!diagnostics.snapshot().valid);
        assert!(!diagnostics.observe(at(start, 4)));
        diagnostics.on_completed(sampling, at(start, 10));
        assert!(!diagnostics.snapshot().valid);
        assert!(diagnostics.observe(at(start, 30)));
        let non = diagnostics.on_submitted(
            None,
            Duration::from_millis(3),
            Duration::from_millis(1),
            at(start, 40),
        );
        diagnostics.on_completed(non, at(start, 45));
        assert!(diagnostics.observe(at(start, 49)));
        let summary = diagnostics.snapshot();
        assert!(summary.valid);
        assert_eq!(
            (summary.submitted, summary.completed, summary.observed),
            (2, 2, 2)
        );
        assert_eq!(summary.sample_pixels, 128);
        assert_eq!(summary.sampling.max_tile, 128);
        assert_eq!(summary.non_sampling.sample_pixels, 0);
        assert_eq!(summary.sampling.submit_to_callback.mean_seconds, Some(0.01));
        assert_eq!(
            summary.sampling.callback_to_observed.mean_seconds,
            Some(0.02)
        );
        assert_eq!(summary.sampling.submit_to_observed.mean_seconds, Some(0.03));
        assert_eq!(
            summary.non_sampling.submit_to_callback.mean_seconds,
            Some(0.005)
        );
        assert_eq!(
            summary.non_sampling.callback_to_observed.mean_seconds,
            Some(0.004)
        );
        assert!(serde_json::to_string(&summary).is_ok());
    }
    #[test]
    fn registration_observes_a_post_poll_completion_before_replacing_its_mailbox() {
        let diagnostics = collector();
        let start = Instant::now();
        let first = diagnostics.on_submitted(None, Duration::ZERO, Duration::ZERO, start);
        diagnostics.on_completed(first, at(start, 10));
        let second = diagnostics.on_submitted_at(
            Some(TraceTile {
                start: 0,
                count: 32,
            }),
            Duration::ZERO,
            Duration::from_millis(1),
            at(start, 20),
            at(start, 21),
        );
        let pending = diagnostics.snapshot();
        assert_eq!(pending.fallback_observations, 1);
        assert_eq!(pending.non_sampling.observed, 1);
        assert_eq!(
            pending.non_sampling.callback_to_observed.mean_seconds,
            Some(0.011)
        );
        assert_eq!(pending.inconsistent_events, 0);
        diagnostics.on_completed(second, at(start, 25));
        diagnostics.observe(at(start, 30));
        assert!(diagnostics.snapshot().valid);
    }
    #[test]
    fn a_clock_captured_before_lock_does_not_consume_a_later_callback() {
        let diagnostics = collector();
        let start = Instant::now();
        let first = diagnostics.on_submitted(None, Duration::ZERO, Duration::ZERO, start);
        let before_lock = at(start, 10);
        diagnostics.on_completed(first, at(start, 11));
        assert!(!diagnostics.observe(before_lock));
        let waiting = diagnostics.snapshot();
        assert_eq!(waiting.pending_count, 1);
        assert_eq!(waiting.observed, 0);
        assert_eq!(waiting.inconsistent_events, 0);
        assert!(diagnostics.observe(at(start, 15)));
        let observed = diagnostics.snapshot();
        assert!(observed.valid);
        assert_eq!(
            observed.non_sampling.callback_to_observed.mean_seconds,
            Some(0.004)
        );

        let second = diagnostics.on_submitted(None, Duration::ZERO, Duration::ZERO, at(start, 20));
        diagnostics.on_completed(second, at(start, 30));
        // A stale explicit fallback clock is clamped to the known-visible stamp.
        let third = diagnostics.on_submitted_at(
            None,
            Duration::ZERO,
            Duration::ZERO,
            at(start, 25),
            at(start, 26),
        );
        let fallback = diagnostics.snapshot();
        assert_eq!(fallback.fallback_observations, 1);
        assert_eq!(fallback.inconsistent_events, 0);
        assert_eq!(fallback.observed, 2);
        diagnostics.on_completed(third, at(start, 35));
        diagnostics.observe(at(start, 36));
        assert!(diagnostics.snapshot().valid);
    }
    #[test]
    fn poisoned_state_and_counter_overflow_remain_invalid_without_panicking() {
        let diagnostics = collector();
        {
            let mut state = diagnostics.state();
            state.submitted = u64::MAX;
        }
        let start = Instant::now();
        let sequence = diagnostics.on_submitted(None, Duration::ZERO, Duration::ZERO, start);
        diagnostics.on_completed(sequence, at(start, 1));
        diagnostics.observe(at(start, 2));
        assert!(!diagnostics.snapshot().valid);
        assert!(diagnostics.snapshot().inconsistent_events > 0);

        let diagnostics = collector();
        let owner = diagnostics.clone();
        let thread = std::thread::spawn(move || {
            let _guard = owner.owner.lock().unwrap();
            panic!("synthetic poisoned diagnostics mutex");
        });
        assert!(thread.join().is_err());
        let sequence = diagnostics.on_submitted(None, Duration::ZERO, Duration::ZERO, start);
        diagnostics.on_completed(sequence, at(start, 1));
        diagnostics.observe(at(start, 2));
        assert!(!diagnostics.snapshot().valid);
        assert!(diagnostics.snapshot().inconsistent_events > 0);
    }
    #[test]
    fn overwritten_late_duplicate_or_reversed_events_never_look_valid() {
        let start = Instant::now();
        for scenario in ["overwrite", "duplicate", "late", "reverse"] {
            let diagnostics = collector();
            let first = diagnostics.on_submitted(None, Duration::ZERO, Duration::ZERO, start);
            match scenario {
                "overwrite" => {
                    diagnostics.on_submitted(None, Duration::ZERO, Duration::ZERO, at(start, 1));
                }
                "duplicate" => {
                    diagnostics.on_completed(first, at(start, 2));
                    diagnostics.on_completed(first, at(start, 3));
                }
                "late" => {
                    diagnostics.on_completed(first + 1, at(start, 2));
                    diagnostics.on_completed(first, at(start, 3));
                }
                _ => {
                    diagnostics.on_completed(first, start - Duration::from_millis(1));
                }
            }
            diagnostics.observe(at(start, 10));
            let summary = diagnostics.snapshot();
            assert!(!summary.valid, "{scenario}");
            assert!(summary.inconsistent_events > 0, "{scenario}");
        }
        let diagnostics = collector();
        diagnostics.on_completed(1, start);
        assert!(!diagnostics.snapshot().valid);
    }
    #[test]
    fn callback_clone_retains_the_cpu_owner_until_its_last_release() {
        let bytes = BatchDiagnostics::managed_bytes();
        let budget = CpuBudget::new(bytes);
        let diagnostics = BatchDiagnostics::with_budget(&budget).unwrap();
        assert_eq!(budget.stats().unwrap().used, bytes);
        let start = Instant::now();
        let sequence = diagnostics.on_submitted(None, Duration::ZERO, Duration::ZERO, start);
        let callback_owner = diagnostics.clone();
        let callback = move || {
            callback_owner.on_completed(sequence, at(start, 1));
            drop(callback_owner);
        };
        drop(diagnostics);
        assert_eq!(budget.stats().unwrap().used, bytes);
        assert!(BatchDiagnostics::with_budget(&budget).is_err());
        callback();
        assert_eq!(budget.stats().unwrap().used, 0);
        assert_eq!(
            BatchDiagnostics::with_budget(&budget)
                .unwrap()
                .snapshot()
                .submitted,
            0
        );
    }
}
