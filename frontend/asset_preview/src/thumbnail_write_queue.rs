//! Bounded, disposable write-behind queue for derived thumbnail cache entries.
//! Author resources and ProjectSession remain untouched if a cache write fails.
use std::collections::{BTreeMap, VecDeque};

use cell_3d::projection::ResourceVersion;
use db::AssetId;

use crate::{image_decode::ImageRaster, thumbnail_cache::ThumbnailIdentity};

pub const MAX_QUEUED_WRITES: usize = 32;

#[derive(Clone)]
pub struct ThumbnailWrite {
    pub identity: ThumbnailIdentity,
    pub dependencies: BTreeMap<AssetId, ResourceVersion>,
    pub raster: ImageRaster,
}

#[derive(Default)]
pub struct ThumbnailWriteQueue {
    pending: VecDeque<ThumbnailWrite>,
    in_flight: Option<ThumbnailIdentity>,
    dropped: u64,
    last_error: Option<String>,
}

impl ThumbnailWriteQueue {
    pub fn enqueue(&mut self, write: ThumbnailWrite) {
        if let Some(existing) = self
            .pending
            .iter_mut()
            .find(|existing| existing.identity == write.identity)
        {
            // The same root revision may resolve a newer floating dependency.
            *existing = write;
            return;
        }
        if self.pending.len() == MAX_QUEUED_WRITES {
            self.pending.pop_front();
            self.dropped += 1;
        }
        self.pending.push_back(write);
    }

    pub fn next(&self) -> Option<&ThumbnailWrite> {
        self.in_flight
            .is_none()
            .then(|| self.pending.front())
            .flatten()
    }

    pub fn mark_dispatched(&mut self, identity: ThumbnailIdentity) -> bool {
        if self.in_flight.is_some()
            || self
                .pending
                .front()
                .is_none_or(|write| write.identity != identity)
        {
            return false;
        }
        self.pending.pop_front();
        self.in_flight = Some(identity);
        true
    }

    pub fn finish(&mut self, identity: Option<ThumbnailIdentity>, error: Option<String>) {
        let Some(expected) = self.in_flight.take() else {
            self.last_error = Some("缩略图缓存收到没有对应任务的写入回执".into());
            return;
        };
        if identity.is_some_and(|identity| identity != expected) {
            self.last_error = Some("缩略图缓存写入回执身份不匹配".into());
        } else if let Some(error) = error {
            self.last_error = Some(error);
        }
    }

    pub fn fail_undispatched(&mut self, error: String) {
        self.pending.pop_front();
        self.last_error = Some(error);
    }

    pub fn clear_pending(&mut self) {
        self.pending.clear();
        self.last_error = None;
    }

    pub fn in_flight(&self) -> Option<ThumbnailIdentity> {
        self.in_flight
    }

    pub fn has_work(&self) -> bool {
        self.in_flight.is_some() || !self.pending.is_empty()
    }

    pub fn queued_len(&self) -> usize {
        self.pending.len()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use db::{AssetRevisionId, ProjectId};

    fn write(seed: u8) -> ThumbnailWrite {
        ThumbnailWrite {
            identity: ThumbnailIdentity {
                project: ProjectId::from_bytes([1; 16]).unwrap(),
                asset: AssetId::from_bytes([seed; 16]).unwrap(),
                revision: AssetRevisionId::from_bytes([seed; 16]).unwrap(),
                profile: 1,
            },
            dependencies: BTreeMap::new(),
            raster: ImageRaster {
                pixels: vec![seed; 4].into(),
                width: 1,
                height: 1,
            },
        }
    }

    #[test]
    fn duplicate_replaces_pending_and_inflight_result_never_discards_next() {
        let mut queue = ThumbnailWriteQueue::default();
        queue.enqueue(write(1));
        let first = queue.next().unwrap().identity;
        assert!(queue.mark_dispatched(first));
        queue.enqueue(write(2));
        queue.enqueue(write(2));
        assert_eq!(queue.queued_len(), 1);
        assert!(queue.next().is_none());
        queue.finish(Some(first), None);
        assert_eq!(queue.next().unwrap().identity, write(2).identity);
    }

    #[test]
    fn reset_drops_waiting_old_project_but_keeps_inflight_receipt() {
        let mut queue = ThumbnailWriteQueue::default();
        queue.enqueue(write(1));
        let first = queue.next().unwrap().identity;
        queue.mark_dispatched(first);
        queue.enqueue(write(2));
        queue.clear_pending();
        assert!(queue.has_work());
        let mut next_project = write(3);
        next_project.identity.project = ProjectId::from_bytes([2; 16]).unwrap();
        queue.enqueue(next_project.clone());
        queue.finish(Some(first), Some("quota exceeded".into()));
        assert_eq!(queue.next().unwrap().identity, next_project.identity);
        assert_eq!(queue.last_error(), Some("quota exceeded"));
    }

    #[test]
    fn queue_is_bounded_and_keeps_latest_entries() {
        let mut queue = ThumbnailWriteQueue::default();
        for seed in 1..=40 {
            queue.enqueue(write(seed));
        }
        assert_eq!(queue.queued_len(), MAX_QUEUED_WRITES);
        assert_eq!(queue.dropped(), 8);
        assert_eq!(queue.next().unwrap().identity, write(9).identity);
    }
}
