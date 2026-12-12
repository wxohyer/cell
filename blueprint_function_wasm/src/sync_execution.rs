//! Platform-neutral per-invocation identity, cancellation and semantic budgets.
//! No guest state or application authority is minted by these data/guard types.
use crate::sync_policy::{
    CertifiedSyncModule, MAX_EXECUTION_UNITS, MAX_INIT_UNITS, MAX_OUTPUT_BYTES, OUTPUT_BYTES,
};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};
#[cfg(all(target_arch = "wasm32", feature = "web-backend"))]
use wasm_bindgen::prelude::wasm_bindgen;

#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
pub(crate) const MAX_FUEL: u64 = 64_000_000;
pub(crate) const MAX_WALL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReuseMode {
    #[default]
    Fresh,
    /// One idle Store/Instance, restricted to the frozen exact caller identity.
    QualifiedOneSlot,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureKind {
    Business,
    Identity,
    Permission,
    Input,
    Budget,
    Fuel,
    Deadline,
    Cancelled,
    Trap,
    Protocol,
    Unavailable,
}
#[derive(Clone, Debug)]
pub struct SyncError {
    pub kind: FailureKind,
    /// Valid only for a verified typed signal in the independent errors profile.
    /// The original frozen catalog, not guest strings, owns its code/description.
    pub business_index: Option<u32>,
    pub gas_used: u32,
    pub gas_remaining: u32,
    pub initialization_remaining: u64,
    pub output_remaining_bytes: u32,
    pub message: String,
}
impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}
impl std::error::Error for SyncError {}
pub(crate) fn error(kind: FailureKind, message: impl AsRef<str>) -> SyncError {
    SyncError {
        kind,
        business_index: None,
        gas_used: 0,
        gas_remaining: 0,
        initialization_remaining: 0,
        output_remaining_bytes: 0,
        message: message.as_ref().chars().take(1024).collect(),
    }
}
/// Data supplied by the application's current authority adapter, never by a guest.
/// The binding includes package/original module/contract/entry/policy/derived bytes.
/// These opaque owner/source bytes do not mint a Run, grant, ticket, or TypeSource.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallIdentity {
    pub(crate) binding: String,
    owner: [u8; 96],
    source: [u8; 48],
    grant_generation: u64,
}
impl CallIdentity {
    pub fn new(
        cert: &CertifiedSyncModule,
        owner: [u8; 96],
        source: [u8; 48],
        grant_generation: u64,
    ) -> Result<Self, SyncError> {
        if grant_generation == 0 {
            return Err(error(FailureKind::Identity, "zero grant generation"));
        }
        Ok(Self {
            binding: cert.binding_digest().into(),
            owner,
            source,
            grant_generation,
        })
    }
    pub fn binding_digest(&self) -> &str {
        &self.binding
    }
    pub fn owner(&self) -> &[u8; 96] {
        &self.owner
    }
    pub fn source(&self) -> &[u8; 48] {
        &self.source
    }
    pub fn grant_generation(&self) -> u64 {
        self.grant_generation
    }
    /// Only immutable Run/Owner/Instance identity belongs in an idle pool key.
    /// InvocationId and TaskId are deliberately absent from this retained value.
    pub fn reuse_scope(&self) -> CallScope {
        let mut owner = [0; 64];
        owner.copy_from_slice(&self.owner[..64]);
        CallScope {
            binding: self.binding.clone(),
            owner,
            source: self.source,
            grant_generation: self.grant_generation,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallScope {
    binding: String,
    owner: [u8; 64],
    source: [u8; 48],
    grant_generation: u64,
}
impl CallScope {
    pub fn accepts(&self, identity: &CallIdentity) -> bool {
        self.binding == identity.binding
            && self.owner == identity.owner[..64]
            && self.source == identity.source
            && self.grant_generation == identity.grant_generation
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorizationStage {
    BeforeExecution,
    BeforeAcceptance,
}
/// Synchronous debits against the caller's existing VM/Run budget. A false return
/// prevents guest work; the executor never constructs or resets the caller's meter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncCharge {
    Initialize(u32),
    Output(u32),
    Execution(u32),
}
pub type ChargeHook = Arc<dyn Fn(SyncCharge) -> bool + Send + Sync>;
/// Original admission is consumed once; queue wait cannot renew the call wall window.
pub struct CallAdmission {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) at: Instant,
    #[cfg(target_arch = "wasm32")]
    at_ms: f64,
}
impl CallAdmission {
    pub fn begin() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self { at: Instant::now() }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                at_ms: web_clock_ms(),
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn web_window(&self, wall: Duration) -> Result<WebCallWindow, SyncError> {
        WebCallWindow::new(self.at_ms, wall)
    }
    pub fn elapsed(&self) -> Duration {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.at.elapsed()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let ms = web_clock_ms() - self.at_ms;
            if ms.is_finite() && ms >= 0.0 {
                Duration::try_from_secs_f64(ms / 1000.0).unwrap_or(Duration::MAX)
            } else {
                Duration::MAX
            }
        }
    }
}
#[cfg(all(target_arch = "wasm32", feature = "web-backend"))]
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace=performance,js_name=now)]
    fn sync_performance_now() -> f64;
}
#[cfg(all(target_arch = "wasm32", feature = "web-backend"))]
pub(crate) fn web_clock_ms() -> f64 {
    sync_performance_now()
}
#[cfg(all(target_arch = "wasm32", not(feature = "web-backend")))]
pub(crate) fn web_clock_ms() -> f64 {
    f64::NAN
}
#[derive(Clone, Default)]
pub struct Cancellation {
    state: Arc<AtomicU8>,
    #[cfg(any(
        all(not(target_arch = "wasm32"), feature = "native-backend"),
        all(target_arch = "wasm32", feature = "web-backend")
    ))]
    claimed: Arc<std::sync::atomic::AtomicBool>,
}
impl Cancellation {
    pub fn cancel(&self) {
        let _ = self
            .state
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
    }
    pub fn is_cancelled(&self) -> bool {
        self.state.load(Ordering::Acquire) == 1
    }
}
#[derive(Clone, Copy, Debug)]
pub struct CallBudget {
    pub gas: u32,
    pub engine_fuel: u64,
    pub wall: Duration,
}
impl Default for CallBudget {
    fn default() -> Self {
        Self {
            gas: 1000,
            engine_fuel: 1_000_000,
            wall: MAX_WALL,
        }
    }
}
/// Cumulative semantic work/output reservation. Creating a new frame never resets this ledger.
/// Payload bytes describe numeric output only; they do not claim to bound Rust/engine heap or RSS.
#[derive(Debug)]
pub struct Ledger {
    pub(crate) initialization_remaining: u64,
    pub(crate) gas_remaining: u32,
    pub(crate) output_remaining: u32,
}
impl Ledger {
    pub fn new(initialization_units: u64, gas: u32, output_bytes: u32) -> Result<Self, SyncError> {
        let max_initialization =
            u64::from(MAX_INIT_UNITS) * u64::from(MAX_OUTPUT_BYTES / OUTPUT_BYTES);
        if initialization_units > max_initialization
            || gas > MAX_EXECUTION_UNITS
            || output_bytes > MAX_OUTPUT_BYTES
        {
            return Err(error(FailureKind::Budget, "ledger exceeds policy"));
        }
        Ok(Self {
            initialization_remaining: initialization_units,
            gas_remaining: gas,
            output_remaining: output_bytes,
        })
    }
    pub fn initialization_remaining(&self) -> u64 {
        self.initialization_remaining
    }
    pub fn gas_remaining(&self) -> u32 {
        self.gas_remaining
    }
    pub fn output_remaining_bytes(&self) -> u32 {
        self.output_remaining
    }
}

