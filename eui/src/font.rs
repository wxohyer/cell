//! 字体图集与文本测量。
//!
//! 字体模块把字形栅格化到共享灰度图集，并缓存字形在图集中的位置，
//! 让多个控件可以复用同一套纹理资源。

use crate::texture_state::{TextureState, TextureVersion};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use fontdue::Font;
use fontdue::layout::{CoordinateSystem, GlyphPosition, Layout, LayoutSettings, TextStyle};

use math::{Rect, Vec2};
use thiserror::Error;

use crate::image::TextureDirtyRegion;

mod manager;
mod system;
mod text_geometry;
pub use text_geometry::{TextBoundary, TextGeometry, TextLine};

pub use manager::{
    FontDatabase, FontFamily, FontFamilyList, FontManager, FontRegistrationReport, FontRequest,
    FontResolution, FontResolutionStatus, FontRole, FontSourceKind, FontStyle, FontWeight,
};

/// 默认的字体图集尺寸（单通道 8bit 灰度图）
const INITIAL_ATLAS_SIZE: u32 = 512;
const TEXT_LAYOUT_CACHE_CAPACITY: usize = 4096;
const TEXT_LAYOUT_CACHE_BYTES: usize = 32 * 1024 * 1024;
const TEXT_LAYOUT_CACHE_GLYPHS: usize = 256 * 1024;
struct CachedTextLayout {
    layout: TextLayout,
    bytes: usize,
    glyphs: usize,
}

/// 单个字形的布局结果，包含其在画布坐标系的矩形与采样 UV
#[derive(Clone, Debug)]
pub struct TextGlyph {
    pub rect: Rect,
    pub uv_min: Vec2,
    pub uv_max: Vec2,
    key: GlyphKey,
    logical_px: f32,
}

/// 一整段文本的布局结果，用于一次性提交到 MeshBuilder
#[derive(Clone, Debug)]
pub struct TextLayout {
    /// Origin-independent line and grapheme geometry shared by editing consumers.
    pub geometry: std::sync::Arc<TextGeometry>,
    pub origin: Vec2,
    pub bounds: Rect,
    pub glyphs: Vec<TextGlyph>,
    version: TextureVersion,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextLayoutOptions {
    pub max_width: Option<f32>,
    /// Unitless multiplier applied to the font size.
    pub line_height: f32,
}

impl Default for TextLayoutOptions {
    fn default() -> Self {
        Self {
            max_width: None,
            line_height: 1.15,
        }
    }
}

/// 通过字形索引 + 像素大小作为缓存 key
#[derive(Hash, Eq, PartialEq, Clone, Copy, Debug)]
struct GlyphKey {
    font_id: u16,
    glyph_index: usize,
    px_key: u16,
}

/// 图集中缓存的字形信息，记录 UV、尺寸以及基线偏移量
#[derive(Clone, Debug)]
struct GlyphInfo {
    uv_min: Vec2,
    uv_max: Vec2,
    size: Vec2,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct TextLayoutKey {
    text: String,
    font_size_bits: u32,
    max_width_bits: Option<u32>,
    line_height_bits: u32,
    chain: Box<[FontId]>,
}

/// UI 框架全局共享的字体图集类型
pub type SharedFontAtlas = Rc<RefCell<FontAtlas>>;

/// Recoverable error returned when application-provided font bytes are invalid.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum FontLoadError {
    #[error("invalid TrueType/OpenType font: {0}")]
    Invalid(&'static str),
    #[error("font atlas cannot address more than 65536 registered fonts")]
    TooManyFonts,
    #[error("font-family list is empty or invalid")]
    InvalidFamilyList,
}

/// 字体图集：负责字形栅格化、贴图管理以及文本布局
pub struct FontAtlas {
    manager: FontManager,
    atlas: Vec<u8>,
    width: u32,
    height: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    glyphs: HashMap<GlyphKey, GlyphInfo>,
    text_layouts: lru::LruCache<TextLayoutKey, CachedTextLayout>,
    text_layout_bytes: usize,
    text_layout_glyphs: usize,
    #[cfg(test)]
    legacy_clear_on_full: bool,
    text_layout_hits: u64,
    text_layout_misses: u64,
    /// 逻辑像素到设备像素的倍率。字形按设备像素栅格化，但布局仍使用逻辑像素。
    scale_factor: f32,
    texture_state: TextureState,
}

impl FontAtlas {
    /// 通过字节数组构建字体，初始化一个默认大小的贴图
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FontLoadError> {
        let mut manager = FontManager::platform_default();
        let id = manager.register_font("Application Default", bytes)?;
        manager.set_default_family(
            FontRole::Ui,
            FontFamilyList::new([FontFamily::named("Application Default")]),
        );
        let atlas = Self::with_manager(manager);
        debug_assert_eq!(id.0 as usize, atlas.manager.database().len() - 1);
        Ok(atlas)
    }

