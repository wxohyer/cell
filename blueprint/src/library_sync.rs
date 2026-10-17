//! Short-lived synchronization into the original VM instruction, inventory,
//! retained-output and current scheduler slice budgets.
use crate::run_support::RunBudget;
use crate::{LibraryCallError, LibraryCallErrorKind};
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicU32, Ordering},
};
use web_time::Instant;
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
        self.check_gate()
    }
    pub fn failure(&self) -> Option<LibraryCallError> {
        self.failure.lock().expect("private meter mutex").clone()
    }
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
    fn step(&self) -> Result<(), LibraryCallError> {
        self.check_gate()?;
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
        self.check_gate()
    }
    pub fn initialize(&self, units: u32) -> Result<(), LibraryCallError> {
        self.check_gate()?;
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
        self.check_gate()?;
        self.state.store(2, Ordering::SeqCst);
        Ok(())
    }
    pub fn reserve_output(&self, bytes: u32) -> Result<(), LibraryCallError> {
        self.check_gate()?;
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
        self.check_gate()?;
        self.state.store(4, Ordering::SeqCst);
        Ok(())
    }
    pub fn charge(&self, units: u32) -> Result<(), LibraryCallError> {
        self.check_gate()?;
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
        self.check_gate()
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
        self.check_gate()?;
        if state != 4 || self.used.load(Ordering::SeqCst) == 0 {
            return Err(self.reject(
                LibraryCallErrorKind::Protocol,
                "cell.library.sync_meter",
                "adapter omitted instance/output/instruction accounting",
            ));
        }
        Ok(())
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
}
