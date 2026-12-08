//! UploadScheduler 调度核心、分块拷贝泵送与飞行批次管理。

use super::*;

pub(super) struct SchedulerState {
    pub(super) jobs: BTreeMap<PhysicalKey, Weak<Job>>,
    pub(super) pending: BTreeMap<PhysicalKey, Arc<Job>>,
    pub(super) tick: u64,
    pub(super) sequence: u64,
    pub(super) closed: bool,
}
pub struct UploadScheduler {
    pub(super) domain: Weak<DeviceResources>,
    pub(super) budget: DeviceBudget,
    pub(super) staging: ConsumerLease,
    pub(super) limits: UploadLimits,
    pub(super) state: Mutex<SchedulerState>,
    pub(super) pump_gate: Mutex<()>,
    pub(super) inflight: Mutex<Vec<InflightBatch>>,
    pub(super) completion_generation: AtomicU64,
    pub(super) cpu_sources: Arc<CpuSourceBudget>,
}
#[derive(Clone, Debug, Default)]
pub struct UploadPumpReport {
    /// Retired upload batches observed by this pump, including zero-budget/no-job paths.
    pub completed_batches: usize,
    pub staging_bytes: u64,
    pub payload_bytes: u64,
    pub chunks: usize,
    pub jobs: usize,
    pub pending_jobs: usize,
    pub blocked: Option<UploadError>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UploadWorkStatus {
    pub queued_jobs: usize,
    pub inflight_batches: usize,
}
#[derive(Default)]
pub(super) struct SharedSchedulerSlot(Mutex<Option<Arc<UploadScheduler>>>);
impl UploadScheduler {
    /// The formal per-device scheduler. Its registry service owns only a Weak device domain.
    pub fn shared(domain: &Arc<DeviceResources>) -> Result<Arc<Self>, UploadError> {
        let service = domain.shared(SharedSchedulerSlot::default);
        let mut slot = lock(&service.0);
        if let Some(scheduler) = slot.as_ref() {
            return Ok(scheduler.clone());
        }
        // A temporary consumer-budget failure must not poison this device's service forever.
        let scheduler = Arc::new(Self::new(domain, UploadLimits::default())?);
        *slot = Some(scheduler.clone());
        Ok(scheduler)
    }
    pub fn new(domain: &Arc<DeviceResources>, limits: UploadLimits) -> Result<Self, UploadError> {
        if limits.max_chunk_bytes < 4
            || limits.max_chunks_per_pump == 0
            || limits.max_jobs == 0
            || limits.max_requests_per_job == 0
            || limits.aging_pumps == 0
        {
            return Err(UploadError::Invalid("zero scheduler capacity"));
        }
        let staging = domain.budget().register_consumer(
            ConsumerKind::Other,
            ConsumerBudgetLimits {
                max_working_set_bytes: limits.staging_bytes,
                max_resources: limits
                    .max_chunks_per_pump
                    .saturating_mul(domain.budget().limits().max_inflight_frames),
            },
        )?;
        Ok(Self {
            domain: Arc::downgrade(domain),
            budget: domain.budget().clone(),
            staging,
            limits,
            state: Mutex::new(SchedulerState {
                jobs: BTreeMap::new(),
                pending: BTreeMap::new(),
                tick: 0,
                sequence: 0,
                closed: false,
            }),
            pump_gate: Mutex::new(()),
            inflight: Mutex::new(Vec::new()),
            completion_generation: AtomicU64::new(0),
            cpu_sources: Arc::new(CpuSourceBudget {
                used: AtomicU64::new(0),
                limit: limits.max_source_bytes,
            }),
        })
    }
    /// Bounded work visibility for Host frame demand. Completion polling remains independent
    /// of scene redraw; only upload work/readiness transitions should request upload frames.
    /// Advisory Host snapshot; pump still performs the authoritative atomic admission.
    pub fn can_pump(&self, byte_cap: u64) -> bool {
        if byte_cap < 4 || !self.budget.is_valid() || self.domain.upgrade().is_none() {
            return false;
        }
        let device = self.budget.stats();
        self.work_status().queued_jobs > 0
            && device.submitted_frames < self.budget.limits().max_inflight_frames
            && self
                .budget
                .limits()
                .max_physical_bytes
                .saturating_sub(device.physical_bytes)
                >= 4
            && self
                .staging
                .limits()
                .max_working_set_bytes
                .saturating_sub(self.staging.stats().working_set_bytes)
                >= 4
    }
    pub fn work_status(&self) -> UploadWorkStatus {
        let jobs = lock(&self.state)
            .pending
            .values()
            .cloned()
            .collect::<Vec<_>>();
        UploadWorkStatus {
            queued_jobs: jobs
                .iter()
                .filter(|job| {
                    job.active()
                        && !job.cancelled.load(Ordering::Acquire)
                        && !lock(&job.progress).cursor.done
                })
                .count(),
            inflight_batches: lock(&self.inflight)
                .iter()
                .filter(|batch| !batch.completion.load(Ordering::Acquire))
                .count(),
        }
    }
    pub fn limits(&self) -> UploadLimits {
        self.limits
    }
    pub fn enqueue(
        &self,
        consumer: &ConsumerLease,
        key: PhysicalKey,
        source: Arc<PreparedUpload>,
        priority: UploadPriority,
    ) -> Result<UploadHandle, UploadError> {
        let mut reservation = None;
        self.enqueue_impl(consumer, key, source, priority, &mut reservation)
    }
    pub(crate) fn enqueue_reserved(
        &self,
        consumer: &ConsumerLease,
        key: PhysicalKey,
        source: Arc<PreparedUpload>,
        priority: UploadPriority,
        reservation: &mut Option<Reservation>,
    ) -> Result<UploadHandle, UploadError> {
        self.enqueue_impl(consumer, key, source, priority, reservation)
    }
    pub(super) fn enqueue_impl(
        &self,
        consumer: &ConsumerLease,
        key: PhysicalKey,
        source: Arc<PreparedUpload>,
        priority: UploadPriority,
        pending: &mut Option<Reservation>,
    ) -> Result<UploadHandle, UploadError> {
        if let Some(reservation) = pending.as_ref() {
            if !reservation.belongs_to(&self.budget) || reservation.consumer_id() != consumer.id() {
                return Err(ResourceBudgetError::WrongDomain.into());
            }
            if reservation.key() != key || reservation.info() != source.info() {
                return Err(UploadError::KeyConflict);
            }
        }
        if key != source.physical_key() {
            return Err(UploadError::KeyConflict);
        }
        let domain = self.domain.upgrade().ok_or(UploadError::Closed)?;
        source.validate_device(domain.device())?;
        let mut state = lock(&self.state);
        if state.closed {
            return Err(UploadError::Closed);
        }
        state.jobs.retain(|_, job| job.strong_count() > 0);
        if let Some(job) = state.jobs.get(&key).and_then(Weak::upgrade) {
            if job.fingerprint != source.fingerprint || job.info != source.info {
                return Err(UploadError::KeyConflict);
            }
            if !job.cancelled.load(Ordering::Acquire) {
                {
                    let mut requests = lock(&job.requests);
                    requests.retain(|request| {
                        request
                            .upgrade()
                            .is_some_and(|request| lock(&request.state).is_some())
                    });
                    if requests.len() >= self.limits.max_requests_per_job {
                        return Err(UploadError::Invalid("per-job request limit"));
                    }
                }
                if pending.is_none() {
                    *pending = Some(self.budget.reserve(consumer, key, job.info)?);
                }
                let lease = pending.as_mut().unwrap().try_commit()?;
                pending.take();
                return Ok(make_handle(job, lease, priority));
            }
        }
        if state.jobs.len() >= self.limits.max_jobs {
            return Err(UploadError::Invalid("pending/live upload job limit"));
        }
        let source_bytes = state
            .pending
            .values()
            .map(|job| {
                lock(&job.progress)
                    .source
                    .as_ref()
                    .map_or(0, |source| source.info.bytes)
            })
            .try_fold(source.info.bytes, |sum, bytes| sum.checked_add(bytes))
            .ok_or(UploadError::Invalid("pending source overflow"))?;
        if source_bytes > self.limits.max_source_bytes {
            return Err(UploadError::Invalid("pending source byte limit"));
        }
        let sequence = state
            .sequence
            .checked_add(1)
            .ok_or(UploadError::Invalid("upload sequence exhausted"))?;
        if pending.is_none() {
            *pending = Some(self.budget.reserve(consumer, key, source.info)?);
        }
        let allocation = pending.as_ref().unwrap().allocation_state()?;
        if allocation != AllocationState::Create {
            // A cancelled producer may leave only an in-flight allocation. Do not keep that
            // obsolete resident record alive forever with a reservation that cannot adopt it.
            if allocation == AllocationState::Resident {
                pending.take();
            }
            return Err(ResourceBudgetError::Busy.into());
        }
        let reservation = pending.as_mut().unwrap();
        let destination = match &source.source {
            Source::Buffer { bytes, usage } => {
                Destination::Buffer(domain.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some("upload.destination.buffer"),
                    size: bytes.len() as u64,
                    usage: *usage,
                    mapped_at_creation: false,
                }))
            }
            Source::Texture {
                mips,
                format,
                usage,
            } => {
                let texture = domain.device().create_texture(&wgpu::TextureDescriptor {
                    label: Some("upload.destination.texture"),
                    size: wgpu::Extent3d {
                        width: mips[0].width,
                        height: mips[0].height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: mips.len() as u32,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: *format,
                    usage: *usage,
                    view_formats: if *format == wgpu::TextureFormat::Rgba8UnormSrgb {
                        &[wgpu::TextureFormat::Rgba8Unorm]
                    } else {
                        &[]
                    },
                });
                let view = texture.create_view(&Default::default());
                let linear_view = texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(if *format == wgpu::TextureFormat::Rgba8UnormSrgb {
                        wgpu::TextureFormat::Rgba8Unorm
                    } else {
                        *format
                    }),
                    ..Default::default()
                });
                Destination::Texture {
                    texture,
                    view,
                    linear_view: Box::new(linear_view),
                }
            }
        };
        let lease = match reservation.try_commit() {
            Ok(lease) => lease,
            Err(error) => {
                drop(destination);
                return Err(error.into());
            }
        };
        pending.take();
        state.sequence = sequence;
        let job = Arc::new(Job {
            resource: Arc::new(UploadedResource {
                destination,
                physical: lease.physical(),
            }),
            fingerprint: source.fingerprint,
            info: source.info,
            sequence: state.sequence,
            progress: Mutex::new(Progress {
                source: Some(source),
                cursor: Cursor::default(),
                encoded_bytes: 0,
                last_served: state.tick,
            }),
            requests: Mutex::new(Vec::new()),
            fences: Mutex::new(Vec::new()),
            cancelled: AtomicBool::new(false),
        });
        state.jobs.insert(key, Arc::downgrade(&job));
        state.pending.insert(key, job.clone());
        Ok(make_handle(job, lease, priority))
    }
    pub fn cancel(&self, handle: &UploadHandle) -> Result<(), UploadError> {
        let previous = {
            let mut request = lock(&handle.request.state);
            if request
                .as_ref()
                .is_some_and(|state| !self.budget.owns_physical(&state.job.resource.physical))
            {
                return Err(ResourceBudgetError::WrongDomain.into());
            }
            request.take()
        };
        drop(previous);
        self.collect_unused();
        Ok(())
    }
    pub fn set_priority(
        &self,
        handle: &UploadHandle,
        priority: UploadPriority,
    ) -> Result<(), UploadError> {
        let mut request = lock(&handle.request.state);
        if let Some(request) = request.as_mut() {
            if !self.budget.owns_physical(&request.job.resource.physical) {
                return Err(ResourceBudgetError::WrongDomain.into());
            }
            request.priority = priority;
        }
        Ok(())
    }
    /// Call on view teardown even when no frame is demanded. Submitted copies own independent
    /// destination/staging leases and complete normally after all request handles are released.
    /// Drain callback-completed GPU handles on the owning host thread after normal device polling,
    /// including idle frames. This never polls or waits; it is safe for native and browser hosts.
    pub fn collect_completed(&self) -> usize {
        let retired = {
            let mut batches = lock(&self.inflight);
            let mut retired = Vec::new();
            let mut i = 0;
            while i < batches.len() {
                if batches[i].completion.load(Ordering::Acquire) {
                    retired.push(batches.swap_remove(i));
                } else {
                    i += 1;
                }
            }
            retired
        };
        let count = retired.len();
        drop(retired);
        if count > 0 {
            let _ = self.completion_generation.try_update(
                Ordering::AcqRel,
                Ordering::Acquire,
                |generation| Some(generation.saturating_add(count as u64)),
            );
        }
        count
    }
    /// Non-consuming completion epoch. A view may retire another view's batches, so hosts
    /// compare this before/after all producers and while idle instead of relying only on counts
    /// returned by their own collect calls. The epoch belongs to this device scheduler.
    pub fn completion_generation(&self) -> u64 {
        self.completion_generation.load(Ordering::Acquire)
    }
    /// Allocate owned CPU preparation memory only after obtaining this device-shared permit.
    /// Cloning a permit shares one charge; the final Arc releases it. It may be passed as the
    /// canonical_packed_buffer owner so queued source bytes keep their reservation until retired.
    pub(crate) fn reserve_cpu_source(
        &self,
        bytes: u64,
    ) -> Result<Arc<CpuSourceLease>, UploadError> {
        self.cpu_sources.reserve(bytes)
    }
    pub fn cpu_source_bytes(&self) -> u64 {
        self.cpu_sources.used.load(Ordering::Acquire)
    }
    pub fn collect_unused(&self) -> usize {
        let completed = self.collect_completed();
        let retired = {
            let mut state = lock(&self.state);
            let keys: Vec<_> = state
                .pending
                .iter()
                .filter(|(_, job)| {
                    if !job.active() {
                        job.cancelled.store(true, Ordering::Release);
                        true
                    } else {
                        lock(&job.progress).cursor.done
                    }
                })
                .map(|(key, _)| *key)
                .collect();
            keys.into_iter()
                .filter_map(|key| state.pending.remove(&key))
                .collect::<Vec<_>>()
        };
        for job in retired {
            if !job.active() {
                job.cancelled.store(true, Ordering::Release);
                lock(&job.progress).source = None;
            }
        }
        completed
    }
    pub fn close(&self) {
        let jobs = {
            let mut state = lock(&self.state);
            state.closed = true;
            let jobs = state
                .jobs
                .values()
                .filter_map(Weak::upgrade)
                .collect::<Vec<_>>();
            state.jobs.clear();
            state.pending.clear();
            jobs
        };
        for job in jobs {
            job.cancelled.store(true, Ordering::Release);
            lock(&job.progress).source = None;
            let requests: Vec<_> = lock(&job.requests)
                .iter()
                .filter_map(Weak::upgrade)
                .collect();
            for request in requests {
                let previous = lock(&request.state).take();
                drop(previous);
            }
        }
    }
    pub fn pump(&self, byte_cap: u64) -> Result<UploadPumpReport, UploadError> {
        if byte_cap > 0 && byte_cap < 4 {
            return Err(UploadError::BudgetTooSmall);
        }
        let _pump = lock(&self.pump_gate);
        let completed_batches = self.collect_unused();
        let domain = self.domain.upgrade().ok_or(UploadError::Closed)?;
        let jobs = {
            let mut state = lock(&self.state);
            if state.closed {
                return Err(UploadError::Closed);
            }
            state.tick = state.tick.saturating_add(1);
            (
                state.tick,
                state.pending.values().cloned().collect::<Vec<_>>(),
            )
        };
        let (tick, jobs) = jobs;
        let mut report = UploadPumpReport {
            completed_batches,
            ..Default::default()
        };
        if jobs.is_empty() || byte_cap == 0 {
            report.pending_jobs = jobs.len();
            return Ok(report);
        }
        let transaction = domain.allocation_transaction();
        let mut pins = match transaction.new_upload_frame() {
            Ok(pins) => pins,
            Err(error) => {
                report.blocked = Some(error.into());
                report.pending_jobs = jobs.len();
                return Ok(report);
            }
        };
        let mut encoder = domain
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("budgeted.upload.pump"),
            });
        let mut planned: BTreeMap<u64, (Arc<Job>, Cursor, u64)> = BTreeMap::new();
        let mut stages = Vec::new();
        while report.staging_bytes + 4 <= byte_cap
            && report.chunks < self.limits.max_chunks_per_pump
        {
            let device_room = self
                .budget
                .limits()
                .max_physical_bytes
                .saturating_sub(self.budget.stats().physical_bytes);
            let staging_room = self
                .staging
                .limits()
                .max_working_set_bytes
                .saturating_sub(self.staging.stats().working_set_bytes);
            let chunk_cap = (byte_cap - report.staging_bytes)
                .min(self.limits.max_chunk_bytes)
                .min(device_room)
                .min(staging_room);
            if chunk_cap < 4 {
                report.blocked = Some(
                    if device_room < 4 {
                        ResourceBudgetError::DeviceBudgetExceeded
                    } else {
                        ResourceBudgetError::ConsumerBudgetExceeded
                    }
                    .into(),
                );
                break;
            }
            let selected = jobs
                .iter()
                .filter(|job| {
                    if !job.active() || job.cancelled.load(Ordering::Acquire) {
                        return false;
                    }
                    let progress = lock(&job.progress);
                    let done = planned
                        .get(&job.sequence)
                        .map_or(progress.cursor.done, |(_, cursor, _)| cursor.done);
                    // Rank only jobs which fit a complete source element. A
                    // half tail preserves prior copies and leaves RGBA8 eligible.
                    !done
                        && progress
                            .source
                            .as_ref()
                            .is_some_and(|source| source.source.copy_quantum() <= chunk_cap)
                })
                .max_by_key(|job| {
                    let progress = lock(&job.progress);
                    let last = if planned.contains_key(&job.sequence) {
                        tick
                    } else {
                        progress.last_served
                    };
                    drop(progress);
                    (
                        (job.priority() * 8)
                            .saturating_add(tick.saturating_sub(last) / self.limits.aging_pumps),
                        std::cmp::Reverse(job.sequence),
                    )
                })
                .cloned();
            let Some(job) = selected else {
                if jobs.iter().any(|job| {
                    job.active()
                        && !job.cancelled.load(Ordering::Acquire)
                        && !planned.get(&job.sequence).map_or_else(
                            || lock(&job.progress).cursor.done,
                            |(_, cursor, _)| cursor.done,
                        )
                }) {
                    report.blocked = Some(UploadError::BudgetTooSmall);
                }
                break;
            };
            let progress = lock(&job.progress);
            let Some(source) = progress.source.as_ref().cloned() else {
                break;
            };
            let cursor = planned
                .get(&job.sequence)
                .map_or(progress.cursor, |(_, cursor, _)| *cursor);
            drop(progress);
            let chunk = chunk(&source, cursor, chunk_cap)?;
            let lease = match self.allocate_staging(chunk.bytes.len() as u64) {
                Ok(lease) => lease,
                Err(error) => {
                    report.blocked = Some(error);
                    break;
                }
            };
            let bindings: Vec<_> = lock(&job.requests)
                .iter()
                .filter_map(Weak::upgrade)
                .filter_map(|request| {
                    lock(&request.state)
                        .as_ref()
                        .map(|request| request.lease.clone())
                })
                .collect();
            let pin_result = bindings
                .iter()
                .try_for_each(|binding| pins.retain_resource(binding))
                .and_then(|()| pins.retain_physical(&job.resource.physical))
                .and_then(|()| pins.retain_resource(&lease));
            if let Err(error) = pin_result {
                report.blocked = Some(error.into());
                break;
            }
            let buffer = domain
                .device()
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("upload.explicit.staging"),
                    contents: &chunk.bytes,
                    usage: wgpu::BufferUsages::COPY_SRC,
                });
            match (&job.resource.destination, &chunk.copy) {
                (Destination::Buffer(destination), Copy::Buffer { offset }) => encoder
                    .copy_buffer_to_buffer(
                        &buffer,
                        0,
                        destination,
                        *offset,
                        chunk.bytes.len() as u64,
                    ),
                (
                    Destination::Texture {
                        texture: destination,
                        ..
                    },
                    Copy::Texture {
                        mip,
                        x,
                        y,
                        width,
                        height,
                        stride,
                    },
                ) => encoder.copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo {
                        buffer: &buffer,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: *stride,
                            rows_per_image: None,
                        },
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: destination,
                        mip_level: *mip,
                        origin: wgpu::Origin3d { x: *x, y: *y, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: *width,
                        height: *height,
                        depth_or_array_layers: 1,
                    },
                ),
                _ => unreachable!("validated source/destination pair"),
            }
            report.staging_bytes += chunk.bytes.len() as u64;
            report.payload_bytes += chunk.payload;
            report.chunks += 1;
            stages.push(Staging {
                _buffer: buffer,
                _lease: lease,
            });
            let entry = planned
                .entry(job.sequence)
                .or_insert((job.clone(), cursor, 0));
            entry.1 = chunk.next;
            entry.2 += chunk.payload;
        }
        if report.chunks > 0 {
            let submitted: Vec<_> = planned.values().map(|(job, _, _)| job.clone()).collect();
            let completion = Arc::new(AtomicBool::new(false));
            for job in &submitted {
                let mut fences = lock(&job.fences);
                fences.retain(|fence| !fence.load(Ordering::Acquire));
                fences.push(completion.clone());
            }
            if let Err(error) = transaction.submit_tracked(encoder.finish(), pins) {
                completion.store(true, Ordering::Release);
                return Err(error.into());
            }
            for (job, cursor, bytes) in planned.values() {
                let mut progress = lock(&job.progress);
                progress.cursor = *cursor;
                progress.encoded_bytes += bytes;
                progress.last_served = tick;
                if cursor.done {
                    progress.source = None;
                }
            }
            report.jobs = submitted.len();
            lock(&self.inflight).push(InflightBatch {
                completion: completion.clone(),
                _stages: stages,
                _jobs: submitted,
            });
            // Browser wgpu handles are !Send. The callback captures only this portable token;
            // actual GPU handles and matching leases stay in the local scheduler until drained.
            domain.queue().on_submitted_work_done(move || {
                completion.store(true, Ordering::Release);
            });
        }
        report.pending_jobs = jobs
            .iter()
            .filter(|job| !lock(&job.progress).cursor.done && job.active())
            .count();
        Ok(report)
    }
    pub(super) fn allocate_staging(&self, bytes: u64) -> Result<ResourceLease, UploadError> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| UploadError::Invalid("staging id exhausted"))?;
        let mut digest = [0; 32];
        digest[..8].copy_from_slice(&id.to_le_bytes());
        let mut representation = [0; 32];
        representation[..22].copy_from_slice(b"cell.upload.staging.v1");
        Ok(self
            .budget
            .reserve(
                &self.staging,
                PhysicalKey {
                    digest,
                    representation,
                },
                ResourceInfo {
                    class: ResourceClass::Upload,
                    bytes,
                },
            )?
            .commit()?)
    }
}
impl Drop for UploadScheduler {
    pub(super) fn drop(&mut self) {
        self.close();
    }
}
pub(super) fn make_handle(job: Arc<Job>, lease: ResourceLease, priority: UploadPriority) -> UploadHandle {
    let request = Arc::new(Request {
        state: Mutex::new(Some(RequestState {
            job: job.clone(),
            lease,
            priority,
        })),
    });
    lock(&job.requests).push(Arc::downgrade(&request));
    UploadHandle { request }
}
pub(super) struct InflightBatch {
    pub(super) completion: Arc<AtomicBool>,
    pub(super) _stages: Vec<Staging>,
    pub(super) _jobs: Vec<Arc<Job>>,
}
pub(super) struct Staging {
    pub(super) _buffer: wgpu::Buffer,
    pub(super) _lease: ResourceLease,
}
pub(super) enum Copy {
    Buffer {
        offset: u64,
    },
    Texture {
        mip: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        stride: Option<u32>,
    },
}
pub(super) struct Chunk {
    pub(super) bytes: Vec<u8>,
    pub(super) copy: Copy,
    pub(super) next: Cursor,
    pub(super) payload: u64,
}
pub(super) fn chunk(source: &PreparedUpload, cursor: Cursor, cap: u64) -> Result<Chunk, UploadError> {
    let cap = cap / 4 * 4;
    if cap < 4 {
        return Err(UploadError::BudgetTooSmall);
    }
    match &source.source {
        Source::Buffer { bytes, .. } => {
            let count = (bytes.len() as u64 - cursor.byte).min(cap);
            let end = cursor.byte + count;
            Ok(Chunk {
                bytes: bytes[cursor.byte as usize..end as usize].to_vec(),
                copy: Copy::Buffer {
                    offset: cursor.byte,
                },
                next: Cursor {
                    byte: end,
                    done: end == bytes.len() as u64,
                    ..cursor
                },
                payload: count,
            })
        }
        Source::Texture { mips, format, .. } => {
            let bpp = match format {
                wgpu::TextureFormat::Rgba16Float => 8,
                _ => 4,
            };
            let cap = cap / bpp * bpp;
            if cap < bpp {
                return Err(UploadError::BudgetTooSmall);
            }
            let mip = &mips[cursor.mip];
            let row = u64::from(mip.width) * bpp;
            let y = cursor.byte / row;
            let x = (cursor.byte % row) / bpp;
            let aligned = row.div_ceil(256) * 256;
            let (width, height, stride) = if x == 0 && cap >= aligned {
                let rows = ((cap - row) / aligned + 1).min(u64::from(mip.height) - y);
                (
                    mip.width,
                    rows as u32,
                    if rows > 1 { Some(aligned as u32) } else { None },
                )
            } else {
                ((cap / bpp).min(u64::from(mip.width) - x) as u32, 1, None)
            };
            let stride_bytes = u64::from(stride.unwrap_or(width * bpp as u32));
            let length = stride_bytes * u64::from(height - 1) + u64::from(width) * bpp;
            let mut bytes = vec![0; length as usize];
            for line in 0..u64::from(height) {
                let start = ((y + line) * row + x * bpp) as usize;
                let dst = (line * stride_bytes) as usize;
                bytes[dst..dst + width as usize * bpp as usize]
                    .copy_from_slice(&mip.pixels()[start..start + width as usize * bpp as usize]);
            }
            let payload = u64::from(width) * u64::from(height) * bpp;
            let mut next = Cursor {
                byte: cursor.byte + payload,
                ..cursor
            };
            if next.byte == mip.pixels().len() as u64 {
                next.mip += 1;
                next.byte = 0;
                next.done = next.mip == mips.len();
            }
            Ok(Chunk {
                bytes,
                copy: Copy::Texture {
                    mip: cursor.mip as u32,
                    x: x as u32,
                    y: y as u32,
                    width,
                    height,
                    stride,
                },
                next,
                payload,
            })
        }
    }
}

