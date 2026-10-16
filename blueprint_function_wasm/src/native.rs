//! Bounded native WASM execution with explicit scalar and buffer profiles. Every invocation owns a fresh Store;
//! only the verified compiled Module is shared, never guest memory or state.
use crate::ValidatedModule;
mod buffer;
pub use buffer::{
    NativeBufferOutput, NativeBufferStats, NativeBufferTask, NativeBufferTransportStats,
};
use cell_blueprint_function::{NodeError, NodeErrorKind, OwnedOutputs, wire};
use std::{
    collections::VecDeque,
    fmt,
    ops::Range,
    sync::{
        Arc, Condvar, Mutex, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use wasmtime::{
    Config, Engine, Instance, Module, Store, StoreLimits, StoreLimitsBuilder, Trap, UpdateDeadline,
};

pub const ENGINE_VERSION: &str = "49.0.2";
pub const EXECUTION_FUEL: u64 = 10_000_000;
pub const EXECUTION_DEADLINE: Duration = Duration::from_secs(2);
pub const PREPARATION_DEADLINE: Duration = Duration::from_secs(10);
pub const EPOCH_TICK: Duration = Duration::from_millis(10);
pub const ACTIVE_TASKS: usize = 2;
pub const QUEUED_TASKS: usize = 16;
pub const QUEUED_PREPARATIONS: usize = 4;
pub const CACHE_MODULES: usize = 8;
pub const CACHE_RAW_BYTES: usize = 32 * 1024 * 1024;
pub const STAGING_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeErrorKind {
    Closed,
    QueueFull,
    Cancelled,
    PreparationDeadline,
    Compile,
    Abi,
    Trap,
    Fuel,
    Deadline,
    Wire,
    Business,
    Budget,
}
#[derive(Clone, Debug)]
pub struct NativeError {
    pub kind: NativeErrorKind,
    pub message: String,
    pub node_error: Option<NodeError>,
}
impl NativeError {
    fn new(kind: NativeErrorKind, message: impl Into<String>) -> Self {
        let mut message = message.into();
        if message.len() > 4096 {
            let mut end = 4096;
            while !message.is_char_boundary(end) {
                end -= 1;
            }
            message.truncate(end);
        }
        Self {
            kind,
            message,
            node_error: None,
        }
    }
    fn wire(error: NodeError) -> Self {
        let kind = if error.kind() == NodeErrorKind::Business {
            NativeErrorKind::Business
        } else {
            NativeErrorKind::Wire
        };
        Self {
            kind,
            message: error.to_string(),
            node_error: Some(error),
        }
    }
}
impl fmt::Display for NativeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "native {:?}: {}", self.kind, self.message)
    }
}
impl std::error::Error for NativeError {}

#[derive(Clone, Debug, Default)]
pub struct NativeTimings {
    pub queue: Duration,
    pub preparation: Duration,
    pub preparation_queue: Duration,
    pub compilation_or_lookup: Duration,
    pub instantiation: Duration,
    pub execution: Duration,
    pub validation: Duration,
    pub cache_hit: bool,
    pub fuel_consumed: u64,
}
#[derive(Debug)]
pub struct NativeOutput {
    pub module_digest: String,
    pub outputs: OwnedOutputs,
    typed_outputs: Option<cell_blueprint_function::typed::OwnedOutputs>,
    /// Exact validated guest bytes, useful for a same-byte Native/Web probe.
    pub wire: Vec<u8>,
    pub timings: NativeTimings,
    status: i32,
    _call_lease: Option<CallerLease>,
    _staging: StagingPermit,
}
impl NativeOutput {
    pub(crate) fn candidate_status(&self) -> i32 {
        self.status
    }
}
#[derive(Clone, Debug)]
pub struct PreparationInfo {
    pub module_digest: String,
    /// Raw source bytes only; this does not estimate machine code or compiler RSS.
    pub raw_bytes: usize,
    pub elapsed: Duration,
    pub queue: Duration,
    pub compilation_or_lookup: Duration,
    pub cache_hit: bool,
}

/// A notification carries no result or authority; callers recheck the original task.
pub type NativeCompletionWaker = Arc<dyn Fn() + Send + Sync + 'static>;
struct CompletionNotification {
    ready: AtomicBool,
    wake: Mutex<Option<NativeCompletionWaker>>,
}
impl CompletionNotification {
    fn new() -> Self {
        Self {
            ready: AtomicBool::new(false),
            wake: Mutex::new(None),
        }
    }
    fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
    fn set_waker(&self, wake: Option<NativeCompletionWaker>) {
        let notify = {
            let mut current = self.wake.lock().unwrap_or_else(|p| p.into_inner());
            *current = wake;
            self.is_ready().then(|| current.clone()).flatten()
        };
        if let Some(notify) = notify {
            notify();
        }
    }
    fn mark_ready(&self) {
        let notify = {
            let current = self.wake.lock().unwrap_or_else(|p| p.into_inner());
            if self.ready.swap(true, Ordering::AcqRel) {
                return;
            }
            current.clone()
        };
        if let Some(notify) = notify {
            notify();
        }
    }
}

