//! UI 图片图集：管理纹理句柄、图片元数据和共享纹理资源。

use crate::texture_state::{TextureState, TextureVersion};
use std::cell::RefCell;
use std::rc::Rc;

use math::{Rect, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasLimits {
    pub max_dimension: u32,
    pub max_bytes: usize,
}
impl Default for AtlasLimits {
    fn default() -> Self {
        Self {
            max_dimension: 4096,
            max_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AtlasInsertError {
    #[error("invalid image dimensions or RGBA byte length")]
    Dimensions,
    #[error("image atlas capacity exceeded")]
    Capacity,
}

/// Source-pixel borders preserved by a nine-slice image brush.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NineSlice {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub fill_center: bool,
}

impl NineSlice {
    pub fn new(left: f32, right: f32, top: f32, bottom: f32) -> Self {
        Self {
            left,
            right,
            top,
            bottom,
            fill_center: true,
        }
    }
}

/// Bounding rectangle of atlas texels changed since the previous GPU sync.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextureDirtyRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl TextureDirtyRegion {
    pub(crate) const fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    pub(crate) fn include(self, x: u32, y: u32, width: u32, height: u32) -> Self {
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

/// UI 纹理句柄。在 [`UiTextureAtlas`] 中成功插入一张图片后获得。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageHandle(u32, uuid::Uuid);

impl ImageHandle {
    /// 创建一个无效句柄，主要用于占位。
    pub const fn null() -> Self {
        Self(u32::MAX, uuid::Uuid::nil())
    }

    /// 是否指向一个有效的图像条目。
    pub const fn is_valid(self) -> bool {
        self.0 != u32::MAX
    }
}

/// 图集中的单个图像信息，包含像素尺寸与 UV 区域。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageInfo {
    /// 图像原始像素尺寸。
    pub size: Vec2,
    /// 在图集中的 UV 最小坐标（左下角）。
    pub uv_min: Vec2,
    /// 在图集中的 UV 最大坐标（右上角）。
    pub uv_max: Vec2,
    /// 图集内的像素位置与尺寸，便于进一步计算九宫格等布局。
    pub pixel_rect: Rect,
    /// Encoded signed-distance range in source pixels, when this is an SDF asset.
    pub sdf_distance_range: Option<f32>,
}

impl Default for ImageInfo {
    fn default() -> Self {
        Self {
            size: Vec2::ZERO,
            uv_min: Vec2::ZERO,
            uv_max: Vec2::ZERO,
            pixel_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            sdf_distance_range: None,
        }
    }
}

#[derive(Clone, Debug)]
struct AtlasEntry {
    rect: (u32, u32, u32, u32),
    sdf_distance_range: Option<f32>,
}

/// UI 纹理图集，负责将多张 RGBA 图片打包到同一张贴图中，并提供 UV 查询能力。
pub struct UiTextureAtlas {
    limits: AtlasLimits,
    limits_revision: u64,
    lifetime: Rc<()>,
    width: u32,
    height: u32,
    data: Vec<u8>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    entries: Vec<AtlasEntry>,
    texture_state: TextureState,
}

impl Default for UiTextureAtlas {
    fn default() -> Self {
        Self::new(256, 256)
    }
}

impl UiTextureAtlas {
    /// 使用指定的初始尺寸创建图集。
    pub fn new(width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        Self {
            limits: AtlasLimits::default(),
            limits_revision: 0,
            lifetime: Rc::new(()),
            width,
            height,
            data: vec![0; (width * height * 4) as usize],
            cursor_x: 0,
            cursor_y: 0,
            row_height: 0,
            entries: Vec::new(),
            texture_state: TextureState::new(width, height),
        }
    }

    /// 创建一个共享引用，方便 UI 运行时在多处复用图集。
    pub fn default_shared() -> SharedImageAtlas {
        Rc::new(RefCell::new(Self::default()))
    }

    /// 当前贴图的尺寸。
    pub fn texture_dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// 获取内部的原始像素数据（RGBA8）。
    pub fn texture_data(&self) -> &[u8] {
        &self.data
    }

    /// 是否存在未上传到 GPU 的修改，同时会清除脏标记。
    pub fn take_dirty(&mut self) -> bool {
        self.texture_state.take_dirty().is_some()
    }

    pub fn take_dirty_region(&mut self) -> Option<TextureDirtyRegion> {
        self.texture_state.take_dirty()
    }

    /// Current sampling and pixel version, independent of other consumers.
    pub fn texture_version(&self) -> TextureVersion {
        self.texture_state.version()
    }

    /// Upload region for this consumer's last successful upload. Save the
    /// current version after uploading; a lagging consumer gets a full region.
    pub fn take_dirty_region_since(
        &mut self,
        uploaded: Option<TextureVersion>,
    ) -> Option<TextureDirtyRegion> {
        self.texture_state.take_since(uploaded)
    }

    /// 向图集中插入一张 RGBA8 图像并返回句柄。
    pub fn insert_rgba8(&mut self, width: u32, height: u32, pixels: &[u8]) -> ImageHandle {
        self.insert_rgba8_with_sdf_range(width, height, pixels, None)
    }

    pub fn insert_sdf_rgba8(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
        distance_range: f32,
    ) -> ImageHandle {
        assert!(
            distance_range.is_finite() && distance_range > 0.0,
            "SDF distance range must be finite and positive"
        );
        self.insert_rgba8_with_sdf_range(width, height, pixels, Some(distance_range))
    }

    fn insert_rgba8_with_sdf_range(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
        sdf_distance_range: Option<f32>,
    ) -> ImageHandle {
        self.try_insert_with_range(width, height, pixels, sdf_distance_range)
            .expect("invalid or oversized image atlas insertion")
    }

    pub fn limits(&self) -> AtlasLimits {
        self.limits
    }

    pub(crate) fn lifetime(&self) -> std::rc::Weak<()> {
        Rc::downgrade(&self.lifetime)
    }

    pub(crate) fn limits_revision(&self) -> u64 {
        self.limits_revision
    }

    pub fn set_limits(&mut self, limits: AtlasLimits) -> Result<(), AtlasInsertError> {
        if self.width > limits.max_dimension
            || self.height > limits.max_dimension
            || self.data.len() > limits.max_bytes
        {
            return Err(AtlasInsertError::Capacity);
        }
        if self.limits != limits {
            self.limits = limits;
            self.limits_revision += 1;
        }
        Ok(())
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn try_insert_rgba8(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<ImageHandle, AtlasInsertError> {
        self.try_insert_with_range(width, height, pixels, None)
    }

    /// An extruded one-texel gutter isolates icon samples from neighboring entries.
    pub fn try_insert_icon_rgba8(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<ImageHandle, AtlasInsertError> {
        self.validate_insertion(width, height, pixels.len())?;
        let w = width.checked_add(2).ok_or(AtlasInsertError::Dimensions)?;
        let h = height.checked_add(2).ok_or(AtlasInsertError::Dimensions)?;
        let len = (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or(AtlasInsertError::Dimensions)?;
        self.validate_insertion(w, h, len)?;
        let mut padded = vec![0; len];
        for y in 0..h {
            for x in 0..w {
                let sx = x.saturating_sub(1).min(width - 1);
                let sy = y.saturating_sub(1).min(height - 1);
                let from = ((sy * width + sx) * 4) as usize;
                let to = ((y * w + x) * 4) as usize;
                padded[to..to + 4].copy_from_slice(&pixels[from..from + 4]);
            }
        }
        let handle = self.try_insert_rgba8(w, h, &padded)?;
        let rect = &mut self.entries[handle.0 as usize].rect;
        *rect = (rect.0 + 1, rect.1 + 1, width, height);
        Ok(handle)
    }

    fn validate_insertion(
        &self,
        width: u32,
        height: u32,
        len: usize,
    ) -> Result<(), AtlasInsertError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or(AtlasInsertError::Dimensions)?;
        if width == 0 || height == 0 || expected != len {
            return Err(AtlasInsertError::Dimensions);
        }
        let mut w = self.width;
        if width > w {
            w = width.max(w.checked_mul(2).ok_or(AtlasInsertError::Capacity)?);
        }
        let x_end = self
            .cursor_x
            .checked_add(width)
            .ok_or(AtlasInsertError::Capacity)?;
        let y = if x_end > w {
            self.cursor_y
                .checked_add(self.row_height)
                .ok_or(AtlasInsertError::Capacity)?
        } else {
            self.cursor_y
        };
        let bottom = y.checked_add(height).ok_or(AtlasInsertError::Capacity)?;
        let mut h = self.height;
        while bottom > h {
            h = h.checked_mul(2).ok_or(AtlasInsertError::Capacity)?;
        }
        let bytes = (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or(AtlasInsertError::Capacity)?;
        if w > self.limits.max_dimension
            || h > self.limits.max_dimension
            || bytes > self.limits.max_bytes
            || self.entries.len() >= u32::MAX as usize
        {
            return Err(AtlasInsertError::Capacity);
        }
        Ok(())
    }

    fn try_insert_with_range(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
        sdf_distance_range: Option<f32>,
    ) -> Result<ImageHandle, AtlasInsertError> {
        self.validate_insertion(width, height, pixels.len())?;

        let (x, y) = self.allocate_region(width, height);
        self.blit_pixels(x, y, width, height, pixels);

        let handle = ImageHandle(self.entries.len() as u32, self.texture_version().identity);
        self.entries.push(AtlasEntry {
            rect: (x, y, width, height),
            sdf_distance_range,
        });
        self.texture_state.write(TextureDirtyRegion {
            x,
            y,
            width,
            height,
        });
        Ok(handle)
    }

    /// 查询句柄对应的图像信息。
    pub fn image_info(&self, handle: ImageHandle) -> Option<ImageInfo> {
        if handle.1 != self.texture_version().identity {
            return None;
        }
        let entry = self.entries.get(handle.0 as usize)?;
        let rect = entry.rect;
        let uv_min = Vec2::new(
            rect.0 as f32 / self.width as f32,
            rect.1 as f32 / self.height as f32,
        );
        let uv_max = Vec2::new(
            (rect.0 + rect.2) as f32 / self.width as f32,
            (rect.1 + rect.3) as f32 / self.height as f32,
        );
        Some(ImageInfo {
            size: Vec2::new(rect.2 as f32, rect.3 as f32),
            uv_min,
            uv_max,
            pixel_rect: Rect::from_min_max(
                Vec2::new(rect.0 as f32, rect.1 as f32),
                Vec2::new((rect.0 + rect.2) as f32, (rect.1 + rect.3) as f32),
            ),
            sdf_distance_range: entry.sdf_distance_range,
        })
    }

    fn allocate_region(&mut self, width: u32, height: u32) -> (u32, u32) {
        if width > self.width {
            self.grow_to_fit(width.max(self.width * 2), self.height);
        }

        if self.cursor_x + width > self.width {
            self.cursor_x = 0;
            self.cursor_y += self.row_height;
            self.row_height = 0;
        }

        if self.cursor_y + height > self.height {
            let mut new_height = self.height;
            while self.cursor_y + height > new_height {
                new_height *= 2;
            }
            self.grow_to_fit(self.width, new_height);
        }

        let x = self.cursor_x;
        let y = self.cursor_y;
        self.cursor_x += width;
        self.row_height = self.row_height.max(height);
        (x, y)
    }

    fn blit_pixels(&mut self, x: u32, y: u32, width: u32, height: u32, pixels: &[u8]) {
        let stride = (self.width * 4) as usize;
        let row_bytes = (width * 4) as usize;
        for row in 0..height as usize {
            let dst_index = ((y as usize + row) * stride) + (x as usize * 4);
            let src_index = row * row_bytes;
            self.data[dst_index..dst_index + row_bytes]
                .copy_from_slice(&pixels[src_index..src_index + row_bytes]);
        }
    }

    fn grow_to_fit(&mut self, new_width: u32, new_height: u32) {
        let width = new_width.max(1);
        let height = new_height.max(1);
        if width == self.width && height == self.height {
            return;
        }

        let mut resized = vec![0u8; (width * height * 4) as usize];
        let old_stride = (self.width * 4) as usize;
        let new_stride = (width * 4) as usize;
        for row in 0..self.height as usize {
            let dst_offset = row * new_stride;
            let src_offset = row * old_stride;
            let copy_len = old_stride.min(new_stride);
            resized[dst_offset..dst_offset + copy_len]
                .copy_from_slice(&self.data[src_offset..src_offset + copy_len]);
        }

        self.width = width;
        self.height = height;
        self.data = resized;
        self.texture_state
            .invalidate_coordinates(width, height, false);
    }
}

/// 图集的共享智能指针类型。
pub type SharedImageAtlas = Rc<RefCell<UiTextureAtlas>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_insert_and_query() {
        let mut atlas = UiTextureAtlas::new(8, 8);
        let pixels = vec![255u8; 4 * 2 * 2];
        let handle = atlas.insert_rgba8(2, 2, &pixels);
        assert!(handle.is_valid());

        let info = atlas.image_info(handle).expect("image info");
        assert_eq!(info.size, Vec2::new(2.0, 2.0));
        assert_eq!(atlas.texture_dimensions(), (8, 8));
        assert!(atlas.take_dirty());
        assert!(!atlas.take_dirty());

        assert!(info.uv_min.x >= 0.0 && info.uv_max.x <= 1.0);
    }

    #[test]
    fn atlas_grows_when_needed() {
        let mut atlas = UiTextureAtlas::new(4, 4);
        let pixels = vec![128u8; 4 * 4 * 4];
        let handle = atlas.insert_rgba8(4, 4, &pixels);
        let info = atlas.image_info(handle).unwrap();
        assert_eq!(info.size, Vec2::splat(4.0));

        let large = vec![64u8; 4 * 6 * 6];
        let other = atlas.insert_rgba8(6, 6, &large);
        let info_other = atlas.image_info(other).unwrap();
        assert_eq!(info_other.size, Vec2::splat(6.0));

        let (width, height) = atlas.texture_dimensions();
        assert!(width >= 8 && height >= 8);
    }

    #[test]
    fn inserts_merge_into_one_bounded_dirty_region() {
        let mut atlas = UiTextureAtlas::new(16, 16);
        assert_eq!(
            atlas.take_dirty_region(),
            Some(TextureDirtyRegion::full(16, 16))
        );
        atlas.insert_rgba8(2, 3, &[255; 2 * 3 * 4]);
        atlas.insert_rgba8(4, 2, &[128; 4 * 2 * 4]);

        assert_eq!(
            atlas.take_dirty_region(),
            Some(TextureDirtyRegion {
                x: 0,
                y: 0,
                width: 6,
                height: 3,
            })
        );
        assert_eq!(atlas.take_dirty_region(), None);
    }

    #[test]
    fn sdf_entries_preserve_their_distance_range_metadata() {
        let mut atlas = UiTextureAtlas::new(16, 16);
        let handle = atlas.insert_sdf_rgba8(4, 4, &[128; 4 * 4 * 4], 12.0);

        assert_eq!(
            atlas.image_info(handle).unwrap().sdf_distance_range,
            Some(12.0)
        );
    }
}
