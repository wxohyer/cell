//! Current-run capability policy and Runtime-authorized diagnostic delivery.
use super::*;
use crate::library_diagnostics::DiagnosticProgressSnapshot;
use cell_runtime::{LibraryObservation, LibraryObservationKind};

fn denied() -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Permission,
        "cell.library.diagnostic_permission",
        "builtin diagnostics are unavailable for this exact live scope",
    )
}
impl ApplicationRuntimeHost {
    pub(super) fn cancel_function_task(
        &mut self,
        scope: &InvocationScope,
        ticket: HostTaskHandle,
        disposition: cell_runtime::CancelDisposition,
    ) {
        let call = (disposition == cell_runtime::CancelDisposition::CancelWork)
            .then(|| self.function_tasks.builtin_call(scope, ticket).cloned())
            .flatten();
        self.function_tasks.cancel(scope, ticket, disposition);
        if let Some(call) = call {
            // Retire only this original call's nonterminal projection. Another
            // accepted call in the same invocation keeps its own outcome.
            self.diagnostics.cancel(*scope, &call);
        }
    }
    /// Shared Console/screen transport gate for ordinary VM prints and the
    /// Runtime-accepted asynchronous diagnostic hook. Classification comes
    /// from the failed typed check, never from matching an error string.
    pub(super) fn publish_bounded_runtime_messages(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), LibraryCallError> {
        if messages.is_empty() {
            return Ok(());
        }
        if scope.validate().is_err()
            || call.invocation != scope.invocation
            || messages.iter().any(|message| {
                message.scope != *scope || message.call != *call || message.validate().is_err()
            })
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.message_protocol",
                "运行消息来源或字段不匹配",
            ));
        }
        let origin = self.output_source(scope.owner).map_err(|_| denied())?;
        let bytes = messages
            .iter()
            .try_fold(0usize, |n, message| {
                n.checked_add(message.byte_len())?
                    .checked_add(std::mem::size_of::<RuntimeOutput>())?
                    .checked_add(origin.display_name.len())
            })
            .ok_or_else(|| {
                LibraryCallError::new(
                    LibraryCallErrorKind::Budget,
                    "cell.library.message_budget",
                    "运行消息容量溢出",
                )
            })?;
        if self
            .messages
            .len()
            .checked_add(messages.len())
            .is_none_or(|n| n > 256)
            || self
                .message_bytes
                .checked_add(bytes)
                .is_none_or(|n| n > 1024 * 1024)
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Budget,
                "cell.library.message_budget",
                "运行消息超出显示预算",
            ));
        }
        self.message_bytes += bytes;
        self.messages
            .extend(messages.into_iter().map(|message| RuntimeOutput {
                message,
                origin: origin.clone(),
            }));
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn begin_library_advance(&mut self) {
        self.builtin_advance.begin();
    }
    pub(crate) fn begin_library_advance_for_epoch(
        &mut self,
        epoch: crate::library_diagnostics::LibraryAdvanceEpoch,
    ) {
        self.builtin_advance.begin_for_epoch(epoch);
    }
    #[cfg(test)]
    pub(crate) fn library_advance_snapshot_for_test(
        &self,
    ) -> (Option<u64>, usize, Option<web_time::Instant>) {
        self.builtin_advance.snapshot_for_test()
    }
    pub(crate) fn builtin_work_ready(&self) -> bool {
        self.function_tasks.builtin_work_ready()
    }
    pub(crate) fn has_pending_builtins(&self) -> bool {
        self.function_tasks.has_pending_builtins()
    }
    pub(crate) fn diagnostic_snapshot(
        &self,
        run: RunId,
        state: RunState,
    ) -> DiagnosticProgressSnapshot {
        let mut snapshot = self.diagnostics.snapshot(run);
        snapshot.enabled &= matches!(state, RunState::Running | RunState::Paused);
        snapshot
    }
    pub(crate) fn diagnostic_generation(&self) -> u64 {
        self.diagnostics.generation()
    }
    pub(crate) fn diagnostic_grant_generation(&self) -> u64 {
        self.diagnostics.grant_generation()
    }
    pub(crate) fn diagnostic_enabled(&self) -> bool {
        self.diagnostics.enabled()
    }
    pub(crate) fn revoke_diagnostics(
        &mut self,
        expected_generation: u64,
    ) -> Result<(), LibraryCallError> {
        if self.diagnostics.grant_generation() != expected_generation {
            return Err(denied());
        }
        self.diagnostics.revoke();
        self.function_tasks.revoke_builtins();
        self.function_tasks.revoke_external_progress();
        Ok(())
    }
    pub(super) fn authorize_builtin_diagnostics(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        if !self.diagnostics.enabled()
            || scope.validate().is_err()
            || call.invocation != scope.invocation
            || !self.owners.contains_key(&scope.owner)
        {
            return Err(denied());
        }
        if matches!(&binding.reference().implementation,cell_blueprint_function::ImplementationRef::Wasm{profile,..} if profile==cell_blueprint_function::HOST_TASK_WASM_PROFILE)
        {
            cell_blueprint_function::host_task::task_spec(binding.spec())
                .map_err(crate::builtin_function_libraries::sdk_error)?;
            return self.function_tasks.authorize(binding);
        }
        crate::builtin_function_libraries::diagnostic::authorize(
            &self.input.library_catalog,
            binding,
        )
    }
    pub(super) fn publish_builtin_diagnostic(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        source: &SourceLocation,
        observation: LibraryObservation,
    ) -> Result<(), LibraryCallError> {
        if !self.diagnostics.enabled()
            || !self.owners.contains_key(&scope.owner)
            || call.invocation != scope.invocation
        {
            return Err(denied());
        }
        match observation.kind {
            LibraryObservationKind::Log { message } => {
                // Runtime has checked exact frozen source and cumulative scope
                // budgets. Reuse the original bounded application Console sink.
                self.publish_bounded_runtime_messages(
                    scope,
                    call,
                    vec![RuntimeMessage {
                        scope: *scope,
                        call: call.clone(),
                        source: source.clone(),
                        channel: RuntimeMessageChannel::Console,
                        text: message,
                        color: [0.8, 0.8, 0.8, 1.0],
                        duration: std::time::Duration::ZERO,
                        key: None,
                    }],
                )
            }
            LibraryObservationKind::Progress {
                completed,
                total,
                label,
            } => {
                self.diagnostics
                    .accept_progress(*scope, call, source, label, completed, total);
                Ok(())
            }
        }
    }
    pub(super) fn drain_builtin_diagnostics(
        &mut self,
        session: &mut RunSession,
    ) -> Result<(), String> {
        let state = session.observe().state;
        // Debug may queue the real Task before the first normal frame. It must
        // wait for Resume; Paused can only deliver already generated candidates.
        if state == RunState::Running {
            for ticket in self.function_tasks.queued_builtins() {
                if self.builtin_advance.work_allowance() == 0 {
                    break;
                }
                match session.prepare_library_observation_permit(ticket, self) {
                    Ok(permit) => {
                        self.function_tasks
                            .start_builtin(ticket, permit, &mut self.builtin_advance)
                    }
                    Err(error) => self.function_tasks.fail_builtin(ticket, error),
                }
            }
            // Revalidate the original opaque authority before any trusted
            // slice, as well as before factory creation and candidate delivery.
            for (ticket, permit) in self.function_tasks.active_builtin_permits() {
                if let Err(error) = session.revalidate_library_observation_permit(&permit, self) {
                    self.function_tasks.fail_builtin(ticket, error);
                }
            }
            let candidates = self.function_tasks.poll_builtins(&mut self.builtin_advance);
            for candidate in candidates {
                if self.function_tasks.builtin_failed(candidate.ticket) {
                    continue;
                }
                if let Err(error) = session.accept_library_observation(
                    &candidate.permit,
                    candidate.observation,
                    self,
                ) {
                    self.function_tasks.fail_builtin(candidate.ticket, error);
                }
            }
        }
        for finished in self.function_tasks.drain_builtins(session)? {
            self.diagnostics
                .finish(finished.scope, &finished.call, finished.failure);
        }
        Ok(())
    }
}

