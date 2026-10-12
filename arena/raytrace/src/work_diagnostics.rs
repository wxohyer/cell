//! Fixed Host observations of actual encoded work, sharing the batch collector's
//! existing admitted owner and completion callback. Spans may overlap.
use render::pathtrace::job::{EncodedJobWork, EncodedReadbackWork};
use serde::Serialize;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct WorkCounter {
    pub submitted_batches: u64,
    pub completed_batches: u64,
    pub observed_batches: u64,
    pub submitted_units: u64,
    pub completed_units: u64,
    pub observed_units: u64,
}
impl WorkCounter {
    fn record(&mut self, boundary: usize, units: u64) -> bool {
        if units == 0 {
            return true;
        }
        let (count, work) = match boundary {
            0 => (&mut self.submitted_batches, &mut self.submitted_units),
            1 => (&mut self.completed_batches, &mut self.completed_units),
            _ => (&mut self.observed_batches, &mut self.observed_units),
        };
        let Some(next_count) = count.checked_add(1) else {
            return false;
        };
        let Some(next_work) = work.checked_add(units) else {
            return false;
        };
        *count = next_count;
        *work = next_work;
        true
    }
    fn balanced(&self) -> bool {
        self.submitted_batches == self.completed_batches
            && self.completed_batches == self.observed_batches
            && self.submitted_units == self.completed_units
            && self.completed_units == self.observed_units
    }
}
#[derive(Clone, Copy)]
struct PendingReadback {
    work: EncodedReadbackWork,
    sequence: u64,
    submit: Instant,
    callback: Option<Instant>,
    observed: Option<Instant>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct AcceptedReadback {
    pub ticket_generation: u64,
    pub epoch: u32,
    pub width: u32,
    pub height: u32,
    pub raw_bytes: u64,
    pub requires_verified_sweep: bool,
    pub snapshot_serial: u64,
    pub min_spp: u32,
    pub max_spp: u32,
    pub submit_to_callback_seconds: f64,
    pub submit_to_callback_observed_seconds: f64,
    pub submit_to_accepted_cpu_image_seconds: f64,
    pub first_submission_to_accepted_cpu_image_seconds: f64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct WorkDiagnosticsSnapshot {
    pub enabled: bool,
    pub valid: bool,
    pub upload_bytes: WorkCounter,
    pub sampling_pixels: WorkCounter,
    pub readback_bytes: WorkCounter,
    pub publication_copy_bytes: WorkCounter,
    pub unclassified_work_path_batches: u64,
    pub expected_scene_upload_bytes: Option<u64>,
    pub upload_first_submit_to_last_callback_seconds: Option<f64>,
    pub upload_first_submit_to_last_callback_observed_seconds: Option<f64>,
    pub upload_first_submit_to_ready_observed_seconds: Option<f64>,
    pub sampling_first_submit_to_last_callback_seconds: Option<f64>,
    pub sampling_first_submit_to_last_observed_seconds: Option<f64>,
    pub accepted_readbacks: u64,
    pub pending_readbacks: u32,
    #[serde(skip)]
    pub first_cpu_image_accepted_at: Option<Instant>,
    pub first_cpu_image: Option<AcceptedReadback>,
    pub last_cpu_image: Option<AcceptedReadback>,
}
#[derive(Default)]
pub(crate) struct WorkState {
    enabled: bool,
    valid: bool,
    upload: WorkCounter,
    sample: WorkCounter,
    readback: WorkCounter,
    publication: WorkCounter,
    other: u64,
    origin: Option<Instant>,
    upload_first: Option<Instant>,
    upload_callback: Option<Instant>,
    upload_observed: Option<Instant>,
    upload_ready: Option<Instant>,
    expected_upload: Option<u64>,
    sample_first: Option<Instant>,
    sample_callback: Option<Instant>,
    sample_observed: Option<Instant>,
    pending_readback: Option<PendingReadback>,
    accepted_count: u64,
    first_accepted_at: Option<Instant>,
    first_image: Option<AcceptedReadback>,
    last_image: Option<AcceptedReadback>,
}
fn span(first: Option<Instant>, last: Option<Instant>) -> Option<f64> {
    last?
        .checked_duration_since(first?)
        .map(|v| v.as_secs_f64())
}
impl WorkState {
    fn counters(&mut self, work: EncodedJobWork, boundary: usize) {
        self.valid &= self.upload.record(boundary, work.scene_upload_bytes);
        self.valid &= self.sample.record(
            boundary,
            work.sampling_tile.map_or(0, |v| u64::from(v.count)),
        );
        self.valid &= self
            .readback
            .record(boundary, work.readback.map_or(0, |v| v.raw_bytes));
        self.valid &= self
            .publication
            .record(boundary, work.publication_copy_bytes);
    }
    pub(crate) fn submitted(&mut self, work: EncodedJobWork, sequence: u64, now: Instant) {
        if !self.enabled {
            self.enabled = true;
            self.valid = true;
        }
        self.origin.get_or_insert(now);
        self.counters(work, 0);
        if work.unclassified_work_path {
            if let Some(count) = self.other.checked_add(1) {
                self.other = count;
            } else {
                self.valid = false;
            }
        }
        if work.scene_upload_bytes > 0 {
            self.upload_first.get_or_insert(now);
        }
        if work.sampling_tile.is_some() {
            self.sample_first.get_or_insert(now);
        }
        if let Some(readback) = work.readback {
            if self.pending_readback.is_some()
                || readback.raw_bytes == 0
                || readback.ticket_generation == 0
                || self
                    .last_image
                    .is_some_and(|last| readback.ticket_generation <= last.ticket_generation)
            {
                self.valid = false;
            }
            self.pending_readback = Some(PendingReadback {
                work: readback,
                sequence,
                submit: now,
                callback: None,
                observed: None,
            });
        }
    }
    pub(crate) fn completed(&mut self, work: EncodedJobWork, sequence: u64, now: Instant) {
        self.counters(work, 1);
        if work.scene_upload_bytes > 0 {
            self.upload_callback = Some(now);
        }
        if work.sampling_tile.is_some() {
            self.sample_callback = Some(now);
        }
        if work.readback.is_some() {
            if let Some(pending) = &mut self.pending_readback {
                if pending.sequence != sequence
                    || Some(pending.work) != work.readback
                    || pending.callback.is_some()
                    || now < pending.submit
                {
                    self.valid = false;
                } else {
                    pending.callback = Some(now);
                }
            } else {
                self.valid = false;
            }
        }
    }
    pub(crate) fn observed(&mut self, work: EncodedJobWork, sequence: u64, now: Instant) {
        self.counters(work, 2);
        if work.scene_upload_bytes > 0 {
            self.upload_observed = Some(now);
        }
        if work.sampling_tile.is_some() {
            self.sample_observed = Some(now);
        }
        if work.readback.is_some() {
            if let Some(pending) = &mut self.pending_readback {
                if pending.sequence != sequence
                    || Some(pending.work) != work.readback
                    || pending.observed.is_some()
                    || pending.callback.is_none_or(|callback| now < callback)
                {
                    self.valid = false;
                } else {
                    pending.observed = Some(now);
                }
            } else {
                self.valid = false;
            }
        }
    }
    pub(crate) fn preparation_progress(&mut self, completed: u64, total: u64, now: Instant) {
        if !self.enabled {
            return;
        }
        if self
            .expected_upload
            .is_some_and(|expected| expected != total)
            || completed > total
        {
            self.valid = false;
        }
        self.expected_upload = Some(total);
        if completed == total && self.upload_ready.is_none() {
            if self.upload.observed_units != total
                || total == 0
                || self.upload_observed.is_none_or(|last| now < last)
            {
                self.valid = false;
            } else {
                self.upload_ready = Some(now);
            }
        }
    }
    /// Called only after the original Core retirement has accepted an image and
    /// advanced snapshot_serial. It does not decode or request another image.
    pub(crate) fn image_accepted(
        &mut self,
        serial: u64,
        epoch: u32,
        width: u32,
        height: u32,
        min_spp: u32,
        max_spp: u32,
        now: Instant,
    ) {
        if !self.enabled {
            return;
        }
        if serial == self.accepted_count {
            return;
        }
        let Some(pending) = self.pending_readback else {
            self.valid = false;
            return;
        };
        let expected = pending.work;
        let Some(callback) = span(Some(pending.submit), pending.callback) else {
            self.valid = false;
            return;
        };
        let Some(observed) = span(Some(pending.submit), pending.observed) else {
            self.valid = false;
            return;
        };
        let Some(accepted) = span(Some(pending.submit), Some(now)) else {
            self.valid = false;
            return;
        };
        let Some(since_origin) = span(self.origin, Some(now)) else {
            self.valid = false;
            return;
        };
        if self.accepted_count.checked_add(1) != Some(serial)
            || (epoch, width, height) != (expected.epoch, expected.width, expected.height)
            || pending.observed.is_none_or(|last| now < last)
            || min_spp > max_spp
        {
            self.valid = false;
            return;
        }
        let image = AcceptedReadback {
            ticket_generation: expected.ticket_generation,
            epoch,
            width,
            height,
            raw_bytes: expected.raw_bytes,
            requires_verified_sweep: expected.requires_verified_sweep,
            snapshot_serial: serial,
            min_spp,
            max_spp,
            submit_to_callback_seconds: callback,
            submit_to_callback_observed_seconds: observed,
            submit_to_accepted_cpu_image_seconds: accepted,
            first_submission_to_accepted_cpu_image_seconds: since_origin,
        };
        self.accepted_count = serial;
        self.pending_readback = None;
        self.first_accepted_at.get_or_insert(now);
        self.first_image.get_or_insert(image);
        self.last_image = Some(image);
    }
    pub(crate) fn snapshot(&self) -> WorkDiagnosticsSnapshot {
        WorkDiagnosticsSnapshot {
            enabled: self.enabled,
            valid: !self.enabled
                || (self.valid
                    && self.upload.balanced()
                    && self.sample.balanced()
                    && self.readback.balanced()
                    && self.publication.balanced()
                    && self.pending_readback.is_none()
                    && self.accepted_count == self.readback.submitted_batches),
            upload_bytes: self.upload,
            sampling_pixels: self.sample,
            readback_bytes: self.readback,
            publication_copy_bytes: self.publication,
            unclassified_work_path_batches: self.other,
            expected_scene_upload_bytes: self.expected_upload,
            upload_first_submit_to_last_callback_seconds: span(
                self.upload_first,
                self.upload_callback,
            ),
            upload_first_submit_to_last_callback_observed_seconds: span(
                self.upload_first,
                self.upload_observed,
            ),
            upload_first_submit_to_ready_observed_seconds: span(
                self.upload_first,
                self.upload_ready,
            ),
            sampling_first_submit_to_last_callback_seconds: span(
                self.sample_first,
                self.sample_callback,
            ),
            sampling_first_submit_to_last_observed_seconds: span(
                self.sample_first,
                self.sample_observed,
            ),
            accepted_readbacks: self.accepted_count,
            pending_readbacks: u32::from(self.pending_readback.is_some()),
            first_cpu_image_accepted_at: self.first_accepted_at,
            first_cpu_image: self.first_image,
            last_cpu_image: self.last_image,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render::pathtrace::tracer::TraceTile;
    use std::time::Duration;
    fn at(start: Instant, milliseconds: u64) -> Instant {
        start + Duration::from_millis(milliseconds)
    }
    fn readback() -> EncodedJobWork {
        EncodedJobWork {
            readback: Some(EncodedReadbackWork {
                ticket_generation: 11,
                epoch: 2,
                width: 4,
                height: 4,
                raw_bytes: 1280,
                requires_verified_sweep: false,
            }),
            ..Default::default()
        }
    }
    fn cycle(state: &mut WorkState, work: EncodedJobWork, sequence: u64, start: Instant, ms: u64) {
        state.submitted(work, sequence, at(start, ms));
        state.completed(work, sequence, at(start, ms + 1));
        state.observed(work, sequence, at(start, ms + 2));
    }
    #[test]
    fn actual_work_boundaries_and_cpu_acceptance_remain_separate_and_overlap() {
        let start = Instant::now();
        let mut state = WorkState::default();
        let upload = EncodedJobWork {
            scene_upload_bytes: 100,
            ..Default::default()
        };
        cycle(&mut state, upload, 1, start, 0);
        state.preparation_progress(100, 100, at(start, 3));
        let mixed = EncodedJobWork {
            sampling_tile: Some(TraceTile {
                start: 0,
                count: 16,
            }),
            publication_copy_bytes: 1280,
            ..Default::default()
        };
        cycle(&mut state, mixed, 2, start, 4);
        cycle(&mut state, readback(), 3, start, 8);
        assert!(!state.snapshot().valid); // Queue callback is not accepted CPU pixels.
        state.image_accepted(1, 2, 4, 4, 4, 4, at(start, 11));
        let snap = state.snapshot();
        assert!(snap.enabled && snap.valid);
        assert_eq!(snap.upload_bytes.observed_units, 100);
        assert_eq!(snap.sampling_pixels.observed_units, 16);
        assert_eq!(snap.publication_copy_bytes.observed_units, 1280);
        assert_eq!(snap.readback_bytes.observed_units, 1280);
        assert_eq!(
            snap.upload_first_submit_to_ready_observed_seconds,
            Some(0.003)
        );
        let first = snap.first_cpu_image.unwrap();
        assert_eq!(first.ticket_generation, 11);
        assert_eq!(first.submit_to_callback_seconds, 0.001);
        assert_eq!(first.submit_to_callback_observed_seconds, 0.002);
        assert_eq!(first.submit_to_accepted_cpu_image_seconds, 0.003);
        assert_eq!(first.first_submission_to_accepted_cpu_image_seconds, 0.011);
    }
    #[test]
    fn stale_epoch_missing_callback_or_serial_jump_never_claim_accepted_image() {
        let now = Instant::now();
        for fault in 0..3 {
            let mut state = WorkState::default();
            state.submitted(readback(), 1, now);
            if fault != 1 {
                state.completed(readback(), 1, at(now, 1));
                state.observed(readback(), 1, at(now, 2));
            }
            state.image_accepted(
                if fault == 2 { 2 } else { 1 },
                if fault == 0 { 3 } else { 2 },
                4,
                4,
                4,
                4,
                at(now, 3),
            );
            assert!(!state.snapshot().valid);
            assert_eq!(state.snapshot().accepted_readbacks, 0);
            assert_eq!(state.snapshot().pending_readbacks, 1);
        }
    }
    #[test]
    fn zero_and_reused_ticket_generation_cannot_publish_success() {
        let now = Instant::now();
        let mut state = WorkState::default();
        let mut bad = readback();
        bad.readback.as_mut().unwrap().ticket_generation = 0;
        cycle(&mut state, bad, 1, now, 0);
        state.image_accepted(1, 2, 4, 4, 4, 4, at(now, 3));
        assert!(!state.snapshot().valid);
        let mut state = WorkState::default();
        cycle(&mut state, readback(), 1, now, 0);
        state.image_accepted(1, 2, 4, 4, 4, 4, at(now, 3));
        assert!(state.snapshot().valid);
        cycle(&mut state, readback(), 2, now, 4);
        state.image_accepted(2, 2, 4, 4, 4, 4, at(now, 7));
        assert!(!state.snapshot().valid);
    }
    #[test]
    fn overflow_wrong_ticket_and_upload_total_mismatch_stay_invalid() {
        let now = Instant::now();
        let mut counter = WorkCounter::default();
        assert!(counter.record(0, u64::MAX));
        assert!(!counter.record(0, 1));
        let mut state = WorkState::default();
        state.submitted(readback(), 1, now);
        state.completed(readback(), 2, at(now, 1));
        assert!(!state.snapshot().valid);
        let mut state = WorkState::default();
        cycle(
            &mut state,
            EncodedJobWork {
                scene_upload_bytes: 100,
                ..Default::default()
            },
            1,
            now,
            0,
        );
        state.preparation_progress(101, 101, at(now, 3));
        assert!(!state.snapshot().valid);
        assert!(
            state
                .snapshot()
                .upload_first_submit_to_ready_observed_seconds
                .is_none()
        );
    }
}
