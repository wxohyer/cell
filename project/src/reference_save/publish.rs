//! `FrozenReferenceSave` 的生命周期清理与异步发布提交流程。

use super::*;

impl Drop for FrozenReferenceSave {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        if let Ok(mut lane) = self.lane.lock() {
            if let Ok(mut data) = self.flight.data.lock() {
                if !data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)) {
                    return;
                }
                match data.phase {
                    ReferenceSavePhase::Preparing | ReferenceSavePhase::Sealed => {
                        if lane
                            .save
                            .as_ref()
                            .is_some_and(|f| Arc::ptr_eq(f, &self.flight))
                        {
                            let data = &mut *data;
                            if lane
                                .return_save_projection(
                                    &self.flight.capture.binding.live_source,
                                    &self.flight.capture.binding.source,
                                    &mut data.projection_task,
                                    &mut data.budgets,
                                )
                                .is_ok()
                            {
                                data.phase = ReferenceSavePhase::Complete;
                                lane.save = None;
                            }
                            // A failed return keeps the original slots and lane.
                            // The same CID may resume after this publisher drops.
                        }
                    }
                    ReferenceSavePhase::Writing => {
                        data.phase = ReferenceSavePhase::Unknown;
                    }
                    _ => {}
                }
            }
        }
        refs::notify_lane(&self.lane);
    }
}
impl FrozenReferenceSave {
    pub(in super::super) async fn publish<S: AsyncStorage>(mut self, storage: &S) -> CompletedReferenceSave {
        let was_uncertain = self.flight.uncertain();
        let result = self.publish_checked(storage).await;
        if let Err(mut error) = result {
            if was_uncertain && error.code != ProjectErrorCode::RecoveryRequired {
                error = ProjectCommandError::new(
                    ProjectErrorCode::RecoveryRequired,
                    format!(
                        "original Save remains Unknown; reconciliation did not prove an outcome: {error}"
                    ),
                );
            }
            if let Ok(mut data) = self.flight.data.lock() {
                if !data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)) {
                    self.finished = true;
                    return CompletedReferenceSave {
                        flight: self.flight.clone(),
                        lane: self.lane.clone(),
                    };
                }
                // Once publication began, every unresolved error keeps the
                // original plan and budget available for reconciliation.
                if data.phase == ReferenceSavePhase::Writing
                    && error.code != ProjectErrorCode::RecoveryRequired
                {
                    error = ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        format!("original Save publication remains unresolved: {error}"),
                    );
                }
                // Preserve the pre-I/O fact before the wrapper records a terminal
                // failure; KnownFailed alone must never authorize demotion.
                data.prepublication_failure = matches!(
                    data.phase,
                    ReferenceSavePhase::Preparing | ReferenceSavePhase::Sealed
                );
                data.phase = if error.code == ProjectErrorCode::RecoveryRequired {
                    ReferenceSavePhase::Unknown
                } else {
                    ReferenceSavePhase::KnownFailed
                };
                data.outcome = Some(Err(error));
            }
        }
        self.finished = true;
        CompletedReferenceSave {
            flight: self.flight.clone(),
            lane: self.lane.clone(),
        }
    }
    pub(super) async fn project_sealed_tail<S: AsyncStorage>(
        &self,
        storage: &S,
        live: &mut LiveSnapshot,
        tail: &mut [AcceptedSaveTail],
        budget: &mut SaveBudgetLease<'_>,
    ) -> Result<(), ProjectCommandError> {
        if tail
            .iter()
            .any(|accepted| accepted.reservation.projected().is_none())
        {
            let task = refs::FrozenPrefixProjection::with_budget(
                live.runtime.live_source.clone(),
                live.runtime.pending.clone(),
                self.flight.capture.binding.source.clone(),
                live.runtime.control.clone(),
                &mut budget.value,
            )?;
            self.flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?
                .projection_task = Some(task.clone());
            let completion = task.drive().await?;
            refs::require(
                completion.source() == live.runtime.live_source,
                "sealed Save M projection source",
            )?;
            budget.value = Some(completion.take_save_budget()?);
            self.flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?
                .projection_task = None;
        }
        let mut before = self.flight.capture.binding.source.state.clone();
        let mut previous = self.flight.capture.binding.source.previous_frame;
        for accepted in tail.iter_mut() {
            // Deferred tickets already own and charge their facts/root graph.
            // Exact fallback tickets retain only encoded objects, so the tail
            // keeps fixed identity fields instead of another facts/root owner.
            if let Some(facts) = accepted.reservation.facts() {
                refs::require(
                    facts.live_before == accepted.live_before
                        && facts.live_after == accepted.live_after
                        && facts.sequence == accepted.sequence
                        && facts.from == accepted.from
                        && facts.to == accepted.to
                        && facts.command_id == accepted.command_id
                        && facts.binding == accepted.binding
                        && facts.terminal == accepted.terminal
                        && facts.entry == accepted.entry_ref,
                    "sealed Save tail facts identity",
                )?;
            }
            let event = accepted
                .reservation
                .projected()
                .ok_or_else(|| refs::invalid("sealed Save tail projection pending"))?;
            let frame: refs::WalFrame = refs::read_mixed(
                storage,
                &event.objects,
                &event.frame,
                live.runtime.project,
                refs::Role::WalFrame,
                &mut budget.budgets().parent,
            )
            .await?;
            refs::require(
                frame.source == before
                    && frame.previous == previous
                    && frame.state == event.state
                    && frame.epoch == live.cursor.session
                    && frame.terminal == accepted.terminal
                    && frame.save.is_none()
                    && frame.sequence == accepted.sequence
                    && frame.from == accepted.from
                    && frame.to == accepted.to
                    && frame.command_id == accepted.command_id
                    && frame.binding == accepted.binding
                    && frame.entry == accepted.entry_ref,
                "sealed Save tail actual frame chain",
            )?;
            accepted.before = Some(frame.source);
            accepted.after = Some(frame.state);
            accepted.frame = Some(event.frame.clone());
            before = event.state.clone();
            previous = Some(event.frame.digest);
        }
        if let Some(last) = tail.last() {
            let event = last
                .reservation
                .projected()
                .ok_or_else(|| refs::invalid("sealed Save endpoint missing"))?;
            live.runtime.state = Some(event.state.clone());
            live.runtime.projection_source = Some(refs::ProjectionSource {
                state: event.state.clone(),
                previous_frame: Some(event.frame.digest),
            });
        }
        Ok(())
    }
    pub(super) async fn publish_checked<S: AsyncStorage>(
        &self,
        storage: &S,
    ) -> Result<(), ProjectCommandError> {
        let existing = {
            let lane = self
                .lane
                .lock()
                .map_err(|_| refs::invalid("Save lane poisoned"))?;
            refs::require(
                lane.save
                    .as_ref()
                    .is_some_and(|f| Arc::ptr_eq(f, &self.flight)),
                "original Save lane changed",
            )?;
            let data = self
                .flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?;
            refs::require(
                data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)),
                "Save publisher owner changed",
            )?;
            if data.phase == ReferenceSavePhase::Confirmed {
                return Ok(());
            }
            if ReferenceSaveFlight::retained_prepublication_failure(&data) {
                // 这里只重交原确定失败完成。保持原分类/结果/预算，不能令外层
                // publish把KnownFailed误重算成一次新发布失败，也不重做codec或I/O。
                return Ok(());
            }
            if data.phase == ReferenceSavePhase::Writing {
                return Err(refs::invalid("Save already publishing"));
            }
            data.plan.clone()
        };
        let retained_task = self
            .flight
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?
            .projection_task
            .clone();
        if let Some(task) = retained_task {
            let completion = task.drive().await?;
            let budgets = completion.take_save_budget()?;
            let mut data = self
                .flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?;
            refs::require(
                data.budgets.is_none(),
                "retained Save projection budget duplicated",
            )?;
            data.budgets = Some(budgets);
            data.projection_task = None;
        }
        let mut budget = SaveBudgetLease::take(&self.flight)?;
        let plan = if let Some(plan) = existing {
            plan
        } else {
            // No lane/data mutex is held across reads or materialization.
            #[cfg(all(test, target_arch = "wasm32"))]
            {
                let preparing = self
                    .flight
                    .data
                    .lock()
                    .map(|data| data.phase == ReferenceSavePhase::Preparing)
                    .unwrap_or(false);
                crate::web_session::reference_save_projection_port_tests::preparing_port_tests::preparing_turn_gate(
                    self.flight.capture.binding.project,
                    self.flight.capture.binding.request.command_id,
                    self.flight.capture.binding.expected,
                    preparing,
                ).await;
            }
            // The unique publisher owns the worker, while accepted commands
            // keep advancing data.live/tail under the original source proof.
            let prepared = self
                .flight
                .prepare_selected(storage, &mut budget.budgets().parent)
                .await?;
            let (mut live, mut tail) = {
                let lane = self
                    .lane
                    .lock()
                    .map_err(|_| refs::invalid("Save lane poisoned"))?;
                refs::require(
                    lane.save
                        .as_ref()
                        .is_some_and(|f| Arc::ptr_eq(f, &self.flight)),
                    "original Save lane changed before seal",
                )?;
                let mut data = self
                    .flight
                    .data
                    .lock()
                    .map_err(|_| refs::invalid("Save flight poisoned"))?;
                refs::require(
                    data.phase == ReferenceSavePhase::Preparing
                        && data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)),
                    "Save preparation owner/phase changed",
                )?;
                data.phase = ReferenceSavePhase::Sealed;
                (data.live.clone(), data.tail.clone())
            };
            self.project_sealed_tail(storage, &mut live, &mut tail, &mut budget)
                .await?;
            let (plan, candidate) = self
                .flight
                .build(storage, live, &tail, prepared, &mut budget.budgets().parent)
                .await?;
            let mut data = self
                .flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?;
            data.plan = Some(plan.clone());
            data.candidate = Some(candidate);
            plan
        };
        {
            self.flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?
                .phase = ReferenceSavePhase::Writing;
        }
        let fence = &self.flight.capture.live.runtime.fence;
        let budgets = budget.budgets();
        plan.fund_reconcile(&mut budgets.parent, &mut budgets.publication)?;
        let confirmed = match plan
            .reconcile(storage, fence, &mut budgets.publication)
            .await?
        {
            Some(head) => head,
            None => {
                plan.fund_persist(&mut budgets.parent, &mut budgets.publication)?;
                plan.persist(storage, fence, &mut budgets.publication)
                    .await?
            }
        };
        let mut data = self
            .flight
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?;
        data.phase = ReferenceSavePhase::Confirmed;
        data.outcome = Some(Ok(confirmed));
        Ok(())
    }
}
