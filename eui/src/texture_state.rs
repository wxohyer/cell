//! Atlas sampling validity and per-consumer texture upload progress.

use crate::image::TextureDirtyRegion;
use uuid::Uuid;

/// An atlas snapshot. Pixel updates do not necessarily invalidate cached meshes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextureVersion {
    pub identity: Uuid,
    /// Changes when normalized sampling coordinates become obsolete.
    pub generation: u64,
    /// Changes when existing pixel locations lose their meaning (reset/repack).
    pub content_epoch: u64,
    /// Changes on every pixel update, including growth and reset.
    pub revision: u64,
    pub dimensions: (u32, u32),
}

impl TextureVersion {
    pub fn mapping(self) -> cell_graphics::TextureMapping {
        cell_graphics::TextureMapping {
            identity: self.identity.as_u128(),
            content_epoch: self.content_epoch,
            dimensions: self.dimensions,
        }
    }
}

pub(crate) struct TextureState {
    version: TextureVersion,
    dirty: Option<TextureDirtyRegion>,
    dirty_since: u64,
}

impl TextureState {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            version: TextureVersion {
                identity: Uuid::new_v4(),
                generation: 0,
                content_epoch: 0,
                revision: 1,
                dimensions: (width, height),
            },
            dirty: Some(TextureDirtyRegion::full(width, height)),
            dirty_since: 0,
        }
    }

    pub fn version(&self) -> TextureVersion {
        self.version
    }

    pub fn write(&mut self, region: TextureDirtyRegion) {
        if self.dirty.is_none() {
            self.dirty_since = self.version.revision;
        }
        self.version.revision += 1;
        self.dirty = Some(self.dirty.map_or(region, |dirty| {
            dirty.include(region.x, region.y, region.width, region.height)
        }));
    }

    pub fn invalidate_coordinates(&mut self, width: u32, height: u32, reset: bool) {
        self.version.generation += 1;
        self.version.content_epoch += u64::from(reset);
        self.version.dimensions = (width, height);
        self.write(TextureDirtyRegion::full(width, height));
    }

    pub fn take_dirty(&mut self) -> Option<TextureDirtyRegion> {
        self.dirty.take()
    }

    // A consumed dirty rectangle is only an optimization. A lagging consumer
    // still receives a full upload, even if another consumer already took it.
    pub fn take_since(&mut self, uploaded: Option<TextureVersion>) -> Option<TextureDirtyRegion> {
        if uploaded == Some(self.version) {
            return None;
        }
        let can_use_dirty = uploaded.is_some_and(|previous| {
            previous.identity == self.version.identity
                && previous.dimensions == self.version.dimensions
                && previous.revision >= self.dirty_since
                && previous.revision <= self.version.revision
        });
        let dirty = self.dirty.take();
        Some(if can_use_dirty {
            dirty.unwrap_or_else(|| self.full())
        } else {
            self.full()
        })
    }

    fn full(&self) -> TextureDirtyRegion {
        TextureDirtyRegion::full(self.version.dimensions.0, self.version.dimensions.1)
    }
}
