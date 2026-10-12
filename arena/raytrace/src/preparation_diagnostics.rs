//! Optional synchronous Host clocks. Fixed storage, separate from Core payloads.
use crate::{
    cpu_budget::{CpuBudget, CpuOwned},
    prepare::{PreparationEvent, PreparationPhase},
};
use serde::Serialize;
use std::{
    cell::RefCell,
    mem::size_of,
    time::{Duration, Instant},
};

const PHASES: usize = 8;
const NAMES: [&str; PHASES] = [
    "preparation",
    "materials_textures",
    "geometry_packing",
    "blas",
    "tlas",
    "light_proposal",
    "energy_tables",
    "wire_packing",
];
fn index(phase: PreparationPhase) -> usize {
    use PreparationPhase::*;
    match phase {
        Preparation => 0,
        MaterialsTextures => 1,
        GeometryPacking => 2,
        Blas { .. } => 3,
        Tlas => 4,
        LightProposal => 5,
        EnergyTables => 6,
        WirePacking => 7,
    }
}
#[derive(Clone, Copy, Default)]
struct Slot {
    begun: u64,
    completed: u64,
    elapsed: Duration,
    active: Option<(PreparationPhase, Instant)>,
    first_mesh_ordinal: Option<usize>,
    last_mesh_ordinal: Option<usize>,
}
struct State {
    slots: [Slot; PHASES],
    stack: [Option<PreparationPhase>; PHASES],
    depth: usize,
    inconsistent: u64,
}
impl State {
    fn new() -> Self {
        Self {
            slots: [Slot::default(); PHASES],
            stack: [None; PHASES],
            depth: 0,
            inconsistent: 0,
        }
    }
    fn observe(&mut self, event: PreparationEvent, now: Instant) {
        let phase = match event {
            PreparationEvent::Begin(p) | PreparationEvent::End(p) => p,
        };
        let slot = &mut self.slots[index(phase)];
        match event {
            PreparationEvent::Begin(_) => {
                if self.depth == PHASES || slot.active.is_some() || slot.begun == u64::MAX {
                    self.inconsistent = self.inconsistent.saturating_add(1);
                    return;
                }
                slot.begun += 1;
                slot.active = Some((phase, now));
                if let PreparationPhase::Blas { mesh_ordinal } = phase {
                    if mesh_ordinal as u128 != (slot.begun - 1) as u128 {
                        self.inconsistent = self.inconsistent.saturating_add(1);
                    }
                    slot.first_mesh_ordinal.get_or_insert(mesh_ordinal);
                    slot.last_mesh_ordinal = Some(mesh_ordinal);
                }
                self.stack[self.depth] = Some(phase);
                self.depth += 1;
            }
            PreparationEvent::End(_) => {
                let elapsed = slot.active.and_then(|(active, start)| {
                    (active == phase)
                        .then(|| now.checked_duration_since(start))
                        .flatten()
                });
                if self.depth == 0
                    || self.stack[self.depth - 1] != Some(phase)
                    || elapsed.is_none()
                    || slot.completed == u64::MAX
                {
                    self.inconsistent = self.inconsistent.saturating_add(1);
                    return;
                }
                let Some(total) = slot.elapsed.checked_add(elapsed.unwrap()) else {
                    self.inconsistent = self.inconsistent.saturating_add(1);
                    return;
                };
                slot.elapsed = total;
                slot.completed += 1;
                slot.active = None;
                self.depth -= 1;
                self.stack[self.depth] = None;
            }
        }
    }
    fn snapshot(&self) -> PreparationSnapshot {
        PreparationSnapshot {
            complete: self.inconsistent == 0
                && self.depth == 0
                && self.slots[0].completed > 0
                && self.slots.iter().all(|s| s.begun == s.completed),
            inconsistent_events: self.inconsistent,
            open_scopes: self.depth,
            phases: std::array::from_fn(|i| {
                let slot = &self.slots[i];
                PhaseSummary {
                    phase: NAMES[i],
                    begun: slot.begun,
                    completed: slot.completed,
                    incomplete: slot.begun - slot.completed,
                    completed_wall_seconds: slot.elapsed.as_secs_f64(),
                    first_mesh_ordinal: slot.first_mesh_ordinal,
                    last_mesh_ordinal: slot.last_mesh_ordinal,
                }
            }),
        }
    }
}
#[derive(Debug, Serialize)]
pub struct PhaseSummary {
    pub phase: &'static str,
    pub begun: u64,
    pub completed: u64,
    pub incomplete: u64,
    pub completed_wall_seconds: f64,
    pub first_mesh_ordinal: Option<usize>,
    pub last_mesh_ordinal: Option<usize>,
}
#[derive(Debug, Serialize)]
pub struct PreparationSnapshot {
    pub complete: bool,
    pub inconsistent_events: u64,
    pub open_scopes: usize,
    pub phases: [PhaseSummary; PHASES],
}
impl PreparationSnapshot {
    /// The current successful Core path prepares every source mesh exactly once.
    pub fn matches_single_preparation(&self, source_meshes: usize) -> bool {
        self.complete
            && source_meshes > 0
            && self
                .phases
                .iter()
                .enumerate()
                .all(|(i, p)| p.completed as u128 == if i == 3 { source_meshes as u128 } else { 1 })
            && self.phases[3].first_mesh_ordinal == Some(0)
            && self.phases[3].last_mesh_ordinal == Some(source_meshes - 1)
    }
}
/// No asynchronous aliases or unbounded event log. The RefCell is borrowed only
/// for one event, and the observer passed to Core is borrowed synchronously.
pub struct PreparationDiagnostics {
    owner: CpuOwned<RefCell<State>>,
}
impl PreparationDiagnostics {
    pub fn new(budget: &CpuBudget) -> Result<Self, String> {
        let mut reservation = budget
            .reserve(size_of::<Self>())
            .map_err(|e| e.to_string())?;
        Ok(Self {
            owner: reservation
                .own(RefCell::new(State::new()), size_of::<Self>())
                .map_err(|e| e.to_string())?,
        })
    }
    pub fn managed_bytes() -> usize {
        size_of::<Self>()
    }
    pub fn observe(&self, event: PreparationEvent) {
        self.owner.borrow_mut().observe(event, Instant::now());
    }
    pub fn snapshot(&self) -> PreparationSnapshot {
        self.owner.borrow().snapshot()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use PreparationEvent::{Begin, End};
    use PreparationPhase::*;
    #[test]
    fn exact_nested_durations_count_builder_calls_without_double_summing() {
        let start = Instant::now();
        let mut state = State::new();
        for (ms, event) in [
            (0, Begin(Preparation)),
            (1, Begin(GeometryPacking)),
            (2, Begin(Blas { mesh_ordinal: 0 })),
            (5, End(Blas { mesh_ordinal: 0 })),
            (6, Begin(Blas { mesh_ordinal: 1 })),
            (8, End(Blas { mesh_ordinal: 1 })),
            (9, Begin(Tlas)),
            (10, End(Tlas)),
            (11, End(GeometryPacking)),
            (12, End(Preparation)),
        ] {
            state.observe(event, start + Duration::from_millis(ms));
        }
        let snap = state.snapshot();
        assert!(snap.complete);
        assert_eq!(snap.phases[0].completed_wall_seconds, 0.012);
        assert_eq!(snap.phases[2].completed_wall_seconds, 0.010);
        assert_eq!(snap.phases[3].completed_wall_seconds, 0.005);
        assert_eq!(snap.phases[3].completed, 2);
        assert_eq!(snap.phases[3].first_mesh_ordinal, Some(0));
        assert_eq!(snap.phases[3].last_mesh_ordinal, Some(1));
    }
    #[test]
    fn failed_or_misordered_scopes_never_become_complete() {
        let now = Instant::now();
        let mut state = State::new();
        assert!(!state.snapshot().complete);
        state.observe(Begin(Preparation), now);
        state.observe(Begin(Blas { mesh_ordinal: 0 }), now);
        assert_eq!(state.snapshot().open_scopes, 2);
        state.observe(End(Blas { mesh_ordinal: 1 }), now);
        state.observe(End(Preparation), now);
        assert_eq!(state.snapshot().inconsistent_events, 2);
        assert_eq!(state.snapshot().phases[3].incomplete, 1);
        assert!(!state.snapshot().complete);
    }
    #[test]
    fn single_preparation_requires_every_phase_and_exact_source_mesh_count() {
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let diagnostics = PreparationDiagnostics::new(&budget).unwrap();
        let source = crate::samples::cornell_box();
        let prepared = crate::cpu_prepare::prepare_with_budget_and_observer(
            &source,
            &budget,
            &|| false,
            Some(&|event| diagnostics.observe(event)),
        )
        .unwrap();
        let snapshot = diagnostics.snapshot();
        assert!(snapshot.matches_single_preparation(source.meshes.len()));
        assert!(!snapshot.matches_single_preparation(source.meshes.len() + 1));
        assert!(!snapshot.matches_single_preparation(0));
        drop(prepared);
        drop(diagnostics);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn fixed_owner_is_admitted_and_released_with_no_per_mesh_growth() {
        let size = PreparationDiagnostics::managed_bytes();
        let budget = CpuBudget::new(size);
        let diagnostics = PreparationDiagnostics::new(&budget).unwrap();
        assert_eq!(budget.stats().unwrap().used, size);
        assert!(PreparationDiagnostics::new(&budget).is_err());
        for ordinal in 0..10000 {
            diagnostics.observe(Begin(Blas {
                mesh_ordinal: ordinal,
            }));
            diagnostics.observe(End(Blas {
                mesh_ordinal: ordinal,
            }));
        }
        assert_eq!(budget.stats().unwrap().used, size);
        assert_eq!(diagnostics.snapshot().phases[3].completed, 10000);
        drop(diagnostics);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
}
