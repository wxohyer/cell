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

use backend::{BackendFace, BackendLimits, InstanceKey};
pub use cache::{BackendCacheStats, FontCacheStats};
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use manager::FontSourceRecoveryFixture;
pub(crate) use manager::MATH_FAMILY;
pub use manager::{
    FontDatabase, FontFamily, FontFamilyList, FontManager, FontRegistrationReport, FontRequest,
    FontResolution, FontResolutionStatus, FontRole, FontSourceKind, FontStyle, FontWeight,
};
#[cfg(test)]
pub(crate) use measurement::MeasuredSourceDiagnostic;
pub(crate) use measurement::{LogicalMeasurementService, MeasuredText, MeasurementStamp};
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
    /// Origin-independent line and grapheme geometry shared by editing consumers.
    pub geometry: std::sync::Arc<TextGeometry>,
    pub origin: Vec2,
    pub bounds: Rect,
    pub glyphs: Vec<TextGlyph>,
    version: TextureVersion,
    error: Option<FontLoadError>,
}

impl TextLayout {
    /// A failed compatibility layout must never be submitted as valid empty text geometry.
    pub fn error(&self) -> Option<FontLoadError> {
        self.error
    }
}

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

#[derive(Clone, Copy, Default)]
struct GlyphBitmapMetrics {
    width: usize,
    height: usize,
}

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
    #[error("font glyph atlas capacity exceeded")]
    AtlasCapacity,
    #[error("font glyph atlas dimensions or limits are invalid")]
    AtlasDimensions,
    #[error("font preparation allocation failed")]
    Allocation,
}

