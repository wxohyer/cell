//! Device-local sharing through the formal pool. Pipeline driver sizes are unknown.
use super::{TraceAbi, tracer::TraceTransportSpecialization};
use crate::core::device_resources::DeviceResources;
use crate::core::shared_gpu_pool::{SharedGpuCreation, SharedGpuStage};
use crate::core::{
    resource_budget::{
        ConsumerBudgetLimits, ConsumerKind, ConsumerLease, DeviceBudget, DeviceBudgetLimits,
        PhysicalKey, ResourceBudgetError, ResourceClass, ResourceInfo,
    },
    shared_gpu_pool::{
        PoolValue, SharedGpuAcquire, SharedGpuPool, SharedGpuPoolStats, SharedGpuResource,
        SharedGpuWaiting,
    },
};
use sha2::{Digest, Sha256};
use std::{
    fmt::Write,
    mem::{size_of, size_of_val},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

mod cpu_metadata;

const TRACE_PIPELINE_KEY_COUNT: usize = 26;
const DISPLAY_PIPELINE_KEY_COUNT: usize = 1;

pub(super) struct TracePipeline {
    pub layout: wgpu::BindGroupLayout,
    pub pipeline: wgpu::ComputePipeline,
    pub pack_layout: wgpu::BindGroupLayout,
    pub pack_pipeline: wgpu::ComputePipeline,
    pub validation_pipeline: wgpu::ComputePipeline,
}
pub(super) struct DisplayPipeline {
    pub shader: wgpu::ShaderModule,
    pub layout: wgpu::BindGroupLayout,
    pub pipeline_layout: wgpu::PipelineLayout,
}
pub(super) struct PipelineCache {
    trace: SharedGpuPool<TracePipeline>,
    display: SharedGpuPool<DisplayPipeline>,
    trace_keys: [PhysicalKey; TRACE_PIPELINE_KEY_COUNT],
    display_key: PhysicalKey,
    preparations: Mutex<[Weak<PipelinePreparationState>; TRACE_PIPELINE_KEY_COUNT]>,
    compile_queue: Mutex<PipelinePreparationQueue<PreparationTask>>,
}
/// Committed pool creations/hits, not driver compilation time or GPU byte sizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TracePipelinePoolStats {
    pub trace: SharedGpuPoolStats,
    pub display: SharedGpuPoolStats,
}
fn key(family: u8, source: &str) -> PhysicalKey {
    let mut representation = [0; 32];
    let tag = b"cell.pathtrace.pipeline.v2";
    representation[..tag.len()].copy_from_slice(tag);
    representation[31] = family;
    PhysicalKey {
        digest: Sha256::digest(source.as_bytes()).into(),
        representation,
    }
}
fn trace_key(family: u8, source: &str, advanced_surface: bool) -> PhysicalKey {
    let mut value = key(family, source);
    // 固定 entry 同时拥有采样、展示与校验管线；任一源变化都必须失效。
    let mut digest = Sha256::new();
    digest.update((source.len() as u64).to_le_bytes());
    digest.update(source.as_bytes());
    digest.update(super::PRESENTATION_PACK_SOURCE.as_bytes());
    digest.update((super::VALIDATION_SOURCE.len() as u64).to_le_bytes());
    digest.update(super::VALIDATION_SOURCE.as_bytes());
    value.digest = digest.finalize().into();
    // The family retains the existing ABI/transport/entry identity. Capability
    // has its own byte so the same source never aliases distinct static constants.
    value.representation[30] = u8::from(advanced_surface);
    value
}
fn info() -> ResourceInfo {
    // Unknown opaque backend storage, exactly as the static-renderer auxiliary pool.
    ResourceInfo {
        class: ResourceClass::PipelineAuxiliary,
        bytes: 0,
    }
}
impl PipelineCache {
    // Retain the budget only, never DeviceResources or another service owner.
    // Twenty trace capabilities and one display key bound the cache without a second LRU.
    pub fn new(budget: DeviceBudget) -> Self {
        Self {
            trace: SharedGpuPool::new(budget.clone()),
            display: SharedGpuPool::new(budget),
            trace_keys: std::array::from_fn(|index| {
                if index >= 20 {
                    return trace_key(
                        11 + (index as u8 - 20) % 3,
                        super::interactive_integrator_source(),
                        index >= 23,
                    );
                }
                let advanced_surface = index >= 10;
                let (family, source) = match index % 10 {
                    0 => (0, super::INTEGRATOR_SOURCE),
                    1 => (1, super::INTEGRATOR_SOURCE),
                    2 => (2, super::INTEGRATOR_SOURCE),
                    3 => (3, super::EXTENDED_INTEGRATOR_SOURCE),
                    4 => (4, super::EXTENDED_INTEGRATOR_SOURCE),
                    5 => (5, super::EXTENDED_INTEGRATOR_SOURCE),
                    6 => (7, super::CONTROLLED_R1_COMPACT_SOURCE),
                    7 => (8, super::CONTROLLED_R1_EXTENDED_SOURCE),
                    8 => (9, super::INTEGRATOR_SOURCE),
                    9 => (10, super::EXTENDED_INTEGRATOR_SOURCE),
                    _ => unreachable!("fixed ten transport families"),
                };
                trace_key(family, source, advanced_surface)
            }),
            display_key: key(6, super::RESOLVE_SOURCE),
            preparations: Mutex::new(std::array::from_fn(|_| Weak::new())),
            compile_queue: Mutex::new(PipelinePreparationQueue::new()),
        }
    }
    pub fn stats(&self) -> TracePipelinePoolStats {
        TracePipelinePoolStats {
            trace: self.trace.stats(),
            display: self.display.stats(),
        }
    }
    pub fn trace(
        &self,
        device: &wgpu::Device,
        consumer: &ConsumerLease,
        abi: TraceAbi,
        specialization: TraceTransportSpecialization,
    ) -> Result<SharedGpuAcquire<TracePipeline>, ResourceBudgetError> {
        let index = specialization.key_index(abi);
        log::debug!(
            "Trace pipeline requested: abi={abi:?}, key={index}, transport={specialization:?}, entry={}, constants={:?}, source_bytes={}",
            specialization.entry(),
            specialization.constants(),
            specialization.source(abi).len()
        );
        #[cfg(target_arch = "wasm32")]
        {
            let _ = device;
            return self.trace.acquire_with_cpu_metadata(
                consumer,
                self.trace_keys[index],
                info(),
                || Err::<PoolValue<TracePipeline>, _>(ResourceBudgetError::Busy),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.trace
            .acquire_with_cpu_metadata(consumer, self.trace_keys[index], info(), || {
                let pipeline = create_native_trace_pipeline(device, abi, specialization);
                Ok(PoolValue::with_owned_metadata_upper(pipeline, 0))
            })
    }
    #[cfg(target_arch = "wasm32")]
    pub(super) fn is_trace_ready(
        &self,
        abi: TraceAbi,
        specialization: TraceTransportSpecialization,
    ) -> bool {
        self.trace
            .peek(self.trace_keys[specialization.key_index(abi)])
            .is_some()
    }

    pub(super) fn prepare(
        self: &Arc<Self>,
        domain: &Arc<DeviceResources>,
        abi: TraceAbi,
        specialization: TraceTransportSpecialization,
    ) -> Result<TracePipelinePreparation, String> {
        let consumer = domain
            .budget()
            .register_consumer(
                ConsumerKind::Other,
                ConsumerBudgetLimits {
                    max_working_set_bytes: 0,
                    max_resources: 1,
                },
            )
            .map_err(|e| e.to_string())?;
        let interest = Arc::new(PreparationInterest {
            wanted: AtomicBool::new(true),
            wake: Mutex::new(None),
        });
        let index = specialization.key_index(abi);
        let mut pending = self.preparations.lock().unwrap_or_else(|e| e.into_inner());
        let stage = self
            .trace
            .reserve_staged(&consumer, self.trace_keys[index], info())
            .map_err(|e| e.to_string())?;
        let (state, waiting, ready, task, stage_name) = match stage {
            SharedGpuStage::Resident(ready) => {
                let state = Arc::new(PipelinePreparationState::new());
                state.register(&interest)?;
                state.publish(PreparationStatus::Ready(ready.resource.clone()));
                (state, None, Some(ready), None, "Resident")
            }
            SharedGpuStage::Waiting(waiting) => {
                let state = pending[index]
                    .upgrade()
                    .ok_or("Trace pipeline producer is unavailable")?;
                state.register(&interest)?;
                (state, Some(waiting), None, None, "WaitingJoin")
            }
            SharedGpuStage::Creation(creation) => {
                let state = Arc::new(PipelinePreparationState::new());
                state.register(&interest)?;
                let waiting = match self
                    .trace
                    .reserve_staged(&consumer, self.trace_keys[index], info())
                    .map_err(|e| e.to_string())?
                {
                    SharedGpuStage::Waiting(waiting) => waiting,
                    _ => return Err("Trace pipeline lost its unique producer ticket".into()),
                };
                pending[index] = Arc::downgrade(&state);
                let task = PreparationTask {
                    domain: Arc::downgrade(domain),
                    cache: Arc::downgrade(self),
                    state: state.clone(),
                    creation,
                    abi,
                    specialization,
                };
                (state, Some(waiting), None, Some(task), "Creation")
            }
        };
        drop(pending);
        let owner = TracePipelinePreparation {
            cache: self.clone(),
            state,
            interest,
            waiting,
            ready,
            _consumer: consumer,
            cancelled: false,
            domain_generation: domain.budget().generation(),
            _domain: domain.clone(),
        };
        log::debug!(
            target: "cell_pathtrace_pipeline",
            "CELL_PATHTRACE_PIPELINE {{\"event\":\"Stage\",\"stage\":\"{stage_name}\",\"index\":{index},\"cache\":{},\"state\":{},\"interest\":{},\"domain\":{}}}",
            Arc::as_ptr(self) as usize,
            Arc::as_ptr(&owner.state) as usize,
            Arc::as_ptr(&owner.interest) as usize,
            owner.domain_generation,
        );
        if let Some(task) = task {
            let (start, active_before, head_before, len_before, head_after, len_after) = {
                let mut queue = self.compile_queue.lock().unwrap_or_else(|e| e.into_inner());
                let before = (queue.active, queue.head, queue.len);
                let start = queue.push(task);
                (start, before.0, before.1, before.2, queue.head, queue.len)
            };
            let result_name = match &start {
                Ok(Some(_)) => "Start",
                Ok(None) => "Queued",
                Err(_) => "Full",
            };
            log::debug!(
                target: "cell_pathtrace_pipeline",
                "CELL_PATHTRACE_PIPELINE {{\"event\":\"QueuePush\",\"result\":\"{result_name}\",\"index\":{index},\"cache\":{},\"state\":{},\"domain\":{},\"active_before\":{},\"head_before\":{head_before},\"len_before\":{len_before},\"head_after\":{head_after},\"len_after\":{len_after}}}",
                Arc::as_ptr(self) as usize,
                Arc::as_ptr(&owner.state) as usize,
                owner.domain_generation,
                u8::from(active_before),
            );
            match start {
                Ok(Some(task)) => self.start_preparation_worker(task),
                Ok(None) => {}
                Err(task) => {
                    let state = task.state.clone();
                    drop(task);
                    state.publish(PreparationStatus::Failed(
                        "Trace pipeline compile queue is full".into(),
                    ));
                }
            }
        }
        Ok(owner)
    }

    fn start_preparation_worker(&self, task: PreparationTask) {
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(run_preparation_task(Some(task)));

        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut task = task;
            loop {
                let state = task.state.clone();
                match std::thread::Builder::new()
                    .name("cell-trace-pipeline".into())
                    .spawn(move || pollster::block_on(run_preparation_task(Some(task))))
                {
                    Ok(_) => return,
                    Err(error) => {
                        state.publish(PreparationStatus::Failed(bounded_pipeline_error(&error)))
                    }
                }
                let next = self
                    .compile_queue
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .finish();
                match next {
                    Some(queued) => task = queued,
                    None => return,
                }
            }
        }
    }

    pub fn display(
        &self,
        device: &wgpu::Device,
        consumer: &ConsumerLease,
    ) -> Result<SharedGpuAcquire<DisplayPipeline>, ResourceBudgetError> {
        self.display
            .acquire_with_cpu_metadata(consumer, self.display_key, info(), || {
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("raytrace display"),
                    source: wgpu::ShaderSource::Wgsl(super::RESOLVE_SOURCE.into()),
                });
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("raytrace display layout"),
                    entries: &[
                        buffer_layout(
                            0,
                            wgpu::ShaderStages::FRAGMENT,
                            wgpu::BufferBindingType::Uniform,
                        ),
                        buffer_layout(
                            1,
                            wgpu::ShaderStages::FRAGMENT,
                            wgpu::BufferBindingType::Storage { read_only: true },
                        ),
                    ],
                });
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("raytrace resolve pipeline layout"),
                        bind_group_layouts: &[Some(&layout)],
                        immediate_size: 0,
                    });
                Ok(PoolValue::with_owned_metadata_upper(
                    DisplayPipeline {
                        shader,
                        layout,
                        pipeline_layout,
                    },
                    0,
                ))
            })
    }
}
/// One active detached producer and a fixed bounded queue. The queue never
/// awaits; worker completion always advances after both success and failure.
struct PipelinePreparationQueue<T> {
    active: bool,
    queued: [Option<T>; TRACE_PIPELINE_KEY_COUNT],
    head: usize,
    len: usize,
}
impl<T> PipelinePreparationQueue<T> {
    fn new() -> Self {
        Self {
            active: false,
            queued: std::array::from_fn(|_| None),
            head: 0,
            len: 0,
        }
    }
    fn push(&mut self, task: T) -> Result<Option<T>, T> {
        if !self.active {
            self.active = true;
            return Ok(Some(task));
        }
        if self.len == self.queued.len() {
            return Err(task);
        }
        let index = (self.head + self.len) % self.queued.len();
        self.queued[index] = Some(task);
        self.len += 1;
        Ok(None)
    }
    fn finish(&mut self) -> Option<T> {
        if self.len > 0 {
            let task = self.queued[self.head].take();
            self.head = (self.head + 1) % self.queued.len();
            self.len -= 1;
            return task;
        }
        self.active = false;
        None
    }
}

