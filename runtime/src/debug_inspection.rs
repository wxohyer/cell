//! Private, bounded inspection of the sole VM and immutable terminal records.
use crate::{scheduler::RuntimeTask, *};
use blueprint::*;
use std::collections::{BTreeSet, VecDeque};
use std::mem::size_of;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugHistoryLimits {
    pub records: usize,
    pub bytes: usize,
}
impl Default for DebugHistoryLimits {
    fn default() -> Self {
        Self {
            records: 32,
            bytes: 2 * 1024 * 1024,
        }
    }
}

/// Independent of live-task query epochs: terminal snapshots never advance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugHistoryLease {
    pub scope: InvocationScope,
    pub generation: u64,
}
#[derive(Clone, Debug)]
pub struct DebugHistoryEntry {
    pub lease: DebugHistoryLease,
    pub state: DebugTargetState,
    pub code_source: Option<DefinitionSourceKey>,
    pub endpoint_source: Option<FrozenResourceRef>,
    /// Actual incoming public-call ancestry, captured before request/VM cleanup.
    pub calls: Vec<DebugHistoryCall>,
    pub calls_truncated: bool,
    /// Private diagnostic text; adapters must apply their sensitive-value policy.
    pub fault_message: Option<String>,
}
#[derive(Clone, Debug)]
pub struct DebugHistoryCall {
    pub call: PublicCallObservation,
    pub caller_code_source: Option<DefinitionSourceKey>,
    pub target_code_source: Option<DefinitionSourceKey>,
    pub caller_endpoint_source: Option<FrozenResourceRef>,
    pub target_endpoint_source: Option<FrozenResourceRef>,
}
fn history_calls_size(calls: &[DebugHistoryCall]) -> usize {
    calls.iter().fold(0usize, |bytes, row| {
        bytes
            .saturating_add(size_of::<DebugHistoryCall>())
            .saturating_add(
                row.call
                    .caller_effect
                    .as_ref()
                    .map_or(0, |effect| effect.node.len()),
            )
    })
}
#[derive(Clone, Debug)]
pub struct DebugVariableSite {
    pub id: blueprint_definition::VariableId,
    pub ty: ValueType,
}
#[derive(Clone, Debug)]
pub struct DebugHistoryVariablePage {
    pub lease: DebugHistoryLease,
    pub values: Vec<DebugVariableRow>,
    pub next_offset: Option<usize>,
    pub bytes: usize,
    /// Snapshot omitted rows or values; next_offset only pages the actually captured rows.
    pub truncated: bool,
    pub total: usize,
}
struct RetainedInspection {
    entry: DebugHistoryEntry,
    trace: Option<DebugTraceSnapshot>,
    fault: Option<DebugFaultSnapshot>,
    variables: Vec<DebugVariableRow>,
    variables_captured: bool,
    variables_total: usize,
    variables_truncated: bool,
    bytes: usize,
}
#[derive(Default)]
pub(crate) struct RuntimeInspection {
    pub policy: DebugCapturePolicy,
    limits: DebugHistoryLimits,
    pub reserved_bytes: usize,
    used_bytes: usize,
    generation: u64,
    history: VecDeque<RetainedInspection>,
}
pub(crate) fn capture_enabled(policy: &DebugCapturePolicy) -> bool {
    policy.capture_faults || (policy.trace_events != 0 && policy.trace_bytes != 0)
}
fn budget_error(message: &str) -> RuntimeError {
    RuntimeError::new(RuntimeErrorKind::Budget, message)
}
fn invalid(message: &str) -> RuntimeError {
    RuntimeError::new(RuntimeErrorKind::InvalidHandle, message)
}
fn check_limits(limits: DebugSnapshotLimits) -> RuntimeResult<()> {
    if limits.frames == 0
        || limits.frames > 64
        || limits.values == 0
        || limits.values > 4096
        || limits.bytes == 0
        || limits.bytes > 1024 * 1024
    {
        return Err(budget_error(
            "debug inspection exceeds explicit snapshot limits",
        ));
    }
    Ok(())
}
fn check_trace_limits(limit: usize, bytes: usize) -> RuntimeResult<()> {
    if limit == 0 || limit > 4096 || bytes == 0 || bytes > 1024 * 1024 {
        return Err(budget_error("debug trace query exceeds explicit limits"));
    }
    Ok(())
}
fn text_prefix(text: &str, bytes: usize) -> &str {
    let mut end = text.len().min(bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
fn value_size(value: &Option<Value>) -> usize {
    value.as_ref().map_or(0, |value| {
        crate::events::value_bytes(value).unwrap_or(usize::MAX)
    })
}
fn trace_size(trace: &DebugTraceSnapshot) -> usize {
    trace
        .events
        .iter()
        .fold(size_of::<DebugTraceSnapshot>(), |bytes, event| {
            bytes
                .saturating_add(size_of::<DebugTraceRecord>())
                .saturating_add(event.cursor.runtime_node.len())
        })
}
fn frame_size(frame: &DebugFrameSnapshot) -> usize {
    let values = frame
        .arguments
        .iter()
        .chain(&frame.outputs)
        .chain(&frame.temporaries)
        .fold(0usize, |bytes, row| {
            bytes
                .saturating_add(size_of::<DebugValueSnapshot>())
                .saturating_add(row.name.len())
                .saturating_add(value_size(&row.value))
        });
    let locals = frame.locals.iter().fold(0usize, |bytes, row| {
        bytes
            .saturating_add(size_of::<DebugLocalSnapshot>())
            .saturating_add(row.name.len())
            .saturating_add(value_size(&row.value))
    });
    size_of::<DebugFrameSnapshot>()
        .saturating_add(values)
        .saturating_add(locals)
}
fn fault_size(fault: &DebugFaultSnapshot) -> usize {
    fault
        .frames
        .iter()
        .fold(
            size_of::<DebugFaultSnapshot>().saturating_add(fault.message.len()),
            |bytes, frame| bytes.saturating_add(frame_size(frame)),
        )
        .saturating_add(fault.pins.iter().fold(0usize, |bytes, pin| {
            bytes
                .saturating_add(size_of::<DebugPinSnapshot>())
                .saturating_add(value_size(&pin.value))
        }))
}
impl RuntimeInspection {
    fn evict_front(&mut self) {
        if let Some(record) = self.history.pop_front() {
            self.used_bytes = self.used_bytes.saturating_sub(record.bytes);
        }
    }
    fn fit(&mut self) {
        while self.history.len() > self.limits.records || self.used_bytes > self.reserved_bytes {
            self.evict_front();
        }
    }
}

impl RunSession {
    pub(crate) fn configure_task_capture(&self, vm: &mut ProgramInvocation) -> RuntimeResult<()> {
        if capture_enabled(&self.debug.inspection.policy) {
            vm.set_debug_capture_policy(self.debug.inspection.policy)
                .map_err(|message| budget_error(&message))?;
        }
        Ok(())
    }
    pub fn debug_capture_policy(&self) -> DebugCapturePolicy {
        self.debug.inspection.policy
    }

    /// Preflight every affected VM and the entire history reservation before any mutation.
    pub fn set_debug_capture_policy(
        &mut self,
        policy: DebugCapturePolicy,
        history_limits: DebugHistoryLimits,
    ) -> RuntimeResult<()> {
        self.ensure_open()?;
        if self.debug.installing.is_some()
            || !self.debug.permits.is_empty()
            || self.debug.stepping.is_some()
            || self.inflight_allocation.is_some()
            || self.cleanup_owner.is_some()
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "capture policy cannot change during a selected effect or lifecycle cleanup",
            ));
        }
        if policy.trace_events > 4096
            || policy.trace_bytes > 1024 * 1024
            || (policy.trace_events == 0) != (policy.trace_bytes == 0)
        {
            return Err(budget_error("invalid debug trace capture policy"));
        }
        if policy.capture_faults {
            check_limits(policy.fault_limits)?;
            if policy.fault_limits.bytes < size_of::<DebugFaultSnapshot>() {
                return Err(budget_error(
                    "fault capture policy cannot hold a snapshot header",
                ));
            }
        }
        if history_limits.records > 4096
            || (history_limits.records == 0) != (history_limits.bytes == 0)
            || (capture_enabled(&policy) && history_limits.bytes > self.limits.live_bytes)
        {
            return Err(budget_error("invalid debug history capacity"));
        }
        let reserve = if capture_enabled(&policy) {
            history_limits.bytes
        } else {
            0
        };
        // Reserve metadata as well as snapshots; even a memory fault needs a header.
        let minimum = size_of::<RetainedInspection>()
            .saturating_add(if policy.capture_faults {
                size_of::<DebugFaultSnapshot>()
            } else {
                0
            })
            .saturating_add(if policy.trace_events != 0 {
                size_of::<DebugTraceSnapshot>()
            } else {
                0
            });
        if reserve != 0 && reserve < minimum {
            return Err(budget_error(
                "debug history cannot hold one terminal snapshot header",
            ));
        }
        let generation = self
            .debug
            .generation
            .checked_add(1)
            .ok_or_else(|| budget_error("debug generation exhausted"))?;
        let history_generation = self
            .debug
            .inspection
            .generation
            .checked_add(1)
            .ok_or_else(|| budget_error("debug history generation exhausted"))?;
        let epoch = self
            .query_epoch
            .checked_add(1)
            .ok_or_else(|| budget_error("runtime query epoch exhausted"))?;
        let mut growth = 0usize;
        for task in self.scheduler.tasks.values() {
            growth = growth
                .checked_add(
                    task.vm
                        .debug_capture_policy_growth(&policy)
                        .map_err(|message| RuntimeError::new(RuntimeErrorKind::Budget, message))?,
                )
                .ok_or_else(|| budget_error("debug capture growth overflow"))?;
        }
        let bytes = self
            .live_bytes()
            .checked_sub(self.debug.inspection.reserved_bytes)
            .and_then(|bytes| bytes.checked_add(reserve))
            .and_then(|bytes| bytes.checked_add(growth))
            .ok_or_else(|| budget_error("debug capture session size overflow"))?;
        if bytes > self.limits.live_bytes {
            return Err(budget_error(
                "debug VM capture and terminal history exceed run capacity",
            ));
        }
        for task in self.scheduler.tasks.values_mut() {
            task.vm
                .set_debug_capture_policy(policy)
                .expect("capture installation preflighted without intervening VM execution");
        }
        self.debug.inspection.policy = policy;
        self.debug.inspection.limits = history_limits;
        self.debug.inspection.reserved_bytes = reserve;
        self.debug.inspection.generation = history_generation;
        self.debug.inspection.fit();
        self.debug.generation = generation;
        self.query_epoch = epoch;
        Ok(())
    }

    pub fn debug_pin_sites(&self, instance: InstanceHandle) -> RuntimeResult<Vec<DebugPinSite>> {
        Ok(self.instance(instance)?.program.debug_pin_sites())
    }
    /// Tiny type registry for private adapters; does not expose values or execute a query.
    pub fn debug_variable_sites(
        &self,
        instance: InstanceHandle,
    ) -> RuntimeResult<Vec<DebugVariableSite>> {
        Ok(self
            .instance(instance)?
            .program
            .variables
            .iter()
            .map(|(id, (ty, _))| DebugVariableSite {
                id: *id,
                ty: ty.clone(),
            })
            .collect())
    }
    pub fn debug_watch(
        &self,
        lease: &DebugFrameLease,
        source: &SourceLocation,
        limits: DebugSnapshotLimits,
    ) -> RuntimeResult<DebugPinSnapshot> {
        self.validate_debug_lease(&lease.task)?;
        check_limits(limits)?;
        let pause = lease.task.core_pause_generation.ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "Pin watch requires a stable paused frame",
            )
        })?;
        self.scheduler.tasks[&lease.task.scope.task]
            .vm
            .debug_watch(pause, lease.frame, source, limits)
            .map_err(|message| invalid(&message))
    }
    pub fn debug_trace(
        &self,
        lease: &DebugTaskLease,
        limit: usize,
        bytes: usize,
    ) -> RuntimeResult<DebugTraceSnapshot> {
        self.validate_debug_lease(lease)?;
        check_trace_limits(limit, bytes)?;
        self.scheduler.tasks[&lease.scope.task]
            .vm
            .debug_trace(limit, bytes)
            .map_err(|message| budget_error(&message))
    }
    /// Invalidates live task/frame query leases, without changing VM progress or trace sequence.
    pub fn clear_debug_trace(&mut self, lease: &DebugTaskLease) -> RuntimeResult<()> {
        self.validate_debug_lease(lease)?;
        if self.debug.installing.is_some() || !self.debug.permits.is_empty() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "pending exact installation must finish before clearing trace",
            ));
        }
        let epoch = self
            .query_epoch
            .checked_add(1)
            .ok_or_else(|| budget_error("runtime query epoch exhausted"))?;
        self.scheduler
            .tasks
            .get_mut(&lease.scope.task)
            .unwrap()
            .vm
            .clear_debug_trace()
            .map_err(|message| RuntimeError::new(RuntimeErrorKind::Protocol, message))?;
        self.query_epoch = epoch;
        Ok(())
    }

    /// Returns the entire retained directory or rejects an insufficient explicit limit.
    pub fn debug_history(&self, limit: usize) -> RuntimeResult<Vec<DebugHistoryEntry>> {
        if limit == 0 || limit > 4096 || self.debug.inspection.history.len() > limit {
            return Err(budget_error(
                "debug history directory requires a sufficient explicit limit",
            ));
        }
        self.debug
            .inspection
            .history
            .iter()
            .map(|record| {
                self.validate_history_scope(record.entry.lease.scope)?;
                Ok(record.entry.clone())
            })
            .collect()
    }
    fn validate_history_scope(&self, scope: InvocationScope) -> RuntimeResult<()> {
        scope.validate().map_err(|message| invalid(&message))?;
        if scope.run != self.run || self.state == RunState::Stopped {
            return Err(invalid(
                "debug history belongs to a retired or different Run",
            ));
        }
        self.owners.get(self.run, scope.owner)?;
        // Faulted instances remain inspectable; closing/retired identities never do.
        self.instances
            .get(&scope.instance.instance)
            .filter(|instance| instance.handle == scope.instance)
            .ok_or_else(|| invalid("debug history instance retired or changed"))?;
        Ok(())
    }
    fn history_record(&self, lease: &DebugHistoryLease) -> RuntimeResult<&RetainedInspection> {
        self.validate_history_scope(lease.scope)?;
        self.debug
            .inspection
            .history
            .iter()
            .find(|record| record.entry.lease == *lease)
            .ok_or_else(|| invalid("debug history lease evicted, retired, or changed"))
    }
    pub fn debug_history_trace(
        &self,
        lease: &DebugHistoryLease,
        limit: usize,
        bytes: usize,
    ) -> RuntimeResult<DebugTraceSnapshot> {
        let record = self.history_record(lease)?;
        check_trace_limits(limit, bytes)?;
        let trace = record.trace.as_ref().ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "terminal trace was not captured",
            )
        })?;
        bounded_trace(trace, limit, bytes)
    }
    pub fn debug_history_fault(
        &self,
        lease: &DebugHistoryLease,
        limits: DebugSnapshotLimits,
    ) -> RuntimeResult<DebugFaultSnapshot> {
        let record = self.history_record(lease)?;
        check_limits(limits)?;
        let fault = record.fault.as_ref().ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "terminal fault was not captured",
            )
        })?;
        bounded_fault(fault, limits)
    }
    pub fn debug_history_variables(
        &self,
        lease: &DebugHistoryLease,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> RuntimeResult<DebugHistoryVariablePage> {
        let record = self.history_record(lease)?;
        if !record.variables_captured {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "terminal instance variables were not captured",
            ));
        }
        if limit == 0
            || limit > 256
            || max_bytes < size_of::<DebugHistoryVariablePage>() + size_of::<DebugVariableRow>()
            || max_bytes > 1024 * 1024
        {
            return Err(budget_error(
                "private history variable query exceeds limits",
            ));
        }
        let mut bytes = size_of::<DebugHistoryVariablePage>();
        let mut values = Vec::new();
        let mut truncated = record.variables_truncated;
        for row in record.variables.iter().skip(offset).take(limit) {
            if bytes.saturating_add(size_of::<DebugVariableRow>()) > max_bytes {
                truncated = true;
                break;
            }
            bytes += size_of::<DebugVariableRow>();
            let value_bytes = value_size(&row.value);
            let keep = bytes.saturating_add(value_bytes) <= max_bytes;
            if keep {
                bytes += value_bytes;
            }
            truncated |= !keep || row.truncated;
            values.push(DebugVariableRow {
                id: row.id,
                ty: row.ty.clone(),
                value: if keep { row.value.clone() } else { None },
                truncated: row.truncated || !keep,
            });
        }
        let next = offset.saturating_add(values.len());
        Ok(DebugHistoryVariablePage {
            lease: *lease,
            values,
            next_offset: (next < record.variables.len()).then_some(next),
            bytes,
            truncated,
            total: record.variables_total,
        })
    }

    pub(crate) fn retain_debug_task_failure(&mut self, id: TaskId, message: &str) {
        if !capture_enabled(&self.debug.inspection.policy) {
            return;
        }
        if let Some(task) = self.scheduler.tasks.remove(&id) {
            self.retain_debug_terminal(&task, DebugTargetState::Faulted, Some(message));
            self.scheduler.tasks.insert(id, task);
        }
    }
    /// Capture only an existing invocation after cancellation has been accepted,
    /// before its public ancestry and VM frames are retired. This neither runs
    /// the VM nor synthesizes an invocation; the reserved history budget and
    /// first-terminal-record rule remain shared with completion and failure.
    pub(crate) fn retain_debug_task_cancellation(&mut self, id: TaskId) {
        if !capture_enabled(&self.debug.inspection.policy) {
            return;
        }
        if let Some(task) = self.scheduler.tasks.remove(&id) {
            self.retain_debug_terminal(&task, DebugTargetState::Cancelled, None);
            self.scheduler.tasks.insert(id, task);
        }
    }
    /// Called before VM cleanup; uses only the history capacity reserved at policy installation.
    pub(crate) fn retain_debug_terminal(
        &mut self,
        task: &RuntimeTask,
        state: DebugTargetState,
        message: Option<&str>,
    ) {
        let capture = self.debug.inspection.policy;
        let enabled_trace = capture.trace_events != 0 && capture.trace_bytes != 0;
        if (!enabled_trace && !(capture.capture_faults && message.is_some()))
            || self.debug.inspection.reserved_bytes == 0
            || self.debug.inspection.limits.records == 0
            || self
                .debug
                .inspection
                .history
                .iter()
                .any(|record| record.entry.lease.scope == task.scope)
        {
            return;
        }
        if self.validate_history_scope(task.scope).is_err() {
            return;
        }
        // The first capture wins (allocation faults are captured before cancel clears frames).
        let Some(generation) = self.debug.inspection.generation.checked_add(1) else {
            return;
        };
        let header = size_of::<RetainedInspection>();
        let payload_budget = self.debug.inspection.reserved_bytes.saturating_sub(header);
        let minimum_fault = if message.is_some() && capture.capture_faults {
            size_of::<DebugFaultSnapshot>()
        } else {
            0
        };
        // Preflight fixed metadata plus effect-node strings without allocating.
        // This also works when the terminating VM has been removed from tasks.
        let call_budget = (16 * 1024).min(payload_budget.saturating_sub(minimum_fault));
        let mut call_scope = task.scope;
        let mut call_count = 0usize;
        let mut call_bytes = 0usize;
        let mut calls_truncated = false;
        while let Some(request) = self.public.requests.get(&call_scope.task) {
            let bytes = size_of::<DebugHistoryCall>().saturating_add(
                request
                    .caller_effect
                    .as_ref()
                    .map_or(0, |effect| effect.node.len()),
            );
            if request.target_scope != call_scope
                || call_count == 16
                || call_bytes.saturating_add(bytes) > call_budget
            {
                calls_truncated = true;
                break;
            }
            call_count += 1;
            call_bytes += bytes;
            call_scope = request.caller_scope;
        }
        let summary = message.map(|message| {
            text_prefix(
                message,
                1024.min(self.limits.diagnostic_message_bytes).min(
                    payload_budget
                        .saturating_sub(minimum_fault)
                        .saturating_sub(call_bytes),
                ),
            )
        });
        let remaining = payload_budget
            .saturating_sub(summary.map_or(0, str::len))
            .saturating_sub(call_bytes);
        let fault_budget = if message.is_some() && capture.capture_faults {
            capture.fault_limits.bytes.min(remaining)
        } else {
            0
        };
        let trace_budget = if enabled_trace {
            capture
                .trace_bytes
                .min(remaining.saturating_sub(fault_budget))
        } else {
            0
        };
        let planned = header
            .saturating_add(call_bytes)
            .saturating_add(summary.map_or(0, str::len))
            .saturating_add(fault_budget)
            .saturating_add(trace_budget);
        // Make room before copying VM data: old records and the new copy share one reservation.
        while self.debug.inspection.history.len() >= self.debug.inspection.limits.records
            || self.debug.inspection.used_bytes.saturating_add(planned)
                > self.debug.inspection.reserved_bytes
        {
            self.debug.inspection.evict_front();
        }
        // Copy only after old retained records have yielded their reservation.
        let mut calls = Vec::with_capacity(call_count);
        call_scope = task.scope;
        for _ in 0..call_count {
            let request = &self.public.requests[&call_scope.task];
            let caller = self.instances.get(&request.caller_scope.instance.instance);
            let target = self.instances.get(&request.target_scope.instance.instance);
            calls.push(DebugHistoryCall {
                call: PublicCallObservation {
                    caller: request.caller_scope,
                    caller_effect: request.caller_effect.clone(),
                    target: request.target_scope,
                    ticket: request.ticket,
                    kind: request.lease.kind(),
                },
                caller_code_source: caller.and_then(|record| record.program.definition_source),
                target_code_source: target.and_then(|record| record.program.definition_source),
                caller_endpoint_source: caller.and_then(|record| record.source_resource),
                target_endpoint_source: target.and_then(|record| record.source_resource),
            });
            call_scope = request.caller_scope;
        }
        let mut variables = Vec::new();
        let mut variable_bytes = 0usize;
        let instance = &self.instances[&task.scope.instance.instance];
        let variables_total = if capture.capture_faults && message.is_some() {
            instance.variables.len()
        } else {
            0
        };
        // Leave room for real VM frame/pin rows; both sets share the one fault count/byte budget.
        let variable_limit = 64.min(capture.fault_limits.values / 2);
        let variable_budget = (16 * 1024).min(fault_budget.saturating_sub(minimum_fault) / 2);
        let mut variables_truncated = false;
        if variables_total != 0 {
            for (id, value) in instance.variables.iter().take(variable_limit) {
                if variable_bytes.saturating_add(size_of::<DebugVariableRow>()) > variable_budget {
                    variables_truncated = true;
                    break;
                }
                variable_bytes += size_of::<DebugVariableRow>();
                let size = crate::events::value_bytes(value).unwrap_or(usize::MAX);
                let keep = variable_bytes.saturating_add(size) <= variable_budget;
                if keep {
                    variable_bytes += size;
                }
                variables_truncated |= !keep;
                variables.push(DebugVariableRow {
                    id: *id,
                    ty: instance.program.variables[id].0.clone(),
                    value: keep.then(|| value.clone()),
                    truncated: !keep,
                });
            }
            variables_truncated |= variables.len() < variables_total;
        }
        let vm_fault_budget = fault_budget.saturating_sub(variable_bytes);
        let mut fault = if vm_fault_budget >= size_of::<DebugFaultSnapshot>() {
            let limits = DebugSnapshotLimits {
                bytes: vm_fault_budget,
                values: capture.fault_limits.values.saturating_sub(variables.len()),
                ..capture.fault_limits
            };
            let text = text_prefix(
                message.unwrap_or_default(),
                vm_fault_budget
                    .saturating_sub(size_of::<DebugFaultSnapshot>())
                    .min(1024),
            );
            task.vm.debug_failure_snapshot(text, limits).ok()
        } else {
            None
        };
        if let Some(fault) = &mut fault {
            fault.truncated |= variables_truncated;
        }
        let trace = if trace_budget >= size_of::<DebugTraceSnapshot>() {
            task.vm.debug_trace(capture.trace_events, trace_budget).ok()
        } else {
            None
        };
        let record = &self.instances[&task.scope.instance.instance];
        let mut retained = RetainedInspection {
            entry: DebugHistoryEntry {
                lease: DebugHistoryLease {
                    scope: task.scope,
                    generation,
                },
                state,
                code_source: record.program.definition_source,
                endpoint_source: record.source_resource,
                calls,
                calls_truncated,
                fault_message: summary.map(str::to_owned),
            },
            trace,
            fault,
            variables,
            variables_captured: capture.capture_faults && message.is_some(),
            variables_total,
            variables_truncated,
            bytes: 0,
        };
        // Account container/name/value bytes, independently of VM's cumulative charged_bytes.
        // Trim in place; never clone the retained copy to fit the reservation.
        loop {
            retained.bytes = header
                .saturating_add(history_calls_size(&retained.entry.calls))
                .saturating_add(retained.entry.fault_message.as_ref().map_or(0, String::len))
                .saturating_add(retained.trace.as_ref().map_or(0, trace_size))
                .saturating_add(retained.fault.as_ref().map_or(0, fault_size))
                .saturating_add(retained.variables.iter().fold(0usize, |bytes, row| {
                    bytes
                        .saturating_add(size_of::<DebugVariableRow>())
                        .saturating_add(value_size(&row.value))
                }));
            if retained.bytes <= planned {
                break;
            }
            if let Some(trace) = &mut retained.trace
                && !trace.events.is_empty()
            {
                trace.events.remove(0);
                trace.dropped = trace.dropped.saturating_add(1);
                trace.truncated = true;
                continue;
            }
            if let Some(fault) = &mut retained.fault {
                fault.truncated = true;
                if fault.pins.pop().is_some() || fault.frames.pop().is_some() {
                    continue;
                }
                if !fault.message.is_empty() {
                    fault.message.clear();
                    continue;
                }
            }
            if retained.variables.pop().is_some() {
                retained.variables_truncated = true;
                continue;
            }
            retained.trace = None;
            retained.fault = None;
        }
        self.debug.inspection.generation = generation;
        self.debug.inspection.used_bytes = self
            .debug
            .inspection
            .used_bytes
            .saturating_add(retained.bytes);
        self.debug.inspection.history.push_back(retained);
    }
    pub(crate) fn retire_debug_history_owners(&mut self, owners: &BTreeSet<OwnerId>) {
        self.debug
            .inspection
            .history
            .retain(|record| !owners.contains(&record.entry.lease.scope.owner.owner));
        self.debug.inspection.used_bytes = self
            .debug
            .inspection
            .history
            .iter()
            .fold(0usize, |bytes, record| bytes.saturating_add(record.bytes));
    }
    pub(crate) fn clear_debug_history(&mut self) {
        self.debug.inspection.history.clear();
        self.debug.inspection.used_bytes = 0;
        self.debug.inspection.reserved_bytes = 0;
    }
}

