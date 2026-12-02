//! 可丢弃的缩略图读取/GPU 交接身份。
//! ProjectTaskHost、取消令牌、ProjectSession 和 GPU 提交仍归 Host。
use std::sync::Arc;

use crate::thumbnail_cache::ThumbnailDependencies;

use scene_editor::AssetResourceSnapshot;

use crate::asset_thumbnail::ThumbnailRequestKey;

#[derive(Default)]
/// 缩略图读取、就绪快照和 GPU 任务的精确交接身份，Host 负责实际执行。
pub struct ThumbnailJobs {
    pending_read: Option<ThumbnailRequestKey>,
    ready: Option<(ThumbnailRequestKey, Arc<AssetResourceSnapshot>)>,
    gpu_pending: Option<ThumbnailRequestKey>,
    gpu_dependencies: Option<ThumbnailDependencies>,
}

impl ThumbnailJobs {
    pub fn pending_read(&self) -> Option<&ThumbnailRequestKey> {
        self.pending_read.as_ref()
    }

    pub fn begin_read(&mut self, key: ThumbnailRequestKey) {
        debug_assert!(self.pending_read.is_none());
        self.pending_read = Some(key);
    }

    pub fn finish_read(&mut self) -> Option<ThumbnailRequestKey> {
        self.pending_read.take()
    }

    pub fn clear_pending_read(&mut self) {
        self.pending_read = None;
    }

    pub fn ready(&self) -> Option<&(ThumbnailRequestKey, Arc<AssetResourceSnapshot>)> {
        self.ready.as_ref()
    }

    pub fn install_ready(
        &mut self,
        key: ThumbnailRequestKey,
        snapshot: Arc<AssetResourceSnapshot>,
    ) {
        self.ready = Some((key, snapshot));
    }

    pub fn take_ready(&mut self) -> Option<(ThumbnailRequestKey, Arc<AssetResourceSnapshot>)> {
        self.ready.take()
    }

    pub fn clear_ready(&mut self) {
        self.ready = None;
    }

    pub fn gpu_pending(&self) -> Option<&ThumbnailRequestKey> {
        self.gpu_pending.as_ref()
    }

    pub fn begin_gpu(&mut self, key: ThumbnailRequestKey, dependencies: ThumbnailDependencies) {
        debug_assert!(self.gpu_pending.is_none());
        self.gpu_pending = Some(key);
        self.gpu_dependencies = Some(dependencies);
    }

    /// 无关或迟到回执不能释放另一任务的串行门禁。
    pub fn finish_gpu(&mut self, key: &ThumbnailRequestKey) -> Option<ThumbnailDependencies> {
        if self.gpu_pending.as_ref() != Some(key) {
            return None;
        }
        self.gpu_pending = None;
        self.gpu_dependencies.take()
    }

    pub fn discard_gpu(&mut self, key: &ThumbnailRequestKey) -> bool {
        let matched = self.gpu_pending.as_ref() == Some(key);
        self.finish_gpu(key);
        matched
    }

    pub fn gpu_dependencies(&self, key: &ThumbnailRequestKey) -> Option<&ThumbnailDependencies> {
        (self.gpu_pending.as_ref() == Some(key))
            .then_some(self.gpu_dependencies.as_ref())
            .flatten()
    }

    /// 重置展示资格时保留进行中的读取/GPU 键，直到 Host 消费回执。
    /// 旧键不能释放新任务的门禁。
    pub fn reset_view(&mut self) {
        self.ready = None;
        self.gpu_dependencies = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_thumbnail::THUMBNAIL_PROFILE;
    use db::{AssetId, AssetRevisionId, ProjectId};

    fn key(value: u128) -> ThumbnailRequestKey {
        ThumbnailRequestKey {
            project: ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap(),
            asset: AssetId::from_bytes(value.to_be_bytes()).unwrap(),
            revision: AssetRevisionId::from_bytes((value + 1000).to_be_bytes()).unwrap(),
            project_revision: cell_project::ProjectRevision::new(7),
            generation: 3,
            profile: THUMBNAIL_PROFILE,
        }
    }

    #[test]
    fn unrelated_gpu_receipt_cannot_release_current_gate() {
        let current = key(10);
        let other = key(11);
        let mut jobs = ThumbnailJobs::default();
        jobs.begin_gpu(current.clone(), Default::default());
        assert!(!jobs.discard_gpu(&other));
        assert_eq!(jobs.gpu_pending(), Some(&current));
        assert!(jobs.discard_gpu(&current));
        assert!(jobs.gpu_pending().is_none());
    }

    #[test]
    fn view_reset_keeps_unconsumed_read_and_gpu_receipts() {
        let current = key(10);
        let mut jobs = ThumbnailJobs::default();
        jobs.begin_read(current.clone());
        jobs.begin_gpu(current.clone(), Default::default());
        jobs.reset_view();
        assert_eq!(jobs.pending_read(), Some(&current));
        assert_eq!(jobs.gpu_pending(), Some(&current));
        assert_eq!(jobs.finish_read(), Some(current.clone()));
        assert!(jobs.finish_gpu(&current).is_none());
        assert!(jobs.gpu_pending().is_none());
    }
}
