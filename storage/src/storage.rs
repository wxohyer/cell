use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{StorageError, StorageScheme, VirtualPath};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OperationPriority {
    Low,
    #[default]
    Normal,
    High,
}

#[derive(Clone, Debug, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Clone, Debug)]
pub struct OperationContext {
    pub cancellation: CancellationToken,
    pub priority: OperationPriority,
    pub byte_budget: Option<u64>,
}

impl Default for OperationContext {
    fn default() -> Self {
        Self {
            cancellation: CancellationToken::default(),
            priority: OperationPriority::Normal,
            byte_budget: None,
        }
    }
}

impl OperationContext {
    pub fn with_budget(mut self, byte_budget: u64) -> Self {
        self.byte_budget = Some(byte_budget);
        self
    }

    pub fn with_priority(mut self, priority: OperationPriority) -> Self {
        self.priority = priority;
        self
    }

    pub fn check(&self, requested: u64) -> Result<(), StorageError> {
        if self.cancellation.is_cancelled() {
            return Err(StorageError::Cancelled);
        }
        if let Some(budget) = self.byte_budget
            && requested > budget
        {
            return Err(StorageError::BudgetExceeded { requested, budget });
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteRange {
    pub offset: u64,
    pub length: u64,
}

impl ByteRange {
    pub const fn new(offset: u64, length: u64) -> Self {
        Self { offset, length }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageCapabilities {
    pub read_only: bool,
    pub range_read: bool,
    pub atomic_replace: bool,
    pub atomic_batch: bool,
    pub durable_flush: bool,
    pub change_observation: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageMutation {
    Write { path: VirtualPath, bytes: Vec<u8> },
    Remove { path: VirtualPath },
}

impl StorageMutation {
    pub fn path(&self) -> &VirtualPath {
        match self {
            Self::Write { path, .. } | Self::Remove { path } => path,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageMetadata {
    pub path: VirtualPath,
    pub len: u64,
    pub is_directory: bool,
    pub read_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageLimits {
    pub max_file_size: u64,
}

impl Default for StorageLimits {
    fn default() -> Self {
        Self {
            max_file_size: 512 * 1024 * 1024,
        }
    }
}

pub trait Storage: Send + Sync {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError>;
    fn read(&self, path: &VirtualPath, context: &OperationContext)
    -> Result<Vec<u8>, StorageError>;
    /// Read only when this operation's metadata describes a byte object with
    /// the expected length. A directory or observed length mismatch returns
    /// `Ok(None)` without reading its contents. The default preserves the
    /// ordinary metadata-then-read sequence; backends may bind both to one
    /// opened object while preserving their path and bounded-read checks.
    ///
    /// This is not a cache or a content-identity proof. The default cannot
    /// make separate metadata/read operations atomic, so callers must still
    /// check the returned length and any required byte identity. Read errors,
    /// cancellation and byte/size limits retain the ordinary read contract.
    fn read_if_length_matches(
        &self,
        path: &VirtualPath,
        expected_length: u64,
        context: &OperationContext,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        let metadata = self.metadata(path)?;
        if metadata.is_directory || metadata.len != expected_length {
            return Ok(None);
        }
        self.read(path, context).map(Some)
    }
    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError>;
    /// Atomically install the complete, exact `bytes` at `path`. `Ok(())`
    /// means installation has reached this backend's declared completion
    /// boundary; callers need not read back bytes they already own to confirm
    /// the write. The boundary is backend-specific: memory installation,
    /// file/rename/parent synchronization on supported Unix backends, or
    /// authoritative transaction completion. It does not imply stronger
    /// power-loss durability than the backend declares (see
    /// `StorageCapabilities::durable_flush`).
    ///
    /// An error, including cancellation, may arrive after installation took
    /// effect. Callers with an uncertain outcome must reconcile the original
    /// operation rather than assume absence or replay a non-idempotent change.
    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError>;
    fn apply_batch_atomic(
        &self,
        _mutations: &[StorageMutation],
        _context: &OperationContext,
    ) -> Result<(), StorageError> {
        Err(StorageError::Unsupported("atomic batch mutation"))
    }
    fn metadata(&self, path: &VirtualPath) -> Result<StorageMetadata, StorageError>;
    fn list(&self, directory: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError>;
    fn copy(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError>;
    fn move_path(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError>;
    fn remove(&self, path: &VirtualPath) -> Result<(), StorageError>;
    fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError>;
    /// Confirm the directory entry containing `path`, including an absent
    /// entry, through this backend's durability boundary. Does not create,
    /// remove or replace the entry. A scheme-root flush is not a substitute.
    /// Native backends also confirm the parent's ancestry within the mount;
    /// transactional backends wait for their authoritative transaction barrier.
    fn flush_parent(&self, _path: &VirtualPath) -> Result<(), StorageError> {
        Err(StorageError::Unsupported(
            "path parent durability confirmation",
        ))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "conditional_read_tests.rs"]
mod conditional_read_tests;
