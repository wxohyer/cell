//! 图集采样有效性与每个消费者独立的纹理上传进度。

use uuid::Uuid;

/// 自上次 GPU 同步以来图集变化像素的包围矩形。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextureDirtyRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl TextureDirtyRegion {
    pub const fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    pub fn include(self, x: u32, y: u32, width: u32, height: u32) -> Self {
        let min_x = self.x.min(x);
        let min_y = self.y.min(y);
        let max_x = (self.x + self.width).max(x + width);
        let max_y = (self.y + self.height).max(y + height);
        Self {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        }
    }
}

/// 图集版本快照。像素更新不一定使缓存网格失效。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextureVersion {
    pub identity: Uuid,
    /// 归一化采样坐标过期时改变。
    pub generation: u64,
    /// 已有像素位置失去意义时改变，例如重置或重新打包。
    pub content_epoch: u64,
    /// 每次像素更新时改变，包括扩容与重置。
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

/// 单图集的采样代次、内容代次和像素修订拥有者；消费者各自记录成功上传版本。
pub struct TextureState {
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

    // 消费脏矩形只是优化。落后的消费者仍会收到完整上传区域，
    // 即使另一个消费者已经取走该脏矩形。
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
