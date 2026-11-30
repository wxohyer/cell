//! Byte-bounded, device-owned uploads. CPU validation/hash preparation happens before enqueue;
//! pump performs no IO, decoding, waiting, or GPU polling. Destinations become observable only
//! after their last tracked submission completes. Use one scheduler per device (it stores only
//! a Weak<DeviceResources>, so the device's typed service registry may own it).
use super::{
    device_resources::DeviceResources,
    resource_budget::{
        AllocationState, ConsumerBudgetLimits, ConsumerKind, ConsumerLease, DeviceBudget,
        PhysicalKey, PhysicalLease, Reservation, ResourceBudgetError, ResourceClass, ResourceInfo,
        ResourceLease,
    },
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use wgpu::util::DeviceExt;

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum UploadError {
    #[error("upload resource admission: {0}")]
    Resources(#[from] ResourceBudgetError),
    #[error("invalid upload: {0}")]
    Invalid(&'static str),
    #[error("upload scheduler is closed")]
    Closed,
    #[error("same physical key has different upload content or layout")]
    KeyConflict,
    #[error("upload pump byte budget must allow at least four bytes")]
    BudgetTooSmall,
    #[error("shared CPU upload-source/preparation memory budget exceeded")]
    CpuSourceBudget,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum UploadPriority {
    Background,
    Visible,
    Critical,
}
#[derive(Clone, Copy, Debug)]
pub struct UploadLimits {
    pub max_jobs: usize,
    pub max_source_bytes: u64,
    pub max_requests_per_job: usize,
    pub max_chunk_bytes: u64,
    pub max_chunks_per_pump: usize,
    pub aging_pumps: u64,
    pub staging_bytes: u64,
}
impl Default for UploadLimits {
    fn default() -> Self {
        Self {
            max_jobs: 512,
            max_source_bytes: 1024 * 1024 * 1024,
            max_requests_per_job: 256,
            max_chunk_bytes: 4 * 1024 * 1024,
            max_chunks_per_pump: 128,
            aging_pumps: 4,
            staging_bytes: 64 * 1024 * 1024,
        }
    }
}
#[derive(Clone)]
pub struct Rgba8UploadMip {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
}
enum MipPixels {
    Owned(Arc<[u8]>),
    Decoded(Arc<cell_3d::asset::DecodedTextureMip>),
}
struct SourceMip {
    width: u32,
    height: u32,
    pixels: MipPixels,
}
impl SourceMip {
    fn pixels(&self) -> &[u8] {
        match &self.pixels {
            MipPixels::Owned(bytes) => bytes,
            MipPixels::Decoded(mip) => mip.bytes(),
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type SourceOwner = dyn std::any::Any + Send + Sync;
#[cfg(target_arch = "wasm32")]
pub(crate) type SourceOwner = dyn std::any::Any;
struct CpuSourceBudget {
    used: AtomicU64,
    limit: u64,
}
/// Declared owned pack/sort/scratch payload. External decoded caches remain separately accounted;
/// this is not a measurement of allocator headers or all process memory.
pub(crate) struct CpuSourceLease {
    budget: Arc<CpuSourceBudget>,
    bytes: u64,
}
impl Drop for CpuSourceLease {
    fn drop(&mut self) {
        self.budget.used.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
impl CpuSourceBudget {
    fn reserve(self: &Arc<Self>, bytes: u64) -> Result<Arc<CpuSourceLease>, UploadError> {
        self.used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes).filter(|next| *next <= self.limit)
            })
            .map_err(|_| UploadError::CpuSourceBudget)?;
        Ok(Arc::new(CpuSourceLease {
            budget: self.clone(),
            bytes,
        }))
    }
}
enum BufferBytes {
    Slice(Arc<[u8]>),
    Packed(Arc<Vec<u8>>),
}
impl std::ops::Deref for BufferBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Slice(v) => v,
            Self::Packed(v) => v,
        }
    }
}
enum Source {
    Buffer {
        bytes: BufferBytes,
        usage: wgpu::BufferUsages,
    },
    Texture {
        mips: Vec<SourceMip>,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    },
}
impl Source {
    fn copy_quantum(&self) -> u64 {
        match self {
            Self::Texture {
                format: wgpu::TextureFormat::Rgba16Float,
                ..
            } => 8,
            _ => 4,
        }
    }
}
/// Immutable bytes plus validated layout and a once-computed identity. Cloning its Arc does not
/// repeat hashing. All views requesting one physical key must supply the same prepared identity.
pub struct PreparedUpload {
    source: Source,
    fingerprint: [u8; 32],
    info: ResourceInfo,
    canonical_key: Option<PhysicalKey>,
    _verified: Option<Arc<cell_3d::asset::VerifiedTextureMips>>,
    _owner: Option<Arc<SourceOwner>>,
}
impl PreparedUpload {
    pub fn buffer(
        bytes: Arc<[u8]>,
        usage: wgpu::BufferUsages,
        class: ResourceClass,
    ) -> Result<Arc<Self>, UploadError> {
        let allowed = wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::VERTEX
            | wgpu::BufferUsages::INDEX
            | wgpu::BufferUsages::UNIFORM
            | wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::INDIRECT;
        if bytes.is_empty() || !bytes.len().is_multiple_of(4) || !(usage - allowed).is_empty() {
            return Err(UploadError::Invalid(
                "buffer bytes/usage must support aligned COPY_DST",
            ));
        }
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        let mut hash = Sha256::new();
        hash.update(b"cell.upload.buffer.v1");
        hash.update(usage.bits().to_le_bytes());
        hash.update([class as u8]);
        hash.update(&bytes);
        Ok(Arc::new(Self {
            info: ResourceInfo {
                class,
                bytes: bytes.len() as u64,
            },
            fingerprint: hash.finalize().into(),
            source: Source::Buffer {
                bytes: BufferBytes::Slice(bytes),
                usage,
            },
            canonical_key: None,
            _verified: None,
            _owner: None,
        }))
    }
    /// Only the renderer's sealed, incremental geometry packer may supply a canonical buffer
    /// identity. It retains its packed-memory permit until the scheduler releases the source.
    /// Arc<Vec> avoids a full allocation/copy when the final CPU chunk finishes.
    pub(crate) fn canonical_packed_buffer(
        bytes: Arc<Vec<u8>>,
        key: PhysicalKey,
        usage: wgpu::BufferUsages,
        class: ResourceClass,
        owner: Arc<SourceOwner>,
    ) -> Result<Arc<Self>, UploadError> {
        if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
            return Err(UploadError::Invalid("packed buffer alignment"));
        }
        Ok(Arc::new(Self {
            info: ResourceInfo {
                class,
                bytes: bytes.len() as u64,
            },
            fingerprint: key.digest,
            canonical_key: Some(key),
            _verified: None,
            _owner: Some(owner),
            source: Source::Buffer {
                bytes: BufferBytes::Packed(bytes),
                usage: usage | wgpu::BufferUsages::COPY_DST,
            },
        }))
    }
    pub fn rgba8_mips(
        mips: Vec<Rgba8UploadMip>,
        srgb: bool,
        usage: wgpu::TextureUsages,
    ) -> Result<Arc<Self>, UploadError> {
        let Some(first) = mips.first() else {
            return Err(UploadError::Invalid("empty mip chain"));
        };
        if first.width == 0
            || first.height == 0
            || mips.len() > (u32::BITS - first.width.max(first.height).leading_zeros()) as usize
        {
            return Err(UploadError::Invalid("invalid mip chain dimensions"));
        }
        let allowed = wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT;
        if !(usage - allowed).is_empty() {
            return Err(UploadError::Invalid("unsupported RGBA8 texture usage"));
        }
        let usage = usage | wgpu::TextureUsages::COPY_DST;
        let mut hash = Sha256::new();
        hash.update(b"cell.upload.rgba8-dual.v2");
        hash.update([srgb as u8]);
        hash.update(usage.bits().to_le_bytes());
        let mut bytes = 0u64;
        for (level, mip) in mips.iter().enumerate() {
            let length = u64::from(mip.width)
                .checked_mul(u64::from(mip.height))
                .and_then(|n| n.checked_mul(4))
                .ok_or(UploadError::Invalid("texture size overflow"))?;
            if mip.width != (first.width >> level).max(1)
                || mip.height != (first.height >> level).max(1)
                || length != mip.pixels.len() as u64
            {
                return Err(UploadError::Invalid(
                    "mip layout does not match complete RGBA8 rows",
                ));
            }
            bytes = bytes
                .checked_add(length)
                .ok_or(UploadError::Invalid("mip size overflow"))?;
            hash.update(mip.width.to_le_bytes());
            hash.update(mip.height.to_le_bytes());
            hash.update(&mip.pixels);
        }
        Ok(Arc::new(Self {
            source: Source::Texture {
                mips: mips
                    .into_iter()
                    .map(|mip| SourceMip {
                        width: mip.width,
                        height: mip.height,
                        pixels: MipPixels::Owned(mip.pixels),
                    })
                    .collect(),
                format: if srgb {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                } else {
                    wgpu::TextureFormat::Rgba8Unorm
                },
                usage,
            },
            fingerprint: hash.finalize().into(),
            info: ResourceInfo {
                class: ResourceClass::Texture,
                bytes,
            },
            canonical_key: None,
            _verified: None,
            _owner: None,
        }))
    }
    /// A validated plain decoded base level. Its pixels stay in the caller's original Arc;
    /// this constructor hashes once and never claims a sealed canonical asset identity.
    pub fn decoded_rgba8_base(
        mip: Arc<cell_3d::asset::DecodedTextureMip>,
    ) -> Result<Arc<Self>, UploadError> {
        if mip.format() != cell_3d::asset::PixelFormat::Rgba8Unorm {
            return Err(UploadError::Invalid(
                "RGBA8 base consumer does not support RGBA16F",
            ));
        }
        let bytes = u64::from(mip.width)
            .checked_mul(u64::from(mip.height))
            .and_then(|n| n.checked_mul(4))
            .ok_or(UploadError::Invalid("decoded base level size overflow"))?;
        if mip.width == 0 || mip.height == 0 || bytes != mip.bytes().len() as u64 {
            return Err(UploadError::Invalid("decoded base level dimensions/bytes"));
        }
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let mut hash = Sha256::new();
        hash.update(b"cell.upload.rgba8-dual.v2");
        hash.update([1]);
        hash.update(usage.bits().to_le_bytes());
        hash.update(mip.width.to_le_bytes());
        hash.update(mip.height.to_le_bytes());
        hash.update(mip.bytes());
        Ok(Arc::new(Self {
            fingerprint: hash.finalize().into(),
            info: ResourceInfo {
                class: ResourceClass::Texture,
                bytes,
            },
            canonical_key: None,
            _verified: None,
            _owner: None,
            source: Source::Texture {
                mips: vec![SourceMip {
                    width: mip.width,
                    height: mip.height,
                    pixels: MipPixels::Decoded(mip),
                }],
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage,
            },
        }))
    }
    /// Canonical sealed decoder output, retaining the original mip allocations and exact
    /// Static/FX sRGB+linear representation key. No byte cloning or repeat hashing.
    pub fn verified_rgba8_mips(
        verified: Arc<cell_3d::asset::VerifiedTextureMips>,
    ) -> Result<Arc<Self>, UploadError> {
        if verified
            .first()
            .is_some_and(|m| m.format() != cell_3d::asset::PixelFormat::Rgba8Unorm)
        {
            return Err(UploadError::Invalid(
                "RGBA8 consumer does not support RGBA16F texture",
            ));
        }
        Self::verified_texture_mips(verified)
    }
    /// Format-aware sealed decoder output. RGBA8 keeps its exact legacy key and
    /// dual views; RGBA16F is intrinsic linear with a distinct representation.
    pub fn verified_texture_mips(
        verified: Arc<cell_3d::asset::VerifiedTextureMips>,
    ) -> Result<Arc<Self>, UploadError> {
        if verified.is_empty() {
            return Err(UploadError::Invalid("empty verified mip chain"));
        }
        let bytes = verified
            .iter()
            .try_fold(0u64, |sum, mip| sum.checked_add(mip.bytes().len() as u64))
            .ok_or(UploadError::Invalid("verified mip size overflow"))?;
        let fingerprint = *verified.fingerprint().as_bytes();
        let format = verified[0].format();
        let key = super::gpu_texture::texture_key_from_format_fingerprint(format, fingerprint);
        let mips = verified
            .iter()
            .map(|mip| SourceMip {
                width: mip.width,
                height: mip.height,
                pixels: MipPixels::Decoded(mip.clone()),
            })
            .collect();
        Ok(Arc::new(Self {
            source: Source::Texture {
                mips,
                format: match format {
                    cell_3d::asset::PixelFormat::Rgba8Unorm => wgpu::TextureFormat::Rgba8UnormSrgb,
                    cell_3d::asset::PixelFormat::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            },
            fingerprint,
            info: ResourceInfo {
                class: ResourceClass::Texture,
                bytes,
            },
            canonical_key: Some(key),
            _verified: Some(verified),
            _owner: None,
        }))
    }
    /// Plain inputs use their own content/layout identity. Only the sealed verified constructor
    /// can claim the canonical texture representation consumed by Static/FX.
    pub fn physical_key(&self) -> PhysicalKey {
        self.canonical_key.unwrap_or_else(|| {
            let mut representation = [0; 32];
            let tag = match &self.source {
                Source::Buffer { .. } => b"cell.upload.buffer.v1".as_slice(),
                Source::Texture { .. } => b"cell.upload.rgba8-dual.v2".as_slice(),
            };
            representation[..tag.len()].copy_from_slice(tag);
            PhysicalKey {
                digest: self.fingerprint,
                representation,
            }
        })
    }
    pub fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }
    pub fn info(&self) -> ResourceInfo {
        self.info
    }
    fn validate_device(&self, device: &wgpu::Device) -> Result<(), UploadError> {
        match &self.source {
            Source::Buffer { bytes, .. } => {
                if bytes.len() as u64 > device.limits().max_buffer_size {
                    return Err(UploadError::Invalid("buffer exceeds device size"));
                }
                // UNIFORM is an allowed use, not a promise to bind the entire allocation.
                // Combined camera/instance buffers bind a bounded prefix; the renderer checks
                // its actual binding range when creating the bind group.
            }
            Source::Texture { mips, .. } => {
                if mips[0].width.max(mips[0].height) > device.limits().max_texture_dimension_2d {
                    return Err(UploadError::Invalid("texture exceeds device size"));
                }
            }
        }
        Ok(())
    }
}
enum Destination {
    Buffer(wgpu::Buffer),
    Texture {
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        linear_view: Box<wgpu::TextureView>,
    },
}
pub struct UploadedResource {
    destination: Destination,
    physical: PhysicalLease,
}
impl UploadedResource {
    pub fn buffer(&self) -> Option<&wgpu::Buffer> {
        match &self.destination {
            Destination::Buffer(buffer) => Some(buffer),
            _ => None,
        }
    }
    pub fn texture(&self) -> Option<&wgpu::Texture> {
        match &self.destination {
            Destination::Texture { texture, .. } => Some(texture),
            _ => None,
        }
    }
    /// Cloned handles reference the existing physical texture, never a second allocation.
    pub fn texture_allocation(&self) -> Option<UploadedTexture> {
        match &self.destination {
            Destination::Texture {
                texture,
                view,
                linear_view,
            } => Some(UploadedTexture {
                texture: texture.clone(),
                view: view.clone(),
                linear_view: (**linear_view).clone(),
                physical: self.physical.clone(),
            }),
            _ => None,
        }
    }
    pub fn physical_lease(&self) -> &PhysicalLease {
        &self.physical
    }
}
pub struct UploadedTexture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub linear_view: wgpu::TextureView,
    pub physical: PhysicalLease,
}
#[derive(Clone)]
pub struct ReadyUpload {
    pub resource: Arc<UploadedResource>,
    pub lease: ResourceLease,
}
impl ReadyUpload {
    pub fn pin_frame(
        &self,
        pins: &mut super::resource_budget::FramePins,
    ) -> Result<(), ResourceBudgetError> {
        pins.retain_resource(&self.lease)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadStatus {
    Queued {
        total_bytes: u64,
    },
    Uploading {
        encoded_bytes: u64,
        total_bytes: u64,
    },
    Ready,
    Cancelled,
    DeviceLost,
}
#[derive(Clone)]
pub struct UploadHandle {
    request: Arc<Request>,
}
struct Request {
    state: Mutex<Option<RequestState>>,
}
struct RequestState {
    job: Arc<Job>,
    lease: ResourceLease,
    priority: UploadPriority,
}
impl UploadHandle {
    pub fn status(&self) -> UploadStatus {
        let request = lock(&self.request.state);
        let Some(request) = request.as_ref() else {
            return UploadStatus::Cancelled;
        };
        let job = &request.job;
        if !job.resource.physical.is_valid() {
            return UploadStatus::DeviceLost;
        }
        if job.cancelled.load(Ordering::Acquire) {
            return UploadStatus::Cancelled;
        }
        let progress = lock(&job.progress);
        if progress.cursor.done && !job.uploading() {
            UploadStatus::Ready
        } else if progress.encoded_bytes == 0 {
            UploadStatus::Queued {
                total_bytes: job.info.bytes,
            }
        } else {
            UploadStatus::Uploading {
                encoded_bytes: progress.encoded_bytes,
                total_bytes: job.info.bytes,
            }
        }
    }
    pub fn ready(&self) -> Option<ReadyUpload> {
        let request = lock(&self.request.state);
        let request = request.as_ref()?;
        let job = &request.job;
        if !job.resource.physical.is_valid()
            || job.cancelled.load(Ordering::Acquire)
            || !lock(&job.progress).cursor.done
            || job.uploading()
        {
            return None;
        }
        Some(ReadyUpload {
            resource: job.resource.clone(),
            lease: request.lease.clone(),
        })
    }
}
#[derive(Clone, Copy, Default)]
struct Cursor {
    mip: usize,
    byte: u64,
    done: bool,
}
struct Progress {
    source: Option<Arc<PreparedUpload>>,
    cursor: Cursor,
    encoded_bytes: u64,
    last_served: u64,
}
struct Job {
    resource: Arc<UploadedResource>,
    fingerprint: [u8; 32],
    info: ResourceInfo,
    sequence: u64,
    progress: Mutex<Progress>,
    requests: Mutex<Vec<Weak<Request>>>,
    fences: Mutex<Vec<Arc<AtomicBool>>>,
    cancelled: AtomicBool,
}
impl Job {
    fn uploading(&self) -> bool {
        lock(&self.fences)
            .iter()
            .any(|fence| !fence.load(Ordering::Acquire))
    }
    fn priority(&self) -> u64 {
        lock(&self.requests)
            .iter()
            .filter_map(Weak::upgrade)
            .filter_map(|request| {
                lock(&request.state)
                    .as_ref()
                    .map(|state| state.priority as u64)
            })
            .max()
            .unwrap_or(0)
    }
    fn active(&self) -> bool {
        let mut requests = lock(&self.requests);
        requests.retain(|request| {
            request
                .upgrade()
                .is_some_and(|request| lock(&request.state).is_some())
        });
        requests
            .iter()
            .filter_map(Weak::upgrade)
            .any(|request| lock(&request.state).is_some())
    }
}
struct SchedulerState {
    jobs: BTreeMap<PhysicalKey, Weak<Job>>,
    pending: BTreeMap<PhysicalKey, Arc<Job>>,
    tick: u64,
    sequence: u64,
    closed: bool,
}
pub struct UploadScheduler {
    domain: Weak<DeviceResources>,
    budget: DeviceBudget,
    staging: ConsumerLease,
    limits: UploadLimits,
    state: Mutex<SchedulerState>,
    pump_gate: Mutex<()>,
    inflight: Mutex<Vec<InflightBatch>>,
    completion_generation: AtomicU64,
    cpu_sources: Arc<CpuSourceBudget>,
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
struct SharedSchedulerSlot(Mutex<Option<Arc<UploadScheduler>>>);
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
    fn enqueue_impl(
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
    fn allocate_staging(&self, bytes: u64) -> Result<ResourceLease, UploadError> {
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
    fn drop(&mut self) {
        self.close();
    }
}
fn make_handle(job: Arc<Job>, lease: ResourceLease, priority: UploadPriority) -> UploadHandle {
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
struct InflightBatch {
    completion: Arc<AtomicBool>,
    _stages: Vec<Staging>,
    _jobs: Vec<Arc<Job>>,
}
struct Staging {
    _buffer: wgpu::Buffer,
    _lease: ResourceLease,
}
enum Copy {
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
struct Chunk {
    bytes: Vec<u8>,
    copy: Copy,
    next: Cursor,
    payload: u64,
}
fn chunk(source: &PreparedUpload, cursor: Cursor, cap: u64) -> Result<Chunk, UploadError> {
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

#[cfg(test)]
mod tests {
    use super::*;
    fn pattern(len: usize) -> Arc<[u8]> {
        (0..len)
            .map(|i| (i.wrapping_mul(37) % 251) as u8)
            .collect::<Vec<_>>()
            .into()
    }
    #[test]
    fn plain_decoded_base_retains_original_pixels_and_has_independent_dual_view_identity() {
        let mip = Arc::new(cell_3d::asset::DecodedTextureMip {
            width: 2,
            height: 1,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![
                20, 40, 60, 255, 80, 100, 120, 255,
            ]),
        });
        let prepared = PreparedUpload::decoded_rgba8_base(mip.clone()).unwrap();
        let ordinary = PreparedUpload::rgba8_mips(
            vec![Rgba8UploadMip {
                width: 2,
                height: 1,
                pixels: Arc::from(mip.bytes().to_vec()),
            }],
            true,
            wgpu::TextureUsages::TEXTURE_BINDING,
        )
        .unwrap();
        assert_eq!(prepared.physical_key(), ordinary.physical_key());
        assert_eq!(prepared.fingerprint(), ordinary.fingerprint());
        assert!(prepared.canonical_key.is_none());
        assert!(prepared._verified.is_none());
        let Source::Texture { mips, .. } = &prepared.source else {
            panic!()
        };
        let MipPixels::Decoded(retained) = &mips[0].pixels else {
            panic!()
        };
        assert!(Arc::ptr_eq(retained, &mip));
        assert!(
            PreparedUpload::decoded_rgba8_base(Arc::new(cell_3d::asset::DecodedTextureMip {
                width: 2,
                height: 2,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![0; 4])
            }))
            .is_err()
        );
    }
    #[test]
    fn chunks_split_wide_rows_and_account_padded_multiline_copies() {
        for (width, height, cap) in [(131, 3, 128), (65, 7, 1024), (3, 3, 4)] {
            let pixels = pattern(width as usize * height as usize * 4);
            let source = PreparedUpload::rgba8_mips(
                vec![Rgba8UploadMip {
                    width,
                    height,
                    pixels: pixels.clone(),
                }],
                false,
                wgpu::TextureUsages::COPY_SRC,
            )
            .unwrap();
            let mut cursor = Cursor::default();
            let mut rebuilt = vec![0; pixels.len()];
            let mut payload = 0;
            while !cursor.done {
                let next = chunk(&source, cursor, cap).unwrap();
                assert!(next.bytes.len() as u64 <= cap);
                assert_eq!(next.bytes.len() % 4, 0);
                let Copy::Texture {
                    x,
                    y,
                    width: w,
                    height: h,
                    stride,
                    ..
                } = next.copy
                else {
                    panic!()
                };
                if let Some(stride) = stride {
                    assert_eq!(stride % 256, 0);
                }
                let stride = stride.unwrap_or(w * 4) as usize;
                for line in 0..h {
                    let dst = ((y + line) * width + x) as usize * 4;
                    let src = line as usize * stride;
                    rebuilt[dst..dst + w as usize * 4]
                        .copy_from_slice(&next.bytes[src..src + w as usize * 4]);
                }
                payload += next.payload;
                cursor = next.next;
            }
            assert_eq!(rebuilt.as_slice(), pixels.as_ref());
            assert_eq!(payload, pixels.len() as u64);
        }
    }
    #[test]
    fn prepared_identity_covers_layout_content_and_validates_before_gpu() {
        let a = PreparedUpload::buffer(
            pattern(64),
            wgpu::BufferUsages::VERTEX,
            ResourceClass::Geometry,
        )
        .unwrap();
        let b = PreparedUpload::buffer(
            pattern(64),
            wgpu::BufferUsages::INDEX,
            ResourceClass::Geometry,
        )
        .unwrap();
        assert_ne!(a.fingerprint(), b.fingerprint());
        assert!(
            PreparedUpload::buffer(
                pattern(3),
                wgpu::BufferUsages::VERTEX,
                ResourceClass::Geometry
            )
            .is_err()
        );
        assert!(
            PreparedUpload::rgba8_mips(
                vec![Rgba8UploadMip {
                    width: 4,
                    height: 4,
                    pixels: pattern(4)
                }],
                false,
                wgpu::TextureUsages::TEXTURE_BINDING
            )
            .is_err()
        );
        let last = chunk(
            &a,
            Cursor {
                byte: 60,
                ..Default::default()
            },
            127,
        )
        .unwrap();
        assert_eq!(last.bytes.len(), 4);
        assert!(last.next.done);
    }
    #[test]
    fn verified_mips_retain_canonical_arcs_and_static_fx_physical_key() {
        use cell_3d::asset::{
            BlobSpan, DataBlock, PixelFormat, PixelOrigin, TextureAsset, TextureMip,
        };
        let pixels = [19u8; 16];
        let texture = TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: db::BlobId::for_bytes(&pixels),
                len: 16,
            }],
            mips: vec![TextureMip {
                width: 2,
                height: 2,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset: 0,
                    len: 16,
                }],
            }],
        };
        let verified = Arc::new(texture.decode_verified_mips(16, |_| Some(&pixels)).unwrap());
        let prepared = PreparedUpload::verified_rgba8_mips(verified.clone()).unwrap();
        assert_eq!(
            prepared.physical_key(),
            super::super::gpu_texture::texture_key_from_fingerprint(
                *verified.fingerprint().as_bytes()
            )
        );
        let Source::Texture {
            mips,
            format,
            usage,
        } = &prepared.source
        else {
            panic!()
        };
        let MipPixels::Decoded(mip) = &mips[0].pixels else {
            panic!()
        };
        assert!(Arc::ptr_eq(mip, &verified[0]));
        assert_eq!(*format, wgpu::TextureFormat::Rgba8UnormSrgb);
        assert_eq!(
            *usage,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST
        );
        let plain = PreparedUpload::rgba8_mips(
            vec![Rgba8UploadMip {
                width: 2,
                height: 2,
                pixels: pixels.to_vec().into(),
            }],
            true,
            *usage,
        )
        .unwrap();
        assert_ne!(plain.physical_key(), prepared.physical_key());
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn context(limits: super::super::resource_budget::DeviceBudgetLimits) -> Arc<DeviceResources> {
        pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .expect("upload scheduler GPU regression requires adapter");
            eprintln!("upload scheduler GPU: {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits()),
                    ..Default::default()
                })
                .await
                .unwrap();
            DeviceResources::new(instance, device, queue, limits)
        })
    }
    #[test]
    fn shared_cpu_source_permits_charge_once_and_release_after_last_owner() {
        let budget = Arc::new(CpuSourceBudget {
            used: AtomicU64::new(0),
            limit: 100,
        });
        let first = budget.reserve(60).unwrap();
        let held = first.clone();
        assert_eq!(budget.used.load(Ordering::Acquire), 60);
        assert!(matches!(
            budget.reserve(41),
            Err(UploadError::CpuSourceBudget)
        ));
        assert_eq!(budget.used.load(Ordering::Acquire), 60);
        let second = budget.reserve(40).unwrap();
        assert_eq!(budget.used.load(Ordering::Acquire), 100);
        drop(first);
        assert_eq!(budget.used.load(Ordering::Acquire), 100);
        drop(held);
        assert_eq!(budget.used.load(Ordering::Acquire), 40);
        drop(second);
        assert_eq!(budget.used.load(Ordering::Acquire), 0);
        assert!(budget.reserve(u64::MAX).is_err());
        assert_eq!(budget.used.load(Ordering::Acquire), 0);
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU"]
    fn shared_initialization_failure_is_retryable_and_service_does_not_own_domain() {
        let domain = context(super::super::resource_budget::DeviceBudgetLimits {
            max_consumers: 1,
            ..Default::default()
        });
        let blocker = domain
            .budget()
            .register_consumer(ConsumerKind::Other, Default::default())
            .unwrap();
        assert!(UploadScheduler::shared(&domain).is_err());
        drop(blocker);
        let first = UploadScheduler::shared(&domain).unwrap();
        let second = UploadScheduler::shared(&domain).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        let weak = Arc::downgrade(&domain);
        drop(domain);
        assert!(weak.upgrade().is_none());
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU"]
    fn completion_epoch_survives_another_producer_retiring_the_batch() {
        let domain = context(Default::default());
        let scheduler = UploadScheduler::shared(&domain).unwrap();
        let consumer = domain
            .budget()
            .register_consumer(ConsumerKind::Other, Default::default())
            .unwrap();
        let source = PreparedUpload::buffer(
            pattern(64),
            wgpu::BufferUsages::VERTEX,
            ResourceClass::Geometry,
        )
        .unwrap();
        let _handle = scheduler
            .enqueue(
                &consumer,
                source.physical_key(),
                source,
                UploadPriority::Visible,
            )
            .unwrap();
        let observed = scheduler.completion_generation();
        assert_eq!(scheduler.pump(16).unwrap().payload_bytes, 16);
        wait(&domain);
        let retired_by_other_view = scheduler.collect_unused();
        assert!(retired_by_other_view > 0);
        assert_eq!(
            scheduler.collect_completed(),
            0,
            "host's local count can be empty"
        );
        assert_eq!(
            scheduler.completion_generation(),
            observed + retired_by_other_view as u64
        );
        assert_ne!(
            scheduler.completion_generation(),
            observed,
            "non-consuming observation still sees the required readiness/progress wake"
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn wait(domain: &DeviceResources) {
        domain
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn read_buffer(domain: &DeviceResources, source: &wgpu::Buffer, bytes: u64) -> Vec<u8> {
        let readback = domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("upload test readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(source, 0, &readback, 0, bytes);
        domain.queue().submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                sender.send(result).unwrap();
            });
        wait(domain);
        receiver.recv().unwrap().unwrap();
        let bytes = readback
            .slice(..)
            .get_mapped_range()
            .expect("GPU readback range must be mapped")
            .to_vec();
        readback.unmap();
        bytes
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU"]
    fn bounded_buffer_upload_single_flight_and_fence_publication() {
        let domain = context(Default::default());
        let scheduler = UploadScheduler::new(&domain, UploadLimits::default()).unwrap();
        let a = domain
            .budget()
            .register_consumer(ConsumerKind::Scene, Default::default())
            .unwrap();
        let b = domain
            .budget()
            .register_consumer(ConsumerKind::Asset, Default::default())
            .unwrap();
        let bytes = pattern(4096);
        let source = PreparedUpload::buffer(
            bytes.clone(),
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_SRC,
            ResourceClass::Geometry,
        )
        .unwrap();
        let first = scheduler
            .enqueue(
                &a,
                source.physical_key(),
                source.clone(),
                UploadPriority::Visible,
            )
            .unwrap();
        let second = scheduler
            .enqueue(
                &b,
                source.physical_key(),
                source.clone(),
                UploadPriority::Background,
            )
            .unwrap();
        assert_eq!(domain.budget().stats().physical_bytes, 4096);
        assert_eq!(a.stats().working_set_bytes, 4096);
        assert_eq!(b.stats().working_set_bytes, 4096);
        let other = PreparedUpload::buffer(
            pattern(64),
            wgpu::BufferUsages::VERTEX,
            ResourceClass::Geometry,
        )
        .unwrap();
        assert!(matches!(
            scheduler.enqueue(&a, source.physical_key(), other, UploadPriority::Visible),
            Err(UploadError::KeyConflict)
        ));
        let mut total = 0;
        for index in 0..32 {
            let report = scheduler.pump(128).unwrap();
            assert!(report.staging_bytes <= 128);
            total += report.payload_bytes;
            if index < 31 {
                assert!(first.ready().is_none());
            }
            wait(&domain);
        }
        assert_eq!(total, 4096);
        scheduler.collect_completed();
        let first = first.ready().unwrap();
        let second = second.ready().unwrap();
        assert!(Arc::ptr_eq(&first.resource, &second.resource));
        assert_eq!(
            read_buffer(&domain, first.resource.buffer().unwrap(), 4096),
            bytes.as_ref()
        );
        assert_eq!(
            domain
                .budget()
                .stats()
                .by_class
                .get(&ResourceClass::Upload)
                .copied()
                .unwrap_or(0),
            0
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU"]
    fn tiled_texture_upload_with_row_larger_than_pump_cap() {
        let domain = context(Default::default());
        let scheduler = UploadScheduler::new(&domain, Default::default()).unwrap();
        let consumer = domain
            .budget()
            .register_consumer(ConsumerKind::Asset, Default::default())
            .unwrap();
        let pixels = pattern(67 * 5 * 4);
        let tiny = pattern(33 * 2 * 4);
        let source = PreparedUpload::rgba8_mips(
            vec![
                Rgba8UploadMip {
                    width: 67,
                    height: 5,
                    pixels: pixels.clone(),
                },
                Rgba8UploadMip {
                    width: 33,
                    height: 2,
                    pixels: tiny.clone(),
                },
            ],
            true,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        )
        .unwrap();
        let handle = scheduler
            .enqueue(
                &consumer,
                source.physical_key(),
                source,
                UploadPriority::Visible,
            )
            .unwrap();
        let mut transferred = 0;
        for _ in 0..64 {
            let report = scheduler.pump(64).unwrap();
            assert!(report.staging_bytes <= 64);
            transferred += report.payload_bytes;
            wait(&domain);
            if handle.ready().is_some() {
                break;
            }
        }
        assert_eq!(transferred, pixels.len() as u64 + tiny.len() as u64);
        let ready = handle.ready().unwrap();
        for (level, width, height, expected) in [(0, 67_u32, 5, pixels), (1, 33, 2, tiny)] {
            let stride = (width * 4).div_ceil(256) * 256;
            let buffer = domain.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("tiled upload readback"),
                size: u64::from(stride * height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = domain.device().create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: ready.resource.texture().unwrap(),
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(stride),
                        rows_per_image: None,
                    },
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            domain.queue().submit([encoder.finish()]);
            let (sender, receiver) = std::sync::mpsc::channel();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    sender.send(result).unwrap();
                });
            wait(&domain);
            receiver.recv().unwrap().unwrap();
            let mapped = buffer
                .slice(..)
                .get_mapped_range()
                .expect("GPU readback range must be mapped");
            let actual: Vec<u8> = mapped
                .chunks_exact(stride as usize)
                .flat_map(|row| row[..width as usize * 4].iter().copied())
                .collect();
            assert_eq!(actual.as_slice(), expected.as_ref());
            drop(mapped);
            buffer.unmap();
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU"]
    fn cancellation_close_and_failed_destination_admission_release_exactly() {
        let domain = context(Default::default());
        let scheduler = UploadScheduler::new(&domain, Default::default()).unwrap();
        let consumer = domain
            .budget()
            .register_consumer(
                ConsumerKind::Scene,
                ConsumerBudgetLimits {
                    max_working_set_bytes: 4096,
                    max_resources: 8,
                },
            )
            .unwrap();
        let source = PreparedUpload::buffer(
            pattern(4096),
            wgpu::BufferUsages::COPY_SRC,
            ResourceClass::Geometry,
        )
        .unwrap();
        let handle = scheduler
            .enqueue(
                &consumer,
                source.physical_key(),
                source.clone(),
                UploadPriority::Visible,
            )
            .unwrap();
        let other = PreparedUpload::buffer(
            vec![255; 4096].into(),
            wgpu::BufferUsages::COPY_SRC,
            ResourceClass::Geometry,
        )
        .unwrap();
        assert!(matches!(
            scheduler.enqueue(
                &consumer,
                other.physical_key(),
                other,
                UploadPriority::Visible
            ),
            Err(UploadError::Resources(
                ResourceBudgetError::ConsumerBudgetExceeded
            ))
        ));
        assert_eq!(domain.budget().stats().physical_bytes, 4096);
        scheduler.pump(64).unwrap();
        let mut manual = domain.new_frame().unwrap();
        let lease = lock(&handle.request.state).as_ref().unwrap().lease.clone();
        manual.retain_resource(&lease).unwrap();
        drop(lease);
        let receipt = manual.submit().unwrap();
        scheduler.cancel(&handle).unwrap();
        assert_eq!(handle.status(), UploadStatus::Cancelled);
        wait(&domain);
        scheduler.collect_completed();
        assert_eq!(consumer.stats().working_set_bytes, 4096);
        assert_eq!(domain.budget().stats().physical_bytes, 4096);
        receipt.complete();
        assert_eq!(domain.budget().stats().physical_bytes, 0);
        assert_eq!(consumer.stats().working_set_bytes, 0);
        let queued = scheduler
            .enqueue(
                &consumer,
                source.physical_key(),
                source,
                UploadPriority::Background,
            )
            .unwrap();
        scheduler.close();
        assert_eq!(queued.status(), UploadStatus::Cancelled);
        assert_eq!(domain.budget().stats().physical_bytes, 0);
        assert!(matches!(scheduler.pump(64), Err(UploadError::Closed)));
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU"]
    fn aging_serves_background_under_continuous_critical_work() {
        let domain = context(Default::default());
        let scheduler = UploadScheduler::new(
            &domain,
            UploadLimits {
                max_chunks_per_pump: 1,
                aging_pumps: 1,
                ..Default::default()
            },
        )
        .unwrap();
        let consumer = domain
            .budget()
            .register_consumer(ConsumerKind::Asset, Default::default())
            .unwrap();
        let source = PreparedUpload::buffer(
            pattern(4096),
            wgpu::BufferUsages::COPY_SRC,
            ResourceClass::Geometry,
        )
        .unwrap();
        let background = scheduler
            .enqueue(
                &consumer,
                source.physical_key(),
                source,
                UploadPriority::Background,
            )
            .unwrap();
        let mut critical = Vec::new();
        let mut served = false;
        for n in 0..24 {
            let source = PreparedUpload::buffer(
                vec![n as u8; 64].into(),
                wgpu::BufferUsages::COPY_SRC,
                ResourceClass::Geometry,
            )
            .unwrap();
            critical.push(
                scheduler
                    .enqueue(
                        &consumer,
                        source.physical_key(),
                        source,
                        UploadPriority::Critical,
                    )
                    .unwrap(),
            );
            assert!(scheduler.pump(64).unwrap().staging_bytes <= 64);
            wait(&domain);
            if matches!(
                background.status(),
                UploadStatus::Uploading { .. } | UploadStatus::Ready
            ) {
                served = true;
                break;
            }
        }
        assert!(
            served,
            "background must acquire service even with critical requests every pump"
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU"]
    fn staging_admission_denial_does_not_advance_or_publish_destination() {
        let domain = context(super::super::resource_budget::DeviceBudgetLimits {
            max_physical_bytes: 4096,
            ..Default::default()
        });
        let scheduler = UploadScheduler::new(&domain, Default::default()).unwrap();
        let consumer = domain
            .budget()
            .register_consumer(ConsumerKind::Scene, Default::default())
            .unwrap();
        let source = PreparedUpload::buffer(
            pattern(4096),
            wgpu::BufferUsages::COPY_SRC,
            ResourceClass::Geometry,
        )
        .unwrap();
        let handle = scheduler
            .enqueue(
                &consumer,
                source.physical_key(),
                source,
                UploadPriority::Visible,
            )
            .unwrap();
        let disabled = scheduler.pump(0).unwrap();
        assert_eq!(disabled.staging_bytes, 0);
        assert_eq!(disabled.pending_jobs, 1);
        let report = scheduler.pump(64).unwrap();
        assert_eq!(report.staging_bytes, 0);
        assert_eq!(report.chunks, 0);
        assert_eq!(
            report.blocked,
            Some(UploadError::Resources(
                ResourceBudgetError::DeviceBudgetExceeded
            ))
        );
        assert_eq!(handle.status(), UploadStatus::Queued { total_bytes: 4096 });
        assert!(handle.ready().is_none());
        assert_eq!(domain.budget().stats().physical_bytes, 4096);
        scheduler.close();
        assert_eq!(domain.budget().stats().physical_bytes, 0);
    }
}
