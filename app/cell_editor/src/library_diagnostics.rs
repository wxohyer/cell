//! Bounded, disposable presentation of Runtime-accepted Task observations.
//! The composition-root policy checks current Run/Owner and exact trusted
//! code; its disposable display snapshot grants no authority or author access.
use blueprint::{EffectCallId, InvocationScope, LibraryCallErrorKind, RunId, SourceLocation};
use std::collections::VecDeque;

pub(crate) const MAX_PROGRESS_ROWS: usize = 8;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProgressPhase {
    Working,
    AwaitingAcceptance,
    Accepted,
    Failed(LibraryCallErrorKind),
}
#[derive(Clone, Debug)]
pub(crate) struct DiagnosticProgressRow {
    pub scope: InvocationScope,
    pub call: EffectCallId,
    pub source: SourceLocation,
    pub label: String,
    pub completed: u64,
    pub total: u64,
    pub phase: ProgressPhase,
}
#[derive(Clone, Debug)]
pub(crate) struct DiagnosticProgressSnapshot {
    pub run: RunId,
    pub enabled: bool,
    pub grant_generation: u64,
    pub generation: u64,
    pub rows: Vec<DiagnosticProgressRow>,
}
pub(crate) struct DiagnosticState {
    enabled: bool,
    grant_generation: u64,
    generation: u64,
    rows: VecDeque<DiagnosticProgressRow>,
}
impl Default for DiagnosticState {
    fn default() -> Self {
        Self {
            enabled: true,
            grant_generation: 1,
            generation: 0,
            rows: VecDeque::new(),
        }
    }
}
impl DiagnosticState {
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
    pub(crate) fn grant_generation(&self) -> u64 {
        self.grant_generation
    }
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }
    pub(crate) fn revoke(&mut self) {
        if self.enabled {
            self.enabled = false;
            self.grant_generation = self.grant_generation.saturating_add(1);
            self.generation = self.generation.saturating_add(1);
        }
    }
    pub(crate) fn snapshot(&self, run: RunId) -> DiagnosticProgressSnapshot {
        DiagnosticProgressSnapshot {
            run,
            enabled: self.enabled,
            grant_generation: self.grant_generation,
            generation: self.generation,
            rows: self
                .rows
                .iter()
                .filter(|row| row.scope.run == run)
                .cloned()
                .collect(),
        }
    }
    /// Input has already crossed Runtime's source, capability and cumulative
    /// budget gate. Counter completion does not claim output acceptance.
    pub(crate) fn accept_progress(
        &mut self,
        scope: InvocationScope,
        call: &EffectCallId,
        source: &SourceLocation,
        label: String,
        completed: u64,
        total: u64,
    ) {
        let phase = if completed == total {
            ProgressPhase::AwaitingAcceptance
        } else {
            ProgressPhase::Working
        };
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|row| row.scope == scope && row.call == *call)
        {
            row.label = label;
            row.completed = completed;
            row.total = total;
            row.phase = phase;
        } else {
            if self.rows.len() == MAX_PROGRESS_ROWS {
                self.rows.pop_front();
            }
            self.rows.push_back(DiagnosticProgressRow {
                scope,
                call: call.clone(),
                source: source.clone(),
                label,
                completed,
                total,
                phase,
            });
        }
        self.generation = self.generation.saturating_add(1);
    }
    pub(crate) fn finish(
        &mut self,
        scope: InvocationScope,
        call: &EffectCallId,
        failure: Option<LibraryCallErrorKind>,
    ) {
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|row| row.scope == scope && row.call == *call)
        {
            row.phase = failure.map_or(ProgressPhase::Accepted, ProgressPhase::Failed);
            self.generation = self.generation.saturating_add(1);
        }
    }
    pub(crate) fn retire_owner(&mut self, owner: blueprint::OwnerHandle) {
        let before = self.rows.len();
        self.rows.retain(|row| row.scope.owner != owner);
        if self.rows.len() != before {
            self.generation = self.generation.saturating_add(1);
        }
    }
    pub(crate) fn cancel(&mut self, scope: InvocationScope, call: &EffectCallId) {
        if self.rows.iter().any(|row| {
            row.scope == scope
                && row.call == *call
                && matches!(
                    row.phase,
                    ProgressPhase::Working | ProgressPhase::AwaitingAcceptance
                )
        }) {
            self.finish(scope, call, Some(LibraryCallErrorKind::Cancelled));
        }
    }
}

