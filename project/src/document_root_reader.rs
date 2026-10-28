//! 已有作者内存根的显式 Full 读取作业；尚未接入生产消费者。
//!
//! 只封装原 Session Port/lease，不读取 Saved、物理页或依赖。费用是编码投影的
//! 保守上界，不是完整 typed 内存、编码器内部临时分配或实际 CPU/RSS 的证明。

use cell_storage::OperationContext;

use crate::{
    ProjectAuthorRootLease, ProjectDocumentRootId, ProjectEditCursor, ProjectRevision,
    ProjectSessionErrorCode, ProjectSessionPortError, ProjectSessionQueryPort,
};

const OPERATION: &str = "read full author root";

/// 调用方在原能力范围内显式提供的额度；不提供扩大项目容量的默认值。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectDocumentReadLimits {
    pub max_full_bytes: u64,
    pub max_logical_bytes: u64,
    pub max_full_requests: u64,
    /// 持有的根可能编码出的完整正文上界，不是完整 typed 根的内存大小。
    pub max_retained_bytes: u64,
    /// 同步物化的编码投影上界；不涵盖领域编码器内部的其它分配。
    pub max_temporary_bytes: u64,
}

/// 原 Session 接受的作者来源；不能用项目 revision 单独替代作者 cursor。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectFullAuthorReadRequest {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub expected_published: ProjectRevision,
    pub expected_cursor: ProjectEditCursor,
}

/// ConfirmedAuthor 观察来源，不是 Saved anchor、物理对象定位或写入凭证。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectConfirmedAuthorSource<'a> {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub published_revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub root: ProjectDocumentRootId,
    pub domain: &'a str,
    pub working_schema: Option<&'a str>,
}

/// 一个作业的单调账本。缓存命中同样按完整编码上界收取逻辑费用。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProjectDocumentReadUsage {
    /// 所有 Full 调用，包括随后取消、失权或超限的调用；饱和后不再准入。
    pub full_requests: u64,
    /// 实际调用原同步 materialize 的次数，不是实际 encode 次数。
    pub materialize_requests: u64,
    /// 已准入请求的编码上界之和；失败不退款，也不在缓存命中时免除。
    pub logical_bytes_charged: u64,
    pub retained_bytes_bound: u64,
    /// 已准入物化请求的最大编码投影上界，不是实测临时内存峰值。
    pub temporary_bytes_bound: u64,
    /// 本 RAM reader 发起的物理 I/O；不包含项目打开或预先准备正文的成本。
    pub physical_io_bytes: u64,
}

/// 仅支持已有 working copy 的作者 Full 读取。不能 Clone 或重新绑定来源。
///
/// 每次读取均重新授权；返回正文借用不能超出本作业。调用者若复制输出或将其
/// 用于后续动作，仍须按该动作的原授权/来源合同处理。丢弃作业释放其 lease；
/// 它没有持久 reader pin，也不提供 P5 删除保护。
pub struct ProjectFullAuthorReader<'port> {
    port: &'port dyn ProjectSessionQueryPort,
    lease: ProjectAuthorRootLease,
    context: OperationContext,
    limits: ProjectDocumentReadLimits,
    usage: ProjectDocumentReadUsage,
}