    /// 生成一个共享引用，便于 UI 中多处同时使用
    pub fn default_shared() -> SharedFontAtlas {
        Rc::new(RefCell::new(Self::default()))
    }

    /// 在图集中追加一套字体，返回对应的 FontId。
    pub fn add_font_from_bytes(&mut self, bytes: &[u8]) -> Result<FontId, FontLoadError> {
        let family = format!("Application Font {}", self.manager.database().len());
        self.manager.register_font(family, bytes)
    }

    /// Builds an atlas around an application-configured font manager.
    pub fn with_manager(manager: FontManager) -> Self {
        let width = INITIAL_ATLAS_SIZE;
        let height = INITIAL_ATLAS_SIZE;
        Self {
            manager,
            atlas: vec![0; (width * height) as usize],
            width,
            height,
            cursor_x: 0,
            cursor_y: 0,
            row_height: 0,
            glyphs: HashMap::new(),
            text_layouts: lru::LruCache::new(
                std::num::NonZeroUsize::new(TEXT_LAYOUT_CACHE_CAPACITY).unwrap(),
            ),
            text_layout_bytes: 0,
            text_layout_glyphs: 0,
            #[cfg(test)]
            legacy_clear_on_full: false,
            text_layout_hits: 0,
            text_layout_misses: 0,
            scale_factor: 1.0,
            texture_state: TextureState::new(width, height),
        }
    }

    pub fn font_manager(&self) -> &FontManager {
        &self.manager
    }

    pub fn font_manager_mut(&mut self) -> &mut FontManager {
        self.clear_glyph_cache();
        &mut self.manager
    }

    /// 布局一段文本，同时生成对应的字形四边形及整体包围盒
    pub fn layout_text(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
    ) -> TextLayout {
        self.layout_text_with_request(text, font_size, origin, max_width, &FontRequest::default())
    }

    pub fn layout_text_with_role(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        role: FontRole,
    ) -> TextLayout {
        self.layout_text_with_request(text, font_size, origin, max_width, &FontRequest::role(role))
    }

    pub fn layout_text_with_families(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        families: FontFamilyList,
    ) -> TextLayout {
        self.layout_text_with_request(
            text,
            font_size,
            origin,
            max_width,
            &FontRequest::families(families),
        )
    }

    /// 使用指定字体布局文本。
    pub fn layout_text_with_font(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        font_id: FontId,
    ) -> TextLayout {
        let chain = self.manager.chain_with_primary(font_id);
        self.layout_text_with_chain(
            text,
            font_size,
            origin,
            TextLayoutOptions {
                max_width,
                ..TextLayoutOptions::default()
            },
            &chain,
        )
    }

    pub fn measure_text_with_role(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
        role: FontRole,
    ) -> Vec2 {
        let chain = self.manager.resolve_chain(&FontRequest::role(role));
        self.layout_text_with_chain(
            text,
            font_size,
            Vec2::ZERO,
            TextLayoutOptions {
                max_width,
                ..TextLayoutOptions::default()
            },
            &chain,
        )
        .bounds
        .size()
    }

    pub fn measure_text_with_families(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
        families: FontFamilyList,
    ) -> Vec2 {
        let chain = self.manager.resolve_chain(&FontRequest::families(families));
        self.layout_text_with_chain(
            text,
            font_size,
            Vec2::ZERO,
            TextLayoutOptions {
                max_width,
                ..TextLayoutOptions::default()
            },
            &chain,
        )
        .bounds
        .size()
    }

