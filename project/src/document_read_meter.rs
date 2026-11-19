//! Saved Full 作业的原预算和只读 I/O 观察；不创建 backend 或写权限。
use std::sync::{Arc, Mutex};

use crate::reference_format::{Budget, BudgetAllowance};
use crate::{
    ProjectSavedDocumentReadLimits, ProjectSavedDocumentReadUsage, ProjectSessionPortError,
};
use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageCapabilities, StorageError, StorageFuture,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};

/// 仅由 reader 建立的原作业账本。不可 Clone，不能取得或替换内部预算。
pub struct ProjectSavedDocumentReadMeter {
    pub(crate) budget: Budget,
    initial: BudgetAllowance,
    io: Arc<Mutex<IoLedger>>,
    pub(crate) usage: ProjectSavedDocumentReadUsage,
}
#[derive(Default)]
struct IoLedger {
    read_attempts: u64,
    metadata_attempts: u64,
    reserved_bytes: u64,
    returned_bytes: u64,
    max_reads: u64,
    max_metadata: u64,
    max_reserved: u64,
}
impl ProjectSavedDocumentReadMeter {
    pub(crate) fn new(
        limits: &ProjectSavedDocumentReadLimits,
    ) -> Result<Self, ProjectSessionPortError> {
        // 唯一一次冷上限；调用方只能从它分出有限的原作业额度。
        let budget = Budget::cold()
            .take_allowance(
                limits.max_reference_visits,
                limits.max_reference_logical_io_bytes,
                limits.max_reference_work_bytes,
                limits.max_reference_stage_bytes,
                limits.max_reference_resident_bytes,
            )
            .map_err(command_error)?;
        let initial = budget.remaining_allowance();
        Ok(Self {
            budget,
            initial,
            io: Arc::new(Mutex::new(IoLedger {
                max_reads: limits.max_storage_read_requests,
                max_metadata: limits.max_storage_metadata_requests,
                max_reserved: limits.max_storage_reserved_bytes,
                ..Default::default()
            })),
            usage: Default::default(),
        })
    }
    pub(crate) fn storage<'a, S: AsyncStorage>(
        &self,
        storage: &'a S,
        context: &'a OperationContext,
    ) -> MeteredReadStorage<'a, S> {
        MeteredReadStorage {
            storage,
            context,
            io: Arc::clone(&self.io),
        }
    }
    pub(crate) fn source_phase(&mut self) -> Result<(), ProjectSessionPortError> {
        crate::resource_read::reserve_saved_source_phase(
            &mut self.budget,
            &mut self.usage.source_check_attempts,
        )
    }

    pub(crate) fn payload_phase(&mut self, len: u64) -> Result<(), ProjectSessionPortError> {
        let bound = buffer_bound(len)?;
        let work = len.checked_mul(3).ok_or_else(overflow)?;
        increment(&mut self.usage.payload_fetch_attempts)?;
        // 两次摘要与一次领域校验的输入投影；不是 Adapter 所有内部 CPU/堆的计量。
        self.budget.io(len).map_err(command_error)?;
        self.budget.work(work).map_err(command_error)?;
        self.budget.stage(bound).map_err(command_error)?;
        self.budget.resident(bound).map_err(command_error)?;
        Ok(())
    }
    pub(crate) fn snapshot(&self) -> ProjectSavedDocumentReadUsage {
        let mut usage = self.usage;
        let remaining = self.budget.remaining_allowance();
        usage.reference_visits_charged = self.initial.visits - remaining.visits;
        usage.reference_logical_io_bytes_charged = self.initial.logical_io - remaining.logical_io;
        usage.reference_work_bytes_charged = self.initial.work - remaining.work;
        usage.reference_stage_bytes_charged = self.initial.stage - remaining.stage;
        usage.reference_resident_bytes_charged = self.initial.resident - remaining.resident;
        // 毒化只能来自内部错误；仍保留已观察到的账，不能回到零或新额度。
        let io = self.io.lock().unwrap_or_else(|p| p.into_inner());
        usage.storage_read_attempts = io.read_attempts;
        usage.storage_metadata_attempts = io.metadata_attempts;
        usage.storage_reserved_bytes = io.reserved_bytes;
        usage.backend_returned_bytes = io.returned_bytes;
        usage
    }
}
pub(crate) fn buffer_bound(len: u64) -> Result<u64, ProjectSessionPortError> {
    let bound = len
        .checked_mul(2)
        .and_then(|n| n.checked_add(128))
        .ok_or_else(overflow)?;
    usize::try_from(bound).map_err(|_| overflow())?;
    Ok(bound)
}
pub(crate) fn increment(value: &mut u64) -> Result<(), ProjectSessionPortError> {
    let next = value.checked_add(1);
    *value = next.unwrap_or(u64::MAX);
    next.map(|_| ()).ok_or_else(overflow)
}
pub(crate) fn budget_error(message: &str) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        crate::ProjectSessionErrorCode::BudgetExceeded,
        "read full exact saved root",
        message,
    )
}
fn overflow() -> ProjectSessionPortError {
    budget_error("saved read accounting overflow")
}
fn command_error(cause: crate::ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command("read full exact saved root", cause.code, cause.message)
}

