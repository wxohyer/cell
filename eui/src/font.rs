//! 字体图集与文本测量。
//!
//! 字体模块把字形栅格化到共享灰度图集，并缓存字形在图集中的位置，
//! 让多个控件可以复用同一套纹理资源。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use fontdue::Font;
use fontdue::layout::{CoordinateSystem, GlyphPosition, Layout, LayoutSettings, TextStyle};

use math::{Rect, Vec2};
use thiserror::Error;

mod manager;
mod system;

pub use manager::{
    FontDatabase, FontFamily, FontFamilyList, FontManager, FontRegistrationReport, FontRequest,
    FontResolution, FontResolutionStatus, FontRole, FontSourceKind,
};

/// 默认的字体图集尺寸（单通道 8bit 灰度图）
const INITIAL_ATLAS_SIZE: u32 = 512;

/// 单个字形的布局结果，包含其在画布坐标系的矩形与采样 UV
#[derive(Clone, Debug)]
pub struct TextGlyph {
    pub rect: Rect,
    pub uv_min: Vec2,
    pub uv_max: Vec2,
}

/// 一整段文本的布局结果，用于一次性提交到 MeshBuilder
#[derive(Clone, Debug)]
pub struct TextLayout {
    pub bounds: Rect,
    pub glyphs: Vec<TextGlyph>,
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
    /// 逻辑像素到设备像素的倍率。字形按设备像素栅格化，但布局仍使用逻辑像素。
    scale_factor: f32,
    dirty: bool,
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
        let mut atlas = Self::with_manager(manager);
        debug_assert_eq!(id.0 as usize, atlas.manager.database().len() - 1);
        atlas.dirty = true;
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
            scale_factor: 1.0,
            dirty: true,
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
        self.layout_text_with_chain(text, font_size, origin, max_width, &chain)
    }

    fn layout_text_with_request(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        request: &FontRequest,
    ) -> TextLayout {
        let chain = self.manager.resolve_chain(request);
        self.layout_text_with_chain(text, font_size, origin, max_width, &chain)
    }

    fn layout_text_with_chain(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        chain: &[FontId],
    ) -> TextLayout {
        if text.is_empty() || self.manager.database().is_empty() || chain.is_empty() {
            return TextLayout {
                bounds: Rect::from_min_max(origin, origin),
                glyphs: Vec::new(),
            };
        }

        let scale_factor = self.scale_factor;
        let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
        layout.reset(&LayoutSettings {
            max_width: max_width.map(|width| width * scale_factor),
            max_height: None,
            line_height: 1.15,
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

        let mut glyph_quads = Vec::new();
        let mut logical_width: f32 = 0.0;

        for glyph in layout.glyphs() {
            if glyph.width == 0 || glyph.height == 0 {
                continue;
            }

            let info = self.get_or_insert(glyph.font_index as u16, glyph);
            // fontdue's GlyphPosition already points at the raster bitmap's
            // top-left corner. Applying xmin/ymin again shifts bearings twice.
            let x = origin.x + glyph.x / scale_factor;
            let y = origin.y + glyph.y / scale_factor;
            let size = info.size / scale_factor;
            let rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + size.x, y + size.y));

            logical_width = logical_width.max((glyph.x + glyph.width as f32) / scale_factor);

            glyph_quads.push(TextGlyph {
                rect,
                uv_min: info.uv_min,
                uv_max: info.uv_max,
            });
        }

        if text.is_empty() {
            return TextLayout {
                bounds: Rect::from_min_max(origin, origin),
                glyphs: glyph_quads,
            };
        }

        if let (Some(width), Some(lines)) = (max_width, layout.lines()) {
            for line in lines {
                logical_width = logical_width.max((width - line.padding / scale_factor).max(0.0));
            }
        }
        let logical_height = (layout.height() / scale_factor).max(font_size * 1.15);
        TextLayout {
            bounds: Rect::from_min_max(
                origin,
                Vec2::new(origin.x + logical_width, origin.y + logical_height),
            ),
            glyphs: glyph_quads,
        }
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
        let dirty = self.dirty;
        self.dirty = false;
        dirty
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

        for row in 0..height {
            let dst_index = ((self.cursor_y + row) * self.width + self.cursor_x) as usize;
            let src_index = (row * width) as usize;
            self.atlas[dst_index..dst_index + width as usize]
                .copy_from_slice(&bitmap[src_index..src_index + width as usize]);
        }

        let uv_min = Vec2::new(
            self.cursor_x as f32 / self.width as f32,
            self.cursor_y as f32 / self.height as f32,
        );
        let uv_max = Vec2::new(
            (self.cursor_x + width) as f32 / self.width as f32,
            (self.cursor_y + height) as f32 / self.height as f32,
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
        self.dirty = true;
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
        self.dirty = true;
    }

    fn clear_glyph_cache(&mut self) {
        self.atlas.fill(0);
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.row_height = 0;
        self.glyphs.clear();
        self.dirty = true;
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
                append_run(layout, fonts, &text[run_start..offset], px, font);
            }
            run_start = offset;
            run_font = selected;
        }
    }
    if let Some(font) = run_font {
        append_run(layout, fonts, &text[run_start..], px, font);
    }
}

fn append_run(layout: &mut Layout<usize>, fonts: &[&Font], text: &str, px: f32, font: FontId) {
    if text.is_empty() || font.0 as usize >= fonts.len() {
        return;
    }
    layout.append(
        fonts,
        &TextStyle {
            text,
            px,
            font_index: font.0 as usize,
            user_data: font.0 as usize,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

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

        // fontdue rounds each fallback run at physical-pixel boundaries. A
        // mixed Latin/CJK string can therefore differ by at most one physical
        // pixel per run while remaining stable in logical layout.
        assert!(
            (normal_width - retina.bounds.width()).abs() < 2.0,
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
}