const MAX_PIPELINE_OBSERVERS: usize = 64;
const PIPELINE_ERROR_BYTES: usize = 4096;
struct PreparationInterest {
    wanted: AtomicBool,
    wake: Mutex<Option<super::job::Wake>>,
}
struct PipelinePreparationState {
    status: Mutex<PreparationStatus>,
    observers: Mutex<[Weak<PreparationInterest>; MAX_PIPELINE_OBSERVERS]>,
}
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
enum PreparationStatus {
    Pending,
    Ready(Arc<SharedGpuResource<TracePipeline>>),
    Failed(String),
    Unwanted,
}
impl PipelinePreparationState {
    fn new() -> Self {
        Self {
            status: Mutex::new(PreparationStatus::Pending),
            observers: Mutex::new(std::array::from_fn(|_| Weak::new())),
        }
    }
    fn register(&self, interest: &Arc<PreparationInterest>) -> Result<(), String> {
        let mut observers = self.observers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(slot) = observers.iter_mut().find(|slot| slot.strong_count() == 0) else {
            return Err("Trace pipeline preparation exceeds64 simultaneous observers".into());
        };
        *slot = Arc::downgrade(interest);
        Ok(())
    }
    fn readers(&self) -> [Option<Arc<PreparationInterest>>; MAX_PIPELINE_OBSERVERS] {
        let observers = self.observers.lock().unwrap_or_else(|e| e.into_inner());
        std::array::from_fn(|i| observers[i].upgrade())
    }
    fn wanted(&self) -> bool {
        self.readers()
            .iter()
            .flatten()
            .any(|v| v.wanted.load(Ordering::Acquire))
    }
    fn publish(&self, next: PreparationStatus) {
        let previous = {
            let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *status, next)
        };
        drop(previous);
        for interest in self.readers().into_iter().flatten() {
            let wake = interest
                .wake
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(wake) = wake {
                wake();
            }
        }
    }
    fn settled(&self) -> bool {
        !matches!(
            *self.status.lock().unwrap_or_else(|e| e.into_inner()),
            PreparationStatus::Pending
        )
    }
}