/// One shared allowance for the pre/post drains of a single App advance.
/// Time is a soft stop before another trusted slice, never Rust preemption.
pub(crate) struct BuiltinAdvanceBudget {
    remaining: usize,
    deadline: web_time::Instant,
}
impl Default for BuiltinAdvanceBudget {
    fn default() -> Self {
        Self {
            remaining: 0,
            deadline: web_time::Instant::now(),
        }
    }
}
impl BuiltinAdvanceBudget {
    pub(crate) fn begin(&mut self) {
        self.remaining = 8192;
        self.deadline = web_time::Instant::now() + std::time::Duration::from_millis(2);
    }
    pub(crate) fn allowance(&self) -> usize {
        if web_time::Instant::now() >= self.deadline {
            0
        } else {
            self.remaining.min(256)
        }
    }
    pub(crate) fn consume(&mut self, units: usize) -> bool {
        if units > self.remaining || units > 256 {
            return false;
        }
        self.remaining -= units;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    #[test]
    fn cancellation_finishes_only_the_original_nonterminal_call() {
        let mut ids = SystemIdGenerator;
        let run = ids.generate();
        let owner = blueprint::OwnerHandle {
            run,
            owner: ids.generate(),
            generation: 1,
        };
        let scope = InvocationScope {
            run,
            owner,
            instance: blueprint::InstanceHandle {
                owner,
                instance: ids.generate(),
                generation: 1,
            },
            invocation: ids.generate(),
            task: ids.generate(),
        };
        let accepted = EffectCallId {
            invocation: scope.invocation,
            frame: ids.generate(),
            node: "first".into(),
            ordinal: 1,
        };
        let pending = EffectCallId {
            node: "second".into(),
            ordinal: 2,
            ..accepted.clone()
        };
        let source = SourceLocation {
            owner: blueprint::SourceOwner {
                project: ids.generate::<db::ProjectId>().into_raw(),
                resource: ids.generate::<db::AssetId>().into_raw(),
                definition: ids.generate(),
            },
            graph: ids.generate(),
            node: None,
            pin: None,
            port: None,
        };
        let mut state = DiagnosticState::default();
        state.accept_progress(scope, &accepted, &source, "first".into(), 10, 10);
        state.finish(scope, &accepted, None);
        state.accept_progress(scope, &pending, &source, "second".into(), 3, 10);
        let before = state.generation();
        state.cancel(scope, &accepted);
        assert_eq!(state.generation(), before);
        state.cancel(scope, &pending);
        let snapshot = state.snapshot(run);
        assert_eq!(snapshot.rows[0].phase, ProgressPhase::Accepted);
        assert_eq!(
            snapshot.rows[1].phase,
            ProgressPhase::Failed(LibraryCallErrorKind::Cancelled)
        );
        assert_eq!(snapshot.rows[1].completed, 3);
        assert_eq!(snapshot.generation, before + 1);
        state.cancel(scope, &pending);
        assert_eq!(state.generation(), before + 1);
    }

    #[test]
    fn pre_and_post_drains_share_one_total_and_cannot_overdraw_a_slice() {
        let mut budget = BuiltinAdvanceBudget::default();
        assert_eq!(budget.allowance(), 0);
        budget.begin();
        // Control only the soft clock so this verifies the cumulative ledger
        // deterministically on slow test machines as well.
        budget.deadline = web_time::Instant::now() + std::time::Duration::from_secs(10);
        assert!(!budget.consume(257));
        for _ in 0..16 {
            assert_eq!(budget.allowance(), 256);
            assert!(budget.consume(256));
        }
        // A second drain receives the same object, without calling begin.
        for _ in 0..16 {
            assert_eq!(budget.allowance(), 256);
            assert!(budget.consume(256));
        }
        assert_eq!(budget.allowance(), 0);
        assert!(!budget.consume(1));
    }

    #[test]
    fn soft_deadline_stops_another_slice_without_resetting_work_credit() {
        let mut budget = BuiltinAdvanceBudget::default();
        budget.begin();
        assert!(budget.consume(256));
        budget.deadline = web_time::Instant::now();
        assert_eq!(budget.allowance(), 0);
        assert_eq!(budget.remaining, 8192 - 256);
        budget.begin();
        assert_eq!(budget.remaining, 8192);
    }
}