// Terminal publication and cancellation share one lock. Taking the result does
// not clear terminal, so a worker can never publish a second completion.
struct Completion<T> {
    notification: CompletionNotification,
    state: Mutex<CompletionState<T>>,
    cancelled: AtomicBool,
    executing: AtomicBool,
}
struct CompletionState<T> {
    terminal: bool,
    result: Option<Result<T, NativeError>>,
    dequeue: Option<Box<dyn FnOnce() + Send>>,
}
impl<T> Completion<T> {
    fn new() -> Self {
        Self {
            notification: CompletionNotification::new(),
            state: Mutex::new(CompletionState {
                terminal: false,
                result: None,
                dequeue: None,
            }),
            cancelled: AtomicBool::new(false),
            executing: AtomicBool::new(false),
        }
    }
    fn finish(&self, result: Result<T, NativeError>) {
        let dequeue = {
            let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if state.terminal {
                return;
            }
            state.terminal = true;
            state.result = Some(result);
            state.dequeue.take()
        };
        if let Some(dequeue) = dequeue {
            dequeue();
        }
        self.notification.mark_ready();
    }
    fn cancel(&self) {
        let dequeue = {
            let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if state.terminal {
                return;
            }
            self.cancelled.store(true, Ordering::Release);
            state.terminal = true;
            state.result = Some(Err(NativeError::new(
                NativeErrorKind::Cancelled,
                "call cancelled",
            )));
            state.dequeue.take()
        };
        // Never hold the terminal lock while touching a queue or dropping its raw
        // module/request. The hook owns only a Weak queue reference, no Arc cycle.
        if let Some(dequeue) = dequeue {
            dequeue();
        }
        self.notification.mark_ready();
    }
    fn bind_queue<J: QueuedJob + 'static>(self: &Arc<Self>, queue: &Arc<PendingQueue<J>>) {
        let queue = Arc::downgrade(queue);
        let id = Arc::as_ptr(self) as usize;
        self.state.lock().unwrap_or_else(|p| p.into_inner()).dequeue = Some(Box::new(move || {
            if let Some(queue) = queue.upgrade() {
                queue.remove(id);
            }
        }));
    }
    fn terminal(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .terminal
    }
    fn take(&self) -> Option<Result<T, NativeError>> {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .result
            .take()
    }
}
pub struct NativeTask {
    completion: Arc<Completion<NativeOutput>>,
}
impl NativeTask {
    pub fn set_completion_waker(&self, wake: Option<NativeCompletionWaker>) {
        self.completion.notification.set_waker(wake);
    }
    pub fn try_recv(&self) -> Option<Result<NativeOutput, NativeError>> {
        self.completion.take()
    }
    pub fn cancel(&self) {
        self.completion.cancel();
    }
    pub fn is_finished(&self) -> bool {
        self.completion.terminal()
    }
    pub fn is_running(&self) -> bool {
        self.completion.executing.load(Ordering::Acquire)
    }
}
impl Drop for NativeTask {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Debug)]
pub struct NativeTypedOutput {
    inner: NativeOutput,
}
impl NativeTypedOutput {
    pub fn outputs(&self) -> &cell_blueprint_function::typed::OwnedOutputs {
        self.inner
            .typed_outputs
            .as_ref()
            .expect("typed task output")
    }
    pub fn wire(&self) -> &[u8] {
        &self.inner.wire
    }
    pub fn module_digest(&self) -> &str {
        &self.inner.module_digest
    }
    pub fn timings(&self) -> &NativeTimings {
        &self.inner.timings
    }
}
pub struct NativeTypedTask {
    inner: NativeTask,
    retired: Arc<CompletionNotification>,
}
/// Crate-private child transport candidate. Unlike the public legacy API it
/// preserves a fully validated Business response's original bytes and status.
pub(crate) struct NativeCandidateTask {
    inner: NativeTask,
    retired: Arc<CompletionNotification>,
}
impl NativeCandidateTask {
    pub(crate) fn try_recv(&self) -> Option<Result<NativeOutput, NativeError>> {
        self.retired
            .is_ready()
            .then(|| self.inner.try_recv())
            .flatten()
    }
}
impl NativeTypedTask {
    pub fn set_completion_waker(&self, wake: Option<NativeCompletionWaker>) {
        self.retired.set_waker(wake);
    }
    pub fn try_recv(&self) -> Option<Result<NativeTypedOutput, NativeError>> {
        if !self.retired.is_ready() {
            return None;
        }
        self.inner
            .try_recv()
            .map(|result| result.map(|inner| NativeTypedOutput { inner }))
    }
    pub fn cancel(&self) {
        self.inner.cancel()
    }
    pub fn is_finished(&self) -> bool {
        self.retired.is_ready() && self.inner.is_finished()
    }
    pub fn is_running(&self) -> bool {
        self.inner.is_running()
    }
}
struct Prepared {
    module: Option<Arc<Cached>>,
    info: PreparationInfo,
}
pub struct NativePreparation {
    completion: Arc<Completion<Prepared>>,
    deadline: Instant,
}
impl NativePreparation {
    pub fn try_recv(&self) -> Option<Result<PreparationInfo, NativeError>> {
        self.expire();
        self.completion
            .take()
            .map(|result| result.map(|prepared| prepared.info))
    }
    fn expire(&self) {
        if Instant::now() >= self.deadline {
            self.completion.finish(Err(NativeError::new(
                NativeErrorKind::PreparationDeadline,
                "preparation deadline elapsed; compiler is not preempted",
            )));
        }
    }
    pub fn cancel(&self) {
        self.completion.cancel();
    }
}
impl Drop for NativePreparation {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct PreparationJob {
    keep_module: bool,
    verified: Arc<ValidatedModule>,
    completion: Arc<Completion<Prepared>>,
    admitted: Instant,
    deadline: Instant,
}
enum Work {
    Scalar(TaskJob),
    Buffer(buffer::BufferJob),
}
impl Work {
    fn cancel(&self) {
        match self {
            Self::Scalar(j) => j.completion.cancel(),
            Self::Buffer(j) => j.completion.cancel(),
        }
    }
}
impl QueuedJob for Work {
    fn id(&self) -> usize {
        match self {
            Self::Scalar(j) => j.id(),
            Self::Buffer(j) => j.id(),
        }
    }
}
struct CallerLease {
    _held: Box<dyn Send>,
}
impl std::fmt::Debug for CallerLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CallerLease")
    }
}
struct TaskRetirement(Arc<CompletionNotification>);
impl Drop for TaskRetirement {
    fn drop(&mut self) {
        self.0.mark_ready();
    }
}
struct TaskJob {
    verified: Arc<ValidatedModule>,
    entry: u32,
    request: Vec<u8>,
    completion: Arc<Completion<NativeOutput>>,
    admitted: Instant,
    typed_staging: Option<Arc<AtomicUsize>>,
    call_lease: Option<CallerLease>,
    raw_business_candidate: bool,
    // Declared last: receipt follows Store execution and all owned job fields.
    _retirement: Option<TaskRetirement>,
}
#[derive(Clone)]
pub struct NativeBackend {
    inner: Arc<BackendInner>,
}
struct BackendInner {
    tasks: Arc<PendingQueue<Work>>,
    preparations: Arc<PendingQueue<PreparationJob>>,
    cache: Arc<Mutex<ModuleCache>>,
    shutdown: Arc<AtomicBool>,
    #[cfg(test)]
    live_workers: Arc<AtomicUsize>,
    #[cfg(test)]
    epoch_running: Arc<AtomicBool>,
    task_controls: Mutex<Vec<Weak<Completion<NativeOutput>>>>,
    buffer_controls: Mutex<Vec<Weak<Completion<NativeBufferOutput>>>>,
    buffer_inputs: Arc<AtomicUsize>,
    buffer_outputs: Arc<AtomicUsize>,
    typed_staging: Arc<AtomicUsize>,
    preparation_controls: Mutex<Vec<Weak<Completion<Prepared>>>>,
}
impl Drop for BackendInner {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        // Drain outside queue locks. A cancellation hook may revisit its queue.
        for job in self.tasks.close() {
            job.cancel();
        }
        for job in self.preparations.close() {
            job.completion.cancel();
        }
        self.cache.lock().unwrap_or_else(|p| p.into_inner()).clear();
        for weak in self
            .task_controls
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
        {
            if let Some(control) = weak.upgrade() {
                control.cancel();
            }
        }
        for weak in self
            .buffer_controls
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
        {
            if let Some(control) = weak.upgrade() {
                control.cancel();
            }
        }
        for weak in self
            .preparation_controls
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
        {
            if let Some(control) = weak.upgrade() {
                control.cancel();
            }
        }
        // No join on a compiler thread: an in-process compiler is not interruptible.
        // Workers observe shutdown and release their Engine/Module references.
    }
}
impl NativeBackend {
    pub fn new() -> Result<Self, NativeError> {
        let engine = engine()?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let live_workers = Arc::new(AtomicUsize::new(0));
        let epoch_running = Arc::new(AtomicBool::new(false));
        let tasks = Arc::new(PendingQueue::new(QUEUED_TASKS));
        let preparations = Arc::new(PendingQueue::new(QUEUED_PREPARATIONS));
        let cache = Arc::new(Mutex::new(ModuleCache::default()));
        let inner = Arc::new(BackendInner {
            tasks: tasks.clone(),
            preparations: preparations.clone(),
            cache: cache.clone(),
            shutdown: shutdown.clone(),
            #[cfg(test)]
            live_workers: live_workers.clone(),
            #[cfg(test)]
            epoch_running: epoch_running.clone(),
            task_controls: Mutex::new(vec![]),
            buffer_controls: Mutex::new(vec![]),
            buffer_inputs: Arc::new(AtomicUsize::new(0)),
            buffer_outputs: Arc::new(AtomicUsize::new(0)),
            typed_staging: Arc::new(AtomicUsize::new(0)),
            preparation_controls: Mutex::new(vec![]),
        });
        let compile_engine = engine.clone();
        let compile_shutdown = shutdown.clone();
        let compiler_cache = cache.clone();
        let compiler_queue = preparations.clone();
        spawn("cell-wasm-compile", move || {
            preparation_worker(
                compile_engine,
                compiler_queue,
                compiler_cache,
                compile_shutdown,
            )
        })?;
        let epoch_engine = engine.clone();
        let epoch_shutdown = shutdown.clone();
        let epoch_workers = live_workers.clone();
        spawn("cell-wasm-epoch", move || {
            epoch_running.store(true, Ordering::Release);
            // Backend drop requests cancellation; Stores still need later ticks
            // to observe it. Retire only after every task worker has exited.
            while !epoch_shutdown.load(Ordering::Acquire)
                || epoch_workers.load(Ordering::Acquire) != 0
            {
                thread::sleep(EPOCH_TICK);
                epoch_engine.increment_epoch();
            }
            epoch_running.store(false, Ordering::Release);
        })?;
        let staging = Arc::new(AtomicUsize::new(0));
        for _ in 0..ACTIVE_TASKS {
            let engine = engine.clone();
            let rx = tasks.clone();
            let tx = preparations.clone();
            let cache = cache.clone();
            let stop = shutdown.clone();
            let staging = staging.clone();
            // The guard is captured before spawn: failed spawning drops the
            // closure and releases its reservation too.
            let lifetime = WorkerLifetime::new(live_workers.clone());
            spawn("cell-wasm-task", move || {
                let _lifetime = lifetime;
                task_worker(engine, rx, tx, cache, stop, staging)
            })?;
        }
        Ok(Self { inner })
    }
    pub fn prepare(
        &self,
        verified: Arc<ValidatedModule>,
    ) -> Result<NativePreparation, NativeError> {
        self.check_open()?;
        let completion = Arc::new(Completion::new());
        let admitted = Instant::now();
        let deadline = admitted + PREPARATION_DEADLINE;
        register(&self.inner.preparation_controls, &completion);
        request_preparation(
            &self.inner.preparations,
            &self.inner.cache,
            PreparationJob {
                keep_module: false,
                verified,
                completion: completion.clone(),
                admitted,
                deadline,
            },
        )?;
        Ok(NativePreparation {
            completion,
            deadline,
        })
    }
    pub fn submit(
        &self,
        verified: Arc<ValidatedModule>,
        entry: u32,
        request: Vec<u8>,
    ) -> Result<NativeTask, NativeError> {
        self.check_open()?;
        if verified.section().profile != crate::section::PROFILE {
            return Err(NativeError::new(
                NativeErrorKind::Abi,
                "scalar submit refuses buffer profile",
            ));
        }
        let spec = callable(&verified, entry)?;
        wire::decode_request(spec, &request, wire::WireLimits::default())
            .map_err(NativeError::wire)?;
        let completion = Arc::new(Completion::new());
        register(&self.inner.task_controls, &completion);
        completion.bind_queue(&self.inner.tasks);
        self.inner.tasks.push(Work::Scalar(TaskJob {
            verified,
            entry,
            request,
            completion: completion.clone(),
            admitted: Instant::now(),
            typed_staging: None,
            call_lease: None,
            raw_business_candidate: false,
            _retirement: None,
        }))?;
        Ok(NativeTask { completion })
    }
    pub fn submit_typed(
        &self,
        verified: Arc<ValidatedModule>,
        entry: u32,
        request: Vec<u8>,
    ) -> Result<NativeTypedTask, NativeError> {
        self.submit_typed_inner(verified, entry, request, None)
    }
    /// Caller-owned peak allocation credit stays with queued/running work and
    /// the complete output. Store memory is destroyed before typed DTO parsing.
    pub fn submit_typed_leased(
        &self,
        verified: Arc<ValidatedModule>,
        entry: u32,
        request: Vec<u8>,
        lease: Box<dyn Send>,
    ) -> Result<NativeTypedTask, NativeError> {
        self.submit_typed_inner(verified, entry, request, Some(CallerLease { _held: lease }))
    }
    fn submit_typed_inner(
        &self,
        verified: Arc<ValidatedModule>,
        entry: u32,
        request: Vec<u8>,
        call_lease: Option<CallerLease>,
    ) -> Result<NativeTypedTask, NativeError> {
        self.check_open()?;
        if verified.section().profile != crate::section::TYPED_PROFILE {
            return Err(NativeError::new(
                NativeErrorKind::Abi,
                "typed submit requires exact typed profile",
            ));
        }
        if request.capacity() > 2 * 1024 * 1024 {
            return Err(NativeError::new(
                NativeErrorKind::Budget,
                "typed request backing capacity exceeds 2 MiB",
            ));
        }
        let spec = callable(&verified, entry)?;
        cell_blueprint_function::typed::wire::decode_request(
            &verified.section().library,
            spec,
            &request,
            Default::default(),
        )
        .map_err(NativeError::wire)?;
        let completion = Arc::new(Completion::new());
        register(&self.inner.task_controls, &completion);
        completion.bind_queue(&self.inner.tasks);
        let retired = Arc::new(CompletionNotification::new());
        self.inner.tasks.push(Work::Scalar(TaskJob {
            verified,
            entry,
            request,
            completion: completion.clone(),
            admitted: Instant::now(),
            typed_staging: Some(self.inner.typed_staging.clone()),
            call_lease,
            raw_business_candidate: false,
            _retirement: Some(TaskRetirement(retired.clone())),
        }))?;
        Ok(NativeTypedTask {
            inner: NativeTask { completion },
            retired,
        })
    }
    pub(crate) fn submit_child_candidate(
        &self,
        verified: Arc<ValidatedModule>,
        entry: u32,
        request: Vec<u8>,
    ) -> Result<NativeCandidateTask, NativeError> {
        self.check_open()?;
        let typed = match verified.section().profile.as_str() {
            crate::section::PROFILE => false,
            crate::section::TYPED_PROFILE => true,
            _ => {
                return Err(NativeError::new(
                    NativeErrorKind::Abi,
                    "child scalar ABI profile differs",
                ));
            }
        };
        let spec = callable(&verified, entry)?;
        if typed {
            if request.capacity() > 2 * 1024 * 1024 {
                return Err(NativeError::new(
                    NativeErrorKind::Budget,
                    "typed request capacity exceeds bound",
                ));
            }
            cell_blueprint_function::typed::wire::decode_request(
                &verified.section().library,
                spec,
                &request,
                Default::default(),
            )
            .map_err(NativeError::wire)?;
        } else {
            wire::decode_request(spec, &request, Default::default()).map_err(NativeError::wire)?;
        }
        let completion = Arc::new(Completion::new());
        register(&self.inner.task_controls, &completion);
        completion.bind_queue(&self.inner.tasks);
        let retired = Arc::new(CompletionNotification::new());
        self.inner.tasks.push(Work::Scalar(TaskJob {
            verified,
            entry,
            request,
            completion: completion.clone(),
            admitted: Instant::now(),
            typed_staging: typed.then(|| self.inner.typed_staging.clone()),
            call_lease: None,
            raw_business_candidate: true,
            _retirement: Some(TaskRetirement(retired.clone())),
        }))?;
        Ok(NativeCandidateTask {
            inner: NativeTask { completion },
            retired,
        })
    }
    fn check_open(&self) -> Result<(), NativeError> {
        if self.inner.shutdown.load(Ordering::Acquire) {
            Err(NativeError::new(
                NativeErrorKind::Closed,
                "backend is closed",
            ))
        } else {
            Ok(())
        }
    }
}
fn register<T>(controls: &Mutex<Vec<Weak<Completion<T>>>>, completion: &Arc<Completion<T>>) {
    let mut controls = controls.lock().unwrap_or_else(|p| p.into_inner());
    controls.retain(|weak| weak.upgrade().is_some_and(|control| !control.terminal()));
    controls.push(Arc::downgrade(completion));
}
struct WorkerLifetime(Arc<AtomicUsize>);
impl WorkerLifetime {
    fn new(counter: Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(counter)
    }
}
impl Drop for WorkerLifetime {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> Result<(), NativeError> {
    thread::Builder::new()
        .name(name.into())
        .spawn(f)
        .map(|_| ())
        .map_err(|e| NativeError::new(NativeErrorKind::Closed, e.to_string()))
}
// One bounded, removable pending queue per lane. Popping transfers the job to
// its worker; cancellation only removes jobs that have not started preparation.
trait QueuedJob: Send {
    fn id(&self) -> usize;
}
impl QueuedJob for TaskJob {
    fn id(&self) -> usize {
        Arc::as_ptr(&self.completion) as usize
    }
}
impl QueuedJob for PreparationJob {
    fn id(&self) -> usize {
        Arc::as_ptr(&self.completion) as usize
    }
}
struct QueueState<J> {
    pending: VecDeque<J>,
    closed: bool,
}
struct PendingQueue<J> {
    state: Mutex<QueueState<J>>,
    ready: Condvar,
    capacity: usize,
}
impl<J: QueuedJob> PendingQueue<J> {
    fn new(capacity: usize) -> Self {
        Self {
            state: Mutex::new(QueueState {
                pending: VecDeque::new(),
                closed: false,
            }),
            ready: Condvar::new(),
            capacity,
        }
    }
    fn push(&self, job: J) -> Result<(), NativeError> {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if state.closed {
            return Err(NativeError::new(
                NativeErrorKind::Closed,
                "worker queue is closed",
            ));
        }
        if state.pending.len() >= self.capacity {
            return Err(NativeError::new(
                NativeErrorKind::QueueFull,
                "bounded worker queue is full",
            ));
        }
        state.pending.push_back(job);
        self.ready.notify_one();
        Ok(())
    }
    fn pop(&self) -> Option<J> {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            if let Some(job) = state.pending.pop_front() {
                return Some(job);
            }
            if state.closed {
                return None;
            }
            state = self.ready.wait(state).unwrap_or_else(|p| p.into_inner());
        }
    }
    fn remove(&self, id: usize) {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
            state
                .pending
                .iter()
                .position(|job| job.id() == id)
                .and_then(|index| state.pending.remove(index))
        };
        drop(removed);
    }
    fn close(&self) -> Vec<J> {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.closed = true;
        let pending = state.pending.drain(..).collect();
        self.ready.notify_all();
        pending
    }
}
fn callable(
    module: &ValidatedModule,
    entry: u32,
) -> Result<&cell_blueprint_function::CallableSpec, NativeError> {
    let entry = module
        .section()
        .entries
        .iter()
        .find(|item| item.entry_key == entry)
        .ok_or_else(|| {
            NativeError::new(NativeErrorKind::Abi, "entry key absent from frozen module")
        })?;
    module
        .section()
        .library
        .functions
        .iter()
        .find(|spec| spec.id == entry.function_id)
        .ok_or_else(|| {
            NativeError::new(
                NativeErrorKind::Abi,
                "entry contract absent from frozen module",
            )
        })
}
fn engine() -> Result<Engine, NativeError> {
    let mut config = Config::new();
    config
        .wasm_features(wasmtime::WasmFeatures::all(), false)
        .wasm_features(crate::scalar_features(), true)
        .consume_fuel(true)
        .epoch_interruption(true)
        .max_wasm_stack(512 * 1024)
        .memory_reservation(32 * 1024 * 1024)
        .memory_reservation_for_growth(0)
        .memory_guard_size(65536)
        .memory_init_cow(false);
    Engine::new(&config).map_err(|e| NativeError::new(NativeErrorKind::Compile, e.to_string()))
}