/// 借用原 backend；只读方法在 await 前即时记账，Drop 不退款。
pub(crate) struct MeteredReadStorage<'a, S> {
    storage: &'a S,
    context: &'a OperationContext,
    io: Arc<Mutex<IoLedger>>,
}
impl<S> MeteredReadStorage<'_, S> {
    fn check(&self) -> Result<(), StorageError> {
        self.context.check(0)
    }
    fn reserve(&self, nested: &OperationContext) -> Result<OperationContext, StorageError> {
        self.check()?;
        nested.check(0)?;
        let upper = nested
            .byte_budget
            .ok_or(StorageError::Unsupported("unbounded Saved reader I/O"))?;
        let mut io = self
            .io
            .lock()
            .map_err(|_| StorageError::Unsupported("poisoned Saved read meter"))?;
        let attempts = io.read_attempts.checked_add(1);
        io.read_attempts = attempts.unwrap_or(u64::MAX);
        if attempts.is_none() || io.read_attempts > io.max_reads {
            return Err(StorageError::BudgetExceeded {
                requested: io.read_attempts,
                budget: io.max_reads,
            });
        }
        let total = io
            .reserved_bytes
            .checked_add(upper)
            .ok_or(StorageError::BudgetExceeded {
                requested: u64::MAX,
                budget: io.max_reserved,
            })?;
        if total > io.max_reserved {
            return Err(StorageError::BudgetExceeded {
                requested: total,
                budget: io.max_reserved,
            });
        }
        io.reserved_bytes = total;
        // 即使嵌套 codec 使用 default Context，原作业 token 仍到达实际 backend。
        Ok(self.context.clone().with_budget(upper))
    }
    fn returned(&self, len: usize) -> Result<(), StorageError> {
        let mut io = self
            .io
            .lock()
            .map_err(|_| StorageError::Unsupported("poisoned Saved read meter"))?;
        let next = io.returned_bytes.checked_add(len as u64);
        io.returned_bytes = next.unwrap_or(u64::MAX);
        next.map(|_| ()).ok_or(StorageError::BudgetExceeded {
            requested: u64::MAX,
            budget: io.max_reserved,
        })
    }
}
impl<S: AsyncStorage> AsyncStorage for MeteredReadStorage<'_, S> {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        Box::pin(async move {
            self.check()?;
            let mut result = self.storage.capabilities_async(scheme).await?;
            self.check()?;
            result.read_only = true;
            result.atomic_replace = false;
            result.atomic_batch = false;
            result.durable_flush = false;
            Ok(result)
        })
    }
    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let bounded = self.reserve(context)?;
            let bytes = self.storage.read_async(path, &bounded).await?;
            self.returned(bytes.len())?;
            bounded.check(bytes.len() as u64)?;
            self.check()?;
            Ok(bytes)
        })
    }
    fn read_range_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            context.check(range.length)?;
            let bounded = self.reserve(&context.clone().with_budget(range.length))?;
            let bytes = self.storage.read_range_async(path, range, &bounded).await?;
            self.returned(bytes.len())?;
            bounded.check(bytes.len() as u64)?;
            self.check()?;
            Ok(bytes)
        })
    }
    fn metadata_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        Box::pin(async move {
            self.check()?;
            {
                let mut io = self
                    .io
                    .lock()
                    .map_err(|_| StorageError::Unsupported("poisoned Saved read meter"))?;
                let next = io.metadata_attempts.checked_add(1);
                io.metadata_attempts = next.unwrap_or(u64::MAX);
                if next.is_none() || io.metadata_attempts > io.max_metadata {
                    return Err(StorageError::BudgetExceeded {
                        requested: io.metadata_attempts,
                        budget: io.max_metadata,
                    });
                }
            }
            let result = self.storage.metadata_async(path).await;
            self.check()?;
            result
        })
    }
    fn list_async<'a>(
        &'a self,
        _directory: &'a VirtualPath,
    ) -> StorageFuture<'a, Vec<StorageMetadata>> {
        Box::pin(async { Err(StorageError::Unsupported("Saved Full reader enumeration")) })
    }
    fn write_atomic_async<'a>(
        &'a self,
        _path: &'a VirtualPath,
        _bytes: &'a [u8],
        _context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async { Err(StorageError::Unsupported("Saved reader is read only")) })
    }
    fn apply_batch_atomic_async<'a>(
        &'a self,
        _mutations: &'a [StorageMutation],
        _context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async { Err(StorageError::Unsupported("Saved reader is read only")) })
    }
    fn copy_async<'a>(
        &'a self,
        _source: &'a VirtualPath,
        _destination: &'a VirtualPath,
        _context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async { Err(StorageError::Unsupported("Saved reader is read only")) })
    }
    fn move_path_async<'a>(
        &'a self,
        _source: &'a VirtualPath,
        _destination: &'a VirtualPath,
        _context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async { Err(StorageError::Unsupported("Saved reader is read only")) })
    }
    fn remove_async<'a>(&'a self, _path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async { Err(StorageError::Unsupported("Saved reader is read only")) })
    }
    fn flush_async(&self, _scheme: StorageScheme) -> StorageFuture<'_, ()> {
        Box::pin(async { Err(StorageError::Unsupported("Saved reader is read only")) })
    }
}
