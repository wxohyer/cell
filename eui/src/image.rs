use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use math::{Rect, Vec2};

/// 初始图集尺寸。为了兼顾常见 UI 贴图（图标、九宫格等），采用 RGBA8 纹理。
const INITIAL_ATLAS_SIZE: u32 = 512;

/// 为每一张图片分配的唯一 ID。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ImageId(u64);

/// 图片在图集中的注册结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageRegion {
    pub id: ImageId,
    pub size: Vec2,
    pub uv_min: Vec2,
    pub uv_max: Vec2,
}

/// 图片绘制时的九宫格切分信息（像素单位）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NineSlice {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl NineSlice {
    pub const ZERO: Self = Self {
        left: 0.0,
        right: 0.0,
        top: 0.0,
        bottom: 0.0,
    };

    pub fn from_uniform(border: f32) -> Self {
        Self {
            left: border,
            right: border,
            top: border,
            bottom: border,
        }
    }

    pub fn horizontal(&self) -> f32 {
        self.left + self.right
    }

    pub fn vertical(&self) -> f32 {
        self.top + self.bottom
    }

    pub fn is_empty(&self) -> bool {
        self.left <= 0.0 && self.right <= 0.0 && self.top <= 0.0 && self.bottom <= 0.0
    }
}

/// 图片类型（参考 Unity 的 Image.Type 与 UMG Brush）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageType {
    /// 直接拉伸整张图片。
    Simple,
    /// 使用九宫格方式拉伸，边角保持原尺寸，中间区域可拉伸。
    Sliced,
    /// 九宫格中心区域重复平铺。
    Tiled,
    /// 根据填充方式裁剪图片（常用于进度条）。
    Filled(FillMethod),
}

/// 图片的填充策略。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillMethod {
    Horizontal,
    Vertical,
}

/// 图片平铺方式（对应 UMG Brush Tiling）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageTiling {
    None,
    Horizontal,
    Vertical,
    Both,
}

impl ImageTiling {
    pub fn tile_h(&self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }

    pub fn tile_v(&self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }
}

/// 图片镜像方式（对应 UMG Brush Mirroring）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFlip {
    None,
    Horizontal,
    Vertical,
    Both,
}

impl ImageFlip {
    pub fn flip_u(&self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }

    pub fn flip_v(&self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }
}

/// 控制图片填充的范围与方向。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageFill {
    pub amount: f32,
    pub method: FillMethod,
    pub origin: FillOrigin,
    pub invert: bool,
}

impl ImageFill {
    pub fn clamped_amount(&self) -> f32 {
        self.amount.clamp(0.0, 1.0)
    }
}

/// 填充起点（参考 Unity）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillOrigin {
    Min,
    Max,
}

impl Default for ImageFill {
    fn default() -> Self {
        Self {
            amount: 1.0,
            method: FillMethod::Horizontal,
            origin: FillOrigin::Min,
            invert: false,
        }
    }
}

/// 图片笔刷描述，结合 UMG Brush 与 Unity Image 常用属性。
#[derive(Clone, Debug, PartialEq)]
pub struct ImageBrush {
    pub image: ImageId,
    pub tint: math::Color32,
    pub ty: ImageType,
    pub nine_slice: NineSlice,
    pub tiling: ImageTiling,
    pub mirror: ImageFlip,
    pub preserve_aspect: bool,
    pub fill: ImageFill,
    pub custom_uv: Option<Rect>,
    pub reference_size: Option<Vec2>,
}

impl ImageBrush {
    pub fn new(region: ImageRegion) -> Self {
        Self {
            image: region.id,
            tint: math::Color32::white(),
            ty: ImageType::Simple,
            nine_slice: NineSlice::ZERO,
            tiling: ImageTiling::None,
            mirror: ImageFlip::None,
            preserve_aspect: false,
            fill: ImageFill::default(),
            custom_uv: None,
            reference_size: Some(region.size),
        }
    }

    pub fn with_tint(mut self, tint: math::Color32) -> Self {
        self.tint = tint;
        self
    }

    pub fn with_type(mut self, ty: ImageType) -> Self {
        self.ty = ty;
        self
    }