    /// Returns cumulative retained text-layout cache statistics.
    pub fn text_layout_cache_stats(&self) -> (u64, u64, usize) {
        (
            self.text_layout_hits,
            self.text_layout_misses,
            self.text_layouts.len(),
        )
    }

    /// Estimated retained layout bytes and glyph count, excluding atlas pixels,
    /// font data, allocator bookkeeping and layouts held by external consumers.
    pub fn text_layout_cache_memory(&self) -> (usize, usize) {
        (self.text_layout_bytes, self.text_layout_glyphs)
    }

    fn layout_text_with_request(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        request: &FontRequest,
    ) -> TextLayout {
        self.layout_text_with_request_and_options(
            text,
            font_size,
            origin,
            TextLayoutOptions {
                max_width,
                ..TextLayoutOptions::default()
            },
            request,
        )
    }

    pub fn layout_text_with_request_and_options(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> TextLayout {
        let chain = self.manager.resolve_chain(request);
        self.layout_text_with_chain(text, font_size, origin, options, &chain)
    }

    fn layout_text_with_chain(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        options: TextLayoutOptions,
        chain: &[FontId],
    ) -> TextLayout {
        if text.is_empty() || self.manager.database().is_empty() || chain.is_empty() {
            return TextLayout {
                geometry: Default::default(),
                origin,
                bounds: Rect::from_min_max(origin, origin),
                glyphs: Vec::new(),
                version: self.texture_version(),
            };
        }

        let font_size = finite_non_negative(font_size);
        let max_width = options.max_width.map(finite_non_negative);
        let line_height = if options.line_height.is_finite() {
            options.line_height.max(0.1)
        } else {
            TextLayoutOptions::default().line_height
        };
        let key = TextLayoutKey {
            text: text.to_owned(),
            font_size_bits: font_size.to_bits(),
            max_width_bits: max_width.map(f32::to_bits),
            line_height_bits: line_height.to_bits(),
            chain: chain.into(),
        };
        if let Some(layout) = self.text_layouts.get(&key) {
            self.text_layout_hits = self.text_layout_hits.saturating_add(1);
            return translate_text_layout(&layout.layout, origin);
        }
        self.text_layout_misses = self.text_layout_misses.saturating_add(1);

        let scale_factor = self.scale_factor;
        let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
        layout.reset(&LayoutSettings {
            max_width: max_width.map(|width| width * scale_factor),
            max_height: None,
            line_height,
            ..Default::default()
        });

        let fonts_refs: Vec<&Font> = self.manager.fonts().collect();
        append_fallback_runs(
            &mut layout,
            &fonts_refs,
            text,
            font_size * scale_factor,
            chain,
        );

        let geometry = std::sync::Arc::new(TextGeometry::build(
            text,
            &layout,
            &fonts_refs,
            scale_factor,
            line_height,
            font_size,
        ));

        // Populate the atlas first. Atlas growth changes every cached vertical
        // UV, so geometry must read GlyphInfo only after all insertions finish.
        for glyph in layout.glyphs() {
            if glyph.width == 0 || glyph.height == 0 {
                continue;
            }
            self.get_or_insert(glyph.font_index as u16, glyph);
        }

        let mut glyph_quads = Vec::new();
        let mut logical_width: f32 = 0.0;
        for glyph in layout.glyphs() {
            if glyph.width == 0 || glyph.height == 0 {
                continue;
            }

            let key = GlyphKey {
                font_id: glyph.font_index as u16,
                glyph_index: glyph.key.glyph_index as usize,
                px_key: (glyph.key.px * 64.0).round() as u16,
            };
            let info = &self.glyphs[&key];
            // fontdue's GlyphPosition already points at the raster bitmap's
            // top-left corner. Applying xmin/ymin again shifts bearings twice.
            let x = glyph.x / scale_factor;
            let y = glyph.y / scale_factor;
            let size = info.size / scale_factor;
            let rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + size.x, y + size.y));

            logical_width = logical_width.max((glyph.x + glyph.width as f32) / scale_factor);

            glyph_quads.push(TextGlyph {
                rect,
                uv_min: info.uv_min,
                uv_max: info.uv_max,
                key,
                logical_px: glyph.key.px / scale_factor,
            });
        }