struct Cached {
    digest: String,
    raw_bytes: usize,
    module: Module,
}
#[derive(Default)]
struct ModuleCache {
    entries: VecDeque<Arc<Cached>>,
    raw_bytes: usize,
}
impl ModuleCache {
    fn get(&mut self, digest: &str) -> Option<Arc<Cached>> {
        let index = self
            .entries
            .iter()
            .position(|entry| entry.digest == digest)?;
        let entry = self.entries.remove(index)?;
        self.entries.push_back(entry.clone());
        Some(entry)
    }
    fn insert(&mut self, entry: Arc<Cached>) -> Result<(), NativeError> {
        while self.entries.len() >= CACHE_MODULES
            || self.raw_bytes.saturating_add(entry.raw_bytes) > CACHE_RAW_BYTES
        {
            // Active/prepared callers retain this exact Arc. Keep their code in
            // the accounted cache instead of evicting a still-live hidden clone.
            let index = self
                .entries
                .iter()
                .position(|entry| Arc::strong_count(entry) == 1)
                .ok_or_else(|| {
                    NativeError::new(
                        NativeErrorKind::Budget,
                        "all compiled cache entries are pinned",
                    )
                })?;
            self.raw_bytes -= self.entries.remove(index).unwrap().raw_bytes;
        }
        self.raw_bytes += entry.raw_bytes;
        self.entries.push_back(entry);
        Ok(())
    }
    fn clear(&mut self) {
        self.entries.clear();
        self.raw_bytes = 0;
    }
}
fn prepared(
    entry: Arc<Cached>,
    job: &PreparationJob,
    queue: Duration,
    elapsed: Duration,
    cache_hit: bool,
) -> Prepared {
    let info = PreparationInfo {
        module_digest: entry.digest.clone(),
        raw_bytes: entry.raw_bytes,
        elapsed: job.admitted.elapsed(),
        queue,
        compilation_or_lookup: elapsed,
        cache_hit,
    };
    Prepared {
        module: job.keep_module.then_some(entry),
        info,
    }
}
fn request_preparation(
    queue: &Arc<PendingQueue<PreparationJob>>,
    cache: &Arc<Mutex<ModuleCache>>,
    job: PreparationJob,
) -> Result<(), NativeError> {
    let lookup = Instant::now();
    let hit = cache
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(job.verified.digest());
    if let Some(hit) = hit {
        // A hot module does not compete with (or wait behind) a cold compiler.
        let result = prepared(hit, &job, Duration::ZERO, lookup.elapsed(), true);
        job.completion.finish(Ok(result));
        return Ok(());
    }
    job.completion.bind_queue(queue);
    queue.push(job)
}
fn preparation_worker(
    engine: Engine,
    queue: Arc<PendingQueue<PreparationJob>>,
    cache: Arc<Mutex<ModuleCache>>,
    shutdown: Arc<AtomicBool>,
) {
    while let Some(job) = queue.pop() {
        if shutdown.load(Ordering::Acquire) {
            job.completion.cancel();
            continue;
        }
        if job.completion.terminal() {
            continue;
        }
        if Instant::now() >= job.deadline {
            job.completion.finish(Err(NativeError::new(
                NativeErrorKind::PreparationDeadline,
                "preparation expired in queue",
            )));
            continue;
        }
        let compilation_at = Instant::now();
        let queued = job.admitted.elapsed();
        let hit = cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(job.verified.digest());
        let cache_hit = hit.is_some();
        let result = if let Some(hit) = hit {
            Ok(hit)
        } else {
            // No queue/cache/completion lock is held while compiling guest bytes.
            Module::new(&engine, job.verified.bytes().as_ref())
                .map(|module| {
                    Arc::new(Cached {
                        digest: job.verified.digest().into(),
                        raw_bytes: job.verified.bytes().len(),
                        module,
                    })
                })
                .map_err(|e| NativeError::new(NativeErrorKind::Compile, e.to_string()))
        };
        let elapsed = compilation_at.elapsed();
        if shutdown.load(Ordering::Acquire) {
            job.completion.cancel();
            continue;
        }
        if Instant::now() >= job.deadline {
            job.completion.finish(Err(NativeError::new(
                NativeErrorKind::PreparationDeadline,
                "compiled result arrived after preparation deadline",
            )));
            continue;
        }
        if job.completion.terminal() {
            continue;
        }
        let result = result.and_then(|entry| {
            if !cache_hit {
                let mut cache = cache.lock().unwrap_or_else(|p| p.into_inner());
                if shutdown.load(Ordering::Acquire) {
                    return Err(NativeError::new(
                        NativeErrorKind::Cancelled,
                        "backend closed during compilation",
                    ));
                }
                cache.insert(entry.clone())?;
            }
            Ok(prepared(entry, &job, queued, elapsed, cache_hit))
        });
        job.completion.finish(result);
    }
}
fn task_worker(
    engine: Engine,
    queue: Arc<PendingQueue<Work>>,
    preparations: Arc<PendingQueue<PreparationJob>>,
    cache: Arc<Mutex<ModuleCache>>,
    shutdown: Arc<AtomicBool>,
    staging: Arc<AtomicUsize>,
) {
    while let Some(work) = queue.pop() {
        let mut job = match work {
            Work::Scalar(job) => job,
            Work::Buffer(job) => {
                buffer::run_job(&engine, &preparations, &cache, &shutdown, job);
                continue;
            }
        };
        if shutdown.load(Ordering::Acquire) {
            job.completion.cancel();
            continue;
        }
        if job.completion.terminal() {
            continue;
        }
        let queued = job.admitted.elapsed();
        let completion = Arc::new(Completion::new());
        let admitted = Instant::now();
        let deadline = admitted + PREPARATION_DEADLINE;
        if let Err(error) = request_preparation(
            &preparations,
            &cache,
            PreparationJob {
                keep_module: true,
                verified: job.verified.clone(),
                completion: completion.clone(),
                admitted,
                deadline,
            },
        ) {
            job.completion.finish(Err(error));
            continue;
        }
        let result = loop {
            if shutdown.load(Ordering::Acquire) || job.completion.cancelled.load(Ordering::Acquire)
            {
                completion.cancel();
                break Err(NativeError::new(
                    NativeErrorKind::Cancelled,
                    "task cancelled during preparation",
                ));
            }
            if Instant::now() >= deadline {
                completion.cancel();
                break Err(NativeError::new(
                    NativeErrorKind::PreparationDeadline,
                    "preparation deadline elapsed",
                ));
            }
            if let Some(result) = completion.take() {
                break result;
            }
            thread::sleep(Duration::from_millis(1));
        };
        let result = result.and_then(|prepared| {
            execute(
                &engine,
                &prepared,
                &mut job,
                &shutdown,
                staging.clone(),
                queued,
            )
        });
        job.completion.finish(result);
    }
}