    pub fn with_nine_slice(mut self, slice: NineSlice) -> Self {
        self.nine_slice = slice;
        self
    }

    pub fn with_tiling(mut self, tiling: ImageTiling) -> Self {
        self.tiling = tiling;
        self
    }

    pub fn with_mirror(mut self, flip: ImageFlip) -> Self {
        self.mirror = flip;
        self
    }

    pub fn with_preserve_aspect(mut self, preserve: bool) -> Self {
        self.preserve_aspect = preserve;
        self
    }

    pub fn with_fill(mut self, fill: ImageFill) -> Self {
        self.fill = fill;
        self
    }

    pub fn with_custom_uv(mut self, uv: impl Into<Option<Rect>>) -> Self {
        self.custom_uv = uv.into();
        self
    }

    pub fn with_reference_size(mut self, size: impl Into<Option<Vec2>>) -> Self {
        self.reference_size = size.into();
        self
    }
}

#[derive(Clone, Copy, Debug)]
struct ImageInfo {
    origin_x: u32,
    origin_y: u32,
    width: u32,
    height: u32,
}

/// 用于保留式 UI 的图片图集，支持动态插入图片与更新。
pub struct ImageAtlas {
    width: u32,
    height: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    pixels: Vec<u8>,
    images: HashMap<ImageId, ImageInfo>,
    dirty: bool,
    next_id: u64,
}

pub type SharedImageAtlas = Rc<RefCell<ImageAtlas>>;

impl ImageAtlas {
    pub fn new() -> Self {
        let width = INITIAL_ATLAS_SIZE;
        let height = INITIAL_ATLAS_SIZE;
        Self {
            width,
            height,
            cursor_x: 0,
            cursor_y: 0,
            row_height: 0,
            pixels: vec![0; (width * height * 4) as usize],
            images: HashMap::new(),
            dirty: true,
            next_id: 1,
        }
    }

    pub fn default_shared() -> SharedImageAtlas {
        Rc::new(RefCell::new(Self::new()))
    }

    pub fn texture_dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn texture_data(&self) -> &[u8] {
        &self.pixels
    }

    pub fn take_dirty(&mut self) -> bool {
        let dirty = self.dirty;
        self.dirty = false;
        dirty
    }

    pub fn region(&self, id: ImageId) -> Option<ImageRegion> {
        self.images.get(&id).map(|info| {
            let uv_min = Vec2::new(
                info.origin_x as f32 / self.width as f32,
                info.origin_y as f32 / self.height as f32,
            );
            let uv_max = Vec2::new(
                (info.origin_x + info.width) as f32 / self.width as f32,
                (info.origin_y + info.height) as f32 / self.height as f32,
            );
            ImageRegion {
                id,
                size: Vec2::new(info.width as f32, info.height as f32),
                uv_min,
                uv_max,
            }
        })
    }

    pub fn add_image(&mut self, width: u32, height: u32, pixels: &[u8]) -> ImageRegion {
        assert_eq!(pixels.len(), (width * height * 4) as usize);
        if width == 0 || height == 0 {
            panic!("image dimensions must be greater than zero");
        }

        if width >= self.width {
            self.grow_width(width + 1);
        }

        if self.cursor_x + width >= self.width {
            self.cursor_x = 0;
            self.cursor_y += self.row_height;
            self.row_height = 0;
        }

        while self.cursor_y + height >= self.height {
            self.grow_height();
        }

        for row in 0..height {
            let dst = ((self.cursor_y + row) * self.width + self.cursor_x) as usize * 4;
            let src = (row * width) as usize * 4;
            self.pixels[dst..dst + (width * 4) as usize]
                .copy_from_slice(&pixels[src..src + (width * 4) as usize]);
        }

        let id = ImageId(self.next_id);
        self.next_id += 1;

        self.images.insert(
            id,
            ImageInfo {
                origin_x: self.cursor_x,
                origin_y: self.cursor_y,
                width,
                height,
            },
        );

        self.cursor_x += width + 1;
        self.row_height = self.row_height.max(height + 1);
        self.dirty = true;

        self.region(id).expect("image region just inserted")
    }

