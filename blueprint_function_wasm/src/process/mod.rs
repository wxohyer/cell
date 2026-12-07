//! Opt-in C1 Unix supervisor. No Runtime/Project authority and no production ABI switch.
pub mod resource_policy;
use crate::{
    ValidatedModule, controlled_animator as animator, controlled_host as host,
    controlled_number as number, process_protocol as wire,
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    path::PathBuf,
    process::{Child, ChildStderr, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
const TICK: Duration = Duration::from_millis(5);
const TOTAL: Duration = Duration::from_secs(12);
const PREPARE: Duration = Duration::from_secs(10);
const EXECUTE: Duration = Duration::from_secs(2);
const REAP: Duration = Duration::from_secs(2);
const MAX_HELPER: usize = 1024 * 1024 * 1024;
const MAX_JOBS: usize = 8;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    Policy,
    Start,
    Io,
    Protocol,
    Budget,
    Timeout,
    Cancelled,
    Crash,
    Trap,
    ReapOverdue,
    Permission,
    Unavailable,
    InvalidInput,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessError {
    pub kind: ErrorKind,
    pub message: &'static str,
    // Created locally by the parent SDK after frozen-contract revalidation.
    pub(crate) node_error: Option<cell_blueprint_function::NodeError>,
}
impl ProcessError {
    /// A parent-validated SDK failure; never decoded from a child Failed tag.
    pub fn node_error(&self) -> Option<&cell_blueprint_function::NodeError> {
        self.node_error.as_ref()
    }
}
fn error(kind: ErrorKind, message: &'static str) -> ProcessError {
    ProcessError {
        kind,
        message,
        node_error: None,
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Phase {
    Queued,
    Starting,
    Ready,
    Sending,
    Preparing,
    Executing,
    Receiving,
    Reaping,
    ReapOverdue,
    Deliverable,
}
/// Mint once at original admission, before any caller queue; moving never renews deadlines.
pub struct Admission {
    at: Instant,
}
impl Default for Admission {
    fn default() -> Self {
        Self::begin()
    }
}
impl Admission {
    pub fn begin() -> Self {
        Self { at: Instant::now() }
    }
    pub fn elapsed(&self) -> Duration {
        self.at.elapsed()
    }
}
/// Trusted composition injects an absolute controlled executable; never a guest path.
#[derive(Clone, Eq, PartialEq)]
pub struct HelperPlan {
    path: PathBuf,
    digest: [u8; 32],
    args: Vec<String>,
    directory: PathBuf,
}
impl HelperPlan {
    pub fn new(path: PathBuf, digest: [u8; 32], args: Vec<String>) -> Result<Self, ProcessError> {
        if !path.is_absolute()
            || path.as_os_str().as_encoded_bytes().len() > 4096
            || args.len() > 8
            || args.iter().any(|a| a.len() > 128)
        {
            return Err(error(
                ErrorKind::Policy,
                "helper launch plan exceeds policy",
            ));
        }
        let directory = path
            .parent()
            .ok_or(error(ErrorKind::Policy, "helper has no absolute parent"))?
            .to_path_buf();
        let plan = Self {
            path,
            digest,
            args,
            directory,
        };
        plan.verify()?;
        Ok(plan)
    }
    fn verify(&self) -> Result<(), ProcessError> {
        let mut file = File::open(&self.path)
            .map_err(|_| error(ErrorKind::Policy, "helper missing/unreadable"))?;
        let metadata = file
            .metadata()
            .map_err(|_| error(ErrorKind::Policy, "helper metadata unavailable"))?;
        if !metadata.is_file() || metadata.len() > MAX_HELPER as u64 {
            return Err(error(ErrorKind::Policy, "helper type/size invalid"));
        }
        let mut hash = Sha256::new();
        let mut chunk = [0; 32768];
        let mut read = 0usize;
        loop {
            let n = file
                .read(&mut chunk)
                .map_err(|_| error(ErrorKind::Policy, "helper hash read failed"))?;
            if n == 0 {
                break;
            }
            read = read
                .checked_add(n)
                .filter(|n| *n <= MAX_HELPER)
                .ok_or(error(ErrorKind::Policy, "helper grew beyond bound"))?;
            hash.update(&chunk[..n]);
        }
        if <[u8; 32]>::from(hash.finalize()) != self.digest {
            return Err(error(ErrorKind::Policy, "helper digest differs"));
        }
        Ok(())
    }
}
pub struct Request {
    nonce: [u8; 16],
    header: wire::JobHeader,
    module: Arc<ValidatedModule>,
    control: Vec<u8>,
    inputs: std::collections::BTreeMap<u32, Vec<u8>>,
    host: Option<host::Context>,
}
impl Request {
    pub fn new(
        nonce: [u8; 16],
        module: Arc<ValidatedModule>,
        entry: u32,
        package_digest: [u8; 32],
        source: [u8; 48],
        control: Vec<u8>,
    ) -> Result<Self, ProcessError> {
        if nonce == [0; 16]
            || control.capacity() > wire::MAX_CONTROL
            || !module
                .section()
                .entries
                .iter()
                .any(|e| e.entry_key == entry)
        {
            return Err(error(
                ErrorKind::Protocol,
                "request nonce/entry/control invalid",
            ));
        }
        let profile = match module.section().profile.as_str() {
            crate::section::PROFILE => wire::Profile::Scalar,
            crate::section::TYPED_PROFILE => wire::Profile::Typed,
            crate::section::BUFFER_PROFILE => wire::Profile::Buffer,
            crate::section::HOST_TASK_PROFILE => wire::Profile::HostTask,
            crate::section::PUBLIC_NUMBER_TASK_PROFILE => wire::Profile::PublicNumberTask,
            crate::section::ANIMATOR_TASK_PROFILE => wire::Profile::AnimatorTask,
            _ => return Err(error(ErrorKind::Protocol, "request profile not supported")),
        };
        let header = wire::JobHeader {
            profile,
            entry,
            module_bytes: module.bytes().len() as u32,
            control_bytes: control.len() as u32,
            module_digest: Sha256::digest(module.bytes().as_ref()).into(),
            package_digest,
            source,
            input_bytes: 0,
            input_slots: 0,
            output_bytes: 0,
            output_slots: 0,
        };
        wire::JobHeader::decode(&header.encode())
            .map_err(|_| error(ErrorKind::Budget, "request byte limit exceeded"))?;
        Ok(Self {
            nonce,
            header,
            module,
            control,
            inputs: Default::default(),
            host: None,
        })
    }
    pub fn with_payloads(
        self,
        inputs: Vec<Vec<u8>>,
        output_bytes: usize,
        output_slots: usize,
    ) -> Result<Self, ProcessError> {
        self.with_payload_slots(
            inputs
                .into_iter()
                .enumerate()
                .map(|(index, value)| ((index + 1) as u32, value))
                .collect(),
            output_bytes,
            output_slots,
        )
    }
    pub fn with_host(mut self, context: host::Context) -> Result<Self, ProcessError> {
        if self.header.profile != wire::Profile::HostTask {
            return Err(error(
                ErrorKind::Protocol,
                "Host context forbidden for host-free profile",
            ));
        }
        self.host = Some(context);
        Ok(self)
    }
    pub fn with_number_context(mut self, context: host::Context) -> Result<Self, ProcessError> {
        if self.header.profile != wire::Profile::PublicNumberTask {
            return Err(error(
                ErrorKind::Protocol,
                "Number context forbidden for another profile",
            ));
        }
        self.host = Some(context);
        Ok(self)
    }
    pub fn with_animator_context(mut self, context: host::Context) -> Result<Self, ProcessError> {
        if self.header.profile != wire::Profile::AnimatorTask {
            return Err(error(
                ErrorKind::Protocol,
                "Animator context forbidden for another profile",
            ));
        }
        self.host = Some(context);
        Ok(self)
    }
    pub fn with_payload_slots(
        mut self,
        inputs: std::collections::BTreeMap<u32, Vec<u8>>,
        output_bytes: usize,
        output_slots: usize,
    ) -> Result<Self, ProcessError> {
        let max = match self.header.profile {
            wire::Profile::Scalar
            | wire::Profile::HostTask
            | wire::Profile::PublicNumberTask
            | wire::Profile::AnimatorTask => 0,
            wire::Profile::Typed => 1024 * 1024,
            wire::Profile::Buffer => 16 * 1024 * 1024,
        };
        if inputs.len() > 256
            || inputs.iter().any(|(slot, value)| {
                *slot == 0 || *slot > 256 || value.capacity() > wire::MAX_MODULE
            })
            || output_slots > 256
            || output_bytes > max
        {
            return Err(error(ErrorKind::Budget, "profile payload budget exceeded"));
        }
        inputs
            .values()
            .try_fold(0usize, |bytes, value| bytes.checked_add(value.capacity()))
            .filter(|bytes| *bytes <= max)
            .ok_or(error(ErrorKind::Budget, "input payload capacity exceeded"))?;
        self.header.input_bytes = inputs.values().map(Vec::len).sum::<usize>() as u32;
        self.header.input_slots = inputs.len() as u32;
        self.header.output_bytes = output_bytes as u32;
        self.header.output_slots = output_slots as u32;
        wire::JobHeader::decode(&self.header.encode())
            .map_err(|_| error(ErrorKind::Protocol, "payload profile shape invalid"))?;
        if self.header.profile == wire::Profile::Typed
            && (inputs.len() != 1 || !inputs.contains_key(&1) || output_slots != 1)
        {
            return Err(error(
                ErrorKind::Protocol,
                "typed payload requires one slot1",
            ));
        }
        self.inputs = inputs;
        Ok(self)
    }
}
/// An exited untrusted candidate, not a validated success/Business result.
pub struct ProcessOutput {
    status: i32,
    control: Vec<u8>,
    payloads: wire::Payloads,
    stderr: Vec<u8>,
    pid: u32,
    _credit: Box<dyn Send>,
}
impl ProcessOutput {
    pub fn status(&self) -> i32 {
        self.status
    }
    pub fn control(&self) -> &[u8] {
        &self.control
    }
    pub fn payloads(&self) -> &std::collections::BTreeMap<u32, Vec<u8>> {
        self.payloads.values()
    }
    pub fn stderr(&self) -> &[u8] {
        &self.stderr
    }
    pub fn pid(&self) -> u32 {
        self.pid
    }
}
type CompletionWaker = Arc<dyn Fn() + Send + Sync + 'static>;
#[derive(Default)]
struct Receipt {
    result: Option<Result<ProcessOutput, ProcessError>>,
    wake: Option<CompletionWaker>,
    terminal: bool,
    notified: bool,
}
impl Receipt {
    fn notification(&mut self) -> Option<CompletionWaker> {
        if self.terminal && !self.notified && self.wake.is_some() {
            self.notified = true;
            self.wake.clone()
        } else {
            None
        }
    }
}
struct HostExchange {
    session: host::Session,
    pending: Option<host::Request>,
    delivered: bool,
    notified: bool,
    responded: bool,
    response: Option<[u8; host::REPLY_BYTES]>,
    deadline: Instant,
}
struct NumberExchange {
    session: number::Session,
    pending: Option<number::Request>,
    delivered: bool,
    notified: bool,
    responded: bool,
    response: Option<[u8; number::REPLY_BYTES]>,
    deadline: Instant,
    // Only a trusted parent reply can set this; guest terminal data cannot clear it.
    failure: Option<ProcessError>,
}
struct AnimatorExchange {
    session: animator::Session,
    pending: Option<animator::Request>,
    delivered: bool,
    notified: bool,
    responded: bool,
    response: Option<[u8; animator::REPLY_BYTES]>,
    deadline: Instant,
    // Only a trusted parent reply can set this; guest terminal data cannot clear it.
    failure: Option<ProcessError>,
}
struct Shared {
    cancel: AtomicBool,
    phase: AtomicU8,
    receipt: Mutex<Receipt>,
    host: Mutex<Option<HostExchange>>,
    number: Mutex<Option<NumberExchange>>,
    animator: Mutex<Option<AnimatorExchange>>,
    pid: AtomicUsize,
    quarantined: Arc<AtomicBool>,
}
impl Shared {
    fn number_notification(&self) -> Option<CompletionWaker> {
        let wake = self
            .receipt
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .wake
            .clone();
        let mut state = self.number.lock().unwrap_or_else(|e| e.into_inner());
        let exchange = state.as_mut()?;
        if exchange.pending.is_some() && !exchange.notified && wake.is_some() {
            exchange.notified = true;
            wake
        } else {
            None
        }
    }

    fn animator_notification(&self) -> Option<CompletionWaker> {
        let wake = self
            .receipt
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .wake
            .clone();
        let mut state = self.animator.lock().unwrap_or_else(|e| e.into_inner());
        let exchange = state.as_mut()?;
        if exchange.pending.is_some() && !exchange.notified && wake.is_some() {
            exchange.notified = true;
            wake
        } else {
            None
        }
    }

    fn host_notification(&self) -> Option<CompletionWaker> {
        let wake = self
            .receipt
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .wake
            .clone();
        let mut host = self.host.lock().unwrap_or_else(|e| e.into_inner());
        let exchange = host.as_mut()?;
        if exchange.pending.is_some() && !exchange.notified && wake.is_some() {
            exchange.notified = true;
            wake
        } else {
            None
        }
    }
    fn phase(&self, p: Phase) {
        self.phase.store(p as u8, Ordering::Release)
    }
}
pub struct ProcessTask {
    shared: Arc<Shared>,
}
impl ProcessTask {
    /// A pending bounded Host request wakes once; terminal publication wakes only
    /// after actual reap. Later registration cannot lose either notification.
    /// Callback runs outside locks and may only notify the caller's event loop.
    pub fn set_completion_waker(&self, wake: Option<CompletionWaker>) {
        let notification = {
            let mut receipt = self
                .shared
                .receipt
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            receipt.wake = wake;
            receipt.notification()
        };
        if let Some(wake) = notification {
            wake();
        }
        if let Some(wake) = self.shared.host_notification() {
            wake();
        }
        if let Some(wake) = self.shared.number_notification() {
            wake();
        }
        if let Some(wake) = self.shared.animator_notification() {
            wake();
        }
    }
    /// Safepoint polling only; no callback enters the caller's RunSession.
    pub fn try_host_request(&self) -> Option<host::Request> {
        if self.shared.cancel.load(Ordering::Acquire)
            || matches!(
                self.phase(),
                Phase::Reaping | Phase::ReapOverdue | Phase::Deliverable
            )
        {
            return None;
        }
        let mut state = self.shared.host.lock().unwrap_or_else(|e| e.into_inner());
        let exchange = state.as_mut()?;
        if exchange.delivered || Instant::now() >= exchange.deadline {
            return None;
        }
        let request = exchange.pending?;
        exchange.delivered = true;
        Some(request)
    }
    pub fn reply_host(
        &self,
        request: host::Request,
        response: host::Response,
    ) -> Result<(), ProcessError> {
        let mut state = self.shared.host.lock().unwrap_or_else(|e| e.into_inner());
        let exchange = state.as_mut().ok_or(error(
            ErrorKind::Protocol,
            "host-free call has no Host exchange",
        ))?;
        if self.shared.cancel.load(Ordering::Acquire)
            || matches!(
                self.phase(),
                Phase::Reaping | Phase::ReapOverdue | Phase::Deliverable
            )
            || Instant::now() >= exchange.deadline
        {
            return Err(error(ErrorKind::Cancelled, "cancelled or late Host reply"));
        }
        if exchange.pending != Some(request) || !exchange.delivered || exchange.responded {
            return Err(error(
                ErrorKind::Protocol,
                "foreign or duplicate Host reply",
            ));
        }
        let bytes = response.encode();
        host::Response::decode(&request, &bytes).map_err(|_| {
            error(
                ErrorKind::Protocol,
                "Host reply does not match outstanding request",
            )
        })?;
        exchange.response = Some(bytes);
        exchange.responded = true;
        Ok(())
    }
    pub fn try_number_request(&self) -> Option<number::Request> {
        if self.shared.cancel.load(Ordering::Acquire)
            || matches!(
                self.phase(),
                Phase::Reaping | Phase::ReapOverdue | Phase::Deliverable
            )
        {
            return None;
        }
        let mut state = self.shared.number.lock().unwrap_or_else(|e| e.into_inner());
        let exchange = state.as_mut()?;
        if exchange.delivered || Instant::now() >= exchange.deadline {
            return None;
        }
        let request = exchange.pending?;
        exchange.delivered = true;
        Some(request)
    }
    pub fn reply_number(
        &self,
        request: number::Request,
        response: number::Response,
    ) -> Result<(), ProcessError> {
        let mut state = self.shared.number.lock().unwrap_or_else(|e| e.into_inner());
        let exchange = state
            .as_mut()
            .ok_or(error(ErrorKind::Protocol, "call has no Number exchange"))?;
        if self.shared.cancel.load(Ordering::Acquire)
            || matches!(
                self.phase(),
                Phase::Reaping | Phase::ReapOverdue | Phase::Deliverable
            )
            || Instant::now() >= exchange.deadline
        {
            return Err(error(
                ErrorKind::Cancelled,
                "cancelled or late Number reply",
            ));
        }
        if exchange.pending != Some(request) || !exchange.delivered || exchange.responded {
            return Err(error(
                ErrorKind::Protocol,
                "foreign or duplicate Number reply",
            ));
        }
        let bytes = response.encode();
        let checked = number::Response::decode(&request, &bytes).map_err(|_| {
            error(
                ErrorKind::Protocol,
                "Number reply differs from outstanding request",
            )
        })?;
        let reply = checked
            .reply()
            .map_err(|_| error(ErrorKind::Protocol, "invalid typed Number reply"))?;
        exchange.failure = number_failure(reply.status);
        exchange.response = Some(bytes);
        exchange.responded = true;
        Ok(())
    }
    pub fn try_animator_request(&self) -> Option<animator::Request> {
        if self.shared.cancel.load(Ordering::Acquire)
            || matches!(
                self.phase(),
                Phase::Reaping | Phase::ReapOverdue | Phase::Deliverable
            )
        {
            return None;
        }
        let mut state = self
            .shared
            .animator
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let exchange = state.as_mut()?;
        if exchange.delivered || Instant::now() >= exchange.deadline {
            return None;
        }
        let request = exchange.pending?;
        exchange.delivered = true;
        Some(request)
    }
    pub fn reply_animator(
        &self,
        request: animator::Request,
        response: animator::Response,
    ) -> Result<(), ProcessError> {
        let mut state = self
            .shared
            .animator
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let exchange = state
            .as_mut()
            .ok_or(error(ErrorKind::Protocol, "call has no Animator exchange"))?;
        if self.shared.cancel.load(Ordering::Acquire)
            || matches!(
                self.phase(),
                Phase::Reaping | Phase::ReapOverdue | Phase::Deliverable
            )
            || Instant::now() >= exchange.deadline
        {
            return Err(error(
                ErrorKind::Cancelled,
                "cancelled or late Animator reply",
            ));
        }
        if exchange.pending != Some(request) || !exchange.delivered || exchange.responded {
            return Err(error(
                ErrorKind::Protocol,
                "foreign or duplicate Animator reply",
            ));
        }
        let bytes = response.encode();
        let checked = animator::Response::decode(&request, &bytes).map_err(|_| {
            error(
                ErrorKind::Protocol,
                "Animator reply differs from outstanding request",
            )
        })?;
        let reply = checked
            .reply()
            .map_err(|_| error(ErrorKind::Protocol, "invalid typed Animator reply"))?;
        exchange.failure = animator_failure(reply.status);
        exchange.response = Some(bytes);
        exchange.responded = true;
        Ok(())
    }
    pub fn cancel(&self) {
        self.shared.cancel.store(true, Ordering::Release)
    }
    pub fn phase(&self) -> Phase {
        match self.shared.phase.load(Ordering::Acquire) {
            0 => Phase::Queued,
            1 => Phase::Starting,
            2 => Phase::Ready,
            3 => Phase::Sending,
            4 => Phase::Preparing,
            5 => Phase::Executing,
            6 => Phase::Receiving,
            7 => Phase::Reaping,
            8 => Phase::ReapOverdue,
            _ => Phase::Deliverable,
        }
    }
    pub fn pid(&self) -> Option<u32> {
        let p = self.shared.pid.load(Ordering::Acquire);
        (p != 0).then_some(p as u32)
    }
    /// Terminal is published only after actual wait/reap, and can be taken once.
    pub fn try_recv(&self) -> Option<Result<ProcessOutput, ProcessError>> {
        self.shared
            .receipt
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .result
            .take()
    }
}
impl Drop for ProcessTask {
    fn drop(&mut self) {
        self.cancel()
    }
}
#[derive(Clone)]
pub struct Supervisor {
    plan: Arc<HelperPlan>,
    jobs: Arc<AtomicUsize>,
    quarantined: Arc<AtomicBool>,
    owned_credits: Arc<AtomicUsize>,
}
/// Read-only lifecycle observation of this original supervisor, not a budget or grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SupervisorDrainState {
    pub active_jobs: usize,
    /// Original execution/output guards still owned, including retained output.
    pub owned_credits: usize,
    /// Sticky execution prohibition; may remain true after every child/credit retires.
    pub quarantined: bool,
}
impl SupervisorDrainState {
    pub fn is_settled(self) -> bool {
        self.active_jobs == 0 && self.owned_credits == 0
    }
}
struct ObservedCredit {
    original: Option<Box<dyn Send>>,
    owned: Arc<AtomicUsize>,
}
impl ObservedCredit {
    fn wrap(original: Box<dyn Send>, owned: &Arc<AtomicUsize>) -> Box<dyn Send> {
        owned.fetch_add(1, Ordering::AcqRel);
        Box::new(Self {
            original: Some(original),
            owned: owned.clone(),
        })
    }
}
impl Drop for ObservedCredit {
    fn drop(&mut self) {
        // Observation can retire only AFTER the original opaque guard returned
        // its actual credits. Cancellation itself never decrements this counter.
        drop(self.original.take());
        self.owned.fetch_sub(1, Ordering::AcqRel);
    }
}
struct Slot(Arc<AtomicUsize>);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}
impl Supervisor {
    pub fn new(plan: HelperPlan) -> Self {
        Self {
            plan: Arc::new(plan),
            jobs: Arc::new(AtomicUsize::new(0)),
            quarantined: Arc::new(AtomicBool::new(false)),
            owned_credits: Arc::new(AtomicUsize::new(0)),
        }
    }
    pub fn active_jobs(&self) -> usize {
        self.jobs.load(Ordering::Acquire)
    }
    pub fn drain_state(&self) -> SupervisorDrainState {
        SupervisorDrainState {
            active_jobs: self.active_jobs(),
            owned_credits: self.owned_credits.load(Ordering::Acquire),
            quarantined: self.quarantined.load(Ordering::Acquire),
        }
    }
    pub fn launch(
        &self,
        admission: Admission,
        request: Request,
        execution_credit: Box<dyn Send>,
        output_credit: Box<dyn Send>,
    ) -> Result<ProcessTask, ProcessError> {
        if matches!(
            request.header.profile,
            wire::Profile::HostTask | wire::Profile::PublicNumberTask | wire::Profile::AnimatorTask
        ) != request.host.is_some()
        {
            return Err(error(
                ErrorKind::Protocol,
                "explicit Host profile/context mismatch",
            ));
        }
        if request.header.profile == wire::Profile::Typed
            && (request.inputs.len() != 1
                || !request.inputs.contains_key(&1)
                || request.header.output_slots != 1
                || !request.control.is_empty())
        {
            return Err(error(
                ErrorKind::Protocol,
                "typed request requires empty control and slot1",
            ));
        }
        if self.quarantined.load(Ordering::Acquire) {
            return Err(error(
                ErrorKind::ReapOverdue,
                "supervisor has unresolved child reap",
            ));
        }
        if admission.elapsed() >= PREPARE {
            return Err(error(
                ErrorKind::Timeout,
                "preparation deadline expired in caller queue",
            ));
        }
        self.jobs
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < MAX_JOBS).then_some(n + 1)
            })
            .map_err(|_| error(ErrorKind::Budget, "process job slots full"))?;
        let slot = Slot(self.jobs.clone());
        let execution_credit = ObservedCredit::wrap(execution_credit, &self.owned_credits);
        let output_credit = ObservedCredit::wrap(output_credit, &self.owned_credits);
        let shared = Arc::new(Shared {
            cancel: AtomicBool::new(false),
            phase: AtomicU8::new(Phase::Queued as u8),
            receipt: Mutex::new(Receipt::default()),
            host: Mutex::new(
                request
                    .host
                    .filter(|_| request.header.profile == wire::Profile::HostTask)
                    .map(|context| HostExchange {
                        session: host::Session::new(context),
                        pending: None,
                        delivered: false,
                        notified: false,
                        responded: false,
                        response: None,
                        deadline: admission.at + TOTAL,
                    }),
            ),
            number: Mutex::new(
                if request.header.profile == wire::Profile::PublicNumberTask {
                    let binding = request
                        .module
                        .section()
                        .entries
                        .iter()
                        .find(|e| e.entry_key == request.header.entry)
                        .ok_or(error(ErrorKind::Protocol, "Number entry missing"))?;
                    let spec = request
                        .module
                        .section()
                        .library
                        .functions
                        .iter()
                        .find(|f| f.id == binding.function_id)
                        .ok_or(error(ErrorKind::Protocol, "Number callable missing"))?
                        .clone();
                    Some(NumberExchange {
                        session: number::Session::new(request.host.unwrap(), spec),
                        pending: None,
                        delivered: false,
                        notified: false,
                        responded: false,
                        response: None,
                        deadline: admission.at + TOTAL,
                        failure: None,
                    })
                } else {
                    None
                },
            ),
            animator: Mutex::new(if request.header.profile == wire::Profile::AnimatorTask {
                let binding = request
                    .module
                    .section()
                    .entries
                    .iter()
                    .find(|e| e.entry_key == request.header.entry)
                    .ok_or(error(ErrorKind::Protocol, "Animator entry missing"))?;
                let spec = request
                    .module
                    .section()
                    .library
                    .functions
                    .iter()
                    .find(|f| f.id == binding.function_id)
                    .ok_or(error(ErrorKind::Protocol, "Animator callable missing"))?
                    .clone();
                Some(AnimatorExchange {
                    session: animator::Session::new(request.host.unwrap(), spec),
                    pending: None,
                    delivered: false,
                    notified: false,
                    responded: false,
                    response: None,
                    deadline: admission.at + TOTAL,
                    failure: None,
                })
            } else {
                None
            }),
            pid: AtomicUsize::new(0),
            quarantined: self.quarantined.clone(),
        });
        let plan = self.plan.clone();
        let inner = shared.clone();
        thread::Builder::new()
            .name("cell-process-supervisor".into())
            .spawn(move || {
                let result = supervise(
                    &plan,
                    &admission,
                    ExecutionInput {
                        request,
                        _credit: execution_credit,
                    },
                    &inner,
                    output_credit,
                );
                // Actual exit precedes both execution-credit and slot refund.
                drop(slot);
                let notification = {
                    let mut receipt = inner.receipt.lock().unwrap_or_else(|e| e.into_inner());
                    receipt.result = Some(result);
                    receipt.terminal = true;
                    inner.phase(Phase::Deliverable);
                    receipt.notification()
                };
                if let Some(wake) = notification {
                    wake();
                }
            })
            .map_err(|_| error(ErrorKind::Start, "supervisor thread creation failed"))?;
        Ok(ProcessTask { shared })
    }
}
struct OwnedChild {
    child: Child,
    input: UnixStream,
    stdout: ChildStdout,
    stderr: ChildStderr,
    reaped: bool,
}
impl OwnedChild {
    fn kill_group(&mut self) {
        if !self.reaped {
            let pid = self.child.id();
            if pid <= i32::MAX as u32 {
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            let _ = self.child.kill();
        }
    }
    fn exited(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.reaped = true;
        }
        Ok(status)
    }
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if !self.reaped {
            self.kill_group();
            let mut non_eintr_retries = 0u32;
            loop {
                match self.child.wait() {
                    Ok(_) => {
                        self.reaped = true;
                        break;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) if e.raw_os_error() == Some(libc::ECHILD) => {
                        self.reaped = true;
                        break;
                    }
                    Err(_) => {
                        non_eintr_retries += 1;
                        if non_eintr_retries >= 200 {
                            break;
                        }
                        thread::sleep(TICK);
                    }
                }
            }
        }
    }
}
fn nonblocking(fd: i32) -> io::Result<()> {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}
fn launch_child(plan: &HelperPlan) -> Result<OwnedChild, ProcessError> {
    plan.verify()?;
    let (input, child_input) =
        UnixStream::pair().map_err(|_| error(ErrorKind::Start, "private input channel failed"))?;
    input
        .set_nonblocking(true)
        .map_err(|_| error(ErrorKind::Start, "input nonblocking setup failed"))?;
    let mut command = Command::new(&plan.path);
    command
        .args(&plan.args)
        .env_clear()
        .current_dir(&plan.directory)
        .stdin(Stdio::from(OwnedFd::from(child_input)))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = command
        .spawn()
        .map_err(|_| error(ErrorKind::Start, "helper spawn failed"))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let owned = OwnedChild {
        child,
        input,
        stdout,
        stderr,
        reaped: false,
    };
    if nonblocking(owned.stdout.as_raw_fd()).is_err()
        || nonblocking(owned.stderr.as_raw_fd()).is_err()
    {
        return Err(error(ErrorKind::Start, "output nonblocking setup failed"));
    }
    Ok(owned)
}
struct Sender {
    part: usize,
    offset: usize,
    slot: usize,
    data_offset: usize,
    chunk: Vec<u8>,
    chunk_part: usize,
}
impl Sender {
    fn done(&self, request: &Request) -> bool {
        self.part >= if request.host.is_some() { 9 } else { 7 }
    }
    fn step(&mut self, input: &mut UnixStream, request: &Request, ready: bool) -> io::Result<bool> {
        if self.part == 2 && !ready {
            return Ok(false);
        }
        if self.part == 6 && self.slot < request.inputs.len() {
            let (slot, value) = request
                .inputs
                .iter()
                .nth(self.slot)
                .expect("bounded input slot");
            if self.chunk.is_empty() {
                let count = (value.len() - self.data_offset).min(wire::MAX_CONTROL - 12);
                self.chunk = wire::chunk_body(
                    *slot,
                    self.data_offset as u32,
                    value.len() as u32,
                    &value[self.data_offset..self.data_offset + count],
                )?;
            }
            let header = wire::header(wire::Kind::InputChunk, request.nonce, self.chunk.len())?;
            let bytes = if self.chunk_part == 0 {
                &header[..]
            } else {
                &self.chunk[..]
            };
            if self.offset < bytes.len() {
                match input.write(&bytes[self.offset..]) {
                    Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                    Ok(n) => self.offset += n,
                    Err(e) => return Err(e),
                }
            }
            if self.offset == bytes.len() {
                self.offset = 0;
                if self.chunk_part == 0 {
                    self.chunk_part = 1
                } else {
                    self.data_offset += self.chunk.len() - 12;
                    self.chunk.clear();
                    self.chunk_part = 0;
                    if self.data_offset == value.len() {
                        self.slot += 1;
                        self.data_offset = 0;
                    }
                }
            }
            return Ok(false);
        }
        let job = request.header.encode();
        let (kind, length) = match self.part {
            0 => (wire::Kind::Job, job.len()),
            2 => (wire::Kind::Module, request.module.bytes().len()),
            4 => (wire::Kind::Control, request.control.len()),
            6 if request.host.is_some() => (wire::Kind::HostContext, host::TOKEN_BYTES),
            6 | 8 => (wire::Kind::InputsEnd, 0),
            _ => (wire::Kind::InputsEnd, 0),
        };
        let header = wire::header(kind, request.nonce, length)?;
        let bytes: &[u8] = match self.part {
            0 | 2 | 4 | 6 | 8 => &header,
            1 => &job,
            3 => request.module.bytes().as_ref(),
            5 => &request.control,
            7 if request.host.is_some() => request.host.as_ref().unwrap().token(),
            _ => return Ok(true),
        };
        if self.offset < bytes.len() {
            match input.write(&bytes[self.offset..]) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => self.offset += n,
                Err(e) => return Err(e),
            }
        }
        if self.offset == bytes.len() {
            self.part += 1;
            self.offset = 0;
        }
        if self.done(request) {
            if request.host.is_none() {
                input.shutdown(std::net::Shutdown::Write)?;
            }
            Ok(true)
        } else {
            Ok(false)
        }
    }
}
fn number_failure(status: u32) -> Option<ProcessError> {
    let (kind, message) = match status {
        0 => return None,
        1 => (ErrorKind::Permission, "parent Number permission refusal"),
        2 => (ErrorKind::Budget, "parent Number budget refusal"),
        3 => (ErrorKind::Cancelled, "parent Number cancellation"),
        4 => (ErrorKind::Unavailable, "parent Number endpoint unavailable"),
        5 => (ErrorKind::InvalidInput, "parent Number input refusal"),
        _ => (ErrorKind::Protocol, "parent Number protocol refusal"),
    };
    Some(error(kind, message))
}
fn animator_failure(status: u32) -> Option<ProcessError> {
    let (kind, message) = match status {
        0 => return None,
        1 => (ErrorKind::Permission, "parent Animator permission refusal"),
        2 => (ErrorKind::Budget, "parent Animator budget refusal"),
        3 => (ErrorKind::Cancelled, "parent Animator cancellation"),
        4 => (
            ErrorKind::Unavailable,
            "parent Animator endpoint unavailable",
        ),
        5 => (ErrorKind::InvalidInput, "parent Animator input refusal"),
        _ => (ErrorKind::Protocol, "parent Animator protocol refusal"),
    };
    Some(error(kind, message))
}
fn child_failure(body: &[u8]) -> ProcessError {
    if body.len() < 2 {
        return error(ErrorKind::Protocol, "truncated child failure");
    };
    let kind = match u16::from_le_bytes([body[0], body[1]]) {
        1 => ErrorKind::Protocol,
        2 => ErrorKind::Budget,
        3 => ErrorKind::Trap,
        4 => ErrorKind::Timeout,
        _ => return error(ErrorKind::Protocol, "unknown child system failure"),
    };
    error(kind, "child reported bounded system failure")
}
struct ExecutionInput {
    request: Request,
    _credit: Box<dyn Send>,
}
fn supervise(
    plan: &Arc<HelperPlan>,
    admission: &Admission,
    execution: ExecutionInput,
    shared: &Arc<Shared>,
    output_credit: Box<dyn Send>,
) -> Result<ProcessOutput, ProcessError> {
    if shared.cancel.load(Ordering::Acquire) {
        return Err(error(
            ErrorKind::Cancelled,
            "cancelled before process launch",
        ));
    }
    if admission.elapsed() >= PREPARE {
        return Err(error(
            ErrorKind::Timeout,
            "prepare deadline expired before process launch",
        ));
    }
    let request = &execution.request;
    let mut stderr = Vec::new();
    stderr
        .try_reserve_exact(wire::MAX_STDERR)
        .map_err(|_| error(ErrorKind::Budget, "stderr reservation refused"))?;
    let (tx, rx) = mpsc::sync_channel(1);
    let launch_plan = plan.clone();
    shared.phase(Phase::Starting);
    // OS spawn/exec itself can block. The wall supervisor remains independent;
    // a delayed launcher must hand its child back for kill/reap, never refund it.
    thread::Builder::new()
        .name("cell-process-launch".into())
        .spawn(move || {
            let _ = tx.send(launch_child(&launch_plan));
        })
        .map_err(|_| error(ErrorKind::Start, "launcher thread creation failed"))?;
    let mut failure = None;
    let mut reaping_at = None;
    let mut owned = loop {
        let now = Instant::now();
        if failure.is_none()
            && (shared.cancel.load(Ordering::Acquire)
                || now.duration_since(admission.at) >= PREPARE)
        {
            failure = Some(if shared.cancel.load(Ordering::Acquire) {
                error(ErrorKind::Cancelled, "cancelled before helper ready")
            } else {
                error(ErrorKind::Timeout, "prepare deadline expired")
            });
            reaping_at = Some(now);
            shared.phase(Phase::Reaping);
        }
        if reaping_at.is_some_and(|at| now.duration_since(at) >= REAP) {
            shared.quarantined.store(true, Ordering::Release);
            shared.phase(Phase::ReapOverdue);
        }
        match rx.try_recv() {
            Ok(Ok(child)) => break child,
            Ok(Err(err)) => return Err(failure.unwrap_or(err)),
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err(error(ErrorKind::Start, "launcher failed without child"));
            }
            Err(mpsc::TryRecvError::Empty) => thread::sleep(TICK),
        }
    };
    shared
        .pid
        .store(owned.child.id() as usize, Ordering::Release);
    let mut decoder = wire::Decoder::new(request.nonce);
    let mut sender = Sender {
        part: 0,
        offset: 0,
        slot: 0,
        data_offset: 0,
        chunk: Vec::new(),
        chunk_part: 0,
    };
    let mut payloads = wire::Payloads::default();
    let mut terminal = false;
    let mut ready = false;
    let mut prepared_at = None;
    let mut candidate = None;
    let mut status = 0;
    let mut stdout_eof = false;
    let mut stderr_eof = false;
    let mut exit = None;
    let mut killed = false;
    let mut host_reply: Option<([u8; wire::HEADER_BYTES + host::REPLY_BYTES], usize)> = None;
    let mut number_reply: Option<([u8; wire::HEADER_BYTES + number::REPLY_BYTES], usize)> = None;
    let mut animator_reply: Option<([u8; wire::HEADER_BYTES + animator::REPLY_BYTES], usize)> =
        None;
    loop {
        let now = Instant::now();
        let elapsed = now.duration_since(admission.at);
        let expired = elapsed >= TOTAL
            || prepared_at.map_or(elapsed >= PREPARE, |at| now.duration_since(at) >= EXECUTE);
        if failure.is_none() && (shared.cancel.load(Ordering::Acquire) || expired) {
            failure = Some(if shared.cancel.load(Ordering::Acquire) {
                error(ErrorKind::Cancelled, "process job cancelled")
            } else {
                error(ErrorKind::Timeout, "process job wall deadline expired")
            });
        }
        if failure.is_some() && !killed {
            shared.phase(Phase::Reaping);
            reaping_at = Some(now);
            owned.kill_group();
            killed = true;
        }
        if reaping_at.is_some_and(|at| now.duration_since(at) >= REAP) && exit.is_none() {
            shared.quarantined.store(true, Ordering::Release);
            shared.phase(Phase::ReapOverdue);
        }
        if failure.is_none() && !sender.done(request) {
            // Bound work per tick without imposing one 5 ms sleep per chunk header/body.
            for _ in 0..32 {
                match sender.step(&mut owned.input, request, ready) {
                    Ok(true) => {
                        shared.phase(Phase::Preparing);
                        break;
                    }
                    Ok(false) => {
                        if sender.part == 2 && !ready {
                            break;
                        }
                    }
                    Err(e)
                        if e.kind() == io::ErrorKind::WouldBlock
                            || e.kind() == io::ErrorKind::Interrupted =>
                    {
                        break;
                    }
                    Err(_) => {
                        failure.get_or_insert(error(ErrorKind::Io, "input transport failed"));
                        break;
                    }
                }
            }
        }
        if failure.is_none() && prepared_at.is_some() && request.host.is_some() {
            if host_reply.is_none() {
                if let Some(body) = shared
                    .host
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_mut()
                    .and_then(|state| state.response.take())
                {
                    let mut bytes = [0; wire::HEADER_BYTES + host::REPLY_BYTES];
                    bytes[..wire::HEADER_BYTES].copy_from_slice(
                        &wire::header(wire::Kind::HostReply, request.nonce, host::REPLY_BYTES)
                            .map_err(|_| error(ErrorKind::Protocol, "Host reply frame invalid"))?,
                    );
                    bytes[wire::HEADER_BYTES..].copy_from_slice(&body);
                    host_reply = Some((bytes, 0));
                }
            }
            if let Some((bytes, offset)) = host_reply.as_mut() {
                match owned.input.write(&bytes[*offset..]) {
                    Ok(0) => {
                        failure = Some(error(ErrorKind::Io, "Host reply pipe closed"));
                    }
                    Ok(n) => {
                        *offset += n;
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(_) => {
                        failure = Some(error(ErrorKind::Io, "Host reply transport failed"));
                    }
                }
                if *offset == bytes.len() {
                    host_reply = None;
                    if let Some(exchange) = shared
                        .host
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_mut()
                    {
                        exchange.pending = None;
                        exchange.delivered = false;
                        exchange.responded = false;
                        exchange.notified = false;
                    }
                }
            }
        }
        if failure.is_none()
            && prepared_at.is_some()
            && request.header.profile == wire::Profile::PublicNumberTask
        {
            if number_reply.is_none() {
                if let Some(body) = shared
                    .number
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_mut()
                    .and_then(|state| state.response.take())
                {
                    let mut bytes = [0; wire::HEADER_BYTES + number::REPLY_BYTES];
                    bytes[..wire::HEADER_BYTES].copy_from_slice(
                        &wire::header(wire::Kind::NumberReply, request.nonce, number::REPLY_BYTES)
                            .map_err(|_| {
                                error(ErrorKind::Protocol, "invalid Number reply frame")
                            })?,
                    );
                    bytes[wire::HEADER_BYTES..].copy_from_slice(&body);
                    number_reply = Some((bytes, 0));
                }
            }
            if let Some((bytes, offset)) = number_reply.as_mut() {
                match owned.input.write(&bytes[*offset..]) {
                    Ok(0) => {
                        failure = Some(error(ErrorKind::Io, "Number reply pipe closed"));
                    }
                    Ok(n) => {
                        *offset += n;
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(_) => {
                        failure = Some(error(ErrorKind::Io, "Number reply transport failed"));
                    }
                }
                if *offset == bytes.len() {
                    number_reply = None;
                    if let Some(exchange) = shared
                        .number
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_mut()
                    {
                        exchange.pending = None;
                        exchange.delivered = false;
                        exchange.responded = false;
                        exchange.notified = false;
                    }
                }
            }
        }
        if failure.is_none()
            && prepared_at.is_some()
            && request.header.profile == wire::Profile::AnimatorTask
        {
            if animator_reply.is_none() {
                if let Some(body) = shared
                    .animator
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_mut()
                    .and_then(|state| state.response.take())
                {
                    let mut bytes = [0; wire::HEADER_BYTES + animator::REPLY_BYTES];
                    bytes[..wire::HEADER_BYTES].copy_from_slice(
                        &wire::header(
                            wire::Kind::AnimatorReply,
                            request.nonce,
                            animator::REPLY_BYTES,
                        )
                        .map_err(|_| error(ErrorKind::Protocol, "invalid Animator reply frame"))?,
                    );
                    bytes[wire::HEADER_BYTES..].copy_from_slice(&body);
                    animator_reply = Some((bytes, 0));
                }
            }
            if let Some((bytes, offset)) = animator_reply.as_mut() {
                match owned.input.write(&bytes[*offset..]) {
                    Ok(0) => {
                        failure = Some(error(ErrorKind::Io, "Animator reply pipe closed"));
                    }
                    Ok(n) => {
                        *offset += n;
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(_) => {
                        failure = Some(error(ErrorKind::Io, "Animator reply transport failed"));
                    }
                }
                if *offset == bytes.len() {
                    animator_reply = None;
                    if let Some(exchange) = shared
                        .animator
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_mut()
                    {
                        exchange.pending = None;
                        exchange.delivered = false;
                        exchange.responded = false;
                        exchange.notified = false;
                    }
                }
            }
        }
        if !stdout_eof {
            for _ in 0..4 {
                let allowed: &[wire::Kind] = if terminal {
                    &[]
                } else if !ready {
                    &[wire::Kind::Ready]
                } else if prepared_at.is_none() {
                    &[wire::Kind::Prepared, wire::Kind::Failed]
                } else if request.header.profile == wire::Profile::AnimatorTask {
                    &[
                        wire::Kind::AnimatorRequest,
                        wire::Kind::Candidate,
                        wire::Kind::CandidateStatus1,
                        wire::Kind::Failed,
                    ]
                } else if request.header.profile == wire::Profile::PublicNumberTask {
                    &[
                        wire::Kind::NumberRequest,
                        wire::Kind::Candidate,
                        wire::Kind::CandidateStatus1,
                        wire::Kind::Failed,
                    ]
                } else if request.host.is_some() {
                    &[
                        wire::Kind::HostRequest,
                        wire::Kind::Candidate,
                        wire::Kind::CandidateStatus1,
                        wire::Kind::Failed,
                    ]
                } else {
                    &[
                        wire::Kind::OutputChunk,
                        wire::Kind::Candidate,
                        wire::Kind::CandidateStatus1,
                        wire::Kind::Failed,
                    ]
                };
                match decoder.read_allowed(&mut owned.stdout, allowed) {
                    Ok(Some(frame)) => {
                        if terminal {
                            failure =
                                Some(error(ErrorKind::Protocol, "extra terminal/stdout frame"));
                            continue;
                        }
                        match frame.kind {
                            wire::Kind::Ready
                                if !ready
                                    && sender.part == 2
                                    && frame.body == request.header.encode() =>
                            {
                                ready = true;
                                shared.phase(Phase::Sending);
                            }
                            wire::Kind::Prepared
                                if ready && sender.done(request) && prepared_at.is_none() =>
                            {
                                prepared_at = Some(Instant::now());
                                shared.phase(Phase::Executing);
                                if let Some(number) = shared
                                    .number
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .as_mut()
                                {
                                    number.deadline =
                                        (admission.at + TOTAL).min(prepared_at.unwrap() + EXECUTE);
                                }
                                if let Some(animator) = shared
                                    .animator
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .as_mut()
                                {
                                    animator.deadline =
                                        (admission.at + TOTAL).min(prepared_at.unwrap() + EXECUTE);
                                }
                                if let Some(host) = shared
                                    .host
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .as_mut()
                                {
                                    host.deadline =
                                        (admission.at + TOTAL).min(Instant::now() + EXECUTE);
                                }
                            }
                            wire::Kind::HostRequest
                                if prepared_at.is_some()
                                    && request.header.profile == wire::Profile::HostTask =>
                            {
                                let accepted = {
                                    let mut state =
                                        shared.host.lock().unwrap_or_else(|e| e.into_inner());
                                    let exchange = state.as_mut().unwrap();
                                    if exchange.pending.is_some() {
                                        false
                                    } else if let Ok(request) =
                                        exchange.session.request(&frame.body)
                                    {
                                        exchange.pending = Some(request);
                                        true
                                    } else {
                                        false
                                    }
                                };
                                if !accepted {
                                    failure.get_or_insert(error(
                                        ErrorKind::Protocol,
                                        "Host request token/order/budget differs",
                                    ));
                                } else if let Some(wake) = shared.host_notification() {
                                    wake();
                                }
                            }
                            wire::Kind::NumberRequest
                                if prepared_at.is_some()
                                    && request.header.profile
                                        == wire::Profile::PublicNumberTask =>
                            {
                                let accepted = {
                                    let mut state =
                                        shared.number.lock().unwrap_or_else(|e| e.into_inner());
                                    let exchange = state.as_mut().unwrap();
                                    if exchange.pending.is_some() {
                                        false
                                    } else if let Ok(request) =
                                        exchange.session.request(&frame.body)
                                    {
                                        exchange.pending = Some(request);
                                        true
                                    } else {
                                        false
                                    }
                                };
                                if !accepted {
                                    failure.get_or_insert(error(
                                        ErrorKind::Protocol,
                                        "Number request token/op/count/budget differs",
                                    ));
                                } else if let Some(wake) = shared.number_notification() {
                                    wake();
                                }
                            }
                            wire::Kind::AnimatorRequest
                                if prepared_at.is_some()
                                    && request.header.profile == wire::Profile::AnimatorTask =>
                            {
                                let accepted = {
                                    let mut state =
                                        shared.animator.lock().unwrap_or_else(|e| e.into_inner());
                                    let exchange = state.as_mut().unwrap();
                                    if exchange.pending.is_some() {
                                        false
                                    } else if let Ok(request) =
                                        exchange.session.request(&frame.body)
                                    {
                                        exchange.pending = Some(request);
                                        true
                                    } else {
                                        false
                                    }
                                };
                                if !accepted {
                                    failure.get_or_insert(error(
                                        ErrorKind::Protocol,
                                        "Animator request token/op/count/budget differs",
                                    ));
                                } else if let Some(wake) = shared.animator_notification() {
                                    wake();
                                }
                            }
                            wire::Kind::OutputChunk if prepared_at.is_some() => {
                                if payloads
                                    .ingest(
                                        &frame.body,
                                        request.header.output_bytes as usize,
                                        request.header.output_slots as usize,
                                    )
                                    .is_err()
                                {
                                    failure.get_or_insert(error(
                                        ErrorKind::Protocol,
                                        "output chunk allocation/order differs",
                                    ));
                                }
                            }
                            wire::Kind::Candidate | wire::Kind::CandidateStatus1
                                if prepared_at.is_some() && payloads.complete() =>
                            {
                                if shared
                                    .host
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .as_ref()
                                    .is_some_and(|state| state.pending.is_some())
                                {
                                    failure.get_or_insert(error(
                                        ErrorKind::Protocol,
                                        "candidate precedes outstanding Host reply",
                                    ));
                                }
                                if shared
                                    .number
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .as_ref()
                                    .is_some_and(|state| state.pending.is_some())
                                {
                                    failure.get_or_insert(error(
                                        ErrorKind::Protocol,
                                        "candidate precedes outstanding Number reply",
                                    ));
                                }
                                if shared
                                    .animator
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .as_ref()
                                    .is_some_and(|state| state.pending.is_some())
                                {
                                    failure.get_or_insert(error(
                                        ErrorKind::Protocol,
                                        "candidate precedes outstanding Animator reply",
                                    ));
                                }
                                status = i32::from(frame.kind == wire::Kind::CandidateStatus1);
                                let typed = request.header.profile == wire::Profile::Typed;
                                if (status == 1 && !payloads.values().is_empty())
                                    || (typed
                                        && status == 0
                                        && (!frame.body.is_empty()
                                            || payloads.values().len() != 1
                                            || !payloads.values().contains_key(&1)))
                                {
                                    failure.get_or_insert(error(
                                        ErrorKind::Protocol,
                                        "candidate status/profile payload differs",
                                    ));
                                }
                                terminal = true;
                                candidate = Some(frame.body);
                                shared.phase(Phase::Receiving);
                            }
                            wire::Kind::Failed if ready => {
                                terminal = true;
                                failure.get_or_insert(child_failure(&frame.body));
                            }
                            _ => {
                                failure.get_or_insert(error(
                                    ErrorKind::Protocol,
                                    "child frame order/profile/identity differs",
                                ));
                            }
                        }
                    }
                    Ok(None) => break,
                    Err(e)
                        if e.kind() == io::ErrorKind::WouldBlock
                            || e.kind() == io::ErrorKind::Interrupted =>
                    {
                        break;
                    }
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                        stdout_eof = true;
                        break;
                    }
                    Err(_) => {
                        failure.get_or_insert(error(
                            ErrorKind::Protocol,
                            "malformed/partial stdout frame",
                        ));
                        stdout_eof = true;
                        break;
                    }
                }
            }
        }
        if !stderr_eof {
            let mut bytes = [0; 8192];
            match owned.stderr.read(&mut bytes) {
                Ok(0) => stderr_eof = true,
                Ok(n) => {
                    let left = wire::MAX_STDERR - stderr.len();
                    stderr.extend_from_slice(&bytes[..n.min(left)]);
                    if n > left {
                        failure.get_or_insert(error(
                            ErrorKind::Budget,
                            "stderr exceeded independent limit",
                        ));
                    }
                }
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        || e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    failure.get_or_insert(error(ErrorKind::Io, "stderr read failed"));
                    stderr_eof = true;
                }
            }
        }
        if exit.is_none() {
            match owned.exited() {
                Ok(Some(status)) => {
                    exit = Some(status);
                    if !status.success() && failure.is_none() {
                        failure = Some(error(ErrorKind::Crash, "helper exited abnormally"));
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    failure
                        .get_or_insert(error(ErrorKind::Io, "wait/reap failed; credits retained"));
                    shared.quarantined.store(true, Ordering::Release);
                    shared.phase(Phase::ReapOverdue);
                }
            }
        }
        if exit.is_some() && (failure.is_some() || stdout_eof && stderr_eof) {
            break;
        }
        // Exit with inherited descriptors is not proof all descendants stopped.
        // No signal may target a recycled PID/group after primary wait/reap.
        if exit.is_some() && expired {
            failure = Some(error(ErrorKind::Protocol, "child exit left transport open"));
            break;
        }
        // Sleep only until an owned transport can progress. A fixed sleep after
        // every partial socket write throttles valid large inputs on small OS
        // buffers enough to consume the unchanged preparation deadline.
        let mut pending = [
            libc::pollfd {
                fd: if failure.is_none()
                    && ((!sender.done(request) && (sender.part != 2 || ready))
                        || host_reply.is_some()
                        || number_reply.is_some()
                        || animator_reply.is_some())
                {
                    owned.input.as_raw_fd()
                } else {
                    -1
                },
                events: libc::POLLOUT,
                revents: 0,
            },
            libc::pollfd {
                fd: if stdout_eof {
                    -1
                } else {
                    owned.stdout.as_raw_fd()
                },
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: if stderr_eof {
                    -1
                } else {
                    owned.stderr.as_raw_fd()
                },
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let polled = unsafe {
            libc::poll(
                pending.as_mut_ptr(),
                pending.len() as libc::nfds_t,
                TICK.as_millis() as i32,
            )
        };
        if polled < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            failure.get_or_insert(error(ErrorKind::Io, "transport readiness wait failed"));
        }
    }
    if let Some(parent_failure) = shared
        .number
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|state| state.failure.clone())
    {
        failure = Some(parent_failure);
    }
    if let Some(parent_failure) = shared
        .animator
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|state| state.failure.clone())
    {
        failure = Some(parent_failure);
    }
    if shared.cancel.load(Ordering::Acquire) {
        failure = Some(error(ErrorKind::Cancelled, "process job cancelled"));
    }
    let pid = owned.child.id();
    drop(owned); // closes all pipes, actual wait/reap precedes credit refund
    drop(sender);
    drop(decoder);
    drop(execution);
    if let Some(failure) = failure {
        return Err(failure);
    }
    let control = candidate.ok_or(error(
        ErrorKind::Protocol,
        "EOF/exit without one complete candidate",
    ))?;
    Ok(ProcessOutput {
        status,
        control,
        payloads,
        stderr,
        pid,
        _credit: output_credit,
    })
}