/// One renderer-only preparation interest. It retains the checked cache key,
/// not the PreparedScene or author parameters. Cancellation only withdraws this
/// interest; the detached backend compilation keeps draining.
pub struct TracePipelinePreparation {
    cache: Arc<PipelineCache>,
    state: Arc<PipelinePreparationState>,
    interest: Arc<PreparationInterest>,
    waiting: Option<SharedGpuWaiting>,
    ready: Option<SharedGpuAcquire<TracePipeline>>,
    _consumer: ConsumerLease,
    cancelled: bool,
    domain_generation: u64,
    // A requester can pass its sole Arc; keep the actual device alive while
    // interested/retiring. The cache contains only weak preparation/task links.
    _domain: Arc<DeviceResources>,
}
impl TracePipelinePreparation {
    pub fn set_waker(&mut self, wake: Option<super::job::Wake>) {
        let previous = {
            let mut slot = self.interest.wake.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *slot, wake.clone())
        };
        drop(previous);
        if self.state.settled() {
            if let Some(wake) = wake {
                wake();
            }
        }
    }
    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.interest.wanted.store(false, Ordering::Release);
        drop(self.ready.take());
        drop(self.waiting.take());
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }
    pub fn is_settled(&self) -> bool {
        self.state.settled()
    }
    pub fn poll(&mut self) -> Result<bool, String> {
        if self
            .ready
            .as_ref()
            .is_some_and(|ready| !ready.lease.is_valid())
        {
            return Err("Trace pipeline preparation device is invalid".into());
        }
        if self.ready.is_some() {
            return Ok(true);
        }
        if self.cancelled {
            return Ok(self.state.settled());
        }
        let resource = {
            let status = self.state.status.lock().unwrap_or_else(|e| e.into_inner());
            match &*status {
                PreparationStatus::Pending => return Ok(false),
                PreparationStatus::Failed(error) => return Err(error.clone()),
                PreparationStatus::Unwanted => {
                    return Err("Trace pipeline preparation was withdrawn".into());
                }
                PreparationStatus::Ready(resource) => resource.clone(),
            }
        };
        if resource.physical_lease().generation() != self.domain_generation
            || !resource.physical_lease().is_valid()
        {
            return Err("Trace pipeline preparation device is invalid".into());
        }
        let waiting = self
            .waiting
            .as_mut()
            .ok_or("Trace preparation lost its reader reservation")?;
        self.ready = Some(
            self.cache
                .trace
                .finish_waiting(waiting)
                .map_err(|e| e.to_string())?,
        );
        drop(self.waiting.take());
        #[cfg(target_arch = "wasm32")]
        if log::log_enabled!(target: "cell_pathtrace_pipeline", log::Level::Debug)
            && let Some(ready) = &self.ready
        {
            let index = self
                .cache
                .trace_keys
                .iter()
                .position(|key| *key == ready.resource.key())
                .map_or(-1, |index| index as isize);
            log::debug!(
                target: "cell_pathtrace_pipeline",
                "CELL_PATHTRACE_PIPELINE {{\"event\":\"ReadyLease\",\"index\":{index},\"cache\":{},\"state\":{},\"interest\":{},\"domain\":{},\"resource\":{}}}",
                Arc::as_ptr(&self.cache) as usize,
                Arc::as_ptr(&self.state) as usize,
                Arc::as_ptr(&self.interest) as usize,
                self.domain_generation,
                Arc::as_ptr(&ready.resource) as usize,
            );
        }
        Ok(true)
    }
    /// Cell-owned control/layout upper for one interest, conservatively charging
    /// its whole shared state and unique detached Rust task. Opaque backend,
    /// executor, allocator, mutex internals and HostWake captures are excluded.
    pub fn cpu_layout_upper_bytes() -> Result<usize, String> {
        let ledger = DeviceBudget::static_registered_cpu_metadata(DeviceBudgetLimits {
            max_physical_bytes: 0,
            max_resources: 1,
            max_consumers: 1,
            max_inflight_frames: 0,
            max_frame_pins: 0,
        })
        .map_err(|e| e.to_string())?
        .owned_heap_upper_bytes;
        let ledger =
            usize::try_from(ledger).map_err(|_| "Trace preparation ledger layout overflow")?;
        let registry =
            crate::core::device_resources::static_one_service_registry_layout::<PipelineCache>()
                .map_err(|e| e.to_string())?
                .service_registry_heap_upper_bytes;
        let registry =
            usize::try_from(registry).map_err(|_| "Trace preparation registry layout overflow")?;
        let entry = SharedGpuPool::<TracePipeline>::static_registered_cpu_metadata(
            1,
            crate::core::shared_gpu_pool::ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(
                0,
            ),
        )
        .map_err(|e| e.to_string())?
        .registered_upper
        .ok_or("Trace preparation entry metadata unknown")?
        .owned_heap_upper_bytes;
        let entry =
            usize::try_from(entry).map_err(|_| "Trace preparation entry layout overflow")?;
        let task = size_of_val(&run_preparation_task(None));
        [
            size_of::<Self>(),
            size_of::<PipelinePreparationState>() + 2 * size_of::<usize>(),
            size_of::<PreparationInterest>() + 2 * size_of::<usize>(),
            PIPELINE_ERROR_BYTES,
            ledger,
            registry,
            entry,
            task,
        ]
        .into_iter()
        .try_fold(0usize, |sum, value| {
            sum.checked_add(value)
                .ok_or("Trace preparation CPU layout overflow".into())
        })
    }
    pub fn retained_cpu_upper_bytes(&self) -> Result<usize, String> {
        Self::cpu_layout_upper_bytes()
    }
}
impl Drop for TracePipelinePreparation {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct PreparationTask {
    domain: Weak<DeviceResources>,
    cache: Weak<PipelineCache>,
    state: Arc<PipelinePreparationState>,
    creation: SharedGpuCreation,
    abi: TraceAbi,
    specialization: TraceTransportSpecialization,
}
async fn run_preparation_task(input: Option<PreparationTask>) {
    let Some(mut task) = input else {
        return;
    };
    let Some(cache) = task.cache.upgrade() else {
        return;
    };
    loop {
        // Exactly one real compile per device domain. Queued tasks hold weak
        // domain/cache handles, never a registry ownership cycle.
        let previous_state = Arc::as_ptr(&task.state) as usize;
        let previous_index = task.specialization.key_index(task.abi);
        #[cfg(target_arch = "wasm32")]
        compile_preparation_task(task).await;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let state = task.state.clone();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                compile_native_preparation_task(task)
            }));
            if result.is_err() {
                state.publish(PreparationStatus::Failed(
                    "Trace pipeline worker panicked".into(),
                ));
            }
        }
        let (next, head_before, len_before, head_after, len_after, active_after) = {
            let mut queue = cache
                .compile_queue
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let before = (queue.head, queue.len);
            let next = queue.finish();
            (
                next,
                before.0,
                before.1,
                queue.head,
                queue.len,
                queue.active,
            )
        };
        log::debug!(
            target: "cell_pathtrace_pipeline",
            "CELL_PATHTRACE_PIPELINE {{\"event\":\"QueueFinish\",\"result\":\"{}\",\"cache\":{},\"previous_state\":{previous_state},\"previous_index\":{previous_index},\"next_state\":{},\"next_index\":{},\"head_before\":{head_before},\"len_before\":{len_before},\"head_after\":{head_after},\"len_after\":{len_after},\"active_after\":{}}}",
            if next.is_some() { "Take" } else { "Idle" },
            Arc::as_ptr(&cache) as usize,
            next.as_ref().map_or(0, |task| Arc::as_ptr(&task.state) as usize),
            next.as_ref().map_or(-1, |task| task.specialization.key_index(task.abi) as isize),
            u8::from(active_after),
        );
        match next {
            Some(value) => task = value,
            None => return,
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn create_native_trace_pipeline(
    device: &wgpu::Device,
    abi: TraceAbi,
    specialization: TraceTransportSpecialization,
) -> TracePipeline {
    let bindings = TraceLayoutBindings::new(abi);
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("raytrace trace layout"),
        entries: bindings.as_slice(),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("raytrace trace pipeline layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("raytrace integrator"),
        source: wgpu::ShaderSource::Wgsl(specialization.source(abi).into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("raytrace trace"),
        layout: Some(&pipeline_layout),
        module: &shader,
        entry_point: Some(specialization.entry()),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants: specialization.constants(),
            ..Default::default()
        },
        cache: None,
    });
    let (pack_layout, pack_pipeline_layout, pack_shader) = pack_pipeline_parts(device);
    let pack_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("raytrace presentation pack"),
        layout: Some(&pack_pipeline_layout),
        module: &pack_shader,
        entry_point: Some("pack_main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let validation_shader = validation_shader(device);
    let validation_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("raytrace validation"),
        layout: Some(&pack_pipeline_layout),
        module: &validation_shader,
        entry_point: Some("validate_main"),
        compilation_options: Default::default(),
        cache: None,
    });
    TracePipeline {
        layout,
        pipeline,
        pack_layout,
        pack_pipeline,
        validation_pipeline,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn compile_native_preparation_task(input: PreparationTask) {
    let PreparationTask {
        domain,
        cache,
        state,
        creation,
        abi,
        specialization,
    } = input;
    let Some((domain, cache)) = domain.upgrade().zip(cache.upgrade()) else {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation device or cache was released".into(),
        ));
        return;
    };
    {
        // Keep a newly arriving observer from joining a ticket we are withdrawing.
        let _pending = cache.preparations.lock().unwrap_or_else(|e| e.into_inner());
        if !state.wanted() {
            drop(creation);
            state.publish(PreparationStatus::Unwanted);
            return;
        }
    }
    if !domain.budget().is_valid() {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation device is invalid".into(),
        ));
        return;
    }
    // Driver compilation runs on the device worker with only the staged ticket.
    // Native wgpu error scopes must be pushed and popped on this same thread.
    let device = domain.device();
    let scopes = [
        wgpu::ErrorFilter::OutOfMemory,
        wgpu::ErrorFilter::Internal,
        wgpu::ErrorFilter::Validation,
    ]
    .map(|filter| device.push_error_scope(filter));
    let index = specialization.key_index(abi);
    log::debug!(target: "cell_pathtrace_pipeline", "Trace native worker compiling pipeline index={index}");
    let pipeline = create_native_trace_pipeline(device, abi, specialization);
    let mut error = None;
    for scope in scopes.into_iter().rev() {
        if let Some(captured) = pollster::block_on(scope.pop()) {
            error.get_or_insert_with(|| bounded_pipeline_error(&captured));
        }
    }
    let _pending = cache.preparations.lock().unwrap_or_else(|e| e.into_inner());
    if !state.wanted() || error.is_some() {
        drop(pipeline);
        drop(creation);
        state.publish(error.map_or(PreparationStatus::Unwanted, PreparationStatus::Failed));
        return;
    }
    let value = PoolValue::with_owned_metadata_upper(pipeline, 0);
    match cache.trace.finish_creation(creation, value) {
        Ok(ready) => {
            let resource = ready.resource.clone();
            drop(ready);
            log::debug!(target: "cell_pathtrace_pipeline", "Trace native worker prepared pipeline index={index}");
            state.publish(PreparationStatus::Ready(resource));
        }
        Err(error) => state.publish(PreparationStatus::Failed(error.to_string())),
    }
}