impl<'port> ProjectFullAuthorReader<'port> {
    /// 不补建 working copy，不回退到完整 Saved 或另一 Project Session。
    pub fn open_author(
        port: &'port dyn ProjectSessionQueryPort,
        request: ProjectFullAuthorReadRequest,
        limits: ProjectDocumentReadLimits,
        context: OperationContext,
    ) -> Result<Self, ProjectSessionPortError> {
        check_context(&context, 0)?;
        let lease = port.session_author_root_lease(
            request.project,
            request.asset,
            request.expected_published,
            request.expected_cursor,
            limits.max_retained_bytes,
        )?;
        // 不信任其它 Port 实现返回的错 source；原 lease 的身份仍由原 Port 验证。
        if lease.project() != request.project
            || lease.asset() != request.asset
            || lease.published_revision() != request.expected_published
            || lease.cursor() != request.expected_cursor
        {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "author lease does not match the requested source",
            ));
        }
        port.validate_author_root_lease(&lease)?;
        let retained_bytes_bound = encoded_bound(&lease)?;
        if retained_bytes_bound > limits.max_retained_bytes {
            return Err(budget_error(
                "retained author encoding bound exceeds budget",
            ));
        }
        check_context(&context, 0)?;
        Ok(Self {
            port,
            lease,
            context,
            limits,
            usage: ProjectDocumentReadUsage {
                retained_bytes_bound,
                ..Default::default()
            },
        })
    }

    pub fn source(&self) -> ProjectConfirmedAuthorSource<'_> {
        ProjectConfirmedAuthorSource {
            project: self.lease.project(),
            asset: self.lease.asset(),
            published_revision: self.lease.published_revision(),
            cursor: self.lease.cursor(),
            root: self.lease.root_identity(),
            domain: self.lease.domain(),
            working_schema: self.lease.working_schema(),
        }
    }

    pub fn usage(&self) -> ProjectDocumentReadUsage {
        self.usage
    }

    /// 使用原 OperationContext 的共享取消 token；取消不修改作品或历史。
    pub fn cancel(&self) {
        self.context.cancellation.cancel();
    }

    /// 显式同步全文物化，只有调用前/调用后取消点，没有中途抢占或 deadline。
    pub fn read_full(&mut self) -> Result<&[u8], ProjectSessionPortError> {
        let requests = self.usage.full_requests.checked_add(1);
        self.usage.full_requests = requests.unwrap_or(u64::MAX);
        self.check_authority()?;
        let result = match self.prepare_full_read(requests.is_some()) {
            Ok(max_bytes) => self.lease.materialize(self.port, max_bytes),
            Err(cause) => Err(cause),
        };
        // 包括预算拒绝和 materialize 失败，交付前仍复核取消和当前授权。
        self.check_authority()?;
        result
    }

    fn prepare_full_read(&mut self, count_valid: bool) -> Result<usize, ProjectSessionPortError> {
        if !count_valid || self.usage.full_requests > self.limits.max_full_requests {
            return Err(budget_error("full author request count exceeds job budget"));
        }
        let bound = encoded_bound(&self.lease)?;
        if bound > self.usage.retained_bytes_bound {
            return Err(budget_error(
                "held author encoding bound grew after admission",
            ));
        }
        if bound > self.limits.max_full_bytes {
            return Err(budget_error("full author encoding bound exceeds budget"));
        }
        if bound > self.limits.max_temporary_bytes {
            return Err(budget_error(
                "temporary author encoding bound exceeds budget",
            ));
        }
        let total = self
            .usage
            .logical_bytes_charged
            .checked_add(bound)
            .ok_or_else(|| budget_error("author logical byte accounting overflow"))?;
        if total > self.limits.max_logical_bytes {
            return Err(budget_error("author logical bytes exceed job budget"));
        }
        check_context(&self.context, total)?;
        let max_bytes = usize::try_from(bound)
            .map_err(|_| budget_error("author encoding bound exceeds platform size"))?;

        // 在原同步编码前准入并收费；其后的失败、取消、失权都不回退账本。
        self.usage.logical_bytes_charged = total;
        self.usage.temporary_bytes_bound = self.usage.temporary_bytes_bound.max(bound);
        self.usage.materialize_requests += 1;
        Ok(max_bytes)
    }

    fn check_authority(&self) -> Result<(), ProjectSessionPortError> {
        check_context(&self.context, self.usage.logical_bytes_charged)?;
        self.port.validate_author_root_lease(&self.lease)
    }
}

fn encoded_bound(lease: &ProjectAuthorRootLease) -> Result<u64, ProjectSessionPortError> {
    u64::try_from(lease.encoded_size_upper_bound())
        .map_err(|_| budget_error("author encoding bound exceeds accounting size"))
}

fn check_context(context: &OperationContext, bytes: u64) -> Result<(), ProjectSessionPortError> {
    context
        .check(bytes)
        .map_err(|cause| crate::session_port::storage_port_error(OPERATION, &cause))
}

fn budget_error(message: &'static str) -> ProjectSessionPortError {
    error(ProjectSessionErrorCode::BudgetExceeded, message)
}

fn error(code: ProjectSessionErrorCode, message: &'static str) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, OPERATION, message)
}

#[cfg(test)]
#[path = "document_root_reader_tests.rs"]
mod tests;
