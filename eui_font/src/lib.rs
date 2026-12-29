//! 字体图集与文本测量。
//!
//! 字体模块把字形栅格化到共享灰度图集，并缓存字形在图集中的位置，
//! 让多个控件可以复用同一套纹理资源。

pub mod texture_state;
use crate::texture_state::{TextureDirtyRegion, TextureState, TextureVersion};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use math::{Rect, Vec2};
use thiserror::Error;

mod atlas_api;
mod atlas_raster;
mod backend;
mod cache;
#[cfg(test)]
mod candidate_tests;
mod data;
mod layout;
mod manager;
mod measurement;
mod paint_projection;
pub use paint_projection::FontProjectionError;
mod system;
#[cfg(test)]
mod tests;
mod text_geometry;
pub use text_geometry::{TextBoundary, TextGeometry, TextLine};

use backend::{
    BackendFace, BackendLimits, Bounds, InstanceKey, RasterBatchRequest, RasterBatchTarget,
    RasterGlyph,
};
pub use cache::{BackendCacheResidency, BackendCacheStats};
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
#[doc(hidden)]
pub use manager::FontSourceRecoveryFixture;
#[cfg(feature = "math-formula")]
#[doc(hidden)]
pub use manager::MATH_FAMILY;
pub use manager::{
    FontDatabase, FontFamily, FontFamilyCatalogEntry, FontFamilyList, FontManager,
    FontRegistrationReport, FontRequest,
    FontResolution, FontResolutionStatus, FontRole, FontSourceKind, FontSourceMemoryStats,
    FontStyle, FontWeight,
};
pub use measurement::LogicalMeasurementResidency;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub use measurement::MeasuredSourceDiagnostic;
pub use measurement::MeasurementStamp;
pub use measurement::author_validation_empty_font_allocation;
#[doc(hidden)]
pub use measurement::{LogicalMeasurementService, MeasuredGlyph, MeasuredText};
use measurement::{SharedFontError, backend_error};

#[cfg(test)]
use atlas_raster::AtlasRasterTarget;
#[cfg(test)]
use paint_projection::{
    MeasuredPaintOutput, PixelQuadPaintOutput, ProjectedUvProducer, TextGlyphPaintOutput,
};
/// 默认的字体图集尺寸（单通道 8bit 灰度图）
const INITIAL_ATLAS_SIZE: u32 = 512;
const TEXT_LAYOUT_CACHE_CAPACITY: usize = 4096;
const TEXT_LAYOUT_CACHE_BYTES: usize = 32 * 1024 * 1024;
const TEXT_LAYOUT_CACHE_GLYPHS: usize = 256 * 1024;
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
    /// 不依赖原点的行与字素几何，供文本编辑消费者共享。
    pub geometry: std::sync::Arc<TextGeometry>,
    pub origin: Vec2,
    pub bounds: Rect,
    pub glyphs: Vec<TextGlyph>,
    version: TextureVersion,
    error: Option<FontLoadError>,
}

impl TextLayout {
    /// 兼容布局失败后，不得作为合法的空文本几何提交。
    pub fn error(&self) -> Option<FontLoadError> {
        self.error
    }
}

/// 仅在整个保留布局通过资格校验后创建的同步采样视图。
/// 重建存储直接复用已完成的 UV Vec；采样视图不逃出当前调用。
#[doc(hidden)]
pub enum LayoutPixelUvView<'a> {
    SameEpoch {
        glyphs: &'a [TextGlyph],
        size: Vec2,
    },
    Rebuilt {
        glyphs: &'a [TextGlyph],
        uvs: &'a mut Vec<(Vec2, Vec2)>,
    },
}
impl LayoutPixelUvView<'_> {
    #[doc(hidden)]
    pub fn for_each(self, mut output: impl FnMut(&TextGlyph, Vec2, Vec2)) {
        match self {
            Self::SameEpoch { glyphs, size } => {
                for glyph in glyphs {
                    output(
                        glyph,
                        Vec2::new(glyph.uv_min.x * size.x, glyph.uv_min.y * size.y),
                        Vec2::new(glyph.uv_max.x * size.x, glyph.uv_max.y * size.y),
                    );
                }
            }
            Self::Rebuilt { glyphs, uvs } => {
                for (glyph, &(uv_min, uv_max)) in glyphs.iter().zip(uvs.iter()) {
                    output(glyph, uv_min, uv_max);
                }
            }
        }
    }
    fn collect(self) -> Vec<(Vec2, Vec2)> {
        match self {
            Self::SameEpoch { glyphs, size } => glyphs
                .iter()
                .map(move |glyph| {
                    (
                        Vec2::new(glyph.uv_min.x * size.x, glyph.uv_min.y * size.y),
                        Vec2::new(glyph.uv_max.x * size.x, glyph.uv_max.y * size.y),
                    )
                })
                .collect(),
            // 兼容收集器直接取走已完成的重建分配，
            // 不复制到第二个临时 Vec。
            Self::Rebuilt { uvs, .. } => std::mem::take(uvs),
        }
    }
}