fn bounded_trace(
    trace: &DebugTraceSnapshot,
    limit: usize,
    max_bytes: usize,
) -> RuntimeResult<DebugTraceSnapshot> {
    let mut bytes = size_of::<DebugTraceSnapshot>();
    if bytes > max_bytes {
        return Err(budget_error("trace header exceeds query byte budget"));
    }
    let mut events = Vec::new();
    for event in trace.events.iter().rev().take(limit) {
        let size = size_of::<DebugTraceRecord>().saturating_add(event.cursor.runtime_node.len());
        if bytes.saturating_add(size) > max_bytes {
            break;
        }
        bytes += size;
        events.push(event.clone());
    }
    events.reverse();
    let truncated = trace.truncated || events.len() < trace.events.len();
    Ok(DebugTraceSnapshot {
        scope: trace.scope,
        definition_source: trace.definition_source,
        events,
        total: trace.total,
        dropped: trace.dropped,
        truncated,
        enabled: trace.enabled,
    })
}

struct ReadBudget {
    bytes: usize,
    values: usize,
    max_bytes: usize,
    max_values: usize,
    truncated: bool,
}
impl ReadBudget {
    fn take(&mut self, bytes: usize) -> bool {
        if self.bytes.saturating_add(bytes) > self.max_bytes {
            self.truncated = true;
            return false;
        }
        self.bytes += bytes;
        true
    }
    fn row(&mut self, metadata: usize, value: &Option<Value>) -> Option<(Option<Value>, bool)> {
        if self.values >= self.max_values || !self.take(metadata) {
            self.truncated = true;
            return None;
        }
        self.values += 1;
        let keep = self.take(value_size(value));
        Some((if keep { value.clone() } else { None }, !keep))
    }
    fn values(&mut self, rows: &[DebugValueSnapshot]) -> Vec<DebugValueSnapshot> {
        rows.iter()
            .filter_map(|row| {
                let (value, truncated) = self.row(
                    size_of::<DebugValueSnapshot>().saturating_add(row.name.len()),
                    &row.value,
                )?;
                Some(DebugValueSnapshot {
                    name: row.name.clone(),
                    port: row.port,
                    ty: row.ty.clone(),
                    value,
                    truncated: row.truncated || truncated,
                })
            })
            .collect()
    }
}
fn bounded_fault(
    fault: &DebugFaultSnapshot,
    limits: DebugSnapshotLimits,
) -> RuntimeResult<DebugFaultSnapshot> {
    let mut budget = ReadBudget {
        bytes: 0,
        values: 0,
        max_bytes: limits.bytes,
        max_values: limits.values,
        truncated: fault.truncated,
    };
    if !budget.take(size_of::<DebugFaultSnapshot>()) {
        return Err(budget_error("fault header exceeds query byte budget"));
    }
    let message = text_prefix(&fault.message, limits.bytes.saturating_sub(budget.bytes));
    budget.take(message.len());
    budget.truncated |= message.len() < fault.message.len();
    let mut frames = Vec::new();
    for frame in fault.frames.iter().take(limits.frames) {
        if !budget.take(size_of::<DebugFrameSnapshot>()) {
            break;
        }
        let arguments = budget.values(&frame.arguments);
        let locals = frame
            .locals
            .iter()
            .filter_map(|row| {
                let (value, truncated) = budget.row(
                    size_of::<DebugLocalSnapshot>().saturating_add(row.name.len()),
                    &row.value,
                )?;
                Some(DebugLocalSnapshot {
                    id: row.id,
                    name: row.name.clone(),
                    ty: row.ty.clone(),
                    value,
                    truncated: row.truncated || truncated,
                })
            })
            .collect::<Vec<_>>();
        let outputs = budget.values(&frame.outputs);
        let temporaries = budget.values(&frame.temporaries);
        let frame_truncated = frame.truncated
            || arguments.len() < frame.arguments.len()
            || locals.len() < frame.locals.len()
            || outputs.len() < frame.outputs.len()
            || temporaries.len() < frame.temporaries.len()
            || arguments
                .iter()
                .chain(&outputs)
                .chain(&temporaries)
                .any(|row| row.truncated)
            || locals.iter().any(|row| row.truncated);
        budget.truncated |= frame_truncated;
        frames.push(DebugFrameSnapshot {
            frame: frame.frame,
            graph: frame.graph,
            entry: frame.entry,
            source: frame.source.clone(),
            arguments,
            locals,
            local_epoch: frame.local_epoch,
            outputs,
            temporaries,
            truncated: frame_truncated,
        });
    }
    budget.truncated |= frames.len() < fault.frames.len();
    let mut pins = Vec::new();
    for pin in &fault.pins {
        if !frames.iter().any(|frame| frame.frame == pin.frame) {
            budget.truncated = true;
            continue;
        }
        let Some((value, truncated)) = budget.row(size_of::<DebugPinSnapshot>(), &pin.value) else {
            continue;
        };
        pins.push(DebugPinSnapshot {
            source: pin.source.clone(),
            frame: pin.frame,
            ty: pin.ty.clone(),
            value,
            state: if truncated {
                DebugPinState::Truncated
            } else {
                pin.state
            },
        });
    }
    budget.truncated |= pins.len() < fault.pins.len();
    Ok(DebugFaultSnapshot {
        scope: fault.scope,
        definition_source: fault.definition_source,
        source: fault.source.clone(),
        frames,
        pins,
        message: message.to_owned(),
        steps_used: fault.steps_used,
        charged_bytes: fault.charged_bytes,
        truncated: budget.truncated,
    })
}
