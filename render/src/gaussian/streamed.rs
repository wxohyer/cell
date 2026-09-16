//! Bounded Gaussian source/view preparation. Only the Host pumps GPU uploads.
//! Scan and bottom-up merge sort are incremental, as are covariance/SH and instance packing.
use super::*;
use crate::core::{
    frame_resources::FrameResourceBudget,
    upload_scheduler::{
        CpuSourceLease, PreparedUpload, ReadyUpload, UploadHandle, UploadPriority, UploadScheduler,
    },
};
use std::sync::{Mutex, Weak};

const HEADER_BYTES: usize = 256;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GaussianResourceStatus {
    pub pending: bool,
    pub cpu_preparation_pending: bool,
    pub budget_deferred: bool,
    pub source_ready: bool,
    pub view_ready: bool,
    pub cpu_prepared_bytes: u64,
}
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
struct SourcePacks {
    jobs: Mutex<BTreeMap<PhysicalKey, Weak<Mutex<SourceWork>>>>,
}
impl SourcePacks {
    fn acquire(
        &self,
        cloud: Arc<GaussianCloud>,
        scheduler: &UploadScheduler,
    ) -> Result<Arc<Mutex<SourceWork>>, GaussianRenderError> {
        let key = source_key(&cloud);
        let mut jobs = lock(&self.jobs);
        jobs.retain(|_, v| v.strong_count() > 0);
        if let Some(work) = jobs.get(&key).and_then(Weak::upgrade) {
            return Ok(work);
        }
        let bytes = cloud.len() * std::mem::size_of::<SourceSplat>();
        let permit = scheduler.reserve_cpu_source(bytes as u64)?;
        let work = Arc::new(Mutex::new(SourceWork {
            cloud,
            key,
            index: 0,
            packed: Vec::with_capacity(bytes),
            permit,
            ready: None,
        }));
        jobs.insert(key, Arc::downgrade(&work));
        Ok(work)
    }
}
struct SourceWork {
    cloud: Arc<GaussianCloud>,
    key: PhysicalKey,
    index: usize,
    packed: Vec<u8>,
    permit: Arc<CpuSourceLease>,
    ready: Option<Arc<PreparedUpload>>,
}
impl SourceWork {
    fn pump(&mut self, cap: u64) -> Result<u64, GaussianRenderError> {
        if self.ready.is_some() {
            return Ok(0);
        }
        let count = (cap / std::mem::size_of::<SourceSplat>() as u64)
            .min((self.cloud.len() - self.index) as u64) as usize;
        for splat in &self.cloud.splats()[self.index..self.index + count] {
            let c = splat.covariance();
            let value = SourceSplat {
                covariance_a: [c[0], c[1], c[2], c[3]],
                covariance_b: [c[4], c[5], splat.opacity, 0.],
                sh: splat.sh.map(|v| [v[0], v[1], v[2], 0.]),
            };
            self.packed.extend_from_slice(bytemuck::bytes_of(&value));
        }
        self.index += count;
        if self.index == self.cloud.len() {
            self.ready = Some(PreparedUpload::canonical_packed_buffer(
                Arc::new(std::mem::take(&mut self.packed)),
                self.key,
                wgpu::BufferUsages::STORAGE,
                ResourceClass::Gaussian,
                self.permit.clone(),
            )?);
        }
        Ok(count as u64 * std::mem::size_of::<SourceSplat>() as u64)
    }
}
#[derive(Clone, Copy)]
struct Ordered {
    index: u32,
    depth: f32,
    center: [f32; 3],
}
const ORDER_BYTES: u64 = std::mem::size_of::<Ordered>() as u64;
struct ViewWork {
    cloud: Arc<GaussianCloud>,
    camera: GaussianCamera,
    storage: bool,
    key: PhysicalKey,
    records: Vec<Ordered>,
    scratch: Vec<Ordered>,
    scratch_permit: Option<Arc<CpuSourceLease>>,
    stage: u8,
    scan: usize,
    width: usize,
    base: usize,
    left: usize,
    mid: usize,
    right: usize,
    end: usize,
    packed: Vec<u8>,
    packed_permit: Option<Arc<CpuSourceLease>>,
    pack_index: usize,
    header: [u8; std::mem::size_of::<Uniform>()],
    ready: Option<Arc<PreparedUpload>>,
    count: usize,
    cpu_work_done: u64,
}
impl ViewWork {
    fn new(
        cloud: Arc<GaussianCloud>,
        camera: GaussianCamera,
        storage: bool,
        scheduler: &UploadScheduler,
    ) -> Result<Self, GaussianRenderError> {
        let count = cloud.len();
        let permit = scheduler.reserve_cpu_source(count as u64 * ORDER_BYTES * 2)?;
        let uniform = Uniform {
            view_projection: camera.view_projection,
            viewport: [camera.viewport[0] as f32, camera.viewport[1] as f32, 0., 0.],
            eye_degree: [
                camera.eye[0],
                camera.eye[1],
                camera.eye[2],
                cloud.sh_degree() as f32,
            ],
        };
        Ok(Self {
            cloud,
            camera,
            storage,
            key: view_key(),
            records: Vec::with_capacity(count),
            scratch: Vec::with_capacity(count),
            scratch_permit: Some(permit),
            stage: 0,
            scan: 0,
            width: 1,
            base: 0,
            left: 0,
            mid: 0,
            right: 0,
            end: 0,
            packed: Vec::new(),
            packed_permit: None,
            pack_index: 0,
            header: bytemuck::bytes_of(&uniform).try_into().unwrap(),
            ready: None,
            count: 0,
            cpu_work_done: 0,
        })
    }
    fn bytes(&self) -> u64 {
        HEADER_BYTES as u64 + (self.count as u64 * self.stride() as u64).max(4)
    }
    fn stride(&self) -> usize {
        if self.storage {
            std::mem::size_of::<SortedSplat>()
        } else {
            std::mem::size_of::<Instance>()
        }
    }
    fn minimum(&self) -> u64 {
        match self.stage {
            0 | 1 => ORDER_BYTES,
            2 => {
                if self.packed.len() < HEADER_BYTES {
                    4
                } else {
                    self.stride() as u64
                }
            }
            _ => 0,
        }
    }
    fn setup_run(&mut self) {
        self.left = self.base;
        self.mid = (self.base + self.width).min(self.records.len());
        self.right = self.mid;
        self.end = (self.base + self.width * 2).min(self.records.len());
    }
    fn pump(
        &mut self,
        mut cap: u64,
        scheduler: &UploadScheduler,
    ) -> Result<u64, GaussianRenderError> {
        let initial = cap;
        loop {
            match self.stage {
                0 => {
                    if self.scan == self.cloud.len() {
                        self.count = self.records.len();
                        self.stage = if self.count < 2 { 2 } else { 1 };
                        self.setup_run();
                        continue;
                    }
                    if cap < ORDER_BYTES {
                        break;
                    }
                    let splat = &self.cloud.splats()[self.scan];
                    let center: [f32; 3] = std::array::from_fn(|i| {
                        (splat.position[i] as f64 - self.camera.origin[i]) as f32
                    });
                    if !center.iter().all(|v| v.is_finite() && v.abs() <= 1e15) {
                        return Err(GaussianRenderError::InvalidCamera);
                    }
                    let depth = (0..3)
                        .map(|i| (center[i] - self.camera.eye[i]) * self.camera.forward[i])
                        .sum::<f32>();
                    if depth > 0. && splat.opacity >= 1. / 255. {
                        self.records.push(Ordered {
                            index: self.scan as u32,
                            depth,
                            center,
                        });
                    }
                    self.scan += 1;
                    cap -= ORDER_BYTES;
                    self.cpu_work_done += ORDER_BYTES;
                }
                1 => {
                    if self.scratch.len() == self.records.len() {
                        std::mem::swap(&mut self.records, &mut self.scratch);
                        self.scratch.clear();
                        self.width *= 2;
                        self.base = 0;
                        if self.width >= self.records.len() {
                            self.stage = 2;
                        } else {
                            self.setup_run();
                        }
                        continue;
                    }
                    if self.left == self.mid && self.right == self.end {
                        self.base = self.end;
                        self.setup_run();
                        continue;
                    }
                    if cap < ORDER_BYTES {
                        break;
                    }
                    let use_left = self.left < self.mid
                        && (self.right == self.end || {
                            let a = self.records[self.left];
                            let b = self.records[self.right];
                            b.depth.total_cmp(&a.depth).then(a.index.cmp(&b.index))
                                != std::cmp::Ordering::Greater
                        });
                    let value = if use_left {
                        let v = self.records[self.left];
                        self.left += 1;
                        v
                    } else {
                        let v = self.records[self.right];
                        self.right += 1;
                        v
                    };
                    self.scratch.push(value);
                    cap -= ORDER_BYTES;
                    self.cpu_work_done += ORDER_BYTES;
                }
                2 => {
                    if self.packed_permit.is_none() {
                        self.packed_permit = Some(scheduler.reserve_cpu_source(self.bytes())?);
                        self.packed = Vec::with_capacity(self.bytes() as usize);
                    }
                    if self.packed.len() < HEADER_BYTES {
                        let count = ((cap / 4 * 4) as usize).min(HEADER_BYTES - self.packed.len());
                        if count == 0 {
                            break;
                        }
                        for _ in 0..count {
                            let i = self.packed.len();
                            self.packed.push(self.header.get(i).copied().unwrap_or(0));
                        }
                        cap -= count as u64;
                        self.cpu_work_done += count as u64;
                        continue;
                    }
                    if self.pack_index == self.records.len() {
                        if self.count == 0 && self.packed.len() == HEADER_BYTES {
                            if cap < 4 {
                                break;
                            }
                            self.packed.extend_from_slice(&[0; 4]);
                            cap -= 4;
                            self.cpu_work_done += 4;
                        }
                        self.ready = Some(PreparedUpload::canonical_packed_buffer(
                            Arc::new(std::mem::take(&mut self.packed)),
                            self.key,
                            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::UNIFORM,
                            ResourceClass::Gaussian,
                            self.packed_permit.as_ref().unwrap().clone(),
                        )?);
                        self.records = Vec::new();
                        self.scratch = Vec::new();
                        self.scratch_permit.take();
                        self.stage = 3;
                        break;
                    }
                    if cap < self.stride() as u64 {
                        break;
                    }
                    let r = self.records[self.pack_index];
                    if self.storage {
                        self.packed
                            .extend_from_slice(bytemuck::bytes_of(&SortedSplat {
                                center: r.center,
                                index: r.index,
                            }));
                    } else {
                        let splat = &self.cloud.splats()[r.index as usize];
                        let delta: [f32; 3] =
                            std::array::from_fn(|i| r.center[i] - self.camera.eye[i]);
                        let length = delta.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
                        let rgb = splat
                            .color(self.cloud.sh_degree(), delta.map(|v| v / length))
                            .map(srgb_to_linear);
                        let c = splat.covariance();
                        let value = Instance {
                            center_opacity: [r.center[0], r.center[1], r.center[2], splat.opacity],
                            covariance_a: [c[0], c[1], c[2], c[3]],
                            covariance_b: [c[4], c[5], 0., 0.],
                            color: [rgb[0], rgb[1], rgb[2], 1.],
                        };
                        self.packed.extend_from_slice(bytemuck::bytes_of(&value));
                    }
                    cap -= self.stride() as u64;
                    self.cpu_work_done += self.stride() as u64;
                    self.pack_index += 1;
                }
                _ => break,
            }
        }
        Ok(initial - cap)
    }
}
struct SourceState {
    key: PhysicalKey,
    bytes: u64,
    work: Option<Arc<Mutex<SourceWork>>>,
    cached: Option<Arc<SharedGpuResource<GaussianGpuSource>>>,
    handle: Option<UploadHandle>,
    ready: Option<ReadyUpload>,
}
pub(super) struct Pending {
    cloud: Arc<GaussianCloud>,
    camera: GaussianCamera,
    latest: GaussianCamera,
    signature: Signature,
    source: Option<SourceState>,
    view: ViewWork,
    view_handle: Option<UploadHandle>,
    view_ready: Option<ReadyUpload>,
    reservations: Option<BTreeMap<PhysicalKey, Reservation>>,
    scheduler: Arc<UploadScheduler>,
    status: GaussianResourceStatus,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(source) = &self.source {
            if let Some(handle) = &source.handle {
                let _ = self.scheduler.cancel(handle);
            }
        }
        if let Some(handle) = &self.view_handle {
            let _ = self.scheduler.cancel(handle);
        }
    }
}
impl Pending {
    fn new(
        renderer: &GaussianRenderer,
        cloud: Arc<GaussianCloud>,
        camera: GaussianCamera,
    ) -> Result<Self, GaussianRenderError> {
        let (domain, _, pool, _) = renderer
            .managed
            .as_ref()
            .ok_or(ResourceBudgetError::WrongDomain)?;
        let scheduler = UploadScheduler::shared(domain)?;
        let storage = renderer.storage
            && cloud.len() as u64 * std::mem::size_of::<SourceSplat>() as u64
                <= (domain.device().limits().max_storage_buffer_binding_size as u64)
                    .min(domain.device().limits().max_buffer_size);
        let source = if storage {
            let key = source_key(&cloud);
            let cached = pool.peek(key);
            let work = if cached.is_none() {
                Some(
                    domain
                        .shared(|| SourcePacks {
                            jobs: Mutex::new(BTreeMap::new()),
                        })
                        .acquire(cloud.clone(), &scheduler)?,
                )
            } else {
                None
            };
            Some(SourceState {
                key,
                bytes: cloud.len() as u64 * std::mem::size_of::<SourceSplat>() as u64,
                work,
                cached,
                handle: None,
                ready: None,
            })
        } else {
            None
        };
        let view = ViewWork::new(cloud.clone(), camera, storage, &scheduler)?;
        Ok(Self {
            cloud,
            camera,
            latest: camera,
            signature: Signature {
                storage,
                color: renderer.formats.0,
                depth: renderer.formats.1,
            },
            source,
            view,
            view_handle: None,
            view_ready: None,
            reservations: None,
            scheduler,
            status: GaussianResourceStatus::default(),
        })
    }
    fn cpu_pending(&self) -> bool {
        self.view.stage < 3
            || self.source.as_ref().is_some_and(|s| {
                s.cached.is_none() && s.work.as_ref().is_some_and(|w| lock(w).ready.is_none())
            })
    }
    fn advance(
        &mut self,
        renderer: &GaussianRenderer,
        budget: &mut FrameResourceBudget,
    ) -> Result<Option<PreparedGaussian>, GaussianRenderError> {
        let (domain, consumer, pool, aux) = renderer.managed.as_ref().unwrap();
        self.status = GaussianResourceStatus {
            pending: true,
            cpu_preparation_pending: self.cpu_pending(),
            ..Default::default()
        };
        if let Some(source) = &mut self.source {
            if source.cached.is_none() {
                source.cached = pool.peek(source.key);
            }
            if source.cached.is_some() {
                source.work.take();
            }
            if let Some(work) = &source.work {
                let mut work = lock(work);
                if work.ready.is_none() {
                    let minimum = std::mem::size_of::<SourceSplat>() as u64;
                    if budget.limits().cpu_prepare_bytes < minimum {
                        return Err(GaussianRenderError::CpuBudgetTooSmall {
                            required: minimum,
                            limit: budget.limits().cpu_prepare_bytes,
                        });
                    }
                    let room = budget.cpu_prepare_remaining();
                    let cap = if self.view.stage < 3 {
                        (room / 2).max(minimum).min(room)
                    } else {
                        room
                    };
                    let used = work.pump(cap)?;
                    budget.report_cpu_prepared(used)?;
                    self.status.cpu_prepared_bytes += used;
                    self.status.budget_deferred |= used == 0;
                }
            }
        }
        if self.view.stage < 3 {
            let minimum = self.view.minimum();
            if budget.limits().cpu_prepare_bytes < minimum {
                return Err(GaussianRenderError::CpuBudgetTooSmall {
                    required: minimum,
                    limit: budget.limits().cpu_prepare_bytes,
                });
            }
            let before = self.view.cpu_work_done;
            let result = self
                .view
                .pump(budget.cpu_prepare_remaining(), &self.scheduler);
            let used = self.view.cpu_work_done - before;
            budget.report_cpu_prepared(used)?;
            self.status.cpu_prepared_bytes += used;
            self.status.budget_deferred |= used == 0;
            result?;
        }
        // The scan establishes the exact visible count before full destination admission.
        if self.view.stage == 0 {
            self.status.cpu_preparation_pending = self.cpu_pending();
            return Ok(None);
        }
        if self.reservations.is_none() {
            let mut requests = self.signature.requests();
            requests.insert(
                self.view.key,
                ResourceInfo {
                    class: ResourceClass::Gaussian,
                    bytes: self.view.bytes(),
                },
            );
            if let Some(source) = &self.source {
                requests.insert(
                    source.key,
                    ResourceInfo {
                        class: ResourceClass::Gaussian,
                        bytes: source.bytes,
                    },
                );
            }
            let _gate = domain.allocation_transaction();
            let _candidates = aux.candidates(self.signature);
            let mut reservations = reserve_async(domain.budget(), consumer, pool, aux, &requests)?;
            if let Some(source) = &self.source {
                if source.cached.is_none() {
                    reservations.remove(&source.key);
                }
            }
            // Never park shared shader/layout creation tickets in an inactive view either.
            // Ready publication reserves all four auxiliary objects atomically before creation.
            for key in self.signature.requests().keys() {
                reservations.remove(key);
            }
            self.reservations = Some(reservations);
        }
        if let Some(source) = &mut self.source {
            if source.cached.is_none() && source.handle.is_none() {
                if let Some(upload) = source.work.as_ref().and_then(|w| lock(w).ready.clone()) {
                    let mut reservation = self.reservations.as_mut().unwrap().remove(&source.key);
                    match self.scheduler.enqueue_reserved(
                        consumer,
                        source.key,
                        upload,
                        UploadPriority::Visible,
                        &mut reservation,
                    ) {
                        Ok(handle) => source.handle = Some(handle),
                        Err(error) => {
                            if let Some(reservation) = reservation {
                                self.reservations
                                    .as_mut()
                                    .unwrap()
                                    .insert(source.key, reservation);
                            }
                            return Err(error.into());
                        }
                    }
                }
            }
            source.ready = source.handle.as_ref().and_then(UploadHandle::ready);
            if let Some(ready) = &source.ready {
                source.cached = Some(
                    pool.adopt_existing(
                        GaussianGpuSource {
                            buffer: ready
                                .resource
                                .buffer()
                                .ok_or(GaussianRenderError::Budget)?
                                .clone(),
                        },
                        ready.resource.physical_lease().clone(),
                    )?,
                );
            }
        }
        if self.view_handle.is_none() {
            if let Some(upload) = &self.view.ready {
                let mut reservation = self.reservations.as_mut().unwrap().remove(&self.view.key);
                match self.scheduler.enqueue_reserved(
                    consumer,
                    self.view.key,
                    upload.clone(),
                    UploadPriority::Visible,
                    &mut reservation,
                ) {
                    Ok(handle) => self.view_handle = Some(handle),
                    Err(error) => {
                        if let Some(reservation) = reservation {
                            self.reservations
                                .as_mut()
                                .unwrap()
                                .insert(self.view.key, reservation);
                        }
                        return Err(error.into());
                    }
                }
            }
        }
        self.view_ready = self.view_handle.as_ref().and_then(UploadHandle::ready);
        self.status.source_ready = self.source.as_ref().is_none_or(|s| s.cached.is_some());
        self.status.view_ready = self.view_ready.is_some();
        self.status.cpu_preparation_pending = self.cpu_pending();
        if !self.status.source_ready || !self.status.view_ready {
            return Ok(None);
        }
        let _gate = domain.allocation_transaction();
        let mut reservations = self.reservations.take().unwrap();
        let mut leases = Vec::new();
        if let Some(source) = &self.source {
            if let Some(ready) = &source.ready {
                leases.push(ready.lease.clone());
            } else {
                let reservation = match reservations.remove(&source.key) {
                    Some(r) => r,
                    None => domain.budget().reserve(
                        consumer,
                        source.key,
                        ResourceInfo {
                            class: ResourceClass::Gaussian,
                            bytes: source.bytes,
                        },
                    )?,
                };
                leases.push(reservation.commit()?);
            }
        }
        for (key, info) in self.signature.requests() {
            reservations.insert(key, domain.budget().reserve(consumer, key, info)?);
        }
        let auxiliary = aux.acquire(domain.device(), self.signature, reservations)?;
        let view = self.view_ready.as_ref().unwrap();
        leases.push(view.lease.clone());
        let buffer = view.resource.buffer().ok_or(GaussianRenderError::Budget)?;
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: std::num::NonZeroU64::new(std::mem::size_of::<Uniform>() as u64),
            }),
        }];
        if let Some(source) = &self.source {
            entries.push(wgpu::BindGroupEntry {
                binding: 1,
                resource: source.cached.as_ref().unwrap().buffer.as_entire_binding(),
            });
        }
        let bind_group = domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("gaussian.streamed.frozen.bind"),
                layout: &auxiliary.binding.0,
                entries: &entries,
            });
        Ok(Some(PreparedGaussian {
            pipeline: auxiliary.pipeline.0.clone(),
            bind_group,
            instances: buffer.clone(),
            _uniform: buffer.clone(),
            _source: self.source.as_ref().and_then(|s| s.cached.clone()),
            auxiliary: Some(auxiliary),
            count: self.view.count as u32,
            bytes: (self.view.count * self.view.stride()).max(4) as u64,
            instance_offset: HEADER_BYTES as u64,
            camera: self.camera,
            leases,
        }))
    }
}