        if text.is_empty() {
            return TextLayout {
                geometry: Default::default(),
                origin,
                bounds: Rect::from_min_max(origin, origin),
                glyphs: glyph_quads,
                version: self.texture_version(),
            };
        }

        if let (Some(width), Some(lines)) = (max_width, layout.lines()) {
            for line in lines {
                logical_width = logical_width.max((width - line.padding / scale_factor).max(0.0));
            }
        }
        // Logical advances include whitespace and side bearings, even without
        // wrapping. Editing scroll extents must contain the final caret.
        for line in &geometry.lines {
            if let Some(end) = line.boundaries.last() {
                logical_width = logical_width.max(end.x);
            }
        }
        let logical_height = (layout.height() / scale_factor).max(font_size * line_height);
        let cached = TextLayout {
            geometry,
            origin: Vec2::ZERO,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(logical_width, logical_height)),
            glyphs: glyph_quads,
            version: self.texture_version(),
        };
        let glyphs = cached.glyphs.len();
        let bytes = key.text.capacity()
            + key.chain.len() * std::mem::size_of::<FontId>()
            + cached.glyphs.capacity() * std::mem::size_of::<TextGlyph>()
            + cached.geometry.heap_bytes()
            + std::mem::size_of::<CachedTextLayout>()
            + std::mem::size_of::<TextLayoutKey>()
            + 64;
        // An oversized one-off layout must not evict the entire useful working set.
        if bytes <= TEXT_LAYOUT_CACHE_BYTES && glyphs <= TEXT_LAYOUT_CACHE_GLYPHS {
            #[cfg(test)]
            if self.legacy_clear_on_full && self.text_layouts.len() >= TEXT_LAYOUT_CACHE_CAPACITY {
                self.text_layouts.clear();
                self.text_layout_bytes = 0;
                self.text_layout_glyphs = 0;
            }
            while self.text_layouts.len() >= TEXT_LAYOUT_CACHE_CAPACITY
                || self.text_layout_bytes + bytes > TEXT_LAYOUT_CACHE_BYTES
                || self.text_layout_glyphs + glyphs > TEXT_LAYOUT_CACHE_GLYPHS
            {
                let Some((_, old)) = self.text_layouts.pop_lru() else {
                    break;
                };
                self.text_layout_bytes -= old.bytes;
                self.text_layout_glyphs -= old.glyphs;
            }
            self.text_layout_bytes += bytes;
            self.text_layout_glyphs += glyphs;
            self.text_layouts.put(
                key,
                CachedTextLayout {
                    layout: cached.clone(),
                    bytes,
                    glyphs,
                },
            );
        }
        translate_text_layout(&cached, origin)
    }

    /// Resolve retained layouts into pixel sampling coordinates. Geometry can
    /// be translated by callers without losing raster provenance. After a reset
    /// regenerate the referenced glyphs at the current device scale.
    pub(crate) fn layout_pixel_uvs(
        &mut self,
        layout: &TextLayout,
    ) -> Result<Vec<(Vec2, Vec2)>, crate::renderer::StaleMeshError> {
        if layout.version.identity != self.texture_version().identity {
            return Err(crate::renderer::StaleMeshError::FontAtlas);
        }
        if layout.version.content_epoch == self.texture_version().content_epoch {
            let (w, h) = layout.version.dimensions;
            let size = Vec2::new(w as f32, h as f32);
            return Ok(layout
                .glyphs
                .iter()
                .map(|glyph| {
                    (
                        Vec2::new(glyph.uv_min.x * size.x, glyph.uv_min.y * size.y),
                        Vec2::new(glyph.uv_max.x * size.x, glyph.uv_max.y * size.y),
                    )
                })
                .collect());
        }
        let keys: Vec<_> = layout
            .glyphs
            .iter()
            .map(|glyph| {
                let px = glyph.logical_px * self.scale_factor;
                (
                    GlyphKey {
                        px_key: (px * 64.0).round() as u16,
                        ..glyph.key
                    },
                    px,
                )
            })
            .collect();
        for (key, px) in &keys {
            if !self.glyphs.contains_key(key) {
                let font = self
                    .manager
                    .font(FontId(key.font_id))
                    .ok_or(crate::renderer::StaleMeshError::FontAtlas)?;
                let (metrics, bitmap) = font.rasterize_indexed(key.glyph_index as u16, *px);
                self.insert_glyph(*key, &metrics, &bitmap);
            }
        }
        let size = Vec2::new(self.width as f32, self.height as f32);
        Ok(keys
            .iter()
            .map(|(key, _)| {
                let glyph = &self.glyphs[key];
                (
                    Vec2::new(glyph.uv_min.x * size.x, glyph.uv_min.y * size.y),
                    Vec2::new(glyph.uv_max.x * size.x, glyph.uv_max.y * size.y),
                )
            })
            .collect())
    }

