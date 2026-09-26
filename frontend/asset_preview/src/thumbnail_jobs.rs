//! Disposable thumbnail read/GPU handoff identities. The Host still owns
//! ProjectTaskHost, cancellation tokens, ProjectSession and GPU submission.
use std::{collections::BTreeMap, sync::Arc};

use cell_3d::projection::ResourceVersion;
use db::AssetId;
use scene_editor::AssetResourceSnapshot;

use crate::asset_thumbnail::ThumbnailRequestKey;

#[derive(Default)]
pub struct ThumbnailJobs {
    pending_read: Option<ThumbnailRequestKey>,
    ready: Option<(ThumbnailRequestKey, Arc<AssetResourceSnapshot>)>,
    gpu_pending: Option<ThumbnailRequestKey>,
    gpu_dependencies: Option<BTreeMap<AssetId, ResourceVersion>>,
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

    pub fn begin_gpu(
        &mut self,
        key: ThumbnailRequestKey,
        dependencies: BTreeMap<AssetId, ResourceVersion>,
    ) {
        debug_assert!(self.gpu_pending.is_none());
        self.gpu_pending = Some(key);
        self.gpu_dependencies = Some(dependencies);
    }

    /// An unrelated or late receipt cannot release another job's serial gate.
    pub fn finish_gpu(
        &mut self,
        key: &ThumbnailRequestKey,
    ) -> Option<BTreeMap<AssetId, ResourceVersion>> {
        if self.gpu_pending.as_ref() != Some(key) {
            return None;
        }
        self.gpu_pending = None;
        Some(self.gpu_dependencies.take().unwrap_or_default())
    }

    pub fn discard_gpu(&mut self, key: &ThumbnailRequestKey) -> bool {
        self.finish_gpu(key).is_some()
    }

    /// Reset presentation authority but keep in-flight read/GPU keys until the
    /// Host consumes their receipts. Neither old key can free a newer gate.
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
        jobs.begin_gpu(current.clone(), BTreeMap::new());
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
        jobs.begin_gpu(current.clone(), BTreeMap::new());
        jobs.reset_view();
        assert_eq!(jobs.pending_read(), Some(&current));
        assert_eq!(jobs.gpu_pending(), Some(&current));
        assert_eq!(jobs.finish_read(), Some(current.clone()));
        assert!(jobs.finish_gpu(&current).is_some());
    }
}