fn reserve_async(
    budget: &DeviceBudget,
    consumer: &ConsumerLease,
    pool: &SourcePool,
    auxiliary: &GaussianAuxiliary,
    requests: &BTreeMap<PhysicalKey, ResourceInfo>,
) -> Result<BTreeMap<PhysicalKey, Reservation>, GaussianRenderError> {
    let attempt = || -> Result<BTreeMap<PhysicalKey, Reservation>, ResourceBudgetError> {
        let mut pending = BTreeMap::new();
        for (&key, &info) in requests {
            let reservation = budget.reserve(consumer, key, info)?;
            pending.insert(key, reservation);
        }
        Ok(pending)
    };
    match attempt() {
        Ok(value) => return Ok(value),
        Err(error) => {
            if !matches!(
                error,
                ResourceBudgetError::DeviceBudgetExceeded | ResourceBudgetError::LimitExceeded(_)
            ) {
                return Err(error.into());
            }
            let stats = budget.stats();
            let logical = consumer.stats();
            let extra_logical = requests
                .iter()
                .filter(|(key, _)| !consumer.contains_resource(**key))
                .try_fold(0u64, |n, (_, i)| {
                    n.checked_add(i.bytes).ok_or(ResourceBudgetError::Overflow)
                })?;
            let extra_logical_count = requests
                .keys()
                .filter(|key| !consumer.contains_resource(**key))
                .count();
            if logical
                .working_set_bytes
                .checked_add(extra_logical)
                .is_none_or(|n| n > consumer.limits().max_working_set_bytes)
                || logical.resources.saturating_add(extra_logical_count)
                    > consumer.limits().max_resources
            {
                return Err(ResourceBudgetError::ConsumerBudgetExceeded.into());
            }
            let extra_physical = requests
                .iter()
                .filter(|(key, _)| budget.resource_info(**key).is_none())
                .try_fold(0u64, |n, (_, i)| {
                    n.checked_add(i.bytes).ok_or(ResourceBudgetError::Overflow)
                })?;
            let extra_physical_count = requests
                .keys()
                .filter(|key| budget.resource_info(**key).is_none())
                .count();
            let reclaim = pool.reclaimable_bytes();
            let reclaim_count = pool.reclaimable_entries() + auxiliary.reclaimable_entries();
            if stats
                .physical_bytes
                .saturating_sub(reclaim)
                .checked_add(extra_physical)
                .is_none_or(|n| n > budget.limits().max_physical_bytes)
                || stats
                    .physical_resources
                    .saturating_sub(reclaim_count)
                    .saturating_add(extra_physical_count)
                    > budget.limits().max_resources
                || reclaim_count == 0
            {
                return Err(error.into());
            }
            pool.clear_unused();
            auxiliary.clear_unused();
        }
    }
    attempt().map_err(Into::into)
}