// Static package validation has no executor and never claims a cancellation token.
#[cfg(any(
    all(not(target_arch = "wasm32"), feature = "native-backend"),
    all(target_arch = "wasm32", feature = "web-backend")
))]
mod backend {
    use super::*;
    pub(crate) fn business_error(index: u32) -> SyncError {
        let mut failure = error(
            FailureKind::Business,
            "declared synchronous business signal",
        );
        failure.business_index = Some(index);
        failure
    }

    impl Cancellation {
        pub(crate) fn is_active(&self) -> bool {
            self.state.load(Ordering::Acquire) == 0
        }
        pub(crate) fn accept(&self) -> bool {
            self.state
                .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        }
        /// Exactly one invocation may ever bind this token, including failed/unwound calls.
        pub(crate) fn claim(&self) -> Option<CancellationClaim> {
            self.claimed
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .ok()
                .map(|_| CancellationClaim(self.clone()))
        }
    }
    pub(crate) struct CancellationClaim(Cancellation);
    impl Drop for CancellationClaim {
        fn drop(&mut self) {
            let _ = self
                .0
                .state
                .compare_exchange(0, 3, Ordering::AcqRel, Ordering::Acquire);
        }
    }
    impl Ledger {
        pub(crate) fn annotate(&self, mut failure: SyncError, used: u32) -> SyncError {
            failure.gas_used = used;
            failure.gas_remaining = self.gas_remaining;
            failure.initialization_remaining = self.initialization_remaining;
            failure.output_remaining_bytes = self.output_remaining;
            failure
        }
    }
}
#[cfg(any(
    all(not(target_arch = "wasm32"), feature = "native-backend"),
    all(target_arch = "wasm32", feature = "web-backend")
))]
pub(crate) use backend::business_error;

