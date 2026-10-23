//! Existing HostFrameStats, without an author revision or display/scanout claim.
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
};

const CAPACITY: usize = 128;
const BUCKET_UPPER_MS: [f64; 7] = [1., 4., 8., 16., 33., 66., 100.];

#[derive(Clone, Serialize)]
pub(super) struct HostFrameObservation {
    pub sequence: u64,
    pub frame_interval_ms: Option<f64>,
    pub cpu_frame_ms: Option<f64>,
    pub draw_calls: u64,
    pub vertices: u64,
    pub indices: u64,
    pub mesh_upload_bytes: u64,
    pub atlas_upload_bytes: u64,
}

#[derive(Clone, Default, Serialize)]
pub(super) struct HostFrameTotals {
    pub count: u64,
    pub invalid_timing_samples: u64,
    pub max_frame_interval_ms: Option<f64>,
    pub max_cpu_frame_ms: Option<f64>,
    pub frame_interval_buckets: [u64; 8],
    pub cpu_frame_buckets: [u64; 8],
}

#[derive(Serialize)]
pub(super) struct HostFrameSnapshot {
    pub records: Vec<HostFrameObservation>,
    pub totals: HostFrameTotals,
    pub capacity: usize,
    pub dropped: u64,
    pub detail_complete: bool,
    /// Inclusive upper bounds; the last bucket is above 100 ms.
    pub bucket_upper_ms: [Option<f64>; 8],
    pub author_revision_attribution: &'static str,
    pub gpu_execution_time_observed: bool,
    pub display_scanout_observed: bool,
}

#[derive(Default)]
struct Frames {
    records: VecDeque<HostFrameObservation>,
    totals: HostFrameTotals,
}
pub(super) struct HostFrameCapture {
    frames: Mutex<Frames>,
}
static FRAMES: OnceLock<Mutex<std::sync::Arc<HostFrameCapture>>> = OnceLock::new();

pub(super) fn reset() -> std::sync::Arc<HostFrameCapture> {
    let capture = std::sync::Arc::new(HostFrameCapture {
        frames: Mutex::new(Frames::default()),
    });
    let current = FRAMES.get_or_init(|| Mutex::new(capture.clone()));
    if let Ok(mut slot) = current.lock() {
        *slot = capture.clone();
    }
    capture
}

fn add_timing(ms: Option<f64>, max: &mut Option<f64>, buckets: &mut [u64; 8]) {
    if let Some(ms) = ms {
        *max = Some(max.map_or(ms, |previous| previous.max(ms)));
        let bucket = BUCKET_UPPER_MS
            .iter()
            .position(|upper| ms <= *upper)
            .unwrap_or(7);
        buckets[bucket] = buckets[bucket].saturating_add(1);
    }
}

#[cfg(test)]
pub(super) fn observe(stats: eui_winit::HostFrameStats) {
    if !super::ENABLED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(current) = FRAMES.get() else {
        return;
    };
    let Ok(slot) = current.lock() else {
        return;
    };
    let capture = slot.clone();
    drop(slot);
    capture.observe(stats);
}

impl HostFrameCapture {
    pub(super) fn observe(&self, stats: eui_winit::HostFrameStats) {
        let Ok(mut frames) = self.frames.lock() else {
            return;
        };
        let interval = (stats.frame_interval_ms.is_finite() && stats.frame_interval_ms >= 0.)
            .then_some(stats.frame_interval_ms);
        let cpu = (stats.cpu_frame_ms.is_finite() && stats.cpu_frame_ms >= 0.)
            .then_some(stats.cpu_frame_ms);
        let totals = &mut frames.totals;
        totals.count = totals.count.saturating_add(1);
        if interval.is_none() || cpu.is_none() {
            totals.invalid_timing_samples = totals.invalid_timing_samples.saturating_add(1);
        }
        add_timing(
            interval,
            &mut totals.max_frame_interval_ms,
            &mut totals.frame_interval_buckets,
        );
        add_timing(
            cpu,
            &mut totals.max_cpu_frame_ms,
            &mut totals.cpu_frame_buckets,
        );
        let sequence = totals.count;
        if frames.records.len() == CAPACITY {
            frames.records.pop_front();
        }
        frames.records.push_back(HostFrameObservation {
            sequence,
            frame_interval_ms: interval,
            cpu_frame_ms: cpu,
            draw_calls: stats.ui.draw_calls,
            vertices: stats.ui.vertices,
            indices: stats.ui.indices,
            mesh_upload_bytes: stats.ui.mesh_upload_bytes,
            atlas_upload_bytes: stats.ui.atlas_upload_bytes,
        });
    }

    pub(super) fn snapshot(&self) -> HostFrameSnapshot {
        let frames = self
            .frames
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let dropped = frames
            .totals
            .count
            .saturating_sub(frames.records.len() as u64);
        HostFrameSnapshot {
            records: frames.records.iter().cloned().collect(),
            totals: frames.totals.clone(),
            capacity: CAPACITY,
            dropped,
            detail_complete: dropped == 0,
            bucket_upper_ms: [
                Some(1.),
                Some(4.),
                Some(8.),
                Some(16.),
                Some(33.),
                Some(66.),
                Some(100.),
                None,
            ],
            author_revision_attribution: "unavailable",
            gpu_execution_time_observed: false,
            display_scanout_observed: false,
        }
    }
}

#[cfg(test)]
pub(super) fn snapshot() -> HostFrameSnapshot {
    let current = FRAMES.get_or_init(|| {
        Mutex::new(std::sync::Arc::new(HostFrameCapture {
            frames: Mutex::new(Frames::default()),
        }))
    });
    current
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .snapshot()
}