    /// 返回贴图尺寸，供渲染管线创建/resize 纹理使用
    pub fn texture_dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// 返回贴图原始灰度数据
    pub fn texture_data(&self) -> &[u8] {
        &self.atlas
    }

    /// 设置高分屏倍率，并清空旧字形缓存。
    ///
    /// 字体大小和控件坐标继续使用逻辑像素；只有字体图集按设备像素生成，
    /// 避免 Retina 屏幕把低分辨率字形纹理放大后产生模糊。
    pub fn set_scale_factor(&mut self, scale_factor: f32) -> bool {
        let scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        if (self.scale_factor - scale_factor).abs() <= 0.001 {
            return false;
        }

        self.scale_factor = scale_factor;
        self.clear_glyph_cache();
        true
    }

    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// 判断贴图是否有新增内容（需要重新上传到 GPU），并重置脏标记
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

    /// 获取或栅格化字形，保持缓存一致性
    fn get_or_insert(&mut self, font_id: u16, glyph: &GlyphPosition<usize>) -> &GlyphInfo {
        let key = GlyphKey {
            font_id,
            glyph_index: glyph.key.glyph_index as usize,
            px_key: (glyph.key.px * 64.0).round() as u16,
        };

        if !self.glyphs.contains_key(&key) {
            if let Some(font) = self.manager.font(FontId(font_id)) {
                let (metrics, bitmap) = font.rasterize_indexed(glyph.key.glyph_index, glyph.key.px);
                self.insert_glyph(key, &metrics, &bitmap);
            } else {
                self.glyphs.insert(
                    key,
                    GlyphInfo {
                        uv_min: Vec2::ZERO,
                        uv_max: Vec2::ZERO,
                        size: Vec2::ZERO,
                    },
                );
            }
        }
        // The entry is inserted in both the valid and invalid FontId paths.
        &self.glyphs[&key]
    }

    /// 将字形写入贴图，若超出空间则自动扩展贴图高度
    fn insert_glyph(&mut self, key: GlyphKey, metrics: &fontdue::Metrics, bitmap: &[u8]) {
        let width = metrics.width as u32;
        let height = metrics.height as u32;
        if width == 0 || height == 0 {
            self.glyphs.insert(
                key,
                GlyphInfo {
                    uv_min: Vec2::new(0.0, 0.0),
                    uv_max: Vec2::new(0.0, 0.0),
                    size: Vec2::new(0.0, 0.0),
                },
            );
            return;
        }

        if self.cursor_x + width >= self.width {
            self.cursor_x = 0;
            self.cursor_y += self.row_height;
            self.row_height = 0;
        }
        while self.cursor_y + height >= self.height {
            self.grow_atlas();
        }

        let glyph_x = self.cursor_x;
        let glyph_y = self.cursor_y;
        for row in 0..height {
            let dst_index = ((glyph_y + row) * self.width + glyph_x) as usize;
            let src_index = (row * width) as usize;
            self.atlas[dst_index..dst_index + width as usize]
                .copy_from_slice(&bitmap[src_index..src_index + width as usize]);
        }

        let uv_min = Vec2::new(
            glyph_x as f32 / self.width as f32,
            glyph_y as f32 / self.height as f32,
        );
        let uv_max = Vec2::new(
            (glyph_x + width) as f32 / self.width as f32,
            (glyph_y + height) as f32 / self.height as f32,
        );

        self.glyphs.insert(
            key,
            GlyphInfo {
                uv_min,
                uv_max,
                size: Vec2::new(width as f32, height as f32),
            },
        );

        self.cursor_x += width + 1;
        self.row_height = self.row_height.max(height + 1);
        self.texture_state.write(TextureDirtyRegion {
            x: glyph_x,
            y: glyph_y,
            width,
            height,
        });
    }