#[derive(Clone, Copy, Debug, Default)]
pub struct Statistics {
    pub instances_created: u64,
    pub instances_reused: u64,
    pub instances_discarded: u64,
    pub calls_completed: u64,
    pub idle_instances: usize,
}
#[derive(Clone, Debug)]
pub struct CallMetrics {
    pub instance_id: u64,
    pub reused: bool,
    pub instantiate: Duration,
    pub execution: Duration,
    pub total: Duration,
    pub initialization_units: u32,
    pub initialization_remaining: u64,
    pub gas_used: u32,
    pub gas_remaining: u32,
    pub output_remaining_bytes: u32,
}
/// A copied primitive result. The caller's original output credit guard survives with this object.
pub struct SyncOutput {
    pub(crate) value: f64,
    pub metrics: CallMetrics,
    pub(crate) _output_credit: Box<dyn Send>,
}
impl SyncOutput {
    pub fn value(&self) -> f64 {
        self.value
    }
}
impl fmt::Debug for SyncOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncOutput")
            .field("value", &self.value)
            .field("metrics", &self.metrics)
            .finish_non_exhaustive()
    }
}

#[cfg(any(test, target_arch = "wasm32"))]
fn web_deadline_from_admission(at_ms: f64, wall: Duration) -> Result<f64, SyncError> {
    if !at_ms.is_finite() || at_ms < 0.0 || wall.is_zero() || wall > MAX_WALL {
        return Err(error(
            FailureKind::Deadline,
            "invalid original admission clock or wall",
        ));
    }
    let deadline = at_ms + wall.as_secs_f64() * 1000.0;
    if !deadline.is_finite() || deadline <= at_ms {
        return Err(error(
            FailureKind::Deadline,
            "original admission deadline is not representable",
        ));
    }
    Ok(deadline)
}

/// A fixed original-admission window. No per-instruction Duration conversion,
/// timer renewal, or guest state is retained here.
#[cfg(any(test, target_arch = "wasm32"))]
#[derive(Clone, Copy)]
pub(crate) struct WebCallWindow {
    start_ms: f64,
    end_ms: f64,
}
#[cfg(any(test, target_arch = "wasm32"))]
impl WebCallWindow {
    fn new(start_ms: f64, wall: Duration) -> Result<Self, SyncError> {
        let original_end = web_deadline_from_admission(start_ms, wall)?;
        // elapsed() rounded to nanoseconds before comparing with wall. Reserve
        // one nanosecond, then round every f64 operation downward, so direct
        // clock comparisons cannot admit work that the old predicate rejected.
        // Unrepresentable short windows fail closed instead of extending time.
        let conservative_wall = wall
            .checked_sub(Duration::from_nanos(1))
            .filter(|wall| !wall.is_zero())
            .ok_or_else(|| error(FailureKind::Deadline, "original call window is too short"))?;
        let seconds = conservative_wall.as_secs_f64().next_down();
        let span_ms = (seconds * 1000.0).next_down();
        let end_ms = (start_ms + span_ms).next_down().min(original_end);
        if !end_ms.is_finite() || end_ms <= start_ms {
            return Err(error(
                FailureKind::Deadline,
                "original call window is not representable",
            ));
        }
        Ok(Self { start_ms, end_ms })
    }
    fn contains(&self, now_ms: f64) -> bool {
        now_ms.is_finite() && self.start_ms <= now_ms && now_ms < self.end_ms
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn is_live(&self) -> bool {
        self.contains(web_clock_ms())
    }
}

#[cfg(test)]
mod web_call_window_tests {
    use super::*;

