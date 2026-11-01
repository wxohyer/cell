//! 原 Session 的 exact immutable revision Full 作业；未接生产消费者。
use crate::document_read_meter::{
    ProjectSavedDocumentReadMeter, budget_error, buffer_bound, increment,
};
use crate::{
    ProjectDocumentReadLimits, ProjectRevision, ProjectSavedRootLease, ProjectSessionErrorCode,
    ProjectSessionPortError, ProjectSessionQueryPort,
};
use cell_storage::OperationContext;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectFullSavedReadRequest {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub revision: db::AssetRevisionId,
    pub expected_published: ProjectRevision,
}
/// 当前 known active/retired Catalog 的精确版本；不声称当前逻辑选择或 Published 选择。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectExactSavedSource<'a> {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub revision: db::AssetRevisionId,
    pub observed_published_revision: ProjectRevision,
    pub kind: &'a db::AssetKind,
    pub domain: &'a str,
    pub canonical_codec: &'a str,
    pub canonical_version: u32,
    pub working_schema: &'a str,
    pub content_hash: db::BlobId,
    pub content_length: u64,
}
/// 各轴显式提供，且不得超过原 cold/领域/对象上限。没有容量开放默认值。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectSavedDocumentReadLimits {
    pub full: ProjectDocumentReadLimits,
    pub max_storage_read_requests: u64,
    pub max_storage_metadata_requests: u64,
    pub max_storage_reserved_bytes: u64,
    pub max_reference_visits: u64,
    pub max_reference_logical_io_bytes: u64,
    pub max_reference_work_bytes: u64,
    pub max_reference_stage_bytes: u64,
    pub max_reference_resident_bytes: u64,
}
/// 返回字节只指 Storage API Vec；投影不等于 OS I/O、内部 typed 堆或 CPU/RSS。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProjectSavedDocumentReadUsage {
    pub full_requests: u64,
    pub cache_hits: u64,
    pub payload_fetch_attempts: u64,
    pub source_check_attempts: u64,
    pub logical_bytes_charged: u64,
    pub retained_bytes_bound: u64,
    pub retained_bytes: u64,
    pub retained_capacity: u64,
    pub temporary_bytes_bound: u64,
    pub storage_read_attempts: u64,
    pub storage_metadata_attempts: u64,
    pub storage_reserved_bytes: u64,
    pub backend_returned_bytes: u64,
    pub reference_visits_charged: u64,
    pub reference_logical_io_bytes_charged: u64,
    pub reference_work_bytes_charged: u64,
    pub reference_stage_bytes_charged: u64,
    pub reference_resident_bytes_charged: u64,
}
/// 不可 Clone、换 Port 或改 source；缓存不能延长原 Session 的权限和生命周期。
pub struct ProjectFullSavedReader<'port> {
    port: &'port dyn ProjectSessionQueryPort,
    lease: ProjectSavedRootLease,
    context: OperationContext,
    limits: ProjectSavedDocumentReadLimits,
    meter: ProjectSavedDocumentReadMeter,
    bytes: Option<Vec<u8>>,
}
impl<'port> ProjectFullSavedReader<'port> {
    /// 纯同步 metadata lease，不在 open 声称已核最新物理 HEAD。
    pub fn open(
        port: &'port dyn ProjectSessionQueryPort,
        request: ProjectFullSavedReadRequest,
        limits: ProjectSavedDocumentReadLimits,
        context: OperationContext,
    ) -> Result<Self, ProjectSessionPortError> {
        check(&context, 0)?;
        let mut meter = ProjectSavedDocumentReadMeter::new(&limits)?;
        let lease = port.session_saved_root_lease(request, limits.full.max_retained_bytes)?;
        let source = lease.source();
        if source.project != request.project
            || source.asset != request.asset
            || source.revision != request.revision
            || source.observed_published_revision != request.expected_published
        {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "saved lease does not match requested source",
            ));
        }
        let bound = buffer_bound(source.content_length)?;
        if bound > limits.full.max_retained_bytes {
            return Err(budget_error("saved retained buffer exceeds budget"));
        }
        meter.usage.retained_bytes_bound = bound;
        check(&context, 0)?;
        Ok(Self {
            port,
            lease,
            context,
            limits,
            meter,
            bytes: None,
        })
    }
    pub fn source(&self) -> ProjectExactSavedSource<'_> {
        self.lease.source()
    }
    pub fn usage(&self) -> ProjectSavedDocumentReadUsage {
        self.meter.snapshot()
    }
    pub fn cancel(&self) {
        self.context.cancellation.cancel();
    }
    pub async fn read_full(&mut self) -> Result<&[u8], ProjectSessionPortError> {
        increment(&mut self.meter.usage.full_requests)?;
        check(&self.context, self.meter.usage.logical_bytes_charged)?;
        if self.meter.usage.full_requests > self.limits.full.max_full_requests {
            return Err(budget_error("saved Full request count exceeds job budget"));
        }
        self.port
            .validate_saved_root_lease(&self.lease, &self.context, &mut self.meter)
            .await?;
        let source = self.lease.source();
        let len = source.content_length;
        let bound = buffer_bound(len)?;
        if len > self.limits.full.max_full_bytes || bound > self.limits.full.max_temporary_bytes {
            return Err(budget_error(
                "saved Full input or temporary projection exceeds budget",
            ));
        }
        let total = self
            .meter
            .usage
            .logical_bytes_charged
            .checked_add(len)
            .ok_or_else(|| budget_error("saved logical accounting overflow"))?;
        if total > self.limits.full.max_logical_bytes {
            return Err(budget_error("saved logical bytes exceed job budget"));
        }
        check(&self.context, total)?;
        self.meter.usage.logical_bytes_charged = total;
        self.meter.usage.temporary_bytes_bound = self.meter.usage.temporary_bytes_bound.max(bound);
        let fresh = if self.bytes.is_none() {
            self.meter.payload_phase(len)?;
            let read = self
                .port
                .read_saved_root_full(&self.lease, &self.context, &mut self.meter)
                .await?;
            check(&self.context, total)?;
            if read.project != source.project
                || read.project_revision != source.observed_published_revision
                || read.asset != source.asset
                || read.revision != source.revision
                || read.role != "content"
                || read.blob != source.content_hash
                || read.bytes.len() as u64 != len
            {
                return Err(error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "saved Full response has another exact source",
                ));
            }
            if read.bytes.capacity() as u64 > bound {
                return Err(budget_error(
                    "saved buffer capacity exceeds admitted projection",
                ));
            }
            // 第二次独立摘要在 payload 的 3L work 投影内；同步调用仅有前后取消点。
            if db::BlobId::for_bytes(&read.bytes) != source.content_hash {
                return Err(error(
                    ProjectSessionErrorCode::StorageUnavailable,
                    "saved Full response digest differs",
                ));
            }
            check(&self.context, total)?;
            Some(read.bytes)
        } else {
            increment(&mut self.meter.usage.cache_hits)?;
            None
        };
        self.port
            .validate_saved_root_lease(&self.lease, &self.context, &mut self.meter)
            .await?;
        check(&self.context, total)?;
        if let Some(bytes) = fresh {
            self.meter.usage.retained_bytes = bytes.len() as u64;
            self.meter.usage.retained_capacity = bytes.capacity() as u64;
            self.bytes = Some(bytes);
        }
        Ok(self.bytes.as_deref().expect("verified saved buffer exists"))
    }
}
fn check(context: &OperationContext, bytes: u64) -> Result<(), ProjectSessionPortError> {
    context.check(bytes).map_err(|cause| {
        crate::session_port::storage_port_error("read full exact saved root", &cause)
    })
}
pub(crate) fn error(code: ProjectSessionErrorCode, message: &str) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "read full exact saved root", message)
}
// This test module uses the Native pollster harness, not wasm-bindgen-test.
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "saved_document_root_reader_tests.rs"]
mod tests;