    /// 扩展贴图高度（宽度保持不变），并拷贝已有数据
    fn grow_atlas(&mut self) {
        let old_height = self.height;
        let new_height = self.height * 2;
        let mut new_atlas = vec![0; (self.width * new_height) as usize];
        for row in 0..self.height {
            let src_start = (row * self.width) as usize;
            let src_end = src_start + self.width as usize;
            let dst_start = (row * self.width) as usize;
            let dst_end = dst_start + self.width as usize;
            new_atlas[dst_start..dst_end].copy_from_slice(&self.atlas[src_start..src_end]);
        }
        self.atlas = new_atlas;
        self.height = new_height;
        let uv_scale = old_height as f32 / new_height as f32;
        for glyph in self.glyphs.values_mut() {
            glyph.uv_min.y *= uv_scale;
            glyph.uv_max.y *= uv_scale;
        }
        self.text_layouts.clear();
        self.text_layout_bytes = 0;
        self.text_layout_glyphs = 0;
        self.texture_state
            .invalidate_coordinates(self.width, self.height, false);
    }

    fn clear_glyph_cache(&mut self) {
        self.atlas.fill(0);
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.row_height = 0;
        self.glyphs.clear();
        self.text_layouts.clear();
        self.text_layout_bytes = 0;
        self.text_layout_glyphs = 0;
        self.texture_state
            .invalidate_coordinates(self.width, self.height, true);
    }
}

fn finite_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

pub(crate) fn translate_text_layout(layout: &TextLayout, origin: Vec2) -> TextLayout {
    if origin == Vec2::ZERO {
        return layout.clone();
    }
    TextLayout {
        geometry: std::sync::Arc::clone(&layout.geometry),
        origin: layout.origin + origin,
        version: layout.version,
        bounds: Rect::from_min_max(layout.bounds.min + origin, layout.bounds.max + origin),
        glyphs: layout
            .glyphs
            .iter()
            .map(|glyph| TextGlyph {
                rect: Rect::from_min_max(glyph.rect.min + origin, glyph.rect.max + origin),
                uv_min: glyph.uv_min,
                uv_max: glyph.uv_max,
                key: glyph.key,
                logical_px: glyph.logical_px,
            })
            .collect(),
    }
}

impl Default for FontAtlas {
    fn default() -> Self {
        Self::with_manager(FontManager::platform_default())
    }
}

/// 字体句柄：引用 FontAtlas 中注册的字体。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct FontId(pub u16);

fn append_fallback_runs(
    layout: &mut Layout<usize>,
    fonts: &[&Font],
    text: &str,
    px: f32,
    chain: &[FontId],
) {
    let mut run_start = 0;
    let mut run_font = None;
    for (offset, character) in text.char_indices() {
        let selected = if character.is_control() {
            chain.first().copied()
        } else {
            chain
                .iter()
                .copied()
                .find(|id| {
                    fonts
                        .get(id.0 as usize)
                        .is_some_and(|font| font.has_glyph(character))
                })
                .or_else(|| chain.last().copied())
        };
        if selected != run_font {
            if let Some(font) = run_font {
                append_run(layout, fonts, &text[run_start..offset], px, font, run_start);
            }
            run_start = offset;
            run_font = selected;
        }
    }
    if let Some(font) = run_font {
        append_run(layout, fonts, &text[run_start..], px, font, run_start);
    }
}