    pub fn update_image(&mut self, id: ImageId, pixels: &[u8]) {
        if let Some(info) = self.images.get(&id) {
            assert_eq!(pixels.len(), (info.width * info.height * 4) as usize);
            for row in 0..info.height {
                let dst = ((info.origin_y + row) * self.width + info.origin_x) as usize * 4;
                let src = (row * info.width) as usize * 4;
                self.pixels[dst..dst + (info.width * 4) as usize]
                    .copy_from_slice(&pixels[src..src + (info.width * 4) as usize]);
            }
            self.dirty = true;
        }
    }

    fn grow_height(&mut self) {
        let new_height = self.height * 2;
        let mut new_pixels = vec![0; (self.width * new_height * 4) as usize];
        for row in 0..self.height {
            let src_start = (row * self.width) as usize * 4;
            let src_end = src_start + (self.width * 4) as usize;
            let dst_start = (row * self.width) as usize * 4;
            let dst_end = dst_start + (self.width * 4) as usize;
            new_pixels[dst_start..dst_end].copy_from_slice(&self.pixels[src_start..src_end]);
        }
        self.pixels = new_pixels;
        self.height = new_height;
        self.dirty = true;
    }

    fn grow_width(&mut self, min_width: u32) {
        let mut new_width = self.width;
        while new_width <= min_width {
            new_width *= 2;
        }
        let mut new_pixels = vec![0; (new_width * self.height * 4) as usize];
        for row in 0..self.height {
            let src_start = (row * self.width) as usize * 4;
            let src_end = src_start + (self.width * 4) as usize;
            let dst_start = (row * new_width) as usize * 4;
            let dst_end = dst_start + (self.width * 4) as usize;
            new_pixels[dst_start..dst_end].copy_from_slice(&self.pixels[src_start..src_end]);
        }
        self.pixels = new_pixels;
        self.width = new_width;
        self.dirty = true;
    }
}

impl Default for ImageAtlas {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use math::Color32;

    fn solid_image(width: u32, height: u32, color: Color32) -> Vec<u8> {
        let [r, g, b, a] = color.to_rgba();
        let mut data = vec![0; (width * height * 4) as usize];
        for chunk in data.chunks_exact_mut(4) {
            chunk.copy_from_slice(&[r, g, b, a]);
        }
        data
    }

    #[test]
    fn add_image_returns_region() {
        let mut atlas = ImageAtlas::new();
        let pixels = solid_image(32, 16, Color32::from_rgba_unmultiplied(255, 0, 0, 255));
        let region = atlas.add_image(32, 16, &pixels);
        assert_eq!(region.size, Vec2::new(32.0, 16.0));
        assert!(region.uv_max.x > region.uv_min.x);
        assert!(region.uv_max.y > region.uv_min.y);
        assert!(atlas.take_dirty());
    }

    #[test]
    fn grow_height_preserves_regions() {
        let mut atlas = ImageAtlas::new();
        let pixels = solid_image(64, 64, Color32::from_rgba_unmultiplied(0, 255, 0, 255));
        let region = atlas.add_image(64, 64, &pixels);
        let (_, original_height) = atlas.texture_dimensions();
        atlas.cursor_y = atlas.height - 80;
        while atlas.cursor_y + 80 >= atlas.height {
            atlas.grow_height();
        }
        let updated = atlas.region(region.id).unwrap();
        assert!(updated.uv_min.y < updated.uv_max.y);
        assert!(updated.size == region.size);
        assert!(atlas.take_dirty());
        let (_, new_height) = atlas.texture_dimensions();
        assert!(new_height > original_height);
    }

    #[test]
    fn update_image_overwrites_pixels() {
        let mut atlas = ImageAtlas::new();
        let pixels = solid_image(8, 8, Color32::from_rgba_unmultiplied(10, 20, 30, 40));
        let region = atlas.add_image(8, 8, &pixels);
        atlas.take_dirty();
        let new_pixels = solid_image(8, 8, Color32::from_rgba_unmultiplied(50, 60, 70, 80));
        atlas.update_image(region.id, &new_pixels);
        assert!(atlas.take_dirty());
    }
}
