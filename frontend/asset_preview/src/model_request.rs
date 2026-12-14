//! 可丢弃的模型/Gaussian/Prefab/Effect 预览兴趣与重试策略。
//! ProjectSession、授权、任务及 GPU 提交仅归 Host。
use std::{sync::Arc, time::Duration};
use web_time::Instant;

use cell_3d::asset::AssetRef;
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};

use crate::{model_data::ModelPreviewData, preview_read::PreviewReadError};

const MAX_BUSY_RETRIES: u8 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 模型预览的项目、项目修订、资源引用和请求代际身份。
/// 只有特效绑定可用浮动引用读取当前已确认作者版本，浏览器预览始终固定保存版本。
pub struct ModelPreviewKey {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub generation: u64,
    pub model: AssetRef,
}

#[derive(Default)]
/// 模型/Gaussian/Prefab/特效的可丢弃预览兴趣及有界 Busy 重试状态。
pub struct ModelPreviewInterest {
    wanted: Option<AssetId>,
    key: Option<ModelPreviewKey>,
    data: Option<Arc<ModelPreviewData>>,
    error: Option<String>,
    generation: u64,
    busy_retries: u8,
    retry_at: Option<Instant>,
}

impl ModelPreviewInterest {
    pub fn wanted(&self) -> Option<AssetId> {
        self.wanted
    }
    pub fn key(&self) -> Option<ModelPreviewKey> {
        self.key
    }
    pub fn data(&self) -> Option<&Arc<ModelPreviewData>> {
        self.data.as_ref()
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn retry_count(&self) -> u8 {
        self.busy_retries
    }
    pub fn retry_due(&self, now: Instant) -> bool {
        self.retry_at.is_none_or(|at| now >= at)
    }

    pub fn reset(&mut self) {
        self.generation = self
            .generation
            .checked_add(1)
            .expect("model preview generation exhausted");
        self.wanted = None;
        self.key = None;
        self.data = None;
        self.error = None;
        self.busy_retries = 0;
        self.retry_at = None;
    }

    pub fn request(
        &mut self,
        asset: AssetId,
        project: Option<ProjectId>,
        revision: Option<ProjectRevision>,
    ) -> bool {
        let unchanged = self.wanted == Some(asset)
            && (self.key.is_some_and(|key| {
                Some(key.project) == project && Some(key.project_revision) == revision
            }) || (self.key.is_none() && self.error.is_some()));
        if unchanged {
            return false;
        }
        if self.wanted != Some(asset) {
            self.reset();
            self.wanted = Some(asset);
        }
        true
    }

    pub fn retry(&mut self, asset: AssetId) -> bool {
        if self.wanted != Some(asset) {
            return false;
        }
        self.error = None;
        self.data = None;
        self.busy_retries = 0;
        self.retry_at = None;
        true
    }

    pub fn set_key(&mut self, key: ModelPreviewKey) -> bool {
        if self.key == Some(key) {
            return false;
        }
        self.key = Some(key);
        self.data = None;
        self.error = None;
        self.busy_retries = 0;
        self.retry_at = None;
        true
    }

    pub fn clear_key(&mut self) {
        self.key = None;
        self.data = None;
    }

    pub fn accepts(&self, key: ModelPreviewKey) -> bool {
        self.key == Some(key)
            && self.wanted == Some(key.model.asset)
            && self.generation == key.generation
    }

    pub fn install(&mut self, key: ModelPreviewKey, data: Arc<ModelPreviewData>) -> bool {
        if !self.accepts(key) {
            return false;
        }
        self.data = Some(data);
        self.busy_retries = 0;
        self.retry_at = None;
        true
    }

    pub fn fail(&mut self, error: PreviewReadError, now: Instant) {
        match error {
            PreviewReadError::Cancelled => self.retry_at = None,
            PreviewReadError::Busy(_) if self.busy_retries < MAX_BUSY_RETRIES => {
                self.busy_retries += 1;
                self.retry_at = Some(now + Duration::from_millis(100));
            }
            PreviewReadError::Busy(message) | PreviewReadError::Failed(message) => {
                self.retry_at = None;
                self.error = Some(message.chars().take(512).collect());
            }
        }
    }

    pub fn dispatch_started(&mut self) {
        self.retry_at = None;
    }

    pub fn dispatch_failed(&mut self, message: String) {
        self.error = Some(message.chars().take(512).collect());
    }

    pub fn is_pending(&self, task_pending: bool, read_pending: bool) -> bool {
        task_pending
            || read_pending
            || (self.wanted.is_some() && self.data.is_none() && self.error.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(value: u128) -> AssetId {
        AssetId::from_bytes(value.to_be_bytes()).unwrap()
    }
    fn key(generation: u64) -> ModelPreviewKey {
        ModelPreviewKey {
            project: ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap(),
            project_revision: ProjectRevision::new(7),
            generation,
            model: AssetRef {
                asset: asset(2),
                revision: Some(db::AssetRevisionId::from_bytes(3_u128.to_be_bytes()).unwrap()),
            },
        }
    }

    #[test]
    fn effect_binding_rejects_saved_receipts_on_the_same_project_revision() {
        let mut interest = ModelPreviewInterest::default();
        let target = key(interest.generation());
        assert!(interest.request(
            target.model.asset,
            Some(target.project),
            Some(target.project_revision),
        ));
        let saved = key(interest.generation());
        interest.set_key(saved);
        assert!(interest.accepts(saved));
        let mut author = saved;
        author.model.revision = None;
        assert!(interest.set_key(author));
        assert!(interest.accepts(author));
        assert!(!interest.accepts(saved));
        interest.reset();
        assert!(!interest.accepts(author));
    }

    #[test]
    fn reset_retires_old_results_and_busy_retry_is_bounded() {
        let mut interest = ModelPreviewInterest::default();
        assert!(interest.request(
            asset(2),
            Some(key(1).project),
            Some(key(1).project_revision)
        ));
        let first = key(interest.generation());
        interest.set_key(first);
        assert!(interest.accepts(first));
        interest.reset();
        assert!(!interest.accepts(first));
        assert!(interest.request(asset(2), Some(first.project), Some(first.project_revision)));
        let current = key(interest.generation());
        interest.set_key(current);
        for _ in 0..MAX_BUSY_RETRIES {
            interest.fail(PreviewReadError::Busy("busy".into()), Instant::now());
            assert!(interest.error().is_none());
        }
        interest.fail(PreviewReadError::Busy("busy".into()), Instant::now());
        assert_eq!(interest.error(), Some("busy"));
        assert!(!interest.is_pending(false, false));
    }
}
