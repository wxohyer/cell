//! Frame-owned sources and transient external image references for ordered UI composition.
use crate::svg::VectorGeometry;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

pub const VECTOR_IMAGE_MODE: f32 = 9.0;
pub const RASTER_IMAGE_MODE: f32 = 10.0;
pub const EXTERNAL_IMAGE_MODE: f32 = 11.0;

/// Process-local image identity. Hosts bind the current image at submission time.
///
/// This value owns no pixels or GPU resource and is deliberately not serializable. Retained
/// meshes may keep it while the host replaces or unregisters the corresponding image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExternalImageId(u64);

impl ExternalImageId {
    /// Allocates a distinct identity, including across threads. Exhaustion never wraps or reuses IDs.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self::allocate(&NEXT).expect("external image identity space exhausted")
    }

    pub fn raw(self) -> u64 {
        self.0
    }

    fn allocate(next: &AtomicU64) -> Option<Self> {
        next.try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            value.checked_add(1)
        })
        .ok()
        .map(Self)
    }
}

impl Default for ExternalImageId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug)]
pub enum PaintImage {
    Vector(Arc<VectorGeometry>),
    Raster {
        pixels: Arc<[u8]>,
        width: u32,
        height: u32,
    },
    /// A late-bound host image. CPU paint keeps this reference even before it is registered.
    External(ExternalImageId),
}
pub fn prepared_image_mode(mode: f32) -> bool {
    mode == VECTOR_IMAGE_MODE || mode == RASTER_IMAGE_MODE || mode == EXTERNAL_IMAGE_MODE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_image_identity_exhaustion_never_wraps_or_reuses_an_id() {
        let next = AtomicU64::new(u64::MAX - 1);
        assert_eq!(
            ExternalImageId::allocate(&next),
            Some(ExternalImageId(u64::MAX - 1))
        );
        assert_eq!(ExternalImageId::allocate(&next), None);
        assert_eq!(ExternalImageId::allocate(&next), None);
        assert_eq!(next.load(Ordering::Relaxed), u64::MAX);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn external_image_identities_are_unique_across_threads_and_default_construction() {
        let batches: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| (0..128).map(|_| ExternalImageId::new()).collect::<Vec<_>>())
            })
            .collect();
        let mut unique = std::collections::BTreeSet::new();
        for batch in batches {
            for id in batch.join().unwrap() {
                assert!(unique.insert(id));
            }
        }
        assert!(unique.insert(ExternalImageId::default()));
        assert_eq!(std::mem::size_of::<ExternalImageId>(), 8);
    }
}