/// 字形图集的尺寸、字节与字形数量上限；准入在扩容或写像素前执行。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FontAtlasLimits {
    pub max_dimension: u32,
    pub max_bytes: usize,
    pub max_glyphs: usize,
}
impl Default for FontAtlasLimits {
    fn default() -> Self {
        Self {
            max_dimension: 4096,
            max_bytes: 16 * 1024 * 1024,
            max_glyphs: 65_536,
        }
    }
}

/// 轻量小字号笔画加浓配置（默认仅作用于 11–14px，并与片元着色器 `pow(cov, 0.72)` 协同标定）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StemDarkeningConfig {
    /// A/B 开关：关闭时退回原始线性覆盖率。
    pub enabled: bool,
    /// 生效的逻辑字号下界（含）。
    pub min_px: f32,
    /// 生效的逻辑字号上界（含）。
    pub max_px: f32,
    /// 加浓强度系数（建议 0.10–0.22，已针对 `pow(cov, 0.72)` 标定避免过度发粗）。
    pub strength: f32,
}

impl Default for StemDarkeningConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_px: 11.0,
            max_px: 14.0,
            strength: 0.08,
        }
    }
}

impl StemDarkeningConfig {
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            min_px: 11.0,
            max_px: 14.0,
            strength: 0.0,
        }
    }

    #[inline]
    pub(crate) fn applies_to_logical_px(self, logical_px: f32) -> bool {
        self.enabled
            && self.strength > 0.0
            && logical_px.is_finite()
            && logical_px >= self.min_px
            && logical_px <= self.max_px
    }

    /// 对单个线性灰度覆盖率字节应用轻量笔画加浓；保持 0 与 255 端点不变。
    #[inline]
    pub fn darken_coverage(self, alpha: u8, logical_px: f32) -> u8 {
        if alpha == 0 || alpha == 255 || !self.applies_to_logical_px(logical_px) {
            return alpha;
        }
        let c = f32::from(alpha) / 255.0;
        let boost = self.strength.clamp(0.0, 0.5) * c * (1.0 - c) * (1.0 + 0.5 * (1.0 - c));
        ((c + boost).clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

/// 逻辑文本布局的换行宽度、行高与 OpenType 排版特性参数，不指定像素图集生命周期。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextLayoutOptions {
    pub max_width: Option<f32>,
    /// 应用于字号的无量纲行高倍率。
    pub line_height: f32,
    /// 启用 OpenType `tnum` 等宽数字特性，防止检视器与实时数值读数抖动。
    pub tabular_nums: bool,
}

impl Default for TextLayoutOptions {
    fn default() -> Self {
        Self {
            max_width: None,
            line_height: 1.15,
            tabular_nums: false,
        }
    }
}

impl TextLayoutOptions {
    pub const fn with_tabular_nums(mut self, enabled: bool) -> Self {
        self.tabular_nums = enabled;
        self
    }
}

/// 通过字形索引 + 像素大小作为缓存 key
#[derive(Hash, Eq, PartialEq, Clone, Debug)]
struct GlyphKey {
    font_id: u16,
    source: uuid::Uuid,
    collection_index: u32,
    glyph_index: usize,
    instance: InstanceKey,
}

/// 图集中缓存的字形信息，记录 UV、像素槽位、尺寸以及最近使用帧号（LRU）。
#[derive(Clone, Debug)]
struct GlyphInfo {
    uv_min: Vec2,
    uv_max: Vec2,
    size: Vec2,
    slot_x: u32,
    slot_y: u32,
    slot_width: u32,
    slot_height: u32,
    last_used_frame: u64,
}

/// 已淘汰但可复用的图集像素槽位，避免覆盖当前帧 in-flight 字形。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct AtlasFreeSlot {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

/// 待准入位图的尺寸，不拥有位图像素。
#[derive(Clone, Copy, Default)]
struct GlyphBitmapMetrics {
    width: usize,
    height: usize,
}

/// 一次 shelf 或 LRU 槽位分配的候选位置及目标图集尺寸；提交前用于完整检查容量。
#[derive(Clone, Copy)]
struct GlyphPlacement {
    x: u32,
    y: u32,
    row_height: u32,
    // 当前可写区域的左边界。横向扩容后只在新增列中换行。
    row_start: u32,
    width: u32,
    height: u32,
    /// 槽位实际可容纳的宽高（复用历史槽位时保留原槽位容量，避免永久碎片化）。
    slot_width: u32,
    slot_height: u32,
    target_width: u32,
    target_height: u32,
    /// 为 true 时表示复用历史淘汰槽位，不推进当前 shelf 游标。
    reused_slot: bool,
}

/// 逻辑布局缓存 key，保存文本、精确浮点位表示、OpenType 特性标志与管理器本地字体链。
#[derive(Clone, Debug)]
struct TextLayoutKey {
    text: String,
    font_size_bits: u32,
    max_width_bits: Option<u32>,
    line_height_bits: u32,
    tabular_nums: bool,
    chain: Box<[FontId]>,
}

trait TextLayoutKeyView {
    fn key_parts(&self) -> (&str, u32, Option<u32>, u32, bool, &[FontId]);
}

impl TextLayoutKeyView for TextLayoutKey {
    #[inline]
    fn key_parts(&self) -> (&str, u32, Option<u32>, u32, bool, &[FontId]) {
        (
            self.text.as_str(),
            self.font_size_bits,
            self.max_width_bits,
            self.line_height_bits,
            self.tabular_nums,
            &self.chain,
        )
    }
}

impl PartialEq for dyn TextLayoutKeyView + '_ {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.key_parts() == other.key_parts()
    }
}

