//! Incremental geometry packing and device uploads for the existing Static renderer.
//! Metadata/UV/pose validation is shared with synchronous compatibility updates; only sealed
//! decoded inputs are accepted here. No IO, decoding, whole-buffer copies or polling in pump.
use super::*;
use crate::core::upload_scheduler::{
    PreparedUpload, UploadError, UploadHandle, UploadPriority, UploadPumpReport, UploadScheduler,
};
use std::sync::{
    Mutex, Weak,
    atomic::{AtomicU64, Ordering},
};

#[derive(Debug, thiserror::Error)]
pub enum StreamedResourceError {
    #[error(transparent)]
    Static(#[from] StaticRenderError),
    #[error(transparent)]
    Upload(#[from] UploadError),
    #[error("CPU pack budget must allow one vertex (88 bytes)")]
    CpuBudgetTooSmall,
    #[error("pending CPU packed source budget exceeded")]
    CpuSourceBudget,
    #[error(transparent)]
    Frame(#[from] crate::core::frame_resources::FrameResourceError),
    #[error("material/pose upload {required} bytes exceeds whole frame allowance {limit} bytes")]
    CommitBudgetExceeded { required: u64, limit: u64 },
}
impl From<ResourceBudgetError> for StreamedResourceError {
    fn from(value: ResourceBudgetError) -> Self {
        Self::Static(value.into())
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamedResourceStatus {
    pub generation: u64,
    pub pending: bool,
    pub cpu_preparation_pending: bool,
    pub total_resources: usize,
    pub ready_resources: usize,
    /// Logical full destination bytes, including uploads that are not drawable yet.
    pub destination_bytes: u64,
    /// Shared packed CPU allocation capacities alive on this device (not decoded source cache).
    pub cpu_packed_source_bytes: u64,
    pub commit_upload_bytes: u64,
}
#[derive(Clone, Debug, Default)]
pub struct StreamedPumpReport {
    pub cpu_packed_bytes: u64,
    pub device_upload: UploadPumpReport,
    pub status: StreamedResourceStatus,
    pub committed: bool,
    pub commit_upload_bytes: u64,
    pub blocked: Option<String>,
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}
struct PackedPermit {
    budget: Arc<PackedBudget>,
    bytes: u64,
    _global: Option<Arc<crate::core::upload_scheduler::CpuSourceLease>>,
}
struct PackedBudget {
    bytes: AtomicU64,
    max: u64,
}
impl Drop for PackedPermit {
    fn drop(&mut self) {
        self.budget.bytes.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
struct PackPool {
    jobs: Mutex<BTreeMap<PhysicalKey, Weak<Mutex<PackJob>>>>,
    budget: Arc<PackedBudget>,
    scheduler: Option<Arc<UploadScheduler>>,
}
impl PackPool {
    fn new(max: u64) -> Self {
        Self {
            jobs: Mutex::new(BTreeMap::new()),
            budget: Arc::new(PackedBudget {
                bytes: AtomicU64::new(0),
                max,
            }),
            scheduler: None,
        }
    }
    fn with_scheduler(scheduler: Arc<UploadScheduler>) -> Self {
        let mut pool = Self::new(scheduler.limits().max_source_bytes);
        pool.scheduler = Some(scheduler);
        pool
    }
    fn acquire(
        &self,
        key: PhysicalKey,
        decoded: Arc<VerifiedPrimitive>,
        bytes: u64,
    ) -> Result<Arc<Mutex<PackJob>>, StreamedResourceError> {
        let mut jobs = lock(&self.jobs);
        jobs.retain(|_, job| job.strong_count() > 0);
        if let Some(job) = jobs.get(&key).and_then(Weak::upgrade) {
            return Ok(job);
        }
        let global = self
            .scheduler
            .as_ref()
            .map(|scheduler| scheduler.reserve_cpu_source(bytes))
            .transpose()?;
        self.budget
            .bytes
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                current.checked_add(bytes).filter(|v| *v <= self.budget.max)
            })
            .map_err(|_| StreamedResourceError::CpuSourceBudget)?;
        let permit = Arc::new(PackedPermit {
            budget: self.budget.clone(),
            bytes,
            _global: global,
        });
        let job = Arc::new(Mutex::new(PackJob {
            key,
            decoded,
            bytes: Vec::with_capacity(bytes as usize),
            stage: 0,
            index: 0,
            bounds: Bounds {
                min: [f64::INFINITY; 3],
                max: [f64::NEG_INFINITY; 3],
            },
            ready: None,
            _permit: permit,
        }));
        jobs.insert(key, Arc::downgrade(&job));
        Ok(job)
    }
}
struct PackJob {
    key: PhysicalKey,
    decoded: Arc<VerifiedPrimitive>,
    bytes: Vec<u8>,
    stage: u8,
    index: usize,
    bounds: Bounds,
    ready: Option<Arc<PreparedUpload>>,
    _permit: Arc<PackedPermit>,
}
impl PackJob {
    fn pump(&mut self, mut cap: u64) -> Result<u64, StreamedResourceError> {
        let initial = cap;
        let stages = if has_wire_indices(self.key) { 4 } else { 3 };
        while self.stage < stages {
            let (count, size) = match self.stage {
                0 => (self.decoded.positions.len(), std::mem::size_of::<Vertex>()),
                1 => (
                    self.decoded.positions.len(),
                    std::mem::size_of::<SkinVertex>(),
                ),
                2 => (self.decoded.indices.len(), 4),
                _ => (self.decoded.indices.len() / 3, 24),
            };
            if self.index == count {
                self.stage += 1;
                self.index = 0;
                continue;
            }
            if cap < size as u64 {
                break;
            }
            let take = ((cap / size as u64) as usize).min(count - self.index);
            for i in self.index..self.index + take {
                match self.stage {
                    0 => {
                        let position = self.decoded.positions[i];
                        for (axis, value) in position.into_iter().enumerate() {
                            self.bounds.min[axis] = self.bounds.min[axis].min(value as f64);
                            self.bounds.max[axis] = self.bounds.max[axis].max(value as f64);
                        }
                        let vertex = Vertex {
                            position,
                            normal: self.decoded.normals.as_ref().map_or([0.; 3], |v| v[i]),
                            tangent: self.decoded.tangents.as_ref().map_or([0.; 4], |v| v[i]),
                            color: self.decoded.colors.as_ref().map_or([1.; 4], |v| v[i]),
                            uv: std::array::from_fn(|set| {
                                self.decoded.texcoords.get(set).map_or([0.; 2], |uv| uv[i])
                            }),
                        };
                        self.bytes.extend_from_slice(bytemuck::bytes_of(&vertex));
                    }
                    1 => {
                        let joints = self.decoded.joints.as_ref().map_or([0; 4], |v| v[i]);
                        let weights = self
                            .decoded
                            .weights
                            .as_ref()
                            .map_or([1., 0., 0., 0.], |v| v[i]);
                        let vertex = SkinVertex {
                            influences: std::array::from_fn(|lane| {
                                u32::from(joints[lane])
                                    | (((weights[lane].clamp(0., 1.) * 65535.).round() as u32)
                                        << 16)
                            }),
                        };
                        self.bytes.extend_from_slice(bytemuck::bytes_of(&vertex));
                    }
                    2 => self
                        .bytes
                        .extend_from_slice(&self.decoded.indices[i].to_ne_bytes()),
                    _ => {
                        let i = 3 * i;
                        let [a, b, c] = self.decoded.indices[i..i + 3].try_into().unwrap();
                        self.bytes
                            .extend_from_slice(bytemuck::cast_slice(&[a, b, b, c, c, a]));
                    }
                }
            }
            self.index += take;
            cap -= take as u64 * size as u64;
        }
        if self.stage == stages && self.ready.is_none() {
            let packed = Arc::new(std::mem::take(&mut self.bytes));
            self.ready = Some(PreparedUpload::canonical_packed_buffer(
                packed,
                self.key,
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::INDEX,
                ResourceClass::Geometry,
                self._permit.clone(),
            )?);
        }
        Ok(initial - cap)
    }
}
enum UploadInput {
    Geometry {
        decoded: Arc<VerifiedPrimitive>,
        pack: Option<Arc<Mutex<PackJob>>>,
    },
    Texture(Arc<VerifiedTextureMips>),
}
struct PendingResource {
    key: PhysicalKey,
    info: ResourceInfo,
    input: UploadInput,
    reservation: Option<Reservation>,
    handle: Option<UploadHandle>,
    ready: bool,
}
pub(super) struct PendingUpdate {
    generation: u64,
    pub(super) prepared: Option<PreparedUpdate>,
    resources: Vec<PendingResource>,
    scheduler: Arc<UploadScheduler>,
    pack_pool: Arc<PackPool>,
    holds: Vec<ResourceLease>,
    destination_bytes: u64,
    total_resources: usize,
}
impl Drop for PendingUpdate {
    fn drop(&mut self) {
        for resource in &self.resources {
            if let Some(handle) = &resource.handle {
                let _ = self.scheduler.cancel(handle);
            }
        }
        self.scheduler.collect_unused();
    }
}
impl PendingUpdate {
    fn status(&self) -> StreamedResourceStatus {
        StreamedResourceStatus {
            generation: self.generation,
            pending: self.prepared.is_some(),
            cpu_preparation_pending: self.resources.iter().any(|r| {
                !r.ready
                    && r.handle.is_none()
                    && match &r.input {
                        UploadInput::Geometry { pack, .. } => {
                            pack.as_ref().is_none_or(|job| lock(job).ready.is_none())
                        }
                        _ => false,
                    }
            }),
            total_resources: self.total_resources,
            ready_resources: self.total_resources
                - self.resources.iter().filter(|r| !r.ready).count(),
            destination_bytes: self.destination_bytes,
            cpu_packed_source_bytes: self.pack_pool.budget.bytes.load(Ordering::Acquire),
            commit_upload_bytes: 0,
        }
    }
}
fn reserve_streamed_candidate(
    budget: &DeviceBudget,
    consumer: &ConsumerLease,
    geometry_pool: &GeometryPool,
    texture_pool: &TexturePool,
    requests: &BTreeMap<PhysicalKey, ResourceInfo>,
) -> Result<BTreeMap<PhysicalKey, Reservation>, StaticRenderError> {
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
            let reclaim = geometry_pool.reclaimable_bytes() + texture_pool.reclaimable_bytes();
            let reclaim_count =
                geometry_pool.reclaimable_entries() + texture_pool.reclaimable_entries();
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
            geometry_pool.clear_unused();
            texture_pool.clear_unused();
        }
    }
    attempt().map_err(Into::into)
}

impl StaticSceneRenderer {
    /// Starts a replacement from one authorized frozen snapshot. It must already expose sealed
    /// decoded resources; this route never performs synchronous fallback decoding. No GPU copies.
    /// Queue priority follows view purpose; execution play/pause never changes it implicitly.
    pub fn set_streamed_upload_priority(&mut self, priority: UploadPriority) {
        self.streamed_upload_priority = priority;
        if let Some(pending) = &mut self.streamed {
            for resource in &pending.resources {
                if let Some(handle) = &resource.handle {
                    let _ = pending.scheduler.set_priority(handle, priority);
                }
            }
        }
    }
    pub fn begin_streamed_update(
        &mut self,
        projection: &SceneProjection,
        source: &dyn SceneRenderSource,
    ) -> Result<StreamedResourceStatus, StreamedResourceError> {
        let lights = super::area_lighting::render_lights(projection)?;
        let mut prepared = self.prepare_update(
            projection.draws.iter().map(RenderDraw::from),
            &lights,
            source,
            true,
            None,
        )?;
        prepared.lines = super::super::lines::collect(projection)?;
        prepared.stats.line_segments = prepared.lines.iter().map(|line| line.segment_count()).sum();
        self.begin_streamed_prepared(prepared)
    }
    /// Updates animation/pose while retaining matching in-progress CPU packs and GPU transfers.
    pub fn update_streamed_projection(
        &mut self,
        projection: &SceneProjection,
        source: &dyn SceneRenderSource,
    ) -> Result<StreamedResourceStatus, StreamedResourceError> {
        self.begin_streamed_update(projection, source)
    }
    pub fn streamed_cpu_preparation_pending(&self) -> bool {
        self.streamed_status().cpu_preparation_pending
    }
    pub const fn minimum_cpu_prepare_bytes() -> u64 {
        std::mem::size_of::<Vertex>() as u64
    }
    pub fn begin_streamed_models(
        &mut self,
        projections: &[ModelProjection],
        source: &dyn SceneRenderSource,
    ) -> Result<StreamedResourceStatus, StreamedResourceError> {
        self.begin_streamed_models_with_wireframe(projections, source, None)
    }
    /// Prepare triangle edge indices for one preview model while leaving companion projections
    /// (such as a preview floor) on the normal triangle representation.
    pub fn begin_streamed_models_with_wireframe(
        &mut self,
        projections: &[ModelProjection],
        source: &dyn SceneRenderSource,
        wireframe_model: Option<ResourceVersion>,
    ) -> Result<StreamedResourceStatus, StreamedResourceError> {
        if projections
            .iter()
            .any(|p| p.draws.iter().any(|d| d.geometry.model != p.model))
        {
            return Err(StaticRenderError::Missing("model projection identity").into());
        }
        let count = projections.iter().try_fold(0usize, |n, p| {
            n.checked_add(p.draws.len())
                .filter(|v| *v <= self.limits.max_draws)
                .ok_or(StaticRenderError::Budget("draws"))
        })?;
        let mut draws = Vec::with_capacity(count);
        draws.extend(
            projections
                .iter()
                .flat_map(|p| p.draws.iter().map(RenderDraw::from)),
        );
        let prepared =
            self.prepare_update(draws.into_iter(), &[], source, true, wireframe_model)?;
        self.begin_streamed_prepared(prepared)
    }
    pub(super) fn begin_streamed_prepared(
        &mut self,
        prepared: PreparedUpdate,
    ) -> Result<StreamedResourceStatus, StreamedResourceError> {
        let scheduler = UploadScheduler::shared(&self.resources)?;
        let pack_pool = self
            .resources
            .shared(|| PackPool::with_scheduler(scheduler.clone()));
        let mut specs = BTreeMap::new();
        for key in &prepared.geometry_keys {
            let physical = prepared.physical_geometry[key];
            let bytes = prepared
                .candidate_geometry
                .get(key)
                .map_or_else(|| prepared.new_geometry[key].2, |v| v.bytes);
            let decoded = prepared.new_geometry.get(key).map(|v| v.0.clone());
            specs.entry(physical).or_insert((
                ResourceInfo {
                    class: ResourceClass::Geometry,
                    bytes,
                },
                decoded,
                None,
            ));
        }
        for key in &prepared.texture_keys {
            let physical = prepared.physical_textures[key];
            let bytes = prepared.candidate_textures.get(key).map_or_else(
                || {
                    prepared.new_textures[key]
                        .iter()
                        .map(|m| m.bytes().len() as u64)
                        .sum()
                },
                |v| v.bytes,
            );
            specs.entry(physical).or_insert((
                ResourceInfo {
                    class: ResourceClass::Texture,
                    bytes,
                },
                None,
                prepared.new_textures.get(key).cloned(),
            ));
        }
        let domain = self.resources.clone();
        let _transaction = domain.allocation_transaction();
        // Keep every requested cache entry alive during feasible idle reclamation. Waiting
        // reservations are valid here: another view's staged producer owns the same destination.
        let _geometry_candidates: Vec<_> = specs
            .keys()
            .filter_map(|key| self.geometry_pool.peek(*key))
            .collect();
        let _texture_candidates: Vec<_> = specs
            .keys()
            .filter_map(|key| self.texture_pool.peek(*key))
            .collect();
        let requests = specs
            .iter()
            .map(|(key, (info, _, _))| (*key, *info))
            .collect();
        let mut admitted = reserve_streamed_candidate(
            domain.budget(),
            &self.consumer,
            &self.geometry_pool,
            &self.texture_pool,
            &requests,
        )?;
        let mut resources = Vec::new();
        let mut holds = Vec::new();
        let mut destination_bytes = 0;
        let total_resources = specs.len();
        for (key, (info, decoded, mips)) in specs {
            destination_bytes += info.bytes;
            let reservation = admitted
                .remove(&key)
                .expect("admitted streamed destination");
            let ready = match info.class {
                ResourceClass::Geometry => self.geometry_pool.peek(key).is_some(),
                _ => self.texture_pool.peek(key).is_some(),
            };
            if ready {
                holds.push(reservation.commit()?);
                continue;
            }
            let previous = self
                .streamed
                .as_ref()
                .and_then(|p| p.resources.iter().find(|r| r.key == key));
            let input = if let Some(decoded) = decoded {
                let pack = previous.and_then(|r| match &r.input {
                    UploadInput::Geometry { pack, .. } => pack.clone(),
                    _ => None,
                });
                UploadInput::Geometry { decoded, pack }
            } else {
                UploadInput::Texture(
                    mips.ok_or(StaticRenderError::Missing("streamed source changed"))?,
                )
            };
            // Capacity was preflighted as a complete batch. Do not retain a Create ticket
            // while CPU packing: a suspended background owner must not block a foreground
            // consumer of the same canonical upload. enqueue admits the full allocation.
            drop(reservation);
            let mut reservation = None;
            let mut handle = None;
            if previous.is_some_and(|r| r.handle.is_some()) {
                let upload = match &input {
                    UploadInput::Texture(mips) => {
                        Some(PreparedUpload::verified_rgba8_mips(mips.clone())?)
                    }
                    UploadInput::Geometry { pack, .. } => {
                        pack.as_ref().and_then(|job| lock(job).ready.clone())
                    }
                };
                if let Some(upload) = upload {
                    // Join with a distinct request before cancelling the old generation. Cloning
                    // its UploadHandle would share cancellation and discard the new request too.
                    match scheduler.enqueue_reserved(
                        &self.consumer,
                        key,
                        upload,
                        self.streamed_upload_priority,
                        &mut reservation,
                    ) {
                        Ok(joined) => handle = Some(joined),
                        Err(UploadError::Resources(ResourceBudgetError::Busy)) => {}
                        Err(error) => return Err(error.into()),
                    }
                }
            }
            resources.push(PendingResource {
                key,
                info,
                input,
                reservation,
                handle,
                ready: false,
            });
        }
        let generation = self.streamed_generation.wrapping_add(1);
        // Old pending requests are cancelled only after the replacement has fully validated and
        // reserved. Shared keys therefore keep their admission while a new generation takes over.
        let pending = PendingUpdate {
            generation,
            prepared: Some(prepared),
            resources,
            scheduler,
            pack_pool,
            holds,
            destination_bytes,
            total_resources,
        };
        self.streamed_generation = generation;
        self.streamed = Some(pending);
        drop(_transaction);
        Ok(self.streamed_status())
    }
    pub fn streamed_status(&self) -> StreamedResourceStatus {
        self.streamed
            .as_ref()
            .map_or(self.streamed_last_status, PendingUpdate::status)
    }
    pub fn cancel_streamed_update(&mut self) {
        self.streamed.take();
        self.streamed_last_status = StreamedResourceStatus {
            generation: self.streamed_generation,
            ..Default::default()
        };
    }
    /// Convenience for a single visible view: bounded CPU pack, one device-wide upload pump,
    /// then readiness/commit. Multi-view hosts should call prepare_streamed_uploads on views,
    /// pump the shared UploadScheduler once with their total frame cap, then finish_streamed_uploads.
    pub fn pump_streamed(
        &mut self,
        cpu_cap: u64,
        upload_cap: u64,
    ) -> Result<StreamedPumpReport, StreamedResourceError> {
        let mut report = self.prepare_streamed_uploads(cpu_cap)?;
        if let Some(pending) = &self.streamed {
            report.device_upload = pending.scheduler.pump(upload_cap)?;
        }
        report.committed = self.finish_streamed_uploads()?;
        report.status = self.streamed_status();
        if report.committed {
            report.commit_upload_bytes = report.status.commit_upload_bytes;
        }
        Ok(report)
    }
    pub fn prepare_streamed_uploads(
        &mut self,
        cpu_cap: u64,
    ) -> Result<StreamedPumpReport, StreamedResourceError> {
        if cpu_cap > 0 && cpu_cap < std::mem::size_of::<Vertex>() as u64 {
            return Err(StreamedResourceError::CpuBudgetTooSmall);
        }
        let mut report = StreamedPumpReport::default();
        let Some(pending) = &mut self.streamed else {
            return Ok(report);
        };
        let mut events = 0;
        for resource in &mut pending.resources {
            if resource.ready || resource.handle.is_some() {
                continue;
            }
            if events >= 32 {
                break;
            }
            events += 1;
            let cached = match resource.info.class {
                ResourceClass::Geometry => self.geometry_pool.peek(resource.key).is_some(),
                _ => self.texture_pool.peek(resource.key).is_some(),
            };
            if cached {
                if let Some(reservation) = resource.reservation.take() {
                    pending.holds.push(reservation.commit()?);
                } else {
                    pending.holds.push(
                        self.resources
                            .budget()
                            .reserve(&self.consumer, resource.key, resource.info)?
                            .commit()?,
                    );
                }
                resource.ready = true;
                continue;
            }
            let upload = match &mut resource.input {
                UploadInput::Texture(mips) => {
                    Some(PreparedUpload::verified_rgba8_mips(mips.clone())?)
                }
                UploadInput::Geometry { decoded, pack } => {
                    if pack.is_none() {
                        if cpu_cap - report.cpu_packed_bytes < std::mem::size_of::<Vertex>() as u64
                        {
                            continue;
                        }
                        match pending.pack_pool.acquire(
                            resource.key,
                            decoded.clone(),
                            resource.info.bytes,
                        ) {
                            Ok(job) => *pack = Some(job),
                            Err(error) => {
                                report.blocked = Some(error.to_string());
                                continue;
                            }
                        }
                    }
                    let mut job = lock(pack.as_ref().unwrap());
                    report.cpu_packed_bytes += job.pump(cpu_cap - report.cpu_packed_bytes)?;
                    job.ready.clone()
                }
            };
            if let Some(upload) = upload {
                match pending.scheduler.enqueue_reserved(
                    &self.consumer,
                    resource.key,
                    upload,
                    self.streamed_upload_priority,
                    &mut resource.reservation,
                ) {
                    Ok(handle) => resource.handle = Some(handle),
                    Err(error) => {
                        report.blocked = Some(error.to_string());
                    }
                }
            }
        }
        report.status = pending.status();
        Ok(report)
    }
    /// Does no uploads or waits. Only fence-complete destinations can enter the typed pools and
    /// accepted scene. The host must keep ordinary device completion polling active.
    pub fn finish_streamed_uploads(&mut self) -> Result<bool, StreamedResourceError> {
        self.finish_streamed_inner(None)
    }
    /// Formal frame path: reserves exact material/pose upload bytes before creating buffers.
    /// A commit larger than an entire frame is terminal and cancels its pending target; a
    /// temporarily exhausted frame preserves it for a later explicit retry.
    pub fn finish_streamed_uploads_with_budget(
        &mut self,
        budget: &mut crate::core::frame_resources::FrameResourceBudget,
    ) -> Result<bool, StreamedResourceError> {
        self.finish_streamed_inner(Some(budget))
    }
    fn estimate_commit_upload(&self, prepared: &PreparedUpdate) -> u64 {
        let mut unique_materials = std::collections::BTreeSet::new();
        let mut bytes = prepared
            .physical_materials
            .values()
            .filter(|key| {
                unique_materials.insert(**key) && self.material_pool.peek(**key).is_none()
            })
            .count() as u64
            * std::mem::size_of::<MaterialUniform>() as u64;
        if matches!(prepared.mode, PreparedUpdateMode::Materials(_)) {
            return bytes;
        }
        let mut seen: BTreeMap<PaletteKey, Vec<PaletteValues>> = BTreeMap::new();
        for (draw, _) in &prepared.draws {
            if let Some(values) = &draw.skin_palette {
                let key = palette_key(draw, values);
                if self.skin_palettes.get(&key).is_some_and(|variants| {
                    variants
                        .iter()
                        .any(|(old, _)| old.as_ref() == values.as_ref())
                }) {
                    continue;
                }
                let variants = seen.entry(key).or_default();
                if !variants.iter().any(|old| old.as_ref() == values.as_ref()) {
                    variants.push(values.clone());
                    bytes += SKIN_PALETTE_BYTES;
                }
            }
        }
        bytes
    }
    fn finish_streamed_inner(
        &mut self,
        budget: Option<&mut crate::core::frame_resources::FrameResourceBudget>,
    ) -> Result<bool, StreamedResourceError> {
        let Some(pending) = &mut self.streamed else {
            return Ok(false);
        };
        pending.scheduler.collect_completed();
        for resource in &mut pending.resources {
            if resource.ready {
                continue;
            }
            let Some(ready) = resource.handle.as_ref().and_then(UploadHandle::ready) else {
                continue;
            };
            match &resource.input {
                UploadInput::Texture(_) => {
                    crate::core::gpu_texture::adopt_uploaded_texture(&self.texture_pool, &ready)?;
                }
                UploadInput::Geometry { decoded, pack } => {
                    let vertex_end =
                        decoded.positions.len() as u64 * std::mem::size_of::<Vertex>() as u64;
                    let skin_end = vertex_end
                        + decoded.positions.len() as u64 * std::mem::size_of::<SkinVertex>() as u64;
                    let triangle_end = skin_end + decoded.indices.len() as u64 * 4;
                    let buffer = ready
                        .resource
                        .buffer()
                        .ok_or(StaticRenderError::Missing("uploaded geometry buffer"))?;
                    let bounds = lock(
                        pack.as_ref()
                            .ok_or(StaticRenderError::Missing("packed geometry metadata"))?,
                    )
                    .bounds;
                    let center = pending
                        .prepared
                        .as_ref()
                        .unwrap()
                        .new_geometry
                        .iter()
                        .find(|(key, _)| {
                            pending.prepared.as_ref().unwrap().physical_geometry[*key]
                                == resource.key
                        })
                        .unwrap()
                        .1
                        .1;
                    let geometry = Geometry {
                        vertices: GeometryBuffer {
                            buffer: buffer.clone(),
                            range: 0..vertex_end,
                        },
                        skin_vertices: GeometryBuffer {
                            buffer: buffer.clone(),
                            range: vertex_end..skin_end,
                        },
                        indices: GeometryBuffer {
                            buffer: buffer.clone(),
                            range: skin_end..triangle_end,
                        },
                        wire_indices: has_wire_indices(resource.key).then(|| GeometryBuffer {
                            buffer: buffer.clone(),
                            range: triangle_end..resource.info.bytes,
                        }),
                        index_count: decoded.indices.len() as u32,
                        uv_sets: decoded.texcoords.len(),
                        max_joint_index: decoded_max_joint(decoded),
                        center,
                        bounds,
                        bytes: resource.info.bytes,
                    };
                    self.geometry_pool
                        .adopt_existing(geometry, ready.resource.physical_lease().clone())?;
                }
            }
            pending.holds.push(ready.lease);
            resource.handle.take();
            resource.ready = true;
        }
        if pending.resources.iter().all(|r| r.ready) {
            // A transient commit admission failure retains the complete pending target for retry;
            // the copy here is metadata/Arc handles only, never geometry or texture payload bytes.
            let candidate = pending.prepared.as_ref().unwrap().clone();
            let required = self.estimate_commit_upload(&candidate);
            if let Some(budget) = budget {
                if required > budget.limits().upload_bytes {
                    let limit = budget.limits().upload_bytes;
                    self.cancel_streamed_update();
                    return Err(StreamedResourceError::CommitBudgetExceeded { required, limit });
                }
                budget.reserve_dynamic_upload(required)?;
            }
            self.commit_update(candidate)?;
            debug_assert!(
                required >= self.stats.material_upload_bytes + self.stats.skin_palette_upload_bytes
            );
            let mut pending = self.streamed.take().unwrap();
            pending.prepared.take();
            let mut status = pending.status();
            let pool = pending.pack_pool.clone();
            drop(pending);
            status.cpu_packed_source_bytes = pool.budget.bytes.load(Ordering::Acquire);
            status.commit_upload_bytes = required;
            self.streamed_last_status = status;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::projection::PrimitiveKey;
    use cell_3d::projection::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use db::{AssetId, BlobId};
    use math::core::Affine3d;
    use std::cell::Cell;
    fn local(value: &str) -> LocalId {
        LocalId::new(value).unwrap()
    }
    fn version(ids: &mut SequenceIdGenerator) -> ResourceVersion {
        ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        }
    }
    fn reference(version: ResourceVersion) -> AssetRef {
        AssetRef {
            asset: version.asset,
            revision: Some(version.revision),
        }
    }
    fn world(scale: [f64; 3], translation: [f64; 3]) -> Affine3d {
        Affine3d::from_scale_rotation_translation(scale, [0., 0., 0., 1.], translation)
    }
    fn append(bytes: &mut Vec<u8>, format: ElementFormat, values: Vec<u8>) -> TypedStream {
        let offset = bytes.len() as u64;
        let len = values.len() as u64;
        bytes.extend(values);
        TypedStream {
            format,
            count: 3,
            stride: format.size() as u32,
            chunks: vec![BlobSpan {
                role: "geometry".into(),
                offset,
                len,
            }],
        }
    }
    fn triangle() -> (ModelAsset, Vec<u8>) {
        let mut bytes = Vec::new();
        let positions = append(
            &mut bytes,
            ElementFormat::F32x3,
            [-0.8_f32, -0.8, 0., 0.8, -0.8, 0., 0., 0.8, 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        );
        let uv0 = append(
            &mut bytes,
            ElementFormat::F32x2,
            [0.25_f32; 6]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        );
        let uv1 = append(
            &mut bytes,
            ElementFormat::F32x2,
            [0.75_f32; 6]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        );
        let indices = append(
            &mut bytes,
            ElementFormat::U32,
            [0_u32, 1, 2]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
        );
        let model = ModelAsset {
            lighting: None,
            skinning: None,
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: vec![DataBlock {
                role: "geometry".into(),
                blob: BlobId::for_bytes(&bytes),
                len: bytes.len() as u64,
            }],
            nodes: vec![ModelNode {
                id: local("node"),
                name: "GPU triangle".into(),
                parent: None,
                transform: Transform::default(),
                mesh: Some(local("mesh")),
            }],
            meshes: vec![ModelMesh {
                id: local("mesh"),
                primitives: vec![MeshPrimitive {
                    id: local("primitive"),
                    positions,
                    normals: None,
                    tangents: None,
                    texcoords: vec![uv0, uv1],
                    colors: None,
                    indices,
                    material_slot: None,
                    joints: None,
                    weights: None,
                    bounds: Bounds {
                        min: [-1., -1., 0.],
                        max: [1., 1., 0.],
                    },
                }],
            }],
            material_slots: vec![],
        };
        model.validate().unwrap();
        (model, bytes)
    }
    fn unlit(color: [f64; 4], alpha: AlphaMode) -> MaterialAsset {
        MaterialAsset {
            model: MaterialModel::Unlit { color },
            alpha,
            double_sided: false,
            textures: vec![],
        }
    }
    fn binding(texture: ResourceVersion) -> TextureBinding {
        TextureBinding {
            id: local("base"),
            texture: AssetRef {
                asset: texture.asset,
                revision: None,
            },
            usage: TextureUsage::BaseColor,
            color_space: ColorSpace::Srgb,
            channels: TextureChannels::Rgba,
            uv_set: 0,
            transform: TextureTransform {
                offset: [0.; 2],
                scale: [1.; 2],
                rotation: 0.,
            },
            sampler: Sampler {
                wrap_u: WrapMode::ClampToEdge,
                wrap_v: WrapMode::ClampToEdge,
                min: FilterMode::Nearest,
                mag: FilterMode::Nearest,
                mip: None,
            },
        }
    }
    #[derive(Default)]
    struct Source {
        demand: cell_3d::display::ResourceDemand,
        verified_primitives: BTreeMap<PrimitiveKey, Arc<VerifiedPrimitive>>,
        verified_mips: BTreeMap<ResourceVersion, Arc<VerifiedTextureMips>>,
        models: BTreeMap<ResourceVersion, ModelAsset>,
        materials: BTreeMap<ResourceVersion, MaterialAsset>,
        textures: BTreeMap<ResourceVersion, TextureAsset>,
        heads: BTreeMap<AssetId, ResourceVersion>,
        blocks: BTreeMap<BlobId, Vec<u8>>,
        reads: Cell<usize>,
        ignore_pin: bool,
    }
    impl SceneRenderSource for Source {
        fn decoded_primitive(&self, key: &PrimitiveKey) -> Option<Arc<VerifiedPrimitive>> {
            self.verified_primitives.get(key).cloned()
        }
        fn decoded_mips(&self, version: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
            self.verified_mips.get(&version).cloned()
        }
        fn resource_demand(&self) -> cell_3d::display::ResourceDemand {
            self.demand
        }
        fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
            if !self.ignore_pin
                && let Some(revision) = r.revision
            {
                return Some(ResourceVersion {
                    asset: r.asset,
                    revision,
                });
            }
            self.heads.get(&r.asset).copied()
        }
        fn model(&self, v: ResourceVersion) -> Option<&ModelAsset> {
            self.models.get(&v)
        }
        fn material(&self, v: ResourceVersion) -> Option<&MaterialAsset> {
            self.materials.get(&v)
        }
        fn texture(&self, v: ResourceVersion) -> Option<&TextureAsset> {
            self.textures.get(&v)
        }
        fn block(&self, block: &DataBlock) -> Option<&[u8]> {
            self.reads.set(self.reads.get() + 1);
            self.blocks.get(&block.blob).map(Vec::as_slice)
        }
    }
    fn fixture(copies: usize) -> (Source, SceneProjection, u64, u64) {
        let mut ids = SequenceIdGenerator::new(9_000_000 + copies as u128 * 100);
        let mv = version(&mut ids);
        let mat = version(&mut ids);
        let tv = version(&mut ids);
        let (mut model, _) = triangle();
        let mut bytes = Vec::new();
        let mut positions = append(
            &mut bytes,
            ElementFormat::F32x3,
            [-0.8f32, -0.8, 0., 0.8, -0.8, 0., 0., 0.8, 0.]
                .into_iter()
                .cycle()
                .take(copies * 9)
                .flat_map(f32::to_le_bytes)
                .collect(),
        );
        positions.count = (copies * 3) as u64;
        let mut uv = append(&mut bytes, ElementFormat::F32x2, vec![0u8; copies * 3 * 8]);
        uv.count = (copies * 3) as u64;
        let mut indices = append(
            &mut bytes,
            ElementFormat::U32,
            (0..copies as u32 * 3).flat_map(u32::to_le_bytes).collect(),
        );
        indices.count = (copies * 3) as u64;
        let primitive = &mut model.meshes[0].primitives[0];
        primitive.positions = positions;
        primitive.texcoords = vec![uv];
        primitive.indices = indices;
        model.blocks[0] = DataBlock {
            role: "geometry".into(),
            blob: BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        };
        let key = PrimitiveKey {
            model: mv,
            primitive: local("primitive"),
        };
        let decoded = Arc::new(
            model
                .decode_verified_primitive(&key.primitive, 16 * 1024 * 1024, |_| {
                    Some(bytes.as_slice())
                })
                .unwrap(),
        );
        let pixels = [220u8, 20, 10, 255].repeat(64 * 64);
        let texture = TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: BlobId::for_bytes(&pixels),
                len: pixels.len() as u64,
            }],
            mips: vec![TextureMip {
                width: 64,
                height: 64,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset: 0,
                    len: pixels.len() as u64,
                }],
            }],
        };
        let mips = Arc::new(
            texture
                .decode_verified_mips(1024 * 1024, |_| Some(pixels.as_slice()))
                .unwrap(),
        );
        let mut material = unlit([1.; 4], AlphaMode::Opaque);
        material.textures.push(binding(tv));
        let source = Source {
            models: BTreeMap::from([(mv, model)]),
            materials: BTreeMap::from([(mat, material)]),
            textures: BTreeMap::from([(tv, texture)]),
            heads: BTreeMap::from([(mat.asset, mat), (tv.asset, tv)]),
            verified_primitives: BTreeMap::from([(key.clone(), decoded)]),
            verified_mips: BTreeMap::from([(tv, mips)]),
            ..Default::default()
        };
        let projection = SceneProjection {
            draws: vec![StaticDraw {
                section_plane: None,
                id: DrawIdentity {
                    component: ProjectedComponentId::Author(ids.generate()),
                    node: local("node"),
                    primitive: local("primitive"),
                },
                entity: ProjectedEntityId::Author(ids.generate()),
                geometry: key.into(),
                world: world([1.; 3], [0., 0., 0.5]),
                material: Some(reference(mat)),
                cast_shadows: false,
                receive_shadows: false,
                skin_palette: None,
            }],
            unique_primitives: 1,
            ..Default::default()
        };
        (
            source,
            projection,
            (copies * 3 * (std::mem::size_of::<Vertex>() + std::mem::size_of::<SkinVertex>() + 4))
                as u64,
            pixels.len() as u64,
        )
    }
    #[test]
    fn packing_is_byte_bounded_and_shared_without_a_finish_copy() {
        let (source, projection, bytes, _) = fixture(17);
        let key = projection.draws[0].geometry.model().unwrap();
        let decoded = source.decoded_primitive(key).unwrap();
        let physical = geometry_key(source.model(key.model).unwrap(), &key.primitive).unwrap();
        let pool = PackPool::new(bytes);
        let first = pool.acquire(physical, decoded.clone(), bytes).unwrap();
        let second = pool.acquire(physical, decoded, bytes).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(pool.budget.bytes.load(Ordering::Acquire), bytes);
        let mut total = 0;
        for _ in 0..10000 {
            let mut job = lock(&first);
            let n = job.pump(100).unwrap();
            assert!(n <= 100);
            total += n;
            if let Some(ready) = &job.ready {
                assert_eq!(ready.info().bytes, bytes);
                assert_eq!(ready.physical_key(), physical);
                assert_eq!(job.bytes.capacity(), 0);
                break;
            }
        }
        assert_eq!(total, bytes);
        let upload = lock(&first).ready.clone().unwrap();
        drop(first);
        drop(second);
        assert_eq!(
            pool.budget.bytes.load(Ordering::Acquire),
            bytes,
            "scheduler source retains its packed memory charge"
        );
        drop(upload);
        assert_eq!(pool.budget.bytes.load(Ordering::Acquire), 0);
    }
}
