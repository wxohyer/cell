//! Cooperative finite Tasks for trusted builtins. A Rust step is not preempted;
//! this API provides accounting, not a heap sandbox or a hard deadline.
use crate::{
    native::{ValueBudget, validate_error, validate_outputs},
    *,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

mod contract;
pub(crate) use contract::TaskContract;
pub use contract::{LOG_CAPABILITY, PROGRESS_CAPABILITY};

#[derive(Clone, Copy, Debug)]
pub struct TaskLimits {
    pub invocation: InvocationLimits,
    pub max_units_per_poll: usize,
    pub max_total_units: u64,
    pub max_observations: usize,
    pub max_observation_bytes: usize,
}
impl Default for TaskLimits {
    fn default() -> Self {
        Self {
            invocation: InvocationLimits::default(),
            max_units_per_poll: 256,
            max_total_units: 1_000_000,
            max_observations: 64,
            max_observation_bytes: 64 * 1024,
        }
    }
}
impl TaskLimits {
    fn checked(self) -> NodeResult<Self> {
        let d = Self::default();
        if self.max_units_per_poll == 0
            || self.max_units_per_poll > d.max_units_per_poll
            || self.max_total_units == 0
            || self.max_total_units > d.max_total_units
            || self.max_observations > d.max_observations
            || self.max_observation_bytes > d.max_observation_bytes
            || self.invocation.scalar_bytes > d.invocation.scalar_bytes
            || self.invocation.total_bytes > d.invocation.total_bytes
            || self.invocation.error_bytes > d.invocation.error_bytes
            || self.invocation.host_calls > d.invocation.host_calls
        {
            return Err(NodeError::invalid_contract(
                "Task limits may only tighten SDK bounds",
            ));
        }
        Ok(self)
    }
}
#[derive(Clone, Default)]
pub struct TaskCancellation(Rc<Cell<bool>>);
impl TaskCancellation {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.set(true);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.get()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TaskObservationKind {
    Log {
        message: String,
    },
    Progress {
        label: String,
        completed: u64,
        total: u64,
    },
}
/// A local candidate only. Runtime supplies authoritative call/source identity.
#[derive(Debug, Eq, PartialEq)]
pub struct TaskObservation {
    sequence: u64,
    kind: TaskObservationKind,
}
impl TaskObservation {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
    pub fn kind(&self) -> &TaskObservationKind {
        &self.kind
    }
    pub fn into_kind(self) -> TaskObservationKind {
        self.kind
    }
}
#[derive(Default)]
struct Diagnostics {
    log: bool,
    progress_milestones: Option<u64>,
}
struct State {
    budget: ValueBudget,
    diagnostics: Diagnostics,
    limits: TaskLimits,
    cancellation: TaskCancellation,
    fatal: Option<NodeError>,
    sequence: u64,
    observation_bytes: usize,
    work_units: u64,
    outbox: Vec<TaskObservation>,
    exchange: NumberExchange,
}

// Factory methods select an operation, never a capability string. The legacy
// Animator methods remain callable for source compatibility but no owned Task
// contract admits either operation.
#[derive(Clone, Copy, Eq, PartialEq)]
enum NumberOperation {
    PublicRead,
    PublicWrite,
    AnimatorRead,
    AnimatorSeek,
}

// One invocation has at most one exchange. Only consuming a dispatched,
// acknowledged request can reach Complete.
#[derive(Clone, Copy)]
enum NumberExchange {
    NotRequired,
    Required(NumberOperation),
    ReadQueued,
    ReadDispatched,
    ReadAcknowledged(f64),
    WriteQueued(f64),
    WriteDispatched,
    WriteAcknowledged,
    Complete,
}
impl NumberExchange {
    fn waiting(self) -> bool {
        matches!(
            self,
            Self::ReadQueued | Self::ReadDispatched | Self::WriteQueued(_) | Self::WriteDispatched
        )
    }
}
/// Owned but not constructible by function authors. Clones retain the same
/// call identity, cancellation, sticky failure, byte budget and event counter.
#[derive(Clone)]
pub struct OwnedTaskContext(Rc<RefCell<State>>);
impl OwnedTaskContext {
    fn check(&self) -> NodeResult<()> {
        let mut s = self.0.borrow_mut();
        if s.cancellation.is_cancelled() && s.fatal.is_none() {
            s.fatal = Some(NodeError::sdk(
                NodeErrorKind::Cancelled,
                "Task was cancelled",
            ));
        }
        s.fatal.clone().map_or(Ok(()), Err)
    }
    fn fail<T>(&self, e: NodeError) -> NodeResult<T> {
        let mut s = self.0.borrow_mut();
        Err(s.fatal.get_or_insert(e).clone())
    }
    fn reserve(
        &self,
        bytes: usize,
        declared: impl FnOnce(&Diagnostics) -> bool,
    ) -> NodeResult<u64> {
        self.check()?;
        let result = (|| {
            let mut s = self.0.borrow_mut();
            if !declared(&s.diagnostics) {
                return Err(NodeError::sdk(
                    NodeErrorKind::PermissionDenied,
                    "diagnostic capability was not declared",
                ));
            }
            if s.sequence >= s.limits.max_observations as u64
                || s.observation_bytes
                    .checked_add(bytes)
                    .is_none_or(|n| n > s.limits.max_observation_bytes)
            {
                return Err(NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "Task diagnostic cumulative budget exceeded",
                ));
            }
            s.budget.begin_host_call()?;
            s.budget.add_bytes(bytes)?;
            s.observation_bytes += bytes;
            s.sequence += 1;
            Ok(s.sequence)
        })();
        match result {
            Ok(sequence) => Ok(sequence),
            Err(e) => self.fail(e),
        }
    }
    fn reserve_work_unit(&self) -> NodeResult<()> {
        self.check()?;
        let admitted = {
            let mut s = self.0.borrow_mut();
            if s.work_units >= s.limits.max_total_units {
                false
            } else {
                s.work_units += 1;
                true
            }
        };
        if !admitted {
            return self.fail(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "shared Task work budget exceeded",
            ));
        }
        Ok(())
    }
    pub fn log(&self, message: &str) -> NodeResult<()> {
        if message.len() > 4096 {
            return self.fail(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "Task log exceeds 4096 UTF-8 bytes",
            ));
        }
        let sequence = self.reserve(message.len(), |d| d.log)?;
        self.0.borrow_mut().outbox.push(TaskObservation {
            sequence,
            kind: TaskObservationKind::Log {
                message: message.to_owned(),
            },
        });
        Ok(())
    }
    fn progress(&self, label: &str, completed: u64, total: u64) -> NodeResult<()> {
        if label.len() > 256 {
            return self.fail(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "Task progress label exceeds 256 UTF-8 bytes",
            ));
        }
        // Both counters are part of the shared transport/value budget.
        let sequence = self.reserve(label.len() + 16, |d| d.progress_milestones.is_some())?;
        self.0.borrow_mut().outbox.push(TaskObservation {
            sequence,
            kind: TaskObservationKind::Progress {
                label: label.to_owned(),
                completed,
                total,
            },
        });
        Ok(())
    }
    /// Legacy Animator Task operation. This profile is no longer admitted.
    pub fn animator_read(self) -> BlueprintTask<f64> {
        BlueprintTask {
            context: self,
            fold: Box::new(PublicNumberReadWork {
                value: None,
                operation: NumberOperation::AnimatorRead,
            }),
            progress: None,
        }
    }
    /// Legacy Animator Task operation. This profile is no longer admitted.
    pub fn animator_seek(self, value: f64) -> BlueprintTask<()> {
        BlueprintTask {
            context: self,
            fold: Box::new(PublicNumberWriteWork {
                value,
                operation: NumberOperation::AnimatorSeek,
                completed: false,
            }),
            progress: None,
        }
    }
    pub fn public_number_read(self) -> BlueprintTask<f64> {
        BlueprintTask {
            context: self,
            fold: Box::new(PublicNumberReadWork {
                value: None,
                operation: NumberOperation::PublicRead,
            }),
            progress: None,
        }
    }
    /// Request one public Number write. The receiver and endpoint lease remain
    /// in Runtime; this task cannot complete before its typed acknowledgement.
    pub fn public_number_write(self, value: f64) -> BlueprintTask<()> {
        BlueprintTask {
            context: self,
            fold: Box::new(PublicNumberWriteWork {
                value,
                operation: NumberOperation::PublicWrite,
                completed: false,
            }),
            progress: None,
        }
    }
    pub fn finite_fold<S: 'static, O: BlueprintOutputs + 'static>(
        self,
        total: u64,
        state: S,
        step: impl FnMut(&OwnedTaskContext, &mut S, u64) -> NodeResult<()> + 'static,
        finish: impl FnOnce(S) -> O + 'static,
    ) -> BlueprintTask<O> {
        if total == 0 || total > self.0.borrow().limits.max_total_units {
            let _: NodeResult<()> = self.fail(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "finite Task total is outside current work budget",
            ));
        }
        BlueprintTask {
            context: self,
            fold: Box::new(Fold {
                pending: Some((state, finish)),
                step,
                completed: 0,
                total,
            }),
            progress: None,
        }
    }
}
trait Work<O> {
    fn completed(&self) -> u64;
    fn total(&self) -> u64;
    fn step(&mut self, context: &OwnedTaskContext) -> NodeResult<()>;
    fn finish(&mut self) -> NodeResult<O>;
}
struct Fold<S, F, G> {
    // The state and its FnOnce consumer always move together.
    pending: Option<(S, G)>,
    step: F,
    completed: u64,
    total: u64,
}
impl<S, F, G, O> Work<O> for Fold<S, F, G>
where
    F: FnMut(&OwnedTaskContext, &mut S, u64) -> NodeResult<()>,
    G: FnOnce(S) -> O,
{
    fn completed(&self) -> u64 {
        self.completed
    }
    fn total(&self) -> u64 {
        self.total
    }
    fn step(&mut self, c: &OwnedTaskContext) -> NodeResult<()> {
        let Some((state, _)) = self.pending.as_mut() else {
            return Err(NodeError::invalid_contract("cannot step a finished fold"));
        };
        (self.step)(c, state, self.completed)?;
        self.completed += 1;
        Ok(())
    }
    fn finish(&mut self) -> NodeResult<O> {
        let Some((state, finish)) = self.pending.take() else {
            return Err(NodeError::invalid_contract("fold already finished"));
        };
        Ok(finish(state))
    }
}
struct PublicNumberWriteWork {
    value: f64,
    operation: NumberOperation,
    completed: bool,
}
impl Work<()> for PublicNumberWriteWork {
    fn completed(&self) -> u64 {
        u64::from(self.completed)
    }
    fn total(&self) -> u64 {
        1
    }
    fn step(&mut self, c: &OwnedTaskContext) -> NodeResult<()> {
        c.check()?;
        let mut s = c.0.borrow_mut();
        if matches!(s.exchange, NumberExchange::WriteAcknowledged) {
            s.exchange = NumberExchange::Complete;
            self.completed = true;
            return Ok(());
        }
        if !matches!(s.exchange, NumberExchange::Required(op) if op == self.operation)
            || !self.value.is_finite()
        {
            drop(s);
            return c.fail(NodeError::invalid_contract(
                "public write requires one finite Number request and declared capability",
            ));
        }
        let admitted = s
            .budget
            .begin_host_call()
            .and_then(|_| s.budget.add_bytes(8));
        if let Err(e) = admitted {
            drop(s);
            return c.fail(e);
        }
        s.exchange = NumberExchange::WriteQueued(if self.value == 0.0 { 0.0 } else { self.value });
        Ok(())
    }
    fn finish(&mut self) -> NodeResult<()> {
        Ok(())
    }
}
struct PublicNumberReadWork {
    value: Option<f64>,
    operation: NumberOperation,
}
impl Work<f64> for PublicNumberReadWork {
    fn completed(&self) -> u64 {
        u64::from(self.value.is_some())
    }
    fn total(&self) -> u64 {
        1
    }
    fn step(&mut self, c: &OwnedTaskContext) -> NodeResult<()> {
        c.check()?;
        let mut s = c.0.borrow_mut();
        if let NumberExchange::ReadAcknowledged(value) = s.exchange {
            s.exchange = NumberExchange::Complete;
            self.value = Some(value);
            return Ok(());
        }
        if !matches!(s.exchange, NumberExchange::Required(op) if op == self.operation) {
            drop(s);
            return c.fail(NodeError::invalid_contract(
                "public read requires original once-only capability",
            ));
        }
        if let Err(e) = s
            .budget
            .begin_host_call()
            .and_then(|_| s.budget.add_bytes(8))
        {
            drop(s);
            return c.fail(e);
        }
        s.exchange = NumberExchange::ReadQueued;
        Ok(())
    }
    fn finish(&mut self) -> NodeResult<f64> {
        self.value
            .ok_or_else(|| NodeError::invalid_contract("missing Number read acknowledgement"))
    }
}
pub struct BlueprintTask<O: BlueprintOutputs> {
    context: OwnedTaskContext,
    fold: Box<dyn Work<O>>,
    progress: Option<String>,
}
mod sealed {
    pub trait Return {}
}
/// Resolved-type contract used by macro expansion, including Rust aliases.
pub trait BlueprintTaskReturn: sealed::Return {
    type Output: BlueprintOutputs;
    #[doc(hidden)]
    fn into_native(self, keys: &[&str]) -> NativeTask;
}
impl<O: BlueprintOutputs + 'static> sealed::Return for BlueprintTask<O> {}
impl<O: BlueprintOutputs + 'static> BlueprintTask<O> {
    /// Emits initial zero plus at most 32 milestones, after successful steps.
    pub fn with_progress(mut self, label: &str) -> Self {
        if self.progress.is_some() {
            let _: NodeResult<()> = self.context.fail(NodeError::invalid_contract(
                "Task progress may only be configured once",
            ));
            return self;
        }
        if self.context.progress(label, 0, self.fold.total()).is_ok() {
            self.progress = Some(label.to_owned());
        }
        self
    }
}
impl<O: BlueprintOutputs + 'static> BlueprintTaskReturn for BlueprintTask<O> {
    type Output = O;
    fn into_native(self, keys: &[&str]) -> NativeTask {
        let keys: Vec<String> = keys.iter().map(|k| (*k).to_owned()).collect();
        NativeTask {
            context: self.context,
            runner: Box::new(Runner {
                fold: self.fold,
                progress: self.progress,
                keys,
            }),
            spec: None,
            consumed: false,
        }
    }
}
trait Run {
    fn advance(
        &mut self,
        c: &OwnedTaskContext,
        units: usize,
    ) -> (usize, Option<NodeResult<OwnedOutputs>>);
}
struct Runner<O> {
    fold: Box<dyn Work<O>>,
    progress: Option<String>,
    keys: Vec<String>,
}
impl<O: BlueprintOutputs> Run for Runner<O> {
    fn advance(
        &mut self,
        c: &OwnedTaskContext,
        units: usize,
    ) -> (usize, Option<NodeResult<OwnedOutputs>>) {
        let milestones = c.0.borrow().diagnostics.progress_milestones;
        let mut work = 0;
        while work < units && self.fold.completed() < self.fold.total() {
            if let Err(e) = c.check() {
                return (work, Some(Err(e)));
            }
            if let Err(e) = c.reserve_work_unit() {
                return (work, Some(Err(e)));
            }
            let before = self.fold.completed();
            work += 1;
            if let Err(e) = self.fold.step(c) {
                return (work, Some(Err(e)));
            }
            if let Err(e) = c.check() {
                return (work, Some(Err(e)));
            }
            if c.0.borrow().exchange.waiting() {
                return (work, None);
            }
            let done = self.fold.completed();
            let total = self.fold.total();
            if let (Some(label), Some(milestones)) = (&self.progress, milestones)
                && (done == total
                    || done.saturating_mul(milestones) / total
                        > before.saturating_mul(milestones) / total)
                && let Err(e) = c.progress(label, done, total)
            {
                return (work, Some(Err(e)));
            }
        }
        if self.fold.completed() == self.fold.total() {
            let keys: Vec<&str> = self.keys.iter().map(String::as_str).collect();
            (
                work,
                Some(
                    self.fold
                        .finish()
                        .and_then(|value| OwnedOutputs::from_return(value, &keys)),
                ),
            )
        } else {
            (work, None)
        }
    }
}
/// Closed typed failures accepted from the trusted public-write bridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PublicNumberWriteFailure {
    PermissionDenied,
    BudgetExceeded,
    Cancelled,
    ContextUnavailable,
    InvalidInput,
    Protocol,
}
pub enum NativeTaskPoll {
    Pending {
        work_units: usize,
    },
    Ready {
        work_units: usize,
        result: NodeResult<OwnedOutputs>,
    },
    Consumed,
}
pub struct NativeTask {
    context: OwnedTaskContext,
    runner: Box<dyn Run>,
    spec: Option<CallableSpec>,
    consumed: bool,
}
impl NativeTask {
    pub fn poll(&mut self, max_work_units: usize) -> NativeTaskPoll {
        if self.consumed {
            return NativeTaskPoll::Consumed;
        }
        let Some(spec) = &self.spec else {
            self.consumed = true;
            return NativeTaskPoll::Ready {
                work_units: 0,
                result: self.context.fail(NodeError::context_unavailable(
                    "Task has not been accepted by its factory call",
                )),
            };
        };
        if let Err(e) = self.context.check() {
            self.consumed = true;
            return NativeTaskPoll::Ready {
                work_units: 0,
                result: Err(e),
            };
        }
        if self.context.0.borrow().exchange.waiting() {
            return NativeTaskPoll::Pending { work_units: 0 };
        }
        let max = max_work_units.min(self.context.0.borrow().limits.max_units_per_poll);
        let (work, result) = match self.context.check() {
            Err(e) => (0, Some(Err(e))),
            Ok(()) if max == 0 => return NativeTaskPoll::Pending { work_units: 0 },
            Ok(()) => self.runner.advance(&self.context, max),
        };
        let Some(mut result) = result else {
            return NativeTaskPoll::Pending { work_units: work };
        };
        // A caught local system failure and cancellation still win over Ok.
        if let Err(e) = self.context.check() {
            result = Err(e);
        }
        if !matches!(
            self.context.0.borrow().exchange,
            NumberExchange::NotRequired | NumberExchange::Complete
        ) {
            result = self.context.fail(NodeError::invalid_contract(
                "owned Host Task completed without its required request and acknowledgement",
            ));
        }
        let mut s = self.context.0.borrow_mut();
        result = result
            .map_err(|e| validate_error(spec, e, s.limits.invocation))
            .and_then(|mut outputs| {
                validate_outputs(spec, &mut outputs, &mut s.budget)?;
                Ok(outputs)
            });
        self.consumed = true;
        NativeTaskPoll::Ready {
            work_units: work,
            result,
        }
    }
    // Context clones share the exchange, but only the driver returned by the
    // factory receives an accepted spec and can dispatch or acknowledge it.
    fn can_dispatch(&self) -> bool {
        self.spec.is_some() && !self.consumed && self.context.check().is_ok()
    }
    fn acknowledgement_spec(&self) -> NodeResult<&CallableSpec> {
        self.context.check()?;
        match &self.spec {
            Some(spec) => Ok(spec),
            None => self.context.fail(NodeError::context_unavailable(
                "Task has not been accepted by its factory call",
            )),
        }
    }
    /// Drains a single bounded candidate after the actual factory and poll.
    pub fn take_public_number_write_request(&mut self) -> Option<f64> {
        if !self.can_dispatch() {
            return None;
        }
        let mut s = self.context.0.borrow_mut();
        match s.exchange {
            NumberExchange::WriteQueued(value) => {
                s.exchange = NumberExchange::WriteDispatched;
                Some(value)
            }
            _ => None,
        }
    }
    pub fn take_public_number_read_request(&mut self) -> bool {
        if !self.can_dispatch() {
            return false;
        }
        let mut s = self.context.0.borrow_mut();
        if matches!(s.exchange, NumberExchange::ReadQueued) {
            s.exchange = NumberExchange::ReadDispatched;
            true
        } else {
            false
        }
    }
    pub fn complete_public_number_read(&mut self, value: f64) -> NodeResult<()> {
        self.acknowledgement_spec()?;
        if self.consumed
            || !value.is_finite()
            || !matches!(
                self.context.0.borrow().exchange,
                NumberExchange::ReadDispatched
            )
        {
            return self.context.fail(NodeError::invalid_contract(
                "public read acknowledgement absent, invalid, duplicate or late",
            ));
        }
        self.context.0.borrow_mut().exchange =
            NumberExchange::ReadAcknowledged(if value == 0.0 { 0.0 } else { value });
        Ok(())
    }
    pub fn reject_public_number_read(
        &mut self,
        failure: PublicNumberWriteFailure,
    ) -> NodeResult<()> {
        self.acknowledgement_spec()?;
        if self.consumed
            || !matches!(
                self.context.0.borrow().exchange,
                NumberExchange::ReadDispatched
            )
        {
            return self.context.fail(NodeError::invalid_contract(
                "public read rejection is absent, duplicate or late",
            ));
        }
        let kind = match failure {
            PublicNumberWriteFailure::PermissionDenied => NodeErrorKind::PermissionDenied,
            PublicNumberWriteFailure::BudgetExceeded => NodeErrorKind::BudgetExceeded,
            PublicNumberWriteFailure::Cancelled => NodeErrorKind::Cancelled,
            PublicNumberWriteFailure::ContextUnavailable => NodeErrorKind::ContextUnavailable,
            PublicNumberWriteFailure::InvalidInput => NodeErrorKind::InvalidInput,
            PublicNumberWriteFailure::Protocol => NodeErrorKind::InvalidContract,
        };
        self.context.fail(NodeError::sdk(
            kind,
            "public read rejected by original parent endpoint",
        ))
    }
    /// Accept exactly one typed acknowledgement for a dispatched candidate.
    pub fn complete_public_number_write(&mut self, result: NodeResult<()>) -> NodeResult<()> {
        let spec = self.acknowledgement_spec()?;
        if self.consumed
            || !matches!(
                self.context.0.borrow().exchange,
                NumberExchange::WriteDispatched
            )
        {
            return self.context.fail(NodeError::invalid_contract(
                "public write acknowledgement is absent, duplicate or late",
            ));
        }
        if let Err(e) = result {
            let limits = self.context.0.borrow().limits.invocation;
            let error = validate_error(spec, e, limits);
            return self.context.fail(error);
        }
        self.context.0.borrow_mut().exchange = NumberExchange::WriteAcknowledged;
        Ok(())
    }
    /// Preserves system classification without converting a Runtime error to
    /// a business error or parsing its display text.
    pub fn reject_public_number_write(
        &mut self,
        failure: PublicNumberWriteFailure,
    ) -> NodeResult<()> {
        let (kind, message) = match failure {
            PublicNumberWriteFailure::PermissionDenied => (
                NodeErrorKind::PermissionDenied,
                "public write permission denied",
            ),
            PublicNumberWriteFailure::BudgetExceeded => (
                NodeErrorKind::BudgetExceeded,
                "public write budget exceeded",
            ),
            PublicNumberWriteFailure::Cancelled => {
                (NodeErrorKind::Cancelled, "public write cancelled")
            }
            PublicNumberWriteFailure::ContextUnavailable => (
                NodeErrorKind::ContextUnavailable,
                "public write endpoint unavailable",
            ),
            PublicNumberWriteFailure::InvalidInput => {
                (NodeErrorKind::InvalidInput, "public write input rejected")
            }
            PublicNumberWriteFailure::Protocol => (
                NodeErrorKind::InvalidContract,
                "public write protocol rejected",
            ),
        };
        self.complete_public_number_write(Err(NodeError::sdk(kind, message)))
    }
    /// Taking candidates does not refund host calls, bytes, or event sequence.
    pub fn drain_observations(&mut self) -> Vec<TaskObservation> {
        // Observations remain available after the accepted task completes.
        // A second driver constructed from a context clone does not own them.
        if self.spec.is_none() {
            return Vec::new();
        }
        std::mem::take(&mut self.context.0.borrow_mut().outbox)
    }
}

#[cfg(test)]
mod tests;