fn append_run(
    layout: &mut Layout<usize>,
    fonts: &[&Font],
    text: &str,
    px: f32,
    font: FontId,
    byte_offset: usize,
) {
    if text.is_empty() || font.0 as usize >= fonts.len() {
        return;
    }
    layout.append(
        fonts,
        &TextStyle {
            text,
            px,
            font_index: font.0 as usize,
            user_data: byte_offset,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exact old clear-at-capacity insertion policy, measured on the same M8
    /// shaping/cache-hit path as the LRU candidate. No production policy switch.
    #[test]
    #[ignore = "release-only cache policy experiment"]
    fn compare_layout_cache_policies() {
        use std::{hint::black_box, time::Instant};
        for repeat in 0..3 {
            for (name, count, step) in [
                ("stable", 64, 0),
                ("near", 4000, 0),
                ("over", 4200, 0),
                ("sliding", 4000, 200),
            ] {
                for legacy in [true, false] {
                    let mut atlas = FontAtlas {
                        legacy_clear_on_full: legacy,
                        ..FontAtlas::default()
                    };
                    let texts = (0..6000)
                        .map(|i| format!("Cache row {i:05}: 中a"))
                        .collect::<Vec<_>>();
                    for value in &texts[..count] {
                        atlas.layout_text(value, 14.0, Vec2::ZERO, None);
                    }
                    let before = atlas.text_layout_cache_stats();
                    let mut times = Vec::new();
                    let mut peak = 0;
                    for pass in 1..=5 {
                        for index in 0..count {
                            let value = &texts[(index + pass * step) % texts.len()];
                            let started = Instant::now();
                            black_box(atlas.layout_text(value, 14.0, Vec2::ZERO, None));
                            times.push(started.elapsed().as_nanos());
                            peak = peak.max(atlas.text_layout_bytes);
                        }
                    }
                    times.sort_unstable();
                    let after = atlas.text_layout_cache_stats();
                    println!(
                        "repeat={repeat},case={name},policy={},hits={},misses={},p50_ns={},p95_ns={},mean_ns={},peak_estimated_bytes={peak}",
                        if legacy { "clear" } else { "lru" },
                        after.0 - before.0,
                        after.1 - before.1,
                        times[times.len() / 2],
                        times[times.len() * 95 / 100],
                        times.iter().sum::<u128>() / times.len() as u128
                    );
                }
            }
        }
    }

    #[test]
    fn layout_lru_preserves_recent_entries_and_enforces_memory_budgets() {
        let mut atlas = FontAtlas::default();
        for i in 0..TEXT_LAYOUT_CACHE_CAPACITY {
            atlas.layout_text(&format!("row{i}"), 14.0, Vec2::ZERO, None);
        }
        atlas.layout_text("row0", 14.0, Vec2::ZERO, None);
        atlas.layout_text("overflow", 14.0, Vec2::ZERO, None);
        let before = atlas.text_layout_cache_stats();
        atlas.layout_text("row0", 14.0, Vec2::ZERO, None);
        assert_eq!(atlas.text_layout_cache_stats().0, before.0 + 1);
        atlas.layout_text("row1", 14.0, Vec2::ZERO, None);
        assert_eq!(atlas.text_layout_cache_stats().1, before.1 + 1);
        assert!(atlas.text_layout_bytes <= TEXT_LAYOUT_CACHE_BYTES);
        assert!(atlas.text_layout_glyphs <= TEXT_LAYOUT_CACHE_GLYPHS);
        for i in 0..40 {
            atlas.layout_text(
                &format!("{i}{}", "a".repeat(10_000)),
                14.0,
                Vec2::ZERO,
                None,
            );
        }
        assert!(atlas.text_layout_bytes <= TEXT_LAYOUT_CACHE_BYTES);
        assert!(atlas.text_layout_glyphs <= TEXT_LAYOUT_CACHE_GLYPHS);
        atlas.set_scale_factor(2.0);
        assert_eq!(atlas.text_layout_cache_memory(), (0, 0));
    }

    #[test]
    fn glyph_positions_use_fontdue_coordinates_without_double_bearing() {
        let mut atlas = FontAtlas::default();
        let layout = atlas.layout_text("Ag中文", 20.0, Vec2::new(11.0, 13.0), None);
        assert!(layout.bounds.min == Vec2::new(11.0, 13.0));
        assert!(layout.bounds.height() >= 20.0);
        assert!(
            layout
                .glyphs
                .iter()
                .all(|glyph| { glyph.rect.min.x >= 8.0 && glyph.rect.min.y >= 8.0 })
        );
    }

    #[test]
    fn atlas_growth_preserves_existing_glyph_texel_coordinates() {
        let mut atlas = FontAtlas {
            height: 32,
            ..FontAtlas::default()
        };
        atlas.atlas.resize((atlas.width * atlas.height) as usize, 0);
        atlas.cursor_y = 7;
        let first = atlas.layout_text("A", 18.0, Vec2::ZERO, None);
        let before = first.glyphs[0].uv_min.y * atlas.height as f32;

        atlas.layout_text("中文排版 Atlas Growth", 64.0, Vec2::ZERO, None);
        assert!(atlas.height > 32);
        let after = atlas.layout_text("A", 18.0, Vec2::ZERO, None).glyphs[0]
            .uv_min
            .y
            * atlas.height as f32;
        assert!((before - after).abs() < 0.01);
    }

    #[test]
    fn retina_scale_keeps_logical_layout_and_uses_larger_glyph_bitmaps() {
        let mut atlas = FontAtlas::default();
        let normal = atlas.layout_text("Retina 中文", 16.0, Vec2::ZERO, None);
        let normal_size = normal.glyphs[0].uv_max.x - normal.glyphs[0].uv_min.x;
        let normal_width = normal.bounds.width();

        assert!(atlas.set_scale_factor(2.0));
        let retina = atlas.layout_text("Retina 中文", 16.0, Vec2::ZERO, None);
        let retina_size = retina.glyphs[0].uv_max.x - retina.glyphs[0].uv_min.x;

        // fontdue rounds every glyph at physical-pixel boundaries. At 2x the
        // accumulated logical-width difference is therefore bounded by half a
        // logical pixel per visible glyph, including across fallback runs.
        let width_rounding_bound = normal.glyphs.len() as f32 * 0.5 + 0.01;
        assert!(
            (normal_width - retina.bounds.width()).abs() <= width_rounding_bound,
            "normal={normal_width}, retina={}",
            retina.bounds.width()
        );
        assert!(retina_size > normal_size);
    }

    #[test]
    fn invalid_application_font_is_a_recoverable_error() {
        assert!(matches!(
            FontAtlas::from_bytes(b"not a font"),
            Err(FontLoadError::Invalid(_))
        ));
    }

    #[test]
    fn repeated_text_layout_reuses_shape_and_translates_cached_glyphs() {
        let mut atlas = FontAtlas::default();
        let first = atlas.layout_text("Cache 中文", 16.0, Vec2::ZERO, Some(240.0));
        let translated = atlas.layout_text("Cache 中文", 16.0, Vec2::new(17.0, 23.0), Some(240.0));
        let (hits, misses, entries) = atlas.text_layout_cache_stats();

        assert_eq!((hits, misses, entries), (1, 1, 1));
        assert_eq!(translated.bounds.min, Vec2::new(17.0, 23.0));
        assert_eq!(translated.bounds.size(), first.bounds.size());
        assert_eq!(translated.glyphs[0].uv_min, first.glyphs[0].uv_min);
        assert_eq!(
            translated.glyphs[0].rect.min,
            first.glyphs[0].rect.min + Vec2::new(17.0, 23.0)
        );
    }

    #[test]
    fn line_height_participates_in_layout_and_cache_identity() {
        let mut atlas = FontAtlas::default();
        let request = FontRequest::role(FontRole::Body);
        let compact = atlas.layout_text_with_request_and_options(
            "First line\nSecond line",
            14.0,
            Vec2::ZERO,
            TextLayoutOptions {
                max_width: Some(200.0),
                line_height: 1.2,
            },
            &request,
        );
        let relaxed = atlas.layout_text_with_request_and_options(
            "First line\nSecond line",
            14.0,
            Vec2::ZERO,
            TextLayoutOptions {
                max_width: Some(200.0),
                line_height: 1.8,
            },
            &request,
        );
        let (_, misses, entries) = atlas.text_layout_cache_stats();

        assert!(relaxed.bounds.height() > compact.bounds.height());
        assert_eq!(misses, 2);
        assert_eq!(entries, 2);
    }

    #[test]
    fn glyph_insert_reports_only_the_changed_atlas_region() {
        let mut atlas = FontAtlas::default();
        assert_eq!(
            atlas.take_dirty_region(),
            Some(TextureDirtyRegion::full(atlas.width, atlas.height))
        );
        atlas.layout_text("A", 18.0, Vec2::ZERO, None);
        let dirty = atlas.take_dirty_region().expect("glyph dirty region");
        assert!(dirty.width > 0 && dirty.height > 0);
        assert!(dirty.width < atlas.width || dirty.height < atlas.height);
        assert_eq!(atlas.take_dirty_region(), None);
    }
}
