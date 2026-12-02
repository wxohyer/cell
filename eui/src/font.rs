//! 字体图集与文本测量。
//!
//! 字体模块把字形栅格化到共享灰度图集，并缓存字形在图集中的位置，
//! 让多个控件可以复用同一套纹理资源。

use crate::texture_state::{TextureState, TextureVersion};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use math::{Rect, Vec2};
use thiserror::Error;

use crate::image::TextureDirtyRegion;

mod backend;
mod cache;
#[cfg(test)]
mod candidate_tests;
mod data;
mod layout;
mod manager;
mod measurement;
mod system;
mod text_geometry;
pub use text_geometry::{TextBoundary, TextGeometry, TextLine};

use backend::{
    BackendFace, BackendLimits, Bounds, InstanceKey, RasterBatchRequest, RasterBatchTarget,
    RasterGlyph,
};
pub use cache::{BackendCacheResidency, BackendCacheStats};
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use manager::FontSourceRecoveryFixture;
#[cfg(feature = "math-formula")]
pub(crate) use manager::MATH_FAMILY;
pub use manager::{
    FontDatabase, FontFamily, FontFamilyList, FontManager, FontRegistrationReport, FontRequest,
    FontResolution, FontResolutionStatus, FontRole, FontSourceKind, FontSourceMemoryStats,
    FontStyle, FontWeight,
};
pub use measurement::LogicalMeasurementResidency;
#[cfg(test)]
pub(crate) use measurement::MeasuredSourceDiagnostic;
pub use measurement::MeasurementStamp;
pub use measurement::author_validation_empty_font_allocation;
pub(crate) use measurement::{LogicalMeasurementService, MeasuredText};
use measurement::{SharedFontError, backend_error};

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
pub(crate) enum LayoutPixelUvView<'a> {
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
    pub(crate) fn for_each(self, mut output: impl FnMut(&TextGlyph, Vec2, Vec2)) {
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

/// 逻辑文本布局的换行宽度与行高参数，不指定像素图集生命周期。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextLayoutOptions {
    pub max_width: Option<f32>,
    /// 应用于字号的无量纲行高倍率。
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
#[derive(Hash, Eq, PartialEq, Clone, Debug)]
struct GlyphKey {
    font_id: u16,
    source: uuid::Uuid,
    collection_index: u32,
    glyph_index: usize,
    instance: InstanceKey,
}

/// 图集中缓存的字形信息，记录 UV、尺寸以及基线偏移量
#[derive(Clone, Debug)]
struct GlyphInfo {
    uv_min: Vec2,
    uv_max: Vec2,
    size: Vec2,
}

/// 通过静态分发为每个投影采样构造一个输出的私有接口。
trait ProjectedUvProducer {
    type Output;
    fn produce(
        &mut self,
        sample: &measurement::PaintSample,
        uv_min: Vec2,
        uv_max: Vec2,
    ) -> Self::Output;
}
/// 在栈上静态选择现有两种输出的构造方式。
trait MeasuredPaintOutput {
    type Value;
    const NEEDS_KEY: bool;
    fn make<const EMPTY_COORDINATES: bool>(
        &mut self,
        glyph: &measurement::MeasuredGlyph,
        rect: Rect,
        info: &GlyphInfo,
    ) -> Self::Value;
}
/// 构造公开 TextGlyph 的静态输出策略，保留来源 key 并应用调用原点。
struct TextGlyphPaintOutput {
    origin: Vec2,
}
impl MeasuredPaintOutput for TextGlyphPaintOutput {
    type Value = TextGlyph;
    const NEEDS_KEY: bool = true;
    #[inline(always)]
    fn make<const EMPTY_COORDINATES: bool>(
        &mut self,
        glyph: &measurement::MeasuredGlyph,
        rect: Rect,
        info: &GlyphInfo,
    ) -> TextGlyph {
        TextGlyph {
            rect: Rect::from_min_max(rect.min + self.origin, rect.max + self.origin),
            uv_min: info.uv_min,
            uv_max: info.uv_max,
            key: if EMPTY_COORDINATES {
                GlyphKey {
                    font_id: glyph.key.font_id,
                    source: glyph.key.source,
                    collection_index: glyph.key.collection_index,
                    glyph_index: glyph.key.glyph_index,
                    instance: glyph.key.instance.clone_with_proven_empty_coordinates(),
                }
            } else {
                glyph.key.clone()
            },
            logical_px: glyph.logical_px,
        }
    }
}
/// 直接构造绘制四边形的静态输出策略，不复制字形 key，只输出矩形和像素采样。
struct PixelQuadPaintOutput {
    origin: Vec2,
    size: Vec2,
}
impl MeasuredPaintOutput for PixelQuadPaintOutput {
    type Value = (Rect, Vec2, Vec2);
    const NEEDS_KEY: bool = false;
    #[inline(always)]
    fn make<const EMPTY_COORDINATES: bool>(
        &mut self,
        _: &measurement::MeasuredGlyph,
        rect: Rect,
        info: &GlyphInfo,
    ) -> Self::Value {
        (
            Rect::from_min_max(rect.min + self.origin, rect.max + self.origin),
            Vec2::new(info.uv_min.x * self.size.x, info.uv_min.y * self.size.y),
            Vec2::new(info.uv_max.x * self.size.x, info.uv_max.y * self.size.y),
        )
    }
}
/// 同步借用测量结果与输出策略，把已验证投影样本转换为消费者输出。
struct ProjectedPaintProducer<'a, O, const EMPTY_COORDINATES: bool> {
    measured: &'a MeasuredText,
    output: &'a mut O,
}
impl<O: MeasuredPaintOutput, const EMPTY_COORDINATES: bool> ProjectedUvProducer
    for ProjectedPaintProducer<'_, O, EMPTY_COORDINATES>
{
    type Output = O::Value;
    #[inline(always)]
    fn produce(
        &mut self,
        sample: &measurement::PaintSample,
        uv_min: Vec2,
        uv_max: Vec2,
    ) -> Self::Output {
        let glyph = &self.measured.glyphs[sample.glyph];
        let rect = glyph.paint_rect.expect("qualified paint glyph");
        let info = GlyphInfo {
            uv_min,
            uv_max,
            size: sample.pixel_max - sample.pixel_min,
        };
        self.output.make::<EMPTY_COORDINATES>(glyph, rect, &info)
    }
}

/// 待准入位图的尺寸，不拥有位图像素。
#[derive(Clone, Copy, Default)]
struct GlyphBitmapMetrics {
    width: usize,
    height: usize,
}

/// 一次 shelf 分配的候选位置及目标图集尺寸；提交前用于完整检查容量。
#[derive(Clone, Copy)]
struct GlyphPlacement {
    x: u32,
    y: u32,
    row_height: u32,
    width: u32,
    height: u32,
    target_width: u32,
    target_height: u32,
}