/// 字体图集：负责字形栅格化、贴图管理以及文本布局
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

    /// Builds an atlas around an application-configured font manager.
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
        }
    }

    pub fn limits(&self) -> FontAtlasLimits {
        self.limits
    }

    /// Tighten host/device limits without discarding existing live sampling coordinates.
    /// A failed request leaves both limits and atlas content unchanged.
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
        self.limits = limits;
        Ok(())
    }

    /// Diagnostic latch for the host's all-or-nothing frame failure path.
    /// Taking it does not make a failed TextLayout valid.
    pub fn take_error(&mut self) -> Option<FontLoadError> {
        self.measurement.take_error()
    }
    pub fn last_error(&self) -> Option<FontLoadError> {
        self.measurement.last_error()
    }
    pub fn glyph_rasterizations(&self) -> u64 {
        self.glyph_rasterizations
    }
    pub(crate) fn record_error(&self, error: FontLoadError) {
        self.measurement.record_error(error);
    }

    /// Explicit idle/retirement action. Previously retained layouts rebuild under a new epoch.
    pub fn trim_glyph_cache(&mut self) {
        self.clear_glyph_cache();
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
    }

    pub fn font_manager(&self) -> &FontManager {
        &self.manager
    }

    pub fn font_manager_mut(&mut self) -> &mut FontManager {
        self.metrics_revision = self.metrics_revision.wrapping_add(1);
        self.clear_glyph_cache();
        self.measurement.invalidate_catalog(self.metrics_revision);
        &mut self.manager
    }

    pub(crate) fn formula_metrics_stamp(&self) -> (uuid::Uuid, u64, u32) {
        (
            self.texture_version().identity,
            self.metrics_revision,
            self.scale_factor.to_bits(),
        )
    }

    pub(crate) fn formula_text_supported(&self, text: &str, request: &FontRequest) -> bool {
        match self.manager.try_formula_text_supported(text, request) {
            Ok(supported) => supported,
            Err(error) => {
                self.record_error(error);
                false
            }
        }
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

    pub(crate) fn measurement_service(&mut self) -> LogicalMeasurementService {
        self.measurement.sync_catalog(&self.manager);
        self.measurement.clone()
    }
    pub(crate) fn measurement_stamp(&self) -> MeasurementStamp {
        self.measurement.measurement_stamp()
    }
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
    /// Measure styled text without preparing bitmap pixels or mutating the atlas texture.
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
    pub fn text_layout_cache_stats(&self) -> (u64, u64, usize) {
        self.measurement.cache_stats()
    }
    pub fn text_layout_cache_memory(&self) -> (usize, usize) {
        self.measurement.cache_memory()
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
        // Forced-font compatibility callers already resolved their exact fallback chain.
        let measured = self
            .measurement_service()
            .try_measure_text_with_chain(text, font_size, options, chain)?;
        self.prepare_measured_text(&measured, origin)
    }
    pub(crate) fn prepare_measured_text(
        &mut self,
        measured: &MeasuredText,
        origin: Vec2,
    ) -> Result<TextLayout, FontLoadError> {
        self.prepare_measured_pixels(measured)?;
        let mut glyphs = Vec::new();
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
        Ok(TextLayout {
            geometry: measured.geometry.clone(),
            origin,
            bounds: Rect::from_min_max(measured.bounds.min + origin, measured.bounds.max + origin),
            glyphs,
            version: self.texture_version(),
            error: None,
        })
    }
    fn prepare_measured_pixels(&mut self, measured: &MeasuredText) -> Result<(), FontLoadError> {
        let result = (|| {
            if let Some(error) = self.last_error() {
                return Err(error);
            }
            if measured.stamp != self.measurement_stamp() {
                return Err(FontLoadError::Invalid("measured text stamp is stale"));
            }
            let _retirement = self.manager.backend_scope();
            let mut leases = HashMap::new();
            for glyph in &measured.glyphs {
                let Some(rect) = glyph.paint_rect else {
                    continue;
                };
                self.validate_glyph_source(&glyph.key)?;
                let expected = self.measured_glyph_dimensions(rect)?;
                if let Some(info) = self.glyphs.get(&glyph.key) {
                    if info.size != Vec2::new(expected.0 as f32, expected.1 as f32) {
                        return Err(FontLoadError::AtlasDimensions);
                    }
                    continue;
                }
                if !leases.contains_key(&glyph.key.font_id) {
                    leases.insert(
                        glyph.key.font_id,
                        self.manager.backend_face(FontId(glyph.key.font_id))?,
                    );
                }
                self.rasterize_glyph(
                    glyph.key.clone(),
                    &leases[&glyph.key.font_id],
                    Some(expected),
                )?;
            }
            Ok(())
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
        let width = rect.width() * self.scale_factor;
        let height = rect.height() * self.scale_factor;
        if ![
            rect.min.x, rect.min.y, rect.max.x, rect.max.y, width, height,
        ]
        .iter()
        .all(|n| n.is_finite())
            || width < 0.0
            || height < 0.0
            || width > self.limits.max_dimension as f32
            || height > self.limits.max_dimension as f32
        {
            return Err(FontLoadError::AtlasDimensions);
        }
        Ok((width.round() as usize, height.round() as usize))
    }
    /// Pixel coordinates are finalized after the whole measured run was prepared.
    pub(crate) fn measured_pixel_quads(
        &mut self,
        measured: &MeasuredText,
        origin: Vec2,
    ) -> Result<Vec<(Rect, Vec2, Vec2)>, FontLoadError> {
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
        Ok(output)
    }

    /// Resolve retained layouts into pixel sampling coordinates. Geometry can
    /// be translated by callers without losing raster provenance. After a reset
    /// regenerate the referenced glyphs at the current device scale.
    pub(crate) fn layout_pixel_uvs(
        &mut self,
        layout: &TextLayout,
    ) -> Result<Vec<(Vec2, Vec2)>, crate::renderer::StaleMeshError> {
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
        for glyph in &layout.glyphs {
            if let Err(error) = self.validate_glyph_source(&glyph.key) {
                self.record_error(error);
                return Err(crate::renderer::StaleMeshError::FontAtlas);
            }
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
        let _retirement = self.manager.backend_scope();
        let mut leases = HashMap::new();
        for key in &keys {
            if !self.glyphs.contains_key(key) {
                let result = (|| -> Result<(), FontLoadError> {
                    if !leases.contains_key(&key.font_id) {
                        leases.insert(key.font_id, self.manager.backend_face(FontId(key.font_id))?);
                    }
                    self.rasterize_glyph(key.clone(), &leases[&key.font_id], None)
                })();
                if let Err(error) = result {
                    self.record_error(error);
                    return Err(crate::renderer::StaleMeshError::FontAtlas);
                }
            }
        }
        let size = Vec2::new(self.width as f32, self.height as f32);
        Ok(keys
            .iter()
            .map(|key| {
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
        self.measurement.set_scale(scale_factor);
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

    fn rasterize_glyph(
        &mut self,
        key: GlyphKey,
        font: &BackendFace,
        expected: Option<(usize, usize)>,
    ) -> Result<(), FontLoadError> {
        if let Some(error) = self.last_error() {
            return Err(error);
        }
        if self.glyphs.len() >= self.limits.max_glyphs {
            return Err(FontLoadError::AtlasCapacity);
        }
        self.validate_glyph_source(&key)?;
        if font.source_key() != key.source || font.collection_index() != key.collection_index {
            return Err(FontLoadError::Invalid(
                "glyph backend face identity changed",
            ));
        }
        let px = key.instance.ppem();
        if !px.is_finite() || px > self.limits.max_dimension as f32 {
            return Err(FontLoadError::AtlasCapacity);
        }
        let limits = BackendLimits::default();
        let outline = font
            .outline(key.glyph_index as u32, &key.instance, limits)
            .map_err(backend_error)?;
        let (width, height) = outline
            .paint
            .map(|b| ((b.right - b.left) as usize, (b.bottom - b.top) as usize))
            .unwrap_or((0, 0));
        if expected.is_some_and(|expected| expected != (width, height)) {
            return Err(FontLoadError::AtlasDimensions);
        }
        // Admit texture dimensions/capacity before any RGBA bitmap is allocated.
        let placement = self.plan_glyph(width, height)?;
        let bitmap = font
            .rasterize(&outline, limits, true)
            .map_err(backend_error)?;
        self.glyph_rasterizations = self.glyph_rasterizations.saturating_add(1);
        self.commit_glyph(
            key,
            &GlyphBitmapMetrics {
                width: bitmap.width as usize,
                height: bitmap.height as usize,
            },
            &bitmap.alpha,
            placement,
        )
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

    /// Admission precedes allocation; failure never resets or reuses old glyph pixels.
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

    #[test]
    fn trailing_line_breaks_keep_f0_canonical_carets_without_duplicate_x_aliases() {
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        // Canonical stops follow the frozen F0 builder: printable lines stop
        // before a final terminator; empty hard-break lines consume it.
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
        // The exact same validation also applies when a legitimate bitmap is already cached.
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
        atlas.manager.trim_unused_parsed_fonts();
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
        // Even a different request that would need the large CJK face is retired before
        // coverage, parsing or rasterization in this failed candidate frame.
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
        // Simulate a full shelf at the bottom/right boundary without rasterizing thousands
        // of irrelevant glyphs. A wrap requires an inadmissible next atlas height.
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

        // Hinted ink bounds may round differently at each physical ppem. At 2x the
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
