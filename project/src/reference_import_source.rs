//! 导入绑定原 Accepted 来源；磁盘 Head 仅作保留锚，不提供当前作者事实。
//!
//! 此模块只提供来源捕获与观察，不能创建 Session、安装作者或发布资源。
use crate::{ProjectCommandError, ProjectEditCursor, ProjectRevision, reference_format as refs};
use cell_storage::AsyncStorage;
use serde::{Deserialize, Serialize};

/// 可写入 staging manifest 的保守保留锚。
/// 它不包含进程内 lane 身份，重新读取 manifest 不能恢复导入授权。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReferenceImportAnchor {
    pub head: refs::Head,
    pub published_revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub state_epoch: u64,
    pub allocation_epoch: u64,
    pub policy_generation: u64,
    pub accepted_ordinal: u64,
}

/// 唯一可用的来源信用来自原 Session 的弱 lane 与物理观察窗。
/// 同一来源的 recovery ACK 可以推进 Head；新的 Accepted event 会使本来源失效。
#[derive(Clone)]
pub(super) struct ReferenceImportSource {
    anchor: ReferenceImportAnchor,
    live: refs::LiveSource,
    physical: refs::PhysicalReadCapture,
}

impl ReferenceImportSource {
    pub(super) fn capture(
        runtime: &refs::Runtime,
        published_revision: ProjectRevision,
        cursor: ProjectEditCursor,
        state_epoch: u64,
        allocation_epoch: u64,
        policy_generation: u64,
        budget: &mut refs::Budget,
    ) -> Result<Self, ProjectCommandError> {
        runtime.ensure_accept()?;
        let live = runtime.live_source();
        refs::require(
            cursor.session == live.epoch() && runtime.project == live.project(),
            "import Accepted source session/project",
        )?;
        // Head 是受控小元数据；先覆盖结构克隆、字符串和 ObjectRef 的实际保留量。
        // 此预算由调用方的原导入准备作业提供，不能按每次观察重新获得额度。
        let retained = (runtime.head.bytes.len() as u64)
            .checked_mul(16)
            .and_then(|n| n.checked_add(std::mem::size_of::<Self>() as u64))
            .and_then(|n| n.checked_add(4096))
            .ok_or_else(|| refs::budget("import source anchor allocation"))?;
        budget.work(retained)?;
        budget.stage(retained)?;
        budget.resident(retained)?;
        let physical = runtime.capture_physical_read(budget)?;
        Ok(Self {
            anchor: ReferenceImportAnchor {
                head: runtime.head.head.clone(),
                published_revision,
                cursor,
                state_epoch,
                allocation_epoch,
                policy_generation,
                accepted_ordinal: live.ordinal(),
            },
            live,
            physical,
        })
    }

    pub(super) fn anchor(&self) -> &ReferenceImportAnchor {
        &self.anchor
    }

    pub(super) fn validate(
        &self,
        runtime: &refs::Runtime,
        published_revision: ProjectRevision,
        cursor: ProjectEditCursor,
        state_epoch: u64,
        allocation_epoch: u64,
        policy_generation: u64,
    ) -> Result<(), ProjectCommandError> {
        runtime.ensure_accept()?;
        if self.live == runtime.live_source()
            && self.anchor.head.project == runtime.project
            && self.anchor.published_revision == published_revision
            && self.anchor.cursor == cursor
            && self.anchor.state_epoch == state_epoch
            && self.anchor.allocation_epoch == allocation_epoch
            && self.anchor.policy_generation == policy_generation
        {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                crate::ProjectErrorCode::RevisionConflict,
                "import Accepted source changed",
            ))
        }
    }

    /// 只观察 Bootstrap 与小 Head，不完整读取或重建已接受的作者正文。
    /// 完成后仍须在原 Session 锁内调用 validate 和 observation.validate。
    pub(super) async fn observe<S: AsyncStorage>(
        &self,
        storage: &S,
        budget: &mut refs::Budget,
    ) -> Result<refs::PhysicalReadObservation, ProjectCommandError> {
        self.physical.observe(storage, budget).await
    }
}