impl GaussianRenderer {
    pub fn streamed_status(&self) -> GaussianResourceStatus {
        self.streamed_status
    }
    pub fn cpu_preparation_pending(&self) -> bool {
        self.streamed_status.cpu_preparation_pending
    }
    pub fn budget_deferred(&self) -> bool {
        self.streamed_status.budget_deferred
    }
    pub fn cancel_streamed(&mut self) {
        self.streamed.take();
        self.streamed_latest.take();
        self.streamed_status = Default::default();
    }
    /// Publishes only complete frozen candidates. The caller must use returned.camera() for
    /// accompanying geometry/floor rendering. None keeps the previous output image unchanged.
    pub fn prepare_managed_with_budget(
        &mut self,
        cloud: Arc<GaussianCloud>,
        camera: GaussianCamera,
        budget: &mut FrameResourceBudget,
    ) -> Result<Option<Arc<PreparedGaussian>>, GaussianRenderError> {
        validate_camera(camera)?;
        if cloud.is_empty() || cloud.len() > MAX_GAUSSIANS || cloud.sh_degree() > 3 {
            return Err(GaussianRenderError::Budget);
        }
        if self.managed.is_none() {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        if self
            .streamed
            .as_ref()
            .is_some_and(|p| p.cloud.fingerprint() != cloud.fingerprint())
        {
            self.cancel_streamed();
        }
        if self.streamed.is_none()
            && self.current_fingerprint == Some(cloud.fingerprint())
            && self.current.as_ref().is_some_and(|p| p.camera == camera)
        {
            self.streamed_latest.take();
            self.streamed_status = Default::default();
            return Ok(self.current.clone());
        }
        self.streamed_latest = Some((cloud.clone(), camera));
        let mut pending = match self.streamed.take() {
            Some(p) => p,
            None => Pending::new(self, cloud, camera)?,
        };
        pending.latest = camera;
        match pending.advance(self, budget) {
            Ok(Some(prepared)) => {
                let prepared = Arc::new(prepared);
                self.current_fingerprint = Some(pending.cloud.fingerprint());
                self.current = Some(prepared.clone());
                let latest = pending.latest;
                let cloud = pending.cloud.clone();
                let used = pending.status.cpu_prepared_bytes;
                drop(pending);
                self.streamed_status = GaussianResourceStatus {
                    cpu_prepared_bytes: used,
                    ..Default::default()
                };
                if latest != prepared.camera {
                    self.streamed_status.pending = true;
                    self.streamed_status.cpu_preparation_pending = true;
                    self.streamed_status.budget_deferred = true;
                    // Advance the latest queued camera immediately when this frame has capacity,
                    // so a paused viewer gets a real progress signal rather than an idle spin.
                    if let Ok(mut next) = Pending::new(self, cloud, latest) {
                        match next.advance(self, budget) {
                            Ok(_) => {}
                            Err(_) => {
                                next.status.budget_deferred = true;
                            }
                        }
                        self.streamed_status.cpu_prepared_bytes += next.status.cpu_prepared_bytes;
                        self.streamed = Some(next);
                    }
                } else {
                    self.streamed_latest.take();
                }
                Ok(Some(prepared))
            }
            Ok(None) => {
                self.streamed_status = pending.status;
                self.streamed = Some(pending);
                Ok(None)
            }
            Err(error) => {
                self.streamed_status = pending.status;
                self.streamed_status.pending = true;
                self.streamed_status.budget_deferred = true;
                if !matches!(
                    error,
                    GaussianRenderError::CpuBudgetTooSmall { .. }
                        | GaussianRenderError::InvalidCamera
                        | GaussianRenderError::Budget
                ) {
                    self.streamed = Some(pending);
                } else {
                    self.streamed_status.pending = false;
                    self.streamed_status.cpu_preparation_pending = false;
                }
                Err(error)
            }
        }
    }
}
