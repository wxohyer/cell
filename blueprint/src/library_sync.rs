//! Short-lived synchronization into the original VM instruction, inventory,
//! retained-output and current scheduler slice budgets.
use crate::run_support::RunBudget;
use crate::{LibraryCallError, LibraryCallErrorKind};
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicU32, Ordering},
};
use web_time::Instant;
// Native expands to the original gate; Web labels only its first failure.
macro_rules! sync_gate {
    ($meter:expr, $stage:expr) => {{
        #[cfg(target_arch = "wasm32")]
        {
            $meter.check_gate_phase($stage)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            $meter.check_gate()
        }
    }};
}
#[derive(Clone, Debug)]
pub struct LibrarySyncMeter {
    budget: RunBudget,
    state: Arc<AtomicU32>,
    used: Arc<AtomicU32>,
    slice_limit: u32,
    slice_used: Arc<AtomicU32>,
    deadline: Arc<OnceLock<Instant>>,
    failure: Arc<Mutex<Option<LibraryCallError>>>,
}
impl LibrarySyncMeter {
    #[cfg(test)]
    pub(crate) fn new(budget: RunBudget) -> Result<Self, LibraryCallError> {
        let slice = budget.remaining_steps().min(u32::MAX as usize) as u32;
        Self::new_with_slice(budget, slice)
    }
    pub(crate) fn new_with_slice(
        budget: RunBudget,
        slice_limit: u32,
    ) -> Result<Self, LibraryCallError> {
        budget.retain(1024).map_err(|_| {
            LibraryCallError::new(
                LibraryCallErrorKind::Budget,
                "cell.library.sync_control_budget",
                "synchronous meter control allocation budget",
            )
        })?;
        Ok(Self {
            budget,
            state: Arc::new(AtomicU32::new(0)),
            used: Arc::new(AtomicU32::new(0)),
            slice_limit,
            slice_used: Arc::new(AtomicU32::new(0)),
            deadline: Arc::new(OnceLock::new()),
            failure: Arc::new(Mutex::new(None)),
        })
    }
    fn reject(&self, kind: LibraryCallErrorKind, code: &str, message: &str) -> LibraryCallError {
        let mut failure = self.failure.lock().expect("private meter mutex");
        failure
            .get_or_insert_with(|| LibraryCallError::new(kind, code, message))
            .clone()
    }
    /// The App binds the original advance deadline once. A call cannot renew it.
    pub fn restrict_deadline(&self, deadline: Instant) -> Result<(), LibraryCallError> {
        if self.deadline.set(deadline).is_err() && self.deadline.get() != Some(&deadline) {
            return Err(self.reject(
                LibraryCallErrorKind::Protocol,
                "cell.library.sync_deadline",
                "synchronous deadline already bound",
            ));
        }
        sync_gate!(self, "restrict")
    }
    pub fn failure(&self) -> Option<LibraryCallError> {
        self.failure.lock().expect("private meter mutex").clone()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn check_gate(&self) -> Result<(), LibraryCallError> {
        if let Some(error) = self.failure() {
            return Err(error);
        }
        if self.budget.is_cancelled() {
            return Err(self.reject(
                LibraryCallErrorKind::Cancelled,
                "cell.library.sync_cancelled",
                "original VM execution cancelled",
            ));
        }
        if self
            .deadline
            .get()
            .is_some_and(|deadline| Instant::now() >= *deadline)
        {
            return Err(self.reject(
                LibraryCallErrorKind::Timeout,
                "cell.library.sync_timeout",
                "original application advance deadline expired",
            ));
        }
        Ok(())
    }
    #[cfg(target_arch = "wasm32")]
    pub fn check_gate(&self) -> Result<(), LibraryCallError> {
        self.check_gate_phase("check")
    }
    #[cfg(target_arch = "wasm32")]
    fn check_gate_phase(&self, stage: &'static str) -> Result<(), LibraryCallError> {
        if let Some(error) = self.failure() {
            return Err(error);
        }
        if self.budget.is_cancelled() {
            return Err(self.reject(
                LibraryCallErrorKind::Cancelled,
                "cell.library.sync_cancelled",
                "original VM execution cancelled",
            ));
        }
        if let Some(deadline) = self.deadline.get() {
            let now = Instant::now(); // Reuse the original gate sample, never resample for diagnostics.
            if now >= *deadline {
                let mut failure = self.failure.lock().expect("private meter mutex");
                return Err(failure.get_or_insert_with(|| LibraryCallError::new(
                    LibraryCallErrorKind::Timeout, "cell.library.sync_timeout",
                    format!("original application advance deadline expired; core_gate={{stage:{stage},overdue_us:{},state:{},execution:{},slice:{}}}",
                        now.saturating_duration_since(*deadline).as_micros(),
                        self.state.load(Ordering::SeqCst), self.execution_units_used(), self.slice_steps_used())
                )).clone());
            }
        }
        Ok(())
    }
    /// Failure-only Web diagnostics decorate the same first Timeout record.
    /// They never replace its kind, code, provenance or first-error priority.
    #[cfg(target_arch = "wasm32")]
    pub fn append_timeout_diagnostic(&self, detail: &str) -> Option<LibraryCallError> {
        let mut failure = self.failure.lock().expect("private meter mutex");
        let error = failure.as_mut()?;
        if error.kind == LibraryCallErrorKind::Timeout
            && !error.message.contains("; web_sync_diagnostic={")
        {
            // Keep the total UTF-8 byte length bounded, including closing syntax.
            const PREFIX: &str = "; web_sync_diagnostic={";
            let room = 4096usize.saturating_sub(error.message.len() + PREFIX.len() + 1);
            if room > 0 {
                error.message.push_str(PREFIX);
                let mut end = detail.len().min(room);
                while !detail.is_char_boundary(end) {
                    end -= 1;
                }
                error.message.push_str(&detail[..end]);
                error.message.push('}');
            }
        }
        Some(error.clone())
    }
    fn step(&self) -> Result<(), LibraryCallError> {
        sync_gate!(self, "step.1")?;
        self.slice_used
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |used| {
                used.checked_add(1).filter(|used| *used <= self.slice_limit)
            })
            .map_err(|_| {
                self.reject(
                    LibraryCallErrorKind::Budget,
                    "cell.library.sync_slice_budget",
                    "original scheduler instruction slice exhausted",
                )
            })?;
        self.budget.spend_steps(1).map_err(|_| {
            self.reject(
                LibraryCallErrorKind::Budget,
                "cell.library.sync_budget",
                "original cumulative VM instruction budget exhausted",
            )
        })?;
        sync_gate!(self, "step.2")
    }
    pub fn initialize(&self, units: u32) -> Result<(), LibraryCallError> {
        sync_gate!(self, "initialize.1")?;
        if units == 0
            || units > 500_000
            || self
                .state
                .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return Err(self.reject(
                LibraryCallErrorKind::Protocol,
                "cell.library.sync_meter",
                "invalid initialization order or inventory units",
            ));
        }
        self.step()?; // one actual instance-entry instruction, not module bytes
        self.budget
            .spend_sync_initialization(units as usize)
            .map_err(|_| {
                self.reject(
                    LibraryCallErrorKind::Budget,
                    "cell.library.sync_initialization_budget",
                    "original cumulative VM initialization inventory exhausted",
                )
            })?;
        sync_gate!(self, "initialize.2")?;
        self.state.store(2, Ordering::SeqCst);
        Ok(())
    }
    pub fn reserve_output(&self, bytes: u32) -> Result<(), LibraryCallError> {
        sync_gate!(self, "reserve_output.1")?;
        if bytes != 8
            || self
                .state
                .compare_exchange(2, 3, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return Err(self.reject(
                LibraryCallErrorKind::Protocol,
                "cell.library.sync_meter",
                "invalid output reservation order",
            ));
        }
        // Reserve the bounded scalar acceptance step before entering guest code.
        self.step()?;
        self.budget.retain(8).map_err(|_| {
            self.reject(
                LibraryCallErrorKind::Budget,
                "cell.library.sync_output_budget",
                "original VM scalar output credit exhausted",
            )
        })?;
        sync_gate!(self, "reserve_output.2")?;
        self.state.store(4, Ordering::SeqCst);
        Ok(())
    }
    pub fn charge(&self, units: u32) -> Result<(), LibraryCallError> {
        sync_gate!(self, "charge.1")?;
        if units != 1 || self.state.load(Ordering::SeqCst) != 4 {
            return Err(self.reject(
                LibraryCallErrorKind::Protocol,
                "cell.library.sync_meter",
                "invalid instruction charge order",
            ));
        }
        self.step()?;
        self.used
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |used| {
                used.checked_add(1).filter(|used| *used <= 1_000_000)
            })
            .map_err(|_| {
                self.reject(
                    LibraryCallErrorKind::Budget,
                    "cell.library.sync_budget",
                    "single-call instruction budget exhausted",
                )
            })?;
        sync_gate!(self, "charge.2")
    }
    pub fn remaining_steps(&self) -> usize {
        self.budget.remaining_steps()
    }
    pub fn execution_units_used(&self) -> u32 {
        self.used.load(Ordering::SeqCst)
    }
    pub fn slice_steps_used(&self) -> u32 {
        self.slice_used.load(Ordering::SeqCst)
    }
    pub(crate) fn complete(&self) -> Result<(), LibraryCallError> {
        let state = self.state.swap(5, Ordering::SeqCst);
        sync_gate!(self, "complete.1")?;
        if state != 4 || self.used.load(Ordering::SeqCst) == 0 {
            return Err(self.reject(
                LibraryCallErrorKind::Protocol,
                "cell.library.sync_meter",
                "adapter omitted instance/output/instruction accounting",
            ));
        }
        Ok(())
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn complete_after_sdk(
        &self,
        returned: &'static str,
    ) -> Result<(), LibraryCallError> {
        self.complete().map_err(|error| {
            if error.kind == LibraryCallErrorKind::Timeout {
                self.append_timeout_diagnostic(&format!("sdk_return:{returned}"))
                    .unwrap_or(error)
            } else {
                error
            }
        })
    }
    pub(crate) fn close(&self) {
        self.state.store(5, Ordering::SeqCst);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_vm_slice_inventory_output_and_instruction_units_are_distinct() {
        let budget = RunBudget::default();
        let steps = budget.remaining_steps();
        let inventory = budget.remaining_sync_initialization();
        let meter = LibrarySyncMeter::new_with_slice(budget.clone(), 4).unwrap();
        let bytes = budget.remaining_bytes();
        meter.initialize(60_000).unwrap();
        meter.reserve_output(8).unwrap();
        meter.charge(1).unwrap();
        meter.clone().charge(1).unwrap();
        assert_eq!(budget.remaining_steps(), steps - 4);
        assert_eq!(budget.remaining_sync_initialization(), inventory - 60_000);
        assert_eq!(budget.remaining_bytes(), bytes - 8);
        assert_eq!(meter.slice_steps_used(), 4);
        assert_eq!(meter.execution_units_used(), 2);
        meter.complete().unwrap();
        assert!(meter.charge(1).is_err());
    }
    #[test]
    fn slice_exhaustion_refuses_guest_work_and_retains_first_typed_error() {
        let budget = RunBudget::default();
        let meter = LibrarySyncMeter::new_with_slice(budget.clone(), 2).unwrap();
        meter.initialize(100).unwrap();
        meter.reserve_output(8).unwrap();
        assert_eq!(
            meter.charge(1).unwrap_err().code,
            "cell.library.sync_slice_budget"
        );
        assert_eq!(meter.execution_units_used(), 0);
        assert_eq!(meter.slice_steps_used(), 2);
        assert_eq!(
            meter.complete().unwrap_err().kind,
            LibraryCallErrorKind::Budget
        );
    }
    #[test]
    fn cancellation_and_original_expired_deadline_are_not_budget_or_success() {
        let budget = RunBudget::default();
        let meter = LibrarySyncMeter::new(budget.clone()).unwrap();
        budget.cancel();
        assert_eq!(
            meter.initialize(1).unwrap_err().kind,
            LibraryCallErrorKind::Cancelled
        );
        let meter = LibrarySyncMeter::new(RunBudget::default()).unwrap();
        assert_eq!(
            meter.restrict_deadline(Instant::now()).unwrap_err().kind,
            LibraryCallErrorKind::Timeout
        );
        assert_eq!(
            meter.initialize(1).unwrap_err().kind,
            LibraryCallErrorKind::Timeout
        );
    }
    #[test]
    fn original_shared_inventory_is_cumulative_and_cannot_be_recreated_by_a_call() {
        let limits = crate::ExecutionLimits {
            steps: 2,
            ..Default::default()
        };
        let budget = RunBudget::with_limits(limits);
        assert_eq!(budget.remaining_sync_initialization(), 1_000_000);
        let meter = LibrarySyncMeter::new(budget.clone()).unwrap();
        meter.initialize(500_000).unwrap();
        assert_eq!(budget.remaining_sync_initialization(), 500_000);
        assert!(budget.spend_sync_initialization(500_001).is_err());
        assert_eq!(budget.remaining_sync_initialization(), 500_000);
    }
    #[test]
    fn completion_checks_deadline_after_last_successful_charge() {
        let meter = LibrarySyncMeter::new(RunBudget::default()).unwrap();
        meter.initialize(100).unwrap();
        meter.reserve_output(8).unwrap();
        meter.charge(1).unwrap();
        assert_eq!(
            meter.restrict_deadline(Instant::now()).unwrap_err().kind,
            LibraryCallErrorKind::Timeout
        );
        assert_eq!(
            meter.complete().unwrap_err().kind,
            LibraryCallErrorKind::Timeout
        );
    }
    #[cfg(target_arch = "wasm32")]
    #[wasm_bindgen_test::wasm_bindgen_test]
    fn web_timeout_diagnostic_is_bounded_once_and_survives_original_failure_reselection() {
        let meter = LibrarySyncMeter::new(RunBudget::default()).unwrap();
        meter.restrict_deadline(Instant::now()).unwrap_err();
        meter.failure.lock().unwrap().as_mut().unwrap().field = Some("preserved".into());
        let original = meter.failure().unwrap();
        let decorated = meter.append_timeout_diagnostic(&"中".repeat(5000)).unwrap();
        assert!(decorated.message.len() <= 4096);
        assert_eq!(decorated.kind, original.kind);
        assert_eq!(decorated.code, original.code);
        assert_eq!(decorated.field, original.field);
        assert_eq!(decorated.reference, original.reference);
        assert_eq!(decorated.source, original.source);
        assert!(decorated.message.contains("core_gate={stage:restrict,"));
        assert_eq!(
            decorated.message.matches("; web_sync_diagnostic={").count(),
            1
        );
        assert_eq!(
            meter.append_timeout_diagnostic("must_not_replace"),
            Some(decorated.clone())
        );
        let propagated = meter.clone().failure().unwrap_or(original);
        assert_eq!(propagated, decorated);
        assert_eq!(meter.complete_after_sdk("ok").unwrap_err(), decorated);
    }
    #[cfg(target_arch = "wasm32")]
    #[wasm_bindgen_test::wasm_bindgen_test]
    fn web_timeout_diagnostic_never_overwrites_first_cancelled() {
        let budget = RunBudget::default();
        let meter = LibrarySyncMeter::new(budget.clone()).unwrap();
        budget.cancel();
        let first = meter.initialize(1).unwrap_err();
        assert_eq!(first.kind, LibraryCallErrorKind::Cancelled);
        assert_eq!(
            meter.append_timeout_diagnostic("sdk_kind:Budget"),
            Some(first.clone())
        );
        assert_eq!(meter.restrict_deadline(Instant::now()).unwrap_err(), first);
        assert_eq!(
            meter.complete_after_sdk("declared_business").unwrap_err(),
            first
        );
        assert_eq!(meter.failure(), Some(first));
    }
    #[cfg(target_arch = "wasm32")]
    #[wasm_bindgen_test::wasm_bindgen_test]
    fn web_timeout_diagnostic_identifies_completion_after_each_sdk_return_class() {
        for returned in ["ok", "declared_business"] {
            let meter = LibrarySyncMeter::new(RunBudget::default()).unwrap();
            meter.initialize(100).unwrap();
            meter.reserve_output(8).unwrap();
            meter.charge(1).unwrap();
            // Install an already-expired boundary directly; no sleep or duration threshold.
            meter.deadline.set(Instant::now()).unwrap();
            let error = meter.complete_after_sdk(returned).unwrap_err();
            assert_eq!(error.kind, LibraryCallErrorKind::Timeout);
            assert_eq!(error.code, "cell.library.sync_timeout");
            assert!(error.message.contains("core_gate={stage:complete.1,"));
            assert!(error.message.contains(&format!("sdk_return:{returned}")));
            assert_eq!(meter.failure(), Some(error));
        }
    }
}
