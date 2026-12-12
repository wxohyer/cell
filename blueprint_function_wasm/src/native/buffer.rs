//! Per-call buffer transport; no runtime authority or persistent payload store.
use super::*;
use cell_blueprint_function::buffer::{CompletedOutputs, HostCall};
use wasmtime::{Caller, Linker, Memory};

pub const BUFFER_EXECUTION_FUEL: u64 = 200_000_000;
#[derive(Clone, Debug, Default)]
pub struct NativeBufferStats {
    pub output_capacity_bytes: usize,
    pub host_calls: usize,
    pub copied_bytes: usize,
    pub peak_memory_bytes: usize,
}
#[derive(Clone, Debug, Default)]
pub struct NativeBufferTransportStats {
    pub input_bytes: usize,
    pub output_bytes: usize,
}
const TRANSPORT_BYTES: usize = 32 * 1024 * 1024;
struct TransportBudget {
    counter: Arc<AtomicUsize>,
    bytes: usize,
}
impl TransportBudget {
    fn new(counter: Arc<AtomicUsize>) -> Self {
        Self { counter, bytes: 0 }
    }
    fn grow(&mut self, bytes: usize) -> Result<(), NativeError> {
        self.counter
            .try_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                old.checked_add(bytes).filter(|n| *n <= TRANSPORT_BYTES)
            })
            .map_err(|_| {
                NativeError::new(
                    NativeErrorKind::Budget,
                    "aggregate buffer transport exhausted",
                )
            })?;
        self.bytes += bytes;
        Ok(())
    }
}
impl Drop for TransportBudget {
    fn drop(&mut self) {
        self.counter.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
pub struct NativeBufferOutput {
    pub module_digest: String,
    outputs: CompletedOutputs,
    control: Vec<u8>,
    #[cfg(all(unix, feature = "native-process-profiles"))]
    status: i32,
    pub timings: NativeTimings,
    pub stats: NativeBufferStats,
    // The app's physical copy reservations survive until transport data drops.
    _output_lease: Box<dyn Send>,
    _output_budget: TransportBudget,
}
impl NativeBufferOutput {
    #[cfg(all(unix, feature = "native-process-profiles"))]
    pub(crate) fn candidate_status(&self) -> i32 {
        self.status
    }
    pub fn outputs(&self) -> &CompletedOutputs {
        &self.outputs
    }
    pub fn control(&self) -> &[u8] {
        &self.control
    }
}
impl fmt::Debug for NativeBufferOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeBufferOutput")
            .field("module_digest", &self.module_digest)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}
struct ExitReceipt(Arc<CompletionNotification>);
impl Drop for ExitReceipt {
    fn drop(&mut self) {
        self.0.mark_ready();
    }
}
pub struct NativeBufferTask {
    completion: Arc<Completion<NativeBufferOutput>>,
    exited: Arc<CompletionNotification>,
}
impl NativeBufferTask {
    pub fn set_completion_waker(&self, wake: Option<NativeCompletionWaker>) {
        self.exited.set_waker(wake);
    }
    /// No terminal receipt until the actual Store and job have retired.
    pub fn try_recv(&self) -> Option<Result<NativeBufferOutput, NativeError>> {
        if self.exited.is_ready() {
            self.completion.take()
        } else {
            None
        }
    }
    pub fn cancel(&self) {
        self.completion.cancel();
    }
    pub fn is_finished(&self) -> bool {
        self.exited.is_ready() && self.completion.terminal()
    }
    pub fn is_running(&self) -> bool {
        self.completion.executing.load(Ordering::Acquire)
    }
}
impl Drop for NativeBufferTask {
    fn drop(&mut self) {
        self.cancel();
    }
}
pub(super) struct BufferJob {
    verified: Arc<ValidatedModule>,
    entry: u32,
    host: Option<HostCall>,
    pub(super) completion: Arc<Completion<NativeBufferOutput>>,
    admitted: Instant,
    _input_budget: TransportBudget,
    output_counter: Arc<AtomicUsize>,
    _execution_lease: Option<Box<dyn Send>>,
    output_lease: Option<Box<dyn Send>>,
    raw_business_candidate: bool,
    // Must drop last: all input and reservation fields retire before receipt.
    _receipt: ExitReceipt,
}
impl QueuedJob for BufferJob {
    fn id(&self) -> usize {
        Arc::as_ptr(&self.completion) as usize
    }
}
impl NativeBackend {
    pub fn buffer_transport_stats(&self) -> NativeBufferTransportStats {
        NativeBufferTransportStats {
            input_bytes: self.inner.buffer_inputs.load(Ordering::Acquire),
            output_bytes: self.inner.buffer_outputs.load(Ordering::Acquire),
        }
    }
    pub fn submit_buffer(
        &self,
        verified: Arc<ValidatedModule>,
        entry: u32,
        host: HostCall,
        execution_lease: Box<dyn Send>,
        output_lease: Box<dyn Send>,
    ) -> Result<NativeBufferTask, NativeError> {
        self.submit_buffer_mode(verified, entry, host, execution_lease, output_lease, false)
    }
    #[cfg(all(unix, feature = "native-process-profiles"))]
    pub(crate) fn submit_child_buffer_candidate(
        &self,
        verified: Arc<ValidatedModule>,
        entry: u32,
        host: HostCall,
    ) -> Result<NativeBufferTask, NativeError> {
        self.submit_buffer_mode(verified, entry, host, Box::new(()), Box::new(()), true)
    }
    fn submit_buffer_mode(
        &self,
        verified: Arc<ValidatedModule>,
        entry: u32,
        host: HostCall,
        execution_lease: Box<dyn Send>,
        output_lease: Box<dyn Send>,
        raw_business_candidate: bool,
    ) -> Result<NativeBufferTask, NativeError> {
        self.check_open()?;
        if verified.section().profile != crate::section::BUFFER_PROFILE
            || host.spec() != callable(&verified, entry)?
        {
            return Err(NativeError::new(
                NativeErrorKind::Abi,
                "buffer profile or exact frozen spec differs",
            ));
        }
        let input_capacity = host
            .inputs()
            .values()
            .try_fold(host.limits().control_bytes, |sum, bytes| {
                sum.checked_add(bytes.capacity())
            })
            .ok_or_else(|| {
                NativeError::new(NativeErrorKind::Budget, "input transport capacity overflow")
            })?;
        let mut input_budget = TransportBudget::new(self.inner.buffer_inputs.clone());
        input_budget.grow(input_capacity)?;
        let completion = Arc::new(Completion::new());
        let exited = Arc::new(CompletionNotification::new());
        register(&self.inner.buffer_controls, &completion);
        completion.bind_queue(&self.inner.tasks);
        self.inner.tasks.push(Work::Buffer(BufferJob {
            verified,
            entry,
            host: Some(host),
            completion: completion.clone(),
            admitted: Instant::now(),
            _input_budget: input_budget,
            output_counter: self.inner.buffer_outputs.clone(),
            _execution_lease: Some(execution_lease),
            output_lease: Some(output_lease),
            raw_business_candidate,
            _receipt: ExitReceipt(exited.clone()),
        }))?;
        Ok(NativeBufferTask { completion, exited })
    }
}
pub(super) fn run_job(
    engine: &Engine,
    preparations: &Arc<PendingQueue<PreparationJob>>,
    cache: &Arc<Mutex<ModuleCache>>,
    shutdown: &Arc<AtomicBool>,
    mut job: BufferJob,
) {
    if shutdown.load(Ordering::Acquire) || job.completion.terminal() {
        job.completion.cancel();
        return;
    }
    let queued = job.admitted.elapsed();
    let completion = Arc::new(Completion::new());
    let admitted = Instant::now();
    let deadline = admitted + PREPARATION_DEADLINE;
    let result = request_preparation(
        preparations,
        cache,
        PreparationJob {
            keep_module: true,
            verified: job.verified.clone(),
            completion: completion.clone(),
            admitted,
            deadline,
        },
    )
    .and_then(|()| {
        loop {
            if shutdown.load(Ordering::Acquire) || job.completion.cancelled.load(Ordering::Acquire)
            {
                completion.cancel();
                break Err(NativeError::new(
                    NativeErrorKind::Cancelled,
                    "buffer cancelled during preparation",
                ));
            }
            if Instant::now() >= deadline {
                completion.cancel();
                break Err(NativeError::new(
                    NativeErrorKind::PreparationDeadline,
                    "buffer preparation deadline",
                ));
            }
            if let Some(result) = completion.take() {
                break result;
            }
            thread::sleep(Duration::from_millis(1));
        }
    })
    .and_then(|prepared| execute_buffer(engine, &prepared, &mut job, shutdown, queued));
    job.completion.finish(result);
}
struct State {
    host: HostCall,
    limits: StoreLimits,
    completion: Arc<Completion<NativeBufferOutput>>,
    shutdown: Arc<AtomicBool>,
    deadline: Instant,
    fault: Option<NativeError>,
    completed: Option<Result<CompletedOutputs, NativeError>>,
    complete_status: Option<i32>,
    control: Vec<u8>,
    stats: NativeBufferStats,
    output_budget: TransportBudget,
}
fn state_gate(s: &State) -> Result<(), NativeError> {
    if s.shutdown.load(Ordering::Acquire) || s.completion.cancelled.load(Ordering::Acquire) {
        return Err(NativeError::new(
            NativeErrorKind::Cancelled,
            "buffer cancelled",
        ));
    }
    if Instant::now() >= s.deadline {
        return Err(NativeError::new(
            NativeErrorKind::Deadline,
            "buffer guest wall deadline exceeded",
        ));
    }
    if let Some(fault) = &s.fault {
        return Err(fault.clone());
    }
    Ok(())
}
fn call_gate(s: &mut State, bytes: usize) -> Result<(), NativeError> {
    state_gate(s)?;
    if s.completed.is_some() {
        return Err(NativeError::new(
            NativeErrorKind::Abi,
            "buffer operation after complete",
        ));
    }
    s.stats.host_calls = s
        .stats
        .host_calls
        .checked_add(1)
        .ok_or_else(|| NativeError::new(NativeErrorKind::Budget, "host calls overflow"))?;
    s.stats.copied_bytes =
        s.stats.copied_bytes.checked_add(bytes).ok_or_else(|| {
            NativeError::new(NativeErrorKind::Budget, "processing bytes overflow")
        })?;
    if s.stats.host_calls > s.host.limits().host_calls
        || s.stats.copied_bytes > s.host.limits().processing_bytes
    {
        return Err(NativeError::new(
            NativeErrorKind::Budget,
            "buffer host-call/processing budget",
        ));
    }
    Ok(())
}
fn nonnegative(n: i32) -> Result<usize, NativeError> {
    usize::try_from(n)
        .map_err(|_| NativeError::new(NativeErrorKind::Abi, "negative buffer ABI integer"))
}
fn memory(c: &mut Caller<'_, State>) -> Result<Memory, NativeError> {
    c.get_export("memory")
        .and_then(|e| e.into_memory())
        .ok_or_else(|| NativeError::new(NativeErrorKind::Abi, "buffer memory missing"))
}
fn range(ptr: i32, len: usize, bound: usize) -> Result<Range<usize>, NativeError> {
    if len == 0 {
        return Ok(0..0);
    }
    let ptr = nonnegative(ptr)?;
    let end = ptr
        .checked_add(len)
        .filter(|e| *e <= bound && *e <= u32::MAX as usize)
        .ok_or_else(|| {
            NativeError::new(NativeErrorKind::Abi, "buffer memory region out of bounds")
        })?;
    Ok(ptr..end)
}
fn host_return(c: &mut Caller<'_, State>, result: Result<i32, NativeError>) -> i32 {
    match result {
        Ok(v) => v,
        Err(e) => {
            if c.data().fault.is_none() {
                c.data_mut().fault = Some(e);
            }
            -1
        }
    }
}
fn link(linker: &mut Linker<State>) -> Result<(), NativeError> {
    let module = crate::section::BUFFER_PROFILE;
    linker
        .func_wrap(module, "control_len", |mut c: Caller<'_, State>| {
            let r = (|| {
                call_gate(c.data_mut(), 0)?;
                c.data_mut()
                    .host
                    .control_len()
                    .map(|n| n as i32)
                    .map_err(buffer_error)
            })();
            host_return(&mut c, r)
        })
        .map_err(link_error)?;
    linker
        .func_wrap(
            module,
            "control_read",
            |mut c: Caller<'_, State>, ptr: i32, capacity: i32| {
                let r = (|| {
                    let capacity = nonnegative(capacity)?;
                    let len = c.data().host.control().len();
                    if capacity < len || capacity > c.data().host.limits().control_bytes {
                        return Err(NativeError::new(
                            NativeErrorKind::Abi,
                            "control capacity invalid",
                        ));
                    }
                    call_gate(c.data_mut(), len)?;
                    let m = memory(&mut c)?;
                    let region = range(ptr, len, m.data_size(&c))?;
                    let (data, state) = m.data_and_store_mut(&mut c);
                    state
                        .host
                        .read_control(&mut data[region])
                        .map(|n| n as i32)
                        .map_err(buffer_error)
                })();
                host_return(&mut c, r)
            },
        )
        .map_err(link_error)?;
    linker
        .func_wrap(
            module,
            "input_len",
            |mut c: Caller<'_, State>, slot: i32| {
                let r = (|| {
                    call_gate(c.data_mut(), 0)?;
                    let slot = nonnegative(slot)? as u32;
                    c.data_mut()
                        .host
                        .input_len(slot)
                        .map(|n| n as i32)
                        .map_err(buffer_error)
                })();
                host_return(&mut c, r)
            },
        )
        .map_err(link_error)?;
    linker
        .func_wrap(
            module,
            "input_read",
            |mut c: Caller<'_, State>, slot: i32, offset: i32, ptr: i32, length: i32| {
                let r = (|| {
                    let slot = nonnegative(slot)? as u32;
                    let offset = nonnegative(offset)?;
                    let length = nonnegative(length)?;
                    if length > c.data().host.limits().chunk_bytes {
                        return Err(NativeError::new(
                            NativeErrorKind::Budget,
                            "input chunk budget",
                        ));
                    }
                    call_gate(c.data_mut(), length)?;
                    let m = memory(&mut c)?;
                    let region = range(ptr, length, m.data_size(&c))?;
                    let (data, state) = m.data_and_store_mut(&mut c);
                    state
                        .host
                        .read_input(slot, offset, &mut data[region])
                        .map(|n| n as i32)
                        .map_err(buffer_error)
                })();
                host_return(&mut c, r)
            },
        )
        .map_err(link_error)?;
    linker
        .func_wrap(
            module,
            "output_create",
            |mut c: Caller<'_, State>, capacity: i32| {
                let r = (|| {
                    let n = nonnegative(capacity)?;
                    call_gate(c.data_mut(), 0)?;
                    c.data_mut().output_budget.grow(n)?;
                    c.data_mut()
                        .host
                        .create_output(n)
                        .map(|v| v as i32)
                        .map_err(buffer_error)
                })();
                host_return(&mut c, r)
            },
        )
        .map_err(link_error)?;
    linker
        .func_wrap(
            module,
            "output_write",
            |mut c: Caller<'_, State>, slot: i32, ptr: i32, length: i32| {
                let r = (|| {
                    let slot = nonnegative(slot)? as u32;
                    let length = nonnegative(length)?;
                    if length > c.data().host.limits().chunk_bytes {
                        return Err(NativeError::new(
                            NativeErrorKind::Budget,
                            "output chunk budget",
                        ));
                    }
                    call_gate(c.data_mut(), length)?;
                    let m = memory(&mut c)?;
                    let region = range(ptr, length, m.data_size(&c))?;
                    let (data, state) = m.data_and_store_mut(&mut c);
                    state
                        .host
                        .write_output(slot, &data[region])
                        .map(|()| 0)
                        .map_err(buffer_error)
                })();
                host_return(&mut c, r)
            },
        )
        .map_err(link_error)?;
    linker
        .func_wrap(
            module,
            "output_seal",
            |mut c: Caller<'_, State>, slot: i32| {
                let r = (|| {
                    let slot = nonnegative(slot)? as u32;
                    call_gate(c.data_mut(), 0)?;
                    c.data_mut()
                        .host
                        .seal_output(slot)
                        .map(|()| 0)
                        .map_err(buffer_error)
                })();
                host_return(&mut c, r)
            },
        )
        .map_err(link_error)?;
    linker
        .func_wrap(
            module,
            "complete",
            |mut c: Caller<'_, State>, status: i32, ptr: i32, length: i32| {
                let r = (|| {
                    let length = nonnegative(length)?;
                    if length > c.data().host.limits().control_bytes || c.data().completed.is_some()
                    {
                        return Err(NativeError::new(
                            NativeErrorKind::Abi,
                            "duplicate/oversized buffer complete",
                        ));
                    }
                    call_gate(c.data_mut(), length)?;
                    let m = memory(&mut c)?;
                    let region = range(ptr, length, m.data_size(&c))?;
                    let (data, state) = m.data_and_store_mut(&mut c);
                    let outputs = state
                        .host
                        .complete(status, &data[region.clone()])
                        .map_err(buffer_error);
                    if outputs
                        .as_ref()
                        .is_err_and(|e| e.kind != NativeErrorKind::Business)
                    {
                        return Err(outputs.err().unwrap());
                    }
                    state.output_budget.grow(length)?;
                    state.control = data[region].to_vec();
                    state.completed = Some(outputs);
                    state.complete_status = Some(status);
                    Ok(0)
                })();
                host_return(&mut c, r)
            },
        )
        .map_err(link_error)?;
    Ok(())
}
fn buffer_error(error: NodeError) -> NativeError {
    let budget = error.kind() == NodeErrorKind::BudgetExceeded;
    let mut result = NativeError::wire(error);
    if budget {
        result.kind = NativeErrorKind::Budget;
    }
    result
}
fn link_error(e: wasmtime::Error) -> NativeError {
    NativeError::new(NativeErrorKind::Abi, e.to_string())
}
fn trap_buffer(e: wasmtime::Error, s: &State) -> NativeError {
    if let Err(e) = state_gate(s) {
        return e;
    }
    if e.downcast_ref::<Trap>() == Some(&Trap::OutOfFuel) {
        NativeError::new(NativeErrorKind::Fuel, "buffer cumulative fuel exhausted")
    } else {
        NativeError::new(NativeErrorKind::Trap, e.to_string())
    }
}
struct Running(Arc<Completion<NativeBufferOutput>>);
impl Drop for Running {
    fn drop(&mut self) {
        self.0.executing.store(false, Ordering::Release);
    }
}
fn execute_buffer(
    engine: &Engine,
    prepared: &Prepared,
    job: &mut BufferJob,
    shutdown: &Arc<AtomicBool>,
    queue: Duration,
) -> Result<NativeBufferOutput, NativeError> {
    job.completion.executing.store(true, Ordering::Release);
    let _running = Running(job.completion.clone());
    let mut store = Store::new(
        engine,
        State {
            host: job.host.take().unwrap(),
            limits: StoreLimitsBuilder::new()
                .memory_size(32 * 1024 * 1024)
                .table_elements(4096)
                .instances(1)
                .memories(1)
                .tables(1)
                .build(),
            completion: job.completion.clone(),
            shutdown: shutdown.clone(),
            deadline: Instant::now() + EXECUTION_DEADLINE,
            fault: None,
            completed: None,
            complete_status: None,
            control: Vec::new(),
            stats: NativeBufferStats::default(),
            output_budget: TransportBudget::new(job.output_counter.clone()),
        },
    );
    store.limiter(|s| &mut s.limits);
    store.set_fuel(BUFFER_EXECUTION_FUEL).map_err(link_error)?;
    store.set_epoch_deadline(1);
    store.epoch_deadline_callback(|ctx| {
        Ok(if state_gate(ctx.data()).is_err() {
            UpdateDeadline::Interrupt
        } else {
            UpdateDeadline::Continue(1)
        })
    });
    let mut linker = Linker::new(engine);
    link(&mut linker)?;
    let at = Instant::now();
    let instance = linker
        .instantiate(&mut store, &prepared.module.as_ref().unwrap().module)
        .map_err(|e| trap_buffer(e, store.data()))?;
    let instantiation = at.elapsed();
    let version = instance
        .get_typed_func::<(), i32>(&mut store, "cell_buffer_abi_version")
        .map_err(link_error)?;
    let invoke = instance
        .get_typed_func::<i32, i32>(&mut store, "cell_buffer_invoke")
        .map_err(link_error)?;
    let at = Instant::now();
    state_gate(store.data())?;
    if version
        .call(&mut store, ())
        .map_err(|e| trap_buffer(e, store.data()))?
        != 1
    {
        return Err(NativeError::new(
            NativeErrorKind::Abi,
            "buffer ABI version differs",
        ));
    }
    let status = invoke
        .call(&mut store, job.entry as i32)
        .map_err(|e| trap_buffer(e, store.data()))?;
    let execution = at.elapsed();
    state_gate(store.data())?;
    if store.data().complete_status != Some(status) {
        return Err(NativeError::new(
            NativeErrorKind::Abi,
            "invoke status differs from completed control",
        ));
    }
    let memory = instance.get_memory(&mut store, "memory").unwrap();
    store.data_mut().stats.peak_memory_bytes = memory.data_size(&store);
    let fuel_consumed = BUFFER_EXECUTION_FUEL.saturating_sub(store.get_fuel().unwrap_or(0));
    let mut state = store.into_data();
    state.stats.output_capacity_bytes = state.host.observation().2;
    let outputs =
        match state.completed.take().ok_or_else(|| {
            NativeError::new(NativeErrorKind::Abi, "buffer guest did not complete")
        })? {
            Ok(outputs) => outputs,
            Err(error)
                if job.raw_business_candidate
                    && status == 1
                    && error.kind == NativeErrorKind::Business =>
            {
                CompletedOutputs::default()
            }
            Err(error) => return Err(error),
        };
    Ok(NativeBufferOutput {
        module_digest: job.verified.digest().into(),
        outputs,
        control: state.control,
        #[cfg(all(unix, feature = "native-process-profiles"))]
        status,
        timings: NativeTimings {
            queue,
            preparation: prepared.info.elapsed,
            preparation_queue: prepared.info.queue,
            compilation_or_lookup: prepared.info.compilation_or_lookup,
            instantiation,
            execution,
            cache_hit: prepared.info.cache_hit,
            fuel_consumed,
            ..Default::default()
        },
        stats: state.stats,
        _output_lease: job.output_lease.take().unwrap(),
        _output_budget: state.output_budget,
    })
}

