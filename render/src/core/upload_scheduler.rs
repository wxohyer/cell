//! GPU 异步上传调度器门面：定义上传错误、优先级、限额与源数据租约，并拆分准备句柄、调度核心与单元测试子模块。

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

mod prepared_and_handles;
mod scheduler;
#[cfg(test)]
mod tests;

pub use prepared_and_handles::{
    PreparedUpload, ReadyUpload, UploadHandle, UploadStatus, UploadedResource, UploadedTexture,
};
use prepared_and_handles::{Cursor, Destination, Job, Progress, Request, RequestState};
pub use scheduler::{UploadPumpReport, UploadScheduler, UploadWorkStatus};