#[cfg(target_arch = "wasm32")]
async fn compile_preparation_task(input: PreparationTask) {
    let PreparationTask {
        domain,
        cache,
        state,
        creation,
        abi,
        specialization,
    } = input;
    if !state.wanted() {
        drop(creation);
        state.publish(PreparationStatus::Unwanted);
        return;
    }
    let Some(domain) = domain.upgrade() else {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation device was released".into(),
        ));
        return;
    };
    let Some(cache) = cache.upgrade() else {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation cache was released".into(),
        ));
        return;
    };
    if !domain.budget().is_valid() {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation device is invalid".into(),
        ));
        return;
    }
    // Creation reservation remains owned until the real Promise settles. No
    // cache mutex or allocation transaction is held while invoking/awaiting it.
    let bindings = TraceLayoutBindings::new(abi);
    let layout = domain
        .device()
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("raytrace trace layout"),
            entries: bindings.as_slice(),
        });
    let pipeline_layout = domain
        .device()
        .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("raytrace trace pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
    let shader = domain
        .device()
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("raytrace integrator"),
            source: wgpu::ShaderSource::Wgsl(specialization.source(abi).into()),
        });
    log::debug!(
        target: "cell_pathtrace_pipeline",
        "CELL_PATHTRACE_PIPELINE {{\"event\":\"NativeCallBegin\",\"index\":{},\"cache\":{},\"state\":{},\"domain\":{}}}",
        specialization.key_index(abi),
        Arc::as_ptr(&cache) as usize,
        Arc::as_ptr(&state) as usize,
        domain.budget().generation(),
    );
    let result = domain
        .device()
        .create_compute_pipeline_async(&wgpu::ComputePipelineDescriptor {
            label: Some("raytrace trace"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some(specialization.entry()),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: specialization.constants(),
                ..Default::default()
            },
            cache: None,
        })
        .await;
    log::debug!(
        target: "cell_pathtrace_pipeline",
        "CELL_PATHTRACE_PIPELINE {{\"event\":\"NativeCallReturn\",\"result\":\"{}\",\"index\":{},\"cache\":{},\"state\":{},\"domain\":{}}}",
        if result.is_ok() { "Ok" } else { "Err" },
        specialization.key_index(abi),
        Arc::as_ptr(&cache) as usize,
        Arc::as_ptr(&state) as usize,
        domain.budget().generation(),
    );
    drop(shader);
    drop(pipeline_layout);
    match result {
        Ok(pipeline) => {
            if !state.wanted() {
                drop(creation);
                state.publish(PreparationStatus::Unwanted);
                return;
            }
            // Web prepares the small pack pipeline before publishing the same ready ticket.
            // Cancellation still drains the real Promise before releasing its reservation.
            let (pack_layout, pack_pipeline_layout, pack_shader) =
                pack_pipeline_parts(domain.device());
            let pack_result = domain
                .device()
                .create_compute_pipeline_async(&wgpu::ComputePipelineDescriptor {
                    label: Some("raytrace presentation pack"),
                    layout: Some(&pack_pipeline_layout),
                    module: &pack_shader,
                    entry_point: Some("pack_main"),
                    compilation_options: Default::default(),
                    cache: None,
                })
                .await;
            drop(pack_shader);
            let pack_pipeline = match pack_result {
                Ok(pipeline) => pipeline,
                Err(error) => {
                    let text = bounded_pipeline_error(&error);
                    drop(creation);
                    state.publish(PreparationStatus::Failed(text));
                    return;
                }
            };
            if !state.wanted() {
                drop(creation);
                state.publish(PreparationStatus::Unwanted);
                return;
            }
            let validation_shader = validation_shader(domain.device());
            let validation_result = domain
                .device()
                .create_compute_pipeline_async(&wgpu::ComputePipelineDescriptor {
                    label: Some("raytrace validation"),
                    layout: Some(&pack_pipeline_layout),
                    module: &validation_shader,
                    entry_point: Some("validate_main"),
                    compilation_options: Default::default(),
                    cache: None,
                })
                .await;
            drop(validation_shader);
            drop(pack_pipeline_layout);
            let validation_pipeline = match validation_result {
                Ok(pipeline) => pipeline,
                Err(error) => {
                    let text = bounded_pipeline_error(&error);
                    drop(creation);
                    state.publish(PreparationStatus::Failed(text));
                    return;
                }
            };
            let value = PoolValue::with_owned_metadata_upper(
                TracePipeline {
                    layout,
                    pipeline,
                    pack_layout,
                    pack_pipeline,
                    validation_pipeline,
                },
                0,
            );
            if !state.wanted() {
                drop(value);
                drop(creation);
                state.publish(PreparationStatus::Unwanted);
                return;
            }
            match cache.trace.finish_creation(creation, value) {
                Ok(ready) => {
                    let resource = ready.resource.clone();
                    drop(ready);
                    state.publish(PreparationStatus::Ready(resource));
                }
                Err(error) => state.publish(PreparationStatus::Failed(error.to_string())),
            }
        }
        Err(error) => {
            let text = bounded_pipeline_error(&error);
            drop(error);
            drop(layout);
            drop(creation);
            state.publish(PreparationStatus::Failed(text));
        }
    }
}
fn validation_shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("raytrace validation"),
        source: wgpu::ShaderSource::Wgsl(super::VALIDATION_SOURCE.into()),
    })
}
pub(super) fn pack_pipeline_parts(
    device: &wgpu::Device,
) -> (
    wgpu::BindGroupLayout,
    wgpu::PipelineLayout,
    wgpu::ShaderModule,
) {
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("raytrace presentation pack layout"),
        entries: &[
            buffer_layout(
                0,
                wgpu::ShaderStages::COMPUTE,
                wgpu::BufferBindingType::Uniform,
            ),
            buffer_layout(
                1,
                wgpu::ShaderStages::COMPUTE,
                wgpu::BufferBindingType::Storage { read_only: true },
            ),
            buffer_layout(
                2,
                wgpu::ShaderStages::COMPUTE,
                wgpu::BufferBindingType::Storage { read_only: false },
            ),
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("raytrace presentation pack pipeline layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("raytrace presentation pack"),
        source: wgpu::ShaderSource::Wgsl(super::PRESENTATION_PACK_SOURCE.into()),
    });
    (layout, pipeline_layout, shader)
}
fn bounded_pipeline_error(error: &impl std::fmt::Display) -> String {
    struct Writer {
        bytes: [u8; PIPELINE_ERROR_BYTES],
        len: usize,
    }
    impl std::fmt::Write for Writer {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            let mut end = text.len().min(self.bytes.len() - self.len);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            self.bytes[self.len..self.len + end].copy_from_slice(&text.as_bytes()[..end]);
            self.len += end;
            Ok(())
        }
    }
    let mut writer = Writer {
        bytes: [0; PIPELINE_ERROR_BYTES],
        len: 0,
    };
    let _ = write!(&mut writer, "{error}");
    std::str::from_utf8(&writer.bytes[..writer.len])
        .expect("bounded UTF8 error")
        .to_owned()
}

