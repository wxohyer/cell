//! Fixed CPU observations from the existing encoder. No clocks or GPU wire data.
use super::tracer::TraceTile;

/// Identity of the one actual accumulation readback encoded in this batch.
/// `raw_bytes` is the full raw Pixel buffer copy, before CPU normalization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodedReadbackWork {
    pub ticket_generation: u64,
    pub epoch: u32,
    pub width: u32,
    pub height: u32,
    pub raw_bytes: u64,
    pub requires_verified_sweep: bool,
}

/// Work encoded in one returned batch. Different fields may be present together.
/// Encoding does not prove successful submission, mapping or image acceptance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EncodedJobWork {
    /// Actual sample dispatch; publication may share the same encoder.
    pub sampling_tile: Option<TraceTile>,
    /// Actual copies of the immutable base scene, excluding uniforms and patches.
    pub scene_upload_bytes: u64,
    /// Actual raw accumulation-to-presentation copies, excluding denoised uploads.
    pub publication_copy_bytes: u64,
    pub readback: Option<EncodedReadbackWork>,
    /// A refit, patch or denoise path was entered. Its actual work is not
    /// classified here; this flag does not prove a copy or dispatch took place.
    pub unclassified_work_path: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_is_empty_and_mixed_work_keeps_independent_facts() {
        let empty = EncodedJobWork::default();
        assert_eq!(empty.scene_upload_bytes, 0);
        assert_eq!(empty.publication_copy_bytes, 0);
        assert!(empty.sampling_tile.is_none());
        assert!(empty.readback.is_none());
        assert!(!empty.unclassified_work_path);
        let mixed = EncodedJobWork {
            sampling_tile: Some(TraceTile {
                start: 0,
                count: 128,
            }),
            scene_upload_bytes: 4096,
            publication_copy_bytes: 81920,
            ..empty
        };
        let copied = mixed;
        assert_eq!(copied, mixed);
        assert!(copied.sampling_tile.is_some());
        assert_eq!(copied.publication_copy_bytes, 81920);
        assert_eq!(std::mem::needs_drop::<EncodedJobWork>(), false);
        assert_eq!(std::mem::needs_drop::<EncodedReadbackWork>(), false);
    }
}