impl Eq for dyn TextLayoutKeyView + '_ {}

impl std::hash::Hash for dyn TextLayoutKeyView + '_ {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key_parts().hash(state);
    }
}

impl PartialEq for TextLayoutKey {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.key_parts() == other.key_parts()
    }
}

impl Eq for TextLayoutKey {}

impl std::hash::Hash for TextLayoutKey {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key_parts().hash(state);
    }
}

/// 零额外开销透明包装，使 `LruCache` 支持按借用视图 `&dyn TextLayoutKeyView` 零分配查询。
#[repr(transparent)]
#[derive(Clone, Debug)]
struct SharedTextLayoutKey(std::sync::Arc<TextLayoutKey>);

impl PartialEq for SharedTextLayoutKey {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0.key_parts() == other.0.key_parts()
    }
}

impl Eq for SharedTextLayoutKey {}

impl std::hash::Hash for SharedTextLayoutKey {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.key_parts().hash(state);
    }
}

impl std::ops::Deref for SharedTextLayoutKey {
    type Target = std::sync::Arc<TextLayoutKey>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::borrow::Borrow<TextLayoutKey> for SharedTextLayoutKey {
    #[inline]
    fn borrow(&self) -> &TextLayoutKey {
        self.0.as_ref()
    }
}

impl<'a> std::borrow::Borrow<dyn TextLayoutKeyView + 'a> for SharedTextLayoutKey {
    #[inline]
    fn borrow(&self) -> &(dyn TextLayoutKeyView + 'a) {
        self.0.as_ref()
    }
}

struct TextLayoutLookup<'a> {
    text: &'a str,
    font_size_bits: u32,
    max_width_bits: Option<u32>,
    line_height_bits: u32,
    tabular_nums: bool,
    chain: &'a [FontId],
}

impl TextLayoutKeyView for TextLayoutLookup<'_> {
    #[inline]
    fn key_parts(&self) -> (&str, u32, Option<u32>, u32, bool, &[FontId]) {
        (
            self.text,
            self.font_size_bits,
            self.max_width_bits,
            self.line_height_bits,
            self.tabular_nums,
            self.chain,
        )
    }
}

