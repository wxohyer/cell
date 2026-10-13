//! Frame-budgeted FX preparation. Immutable sources upload through the shared scheduler;
//! camera/order/instances are published only as one complete frozen sample.
use super::*;
use crate::core::{
    frame_resources::FrameResourceBudget,
    gpu_texture::adopt_uploaded_texture,
    upload_scheduler::{UploadHandle, UploadPriority, UploadScheduler, UploadStatus},
};
use std::sync::{Mutex, Weak};

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectResourceWarning {
    pub instance_id: u64,
    pub message: String,
}
struct PackPool {
    jobs: Mutex<BTreeMap<PhysicalKey, Weak<Mutex<PackJob>>>>,
}
impl PackPool {
    fn new() -> Self {
        Self {
            jobs: Mutex::new(BTreeMap::new()),
        }
    }
    fn acquire(
        &self,
        key: PhysicalKey,
        plan: &GeometryPlan,
        scheduler: &UploadScheduler,
    ) -> Result<Arc<Mutex<PackJob>>, EffectRenderError> {
        let mut jobs = lock(&self.jobs);
        jobs.retain(|_, job| job.strong_count() > 0);
        if let Some(job) = jobs.get(&key).and_then(Weak::upgrade) {
            return Ok(job);
        }
        // Measured packed payload, independent of the caller-owned decoded cache. Shared jobs
        // retain this permit through their last scheduled source chunk, never through a domain Arc.
        let permit = scheduler.reserve_cpu_source(plan.bytes)?;
        let job = Arc::new(Mutex::new(PackJob {
            key,
            shape: plan.shape.clone(),
            source: plan.source.clone(),
            bytes: Vec::with_capacity(plan.bytes as usize),
            vertex: 0,
            index: 0,
            ready: None,
            permit,
        }));
        jobs.insert(key, Arc::downgrade(&job));
        Ok(job)
    }
}
struct PackJob {
    key: PhysicalKey,
    shape: SurfaceGeometry,
    source: Option<Arc<DecodedPrimitive>>,
    bytes: Vec<u8>,
    vertex: usize,
    index: usize,
    ready: Option<Arc<PreparedUpload>>,
    permit: Arc<crate::core::upload_scheduler::CpuSourceLease>,
}
impl PackJob {
    fn pump(&mut self, mut cap: u64) -> Result<u64, EffectRenderError> {
        if self.ready.is_some() {
            return Ok(0);
        }
        let initial = cap;
        let (vertices, indices) = geometry_counts(&self.shape, self.source.as_deref());
        while self.vertex < vertices && cap >= std::mem::size_of::<Vertex>() as u64 {
            let value = geometry_vertex(&self.shape, self.source.as_deref(), self.vertex);
            self.bytes.extend_from_slice(bytemuck::bytes_of(&value));
            self.vertex += 1;
            cap -= std::mem::size_of::<Vertex>() as u64;
        }
        while self.vertex == vertices && self.index < indices && cap >= 4 {
            self.bytes.extend_from_slice(
                &geometry_index(&self.shape, self.source.as_deref(), self.index).to_ne_bytes(),
            );
            self.index += 1;
            cap -= 4;
        }
        if self.vertex == vertices && self.index == indices {
            self.ready = Some(PreparedUpload::canonical_packed_buffer(
                Arc::new(std::mem::take(&mut self.bytes)),
                self.key,
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::INDEX,
                ResourceClass::Geometry,
                self.permit.clone(),
            )?);
        }
        Ok(initial - cap)
    }
}
#[derive(Default)]
struct PendingSource {
    pack: Option<Arc<Mutex<PackJob>>>,
    handle: Option<UploadHandle>,
    ready_hold: Option<ResourceLease>,
}
pub(super) struct StreamedEffects {
    pending: BTreeMap<PhysicalKey, PendingSource>,
    scheduler: Arc<UploadScheduler>,
    pack_pool: Arc<PackPool>,
    cpu_pending: bool,
    budget_deferred: bool,
    warnings: Vec<EffectResourceWarning>,
}
impl StreamedEffects {
    pub fn new(domain: &Arc<DeviceResources>) -> Result<Self, EffectRenderError> {
        Ok(Self {
            pending: BTreeMap::new(),
            scheduler: UploadScheduler::shared(domain)?,
            pack_pool: domain.shared(PackPool::new),
            cpu_pending: false,
            budget_deferred: false,
            warnings: Vec::new(),
        })
    }
    fn cancel(&mut self) {
        self.pending.clear();
        self.cpu_pending = false;
        self.budget_deferred = false;
        self.scheduler.collect_unused();
    }
}
impl Drop for StreamedEffects {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl EffectRenderer {
    pub fn cpu_preparation_pending(&self) -> bool {
        self.managed
            .as_ref()
            .is_some_and(|m| m.streamed.cpu_pending)
    }
    pub fn budget_deferred(&self) -> bool {
        self.managed
            .as_ref()
            .is_some_and(|m| m.streamed.budget_deferred)
    }
    pub fn pending_resources(&self) -> usize {
        self.managed.as_ref().map_or(0, |m| {
            m.streamed
                .pending
                .values()
                .filter(|p| p.ready_hold.is_none())
                .count()
        })
    }
    pub fn resource_warnings(&self) -> &[EffectResourceWarning] {
        self.managed
            .as_ref()
            .map_or(&[], |m| m.streamed.warnings.as_slice())
    }
    pub fn cancel_pending_uploads(&mut self) {
        if let Some(managed) = &mut self.managed {
            managed.streamed.cancel();
        }
    }
    /// Formal host path. None means keep the previously accepted mechanical pose/FX pair:
    /// sources are still uploading or the current frame lacks temporary dynamic allowance.
    /// This never pumps the device queue. The host pumps once after all view preparations.
    /// Malformed resource namespaces are isolated per instance; authority was checked by the host.
    pub fn prepare_managed_with_budget(
        &mut self,
        inputs: &[EffectRenderInput<'_>],
        camera: EffectCamera,
        budget: &mut FrameResourceBudget,
    ) -> Result<Option<PreparedEffects>, EffectRenderError> {
        if budget.stats().upload_pump_calls != 0 {
            return Err(crate::core::frame_resources::FrameResourceError::AlreadyPumped.into());
        }
        validate_camera(camera)?;
        if inputs.len() > self.limits.max_instances {
            return Err(EffectRenderError::Budget("instances"));
        }
        let mut ids = BTreeSet::new();
        let mut valid = Vec::new();
        let mut warnings = Vec::new();
        for input in inputs {
            if !ids.insert(input.instance_id) {
                return Err(EffectRenderError::Invalid("duplicate instance identity"));
            }
            match self.collect_cpu_frame(std::slice::from_ref(input), camera, true) {
                Ok(_) => valid.push(*input),
                Err(EffectRenderError::Invalid(message)) => warnings.push(EffectResourceWarning {
                    instance_id: input.instance_id,
                    message: message.into(),
                }),
                Err(EffectRenderError::Missing(message)) => warnings.push(EffectResourceWarning {
                    instance_id: input.instance_id,
                    message,
                }),
                Err(EffectRenderError::Budget(message)) => warnings.push(EffectResourceWarning {
                    instance_id: input.instance_id,
                    message: message.into(),
                }),
                Err(EffectRenderError::Upload(UploadError::Invalid(message))) => {
                    warnings.push(EffectResourceWarning {
                        instance_id: input.instance_id,
                        message: message.into(),
                    })
                }
                Err(error) => return Err(error),
            }
        }
        let (mut cpu, particles, surfaces) = self.collect_cpu_frame(&valid, camera, true)?;
        let required = (particles + surfaces).max(1) as u64
            * std::mem::size_of::<Instance>() as u64
            + 64
            + cpu.volumes.len() as u64 * volume::UNIFORM_BYTES;
        let managed = self
            .managed
            .as_mut()
            .ok_or(EffectRenderError::Invalid("managed resource domain"))?;
        managed.streamed.warnings = warnings;
        managed.streamed.cpu_pending = false;
        managed.streamed.budget_deferred = false;
        if required > budget.limits().upload_bytes {
            managed.streamed.cancel();
            return Err(EffectRenderError::Budget(
                "FX sample exceeds entire frame upload allowance",
            ));
        }
        if !prepare_sources(managed, &mut cpu, required, budget)? {
            return Ok(None);
        }
        if required > budget.upload_remaining() {
            managed.streamed.budget_deferred = true;
            return Ok(None);
        }
        budget.reserve_dynamic_upload(required)?;
        // All typed sources are already resident. This path can allocate only the reserved frozen
        // buffers plus zero-byte-accounted GPU auxiliary objects, never immediate source uploads.
        let prepared = self.prepare_cpu_frame(cpu, particles, surfaces, camera)?;
        debug_assert_eq!(prepared.stats.frame_upload_bytes, required);
        debug_assert_eq!(prepared.stats.geometry_upload_bytes, 0);
        debug_assert_eq!(prepared.stats.texture_upload_bytes, 0);
        self.managed.as_mut().unwrap().streamed.cancel();
        Ok(Some(prepared))
    }
}
fn prepare_sources(
    managed: &mut ManagedRenderer,
    cpu: &mut CpuFrame,
    required: u64,
    budget: &mut FrameResourceBudget,
) -> Result<bool, EffectRenderError> {
    let ManagedRenderer {
        resources,
        consumer,
        textures,
        geometries,
        auxiliary,
        streamed,
        ..
    } = managed;
    let wanted: BTreeSet<_> = cpu
        .textures
        .keys()
        .chain(cpu.geometries.keys())
        .copied()
        .collect();
    streamed.pending.retain(|key, _| wanted.contains(key));
    streamed.scheduler.collect_unused();
    // CPU packing never holds the device allocation gate or a physical creator reservation.
    for (&key, plan) in &cpu.geometries {
        let entry = streamed.pending.entry(key).or_default();
        if plan.cached.is_some() || entry.handle.is_some() || entry.ready_hold.is_some() {
            continue;
        }
        let pack = match &entry.pack {
            Some(pack) => pack.clone(),
            None => {
                let pack = streamed.pack_pool.acquire(key, plan, &streamed.scheduler)?;
                entry.pack = Some(pack.clone());
                pack
            }
        };
        let mut pack = lock(&pack);
        let bytes = pack.pump(budget.cpu_prepare_remaining())?;
        budget.report_cpu_prepared(bytes)?;
        streamed.cpu_pending |= pack.ready.is_none();
    }
    // Validate/admit the complete target before creating any destination. Do not hold creator
    // reservations over CPU-only frames: another visible view must be able to advance shared work.
    let mut requests = BTreeMap::new();
    for (&key, plan) in &cpu.textures {
        requests.insert(
            key,
            ResourceInfo {
                class: ResourceClass::Texture,
                bytes: plan.bytes,
            },
        );
    }
    for (&key, plan) in &cpu.geometries {
        requests.insert(
            key,
            ResourceInfo {
                class: ResourceClass::Geometry,
                bytes: plan.bytes,
            },
        );
    }
    for item in &cpu.volumes {
        requests.insert(
            item.key,
            ResourceInfo {
                class: ResourceClass::Instance,
                bytes: volume::UNIFORM_BYTES,
            },
        );
    }
    if !cpu.volumes.is_empty() {
        requests.insert(volume::support_key(), auxiliary::info());
    }
    requests.insert(auxiliary::key(None), auxiliary::info());
    for draw in &cpu.draws {
        requests.insert(auxiliary::key(Some(draw.blend)), auxiliary::info());
    }
    requests.insert(
        private_frame_key(b"cell.fx.camera.v1")?,
        ResourceInfo {
            class: ResourceClass::Instance,
            bytes: 64,
        },
    );
    requests.insert(
        private_frame_key(b"cell.fx.instances.v1")?,
        ResourceInfo {
            class: ResourceClass::Instance,
            bytes: required - 64 - cpu.volumes.len() as u64 * volume::UNIFORM_BYTES,
        },
    );
    if requests.len() > resources.budget().limits().max_frame_pins {
        return Err(ResourceBudgetError::LimitExceeded("FX prepared pin count").into());
    }
    // Keep wanted pool entries alive through pressure-driven reclamation.
    let texture_holds: Vec<_> = cpu
        .textures
        .keys()
        .filter_map(|key| textures.peek(*key))
        .collect();
    let _support = auxiliary.support.peek(auxiliary::key(None));
    let _volume_support = (!cpu.volumes.is_empty())
        .then(|| auxiliary.volumes.peek(volume::support_key()))
        .flatten();
    let variants: BTreeSet<_> = cpu
        .draws
        .iter()
        .map(|draw| auxiliary::variant(draw.blend))
        .collect();
    let _pipelines: Vec<_> = variants
        .into_iter()
        .filter_map(|variant| {
            auxiliary
                .pipelines
                .peek(auxiliary::key(Some(auxiliary::blend(variant))))
        })
        .collect();
    let _transaction = resources.allocation_transaction();
    let mut reservations = reserve_managed_frame(
        resources.budget(),
        consumer,
        textures,
        geometries,
        auxiliary,
        &requests,
    )?;
    for key in wanted {
        let entry = streamed.pending.entry(key).or_default();
        let mut reservation = reservations.remove(&key);
        let existing = if let Some(plan) = cpu.geometries.get_mut(&key) {
            plan.cached = geometries.peek(key);
            plan.cached.is_some()
        } else {
            textures.peek(key).is_some()
        };
        if existing {
            entry.ready_hold = Some(reservation.take().unwrap().commit()?);
            entry.handle = None;
            entry.pack = None;
            continue;
        }
        if let Some(ready) = entry.handle.as_ref().and_then(UploadHandle::ready) {
            if let Some(plan) = cpu.geometries.get_mut(&key) {
                let buffer = ready
                    .resource
                    .buffer()
                    .ok_or(EffectRenderError::Invalid("uploaded FX geometry buffer"))?;
                let (vertex_count, index_count) =
                    geometry_counts(&plan.shape, plan.source.as_deref());
                let end = vertex_count as u64 * std::mem::size_of::<Vertex>() as u64;
                let allocation = Geometry {
                    _source: plan.source.clone(),
                    vertices: buffer.clone(),
                    vertex_range: 0..end,
                    indices: buffer.clone(),
                    index_range: end..plan.bytes,
                    count: index_count as u32,
                    center: plan.center,
                    bytes: plan.bytes,
                };
                plan.cached = Some(
                    geometries
                        .adopt_existing(allocation, ready.resource.physical_lease().clone())?,
                );
            } else {
                adopt_uploaded_texture(textures, &ready)?;
            }
            entry.ready_hold = Some(ready.lease);
            entry.handle = None;
            entry.pack = None;
            continue;
        }
        if let Some(handle) = &entry.handle {
            if matches!(handle.status(), UploadStatus::DeviceLost) {
                return Err(ResourceBudgetError::DeviceLost.into());
            }
            if !matches!(handle.status(), UploadStatus::Cancelled) {
                continue;
            }
            entry.handle = None;
        }
        let source = if cpu.geometries.contains_key(&key) {
            entry
                .pack
                .as_ref()
                .and_then(|pack| lock(pack).ready.clone())
        } else {
            Some(cpu.textures[&key].upload.clone())
        };
        if let Some(source) = source {
            match streamed.scheduler.enqueue_reserved(
                consumer,
                key,
                source,
                UploadPriority::Visible,
                &mut reservation,
            ) {
                Ok(handle) => entry.handle = Some(handle),
                Err(UploadError::Resources(ResourceBudgetError::Busy)) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    drop(texture_holds);
    Ok(streamed
        .pending
        .values()
        .all(|entry| entry.ready_hold.is_some()))
}

fn geometry_counts(shape: &SurfaceGeometry, source: Option<&DecodedPrimitive>) -> (usize, usize) {
    match shape {
        SurfaceGeometry::Quad { .. } => (4, 6),
        SurfaceGeometry::CylinderShell { segments, .. } => {
            ((*segments as usize + 1) * 2, *segments as usize * 6)
        }
        SurfaceGeometry::ModelPrimitive { .. } => {
            let source = source.unwrap();
            (source.positions.len(), source.indices.len())
        }
    }
}
fn geometry_vertex(
    shape: &SurfaceGeometry,
    source: Option<&DecodedPrimitive>,
    index: usize,
) -> Vertex {
    match shape {
        SurfaceGeometry::Quad { .. } => {
            const POS: [[f32; 3]; 4] = [
                [-0.5, 0.5, 0.],
                [0.5, 0.5, 0.],
                [-0.5, -0.5, 0.],
                [0.5, -0.5, 0.],
            ];
            const UV: [[f32; 2]; 4] = [[0., 0.], [1., 0.], [0., 1.], [1., 1.]];
            Vertex {
                position: POS[index],
                uv: UV[index],
            }
        }
        SurfaceGeometry::CylinderShell {
            radius,
            height,
            segments,
            pivot,
        } => {
            let center = match pivot {
                CylinderPivot::Center => 0.,
                CylinderPivot::Top => -height / 2.,
                CylinderPivot::Bottom => height / 2.,
            };
            let u = (index / 2) as f64 / *segments as f64;
            let theta = u * std::f64::consts::TAU;
            let v = (index % 2) as f32;
            let y = if index.is_multiple_of(2) {
                center + height / 2.
            } else {
                center - height / 2.
            };
            Vertex {
                position: [
                    (radius * theta.cos()) as f32,
                    y as f32,
                    (radius * theta.sin()) as f32,
                ],
                uv: [u as f32, v],
            }
        }
        SurfaceGeometry::ModelPrimitive { .. } => {
            let source = source.unwrap();
            Vertex {
                position: source.positions[index],
                uv: source.texcoords[0][index],
            }
        }
    }
}
fn geometry_index(shape: &SurfaceGeometry, source: Option<&DecodedPrimitive>, index: usize) -> u32 {
    match shape {
        SurfaceGeometry::Quad { .. } => [0, 2, 1, 1, 2, 3][index],
        SurfaceGeometry::CylinderShell { .. } => {
            let a = (index / 6 * 2) as u32;
            [a, a + 1, a + 2, a + 2, a + 1, a + 3][index % 6]
        }
        SurfaceGeometry::ModelPrimitive { .. } => source.unwrap().indices[index],
    }
}
pub(super) fn geometry_center(
    shape: &SurfaceGeometry,
    source: Option<&DecodedPrimitive>,
) -> [f64; 3] {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for i in 0..geometry_counts(shape, source).0 {
        let position = geometry_vertex(shape, source, i).position;
        for axis in 0..3 {
            lo[axis] = lo[axis].min(position[axis]);
            hi[axis] = hi[axis].max(position[axis]);
        }
    }
    std::array::from_fn(|axis| (lo[axis] as f64 + hi[axis] as f64) * 0.5)
}