#[derive(Debug)]
struct StagingPermit {
    counter: Arc<AtomicUsize>,
    bytes: usize,
}
impl StagingPermit {
    fn reserve(counter: Arc<AtomicUsize>, bytes: usize) -> Result<Self, NativeError> {
        Self::reserve_limited(counter, bytes, STAGING_BYTES)
    }
    fn reserve_limited(
        counter: Arc<AtomicUsize>,
        bytes: usize,
        limit: usize,
    ) -> Result<Self, NativeError> {
        counter
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                current.checked_add(bytes).filter(|total| *total <= limit)
            })
            .map_err(|_| {
                NativeError::new(NativeErrorKind::Budget, "output staging budget exhausted")
            })?;
        Ok(Self { counter, bytes })
    }
}
impl Drop for StagingPermit {
    fn drop(&mut self) {
        self.counter.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
// Cancellation receipt can precede the epoch trap. Track actual Store cleanup
// separately so probes do not confuse a terminal notification with guest exit.
struct ExecutionGuard(Arc<Completion<NativeOutput>>);
impl Drop for ExecutionGuard {
    fn drop(&mut self) {
        self.0.executing.store(false, Ordering::Release);
    }
}

struct InvocationState {
    limits: StoreLimits,
    completion: Arc<Completion<NativeOutput>>,
    shutdown: Arc<AtomicBool>,
    deadline: Instant,
}
fn gate(state: &InvocationState) -> Result<(), NativeError> {
    if state.shutdown.load(Ordering::Acquire) || state.completion.cancelled.load(Ordering::Acquire)
    {
        return Err(NativeError::new(
            NativeErrorKind::Cancelled,
            "task cancelled",
        ));
    }
    if Instant::now() >= state.deadline {
        return Err(NativeError::new(
            NativeErrorKind::Deadline,
            "guest wall deadline exceeded",
        ));
    }
    Ok(())
}
fn trap(error: wasmtime::Error, state: &InvocationState) -> NativeError {
    if let Err(error) = gate(state) {
        return error;
    }
    if error.downcast_ref::<Trap>() == Some(&Trap::OutOfFuel) {
        NativeError::new(NativeErrorKind::Fuel, "guest exhausted cumulative fuel")
    } else {
        NativeError::new(NativeErrorKind::Trap, error.to_string())
    }
}
fn region(pointer: u32, len: u32, bound: usize) -> Result<Range<usize>, NativeError> {
    let end = pointer
        .checked_add(len)
        .ok_or_else(|| NativeError::new(NativeErrorKind::Abi, "guest pointer addition overflow"))?;
    if pointer == 0 || len == 0 || end as usize > bound {
        return Err(NativeError::new(
            NativeErrorKind::Abi,
            "guest region is null, empty or outside memory",
        ));
    }
    Ok(pointer as usize..end as usize)
}
fn overlaps(left: &Range<usize>, right: &Range<usize>) -> bool {
    left.start < right.end && right.start < left.end
}
fn configure_store(store: &mut Store<InvocationState>) -> Result<(), NativeError> {
    store.limiter(|state| &mut state.limits);
    store
        .set_fuel(EXECUTION_FUEL)
        .map_err(|e| NativeError::new(NativeErrorKind::Budget, e.to_string()))?;
    store.set_epoch_deadline(1);
    store.epoch_deadline_callback(|ctx| {
        Ok(if gate(ctx.data()).is_err() {
            UpdateDeadline::Interrupt
        } else {
            UpdateDeadline::Continue(1)
        })
    });
    Ok(())
}
fn execute(
    engine: &Engine,
    prepared: &Prepared,
    job: &mut TaskJob,
    shutdown: &Arc<AtomicBool>,
    staging: Arc<AtomicUsize>,
    queue: Duration,
) -> Result<NativeOutput, NativeError> {
    let spec = callable(&job.verified, job.entry)?;
    let limits = StoreLimitsBuilder::new()
        .memory_size(32 * 1024 * 1024)
        .table_elements(4096)
        .instances(1)
        .memories(1)
        .tables(1)
        .build();
    job.completion.executing.store(true, Ordering::Release);
    let _execution_guard = ExecutionGuard(job.completion.clone());
    let mut store = Store::new(
        engine,
        InvocationState {
            limits,
            completion: job.completion.clone(),
            shutdown: shutdown.clone(),
            deadline: Instant::now() + EXECUTION_DEADLINE,
        },
    );
    configure_store(&mut store)?;
    let instantiate_at = Instant::now();
    let instance = Instance::new(
        &mut store,
        &prepared
            .module
            .as_ref()
            .expect("task preparations retain module")
            .module,
        &[],
    )
    .map_err(|e| trap(e, store.data()))?;
    let instantiation = instantiate_at.elapsed();
    let memory = instance
        .get_memory(&mut store, "memory")
        .ok_or_else(|| NativeError::new(NativeErrorKind::Abi, "missing memory"))?;
    let version = instance
        .get_typed_func::<(), i32>(&mut store, "cell_abi_version")
        .map_err(|e| trap(e, store.data()))?;
    let alloc = instance
        .get_typed_func::<i32, i32>(&mut store, "cell_alloc")
        .map_err(|e| trap(e, store.data()))?;
    let invoke = instance
        .get_typed_func::<(i32, i32, i32, i32), i32>(&mut store, "cell_invoke")
        .map_err(|e| trap(e, store.data()))?;
    // Version, both allocations and invoke share these exact fuel/deadline values.
    let started = Instant::now();
    store.data_mut().deadline = started + EXECUTION_DEADLINE;
    gate(store.data())?;
    if version
        .call(&mut store, ())
        .map_err(|e| trap(e, store.data()))?
        != 1
    {
        return Err(NativeError::new(
            NativeErrorKind::Abi,
            "guest ABI version differs from frozen profile",
        ));
    }
    gate(store.data())?;
    let len = u32::try_from(job.request.len()).map_err(|_| {
        NativeError::new(NativeErrorKind::Budget, "request length exceeds memory32")
    })?;
    let ptr = alloc
        .call(&mut store, len as i32)
        .map_err(|e| trap(e, store.data()))? as u32;
    gate(store.data())?;
    let meta = alloc
        .call(&mut store, 8)
        .map_err(|e| trap(e, store.data()))? as u32;
    gate(store.data())?;
    let request = region(ptr, len, memory.data_size(&store))?;
    let metadata = region(meta, 8, memory.data_size(&store))?;
    if overlaps(&request, &metadata) {
        return Err(NativeError::new(
            NativeErrorKind::Abi,
            "allocator returned overlapping request and metadata",
        ));
    }
    memory
        .write(&mut store, request.start, &job.request)
        .map_err(|e| NativeError::new(NativeErrorKind::Abi, e.to_string()))?;
    memory
        .write(&mut store, metadata.start, &[0; 8])
        .map_err(|e| NativeError::new(NativeErrorKind::Abi, e.to_string()))?;
    let status = invoke
        .call(
            &mut store,
            (job.entry as i32, ptr as i32, len as i32, meta as i32),
        )
        .map_err(|e| trap(e, store.data()))?;
    gate(store.data())?;
    if status != 0 && status != 1 {
        return Err(NativeError::new(
            NativeErrorKind::Abi,
            "guest returned an undefined status",
        ));
    }
    // Reborrow the current memory after all guest calls, including memory.grow.
    let memory = memory.data(&store);
    let descriptor = &memory[metadata];
    let output_ptr = u32::from_le_bytes(descriptor[..4].try_into().unwrap());
    let output_len = u32::from_le_bytes(descriptor[4..].try_into().unwrap());
    let typed = job.typed_staging.is_some();
    let response_limit = if typed {
        cell_blueprint_function::typed::wire::WireLimits::default().response_bytes
    } else {
        wire::WireLimits::default().response_bytes
    };
    if output_len as usize > response_limit {
        return Err(NativeError::new(
            NativeErrorKind::Budget,
            "response exceeds scalar wire limit",
        ));
    }
    let response = region(output_ptr, output_len, memory.len())?;
    if overlaps(&response, &request) || overlaps(&response, &(meta as usize..meta as usize + 8)) {
        return Err(NativeError::new(
            NativeErrorKind::Abi,
            "response aliases request or metadata",
        ));
    }
    // Reserve raw staging plus conservative decoded map/string overhead before copy.
    let permit = if let Some(counter) = &job.typed_staging {
        StagingPermit::reserve_limited(
            counter.clone(),
            cell_blueprint_function::typed::wire::HOST_STAGING_BYTES,
            64 * 1024 * 1024,
        )?
    } else {
        StagingPermit::reserve(
            staging,
            (output_len as usize)
                .saturating_mul(4)
                .saturating_add(16 * 1024),
        )?
    };
    let bytes = memory[response].to_vec();
    let execution = started.elapsed();
    let fuel_consumed = EXECUTION_FUEL - store.get_fuel().unwrap_or(0);
    // Both profiles retain the original fuel/deadline/cancellation state. This
    // consumes Store and frees guest memory before allocating decoded values.
    let state = store.into_data();
    let validation_at = Instant::now();
    let (outputs, typed_outputs) = if typed {
        let output = cell_blueprint_function::typed::wire::decode_response(
            &job.verified.section().library,
            spec,
            status,
            &bytes,
            Default::default(),
        );
        let output = match output {
            Ok(output) => Some(output),
            Err(error)
                if job.raw_business_candidate
                    && status == 1
                    && error.kind() == NodeErrorKind::Business =>
            {
                None
            }
            Err(error) => return Err(NativeError::wire(error)),
        };
        (OwnedOutputs::default(), output)
    } else {
        (
            match wire::decode_response(spec, status, &bytes, wire::WireLimits::default()) {
                Ok(output) => output,
                Err(error)
                    if job.raw_business_candidate
                        && status == 1
                        && error.kind() == NodeErrorKind::Business =>
                {
                    OwnedOutputs::default()
                }
                Err(error) => return Err(NativeError::wire(error)),
            },
            None,
        )
    };
    gate(&state)?;
    Ok(NativeOutput {
        module_digest: job.verified.digest().into(),
        outputs,
        typed_outputs,
        wire: bytes,
        timings: NativeTimings {
            queue,
            preparation: prepared.info.elapsed,
            preparation_queue: prepared.info.queue,
            compilation_or_lookup: prepared.info.compilation_or_lookup,
            instantiation,
            execution,
            validation: validation_at.elapsed(),
            cache_hit: prepared.info.cache_hit,
            fuel_consumed,
        },
        status,
        _call_lease: job.call_lease.take(),
        _staging: permit,
    })
}

#[cfg(test)]
mod tests;