#[cfg(test)]
#[path = "../../tests/support/buffer_faults.rs"]
mod buffer_faults;
#[cfg(test)]
mod tests {
    use super::*;
    use cell_blueprint_function::buffer::{BufferLimits, CallArguments};
    #[test]
    fn buffer_wall_deadline_interrupts_real_guest_with_fuel_remaining() {
        let engine = engine().unwrap();
        let verified = buffer_faults::module("ok");
        let module = Module::new(&engine, verified.bytes().as_ref()).unwrap();
        let host = HostCall::prepare(
            &verified.section().library.functions[0],
            CallArguments::default(),
            BufferLimits::default(),
        )
        .unwrap();
        let mut store = Store::new(
            &engine,
            State {
                host,
                limits: StoreLimitsBuilder::new()
                    .memory_size(32 * 1024 * 1024)
                    .build(),
                completion: Arc::new(Completion::new()),
                shutdown: Arc::new(AtomicBool::new(false)),
                deadline: Instant::now() + EXECUTION_DEADLINE,
                fault: None,
                completed: None,
                complete_status: None,
                control: Vec::new(),
                stats: NativeBufferStats::default(),
                output_budget: TransportBudget::new(Arc::new(AtomicUsize::new(0))),
            },
        );
        store.set_fuel(BUFFER_EXECUTION_FUEL).unwrap();
        store.set_epoch_deadline(1);
        store.epoch_deadline_callback(|ctx| {
            Ok(if state_gate(ctx.data()).is_err() {
                UpdateDeadline::Interrupt
            } else {
                UpdateDeadline::Continue(1)
            })
        });
        let mut linker = Linker::new(&engine);
        link(&mut linker).unwrap();
        let instance = linker.instantiate(&mut store, &module).unwrap();
        let version = instance
            .get_typed_func::<(), i32>(&mut store, "cell_buffer_abi_version")
            .unwrap();
        store.data_mut().deadline = Instant::now();
        store.set_epoch_deadline(0);
        let error = version.call(&mut store, ()).unwrap_err();
        assert_eq!(
            trap_buffer(error, store.data()).kind,
            NativeErrorKind::Deadline
        );
        assert!(store.get_fuel().unwrap() > 0);
    }
}
