//! Bounded synchronous Native Host wall clocks for actual source scopes.
//! No per-asset event log; parent and child spans overlap.
use crate::{
    cpu_budget::{CpuBudget, CpuOwned},
    source_observation::{SourceEvent, SourceOutcome, SourcePhase},
};
use serde::Serialize;
use std::{
    cell::RefCell,
    mem::size_of,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Default)]
struct Slot {
    begun: u64,
    success: u64,
    unavailable: u64,
    elapsed: Duration,
    active: Option<Instant>,
}
struct State {
    slots: [Slot; SourcePhase::COUNT],
    stack: [Option<SourcePhase>; SourcePhase::COUNT],
    depth: usize,
    inconsistent: u64,
}
impl State {
    fn new() -> Self {
        Self {
            slots: [Slot::default(); SourcePhase::COUNT],
            stack: [None; SourcePhase::COUNT],
            depth: 0,
            inconsistent: 0,
        }
    }
    fn invalid(&mut self) {
        self.inconsistent = self.inconsistent.saturating_add(1);
    }
    fn observe(&mut self, event: SourceEvent, now: Instant) {
        match event {
            SourceEvent::Begin(phase) => {
                let slot = &mut self.slots[phase.index()];
                if slot.active.is_some()
                    || self.depth == SourcePhase::COUNT
                    || slot.begun == u64::MAX
                {
                    self.invalid();
                    return;
                }
                slot.active = Some(now);
                slot.begun += 1;
                self.stack[self.depth] = Some(phase);
                self.depth += 1;
            }
            SourceEvent::End(phase, outcome) => {
                if outcome == SourceOutcome::HandledUnavailable
                    && phase != SourcePhase::RasterPreparation
                {
                    self.invalid();
                    return;
                }
                if self.depth == 0 || self.stack[self.depth - 1] != Some(phase) {
                    self.invalid();
                    return;
                }
                let slot = &mut self.slots[phase.index()];
                let Some(duration) = slot
                    .active
                    .and_then(|start| now.checked_duration_since(start))
                else {
                    self.invalid();
                    return;
                };
                let Some(total) = slot.elapsed.checked_add(duration) else {
                    self.invalid();
                    return;
                };
                let count = match outcome {
                    SourceOutcome::Success => &mut slot.success,
                    SourceOutcome::HandledUnavailable => &mut slot.unavailable,
                };
                let Some(next) = count.checked_add(1) else {
                    self.invalid();
                    return;
                };
                *count = next;
                slot.elapsed = total;
                slot.active = None;
                self.depth -= 1;
                self.stack[self.depth] = None;
            }
        }
    }
    fn snapshot(&self) -> SourceSnapshot {
        SourceSnapshot {
            complete: self.inconsistent == 0
                && self.depth == 0
                && self.slots[0].begun == 1
                && self.slots[0].success == 1
                && self.slots[0].unavailable == 0
                && self
                    .slots
                    .iter()
                    .all(|v| v.begun == v.success + v.unavailable),
            inconsistent_events: self.inconsistent,
            open_scopes: self.depth,
            managed_bytes: SourceDiagnostics::managed_bytes(),
            phases: std::array::from_fn(|i| {
                let slot = &self.slots[i];
                SourcePhaseSummary {
                    phase: SourcePhase::ALL[i].name(),
                    begun: slot.begun,
                    successful: slot.success,
                    handled_unavailable: slot.unavailable,
                    incomplete: slot.begun - slot.success - slot.unavailable,
                    ran: slot.begun > 0,
                    completed_wall_seconds: (slot.success + slot.unavailable > 0)
                        .then(|| slot.elapsed.as_secs_f64()),
                }
            }),
        }
    }
}
#[derive(Debug, Serialize)]
pub struct SourcePhaseSummary {
    pub phase: &'static str,
    pub ran: bool,
    pub begun: u64,
    pub successful: u64,
    pub handled_unavailable: u64,
    pub incomplete: u64,
    /// None means not successfully/explicitly handled, including not run. A
    /// zero successful duration must never stand for a skipped warm conversion.
    pub completed_wall_seconds: Option<f64>,
}
#[derive(Debug, Serialize)]
pub struct SourceSnapshot {
    pub complete: bool,
    pub inconsistent_events: u64,
    pub open_scopes: usize,
    pub managed_bytes: usize,
    pub phases: [SourcePhaseSummary; SourcePhase::COUNT],
}
impl SourceSnapshot {
    pub fn matches_successful_load(&self, raster_available: bool) -> bool {
        let composition = &self.phases[SourcePhase::Composition.index()];
        let raster = &self.phases[SourcePhase::RasterPreparation.index()];
        self.complete
            && composition.begun == 1
            && composition.successful == 1
            && composition.handled_unavailable == 0
            && raster.begun == 1
            && raster.successful == u64::from(raster_available)
            && raster.handled_unavailable == u64::from(!raster_available)
    }
}
pub struct SourceDiagnostics {
    owner: CpuOwned<RefCell<State>>,
}
impl SourceDiagnostics {
    pub fn managed_bytes() -> usize {
        size_of::<Self>()
    }
    pub fn new(budget: &CpuBudget) -> Result<Self, String> {
        let mut phase = budget
            .reserve(Self::managed_bytes())
            .map_err(|e| e.to_string())?;
        Ok(Self {
            owner: phase
                .own(RefCell::new(State::new()), Self::managed_bytes())
                .map_err(|e| e.to_string())?,
        })
    }
    pub fn observe(&self, event: SourceEvent) {
        self.owner.borrow_mut().observe(event, Instant::now());
    }
    pub fn snapshot(&self) -> SourceSnapshot {
        self.owner.borrow().snapshot()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_success_and_explicit_unavailable_do_not_fabricate_skipped_work() {
        let now = Instant::now();
        let mut state = State::new();
        let root = SourcePhase::ALL[0];
        let child = SourcePhase::RasterPreparation;
        state.observe(SourceEvent::Begin(root), now);
        state.observe(SourceEvent::Begin(child), now + Duration::from_millis(1));
        state.observe(
            SourceEvent::End(child, SourceOutcome::HandledUnavailable),
            now + Duration::from_millis(4),
        );
        state.observe(
            SourceEvent::End(root, SourceOutcome::Success),
            now + Duration::from_millis(5),
        );
        let snapshot = state.snapshot();
        assert!(snapshot.complete);
        assert_eq!(snapshot.phases[0].completed_wall_seconds, Some(0.005));
        assert_eq!(
            snapshot.phases[SourcePhase::RasterPreparation.index()].completed_wall_seconds,
            Some(0.003)
        );
        assert_eq!(
            snapshot.phases[SourcePhase::RasterPreparation.index()].handled_unavailable,
            1
        );
        assert!(!snapshot.phases[2].ran);
        assert_eq!(snapshot.phases[2].completed_wall_seconds, None);
    }
    #[test]
    fn incomplete_misordered_or_backwards_clocks_never_publish_success() {
        let now = Instant::now();
        let root = SourcePhase::ALL[0];
        let child = SourcePhase::ALL[1];
        let mut state = State::new();
        assert!(!state.snapshot().complete);
        state.observe(SourceEvent::Begin(root), now);
        state.observe(SourceEvent::Begin(child), now);
        state.observe(SourceEvent::End(root, SourceOutcome::Success), now);
        assert_eq!(state.snapshot().inconsistent_events, 1);
        assert!(!state.snapshot().complete);
        state.observe(
            SourceEvent::End(child, SourceOutcome::Success),
            now - Duration::from_millis(1),
        );
        assert_eq!(state.snapshot().inconsistent_events, 2);
        assert_eq!(state.snapshot().open_scopes, 2);
        assert_eq!(state.snapshot().phases[0].incomplete, 1);
    }
    #[test]
    fn unavailable_is_only_raster_and_successful_load_requires_composition() {
        let now = Instant::now();
        let mut state = State::new();
        state.observe(SourceEvent::Begin(SourcePhase::Load), now);
        state.observe(SourceEvent::Begin(SourcePhase::ModelPreparation), now);
        state.observe(
            SourceEvent::End(
                SourcePhase::ModelPreparation,
                SourceOutcome::HandledUnavailable,
            ),
            now,
        );
        assert!(!state.snapshot().complete);
        assert_eq!(state.snapshot().inconsistent_events, 1);
        let mut state = State::new();
        state.observe(SourceEvent::Begin(SourcePhase::Load), now);
        for (phase, outcome) in [
            (SourcePhase::Composition, SourceOutcome::Success),
            (
                SourcePhase::RasterPreparation,
                SourceOutcome::HandledUnavailable,
            ),
        ] {
            state.observe(SourceEvent::Begin(phase), now);
            state.observe(SourceEvent::End(phase, outcome), now);
        }
        state.observe(
            SourceEvent::End(SourcePhase::Load, SourceOutcome::Success),
            now,
        );
        assert!(state.snapshot().matches_successful_load(false));
        assert!(!state.snapshot().matches_successful_load(true));
    }
    #[test]
    fn fixed_owner_admission_and_ten_thousand_scopes_refund() {
        let bytes = SourceDiagnostics::managed_bytes();
        let budget = CpuBudget::new(bytes);
        let diagnostics = SourceDiagnostics::new(&budget).unwrap();
        assert!(SourceDiagnostics::new(&budget).is_err());
        let root = SourcePhase::ALL[0];
        let child = SourcePhase::ALL[1];
        diagnostics.observe(SourceEvent::Begin(root));
        for _ in 0..10000 {
            diagnostics.observe(SourceEvent::Begin(child));
            diagnostics.observe(SourceEvent::End(child, SourceOutcome::Success));
        }
        diagnostics.observe(SourceEvent::End(root, SourceOutcome::Success));
        assert!(diagnostics.snapshot().complete);
        assert_eq!(budget.stats().unwrap().used, bytes);
        drop(diagnostics);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
}
