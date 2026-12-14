//! Per-view mapped staging slots. Only the map callback can publish a reusable
//! slot. A dropped encoder drops its callback, never making its contents writable.
use super::*;
use std::sync::atomic::AtomicBool;

type Upload = Arc<Charged<wgpu::Buffer>>;

const MIN_UPLOAD_BUCKET: u64 = 4096;

pub(super) struct Slot {
    buffer: Upload,
    ready: Arc<AtomicBool>,
}

/// Round staging capacity up to a power-of-two bucket so small instance count
/// fluctuations reuse existing mapped buffers instead of reallocating every frame.
pub(super) fn bucket_upload_size(size: u64) -> u64 {
    size.max(MIN_UPLOAD_BUCKET)
        .checked_next_power_of_two()
        .unwrap_or(size)
}

impl StaticSceneView {
    pub(super) fn take_upload(&mut self, size: u64) -> Option<Upload> {
        let max_keep = bucket_upload_size(size).saturating_mul(2);
        self.uploads.retain(|s| {
            let cap = s.buffer.size();
            cap >= size
                && cap <= max_keep
                && (Arc::strong_count(&s.ready) > 1 || s.ready.load(Ordering::Acquire))
        });
        let i = self
            .uploads
            .iter()
            .enumerate()
            .filter(|(_, s)| s.ready.load(Ordering::Acquire))
            .min_by_key(|(_, s)| s.buffer.size())
            .map(|(idx, _)| idx)?;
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

#[cfg(test)]
mod tests {
    use super::bucket_upload_size;

    #[test]
    fn bucket_upload_size_rounds_up_to_power_of_two_with_floor() {
        assert_eq!(bucket_upload_size(0), 4096);
        assert_eq!(bucket_upload_size(128), 4096);
        assert_eq!(bucket_upload_size(4096), 4096);
        assert_eq!(bucket_upload_size(4097), 8192);
        assert_eq!(bucket_upload_size(12000), 16384);
    }
}