/// 逻辑布局缓存 key，保存文本、精确浮点位表示与管理器本地字体链。
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct TextLayoutKey {
    text: String,
    font_size_bits: u32,
    max_width_bits: Option<u32>,
    line_height_bits: u32,
    chain: Box<[FontId]>,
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
    glyphs: HashMap<GlyphKey, GlyphInfo>,
    measurement: LogicalMeasurementService,
    /// 逻辑像素到设备像素的倍率。字形按设备像素栅格化，但布局仍使用逻辑像素。
    scale_factor: f32,
    texture_state: TextureState,
    limits: FontAtlasLimits,
    glyph_rasterizations: u64,
    raster_journal_peak_bytes: usize,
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
    journal_start: usize,
}
/// 本轮临时字形的 token 与放置矩形，用于失败时撤回新 key 和清零像素。
struct GlyphJournalEntry {
    token: usize,
    placement: GlyphPlacement,
}
/// 独占借用图集的批写入目标；通过日志提交或回滚本轮字形，不回退旧纹理版本。
struct AtlasRasterTarget<'a> {
    atlas: &'a mut FontAtlas,
    pending: &'a [PendingGlyph],
    journal: Vec<GlyphJournalEntry>,
}
impl AtlasRasterTarget<'_> {
    fn checkpoint(&self) -> AtlasGlyphCheckpoint {
        AtlasGlyphCheckpoint {
            cursor_x: self.atlas.cursor_x,
            cursor_y: self.atlas.cursor_y,
            row_height: self.atlas.row_height,
            journal_start: self.journal.len(),
        }
    }
    fn item(&self, request: &RasterBatchRequest<'_>) -> Result<&PendingGlyph, FontLoadError> {
        let item = self
            .pending
            .get(request.token)
            .ok_or(FontLoadError::Invalid("glyph batch token"))?;
        let key = &item.key;
        if request.source != key.source
            || request.collection_index != key.collection_index
            || request.glyph as usize != key.glyph_index
            || request.instance != &key.instance
        {
            return Err(FontLoadError::Invalid("glyph batch request identity"));
        }
        self.atlas.validate_glyph_source(key)?;
        Ok(item)
    }
    fn rollback_to(&mut self, checkpoint: AtlasGlyphCheckpoint) {
        for entry in self.journal[checkpoint.journal_start..].iter().rev() {
            self.atlas.glyphs.remove(&self.pending[entry.token].key);
            let p = entry.placement;
            if p.width == 0 || p.height == 0 {
                continue;
            }
            let right =
                p.x.saturating_add(p.width)
                    .saturating_add(1)
                    .min(self.atlas.width);
            let bottom =
                p.y.saturating_add(p.height)
                    .saturating_add(1)
                    .min(self.atlas.height);
            let x = p.x.min(right);
            let y = p.y.min(bottom);
            for row in y..bottom {
                let start = (row * self.atlas.width + x) as usize;
                let end = (row * self.atlas.width + right) as usize;
                self.atlas.atlas[start..end].fill(0);
            }
            if right > x && bottom > y {
                self.atlas.texture_state.write(TextureDirtyRegion {
                    x,
                    y,
                    width: right - x,
                    height: bottom - y,
                });
            }
        }
        self.journal.truncate(checkpoint.journal_start);
        self.atlas.cursor_x = checkpoint.cursor_x;
        self.atlas.cursor_y = checkpoint.cursor_y;
        self.atlas.row_height = checkpoint.row_height;
    }
}
impl RasterBatchTarget for AtlasRasterTarget<'_> {
    type Admission = GlyphPlacement;
    type Checkpoint = AtlasGlyphCheckpoint;
    type Error = FontLoadError;
    fn backend_error(error: backend::BackendError) -> Self::Error {
        backend_error(error)
    }
    fn begin(
        &mut self,
        requests: &[RasterBatchRequest<'_>],
    ) -> Result<Self::Checkpoint, Self::Error> {
        let mut tokens = std::collections::HashSet::new();
        tokens
            .try_reserve(requests.len())
            .map_err(|_| FontLoadError::Allocation)?;
        for request in requests {
            let item = self.item(request)?;
            if !tokens.insert(request.token) || self.atlas.glyphs.contains_key(&item.key) {
                return Err(FontLoadError::Invalid(
                    "glyph batch must contain unique misses",
                ));
            }
        }
        self.journal
            .try_reserve(requests.len())
            .map_err(|_| FontLoadError::Allocation)?;
        self.atlas
            .glyphs
            .try_reserve(requests.len())
            .map_err(|_| FontLoadError::Allocation)?;
        self.atlas.raster_journal_peak_bytes = self.atlas.raster_journal_peak_bytes.max(
            self.journal
                .capacity()
                .saturating_mul(std::mem::size_of::<GlyphJournalEntry>()),
        );
        Ok(self.checkpoint())
    }
    fn admit(
        &mut self,
        request: &RasterBatchRequest<'_>,
        paint: Option<Bounds>,
    ) -> Result<Self::Admission, Self::Error> {
        let item = self.item(request)?;
        let (width, height) = if let Some(b) = paint {
            let width = b.right - b.left;
            let height = b.bottom - b.top;
            if ![b.left, b.top, b.right, b.bottom, width, height]
                .iter()
                .all(|value| value.is_finite())
                || width < 0.0
                || height < 0.0
                || width.fract() != 0.0
                || height.fract() != 0.0
            {
                return Err(FontLoadError::AtlasDimensions);
            }
            (width as usize, height as usize)
        } else {
            (0, 0)
        };
        if item
            .expected
            .is_some_and(|expected| expected != (width, height))
        {
            return Err(FontLoadError::AtlasDimensions);
        }
        self.atlas.plan_glyph(width, height)
    }
    fn commit(
        &mut self,
        request: &RasterBatchRequest<'_>,
        admission: Self::Admission,
        bitmap: RasterGlyph,
    ) -> Result<(), Self::Error> {
        let key = self.item(request)?.key.clone();
        // begin 已预留容量；提交前先记录当前位置，
        // 包括扩容/提交部分失败时的当前 key。
        self.journal.push(GlyphJournalEntry {
            token: request.token,
            placement: admission,
        });
        self.atlas.glyph_rasterizations = self.atlas.glyph_rasterizations.saturating_add(1);
        self.atlas.commit_glyph(
            key,
            &GlyphBitmapMetrics {
                width: bitmap.width as usize,
                height: bitmap.height as usize,
            },
            &bitmap.alpha,
            admission,
        )
    }
    fn finish(&mut self, _: Self::Checkpoint) { /* run-level owner keeps the journal until all faces finish */
    }
    fn rollback(&mut self, checkpoint: Self::Checkpoint, _: &[RasterBatchRequest<'_>]) {
        self.rollback_to(checkpoint);
    }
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
        self.metrics_revision = self.metrics_revision.wrapping_add(1);
        self.measurement.invalidate_catalog(self.metrics_revision);
        let family = format!("Application Font {}", self.manager.database().len());
        self.manager.register_font(family, bytes)
    }

    /// 围绕应用配置的字体管理器构建图集。
    pub fn with_manager(manager: FontManager) -> Self {
        let width = INITIAL_ATLAS_SIZE;
        let height = INITIAL_ATLAS_SIZE;
        let texture_state = TextureState::new(width, height);
        let error: SharedFontError = Default::default();
        let measurement = LogicalMeasurementService::new(
            manager.clone(),
            texture_state.version().identity,
            error.clone(),
        );
        let projection_owner = measurement.projection_owner(texture_state.version().identity);
        Self {
            manager,
            metrics_revision: 0,
            atlas: vec![0; (width * height) as usize],
            width,
            height,
            cursor_x: 0,
            cursor_y: 0,
            row_height: 0,
            glyphs: HashMap::new(),
            measurement,
            scale_factor: 1.0,
            texture_state,
            limits: FontAtlasLimits::default(),
            glyph_rasterizations: 0,
            raster_journal_peak_bytes: 0,
            _projection_owner: projection_owner,
        }
    }

    /// 读取后续图集准入使用的当前资源上限。
    pub fn limits(&self) -> FontAtlasLimits {
        self.limits
    }

    /// 调整宿主/设备限制，不丢弃现有活动采样坐标。
    /// 请求失败时限制和图集内容均保持不变。
    pub fn set_limits(&mut self, limits: FontAtlasLimits) -> Result<(), FontLoadError> {
        if limits.max_dimension == 0
            || limits.max_dimension > 8192
            || limits.max_bytes == 0
            || limits.max_bytes > 64 * 1024 * 1024
            || limits.max_glyphs == 0
            || limits.max_glyphs > 262_144
        {
            return Err(FontLoadError::AtlasDimensions);
        }
        if self.width > limits.max_dimension
            || self.height > limits.max_dimension
            || self.atlas.len() > limits.max_bytes
            || self.glyphs.len() > limits.max_glyphs
        {
            return Err(FontLoadError::AtlasCapacity);
        }
        if self.limits != limits {
            self.measurement
                .retire_projections(self.texture_version().identity);
        }
        self.limits = limits;
        Ok(())
    }

    /// 供宿主整帧失败路径读取的诊断锁存。
    /// 取走错误不会使失败的 TextLayout 变为有效。
    pub fn take_error(&mut self) -> Option<FontLoadError> {
        self.measurement.take_error()
    }
    /// 读取共享准备错误锁存，不清除错误。
    pub fn last_error(&self) -> Option<FontLoadError> {
        self.measurement.last_error()
    }
    /// 读取该图集累计完成的字形栅格化次数。
    pub fn glyph_rasterizations(&self) -> u64 {
        self.glyph_rasterizations
    }
    /// 锁存当前候选的字体错误，供后续绘制和宿主整帧失败路径读取。
    pub(crate) fn record_error(&self, error: FontLoadError) {
        self.measurement.record_error(error);
    }

    /// 显式空闲/退役操作；此前保留的布局会在新 epoch 下重建。
    pub fn trim_glyph_cache(&mut self) {
        self.clear_glyph_cache();
        self.glyphs = HashMap::new();
        let width = INITIAL_ATLAS_SIZE.min(self.width);
        let height = INITIAL_ATLAS_SIZE.min(self.height);
        if (width, height) != (self.width, self.height) {
            self.atlas.truncate((width * height) as usize);
            self.atlas.shrink_to_fit();
            self.width = width;
            self.height = height;
            self.texture_state
                .invalidate_coordinates(width, height, true);
        }
        self.atlas.shrink_to_fit();
    }

    /// 只读访问本图集的字体目录和匹配服务。
    pub fn font_manager(&self) -> &FontManager {
        &self.manager
    }

    /// 取得管理器可变借用前，推进度量修订、清空字形缓存并使共享逻辑目录失效。
    /// 应用注册或切换字体后，下一次测量将同步新目录。
    pub fn font_manager_mut(&mut self) -> &mut FontManager {
        self.metrics_revision = self.metrics_revision.wrapping_add(1);
        self.clear_glyph_cache();
        self.measurement.invalidate_catalog(self.metrics_revision);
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

    /// 按主题字体角色布局并准备字形像素，返回带采样来源的可绘制布局。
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

    /// 按显式字族优先列表布局并准备字形像素，仍使用管理器的确定性后备链。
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

    /// 同步管理器目录后克隆共享逻辑测量服务，供测量时避开图集二次借用。
    pub(crate) fn measurement_service(&mut self) -> LogicalMeasurementService {
        self.measurement.sync_catalog(&self.manager);
        self.measurement.clone()
    }
    /// 读取逻辑布局资格戳，不受仅像素裁减或扩容影响。
    pub(crate) fn measurement_stamp(&self) -> MeasurementStamp {
        self.measurement.measurement_stamp()
    }
    /// 通过唯一逻辑服务测量文本，返回共享不可变几何；不准备位图或写图集。
    pub(crate) fn try_measure_text_with_request_and_options(
        &mut self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Result<std::sync::Arc<MeasuredText>, FontLoadError> {
        self.measurement_service()
            .try_measure_text_with_request_and_options(text, font_size, options, request)
    }
    /// 测量带样式文本，不准备位图像素，也不修改图集纹理。
    pub fn try_measure_text_size_with_request_and_options(
        &mut self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Result<Vec2, FontLoadError> {
        self.try_measure_text_with_request_and_options(text, font_size, options, request)
            .map(|measured| measured.bounds.size())
    }
    /// 按字体角色查询逻辑尺寸；兼容入口失败返回零，错误仍由共享服务锁存。
    pub fn measure_text_with_role(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
        role: FontRole,
    ) -> Vec2 {
        self.try_measure_text_with_request_and_options(
            text,
            font_size,
            TextLayoutOptions {
                max_width,
                ..Default::default()
            },
            &FontRequest::role(role),
        )
        .map(|m| m.bounds.size())
        .unwrap_or(Vec2::ZERO)
    }
    /// 按字族链查询逻辑尺寸；不准备图集像素，失败返回零。
    pub fn measure_text_with_families(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
        families: FontFamilyList,
    ) -> Vec2 {
        self.try_measure_text_with_request_and_options(
            text,
            font_size,
            TextLayoutOptions {
                max_width,
                ..Default::default()
            },
            &FontRequest::families(families),
        )
        .map(|m| m.bounds.size())
        .unwrap_or(Vec2::ZERO)
    }
    /// 读取逻辑布局缓存命中、未命中与当前条目数。
    pub fn text_layout_cache_stats(&self) -> (u64, u64, usize) {
        self.measurement.cache_stats()
    }
    /// 读取逻辑布局缓存计费字节与字形数量。
    pub fn text_layout_cache_memory(&self) -> (usize, usize) {
        self.measurement.cache_memory()
    }
    /// 显式退役逻辑缓存，独立于像素裁减和布局戳。
    pub fn trim_text_layout_cache(&self) {
        self.measurement.trim_cache();
    }
    /// 读取唯一逻辑 LRU 的条目、预算和可选采样投影驻留统计。
    pub fn logical_measurement_residency(&self) -> LogicalMeasurementResidency {
        self.measurement.residency()
    }
    /// 读取图集像素、字形条目与回滚日志的可观察容量；不把未知内部开销当零。
    pub fn memory_stats(&self) -> FontAtlasMemoryStats {
        FontAtlasMemoryStats {
            pixel_bytes: self.atlas.len(),
            pixel_capacity_bytes: self.atlas.capacity(),
            glyph_entries: self.glyphs.len(),
            glyph_entry_capacity: self.glyphs.capacity(),
            glyph_entry_storage_lower_bound_bytes: self
                .glyphs
                .capacity()
                .saturating_mul(std::mem::size_of::<(GlyphKey, GlyphInfo)>()),
            glyph_key_coordinate_capacity_bytes: self
                .glyphs
                .keys()
                .map(|key| key.instance.coordinates_bytes())
                .sum(),
            glyph_key_coordinate_owner_conservative_bytes: self
                .glyphs
                .keys()
                .map(|key| {
                    key.instance
                        .coordinates_conservative_bytes()
                        .unwrap_or(usize::MAX)
                })
                .fold(0usize, usize::saturating_add),
            opaque_glyph_bookkeeping_bytes: None,
            raster_journal_peak_bytes: self.raster_journal_peak_bytes,
            live_raster_journal_bytes: 0,
        }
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

    /// 按完整请求和布局参数准备可绘制文本；失败返回携带错误的兼容布局，不可当作有效空文本。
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

    /// 先逻辑测量，再整体准备字形采样；失败返回错误并锁存，禁止发布部分文本。
    pub fn try_layout_text_with_request_and_options(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Result<TextLayout, FontLoadError> {
        let chain = self.manager.resolve_chain(request);
        let result = self.try_layout_text_with_chain(text, font_size, origin, options, &chain);
        if let Err(error) = &result {
            self.record_error(*error);
        }
        result
    }

    fn layout_text_with_chain(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        options: TextLayoutOptions,
        chain: &[FontId],
    ) -> TextLayout {
        match self.try_layout_text_with_chain(text, font_size, origin, options, chain) {
            Ok(layout) => layout,
            Err(error) => {
                self.record_error(error);
                TextLayout {
                    geometry: Default::default(),
                    origin,
                    bounds: Rect::from_min_max(origin, origin),
                    glyphs: Vec::new(),
                    version: self.texture_version(),
                    error: Some(error),
                }
            }
        }
    }

    fn try_layout_text_with_chain(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        options: TextLayoutOptions,
        chain: &[FontId],
    ) -> Result<TextLayout, FontLoadError> {
        // 强制字体的兼容调用方已经解析出精确的后备链。
        let measured = self
            .measurement_service()
            .try_measure_text_with_chain(text, font_size, options, chain)?;
        self.prepare_measured_text(&measured, origin)
    }
    /// 把已有逻辑结果准备为当前图集上的绘制布局；只有完整采样资格匹配才复用投影。
    pub(crate) fn prepare_measured_text(
        &mut self,
        measured: &MeasuredText,
        origin: Vec2,
    ) -> Result<TextLayout, FontLoadError> {
        let cached = self.cached_measured_output(measured, TextGlyphPaintOutput { origin });
        let mut glyphs = match cached {
            Ok(Some(glyphs)) => {
                return Ok(TextLayout {
                    geometry: measured.geometry.clone(),
                    origin,
                    bounds: Rect::from_min_max(
                        measured.bounds.min + origin,
                        measured.bounds.max + origin,
                    ),
                    glyphs,
                    version: self.texture_version(),
                    error: None,
                });
            }
            Ok(None) => Vec::new(),
            Err(error) => {
                self.record_error(error);
                return Err(error);
            }
        };
        self.prepare_measured_pixels(measured)?;
        glyphs
            .try_reserve_exact(measured.glyphs.len())
            .map_err(|_| FontLoadError::Allocation)?;
        for glyph in &measured.glyphs {
            let Some(rect) = glyph.paint_rect else {
                continue;
            };
            let info = &self.glyphs[&glyph.key];
            if info.size.x == 0.0 || info.size.y == 0.0 {
                continue;
            }
            glyphs.push(TextGlyph {
                rect: Rect::from_min_max(rect.min + origin, rect.max + origin),
                uv_min: info.uv_min,
                uv_max: info.uv_max,
                key: glyph.key.clone(),
                logical_px: glyph.logical_px,
            });
        }
        self.publish_measured_projection(measured);
        Ok(TextLayout {
            geometry: measured.geometry.clone(),
            origin,
            bounds: Rect::from_min_max(measured.bounds.min + origin, measured.bounds.max + origin),
            glyphs,
            version: self.texture_version(),
            error: None,
        })
    }
    /// 生产图集尺寸为二的幂，倒数在 f32 中可精确表示；
    /// 因此乘法与除法结果位一致，包括下溢。私有/非二次幂尺寸仍走原除法路径。
    // 调用者先以可失败方式预留全部输出槽。两个 slice-map 分支
    // 都恰好为每个采样产生一个值，不引入中间分配。
    #[inline]
    fn for_each_projected_uv<C: ProjectedUvProducer>(
        samples: &[measurement::PaintSample],
        dimensions: (u32, u32),
        context: &mut C,
        values: &mut Vec<C::Output>,
    ) {
        let size = Vec2::new(dimensions.0 as f32, dimensions.1 as f32);
        if dimensions.0.is_power_of_two()
            && dimensions.1.is_power_of_two()
            && dimensions.0 <= 8192
            && dimensions.1 <= 8192
        {
            // 每轴只在字形循环外计算一次倒数；资格判断在循环外，
            // 两个完整循环各自处理对应分支，不做逐字形判断。
            let inverse = Vec2::new(1.0 / size.x, 1.0 / size.y);
            values.extend(samples.iter().map(move |sample| {
                C::produce(
                    context,
                    sample,
                    Vec2::new(
                        sample.pixel_min.x * inverse.x,
                        sample.pixel_min.y * inverse.y,
                    ),
                    Vec2::new(
                        sample.pixel_max.x * inverse.x,
                        sample.pixel_max.y * inverse.y,
                    ),
                )
            }));
        } else {
            values.extend(samples.iter().map(move |sample| {
                C::produce(
                    context,
                    sample,
                    Vec2::new(sample.pixel_min.x / size.x, sample.pixel_min.y / size.y),
                    Vec2::new(sample.pixel_max.x / size.x, sample.pixel_max.y / size.y),
                )
            }));
        }
    }
    /// 仅在原投影通过完整资格门禁后调用。输出 Vec 已预留；
    /// 模式只选择一次，不对每个字形重复判断。
    #[inline]
    fn extend_qualified_projection_output<O: MeasuredPaintOutput>(
        measured: &MeasuredText,
        projection: &measurement::PaintProjection,
        dimensions: (u32, u32),
        output: &mut O,
        values: &mut Vec<O::Value>,
    ) {
        if O::NEEDS_KEY && projection.all_sample_coordinates_empty {
            let mut context = ProjectedPaintProducer::<_, true> { measured, output };
            Self::for_each_projected_uv(&projection.samples, dimensions, &mut context, values);
        } else {
            let mut context = ProjectedPaintProducer::<_, false> { measured, output };
            Self::for_each_projected_uv(&projection.samples, dimensions, &mut context, values);
        }
    }
    /// 命中时从已具资格的条目直接构造消费者输出。
    /// 未命中则丢弃局部输出：扩容可能重归一化全部缓存 UV，
    /// 必须先完成普通批处理，才能返回任何可绘制结果。
    fn cached_measured_output<O: MeasuredPaintOutput>(
        &self,
        measured: &MeasuredText,
        mut output: O,
    ) -> Result<Option<Vec<O::Value>>, FontLoadError> {
        self.validate_measured_stamp(measured)?;
        let dimensions = (self.width, self.height);
        if let Some(values) = self.measurement.with_paint_projection(
            measured,
            self.paint_qualification(measured),
            &self.manager,
            |projection| {
                let mut values = Vec::new();
                values
                    .try_reserve_exact(projection.samples.len())
                    .map_err(|_| FontLoadError::Allocation)?;
                Self::extend_qualified_projection_output(
                    measured,
                    projection,
                    dimensions,
                    &mut output,
                    &mut values,
                );
                Ok(values)
            },
        )? {
            return Ok(Some(values));
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(measured.glyphs.len())
            .map_err(|_| FontLoadError::Allocation)?;
        for glyph in &measured.glyphs {
            let Some(rect) = glyph.paint_rect else {
                continue;
            };
            let expected = self.measured_glyph_dimensions(rect)?;
            self.validate_glyph_source(&glyph.key)?;
            let Some(info) = self.glyphs.get(&glyph.key) else {
                return Ok(None);
            };
            if info.size != Vec2::new(expected.0 as f32, expected.1 as f32) {
                return Err(FontLoadError::AtlasDimensions);
            }
            if info.size.x != 0.0 && info.size.y != 0.0 {
                values.push(output.make::<false>(glyph, rect, info));
            }
        }
        self.publish_measured_projection(measured);
        Ok(Some(values))
    }
    fn paint_qualification(&self, measured: &MeasuredText) -> measurement::PaintQualification {
        let version = self.texture_version();
        measurement::PaintQualification {
            stamp: measured.stamp,
            atlas: version.identity,
            content_epoch: version.content_epoch,
            limits: self.limits,
        }
    }
    /// 可选派生载荷：分配/预算拒绝不影响已经成功的普通绘制。
    /// 不保留后端、图集或位图拥有者。
    fn publish_measured_projection(&self, measured: &MeasuredText) {
        let qualification = self.paint_qualification(measured);
        let Some(budget) = self.measurement.projection_budget(measured, qualification) else {
            return;
        };
        let Some(minimum) = measured
            .glyphs
            .len()
            .checked_mul(std::mem::size_of::<measurement::PaintSample>())
        else {
            return;
        };
        if minimum > budget {
            return;
        }
        let mut samples = Vec::new();
        if samples.try_reserve_exact(measured.glyphs.len()).is_err() {
            return;
        }
        let mut sources = Vec::new();
        let mut all_sample_coordinates_empty = true;
        let size = Vec2::new(self.width as f32, self.height as f32);
        for (index, glyph) in measured.glyphs.iter().enumerate() {
            if glyph.paint_rect.is_none() {
                continue;
            }
            let Some(info) = self.glyphs.get(&glyph.key) else {
                return;
            };
            let source = measurement::PaintSource {
                font: FontId(glyph.key.font_id),
                source: glyph.key.source,
                collection_index: glyph.key.collection_index,
            };
            if !sources.contains(&source) {
                if sources.try_reserve(1).is_err() {
                    return;
                }
                sources.push(source);
            }
            if info.size.x == 0.0 || info.size.y == 0.0 {
                continue;
            }
            measurement::PaintProjection::include_sample_coordinates(
                &mut all_sample_coordinates_empty,
                &glyph.key,
            );
            samples.push(measurement::PaintSample {
                glyph: index,
                pixel_min: Vec2::new(info.uv_min.x * size.x, info.uv_min.y * size.y),
                pixel_max: Vec2::new(info.uv_max.x * size.x, info.uv_max.y * size.y),
            });
        }
        let projection = measurement::PaintProjection {
            qualification,
            samples,
            sources,
            all_sample_coordinates_empty,
        };
        if projection
            .payload_bytes()
            .is_none_or(|bytes| bytes > budget)
        {
            return;
        }
        self.measurement.publish_projection(measured, projection);
    }
    fn validate_measured_stamp(&self, measured: &MeasuredText) -> Result<(), FontLoadError> {
        if let Some(error) = self.last_error() {
            return Err(error);
        }
        if measured.stamp != self.measurement_stamp() {
            return Err(FontLoadError::Invalid("measured text stamp is stale"));
        }
        Ok(())
    }
    fn prepare_measured_pixels(&mut self, measured: &MeasuredText) -> Result<(), FontLoadError> {
        let result = (|| {
            self.validate_measured_stamp(measured)?;
            let scale = self.scale_factor;
            let max_dimension = self.limits.max_dimension;
            let requests = measured.glyphs.iter().filter_map(|glyph| {
                glyph.paint_rect.map(|rect| {
                    Self::glyph_dimensions_at_scale(rect, scale, max_dimension)
                        .map(|size| (&glyph.key, Some(size)))
                })
            });
            self.prepare_glyph_pixels(requests)
        })();
        if let Err(error) = result {
            self.record_error(error);
        }
        result
    }
    fn validate_glyph_source(&self, key: &GlyphKey) -> Result<(), FontLoadError> {
        if !self
            .manager
            .matches_source(FontId(key.font_id), key.source, key.collection_index)
        {
            return Err(FontLoadError::Invalid(
                "retained glyph font source identity changed",
            ));
        }
        Ok(())
    }
    fn measured_glyph_dimensions(&self, rect: Rect) -> Result<(usize, usize), FontLoadError> {
        Self::glyph_dimensions_at_scale(rect, self.scale_factor, self.limits.max_dimension)
    }
    fn glyph_dimensions_at_scale(
        rect: Rect,
        scale: f32,
        max_dimension: u32,
    ) -> Result<(usize, usize), FontLoadError> {
        let width = rect.width() * scale;
        let height = rect.height() * scale;
        if ![
            rect.min.x, rect.min.y, rect.max.x, rect.max.y, width, height,
        ]
        .iter()
        .all(|n| n.is_finite())
            || width < 0.0
            || height < 0.0
            || width > max_dimension as f32
            || height > max_dimension as f32
        {
            return Err(FontLoadError::AtlasDimensions);
        }
        Ok((width.round() as usize, height.round() as usize))
    }
    /// 整段测量结果准备完毕后才最终确定像素坐标。
    pub(crate) fn measured_pixel_quads(
        &mut self,
        measured: &MeasuredText,
        origin: Vec2,
    ) -> Result<Vec<(Rect, Vec2, Vec2)>, FontLoadError> {
        let size = Vec2::new(self.width as f32, self.height as f32);
        let cached = self.cached_measured_output(measured, PixelQuadPaintOutput { origin, size });
        match cached {
            Ok(Some(output)) => return Ok(output),
            Ok(None) => {}
            Err(error) => {
                self.record_error(error);
                return Err(error);
            }
        }
        self.prepare_measured_pixels(measured)?;
        let size = Vec2::new(self.width as f32, self.height as f32);
        let mut output = Vec::new();
        output
            .try_reserve_exact(measured.glyphs.len())
            .map_err(|_| FontLoadError::Allocation)?;
        for glyph in &measured.glyphs {
            let Some(rect) = glyph.paint_rect else {
                continue;
            };
            let info = &self.glyphs[&glyph.key];
            if info.size.x == 0.0 || info.size.y == 0.0 {
                continue;
            }
            output.push((
                Rect::from_min_max(rect.min + origin, rect.max + origin),
                Vec2::new(info.uv_min.x * size.x, info.uv_min.y * size.y),
                Vec2::new(info.uv_max.x * size.x, info.uv_max.y * size.y),
            ));
        }
        self.publish_measured_projection(measured);
        Ok(output)
    }

    /// 将保留布局解析为像素采样坐标。
    /// 调用者可平移几何而不丢失栅格来源；图集重置后按当前设备倍率重建引用字形。
    pub(crate) fn layout_pixel_uvs(
        &mut self,
        layout: &TextLayout,
    ) -> Result<Vec<(Vec2, Vec2)>, crate::renderer::StaleMeshError> {
        self.with_layout_pixel_uvs(layout, |view| view.collect())
    }

    /// 全部字体源与重建失败都发生在唯一的同步消费者调用前。
    pub(crate) fn with_layout_pixel_uvs<T>(
        &mut self,
        layout: &TextLayout,
        consume: impl for<'uv> FnOnce(LayoutPixelUvView<'uv>) -> T,
    ) -> Result<T, crate::renderer::StaleMeshError> {
        if self.last_error().is_some() {
            return Err(crate::renderer::StaleMeshError::FontAtlas);
        }
        if let Some(error) = layout.error {
            self.record_error(error);
            return Err(crate::renderer::StaleMeshError::FontAtlas);
        }
        if layout.version.identity != self.texture_version().identity {
            return Err(crate::renderer::StaleMeshError::FontAtlas);
        }
        let mut last_validated: Option<(FontId, uuid::Uuid, u32)> = None;
        for glyph in &layout.glyphs {
            let identity = (
                FontId(glyph.key.font_id),
                glyph.key.source,
                glyph.key.collection_index,
            );
            if last_validated == Some(identity) {
                continue;
            }
            if let Err(error) = self.validate_glyph_source(&glyph.key) {
                self.record_error(error);
                return Err(crate::renderer::StaleMeshError::FontAtlas);
            }
            last_validated = Some(identity);
        }
        if layout.version.content_epoch == self.texture_version().content_epoch {
            let (w, h) = layout.version.dimensions;
            let size = Vec2::new(w as f32, h as f32);
            return Ok(consume(LayoutPixelUvView::SameEpoch {
                glyphs: &layout.glyphs,
                size,
            }));
        }
        let keys = layout
            .glyphs
            .iter()
            .map(|glyph| {
                let instance = glyph
                    .key
                    .instance
                    .with_ppem(glyph.logical_px * self.scale_factor)
                    .map_err(backend_error)?;
                Ok(GlyphKey {
                    instance,
                    ..glyph.key.clone()
                })
            })
            .collect::<Result<Vec<_>, FontLoadError>>()
            .map_err(|error| {
                self.record_error(error);
                crate::renderer::StaleMeshError::FontAtlas
            })?;
        if let Err(error) = self.prepare_glyph_pixels(keys.iter().map(|key| Ok((key, None)))) {
            self.record_error(error);
            return Err(crate::renderer::StaleMeshError::FontAtlas);
        }
        let size = Vec2::new(self.width as f32, self.height as f32);
        let mut uvs = keys
            .iter()
            .map(|key| {
                let glyph = &self.glyphs[key];
                (
                    Vec2::new(glyph.uv_min.x * size.x, glyph.uv_min.y * size.y),
                    Vec2::new(glyph.uv_max.x * size.x, glyph.uv_max.y * size.y),
                )
            })
            .collect();
        drop(keys);
        Ok(consume(LayoutPixelUvView::Rebuilt {
            glyphs: &layout.glyphs,
            uvs: &mut uvs,
        }))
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
        self.measurement.set_scale(scale_factor);
        self.clear_glyph_cache();
        true
    }

    /// 读取逻辑像素到设备像素的栅格倍率。
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// 判断贴图是否有新增内容（需要重新上传到 GPU），并重置脏标记
    pub fn take_dirty(&mut self) -> bool {
        self.texture_state.take_dirty().is_some()
    }

    /// 取走当前累计像素脏矩形；多消费者宿主应使用带上传版本的入口防止漏传。
    pub fn take_dirty_region(&mut self) -> Option<TextureDirtyRegion> {
        self.texture_state.take_dirty()
    }

    /// 当前采样版本与像素版本，不依赖其他消费者进度。
    pub fn texture_version(&self) -> TextureVersion {
        self.texture_state.version()
    }

    /// 根据本消费者上次成功上传版本计算上传区域。
    /// 上传后保存当前版本；落后的消费者会得到完整区域。
    pub fn take_dirty_region_since(
        &mut self,
        uploaded: Option<TextureVersion>,
    ) -> Option<TextureDirtyRegion> {
        self.texture_state.take_since(uploaded)
    }

    fn check_glyph_dimensions(&self, width: usize, height: usize) -> Result<(), FontLoadError> {
        let pixels = width
            .checked_mul(height)
            .ok_or(FontLoadError::AtlasCapacity)?;
        if width >= self.limits.max_dimension as usize
            || height >= self.limits.max_dimension as usize
            || pixels > self.limits.max_bytes
        {
            return Err(FontLoadError::AtlasCapacity);
        }
        Ok(())
    }

    fn prepare_glyph_pixels<'a>(
        &mut self,
        requested: impl IntoIterator<
            Item = Result<(&'a GlyphKey, Option<(usize, usize)>), FontLoadError>,
        >,
    ) -> Result<(), FontLoadError> {
        if let Some(error) = self.last_error() {
            return Err(error);
        }
        let limits = BackendLimits::default();
        let mut pending: Vec<PendingGlyph> = Vec::new();
        let mut unique: HashMap<GlyphKey, usize> = HashMap::new();
        for request in requested {
            let (key, expected) = request?;
            self.validate_glyph_source(key)?;
            if let Some(info) = self.glyphs.get(key) {
                if expected.is_some_and(|size| info.size != Vec2::new(size.0 as f32, size.1 as f32))
                {
                    return Err(FontLoadError::AtlasDimensions);
                }
                continue;
            }
            if let Some(&at) = unique.get(key) {
                if pending[at].expected != expected {
                    return Err(FontLoadError::AtlasDimensions);
                }
                continue;
            }
            if pending.len() >= limits.glyphs {
                return Err(FontLoadError::AtlasCapacity);
            }
            if !key.instance.ppem().is_finite()
                || key.instance.ppem() > self.limits.max_dimension as f32
            {
                return Err(FontLoadError::AtlasCapacity);
            }
            pending
                .try_reserve(1)
                .map_err(|_| FontLoadError::Allocation)?;
            unique
                .try_reserve(1)
                .map_err(|_| FontLoadError::Allocation)?;
            unique.insert(key.clone(), pending.len());
            pending.push(PendingGlyph {
                key: key.clone(),
                expected,
            });
        }
        if pending.is_empty() {
            return Ok(());
        }
        // 整段完全命中缓存时，无需后端工作或退役作用域。
        let _retirement = self.manager.backend_scope();
        // 任何后端回调持有 FaceState 前，先取得全部租约。
        let mut groups: Vec<GlyphRasterGroup> = Vec::new();
        let mut by_instance = HashMap::new();
        for (token, item) in pending.iter().enumerate() {
            let identity = (
                item.key.source,
                item.key.collection_index,
                item.key.instance.clone(),
            );
            let at = if let Some(&at) = by_instance.get(&identity) {
                at
            } else {
                let face = self.manager.backend_face(FontId(item.key.font_id))?;
                if face.source_key() != item.key.source
                    || face.collection_index() != item.key.collection_index
                {
                    return Err(FontLoadError::Invalid(
                        "glyph backend face identity changed",
                    ));
                }
                groups
                    .try_reserve(1)
                    .map_err(|_| FontLoadError::Allocation)?;
                by_instance
                    .try_reserve(1)
                    .map_err(|_| FontLoadError::Allocation)?;
                let at = groups.len();
                by_instance.insert(identity, at);
                groups.push(GlyphRasterGroup {
                    face,
                    tokens: Vec::new(),
                });
                at
            };
            groups[at]
                .tokens
                .try_reserve(1)
                .map_err(|_| FontLoadError::Allocation)?;
            groups[at].tokens.push(token);
        }
        // 去重/分组查询表在回调中不再需要；
        // 其 key 副本与桶在源借用和栅格临时缓冲建立前释放。
        drop(unique);
        drop(by_instance);
        // 整段日志还负责在后续分组/来源失败时回滚此前成功的字体分组。
        // 这里不保留字形像素或轮廓路径。
        let mut target = AtlasRasterTarget {
            atlas: self,
            pending: &pending,
            journal: Vec::new(),
        };
        let checkpoint = target.checkpoint();
        let result = (|| {
            for group in &groups {
                let mut requests = Vec::new();
                requests
                    .try_reserve_exact(group.tokens.len())
                    .map_err(|_| FontLoadError::Allocation)?;
                for &token in &group.tokens {
                    let key = &pending[token].key;
                    requests.push(RasterBatchRequest {
                        token,
                        source: key.source,
                        collection_index: key.collection_index,
                        glyph: key.glyph_index as u32,
                        instance: &key.instance,
                    });
                }
                group
                    .face
                    .rasterize_batch(&requests, limits, true, &mut target)?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                target.journal.clear();
                Ok(())
            }
            Err(error) => {
                target.rollback_to(checkpoint);
                Err(error)
            }
        }
    }

    fn plan_glyph(&self, width: usize, height: usize) -> Result<GlyphPlacement, FontLoadError> {
        self.check_glyph_dimensions(width, height)?;
        if self.glyphs.len() >= self.limits.max_glyphs {
            return Err(FontLoadError::AtlasCapacity);
        }
        let width = u32::try_from(width).map_err(|_| FontLoadError::AtlasCapacity)?;
        let height = u32::try_from(height).map_err(|_| FontLoadError::AtlasCapacity)?;
        let mut x = self.cursor_x;
        let mut y = self.cursor_y;
        let mut row_height = self.row_height;
        if width == 0 || height == 0 {
            return Ok(GlyphPlacement {
                x,
                y,
                row_height,
                width,
                height,
                target_width: self.width,
                target_height: self.height,
            });
        }
        let target_width = self.width.max(
            width
                .checked_add(1)
                .ok_or(FontLoadError::AtlasCapacity)?
                .checked_next_power_of_two()
                .ok_or(FontLoadError::AtlasCapacity)?,
        );
        if x.checked_add(width)
            .is_none_or(|right| right >= target_width)
        {
            x = 0;
            y = y
                .checked_add(row_height)
                .ok_or(FontLoadError::AtlasCapacity)?;
            row_height = 0;
        }
        let required_height = y
            .checked_add(height)
            .and_then(|value| value.checked_add(1))
            .ok_or(FontLoadError::AtlasCapacity)?;
        let target_height = self.height.max(
            required_height
                .checked_next_power_of_two()
                .ok_or(FontLoadError::AtlasCapacity)?,
        );
        let bytes = (target_width as usize)
            .checked_mul(target_height as usize)
            .ok_or(FontLoadError::AtlasCapacity)?;
        if target_width > self.limits.max_dimension
            || target_height > self.limits.max_dimension
            || bytes > self.limits.max_bytes
        {
            return Err(FontLoadError::AtlasCapacity);
        }
        Ok(GlyphPlacement {
            x,
            y,
            row_height,
            width,
            height,
            target_width,
            target_height,
        })
    }

    #[cfg(test)]
    fn insert_glyph(
        &mut self,
        key: GlyphKey,
        metrics: &GlyphBitmapMetrics,
        bitmap: &[u8],
    ) -> Result<(), FontLoadError> {
        let placement = self.plan_glyph(metrics.width, metrics.height)?;
        self.commit_glyph(key, metrics, bitmap, placement)
    }

    fn commit_glyph(
        &mut self,
        key: GlyphKey,
        metrics: &GlyphBitmapMetrics,
        bitmap: &[u8],
        placement: GlyphPlacement,
    ) -> Result<(), FontLoadError> {
        let GlyphPlacement {
            x,
            y,
            row_height,
            width,
            height,
            target_width,
            target_height,
        } = placement;
        if metrics.width != width as usize
            || metrics.height != height as usize
            || bitmap.len()
                != metrics
                    .width
                    .checked_mul(metrics.height)
                    .ok_or(FontLoadError::AtlasCapacity)?
        {
            return Err(FontLoadError::AtlasDimensions);
        }
        if width == 0 || height == 0 {
            self.glyphs.insert(
                key,
                GlyphInfo {
                    uv_min: Vec2::ZERO,
                    uv_max: Vec2::ZERO,
                    size: Vec2::ZERO,
                },
            );
            return Ok(());
        }
        self.resize_atlas(target_width, target_height)?;
        for row in 0..height {
            let dst = ((y + row) * self.width + x) as usize;
            let src = (row * width) as usize;
            self.atlas[dst..dst + width as usize]
                .copy_from_slice(&bitmap[src..src + width as usize]);
        }
        self.glyphs.insert(
            key,
            GlyphInfo {
                uv_min: Vec2::new(x as f32 / self.width as f32, y as f32 / self.height as f32),
                uv_max: Vec2::new(
                    (x + width) as f32 / self.width as f32,
                    (y + height) as f32 / self.height as f32,
                ),
                size: Vec2::new(width as f32, height as f32),
            },
        );
        self.cursor_x = x + width + 1;
        self.cursor_y = y;
        self.row_height = row_height.max(height + 1);
        self.texture_state.write(TextureDirtyRegion {
            x,
            y,
            width,
            height,
        });
        Ok(())
    }

    /// 先准入再分配；失败不得重置或复用旧字形像素。
    fn resize_atlas(&mut self, width: u32, height: u32) -> Result<(), FontLoadError> {
        if (width, height) == (self.width, self.height) {
            return Ok(());
        }
        let bytes = (width as usize)
            .checked_mul(height as usize)
            .ok_or(FontLoadError::AtlasCapacity)?;
        if width > self.limits.max_dimension
            || height > self.limits.max_dimension
            || bytes > self.limits.max_bytes
        {
            return Err(FontLoadError::AtlasCapacity);
        }
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(bytes)
            .map_err(|_| FontLoadError::Allocation)?;
        pixels.resize(bytes, 0);
        for row in 0..self.height {
            let src = (row * self.width) as usize;
            let dst = (row * width) as usize;
            pixels[dst..dst + self.width as usize]
                .copy_from_slice(&self.atlas[src..src + self.width as usize]);
        }
        let scale = Vec2::new(
            self.width as f32 / width as f32,
            self.height as f32 / height as f32,
        );
        self.atlas = pixels;
        self.width = width;
        self.height = height;
        for glyph in self.glyphs.values_mut() {
            glyph.uv_min.x *= scale.x;
            glyph.uv_min.y *= scale.y;
            glyph.uv_max.x *= scale.x;
            glyph.uv_max.y *= scale.y;
        }
        self.texture_state
            .invalidate_coordinates(width, height, false);
        Ok(())
    }

    fn clear_glyph_cache(&mut self) {
        self.measurement
            .retire_projections(self.texture_version().identity);
        self.atlas.fill(0);
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.row_height = 0;
        self.glyphs.clear();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sampling_source_run_fixture() -> (FontAtlas, FontId, FontId) {
        let mut manager = FontManager::empty();
        manager.isolate_parsed_cache();
        // 使用新身份隔离后端统计，不共享 OnceLock 拥有者。
        let primary = manager
            .register_font("Run Primary", manager::test_font_bytes())
            .unwrap();
        let secondary = manager
            .register_font(
                "Run Secondary",
                include_bytes!("../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"),
            )
            .unwrap();
        (FontAtlas::with_manager(manager), primary, secondary)
    }

    fn sampling_source_run_layout(atlas: &mut FontAtlas, text: &str, face: FontId) -> TextLayout {
        let layout = atlas.layout_text_with_font(text, 18.0, Vec2::ZERO, None, face);
        assert_eq!(layout.error(), None);
        assert!(!layout.glyphs.is_empty());
        assert!(
            layout
                .glyphs
                .iter()
                .all(|glyph| glyph.key.font_id == face.0)
        );
        layout
    }

    fn sampling_source_run_rejects_without_publication(atlas: &mut FontAtlas, layout: &TextLayout) {
        let pixels = atlas.texture_data().to_vec();
        let version = atlas.texture_version();
        let before = atlas.manager.backend_cache_stats();
        let mut renderer = crate::Renderer::new(atlas, None);
        assert_eq!(
            renderer.draw_text_layout(layout, math::Color32::white()),
            Err(crate::renderer::StaleMeshError::FontAtlas)
        );
        assert!(renderer.into_mesh().glyphs.is_empty());
        assert_eq!(
            atlas.take_error(),
            Some(FontLoadError::Invalid(
                "retained glyph font source identity changed"
            ))
        );
        assert_eq!(atlas.texture_data(), pixels);
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.manager.backend_cache_stats(), before);
    }

    #[test]
    fn sampling_source_run_long_and_real_aba_keep_uvs_without_backend_work() {
        let (mut atlas, primary, secondary) = sampling_source_run_fixture();
        let single = sampling_source_run_layout(&mut atlas, "A", primary);
        let single_uvs = atlas.layout_pixel_uvs(&single).unwrap();
        let long = sampling_source_run_layout(&mut atlas, &"A".repeat(513), primary);
        let before = atlas.manager.backend_cache_stats();
        assert_eq!(
            atlas.layout_pixel_uvs(&long).unwrap(),
            vec![single_uvs[0]; 513]
        );
        assert_eq!(atlas.manager.backend_cache_stats(), before);

        // 三个真实公开布局提供来源有效的 A/B/A 分段。
        // 不伪造 key、实例、来源身份、变体或纹理版本。
        let a = sampling_source_run_layout(&mut atlas, "A", primary);
        let b = sampling_source_run_layout(&mut atlas, "B", secondary);
        let again = sampling_source_run_layout(&mut atlas, "C", primary);
        assert_eq!(a.version.dimensions, b.version.dimensions);
        assert_eq!(a.version.dimensions, again.version.dimensions);
        assert_eq!(a.version.content_epoch, again.version.content_epoch);
        let mut expected = atlas.layout_pixel_uvs(&a).unwrap();
        expected.extend(atlas.layout_pixel_uvs(&b).unwrap());
        expected.extend(atlas.layout_pixel_uvs(&again).unwrap());
        let mut aba = a;
        aba.glyphs.extend(b.glyphs);
        aba.glyphs.extend(again.glyphs);
        assert_eq!(aba.glyphs[0].key.font_id, aba.glyphs[2].key.font_id);
        assert_ne!(aba.glyphs[0].key.source, aba.glyphs[1].key.source);
        let before = atlas.manager.backend_cache_stats();
        assert_eq!(atlas.layout_pixel_uvs(&aba).unwrap(), expected);
        let mut renderer = crate::Renderer::new(&mut atlas, None);
        renderer
            .draw_text_layout(&aba, math::Color32::white())
            .unwrap();
        assert_eq!(renderer.into_mesh().glyphs.len(), 3);
        assert_eq!(atlas.manager.backend_cache_stats(), before);
    }

    #[test]
    fn sampling_source_run_late_uuid_ttc_and_unregistered_id_reject_the_whole_candidate() {
        let (mut atlas, primary, _) = sampling_source_run_fixture();
        let good = sampling_source_run_layout(&mut atlas, "AAA", primary);
        let mut bad_uuid = good.clone();
        bad_uuid.glyphs.last_mut().unwrap().key.source = uuid::Uuid::new_v4();
        let mut bad_ttc = good.clone();
        bad_ttc.glyphs.last_mut().unwrap().key.collection_index += 1;
        let mut bad_id = good.clone();
        bad_id.glyphs.last_mut().unwrap().key.font_id = u16::MAX;
        assert_eq!(bad_id.glyphs[0].key.source, bad_id.glyphs[2].key.source);
        assert_eq!(
            bad_id.glyphs[0].key.collection_index,
            bad_id.glyphs[2].key.collection_index
        );
        for malformed in [&bad_uuid, &bad_ttc, &bad_id] {
            sampling_source_run_rejects_without_publication(&mut atlas, malformed);
            assert!(atlas.layout_pixel_uvs(&good).is_ok());
        }
    }

    #[test]
    fn sampling_source_run_does_not_carry_success_across_catalog_replacement() {
        let (mut atlas, primary, _) = sampling_source_run_fixture();
        let retained = sampling_source_run_layout(&mut atlas, "AAA", primary);
        assert!(atlas.layout_pixel_uvs(&retained).is_ok());
        let mut replacement = FontManager::empty();
        replacement.isolate_parsed_cache();
        let replacement_id = replacement
            .register_font("Replacement", manager::test_font_bytes())
            .unwrap();
        assert_eq!(replacement_id, primary);
        assert_ne!(
            replacement.source_identity(replacement_id),
            Some(retained.glyphs[0].key.source)
        );
        *atlas.font_manager_mut() = replacement;
        sampling_source_run_rejects_without_publication(&mut atlas, &retained);
        let fresh = sampling_source_run_layout(&mut atlas, "AAA", replacement_id);
        assert!(atlas.layout_pixel_uvs(&fresh).is_ok());
    }

    #[test]
    fn sampling_source_run_late_failure_precedes_epoch_and_dpr_rebuild() {
        let (mut atlas, primary, _) = sampling_source_run_fixture();
        let retained = sampling_source_run_layout(&mut atlas, "AAA", primary);
        let mut malformed = retained.clone();
        malformed.glyphs.last_mut().unwrap().key.source = uuid::Uuid::new_v4();
        atlas.trim_glyph_cache();
        assert_ne!(
            retained.version.content_epoch,
            atlas.texture_version().content_epoch
        );
        sampling_source_run_rejects_without_publication(&mut atlas, &malformed);
        assert_eq!(atlas.layout_pixel_uvs(&retained).unwrap().len(), 3);
        assert!(atlas.set_scale_factor(2.0));
        sampling_source_run_rejects_without_publication(&mut atlas, &malformed);
        let actual = atlas.layout_pixel_uvs(&retained).unwrap();
        let fresh = sampling_source_run_layout(&mut atlas, "AAA", primary);
        assert_eq!(actual, atlas.layout_pixel_uvs(&fresh).unwrap());
    }

    #[test]
    fn sampling_source_run_preserves_error_layout_and_foreign_atlas_priority() {
        let (mut atlas, primary, _) = sampling_source_run_fixture();
        let good = sampling_source_run_layout(&mut atlas, "AAA", primary);
        let other = FontAtlas::with_manager(FontManager::empty());
        let mut foreign = good.clone();
        foreign.version.identity = other.texture_version().identity;
        foreign.glyphs.last_mut().unwrap().key.source = uuid::Uuid::new_v4();
        let before = atlas.manager.backend_cache_stats();
        assert_eq!(
            atlas.layout_pixel_uvs(&foreign),
            Err(crate::renderer::StaleMeshError::FontAtlas)
        );
        assert_eq!(atlas.take_error(), None);
        foreign.error = Some(FontLoadError::AtlasDimensions);
        assert!(atlas.layout_pixel_uvs(&foreign).is_err());
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
        atlas.record_error(FontLoadError::Allocation);
        assert!(atlas.layout_pixel_uvs(&foreign).is_err());
        assert_eq!(atlas.take_error(), Some(FontLoadError::Allocation));
        assert_eq!(atlas.manager.backend_cache_stats(), before);
        assert!(atlas.layout_pixel_uvs(&good).is_ok());
    }

    #[test]
    fn trailing_line_breaks_keep_f0_canonical_carets_without_duplicate_x_aliases() {
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        // 规范光标停点遵循固定 F0 构建器：可打印行在末尾终止符前停止；
        // 空硬换行行消耗终止符。
        for (text, expected_ends) in [
            ("", vec![]),
            ("\n", vec![1]),
            ("\r\n", vec![2]),
            ("trailing \n", vec![9]),
            ("trailing \r\n", vec![9]),
            ("A\n\n", vec![1, 3]),
            ("A\r\n\r\n", vec![1, 5]),
            ("A\n\n\n", vec![1, 3, 4]),
            ("\nA\n", vec![1, 2]),
        ] {
            let layout = atlas
                .try_layout_text_with_request_and_options(
                    text,
                    18.0,
                    Vec2::ZERO,
                    TextLayoutOptions::default(),
                    &FontRequest::default(),
                )
                .unwrap();
            let actual = layout
                .geometry
                .lines
                .iter()
                .map(|line| line.boundaries.last().unwrap().byte)
                .collect::<Vec<_>>();
            assert_eq!(actual, expected_ends, "text={text:?}");
            if text.is_empty() {
                assert_eq!(layout.bounds.size(), Vec2::ZERO);
                continue;
            }
            let canonical = *actual.last().unwrap();
            assert_eq!(
                layout.geometry.caret(text.len()),
                layout.geometry.caret(canonical)
            );
            let final_caret = layout.geometry.caret(text.len());
            assert_eq!(
                layout
                    .geometry
                    .hit_test(Vec2::new(final_caret.min.x, final_caret.min.y + 1.0)),
                canonical
            );
            for line in &layout.geometry.lines {
                for boundary in &line.boundaries {
                    assert!(text.is_char_boundary(boundary.byte));
                    let caret = layout.geometry.caret(boundary.byte);
                    assert_eq!(
                        layout
                            .geometry
                            .hit_test(Vec2::new(caret.min.x, caret.min.y + 1.0)),
                        boundary.byte,
                        "text={text:?}"
                    );
                }
            }
        }
        for text in ["trailing \n", "trailing \r\n"] {
            let layout = atlas.layout_text(text, 18.0, Vec2::ZERO, None);
            let marker = layout.geometry.selection(9, text.len());
            assert_eq!(marker.len(), 1);
            assert!(marker[0].width() >= 1.0);
        }
    }

    #[test]
    fn trailing_controls_remain_source_cursor_and_selection_bytes_even_when_caret_is_canonical() {
        use unicode_segmentation::UnicodeSegmentation;
        for text in ["\n", "\r\n", "A\n", "A\r\n", "A\n\n", "A\r\n\r\n"] {
            let mut editor = crate::TextInput::new();
            editor.set_multiline(true);
            editor.set_text(text);
            editor.set_cursor(text.len());
            assert_eq!(editor.cursor(), text.len());
            editor.update_interaction(crate::EventState {
                focus: true,
                text_edit: Some(crate::TextEditState {
                    move_left: 1,
                    ..Default::default()
                }),
                ..Default::default()
            });
            assert_eq!(
                editor.cursor(),
                text.grapheme_indices(true).last().unwrap().0
            );
            editor.update_interaction(crate::EventState {
                focus: true,
                text_edit: Some(crate::TextEditState {
                    select_all: true,
                    ..Default::default()
                }),
                ..Default::default()
            });
            assert_eq!(editor.cursor(), text.len());
            assert_eq!(editor.selection_range(), Some(0..text.len()));
            assert_eq!(editor.text(), text);
        }
    }

    #[test]
    fn malformed_measured_dimensions_reject_before_commit_and_remain_rejected_after_retry() {
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        let measured = atlas
            .try_measure_text_with_request_and_options(
                "A",
                18.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        let mut malformed = (*measured).clone();
        malformed.glyphs[0].paint_rect.as_mut().unwrap().max.x += 1.0;
        let pixels = atlas.texture_data().to_vec();
        let version = atlas.texture_version();
        for _ in 0..2 {
            assert_eq!(
                atlas
                    .prepare_measured_text(&malformed, Vec2::ZERO)
                    .unwrap_err(),
                FontLoadError::AtlasDimensions
            );
            assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
            assert_eq!(atlas.texture_data(), pixels);
            assert_eq!(atlas.texture_version(), version);
            assert_eq!(atlas.glyph_rasterizations(), 0);
            assert!(atlas.glyphs.is_empty());
        }
        atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        let pixels = atlas.texture_data().to_vec();
        let version = atlas.texture_version();
        let rasters = atlas.glyph_rasterizations();
        // 即使合法位图已缓存，也应用完全相同的校验。
        for _ in 0..2 {
            assert_eq!(
                atlas
                    .prepare_measured_text(&malformed, Vec2::ZERO)
                    .unwrap_err(),
                FontLoadError::AtlasDimensions
            );
            assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
            assert_eq!(atlas.texture_data(), pixels);
            assert_eq!(atlas.texture_version(), version);
            assert_eq!(atlas.glyph_rasterizations(), rasters);
        }
    }

    #[test]
    fn retained_layout_rejects_reused_font_id_after_manager_replacement_but_allows_append() {
        let mut original = FontManager::empty();
        let original_id = original
            .register_font("Primary", manager::test_font_bytes())
            .unwrap();
        let mut atlas = FontAtlas::with_manager(original);
        let old = atlas.layout_text_with_font("AB", 18.0, Vec2::ZERO, None, original_id);
        let mono = FontManager::new().candidate_source(FontId(2)).unwrap();
        mono.with_bytes(|bytes| atlas.font_manager_mut().register_font("Additional", bytes))
            .unwrap();
        assert!(atlas.layout_pixel_uvs(&old).is_ok());
        let mut replacement = FontManager::empty();
        let replacement_id = mono
            .with_bytes(|bytes| replacement.register_font("Primary", bytes))
            .unwrap();
        assert_eq!(replacement_id, original_id);
        *atlas.font_manager_mut() = replacement;
        let pixels = atlas.texture_data().to_vec();
        let version = atlas.texture_version();
        let rasters = atlas.glyph_rasterizations();
        for _ in 0..2 {
            assert_eq!(
                atlas.layout_pixel_uvs(&old),
                Err(crate::renderer::StaleMeshError::FontAtlas)
            );
            assert!(atlas.take_error().is_some());
            assert_eq!(atlas.texture_data(), pixels);
            assert_eq!(atlas.texture_version(), version);
            assert_eq!(atlas.glyph_rasterizations(), rasters);
        }
        let fresh = atlas.layout_text_with_font("AB", 18.0, Vec2::ZERO, None, replacement_id);
        assert_eq!(fresh.error(), None);
        assert!(!fresh.glyphs.is_empty());
    }

    #[test]
    fn logical_measurement_never_changes_pixels_and_paint_uses_the_same_geometry() {
        let mut manager = FontManager::new();
        manager.isolate_parsed_cache();
        let mut atlas = FontAtlas::with_manager(manager);
        atlas.take_dirty_region();
        let before = atlas.texture_version();
        let measured = atlas
            .try_measure_text_with_request_and_options(
                "Latin 中文 fi ffi e\u{301}",
                18.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        assert_eq!(atlas.glyph_rasterizations(), 0);
        assert_eq!(atlas.texture_version(), before);
        assert!(atlas.texture_data().iter().all(|p| *p == 0));
        assert_eq!(atlas.take_dirty_region(), None);
        let painted = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        assert!(std::sync::Arc::ptr_eq(
            &painted.geometry,
            &measured.geometry
        ));
        assert!(!painted.glyphs.is_empty());
        let rasters = atlas.glyph_rasterizations();
        let again = atlas
            .try_measure_text_with_request_and_options(
                "Latin 中文 fi ffi e\u{301}",
                18.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        assert!(std::sync::Arc::ptr_eq(&measured, &again));
        atlas
            .prepare_measured_text(&again, Vec2::new(5.0, 7.0))
            .unwrap();
        assert_eq!(atlas.glyph_rasterizations(), rasters);
    }

    #[test]
    fn cloned_logical_service_measures_while_renderer_exclusively_borrows_the_atlas() {
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        let service = atlas.measurement_service();
        let mut renderer = crate::Renderer::new(&mut atlas, None);
        let measured = service
            .try_measure_text_with_request_and_options(
                "Renderer 中文",
                16.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        renderer
            .draw_measured_text(&measured, Vec2::ZERO, math::Color32::white())
            .unwrap();
        assert!(!renderer.into_mesh().glyphs.is_empty());
    }

    #[test]
    fn pixel_trim_keeps_logical_layout_but_scale_and_catalog_retire_its_stamp() {
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        let options = TextLayoutOptions::default();
        let request = FontRequest::default();
        let first = atlas
            .try_measure_text_with_request_and_options("first", 16.0, options, &request)
            .unwrap();
        atlas.trim_glyph_cache();
        let after_trim = atlas
            .try_measure_text_with_request_and_options("first", 16.0, options, &request)
            .unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &after_trim));
        atlas.set_scale_factor(2.0);
        assert_ne!(atlas.measurement_stamp(), first.stamp);
        let service = atlas.measurement_service();
        atlas
            .font_manager_mut()
            .set_default_family(FontRole::Ui, FontFamilyList::monospace());
        assert!(
            service
                .try_measure_text_with_request_and_options("stale", 16.0, options, &request)
                .is_err()
        );
        assert!(atlas.take_error().is_some());
        let current = atlas
            .try_measure_text_with_request_and_options("first", 16.0, options, &request)
            .unwrap();
        assert_eq!(current.stamp, atlas.measurement_stamp());
        assert_ne!(current.stamp, first.stamp);
    }

    #[test]
    fn measurement_budget_failure_reaches_the_shared_host_error_latch_without_pixels() {
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        let service = atlas.measurement_service();
        let before = atlas.texture_version();
        assert_eq!(
            service
                .try_measure_text_with_request_and_options(
                    &"a".repeat(64 * 1024 + 1),
                    16.0,
                    TextLayoutOptions::default(),
                    &FontRequest::default()
                )
                .unwrap_err(),
            FontLoadError::AtlasCapacity
        );
        assert_eq!(atlas.last_error(), Some(FontLoadError::AtlasCapacity));
        assert_eq!(atlas.glyph_rasterizations(), 0);
        assert_eq!(atlas.texture_version(), before);
    }

    #[test]
    fn missing_cluster_keeps_replacement_geometry_and_does_not_retire_normal_text() {
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        let text = "A\u{10ffff}中";
        let measured = atlas
            .try_measure_text_with_request_and_options(
                text,
                18.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        assert!(measured.missing_clusters.contains(&(1..5)));
        assert!(measured.glyphs.iter().any(|glyph| glyph.missing));
        for byte in [0, 1, 5, text.len()] {
            let caret = measured.geometry.caret(byte);
            assert_eq!(
                measured
                    .geometry
                    .hit_test(Vec2::new(caret.min.x, caret.min.y + 1.0)),
                byte
            );
        }
        let layout = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        assert!(!layout.glyphs.is_empty());
        assert_eq!(atlas.last_error(), None);
    }

    #[test]
    fn unsupported_script_compatibility_remains_editable_and_is_not_a_host_failure() {
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        for text in ["Aمرحبا中", "Aनमस्ते中", "Aשלום中"] {
            let measured = atlas
                .try_measure_text_with_request_and_options(
                    text,
                    18.0,
                    TextLayoutOptions::default(),
                    &FontRequest::default(),
                )
                .unwrap();
            assert!(!measured.compatibility_clusters.is_empty());
            assert!(
                measured
                    .geometry
                    .lines
                    .iter()
                    .flat_map(|line| &line.boundaries)
                    .all(|boundary| text.is_char_boundary(boundary.byte))
            );
            atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
            assert_eq!(atlas.last_error(), None);
        }
    }

    #[test]
    fn stable_face_id_and_caret_geometry_survive_trim_and_dense_remapping() {
        let mut manager = FontManager::empty();
        manager.isolate_parsed_cache();
        manager
            .register_font("Unused", manager::test_font_bytes())
            .unwrap();
        let chosen = manager
            .register_font("Chosen", manager::test_font_bytes())
            .unwrap();
        let mut atlas = FontAtlas::with_manager(manager);
        let layout = atlas.layout_text_with_font("AB\né", 18.0, Vec2::ZERO, Some(100.0), chosen);
        assert_eq!(layout.error(), None);
        assert!(
            layout
                .glyphs
                .iter()
                .all(|glyph| glyph.key.font_id == chosen.0)
        );
        let before = atlas.layout_pixel_uvs(&layout).unwrap();
        let caret = layout.geometry.caret(1);
        assert_eq!(layout.geometry.hit_test(caret.min), 1);
        atlas.trim_glyph_cache();
        atlas.manager.trim_unused_backend_faces();
        let after = atlas.layout_pixel_uvs(&layout).unwrap();
        assert_eq!(before, after);
        assert_eq!(layout.geometry.caret(1), caret);
        let fresh = atlas.layout_text_with_font("AB\né", 18.0, Vec2::ZERO, Some(100.0), chosen);
        assert_eq!(fresh.bounds, layout.bounds);
        assert_eq!(fresh.geometry.caret(1), caret);
    }

    #[test]
    fn glyph_capacity_failure_is_explicit_and_preserves_existing_sampling() {
        let mut manager = FontManager::new();
        manager.isolate_parsed_cache();
        let mut atlas = FontAtlas::with_manager(manager);
        let good = atlas.layout_text("A", 18.0, Vec2::ZERO, None);
        let pixels = atlas.texture_data().to_vec();
        let version = atlas.texture_version();
        let before = atlas.layout_pixel_uvs(&good).unwrap();
        let rasterizations = atlas.glyph_rasterizations();

        atlas
            .set_limits(FontAtlasLimits {
                max_glyphs: 1,
                ..atlas.limits()
            })
            .unwrap();
        let bad = atlas.layout_text("B", 18.0, Vec2::ZERO, None);
        assert_eq!(bad.error(), Some(FontLoadError::AtlasCapacity));
        assert_eq!(atlas.glyph_rasterizations(), rasterizations);
        let failed_stats = atlas.manager.backend_cache_stats();
        // 候选帧失败后，即使另一请求需要大 CJK 字体，
        // 也在覆盖查询、解析或栅格化前退役。
        let repeated = atlas.layout_text("中文", 64.0, Vec2::ZERO, None);
        assert_eq!(repeated.error(), Some(FontLoadError::AtlasCapacity));
        assert_eq!(atlas.glyph_rasterizations(), rasterizations);
        assert_eq!(atlas.manager.backend_cache_stats(), failed_stats);
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasCapacity));
        assert!(atlas.layout_pixel_uvs(&bad).is_err());
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasCapacity));
        assert_eq!(atlas.texture_data(), pixels);
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.layout_pixel_uvs(&good).unwrap(), before);
    }

    #[test]
    fn full_last_row_rejects_placement_before_raster_and_preserves_old_pixels() {
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        let good = atlas.layout_text("A", 18.0, Vec2::ZERO, None);
        atlas
            .set_limits(FontAtlasLimits {
                max_dimension: 512,
                max_bytes: 512 * 512,
                ..atlas.limits()
            })
            .unwrap();
        // 模拟底部/右侧已满的 shelf，避免栅格化数千个无关字形。
        // 换行需要的下一档图集高度无法准入。
        atlas.cursor_x = 511;
        atlas.cursor_y = 511;
        atlas.row_height = 20;
        let pixels = atlas.texture_data().to_vec();
        let version = atlas.texture_version();
        let count = atlas.glyph_rasterizations();
        let old_uv = atlas.layout_pixel_uvs(&good).unwrap();
        let result = atlas.layout_text("B", 18.0, Vec2::ZERO, None);
        assert_eq!(result.error(), Some(FontLoadError::AtlasCapacity));
        assert_eq!(atlas.glyph_rasterizations(), count);
        assert_eq!(
            (atlas.cursor_x, atlas.cursor_y, atlas.row_height),
            (511, 511, 20)
        );
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.texture_data(), pixels);
        atlas.take_error();
        assert_eq!(atlas.layout_pixel_uvs(&good).unwrap(), old_uv);
    }

    #[test]
    fn oversized_glyph_fails_before_raster_allocation_and_limit_changes_are_atomic() {
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        let before = atlas.texture_dimensions();
        let result = atlas.try_layout_text_with_request_and_options(
            "A",
            f32::MAX,
            Vec2::ZERO,
            TextLayoutOptions::default(),
            &FontRequest::default(),
        );
        assert!(matches!(result, Err(FontLoadError::AtlasCapacity)));
        assert_eq!(atlas.texture_dimensions(), before);
        let limits = atlas.limits();
        assert_eq!(
            atlas.set_limits(FontAtlasLimits {
                max_bytes: 1,
                ..limits
            }),
            Err(FontLoadError::AtlasCapacity)
        );
        assert_eq!(atlas.limits(), limits);
        assert_eq!(atlas.texture_dimensions(), before);
    }

    #[test]
    fn malformed_bitmap_and_glyph_count_do_not_partially_publish_atlas_entries() {
        let mut atlas = FontAtlas::with_manager(FontManager::empty());
        let key = GlyphKey {
            font_id: 0,
            source: uuid::Uuid::nil(),
            collection_index: 0,
            glyph_index: 1,
            instance: InstanceKey::new(16.0, &[], true).unwrap(),
        };
        let metrics = GlyphBitmapMetrics {
            width: 3,
            height: 2,
            ..Default::default()
        };
        assert_eq!(
            atlas.insert_glyph(key, &metrics, &[0; 5]),
            Err(FontLoadError::AtlasDimensions)
        );
        assert!(atlas.glyphs.is_empty());
        assert_eq!(atlas.cursor_x, 0);
        assert_eq!(atlas.cursor_y, 0);
    }

    #[test]
    fn raster_result_must_match_the_admitted_dimensions_before_pixel_commit() {
        let mut atlas = FontAtlas::with_manager(FontManager::empty());
        let key = GlyphKey {
            font_id: 0,
            source: uuid::Uuid::nil(),
            collection_index: 0,
            glyph_index: 1,
            instance: InstanceKey::new(16.0, &[], true).unwrap(),
        };
        let placement = atlas.plan_glyph(3, 2).unwrap();
        let returned = GlyphBitmapMetrics {
            width: 4,
            height: 2,
            ..Default::default()
        };
        let pixels = atlas.texture_data().to_vec();
        let version = atlas.texture_version();
        assert_eq!(
            atlas.commit_glyph(key, &returned, &[0; 8], placement),
            Err(FontLoadError::AtlasDimensions)
        );
        assert!(atlas.glyphs.is_empty());
        assert_eq!(atlas.texture_data(), pixels);
        assert_eq!(atlas.texture_version(), version);
        assert_eq!((atlas.cursor_x, atlas.cursor_y), (0, 0));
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
        assert!(atlas.text_layout_cache_memory().0 <= TEXT_LAYOUT_CACHE_BYTES);
        assert!(atlas.text_layout_cache_memory().1 <= TEXT_LAYOUT_CACHE_GLYPHS);
        for i in 0..40 {
            atlas.layout_text(
                &format!("{i}{}", "a".repeat(10_000)),
                14.0,
                Vec2::ZERO,
                None,
            );
        }
        assert!(atlas.text_layout_cache_memory().0 <= TEXT_LAYOUT_CACHE_BYTES);
        assert!(atlas.text_layout_cache_memory().1 <= TEXT_LAYOUT_CACHE_GLYPHS);
        atlas.set_scale_factor(2.0);
        assert_eq!(atlas.text_layout_cache_memory(), (0, 0));
    }

    #[test]
    fn glyph_positions_keep_single_bearing_and_origin_translation() {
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

        // hint 后的墨迹边界可能在不同物理 ppem 下分别舍入。
        // 因此 2x 时累计逻辑宽度差最多为每个可见字形半个逻辑像素，跨后备段也成立。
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

#[cfg(test)]
mod working_set_f3_tests {
    use super::*;

    fn isolated() -> FontAtlas {
        let mut manager = FontManager::new();
        manager.isolate_parsed_cache();
        FontAtlas::with_manager(manager)
    }
    fn measure(atlas: &mut FontAtlas, text: &str) -> std::sync::Arc<MeasuredText> {
        atlas
            .try_measure_text_with_request_and_options(
                text,
                26.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap()
    }
    fn glyph_pixels(atlas: &FontAtlas, info: &GlyphInfo) -> Vec<u8> {
        let x = (info.uv_min.x * atlas.width as f32).round() as u32;
        let y = (info.uv_min.y * atlas.height as f32).round() as u32;
        let mut pixels = Vec::new();
        for row in y..y + info.size.y as u32 {
            let start = (row * atlas.width + x) as usize;
            pixels.extend_from_slice(&atlas.atlas[start..start + info.size.x as usize]);
        }
        pixels
    }
    #[test]
    fn cached_measure_and_paint_do_not_enter_backend_retirement_scopes() {
        let mut atlas = isolated();
        let measured = measure(&mut atlas, "ABBA");
        let first = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        let outer = atlas.manager.backend_scope();
        let before = atlas.manager.backend_cache_stats();
        let version = atlas.texture_version();
        let again = measure(&mut atlas, "ABBA");
        assert!(std::sync::Arc::ptr_eq(&measured, &again));
        let origin = Vec2::new(5.0, 7.0);
        let painted = atlas.prepare_measured_text(&again, origin).unwrap();
        let quads = atlas.measured_pixel_quads(&again, origin).unwrap();
        // 嵌套退役作用域 Drop 会在外层作用域仍活动时请求延后清理；
        // 逻辑命中和像素命中都不应触发它。
        let after = atlas.manager.backend_cache_stats();
        assert_eq!(after.auto_sweeps_deferred, before.auto_sweeps_deferred);
        assert_eq!(after.source_accesses, before.source_accesses);
        assert_eq!(after.raster_batches, before.raster_batches);
        assert_eq!(atlas.manager.backend_residency().active_scopes, 1);
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(painted.glyphs.len(), first.glyphs.len());
        assert_eq!(quads.len(), first.glyphs.len());
        for ((old, new), (rect, uv_min, uv_max)) in
            first.glyphs.iter().zip(&painted.glyphs).zip(quads)
        {
            assert_eq!(new.rect.min, old.rect.min + origin);
            assert_eq!(new.rect.max, old.rect.max + origin);
            assert_eq!(new.uv_min, old.uv_min);
            assert_eq!(new.uv_max, old.uv_max);
            assert_eq!(rect, new.rect);
            assert_eq!(
                uv_min,
                Vec2::new(
                    new.uv_min.x * atlas.width as f32,
                    new.uv_min.y * atlas.height as f32
                )
            );
            assert_eq!(
                uv_max,
                Vec2::new(
                    new.uv_max.x * atlas.width as f32,
                    new.uv_max.y * atlas.height as f32
                )
            );
        }
        drop(outer);
        assert_eq!(atlas.manager.backend_residency().active_scopes, 0);
    }
    #[test]
    fn cached_output_rejects_a_late_invalid_source_or_dimension_without_pixel_work() {
        let mut atlas = isolated();
        let measured = measure(&mut atlas, "AB");
        atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        let pixels = atlas.atlas.clone();
        let version = atlas.texture_version();
        let before = atlas.manager.backend_cache_stats();
        let mut bad_size = (*measured).clone();
        bad_size
            .glyphs
            .last_mut()
            .unwrap()
            .paint_rect
            .as_mut()
            .unwrap()
            .max
            .x += 1.0;
        assert_eq!(
            atlas
                .prepare_measured_text(&bad_size, Vec2::ZERO)
                .unwrap_err(),
            FontLoadError::AtlasDimensions
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
        assert_eq!(
            atlas
                .measured_pixel_quads(&bad_size, Vec2::ZERO)
                .unwrap_err(),
            FontLoadError::AtlasDimensions
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
        let mut bad_source = (*measured).clone();
        bad_source.glyphs.last_mut().unwrap().key.source = uuid::Uuid::new_v4();
        assert_eq!(
            atlas
                .prepare_measured_text(&bad_source, Vec2::ZERO)
                .unwrap_err(),
            FontLoadError::Invalid("retained glyph font source identity changed")
        );
        assert_eq!(
            atlas.take_error(),
            Some(FontLoadError::Invalid(
                "retained glyph font source identity changed"
            ))
        );
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.atlas, pixels);
        let after = atlas.manager.backend_cache_stats();
        assert_eq!(after.source_accesses, before.source_accesses);
        assert_eq!(after.raster_batches, before.raster_batches);
        atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    }
    #[test]
    fn mixed_hit_and_miss_rebuilds_output_after_growth_and_batches_only_missing_keys() {
        let mut atlas = isolated();
        let old = atlas.layout_text("A", 26.0, Vec2::ZERO, None);
        let old_uvs = atlas.layout_pixel_uvs(&old).unwrap();
        let measured = measure(&mut atlas, "ABBA");
        let before = atlas.manager.backend_cache_stats();
        let old_height = atlas.height;
        // 在下边缘准入 B，强制扩容并重归一化旧 key 的 UV。
        atlas.cursor_x = atlas.width - 1;
        atlas.cursor_y = atlas.height - 1;
        atlas.row_height = 0;
        let painted = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        let after = atlas.manager.backend_cache_stats();
        assert!(atlas.height > old_height);
        assert_eq!(
            after.raster_batch_requests - before.raster_batch_requests,
            1
        );
        assert_eq!(after.raster_batches - before.raster_batches, 1);
        for glyph in &painted.glyphs {
            let current = &atlas.glyphs[&glyph.key];
            assert_eq!(glyph.uv_min, current.uv_min);
            assert_eq!(glyph.uv_max, current.uv_max);
        }
        assert_eq!(atlas.layout_pixel_uvs(&old).unwrap(), old_uvs);
        assert_eq!(atlas.memory_stats().live_raster_journal_bytes, 0);
    }
    #[test]
    fn batch_paint_and_retained_rebuild_use_one_source_scope_and_identical_r8() {
        let mut atlas = isolated();
        let measured = measure(&mut atlas, "ABCDE");
        let before = atlas.manager.backend_cache_stats();
        let retained = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        let after = atlas.manager.backend_cache_stats();
        assert_eq!(after.source_accesses - before.source_accesses, 1);
        assert_eq!(after.raster_batches - before.raster_batches, 1);
        assert_eq!(
            after.raster_batch_requests - before.raster_batch_requests,
            5
        );
        for glyph in &measured.glyphs {
            if glyph.paint_rect.is_none() {
                continue;
            }
            let face = atlas
                .manager
                .backend_face(FontId(glyph.key.font_id))
                .unwrap();
            let outline = face
                .outline(
                    glyph.key.glyph_index as u32,
                    &glyph.key.instance,
                    BackendLimits::default(),
                )
                .unwrap();
            let single = face
                .rasterize(&outline, BackendLimits::default(), true)
                .unwrap();
            assert_eq!(
                glyph_pixels(&atlas, &atlas.glyphs[&glyph.key]),
                single.alpha
            );
        }
        atlas.trim_glyph_cache();
        let before = atlas.manager.backend_cache_stats();
        let pixels = atlas.layout_pixel_uvs(&retained).unwrap();
        assert_eq!(pixels.len(), retained.glyphs.len());
        let after = atlas.manager.backend_cache_stats();
        assert_eq!(after.source_accesses - before.source_accesses, 1);
        assert_eq!(
            after.raster_batch_requests - before.raster_batch_requests,
            5
        );
        assert_eq!(atlas.memory_stats().live_raster_journal_bytes, 0);
        assert!(atlas.memory_stats().raster_journal_peak_bytes > 0);
    }
    #[test]
    fn later_admission_error_rolls_back_earlier_keys_pixels_and_allocator() {
        let mut atlas = isolated();
        let old = atlas.layout_text("A", 26.0, Vec2::ZERO, None);
        let old_key = old.glyphs[0].key.clone();
        let old_pixels = atlas.atlas.clone();
        let allocator = (atlas.cursor_x, atlas.cursor_y, atlas.row_height);
        let before = atlas.texture_version();
        let measured = measure(&mut atlas, "BC");
        let mut bad = (*measured).clone();
        bad.glyphs[1].paint_rect.as_mut().unwrap().max.x += 1.0;
        let rasters = atlas.glyph_rasterizations;
        for attempt in 1..=2 {
            assert_eq!(
                atlas.prepare_measured_text(&bad, Vec2::ZERO).unwrap_err(),
                FontLoadError::AtlasDimensions
            );
            assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
            assert_eq!(atlas.glyphs.len(), 1);
            assert!(atlas.glyphs.contains_key(&old_key));
            assert_eq!(atlas.atlas, old_pixels);
            assert_eq!(
                (atlas.cursor_x, atlas.cursor_y, atlas.row_height),
                allocator
            );
            assert_eq!(atlas.glyph_rasterizations, rasters + attempt);
            assert!(atlas.texture_version().revision > before.revision);
            assert_eq!(atlas.texture_version().content_epoch, before.content_epoch);
        }
        atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        assert!(atlas.layout_pixel_uvs(&old).is_ok());
    }
    #[test]
    fn later_face_admission_failure_also_rolls_back_earlier_successful_face_group() {
        let mut atlas = isolated();
        let old = atlas.layout_text("A", 26.0, Vec2::ZERO, None);
        let original_pixels = atlas.atlas.clone();
        let allocator = (atlas.cursor_x, atlas.cursor_y, atlas.row_height);
        let service = atlas.measurement_service();
        let inter = service
            .try_measure_text_with_chain("B", 26.0, TextLayoutOptions::default(), &[FontId(0)])
            .unwrap();
        let mono = service
            .try_measure_text_with_chain("C", 26.0, TextLayoutOptions::default(), &[FontId(2)])
            .unwrap();
        let first = &inter.glyphs[0];
        let second = &mono.glyphs[0];
        assert_ne!(first.key.source, second.key.source);
        let good = atlas
            .measured_glyph_dimensions(first.paint_rect.unwrap())
            .unwrap();
        let (width, height) = atlas
            .measured_glyph_dimensions(second.paint_rect.unwrap())
            .unwrap();
        let rasters = atlas.glyph_rasterizations;
        assert_eq!(
            atlas.prepare_glyph_pixels([
                Ok((&first.key, Some(good))),
                Ok((&second.key, Some((width + 1, height))))
            ]),
            Err(FontLoadError::AtlasDimensions)
        );
        assert_eq!(atlas.glyph_rasterizations, rasters + 1);
        assert_eq!(atlas.glyphs.len(), old.glyphs.len());
        assert_eq!(atlas.atlas, original_pixels);
        assert_eq!(
            (atlas.cursor_x, atlas.cursor_y, atlas.row_height),
            allocator
        );
        assert_eq!(atlas.manager.backend_residency().active_scopes, 0);
    }

    #[test]
    fn explicit_pixel_trim_releases_glyph_capacity_without_retiring_logical_layout() {
        let mut atlas = isolated();
        let measured = measure(&mut atlas, "A");
        let source = atlas.manager.candidate_source(FontId(0)).unwrap();
        for glyph in 0..2048 {
            let key = GlyphKey {
                font_id: 0,
                source: source.key,
                collection_index: source.collection_index,
                glyph_index: glyph,
                instance: InstanceKey::new(26.0, &[], true).unwrap(),
            };
            atlas
                .insert_glyph(
                    key,
                    &GlyphBitmapMetrics {
                        width: 1,
                        height: 1,
                    },
                    &[255],
                )
                .unwrap();
        }
        assert!(atlas.glyphs.capacity() >= 2048);
        atlas.trim_glyph_cache();
        assert_eq!(atlas.glyphs.capacity(), 0);
        assert_eq!(atlas.memory_stats().glyph_entries, 0);
        assert!(atlas.atlas.iter().all(|pixel| *pixel == 0));
        assert!(std::sync::Arc::ptr_eq(&measured, &measure(&mut atlas, "A")));
    }
    #[test]
    fn logical_retirement_drops_the_single_sparse_cache_payload_without_stamp_change() {
        let mut atlas = isolated();
        let measured = measure(&mut atlas, "A");
        let stamp = measured.stamp;
        let weak = std::sync::Arc::downgrade(&measured);
        drop(measured);
        let before = atlas.texture_version();
        assert_eq!(atlas.logical_measurement_residency().entries, 1);
        assert!(atlas.logical_measurement_residency().sparse);
        assert_eq!(
            atlas
                .logical_measurement_residency()
                .opaque_bookkeeping_bytes,
            None
        );
        atlas.trim_text_layout_cache();
        assert!(weak.upgrade().is_none());
        assert_eq!(atlas.text_layout_cache_memory(), (0, 0));
        assert_eq!(atlas.logical_measurement_residency().entries, 0);
        assert_eq!(atlas.measurement_stamp(), stamp);
        assert_eq!(atlas.texture_version(), before);
        assert_eq!(measure(&mut atlas, "A").stamp, stamp);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "independent Native gate; artifact-root TMPDIR required; appends only to a private mapped font copy"]
    fn source_post_stamp_failure_rolls_back_real_atlas_growth_and_retains_old_sampling() {
        use std::io::Write;
        struct AppendOnLast<'a, 'b> {
            inner: &'a mut AtlasRasterTarget<'b>,
            path: &'a std::path::Path,
            total: usize,
            committed: usize,
        }
        impl RasterBatchTarget for AppendOnLast<'_, '_> {
            type Admission = GlyphPlacement;
            type Checkpoint = AtlasGlyphCheckpoint;
            type Error = FontLoadError;
            fn backend_error(error: backend::BackendError) -> Self::Error {
                backend_error(error)
            }
            fn begin(
                &mut self,
                requests: &[RasterBatchRequest<'_>],
            ) -> Result<Self::Checkpoint, Self::Error> {
                self.inner.begin(requests)
            }
            fn admit(
                &mut self,
                request: &RasterBatchRequest<'_>,
                paint: Option<Bounds>,
            ) -> Result<Self::Admission, Self::Error> {
                self.inner.admit(request, paint)
            }
            fn commit(
                &mut self,
                request: &RasterBatchRequest<'_>,
                admission: Self::Admission,
                bitmap: RasterGlyph,
            ) -> Result<(), Self::Error> {
                self.inner.commit(request, admission, bitmap)?;
                self.committed += 1;
                if self.committed == self.total {
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(self.path)
                        .unwrap()
                        .write_all(&[0])
                        .unwrap();
                }
                Ok(())
            }
            fn finish(&mut self, checkpoint: Self::Checkpoint) {
                self.inner.finish(checkpoint)
            }
            fn rollback(
                &mut self,
                checkpoint: Self::Checkpoint,
                requests: &[RasterBatchRequest<'_>],
            ) {
                self.inner.rollback(checkpoint, requests)
            }
        }
        let fixture = FontSourceRecoveryFixture::new("f3-real-atlas-post-stamp");
        let mut atlas = FontAtlas::with_manager(fixture.manager.clone());
        let old = atlas.layout_text_with_font("A", 26.0, Vec2::ZERO, None, fixture.fallback);
        assert!(old.error().is_none());
        let old_key = old.glyphs[0].key.clone();
        let old_info = atlas.glyphs[&old_key].clone();
        let old_pixels = glyph_pixels(&atlas, &old_info);
        let old_texture = atlas.texture_version();
        // 强制真实新位置扩容，保持旧 glyph0 不变。
        atlas.cursor_x = 0;
        atlas.cursor_y = atlas.height - 1;
        atlas.row_height = 0;
        let allocator = (atlas.cursor_x, atlas.cursor_y, atlas.row_height);
        let measured = atlas
            .measurement_service()
            .try_measure_text_with_chain(
                "BC",
                26.0,
                TextLayoutOptions::default(),
                &[fixture.primary],
            )
            .unwrap();
        let pending: Vec<_> = measured
            .glyphs
            .iter()
            .filter(|glyph| glyph.paint_rect.is_some())
            .map(|glyph| PendingGlyph {
                key: glyph.key.clone(),
                expected: None,
            })
            .collect();
        assert_eq!(pending.len(), 2);
        let requests: Vec<_> = pending
            .iter()
            .enumerate()
            .map(|(token, item)| RasterBatchRequest {
                token,
                source: item.key.source,
                collection_index: item.key.collection_index,
                glyph: item.key.glyph_index as u32,
                instance: &item.key.instance,
            })
            .collect();
        let rasters = atlas.glyph_rasterizations;
        let projection_before = atlas
            .logical_measurement_residency()
            .paint_projection_entries;
        let error = {
            let _retirement = atlas.manager.backend_scope();
            let face = atlas.manager.backend_face(fixture.primary).unwrap();
            let mut target = AtlasRasterTarget {
                atlas: &mut atlas,
                pending: &pending,
                journal: Vec::new(),
            };
            let outer = target.checkpoint();
            let mut mutate = AppendOnLast {
                inner: &mut target,
                path: fixture.primary_file_path(),
                total: 2,
                committed: 0,
            };
            let result =
                face.rasterize_batch(&requests, BackendLimits::default(), true, &mut mutate);
            assert_eq!(mutate.committed, 2);
            let error = result.unwrap_err();
            target.rollback_to(outer);
            error
        };
        assert!(matches!(error, FontLoadError::Invalid(_)));
        assert_eq!(atlas.manager.backend_residency().active_scopes, 0);
        atlas.record_error(error);
        atlas.publish_measured_projection(&measured);
        assert_eq!(
            atlas
                .logical_measurement_residency()
                .paint_projection_entries,
            projection_before
        );
        assert!(atlas.layout_pixel_uvs(&old).is_err());
        assert_eq!(atlas.take_error(), Some(error));
        assert_eq!(atlas.glyph_rasterizations, rasters + 2);
        assert_eq!(
            (atlas.cursor_x, atlas.cursor_y, atlas.row_height),
            allocator
        );
        assert_eq!(atlas.glyphs.len(), 1);
        assert!(atlas.glyphs.contains_key(&old_key));
        assert_eq!(glyph_pixels(&atlas, &atlas.glyphs[&old_key]), old_pixels);
        assert!(atlas.height > old_texture.dimensions.1);
        assert!(atlas.texture_version().revision > old_texture.revision);
        assert!(atlas.texture_version().generation >= old_texture.generation);
        assert_eq!(
            atlas.texture_version().content_epoch,
            old_texture.content_epoch
        );
        let resolved = atlas.layout_pixel_uvs(&old).unwrap();
        assert_eq!(
            resolved[0].0,
            Vec2::new(
                old_info.uv_min.x * old_texture.dimensions.0 as f32,
                old_info.uv_min.y * old_texture.dimensions.1 as f32
            )
        );
        for row in allocator.1..atlas.height {
            assert!(
                atlas.atlas[(row * atlas.width) as usize..((row + 1) * atlas.width) as usize]
                    .iter()
                    .all(|pixel| *pixel == 0)
            );
        }
        let mut fresh = FontAtlas::with_manager(fixture.reloaded_manager());
        let retry = fresh.layout_text("BC", 26.0, Vec2::ZERO, None);
        assert!(retry.error().is_none());
        assert!(!retry.glyphs.is_empty());
        assert_ne!(
            fresh.manager.source_identity(FontId(0)),
            Some(fixture.primary_source)
        );
    }
}

#[cfg(test)]
mod uv_streaming_tests {
    use super::*;
    use crate::Renderer;
    use cell_graphics::{GlyphQuad, UiMeshBuilder};
    use math::Color32;

    fn atlas() -> FontAtlas {
        let mut manager = FontManager::new();
        manager.isolate_parsed_cache();
        FontAtlas::with_manager(manager)
    }
    fn stream_pixels(
        atlas: &mut FontAtlas,
        layout: &TextLayout,
        same_epoch: bool,
    ) -> Vec<(Vec2, Vec2)> {
        atlas
            .with_layout_pixel_uvs(layout, |view| {
                assert_eq!(
                    matches!(&view, LayoutPixelUvView::SameEpoch { .. }),
                    same_epoch
                );
                let mut output = Vec::new();
                view.for_each(|glyph, uv_min, uv_max| {
                    assert_eq!(glyph.rect, layout.glyphs[output.len()].rect);
                    output.push((uv_min, uv_max));
                });
                output
            })
            .unwrap()
    }
    #[test]
    fn all_retained_identity_and_error_gates_precede_the_stream_consumer() {
        let mut atlas = atlas();
        let good = atlas.layout_text("AB", 18.0, Vec2::ZERO, None);
        assert_eq!(good.glyphs.len(), 2);
        for change in 0..3 {
            let mut bad = good.clone();
            let tail = bad.glyphs.last_mut().unwrap();
            match change {
                0 => tail.key.source = uuid::Uuid::new_v4(),
                1 => tail.key.collection_index += 1,
                _ => tail.key.font_id = u16::MAX,
            }
            let mut entered = false;
            assert!(
                atlas
                    .with_layout_pixel_uvs(&bad, |_| entered = true)
                    .is_err()
            );
            assert!(!entered);
            assert_eq!(
                atlas.take_error(),
                Some(FontLoadError::Invalid(
                    "retained glyph font source identity changed"
                ))
            );
        }
        let mut empty_foreign = good.clone();
        empty_foreign.glyphs.clear();
        empty_foreign.version.identity = uuid::Uuid::new_v4();
        assert!(
            atlas
                .with_layout_pixel_uvs(&empty_foreign, |_| panic!("foreign empty layout consumed"))
                .is_err()
        );
        assert_eq!(atlas.last_error(), None); // 仅外来身份不锁存错误
        let mut bad = empty_foreign;
        bad.error = Some(FontLoadError::AtlasCapacity);
        atlas.record_error(FontLoadError::Allocation);
        assert!(
            atlas
                .with_layout_pixel_uvs(&bad, |_| panic!("latched layout consumed"))
                .is_err()
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::Allocation));
        assert!(
            atlas
                .with_layout_pixel_uvs(&bad, |_| panic!("layout.error consumed"))
                .is_err()
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasCapacity));
        let empty = atlas.layout_text("", 18.0, Vec2::ZERO, None);
        assert!(stream_pixels(&mut atlas, &empty, true).is_empty());
        assert_eq!(
            stream_pixels(&mut atlas, &good, true),
            atlas.layout_pixel_uvs(&good).unwrap()
        );
    }
    #[test]
    fn streamed_public_rects_and_uvs_match_collect_and_final_sampling_after_growth() {
        let mut atlas = atlas();
        let mut layout = atlas.layout_text("AB", 18.0, Vec2::ZERO, None);
        layout.glyphs.reverse();
        layout.glyphs.push(layout.glyphs[0].clone());
        for glyph in &mut layout.glyphs {
            glyph.rect.min = glyph.rect.min * 1.5 + Vec2::new(4.0, 6.0);
            glyph.rect.max = glyph.rect.max * 1.5 + Vec2::new(4.0, 6.0);
            glyph.uv_min += Vec2::splat(1.0 / layout.version.dimensions.0 as f32);
            glyph.uv_max += Vec2::splat(1.0 / layout.version.dimensions.0 as f32);
        }
        let pixels = atlas.layout_pixel_uvs(&layout).unwrap();
        atlas.resize_atlas(512, 1024).unwrap();
        assert_eq!(
            atlas.texture_version().content_epoch,
            layout.version.content_epoch
        );
        assert_ne!(
            atlas.texture_version().dimensions,
            layout.version.dimensions
        );
        assert_eq!(stream_pixels(&mut atlas, &layout, true), pixels);
        assert_eq!(atlas.layout_pixel_uvs(&layout).unwrap(), pixels);
        // 先提交旧布局，再由后续字形触发另一轮扩容。
        atlas.cursor_x = atlas.width - 1;
        atlas.cursor_y = atlas.height - 1;
        atlas.row_height = 1;
        let color = Color32::white();
        let clip = Rect::from_min_max(Vec2::ZERO, Vec2::splat(2000.0));
        let mut expected = UiMeshBuilder::new();
        for (glyph, &(uv_min, uv_max)) in layout.glyphs.iter().zip(&pixels) {
            expected.add_glyph(GlyphQuad {
                min: glyph.rect.min,
                max: glyph.rect.max,
                uv_min,
                uv_max,
                color,
                clip_min: clip.min,
                clip_max: clip.max,
            });
        }
        let mut renderer = Renderer::new(&mut atlas, None);
        renderer.push_clip(clip);
        renderer.draw_text_layout(&layout, color).unwrap();
        let later = renderer.draw_text(Vec2::new(2.0, 3.0), "Z", color, 40.0, None);
        assert_eq!(later.error(), None);
        assert!(later.version.dimensions.1 > 1024);
        let final_version = later.version;
        for glyph in &later.glyphs {
            expected.add_glyph(GlyphQuad {
                min: glyph.rect.min,
                max: glyph.rect.max,
                uv_min: Vec2::new(
                    glyph.uv_min.x * final_version.dimensions.0 as f32,
                    glyph.uv_min.y * final_version.dimensions.1 as f32,
                ),
                uv_max: Vec2::new(
                    glyph.uv_max.x * final_version.dimensions.0 as f32,
                    glyph.uv_max.y * final_version.dimensions.1 as f32,
                ),
                color,
                clip_min: clip.min,
                clip_max: clip.max,
            });
        }
        let actual = renderer.into_mesh();
        let mut expected = expected.finish();
        for glyph in &mut expected.glyphs {
            glyph.uv_min.x *= 1.0 / final_version.dimensions.0 as f32;
            glyph.uv_min.y *= 1.0 / final_version.dimensions.1 as f32;
            glyph.uv_max.x *= 1.0 / final_version.dimensions.0 as f32;
            glyph.uv_max.y *= 1.0 / final_version.dimensions.1 as f32;
        }
        assert_eq!(actual.glyphs, expected.glyphs);
        assert_eq!(actual.draw_ranges, expected.draw_ranges);
        assert_eq!(actual.font_mapping, Some(final_version.mapping()));
    }
    #[test]
    fn epoch_rebuild_finishes_keys_and_all_pixels_before_any_stream_output() {
        let mut atlas = atlas();
        let old = atlas.layout_text("AB", 18.0, Vec2::ZERO, None);
        let limits = atlas.limits();
        atlas.trim_glyph_cache();
        atlas
            .set_limits(FontAtlasLimits {
                max_glyphs: 1,
                ..limits
            })
            .unwrap();
        let mut entered = false;
        assert!(
            atlas
                .with_layout_pixel_uvs(&old, |_| entered = true)
                .is_err()
        );
        assert!(!entered);
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasCapacity));
        assert!(atlas.glyphs.is_empty());
        atlas.set_limits(limits).unwrap();
        let streamed = stream_pixels(&mut atlas, &old, false);
        assert_eq!(streamed, atlas.layout_pixel_uvs(&old).unwrap());
        assert_eq!(streamed.len(), old.glyphs.len());
        atlas.set_scale_factor(2.0);
        let scaled = stream_pixels(&mut atlas, &old, false);
        assert_eq!(scaled, atlas.layout_pixel_uvs(&old).unwrap());
        atlas.trim_glyph_cache();
        let mut bad_instance = old.clone();
        bad_instance.glyphs.last_mut().unwrap().logical_px = f32::NAN;
        let mut entered = false;
        assert!(
            atlas
                .with_layout_pixel_uvs(&bad_instance, |_| entered = true)
                .is_err()
        );
        assert!(!entered);
        assert!(atlas.take_error().is_some());
        assert!(atlas.glyphs.is_empty());
    }
}
