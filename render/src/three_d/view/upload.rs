//! Per-view mapped staging slots. Only the map callback can publish a reusable
//! slot. A dropped encoder drops its callback, never making its contents writable.
use super::*;
use std::sync::atomic::AtomicBool;

type Upload = Arc<Charged<wgpu::Buffer>>;

pub(super) struct Slot {
    buffer: Upload,
    ready: Arc<AtomicBool>,
}

impl StaticSceneView {
    pub(super) fn take_upload(&mut self, size: u64) -> Option<Upload> {
        self.uploads.retain(|s| {
            s.buffer.size() == size
                && (Arc::strong_count(&s.ready) > 1 || s.ready.load(Ordering::Acquire))
        });
        let i = self
            .uploads
            .iter()
            .position(|s| s.ready.load(Ordering::Acquire))?;
        Some(self.uploads.swap_remove(i).buffer)
    }

    pub(super) fn recycle_upload(&mut self, encoder: &mut wgpu::CommandEncoder, buffer: Upload) {
        let ready = Arc::new(AtomicBool::new(false));
        let signal = ready.clone();
        encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Write, .., move |result| {
            signal.store(result.is_ok(), Ordering::Release);
        });
        self.uploads.push(Slot { buffer, ready });
    }
}
