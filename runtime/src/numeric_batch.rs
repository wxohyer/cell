//! Reliable, bounded numerical Function evaluation. No UI or sampling geometry.
use crate::{bridge::RuntimeHost, *};
use blueprint::*;
use cell_id::{CellId, IdGeneratorExt, SystemIdGenerator};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NumericBatchHandle {
    id: CellId,
    instance: InstanceHandle,
}
/// A sealed per-instance function capability. Weak code ownership prevents an idle
/// consumer retaining Runtime's prepared cache after Owner close or Stop.
#[derive(Clone)]
pub struct NumericFunctionHandle {
    instance: InstanceHandle,
    prepared: Weak<PreparedProgram>,
    selector: NumericFunctionSelector,
    parameters: Vec<blueprint_definition::PortId>,
}
impl std::fmt::Debug for NumericFunctionHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NumericFunctionHandle")
            .field("instance", &self.instance)
            .field("selector", &self.selector)
            .finish()
    }
}
impl NumericFunctionHandle {
    pub fn selector(&self) -> &NumericFunctionSelector {
        &self.selector
    }
    pub fn parameters(&self) -> &[blueprint_definition::PortId] {
        &self.parameters
    }
    fn validate_parameters(&self, values: &NamedValues) -> Result<(), String> {
        if values.len() != self.parameters.len()
            || self
                .parameters
                .iter()
                .any(|id| !matches!(values.get(id),Some(Value::Float(v)) if v.is_finite()))
        {
            Err("numeric function requires an exact finite Number parameter snapshot".into())
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct NumericBatchLimits {
    pub max_samples: usize,
    pub steps: u64,
    pub retained_bytes: usize,
}
impl Default for NumericBatchLimits {
    fn default() -> Self {
        Self {
            max_samples: 4096,
            steps: 100_000,
            retained_bytes: 4 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumericSample {
    pub x: f64,
    pub y: f64,
    pub valid: bool,
}
#[derive(Clone, Debug)]
pub struct NumericBatchResult {
    pub samples: Vec<NumericSample>,
    pub steps: u64,
    pub retained_bytes: usize,
}
pub(crate) struct NumericBatch {
    handle: NumericBatchHandle,
    plan: NumericFunctionHandle,
    prepared: Arc<PreparedProgram>,
    parameters: NamedValues,
    xs: Vec<f64>,
    samples: Vec<NumericSample>,
    /// 无装箱可复用标量字节码内核（优先启用，零逐点 ProgramInvocation 分配）。
    kernel: Option<NumericBatchEvaluator>,
    kernel_scope: Option<InvocationScope>,
    kernel_fallback: bool,
    vm: Option<ProgramInvocation>,
    vm_bytes: usize,
    limits: NumericBatchLimits,
    steps: u64,
    allocated: usize,
    reserved: usize,
    result: Option<RuntimeResult<NumericBatchResult>>,
}
#[derive(Default)]
pub(crate) struct NumericBatches {
    pub jobs: BTreeMap<CellId, NumericBatch>,
    cursor: Option<CellId>,
}
impl NumericBatches {
    pub(crate) fn bytes(&self) -> usize {
        self.jobs
            .values()
            .map(|j| j.reserved)
            .fold(0, usize::saturating_add)
    }
    pub(crate) fn active(&self) -> usize {
        self.jobs.values().filter(|j| j.result.is_none()).count()
    }
    pub(crate) fn retire_instance(&mut self, instance: InstanceHandle) {
        self.jobs.retain(|_, job| job.handle.instance != instance);
    }
    pub(crate) fn retire_owners(&mut self, ids: &BTreeSet<OwnerId>) {
        self.jobs
            .retain(|_, j| !ids.contains(&j.handle.instance.owner.owner));
    }
}
fn failure(kind: RuntimeErrorKind, message: impl Into<String>) -> RuntimeError {
    RuntimeError::new(kind, message)
}
impl RunSession {
    /// A checked plan over the instance's existing canonical, budgeted prepared program.
    pub fn numeric_function(
        &self,
        instance: InstanceHandle,
        selector: NumericFunctionSelector,
    ) -> RuntimeResult<NumericFunctionHandle> {
        self.ensure_open()?;
        let record = self.instance(instance)?;
        let checked = checked_numeric_function(record.prepared.clone(), selector).map_err(|e| {
            RuntimeError {
                kind: RuntimeErrorKind::Protocol,
                message: e.message,
                source: e.source.map(Box::new),
                scope: None,
                library_error: None,
            }
        })?;
        Ok(NumericFunctionHandle {
            instance,
            prepared: Arc::downgrade(&record.prepared),
            selector: checked.selector().clone(),
            parameters: checked.parameters().to_vec(),
        })
    }
    pub fn begin_numeric_batch(
        &mut self,
        instance: InstanceHandle,
        plan: NumericFunctionHandle,
        parameters: NamedValues,
        xs: Vec<f64>,
        limits: NumericBatchLimits,
    ) -> RuntimeResult<NumericBatchHandle> {
        self.ensure_open()?;
        if self.owners.get(self.run, instance.owner)?.state != OwnerState::Ready {
            return Err(failure(
                RuntimeErrorKind::NotReady,
                "numeric batch owner must be Ready",
            ));
        }
        let record = self.instance(instance)?;
        if plan.instance != instance
            || !plan
                .prepared
                .upgrade()
                .is_some_and(|p| Arc::ptr_eq(&record.prepared, &p))
        {
            return Err(failure(
                RuntimeErrorKind::InvalidHandle,
                "numeric plan is not the instance's exact prepared program",
            ));
        }
        let prepared = record.prepared.clone();
        plan.validate_parameters(&parameters)
            .map_err(|e| failure(RuntimeErrorKind::TypeMismatch, e))?;
        if !(1..=4096).contains(&limits.max_samples)
            || xs.len() > limits.max_samples
            || !xs.iter().all(|x| x.is_finite())
            || limits.steps == 0
            || limits.steps > self.execution_limits.steps
            || limits.retained_bytes < 4096
            || limits.retained_bytes > self.execution_limits.retained_bytes
        {
            return Err(failure(
                RuntimeErrorKind::InvalidLimits,
                "invalid numerical batch limits or finite inputs",
            ));
        }
        if xs.capacity() > limits.max_samples {
            return Err(failure(
                RuntimeErrorKind::Budget,
                "numeric input capacity exceeds sample cap; provide compact storage",
            ));
        }
        if self.numeric_batches.jobs.len() >= 8 || self.total_task_count() >= self.limits.tasks {
            return Err(failure(
                RuntimeErrorKind::Budget,
                "numeric job capacity exceeded",
            ));
        }
        // Reserve the entire private VM envelope and result slots before starting. This
        // reliable storage is independent of the lossy diagnostic completion window.
        let storage = xs
            .capacity()
            .checked_mul(std::mem::size_of::<f64>())
            .and_then(|n| {
                xs.len()
                    .checked_mul(std::mem::size_of::<NumericSample>())
                    .and_then(|output| n.checked_add(output))
            })
            .and_then(|n| n.checked_add(parameters.len() * 128 + 2048))
            .ok_or_else(|| failure(RuntimeErrorKind::Budget, "numeric storage overflow"))?;
        let reserved = storage
            .checked_add(limits.retained_bytes)
            .ok_or_else(|| failure(RuntimeErrorKind::Budget, "numeric reservation overflow"))?;
        if self
            .live_bytes()
            .checked_add(reserved)
            .is_none_or(|n| n > self.limits.live_bytes)
        {
            return Err(failure(
                RuntimeErrorKind::Budget,
                "numeric result/private reservation exceeds run capacity",
            ));
        }
        let handle = NumericBatchHandle {
            id: SystemIdGenerator.generate::<TaskId>().into_raw(),
            instance,
        };
        let samples = Vec::with_capacity(xs.len());
        let result = xs.is_empty().then(|| {
            Ok(NumericBatchResult {
                samples: Vec::new(),
                steps: 0,
                retained_bytes: storage,
            })
        });
        self.numeric_batches.jobs.insert(
            handle.id,
            NumericBatch {
                handle,
                plan,
                prepared,
                parameters,
                xs,
                samples,
                kernel: None,
                kernel_scope: None,
                kernel_fallback: false,
                vm: None,
                vm_bytes: 0,
                limits,
                steps: 0,
                allocated: 0,
                reserved,
                result,
            },
        );
        Ok(handle)
    }
    pub fn take_numeric_batch_result(
        &mut self,
        handle: NumericBatchHandle,
    ) -> RuntimeResult<Option<NumericBatchResult>> {
        self.instance(handle.instance)?;
        let job = self
            .numeric_batches
            .jobs
            .get(&handle.id)
            .filter(|j| j.handle == handle)
            .ok_or_else(|| {
                failure(
                    RuntimeErrorKind::InvalidHandle,
                    "numeric job is retired or foreign",
                )
            })?;
        if job.result.is_none() {
            return Ok(None);
        }
        let mut job = self.numeric_batches.jobs.remove(&handle.id).unwrap();
        let result = job.result.take().unwrap().map(Some);
        drop(job);
        self.prune_prepared_programs();
        result
    }
    pub fn cancel_numeric_batch(
        &mut self,
        handle: NumericBatchHandle,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<()> {
        self.instance(handle.instance)?;
        if !self
            .numeric_batches
            .jobs
            .get(&handle.id)
            .is_some_and(|j| j.handle == handle)
        {
            return Err(failure(
                RuntimeErrorKind::InvalidHandle,
                "numeric job is retired or foreign",
            ));
        }
        let mut job = self.numeric_batches.jobs.remove(&handle.id).unwrap();
        if let Some(mut vm) = job.vm.take() {
            vm.cancel(&mut RuntimeHost {
                session: self,
                dispatcher: host,
            });
        }
        drop(job);
        self.prune_prepared_programs();
        Ok(())
    }
    /// One round-robin slice. Called by the ordinary scheduler with its remaining frame budget.
    pub(crate) fn advance_numeric_slice(
        &mut self,
        host: &mut dyn HostDispatcher,
        available: usize,
        allocation_remaining: usize,
    ) -> (u64, usize) {
        if available == 0
            || allocation_remaining == 0
            || self.numeric_batches.active() == 0
            || host.safe_point_required()
        {
            return (0, 0);
        }
        let after = self.numeric_batches.cursor;
        let id = self
            .numeric_batches
            .jobs
            .iter()
            .filter(|(_, j)| j.result.is_none())
            .find(|(id, _)| after.is_none_or(|a| **id > a))
            .or_else(|| {
                self.numeric_batches
                    .jobs
                    .iter()
                    .find(|(_, j)| j.result.is_none())
            })
            .map(|(id, _)| *id);
        let Some(id) = id else {
            return (0, 0);
        };
        self.numeric_batches.cursor = Some(id);
        let mut job = self.numeric_batches.jobs.remove(&id).unwrap();
        // Keep the full reservation visible while the job is outside the map during Host calls.
        self.numeric_inflight_reservation = job.reserved;
        let before_allocated = job.allocated;
        let steps = self.advance_numeric_job(
            &mut job,
            host,
            available.min(self.limits.owner_slice_steps),
            allocation_remaining,
        );
        let allocated = job.allocated.saturating_sub(before_allocated);
        if allocated > allocation_remaining {
            let mut error = failure(
                RuntimeErrorKind::Budget,
                "numeric batch exceeded remaining per-tick allocation budget",
            );
            error.source = job
                .vm
                .as_ref()
                .and_then(|vm| vm.source_location())
                .map(Box::new);
            job.result = Some(Err(error));
            job.vm = None;
        }
        self.numeric_inflight_reservation = 0;
        self.inflight_allocation = None;
        self.numeric_batches.jobs.insert(id, job);
        (steps, allocated)
    }
    fn advance_numeric_job(
        &mut self,
        job: &mut NumericBatch,
        host: &mut dyn HostDispatcher,
        slice: usize,
        allocation_remaining: usize,
    ) -> u64 {
        if self.instance(job.handle.instance).is_err() {
            job.result = Some(Err(failure(
                RuntimeErrorKind::InvalidHandle,
                "numeric instance retired",
            )));
            return 1;
        }
        if job.steps >= job.limits.steps {
            job.result = Some(Err(failure(
                RuntimeErrorKind::Budget,
                "numeric batch step budget exhausted",
            )));
            job.kernel = None;
            job.vm = None;
            return 1;
        }
        // 优先走零分配可复用的无装箱标量字节码内核，避免为每个采样点重建 ProgramInvocation。
        if !job.kernel_fallback && job.kernel.is_none() && job.vm.is_none() {
            let limits = ExecutionLimits {
                steps: job.limits.steps - job.steps,
                retained_bytes: job.limits.retained_bytes.saturating_sub(job.allocated),
                ..self.execution_limits
            };
            match checked_numeric_function(job.prepared.clone(), job.plan.selector().clone())
                .map_err(|e| e.message)
                .and_then(|checked| {
                    NumericBatchEvaluator::try_new(&checked, &job.parameters, limits)
                }) {
                Ok(Some(eval)) => {
                    let initial = eval.retained_bytes();
                    if initial > allocation_remaining {
                        job.result = Some(Err(failure(
                            RuntimeErrorKind::Budget,
                            "numeric invocation initial allocation exceeds current tick budget",
                        )));
                        return 1;
                    }
                    job.allocated = job.allocated.saturating_add(initial);
                    job.vm_bytes = initial;
                    if job.allocated > job.limits.retained_bytes {
                        job.result = Some(Err(failure(
                            RuntimeErrorKind::Budget,
                            "numeric batch cumulative memory budget exhausted",
                        )));
                        return 1;
                    }
                    let scope = InvocationScope {
                        run: self.run,
                        owner: job.handle.instance.owner,
                        instance: job.handle.instance,
                        invocation: SystemIdGenerator.generate(),
                        task: SystemIdGenerator.generate(),
                    };
                    job.kernel = Some(eval);
                    job.kernel_scope = Some(scope);
                }
                Ok(None) => {
                    job.kernel_fallback = true;
                }
                Err(e) => {
                    job.result = Some(Err(crate::instance::invocation_constructor_error(e)));
                    return 1;
                }
            }
        }
        if let Some(eval) = job.kernel.as_mut() {
            let scope = job.kernel_scope.unwrap();
            let step_budget = slice
                .min((job.limits.steps - job.steps) as usize)
                .min(u32::MAX as usize) as u32;
            let start_idx = job.samples.len();
            let samples_out = &mut job.samples;
            let outcome = eval.eval_slice(
                &job.xs,
                start_idx,
                &mut RuntimeHost {
                    session: self,
                    dispatcher: host,
                },
                &scope,
                step_budget,
                |s| {
                    samples_out.push(NumericSample {
                        x: s.x,
                        y: s.y,
                        valid: s.valid,
                    });
                },
            );
            let bytes = eval.retained_bytes();
            job.allocated = job
                .allocated
                .saturating_add(bytes.saturating_sub(job.vm_bytes));
            job.vm_bytes = bytes;
            let raw_consumed = match &outcome {
                NumericEvalSliceOutcome::Yielded { steps_consumed }
                | NumericEvalSliceOutcome::Completed { steps_consumed }
                | NumericEvalSliceOutcome::Faulted { steps_consumed, .. } => *steps_consumed,
            };
            let consumed = u64::from(raw_consumed.max(1));
            job.steps = job.steps.saturating_add(consumed);
            if job.allocated > job.limits.retained_bytes {
                job.result = Some(Err(failure(
                    RuntimeErrorKind::Budget,
                    "numeric batch cumulative memory budget exhausted",
                )));
                job.kernel = None;
                return consumed;
            }
            match outcome {
                NumericEvalSliceOutcome::Yielded { .. } => {}
                NumericEvalSliceOutcome::Completed { .. } => {
                    job.kernel = None;
                    job.result = Some(Ok(NumericBatchResult {
                        samples: std::mem::take(&mut job.samples),
                        steps: job.steps,
                        retained_bytes: job.allocated,
                    }));
                }
                NumericEvalSliceOutcome::Faulted {
                    message,
                    source,
                    library_error,
                    ..
                } => {
                    let storage_budget =
                        crate::instance::invocation_constructor_error(message.clone()).kind
                            == RuntimeErrorKind::Budget;
                    // 仅按结构化预算错误归类，严禁用 `job.steps >= job.limits.steps` 反推覆盖最后一步发生的除零等真实运行错误。
                    let mut e = failure(
                        if storage_budget
                            || message == "execution step budget exhausted"
                            || message == "execution call depth exhausted"
                            || library_error
                                .as_ref()
                                .is_some_and(|err| err.kind == LibraryCallErrorKind::Budget)
                        {
                            RuntimeErrorKind::Budget
                        } else if message.starts_with("numeric result ") {
                            RuntimeErrorKind::TypeMismatch
                        } else {
                            RuntimeErrorKind::Host
                        },
                        message,
                    );
                    e.scope = Some(Box::new(scope));
                    e.source = source.map(Box::new);
                    e.library_error = library_error.map(Box::new);
                    job.result = Some(Err(e));
                    job.kernel = None;
                }
            }
            return consumed;
        }
        if job.vm.is_none() {
            let initial = ProgramInvocation::base_control_bytes()
                .saturating_add(job.parameters.len().saturating_mul(128))
                .saturating_add(512);
            if initial > allocation_remaining {
                job.result = Some(Err(failure(
                    RuntimeErrorKind::Budget,
                    "numeric invocation initial allocation exceeds current tick budget",
                )));
                return 1;
            }
            let mut args = job.parameters.clone();
            args.insert(
                job.plan.selector().x,
                Value::Float(job.xs[job.samples.len()]),
            );
            let scope = InvocationScope {
                run: self.run,
                owner: job.handle.instance.owner,
                instance: job.handle.instance,
                invocation: SystemIdGenerator.generate(),
                task: SystemIdGenerator.generate(),
            };
            let limits = ExecutionLimits {
                steps: job.limits.steps - job.steps,
                retained_bytes: job.limits.retained_bytes.saturating_sub(job.allocated),
                ..self.execution_limits
            };
            match ProgramInvocation::new_synchronous_prepared(
                job.prepared.clone(),
                EntryKey::Function(job.plan.selector().function),
                scope,
                args,
                limits,
            ) {
                Ok(vm) => {
                    job.vm = Some(vm);
                    job.vm_bytes = 0;
                }
                Err(e) => {
                    job.result = Some(Err(crate::instance::invocation_constructor_error(e)));
                    return 1;
                }
            }
        }
        let vm = job.vm.as_mut().unwrap();
        let step = vm.step(
            &mut RuntimeHost {
                session: self,
                dispatcher: host,
            },
            slice
                .min((job.limits.steps - job.steps) as usize)
                .min(u32::MAX as usize) as u32,
        );
        let consumed = u64::from(step.steps_consumed.max(1));
        job.steps = job.steps.saturating_add(consumed);
        let bytes = vm.retained_bytes();
        job.allocated = job
            .allocated
            .saturating_add(bytes.saturating_sub(job.vm_bytes));
        job.vm_bytes = bytes;
        if job.allocated > job.limits.retained_bytes {
            job.result = Some(Err(failure(
                RuntimeErrorKind::Budget,
                "numeric batch cumulative memory budget exhausted",
            )));
            job.vm = None;
            return consumed;
        }
        match step.state {
            InvocationState::Ready | InvocationState::Yielded => {}
            InvocationState::Completed(values) => {
                let selector = job.plan.selector();
                let y = match values.get(&selector.y) {
                    Some(Value::Float(y)) if y.is_finite() => *y,
                    _ => {
                        job.result = Some(Err(failure(
                            RuntimeErrorKind::TypeMismatch,
                            "numeric result y must be finite Number",
                        )));
                        job.vm = None;
                        return consumed;
                    }
                };
                let valid = match selector.valid {
                    None => true,
                    Some(p) => match values.get(&p) {
                        Some(Value::Bool(v)) => *v,
                        _ => {
                            job.result = Some(Err(failure(
                                RuntimeErrorKind::TypeMismatch,
                                "numeric result valid must be Boolean",
                            )));
                            job.vm = None;
                            return consumed;
                        }
                    },
                };
                job.samples.push(NumericSample {
                    x: job.xs[job.samples.len()],
                    y,
                    valid,
                });
                job.vm = None;
                if job.samples.len() == job.xs.len() {
                    job.result = Some(Ok(NumericBatchResult {
                        samples: std::mem::take(&mut job.samples),
                        steps: job.steps,
                        retained_bytes: job.allocated,
                    }));
                }
            }
            InvocationState::Faulted(message) => {
                let storage_budget = crate::instance::invocation_constructor_error(message.clone())
                    .kind
                    == RuntimeErrorKind::Budget;
                // 仅按结构化预算错误归类，避免最后一步发生的真实运行错误被误判为 Budget。
                let mut e = failure(
                    if storage_budget
                        || message == "execution step budget exhausted"
                        || message == "execution call depth exhausted"
                        || vm
                            .library_error()
                            .is_some_and(|e| e.kind == LibraryCallErrorKind::Budget)
                    {
                        RuntimeErrorKind::Budget
                    } else {
                        RuntimeErrorKind::Host
                    },
                    message,
                );
                e.scope = Some(Box::new(vm.scope()));
                e.source = vm.source_location().map(Box::new);
                e.library_error = vm.library_error().cloned().map(Box::new);
                job.result = Some(Err(e));
                job.vm = None;
            }
            InvocationState::Cancelled => {
                job.result = Some(Err(failure(
                    RuntimeErrorKind::Stopped,
                    "numeric invocation cancelled",
                )));
                job.vm = None;
            }
            _ => {
                job.result = Some(Err(failure(
                    RuntimeErrorKind::Protocol,
                    "numeric function attempted suspension or debug pause",
                )));
                job.vm = None;
            }
        }
        consumed
    }
}