#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod process_fixtures;
#[cfg(test)]
mod admission_tests {
    use super::*;
    struct Credit(Arc<AtomicUsize>);
    impl Drop for Credit {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    #[test]
    fn drain_observation_waits_for_the_original_credit_destructor_to_return() {
        struct BlockedCredit {
            entered: mpsc::Sender<()>,
            release: mpsc::Receiver<()>,
        }
        impl Drop for BlockedCredit {
            fn drop(&mut self) {
                self.entered.send(()).unwrap();
                self.release.recv().unwrap();
            }
        }
        let supervisor = Supervisor::new(HelperPlan {
            path: PathBuf::from("/Volumes/App/codex/not-executed"),
            digest: [0; 32],
            args: vec![],
            directory: PathBuf::from("/Volumes/App/codex"),
        });
        let (entered, pending) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let credit = ObservedCredit::wrap(
            Box::new(BlockedCredit {
                entered,
                release: blocked,
            }),
            &supervisor.owned_credits,
        );
        let original = supervisor.clone();
        let worker = thread::spawn(move || drop(credit));
        pending.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(original.drain_state().active_jobs, 0);
        assert_eq!(original.drain_state().owned_credits, 1);
        assert!(
            !original.drain_state().is_settled(),
            "original refund is still executing"
        );
        release.send(()).unwrap();
        worker.join().unwrap();
        assert!(supervisor.drain_state().is_settled());
    }
    #[test]
    fn drain_observation_preserves_sticky_quarantine_after_retirement_and_across_clones() {
        // Source-level fault injection, not a claim of an unreapable OS fixture.
        let supervisor = Supervisor::new(HelperPlan {
            path: PathBuf::from("/Volumes/App/codex/not-executed"),
            digest: [0; 32],
            args: vec![],
            directory: PathBuf::from("/Volumes/App/codex"),
        });
        let same = supervisor.clone();
        supervisor.quarantined.store(true, Ordering::Release);
        assert!(same.drain_state().quarantined);
        assert!(
            same.drain_state().is_settled(),
            "sticky execution prohibition does not invent a live child"
        );
        let module = Arc::new(
            ValidatedModule::validate(process_fixtures::module(Default::default()).into()).unwrap(),
        );
        let request = Request::new([1; 16], module, 0, [2; 32], [3; 48], vec![]).unwrap();
        assert_eq!(
            same.launch(Admission::begin(), request, Box::new(()), Box::new(()))
                .err()
                .unwrap()
                .kind,
            ErrorKind::ReapOverdue
        );
        assert!(supervisor.drain_state().quarantined);
        assert!(supervisor.drain_state().is_settled());
    }
    #[test]
    fn completion_waker_is_once_only_and_late_registration_is_not_lost() {
        for late in [false, true] {
            let count = Arc::new(AtomicUsize::new(0));
            let changed = count.clone();
            let wake: CompletionWaker = Arc::new(move || {
                changed.fetch_add(1, Ordering::SeqCst);
            });
            let mut receipt = Receipt::default();
            if !late {
                receipt.wake = Some(wake.clone());
            }
            assert!(
                receipt.notification().is_none(),
                "pending work must not wake itself"
            );
            receipt.terminal = true;
            if let Some(wake) = receipt.notification() {
                wake();
            }
            receipt.wake = Some(wake);
            if let Some(wake) = receipt.notification() {
                wake();
            }
            assert_eq!(count.load(Ordering::SeqCst), 1);
            assert!(receipt.notification().is_none());
        }
    }
    #[test]
    fn expired_caller_queue_never_launches_and_refunds_each_guard_once() {
        let supervisor = Supervisor::new(HelperPlan {
            path: PathBuf::from("/Volumes/App/codex/missing-helper-must-not-launch"),
            digest: [0; 32],
            args: vec![],
            directory: PathBuf::from("/Volumes/App/codex"),
        });
        let module = Arc::new(
            ValidatedModule::validate(process_fixtures::module(Default::default()).into()).unwrap(),
        );
        let request = Request::new([1; 16], module, 0, [2; 32], [3; 48], vec![]).unwrap();
        let execution = Arc::new(AtomicUsize::new(0));
        let output = Arc::new(AtomicUsize::new(0));
        let result = supervisor.launch(
            Admission {
                at: Instant::now() - PREPARE,
            },
            request,
            Box::new(Credit(execution.clone())),
            Box::new(Credit(output.clone())),
        );
        assert_eq!(result.err().unwrap().kind, ErrorKind::Timeout);
        assert_eq!(supervisor.active_jobs(), 0);
        assert_eq!(execution.load(Ordering::SeqCst), 1);
        assert_eq!(output.load(Ordering::SeqCst), 1);
    }
}