#[cfg(test)]
impl super::ApplicationRuntimeHost {
    pub(crate) fn assert_queued_builtin_survives_expired_permit_for_test(
        &mut self,
        session: &RunSession,
    ) {
        let queued = self.function_tasks.queued_builtins();
        assert_eq!(queued.len(), 1, "real VM must suspend the authored Task");
        let ticket = queued[0];
        let permit = session
            .prepare_library_observation_permit(ticket, self)
            .unwrap();
        self.builtin_advance.begin();
        assert_eq!(self.builtin_advance.work_allowance(), 256);
        self.builtin_advance.expire_work_for_test();
        self.function_tasks
            .start_builtin(ticket, permit, &mut self.builtin_advance);
        assert_eq!(self.function_tasks.queued_builtins(), queued);
        self.function_tasks
            .assert_builtin_factory_state_for_test(ticket, false);
        // A new ordinary advance may retry this same original suspended call.
        // Re-reading the pure permit did not consume arguments or run a factory.
        let permit = session
            .prepare_library_observation_permit(ticket, self)
            .unwrap();
        self.builtin_advance.begin();
        self.function_tasks
            .start_builtin(ticket, permit, &mut self.builtin_advance);
        assert!(self.function_tasks.queued_builtins().is_empty());
        // Even a duplicated start for the same suspended ticket cannot re-run it.
        let repeated = session
            .prepare_library_observation_permit(ticket, self)
            .unwrap();
        self.function_tasks
            .start_builtin(ticket, repeated, &mut self.builtin_advance);
        self.function_tasks
            .assert_builtin_factory_state_for_test(ticket, true);
    }
}
