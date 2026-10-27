//! 接受来源与持久投影坐标分开。两者都不授予写权限，也不新增作品版本。
use super::*;
use std::sync::{Arc, Mutex, Weak};

/// 原 Session lane、WAL epoch 与接受事件 ordinal 的进程内身份。
/// ResultOnly 也推进 ordinal；作者 cursor 可以不变。弱引用不延长 writer
/// 生命周期，也不会与 lane 中的 SaveFlight 构成拥有关系环。
#[derive(Clone, Debug)]
pub(crate) struct LiveSource {
    lane: Weak<Mutex<flush::Lane>>,
    project: db::ProjectId,
    epoch: crate::ProjectEditSessionId,
    ordinal: u64,
}
impl PartialEq for LiveSource {
    fn eq(&self, other: &Self) -> bool {
        self.lane.ptr_eq(&other.lane)
            && self.project == other.project
            && self.epoch == other.epoch
            && self.ordinal == other.ordinal
    }
}
impl Eq for LiveSource {}
impl LiveSource {
    pub(crate) fn project(&self) -> db::ProjectId {
        self.project
    }
    pub(crate) fn epoch(&self) -> crate::ProjectEditSessionId {
        self.epoch
    }
    pub(crate) fn ordinal(&self) -> u64 {
        self.ordinal
    }
    pub(crate) fn at_ordinal(&self, ordinal: u64) -> Self {
        Self {
            ordinal,
            ..self.clone()
        }
    }
    /// 只供同一已校验候选的接受前捕获；不分配 ID 或安装新的权威状态。
    pub(crate) fn next_event(&self, ordinal: u64) -> Result<Self> {
        require(
            self.ordinal.checked_add(1) == Some(ordinal),
            "live source next accepted event ordinal",
        )?;
        Ok(Self {
            ordinal,
            ..self.clone()
        })
    }
}

/// 已编码计划依赖的确切 CAS 坐标，并不表示这些对象已经耐久发布。
/// LiveSource 相同不能替代本校验：旧 WalFrame 已绑定 source/previous，
/// 日后表示重投影若改变坐标，必须重投影或拒绝旧计划，不能直接安装。
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProjectionSource {
    pub(crate) state: ObjectRef,
    pub(crate) previous_frame: Option<db::BlobId>,
}
impl Runtime {
    pub(crate) fn live_source(&self) -> LiveSource {
        LiveSource {
            lane: Arc::downgrade(&self.lane),
            project: self.project,
            epoch: self.head.head.root_view.wal_epoch,
            ordinal: self.sequence,
        }
    }
    pub(crate) fn base_projection_source(&self) -> ProjectionSource {
        ProjectionSource {
            state: self.state_root.clone(),
            // Coverage ACK 清除 latest_frame，但保留同一个有效前驱。
            previous_frame: self.latest_frame.as_ref().map(|frame| frame.digest).or(self
                .head
                .head
                .root_view
                .covered_frame_id),
        }
    }
    pub(crate) fn projection_source(&self) -> Option<ProjectionSource> {
        match self.pending_reservations.last() {
            Some(last) if last.sequence == self.sequence => {
                last.projected().map(|value| ProjectionSource {
                    state: value.state.clone(),
                    previous_frame: Some(value.frame.digest),
                })
            }
            None if self.sequence == self.head.head.root_view.last_sequence => {
                Some(self.base_projection_source())
            }
            _ => None,
        }
    }
    pub(crate) fn current_projected_frame(&self) -> Option<ObjectRef> {
        self.pending_reservations
            .last()
            .and_then(|row| row.projected())
            .map(|value| value.frame.clone())
            .or_else(|| {
                if self.pending_count == 0 {
                    self.latest_frame.clone()
                } else {
                    None
                }
            })
    }
    pub(crate) fn pending_projected_objects(&self) -> Result<ObjectBatch> {
        let mut budget = Budget::hot();
        let mut objects = ObjectBatch::default();
        for row in self.pending_reservations.ordered(&mut budget)? {
            let value = row
                .projected()
                .ok_or_else(|| invalid("pending projection is not ready"))?;
            let metadata =
                retained_reservation::batch_retained_weight(&value.objects)?.metadata_bytes;
            budget.work(metadata)?;
            budget.stage(metadata)?;
            objects.merge(value.objects.as_ref().clone(), &mut budget)?;
        }
        Ok(objects)
    }
}