    #[test]
    fn sync_web_window_checks_never_renew_original_admission() {
        let window = WebCallWindow::new(100.0, Duration::from_millis(2)).unwrap();
        assert!(window.contains(100.0));
        assert!(window.contains(101.8));
        assert!(window.end_ms < 102.0);
        assert!(!window.contains(window.end_ms));
        // Repeated setup/charge/acceptance checks use this same frozen endpoint.
        for now in [102.0, 102.1, 1000.0] {
            assert!(!window.contains(now));
            assert_eq!(
                window.end_ms,
                WebCallWindow::new(100.0, Duration::from_millis(2))
                    .unwrap()
                    .end_ms
            );
        }
    }

    #[test]
    fn sync_web_window_rejects_invalid_clock_and_unrepresentable_wall() {
        for start in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -1.0,
            f64::MAX,
            1e30,
        ] {
            assert!(WebCallWindow::new(start, Duration::from_millis(2)).is_err());
        }
        for wall in [
            Duration::ZERO,
            Duration::from_nanos(1),
            MAX_WALL + Duration::from_nanos(1),
        ] {
            assert!(WebCallWindow::new(100.0, wall).is_err());
        }
        let window = WebCallWindow::new(100.0, Duration::from_millis(2)).unwrap();
        for now in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 99.999] {
            assert!(!window.contains(now));
        }
    }

    #[test]
    fn sync_web_window_admission_implies_old_duration_predicate() {
        for start in [0.0, 100.0, 1e6, 1e9, 1e12] {
            for wall in [Duration::from_micros(1), Duration::from_millis(2), MAX_WALL] {
                let window = WebCallWindow::new(start, wall).unwrap();
                let old_end = start + wall.as_secs_f64() * 1000.0;
                let probes = [
                    start.next_down(),
                    start,
                    start.next_up(),
                    window.end_ms.next_down(),
                    window.end_ms,
                    window.end_ms.next_up(),
                    old_end.next_down(),
                    old_end,
                    old_end.next_up(),
                    old_end - 0.000_000_25,
                    old_end - 0.000_000_75,
                ];
                for now in probes {
                    if window.contains(now) {
                        let old_elapsed = Duration::try_from_secs_f64((now - start) / 1000.0)
                            .unwrap_or(Duration::MAX);
                        assert!(
                            old_elapsed < wall,
                            "start={start:?}, wall={wall:?}, now={now:?}"
                        );
                    }
                }
            }
        }
        // The old conversion already rejects the last quarter nanosecond.
        let wall = Duration::from_millis(2);
        let near_old_end = 102.0 - 0.000_000_25;
        assert!(Duration::try_from_secs_f64((near_old_end - 100.0) / 1000.0).unwrap() >= wall);
        assert!(
            !WebCallWindow::new(100.0, wall)
                .unwrap()
                .contains(near_old_end)
        );
    }
}

#[cfg(test)]
mod admission_deadline_tests {
    use super::*;
    #[test]
    fn sync_web_deadline_keeps_original_anchor_after_backend_validation() {
        // A=100ms; backend start=100.6, validation ends=101.8, wall=2ms.
        let deadline = web_deadline_from_admission(100.0, Duration::from_millis(2)).unwrap();
        assert_eq!(deadline, 102.0);
        assert!(101.8 < deadline);
        // Former start + (wall - late elapsed) = 100.8ms: already expired.
        assert!(100.6 + (2.0 - 1.8) < 101.8);
        // Reusing the original anchor cannot renew time after it expires.
        assert!(102.1 >= web_deadline_from_admission(100.0, Duration::from_millis(2)).unwrap());
    }
    #[test]
    fn sync_web_deadline_rejects_invalid_or_unrepresentable_clock() {
        for at in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, f64::MAX] {
            assert!(web_deadline_from_admission(at, Duration::from_millis(2)).is_err());
        }
        assert!(web_deadline_from_admission(100.0, Duration::ZERO).is_err());
        assert!(web_deadline_from_admission(100.0, MAX_WALL + Duration::from_nanos(1)).is_err());
    }
}
