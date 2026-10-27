//! 接受前 History 精确准入，强持原候选、原 pending 证明与唯一累计预算。
use super::super::{history::HistoryProjectionStepper, history_ledger::HistoryLedgerStepper};
use super::*;
use std::sync::Mutex;

#[derive(Clone)]
pub(crate) struct HistoryAdmissionTask(Arc<Mutex<State>>);
struct State {
    project: ProjectId,
    source_ledger: HistoryLedger,
    baseline: Vec<ObjectRef>,
    history: HistoryProjectionStepper,
    ledger: Option<HistoryLedgerStepper>,
    objects: ObjectBatch,
    base_objects: ObjectBatch,
    budget: Budget,
    complete: bool,
    failed: Option<ProjectCommandError>,
    steps: u64,
    trims: u64,
}
impl HistoryAdmissionTask {
    pub(crate) fn new(
        runtime: &Runtime,
        history: &OperationHistory<crate::ProjectChangeSet>,
        objects: ObjectBatch,
        mut budget: Budget,
    ) -> Result<Self> {
        let carrier = (std::mem::size_of::<State>()
            + std::mem::size_of::<Self>()
            + std::mem::size_of::<Mutex<State>>()
            + 8 * std::mem::size_of::<usize>()
            + 2 * std::mem::size_of::<ObjectRef>()) as u64;
        budget.work(carrier)?;
        budget.stage(carrier)?;
        budget.resident(carrier)?;
        // 原pending队列是不可变链，捕获O(1)，枚举/验证留给stepper让出之后。
        budget.resident(
            runtime
                .pending_reservations
                .resident
                .checked_add(runtime.pending_reservations.metadata)
                .ok_or_else(|| super::super::budget("history source retained overflow"))?,
        )?;
        let pending = runtime.pending_reservations.clone();
        let own = super::super::retained_reservation::batch_retained_weight(&objects)?;
        budget.resident(
            own.payload_bytes
                .checked_add(
                    own.metadata_bytes
                        .checked_mul(2)
                        .ok_or_else(|| super::super::budget("history base metadata overflow"))?,
                )
                .ok_or_else(|| super::super::budget("history base retained overflow"))?,
        )?;
        let mut base_objects = ObjectBatch::default();
        base_objects.merge_charged(&objects, &mut budget)?;
        let context = runtime.head.head.root_view.published_commit.clone();
        let stepper = runtime.source_history.stepper(
            history,
            runtime.project,
            context.clone(),
            pending.clone(),
            &mut budget,
        )?;
        Ok(Self(Arc::new(Mutex::new(State {
            project: runtime.project,
            source_ledger: runtime.history_ledger.clone(),
            baseline: runtime.history_baseline.values().cloned().collect(),
            history: stepper,
            ledger: None,
            objects,
            base_objects,
            budget,
            complete: false,
            failed: None,
            steps: 0,
            trims: 0,
        }))))
    }
    pub(crate) fn step(&self) -> Result<ProjectionStep> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| invalid("history admission poisoned"))?;
        if let Some(error) = &state.failed {
            return Err(error.clone());
        }
        let result = state.step();
        if let Err(error) = &result {
            state.failed = Some(error.clone());
        }
        result
    }
    pub(crate) async fn drive(&self) -> Result<()> {
        // 首次及每个有界批次都归还Host；不把预算耗尽当正常yield。
        loop {
            let mut yielded = false;
            std::future::poll_fn(|cx| {
                if yielded {
                    std::task::Poll::Ready(())
                } else {
                    yielded = true;
                    cx.waker().wake_by_ref();
                    std::task::Poll::Pending
                }
            })
            .await;
            crate::task_host::yield_maintenance_turn().await?;
            for turn in 0..32 {
                if self.step()? == ProjectionStep::Ready {
                    return Ok(());
                }
                #[cfg(all(test, feature = "memory-first-authoring"))]
                if turn == 0 {
                    let project = self
                        .0
                        .lock()
                        .map_err(|_| invalid("history admission poisoned"))?
                        .project;
                    #[cfg(not(target_arch = "wasm32"))]
                    crate::open::reference_save_projection_port_tests::reference_history_admission_port_tests::history_turn_gate(project).await;
                    #[cfg(target_arch = "wasm32")]
                    crate::web_session::reference_save_projection_port_tests::reference_history_admission_port_tests::history_turn_gate(project).await;
                }
                let _ = turn;
            }
        }
    }
    pub(crate) fn logical_bytes(&self) -> Result<u128> {
        let state = self
            .0
            .lock()
            .map_err(|_| invalid("history admission poisoned"))?;
        if let Some(error) = &state.failed {
            return Err(error.clone());
        }
        require(state.complete, "history admission not complete")?;
        Ok(state
            .ledger
            .as_ref()
            .ok_or_else(|| invalid("history ledger absent"))?
            .result()?
            .logical_bytes())
    }
    pub(crate) fn restart(
        &self,
        history: &OperationHistory<crate::ProjectChangeSet>,
    ) -> Result<()> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| invalid("history admission poisoned"))?;
        if let Some(error) = &state.failed {
            return Err(error.clone());
        }
        let result: Result<()> = (|| {
            require(state.complete, "history trim requires completed admission")?;
            let next_trims = state
                .trims
                .checked_add(1)
                .ok_or_else(|| invalid("history trim counter"))?;
            let State {
                history: stepper,
                budget,
                base_objects,
                objects,
                ..
            } = &mut *state;
            let own = super::super::retained_reservation::batch_retained_weight(base_objects)?;
            budget.resident(own.metadata_bytes)?;
            let mut fresh = ObjectBatch::default();
            fresh.merge_charged(base_objects, budget)?;
            stepper.restart(history, budget)?;
            *objects = fresh;
            state.ledger = None;
            state.complete = false;
            state.trims = next_trims;
            Ok(())
        })();
        if let Err(error) = &result {
            state.failed = Some(error.clone());
        }
        result
    }
    pub(crate) fn take_result(&self) -> Result<(ObjectRef, HistoryLedger, ObjectBatch)> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| invalid("history admission poisoned"))?;
        require(state.complete, "history admission not complete")?;
        if let Some(error) = &state.failed {
            return Err(error.clone());
        }
        let root = state.history.result()?;
        let ledger = state
            .ledger
            .as_ref()
            .ok_or_else(|| invalid("history ledger absent"))?
            .result()?;
        let objects = std::mem::take(&mut state.objects);
        state.failed = Some(invalid("history admission already consumed"));
        Ok((root, ledger, objects))
    }
    #[cfg(test)]
    pub(crate) fn probe_for_test(&self) -> Result<HistoryAdmissionProbe> {
        let state = self
            .0
            .lock()
            .map_err(|_| invalid("history admission poisoned"))?;
        Ok(HistoryAdmissionProbe {
            remaining: state.budget.remaining_allowance(),
            steps: state.steps,
            trim_rounds: state.trims,
            history_visits: state.history.visited_nodes(),
            history_encoded: state.history.encoded_nodes(),
        })
    }
}
#[cfg(test)]
pub(crate) struct HistoryAdmissionProbe {
    pub(crate) remaining: BudgetAllowance,
    pub(crate) steps: u64,
    pub(crate) trim_rounds: u64,
    pub(crate) history_visits: u64,
    pub(crate) history_encoded: u64,
}
impl State {
    fn step(&mut self) -> Result<ProjectionStep> {
        if self.complete {
            return Ok(ProjectionStep::Ready);
        }
        self.steps = self
            .steps
            .checked_add(1)
            .ok_or_else(|| invalid("history step counter"))?;
        if let Some(ledger) = &mut self.ledger {
            if ledger.step(&mut self.budget)? == ProjectionStep::Ready {
                self.complete = true;
                return Ok(ProjectionStep::Ready);
            }
        } else if self.history.step(&mut self.objects, &mut self.budget)? == ProjectionStep::Ready {
            self.ledger = Some(HistoryLedgerStepper::new(
                &self.source_ledger,
                self.project,
                self.objects.ledger_plan(&mut self.budget)?,
                self.history.result()?,
                &self.baseline,
                &mut self.budget,
            )?);
        }
        Ok(ProjectionStep::More)
    }
}