struct TraceLayoutBindings {
    entries: [wgpu::BindGroupLayoutEntry; 9],
    len: usize,
}
impl TraceLayoutBindings {
    fn new(abi: TraceAbi) -> Self {
        let pixel_binding = match abi {
            TraceAbi::Compact4 => 4,
            TraceAbi::Extended8 => 8,
        };
        Self {
            entries: std::array::from_fn(|i| {
                buffer_layout(
                    i as u32,
                    wgpu::ShaderStages::COMPUTE,
                    if i == 0 {
                        wgpu::BufferBindingType::Uniform
                    } else {
                        wgpu::BufferBindingType::Storage {
                            read_only: i != pixel_binding,
                        }
                    },
                )
            }),
            len: pixel_binding + 1,
        }
    }
    fn as_slice(&self) -> &[wgpu::BindGroupLayoutEntry] {
        &self.entries[..self.len]
    }
}
fn buffer_layout(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BufferBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immutable_pipeline_keys_cover_source_family_and_layout_version() {
        let compact = key(0, super::super::INTEGRATOR_SOURCE);
        let extended = key(1, super::super::EXTENDED_INTEGRATOR_SOURCE);
        let display = key(2, super::super::RESOLVE_SOURCE);
        assert_ne!(compact, extended);
        assert_ne!(compact, display);
        assert_ne!(key(0, "a"), key(0, "b"));
        assert_ne!(key(0, "a"), key(1, "a"));
        assert_eq!(compact, key(0, super::super::INTEGRATOR_SOURCE));
    }
    #[test]
    fn preparation_queue_is_serial_bounded_fifo_and_advances_after_failure() {
        let mut queue = PipelinePreparationQueue::new();
        assert_eq!(queue.push(0u32), Ok(Some(0)));
        for id in 1..=TRACE_PIPELINE_KEY_COUNT as u32 {
            assert_eq!(queue.push(id), Ok(None));
        }
        assert_eq!(queue.push(99), Err(99));
        // A failed/unwanted active task uses the same finish transition.
        assert_eq!(queue.finish(), Some(1));
        assert!(queue.active);
        let next = TRACE_PIPELINE_KEY_COUNT as u32 + 1;
        assert_eq!(queue.push(next), Ok(None));
        for id in 2..=next {
            assert_eq!(queue.finish(), Some(id));
        }
        assert_eq!(queue.finish(), None);
        assert!(!queue.active);
        assert_eq!(queue.push(next + 1), Ok(Some(next + 1)));
    }

    #[test]
    fn preparation_publication_wakes_after_settle_outside_locks_and_keeps_unwanted_drain() {
        use std::sync::atomic::AtomicUsize;
        let state = Arc::new(PipelinePreparationState::new());
        let interest = Arc::new(PreparationInterest {
            wanted: AtomicBool::new(true),
            wake: Mutex::new(None),
        });
        state.register(&interest).unwrap();
        #[cfg(not(target_arch = "wasm32"))]
        let observed = Arc::downgrade(&state);
        // The wake contract is Send + Sync on both hosts. Web GPU state itself is
        // JS-thread-local, so the Web test looks it up on that thread rather than
        // adding a Send requirement to production pipeline state.
        #[cfg(target_arch = "wasm32")]
        std::thread_local! {
            static OBSERVED: std::cell::RefCell<Weak<PipelinePreparationState>> =
                const { std::cell::RefCell::new(Weak::new()) };
        }
        #[cfg(target_arch = "wasm32")]
        OBSERVED.with(|observed| *observed.borrow_mut() = Arc::downgrade(&state));
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        *interest.wake.lock().unwrap() = Some(Arc::new(move || {
            #[cfg(not(target_arch = "wasm32"))]
            let state = observed.upgrade().unwrap();
            #[cfg(target_arch = "wasm32")]
            let state = OBSERVED.with(|observed| observed.borrow().upgrade().unwrap());
            assert!(state.status.try_lock().is_ok());
            assert!(state.observers.try_lock().is_ok());
            assert!(state.settled());
            count.fetch_add(1, Ordering::SeqCst);
        }));
        assert!(state.wanted());
        interest.wanted.store(false, Ordering::Release);
        assert!(!state.wanted());
        assert!(
            !state.settled(),
            "cancellation does not fabricate Promise completion"
        );
        state.publish(PreparationStatus::Unwanted);
        assert!(state.settled());
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        drop(interest);
        state.publish(PreparationStatus::Failed("settled failure".into()));
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn preparation_observers_and_cpu_control_layout_are_bounded() {
        let state = PipelinePreparationState::new();
        let mut interests = Vec::new();
        for _ in 0..MAX_PIPELINE_OBSERVERS {
            let interest = Arc::new(PreparationInterest {
                wanted: AtomicBool::new(true),
                wake: Mutex::new(None),
            });
            state.register(&interest).unwrap();
            interests.push(interest);
        }
        let extra = Arc::new(PreparationInterest {
            wanted: AtomicBool::new(true),
            wake: Mutex::new(None),
        });
        assert!(state.register(&extra).is_err());
        drop(interests.pop());
        state.register(&extra).unwrap();
        let upper = TracePipelinePreparation::cpu_layout_upper_bytes().unwrap();
        assert!(
            upper
                >= size_of::<TracePipelinePreparation>()
                    + size_of::<PipelinePreparationState>()
                    + PIPELINE_ERROR_BYTES
        );
        assert!(
            upper < 65536,
            "bounded Cell control layout; backend/compiler memory remains excluded"
        );
    }
}
