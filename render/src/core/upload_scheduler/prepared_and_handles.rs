//! 上传准备对象、上传句柄、任务进度游标与 Job 状态机实现。

use super::*;

pub struct PreparedUpload {
    pub(super) source: Source,
    pub(super) fingerprint: [u8; 32],
    pub(super) info: ResourceInfo,
    pub(super) canonical_key: Option<PhysicalKey>,
    pub(super) _verified: Option<Arc<cell_3d::asset::VerifiedTextureMips>>,
    pub(super) _owner: Option<Arc<SourceOwner>>,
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
        let key = super::super::gpu_texture::texture_key_from_format_fingerprint(format, fingerprint);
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
    pub(super) fn validate_device(&self, device: &wgpu::Device) -> Result<(), UploadError> {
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
pub(super) enum Destination {
    Buffer(wgpu::Buffer),
    Texture {
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        linear_view: Box<wgpu::TextureView>,
    },
}
pub struct UploadedResource {
    pub(super) destination: Destination,
    pub(super) physical: PhysicalLease,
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
        pins: &mut super::super::resource_budget::FramePins,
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
    pub(super) request: Arc<Request>,
}
pub(super) struct Request {
    pub(super) state: Mutex<Option<RequestState>>,
}
pub(super) struct RequestState {
    pub(super) job: Arc<Job>,
    pub(super) lease: ResourceLease,
    pub(super) priority: UploadPriority,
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
pub(super) struct Cursor {
    pub(super) mip: usize,
    pub(super) byte: u64,
    pub(super) done: bool,
}
pub(super) struct Progress {
    pub(super) source: Option<Arc<PreparedUpload>>,
    pub(super) cursor: Cursor,
    pub(super) encoded_bytes: u64,
    pub(super) last_served: u64,
}
pub(super) struct Job {
    pub(super) resource: Arc<UploadedResource>,
    pub(super) fingerprint: [u8; 32],
    pub(super) info: ResourceInfo,
    pub(super) sequence: u64,
    pub(super) progress: Mutex<Progress>,
    pub(super) requests: Mutex<Vec<Weak<Request>>>,
    pub(super) fences: Mutex<Vec<Arc<AtomicBool>>>,
    pub(super) cancelled: AtomicBool,
}
impl Job {
    pub(super) fn uploading(&self) -> bool {
        lock(&self.fences)
            .iter()
            .any(|fence| !fence.load(Ordering::Acquire))
    }
    pub(super) fn priority(&self) -> u64 {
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
    pub(super) fn active(&self) -> bool {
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