/// 可访问的向量容量与哈希条目下界，不是进程占用。
/// HashMap capacity 表示可用条目容量，并非可观察的桶数量。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FontAtlasMemoryStats {
    pub pixel_bytes: usize,
    pub pixel_capacity_bytes: usize,
    pub glyph_entries: usize,
    pub glyph_entry_capacity: usize,
    pub glyph_entry_storage_lower_bound_bytes: usize,
    pub glyph_key_coordinate_capacity_bytes: usize,
    /// 每个 key 的坐标载荷加共享 Arc/值块，包含前述容量字节。
    /// 按引用保守计数，不代表去重后的物理堆。
    pub glyph_key_coordinate_owner_conservative_bytes: usize,
    pub opaque_glyph_bookkeeping_bytes: Option<usize>,
    pub raster_journal_peak_bytes: usize,
    pub live_raster_journal_bytes: usize,
}

/// 同一 UI 资源域内共享的字体图集句柄，不代表进程全局唯一图集。
pub type SharedFontAtlas = Rc<RefCell<FontAtlas>>;

/// 应用提供的字体字节非法时返回的可恢复错误。
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum FontLoadError {
    #[error("invalid TrueType/OpenType font: {0}")]
    Invalid(&'static str),
    #[error("font atlas cannot address more than 65536 registered fonts")]
    TooManyFonts,
    #[error("font-family list is empty or invalid")]
    InvalidFamilyList,
    #[error("font glyph atlas capacity exceeded")]
    AtlasCapacity,
    #[error("font glyph atlas dimensions or limits are invalid")]
    AtlasDimensions,
    #[error("font preparation allocation failed")]
    Allocation,
}

/// 字形像素与采样版本的拥有者，负责有界栅格准入、图集分配和纹理脏区域。
///
/// 逻辑布局经共享测量服务完成，既不准备像素也不建立第二份字体目录。
/// 图集扩容保留旧像素位置并重定位 UV；重置切换内容代次，旧布局须重新准备。
pub struct FontAtlas {
    manager: FontManager,
    metrics_revision: u64,
    atlas: Vec<u8>,
    width: u32,
    height: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    // 当前可写区域的左边界。横向扩容后只在新增列中换行。
    row_start: u32,
    glyphs: HashMap<GlyphKey, GlyphInfo>,
    measurement: LogicalMeasurementService,
    /// 逻辑像素到设备像素的倍率。字形按设备像素栅格化，但布局仍使用逻辑像素。
    scale_factor: f32,
    reduced_zoom_quality: bool,
    texture_state: TextureState,
    limits: FontAtlasLimits,
    glyph_rasterizations: u64,
    raster_journal_peak_bytes: usize,
    /// 当前帧代次，用于 LRU 淘汰时保护当前帧 in-flight 字形不被覆盖。
    frame_index: u64,
    /// 已淘汰槽位的空闲复用池。
    free_slots: Vec<AtlasFreeSlot>,
    /// 累计 LRU 淘汰字形次数。
    lru_evictions: u64,
    /// 小字号轻量笔画加浓配置（支持运行时 A/B 切换）。
    stem_darkening: StemDarkeningConfig,
    _projection_owner: measurement::PaintProjectionOwner,
}

/// 批处理中尚未写入的字形 key 及预期位图尺寸。
struct PendingGlyph {
    key: GlyphKey,
    expected: Option<(usize, usize)>,
}
/// 同一后端字体租约及其批请求 token；租约跨该组回调存活。
struct GlyphRasterGroup {
    face: std::sync::Arc<BackendFace>,
    tokens: Vec<usize>,
}
/// 图集分配游标和回滚日志起点，不复制已有像素。
#[derive(Clone, Copy)]
struct AtlasGlyphCheckpoint {
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    // 当前可写区域的左边界。横向扩容后只在新增列中换行。
    row_start: u32,
    journal_start: usize,
}
/// 本轮临时字形的 token 与放置矩形，用于失败时撤回新 key 和清零像素。
struct GlyphJournalEntry {
    token: usize,
    placement: GlyphPlacement,
}

fn finite_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[doc(hidden)]
pub fn translate_text_layout(layout: &TextLayout, origin: Vec2) -> TextLayout {
    if origin == Vec2::ZERO {
        return layout.clone();
    }
    TextLayout {
        geometry: std::sync::Arc::clone(&layout.geometry),
        origin: layout.origin + origin,
        version: layout.version,
        error: layout.error,
        bounds: Rect::from_min_max(layout.bounds.min + origin, layout.bounds.max + origin),
        glyphs: layout
            .glyphs
            .iter()
            .map(|glyph| TextGlyph {
                rect: Rect::from_min_max(glyph.rect.min + origin, glyph.rect.max + origin),
                uv_min: glyph.uv_min,
                uv_max: glyph.uv_max,
                key: glyph.key.clone(),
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
