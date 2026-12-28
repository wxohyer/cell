//! 共享逻辑布局权威，不分配位图、纹理或图集。
//! 成功绘制可在原 LRU 条目附加一个有界采样投影；不可变逻辑结果只拥有弱定位器，
//! 不拥有采样载荷。
//!
//! Scene 在借用图集创建 Renderer 前保留服务副本，
//! 绘制中的控件测量无需再次借用图集，也不会悄然选择另一字体目录。

use super::{
    FontAtlasLimits, FontId, FontLoadError, FontManager, FontRequest, GlyphKey,
    TEXT_LAYOUT_CACHE_BYTES, TEXT_LAYOUT_CACHE_CAPACITY, TEXT_LAYOUT_CACHE_GLYPHS, TextGeometry,
    TextLayoutKey, TextLayoutOptions,
    backend::{BackendError, BackendLimits, Bounds},
    layout::{self, LayoutOptions},
};
use math::{Rect, Vec2};
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

pub(super) type SharedFontError = Arc<Mutex<Option<FontLoadError>>>;

/// 上下文身份、目录代次与精确 hint 墨迹使用的物理倍率。
/// 像素裁减/扩容不改变该戳。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MeasurementStamp {
    context: uuid::Uuid,
    catalog_revision: u64,
    scale_bits: u32,
    backend_configuration: u32,
}

/// 逻辑测量阶段的单字形结果，拥有来源 key 与墨迹/绘制矩形，不包含位图或 UV。
#[derive(Clone, Debug)]
#[doc(hidden)]
pub struct MeasuredGlyph {
    #[cfg_attr(not(feature = "math-formula"), allow(dead_code))]
    pub ink_rect: Option<Rect>,
    pub paint_rect: Option<Rect>,
    #[cfg_attr(not(any(test, feature = "math-formula")), allow(dead_code))]
    pub missing: bool,
    pub(super) key: GlyphKey,
    pub(super) logical_px: f32,
}

/// 与原点无关的几何，由唯一逻辑 LRU 及其消费者保留。
/// 有意不含 UV 或像素图集版本，也不是公开 TextLayout。
#[derive(Clone, Debug)]
#[doc(hidden)]
pub struct MeasuredText {
    pub geometry: Arc<TextGeometry>,
    pub bounds: Rect,
    pub stamp: MeasurementStamp,
    pub glyphs: Vec<MeasuredGlyph>,
    pub missing_clusters: Vec<Range<usize>>,
    pub compatibility_clusters: Vec<Range<usize>>,
    pub source_diagnostics: Vec<MeasuredSourceDiagnostic>,
    cache_locator: Option<MeasurementLocator>,
}
/// 回指原 LRU 条目的弱能力，不拥有绘制数据。
#[derive(Clone, Debug)]
struct MeasurementLocator {
    key: Weak<TextLayoutKey>,
    serial: u64,
}
/// 采样投影复用条件：测量戳、图集身份、内容代次和准入限制必须同时匹配。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PaintQualification {
    pub stamp: MeasurementStamp,
    pub atlas: uuid::Uuid,
    pub content_epoch: u64,
    pub limits: FontAtlasLimits,
}
/// 逻辑字形索引及其图集像素坐标，不拥有几何或像素。
#[derive(Clone, Copy, Debug)]
pub(super) struct PaintSample {
    pub glyph: usize,
    pub pixel_min: Vec2,
    pub pixel_max: Vec2,
}
/// 投影引用的管理器 FontId 与不可变来源身份，用于复用前重新校验。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PaintSource {
    pub font: FontId,
    pub source: uuid::Uuid,
    pub collection_index: u32,
}
/// 现有逻辑条目的可选载荷，不复制几何/key/位图。
pub(super) struct PaintProjection {
    pub qualification: PaintQualification,
    pub samples: Vec<PaintSample>,
    pub sources: Vec<PaintSource>,
    /// 内联槽元数据，在逻辑准入时按 size_of<CachedMeasurement> 计费。
    /// 仅实际输出的采样参与此证明。
    pub all_sample_coordinates_empty: bool,
}
impl PaintProjection {
    pub(super) fn include_sample_coordinates(all_empty: &mut bool, key: &GlyphKey) {
        *all_empty = *all_empty && key.instance.coordinates_bytes() == 0;
    }
    fn checked_payload_bytes(samples_capacity: usize, sources_capacity: usize) -> Option<usize> {
        samples_capacity
            .checked_mul(std::mem::size_of::<PaintSample>())?
            .checked_add(sources_capacity.checked_mul(std::mem::size_of::<PaintSource>())?)
    }
    pub(super) fn payload_bytes(&self) -> Option<usize> {
        Self::checked_payload_bytes(self.samples.capacity(), self.sources.capacity())
    }
}
/// 字段级保护器，保留 FontAtlas 现有字段移动/结构更新 API。
/// 不拥有图集或服务强引用，只通知仍存活的服务退役投影。
pub(super) struct PaintProjectionOwner {
    state: Weak<Mutex<State>>,
    atlas: uuid::Uuid,
}
impl Drop for PaintProjectionOwner {
    fn drop(&mut self) {
        if let Some(state) = self.state.upgrade() {
            lock(&state).retire_projections(self.atlas);
        }
    }
}
/// 测量期间遇到的具体字体来源错误；保留诊断以阻止暂时失败结果被永久复用。
#[derive(Clone, Debug)]
#[allow(dead_code)] // 保留完整来源错误诊断供调试输出与测试检查
#[doc(hidden)]
pub struct MeasuredSourceDiagnostic {
    pub font: FontId,
    pub source: uuid::Uuid,
    pub error: FontLoadError,
}
impl MeasuredText {
    /// 成功后备可用于当前候选，但来源暂不可用时，
    /// 即使文本和目录戳相同，下次仍须重新考虑它。
    #[doc(hidden)]
    pub fn is_reusable(&self) -> bool {
        self.source_diagnostics.is_empty()
    }
    fn checked_heap_bytes(&self, include_coordinate_owners: bool) -> Option<usize> {
        let coordinates = self.glyphs.iter().try_fold(0usize, |bytes, glyph| {
            let next = if include_coordinate_owners {
                glyph.key.instance.coordinates_conservative_bytes()?
            } else {
                glyph.key.instance.coordinates_bytes()
            };
            bytes.checked_add(next)
        })?;
        self.geometry
            .heap_bytes()
            .checked_add(
                self.glyphs
                    .capacity()
                    .checked_mul(std::mem::size_of::<MeasuredGlyph>())?,
            )?
            .checked_add(coordinates)?
            .checked_add(
                self.missing_clusters
                    .capacity()
                    .checked_mul(std::mem::size_of::<Range<usize>>())?,
            )?
            .checked_add(
                self.compatibility_clusters
                    .capacity()
                    .checked_mul(std::mem::size_of::<Range<usize>>())?,
            )?
            .checked_add(
                self.source_diagnostics
                    .capacity()
                    .checked_mul(std::mem::size_of::<MeasuredSourceDiagnostic>())?,
            )
    }
    /// 可访问向量载荷容量，按坐标引用重复计数；
    /// 与原字段一样，不含新增共享坐标拥有者块。
    #[cfg(test)]
    pub fn heap_bytes(&self) -> usize {
        self.checked_heap_bytes(false).unwrap_or(usize::MAX)
    }
    fn coordinate_owner_conservative_bytes(&self) -> Option<usize> {
        self.glyphs.iter().try_fold(0usize, |bytes, glyph| {
            bytes.checked_add(glyph.key.instance.coordinates_conservative_bytes()?)
        })
    }
    fn checked_conservative_bytes(&self) -> Option<usize> {
        std::mem::size_of::<Self>()
            .checked_add(std::mem::size_of::<TextGeometry>())?
            .checked_add(4 * std::mem::size_of::<usize>())?
            .checked_add(self.checked_heap_bytes(true)?)
    }
    /// 每个消费者按引用保守计入完整共享载荷和坐标拥有者块，
    /// 不把 Arc 简化为固定大小。
    #[cfg(any(test, feature = "math-formula"))]
    pub fn conservative_bytes(&self) -> usize {
        self.checked_conservative_bytes().unwrap_or(usize::MAX)
    }
}

/// 唯一逻辑 LRU 的预算账本。
/// 锁定版本 crate 的公开 API 不暴露内部映射桶/节点。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LogicalMeasurementResidency {
    pub entries: usize,
    pub accounted_entry_bytes: usize,
    /// accounted_entry_bytes 的子集：每字形引用计入坐标载荷和共享拥有者块；
    /// 不是去重物理堆，也不是额外预算。
    pub coordinate_owner_conservative_bytes: usize,
    pub glyphs: usize,
    pub entry_limit: usize,
    pub byte_limit: usize,
    pub sparse: bool,
    pub opaque_bookkeeping_bytes: Option<usize>,
    /// 已计入 accounted_entry_bytes，不是另一份独立缓存预算。
    pub paint_projection_entries: usize,
    pub paint_projection_samples: usize,
    pub paint_projection_payload_bytes: usize,
}

/// Scene、控件测量和图集共享的逻辑布局服务句柄。
/// 唯一锁内状态拥有目录快照与有界 LRU；共享错误锁存向宿主传播整候选失败。
#[derive(Clone)]
#[doc(hidden)]
pub struct LogicalMeasurementService {
    state: Arc<Mutex<State>>,
    error: SharedFontError,
}

/// 作者无字体校验作用域的固定分配与每次empty测量分配投影。
/// 只读sizeof/align；不创建服务、不加载字体、不访问全局缓存或改变Drop。
/// 不承诺共享BackendFaceCache::retire_idle的work费用。
pub fn author_validation_empty_font_allocation() -> Option<(u64, u64)> {
    use std::mem::{align_of, size_of};
    fn arc<T>() -> Option<u64> {
        (size_of::<T>() as u64)
            .checked_add(2 * size_of::<usize>() as u64)?
            .checked_add(align_of::<T>().saturating_sub(1) as u64)?
            .checked_add(32)
    }
    // lru0.18.4 sparse无HashMap桶，但construct仍分配两个LruEntry哨兵Box。
    // 私有节点=MaybeUninit<Key>+MaybeUninit<Value>+prev/next，逐字段并加对齐余量。
    let node_align = align_of::<Arc<TextLayoutKey>>()
        .max(align_of::<CachedMeasurement>())
        .max(align_of::<usize>());
    let sigil = (size_of::<Arc<TextLayoutKey>>() as u64)
        .checked_add(size_of::<CachedMeasurement>() as u64)?
        .checked_add(2 * size_of::<usize>() as u64)?
        .checked_add(4 * node_align as u64)?
        .checked_add(32)?;
    let fixed = arc::<Mutex<State>>()?
        .checked_add(arc::<Mutex<Option<FontLoadError>>>()?)?
        // FontManager.empty:3个system_ui Vec(各2枚)、2个mono Vec(各1枚)，没有Named String。
        .checked_add(8 * size_of::<super::FontFamily>() as u64 + 5 * 32)?
        .checked_add(2 * sigil)?
        // 保守支付shared BackendFaceCache首次Arc；默认State的BTreeMap为空。
        .checked_add(arc::<super::cache::BackendFaceCache>()?)?;
    // empty manager在TextLayoutKey/LRU插入之前早退，只有这两个空Arc，没有glyph Vec。
    let measured = arc::<MeasuredText>()?.checked_add(arc::<TextGeometry>()?)?;
    Some((fixed, measured))
}
/// 逻辑测量服务的唯一可变状态，串行维护目录戳、LRU 与字形/字节预算。
struct State {
    manager: FontManager,
    stamp: MeasurementStamp,
    catalog_stale: bool,
    layouts: lru::LruCache<crate::SharedTextLayoutKey, CachedMeasurement>,
    bytes: usize,
    glyphs: usize,
    hits: u64,
    misses: u64,
    max_bytes: usize,
    next_serial: u64,
}
/// 唯一逻辑 LRU 的条目，拥有共享逻辑结果、预算计费和可选采样投影。
/// serial 与弱 key 定位器联合阻止旧外部结果复活已退役槽。
struct CachedMeasurement {
    single_line_fit_px: Option<f32>,
    value: Arc<MeasuredText>,
    bytes: usize,
    glyphs: usize,
    serial: u64,
    projection: Option<PaintProjection>,
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl LogicalMeasurementService {
    pub(super) fn new(manager: FontManager, identity: uuid::Uuid, error: SharedFontError) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                manager,
                stamp: MeasurementStamp {
                    context: identity,
                    catalog_revision: 0,
                    scale_bits: 1.0f32.to_bits(),
                    // 固定 F2 kern/liga/mark 与严格 hint 灰度；
                    // CVT 索引错误及内置等宽字体的 LOOPCALL 超限允许单字形无指令重画。
                    backend_configuration: 3,
                },
                catalog_stale: false,
                layouts: lru::LruCache::sparse(
                    const { std::num::NonZeroUsize::new(TEXT_LAYOUT_CACHE_CAPACITY).unwrap() },
                ),
                bytes: 0,
                glyphs: 0,
                hits: 0,
                misses: 0,
                max_bytes: TEXT_LAYOUT_CACHE_BYTES,
                next_serial: 1,
            })),
            error,
        }
    }
    /// 测量、选项与编辑共用一个默认服务，不创建默认 FontAtlas。
    pub fn platform_default() -> Self {
        static DEFAULT: OnceLock<LogicalMeasurementService> = OnceLock::new();
        DEFAULT
            .get_or_init(|| {
                let service = Self::new(
                    FontManager::platform_default(),
                    uuid::Uuid::new_v4(),
                    Default::default(),
                );
                lock(&service.state).max_bytes = 2 * 1024 * 1024;
                service
            })
            .clone()
    }
    /// 作者校验进入已有无字体作用域，不使用像素资源。
    pub fn empty() -> Self {
        Self::new(
            FontManager::empty(),
            uuid::Uuid::new_v4(),
            Default::default(),
        )
    }
    pub fn measurement_stamp(&self) -> MeasurementStamp {
        lock(&self.state).stamp
    }
    #[cfg(any(test, feature = "math-formula", feature = "test-support"))]
    pub fn is_empty(&self) -> bool {
        lock(&self.state).manager.database().is_empty()
    }
    #[cfg(feature = "math-formula")]
    pub fn scale_factor(&self) -> f32 {
        f32::from_bits(lock(&self.state).stamp.scale_bits)
    }
    pub fn last_error(&self) -> Option<FontLoadError> {
        *lock(&self.error)
    }
    pub fn take_error(&self) -> Option<FontLoadError> {
        lock(&self.error).take()
    }
    /// 公式内容校验使用与原子测量相同的目录快照；
    /// 过期来源错误仍可通过共享错误锁存区分。
    #[cfg(feature = "math-formula")]
    pub fn formula_text_supported(&self, text: &str, request: &FontRequest) -> bool {
        let state = lock(&self.state);
        if state.catalog_stale {
            drop(state);
            self.record_error(FontLoadError::Invalid(
                "font measurement catalog snapshot is stale",
            ));
            return false;
        }
        let result = state.manager.try_formula_text_supported(text, request);
        drop(state);
        match result {
            Ok(supported) => supported,
            Err(error) => {
                self.record_error(error);
                false
            }
        }
    }
    pub fn record_error(&self, error: FontLoadError) {
        let mut pending = lock(&self.error);
        if pending.is_none() {
            *pending = Some(error);
        }
    }
    pub(super) fn invalidate_catalog(&self, revision: u64) {
        let mut state = lock(&self.state);
        state.stamp.catalog_revision = revision;
        state.catalog_stale = true;
        state.clear();
    }
    pub(super) fn sync_catalog(&self, manager: &FontManager) {
        let mut state = lock(&self.state);
        if state.catalog_stale {
            state.manager = manager.clone();
            state.catalog_stale = false;
        }
    }
    pub(super) fn set_scale(&self, scale: f32) {
        let mut state = lock(&self.state);
        if state.stamp.scale_bits != scale.to_bits() {
            state.stamp.scale_bits = scale.to_bits();
            state.clear();
        }
    }
    pub(super) fn cache_stats(&self) -> (u64, u64, usize) {
        let state = lock(&self.state);
        (state.hits, state.misses, state.layouts.len())
    }
    pub(super) fn cache_memory(&self) -> (usize, usize) {
        let state = lock(&self.state);
        (state.bytes, state.glyphs)
    }
    pub(super) fn trim_cache(&self) {
        lock(&self.state).clear();
    }
    pub(super) fn residency(&self) -> LogicalMeasurementResidency {
        let state = lock(&self.state);
        let mut projection_entries = 0;
        let mut projection_samples = 0;
        let mut projection_bytes = 0;
        for (_, entry) in state.layouts.iter() {
            if let Some(projection) = &entry.projection {
                projection_entries += 1;
                projection_samples += projection.samples.len();
                projection_bytes += projection
                    .payload_bytes()
                    .expect("admitted projection byte size");
            }
        }
        LogicalMeasurementResidency {
            entries: state.layouts.len(),
            accounted_entry_bytes: state.bytes,
            coordinate_owner_conservative_bytes: state
                .layouts
                .iter()
                .map(|(_, entry)| {
                    entry
                        .value
                        .coordinate_owner_conservative_bytes()
                        .unwrap_or(usize::MAX)
                })
                .fold(0usize, usize::saturating_add),
            glyphs: state.glyphs,
            entry_limit: TEXT_LAYOUT_CACHE_CAPACITY,
            byte_limit: state.max_bytes,
            sparse: true,
            // 锁定 lru 公开条目上限，不公开当前哈希桶容量或节点分配。
            // 空稀疏缓存仍拥有哨兵。
            opaque_bookkeeping_bytes: None,
            paint_projection_entries: projection_entries,
            paint_projection_samples: projection_samples,
            paint_projection_payload_bytes: projection_bytes,
        }
    }
    pub(super) fn projection_owner(&self, atlas: uuid::Uuid) -> PaintProjectionOwner {
        PaintProjectionOwner {
            state: Arc::downgrade(&self.state),
            atlas,
        }
    }
    pub(super) fn retire_projections(&self, atlas: uuid::Uuid) {
        lock(&self.state).retire_projections(atlas);
    }
    /// 错误锁存和后端操作保持在此状态锁外。
    /// 回调仅能从不可变载荷及测量值构造局部输出。
    pub(super) fn with_paint_projection<T>(
        &self,
        measured: &MeasuredText,
        qualification: PaintQualification,
        manager: &FontManager,
        output: impl FnOnce(&PaintProjection) -> Result<T, FontLoadError>,
    ) -> Result<Option<T>, FontLoadError> {
        let Some(locator) = &measured.cache_locator else {
            return Ok(None);
        };
        let Some(key) = locator.key.upgrade() else {
            return Ok(None);
        };
        let mut state = lock(&self.state);
        if state.catalog_stale || state.stamp != measured.stamp {
            return Err(FontLoadError::Invalid("measured text stamp is stale"));
        }
        // 仅为规范 key 分配借用同一 LRU 的当前头部；
        // 布尔结果使该借用在原非 MRU 提升路径前结束。
        let is_canonical_mru = state
            .layouts
            .peek_mru()
            .is_some_and(|(head_key, _)| Arc::ptr_eq(&head_key.0, &key));
        let entry: Option<&CachedMeasurement> = if is_canonical_mru {
            state.layouts.peek_mru().map(|(_, entry)| entry)
        } else {
            state
                .layouts
                .get_mut(key.as_ref() as &dyn crate::TextLayoutKeyView)
                .map(|entry| &*entry)
        };
        let Some(entry) = entry else {
            return Ok(None);
        };
        if entry.serial != locator.serial || !std::ptr::eq(entry.value.as_ref(), measured) {
            return Ok(None);
        }
        let Some(projection) = &entry.projection else {
            return Ok(None);
        };
        if projection.qualification != qualification {
            return Ok(None);
        }
        for source in &projection.sources {
            if !manager.matches_source(source.font, source.source, source.collection_index) {
                return Err(FontLoadError::Invalid(
                    "retained glyph font source identity changed",
                ));
            }
        }
        output(projection).map(Some)
    }
    /// None 也表示此精确载荷已经存在。
    /// 大结果、未缓存结果和克隆结果不产生临时投影分配。
    pub(super) fn projection_budget(
        &self,
        measured: &MeasuredText,
        qualification: PaintQualification,
    ) -> Option<usize> {
        let locator = measured.cache_locator.as_ref()?;
        let key = locator.key.upgrade()?;
        let state = lock(&self.state);
        if state.catalog_stale || state.stamp != measured.stamp {
            return None;
        }
        let entry = state
            .layouts
            .peek(key.as_ref() as &dyn crate::TextLayoutKeyView)?;
        if entry.serial != locator.serial || !std::ptr::eq(entry.value.as_ref(), measured) {
            return None;
        }
        if entry
            .projection
            .as_ref()
            .is_some_and(|p| p.qualification == qualification)
        {
            return None;
        }
        let old = entry
            .projection
            .as_ref()
            .and_then(PaintProjection::payload_bytes)
            .unwrap_or(0);
        state.max_bytes.checked_sub(entry.bytes.checked_sub(old)?)
    }
    /// 可选准入不会使成功绘制变为错误。
    /// 构建和来源作用域在进入此锁前已结束；回调不逃出锁。
    pub(super) fn publish_projection(&self, measured: &MeasuredText, projection: PaintProjection) {
        // 固定锁顺序：先固定错误锁存，再取得 State，禁止从 State 回调获取它。
        // 防止并发错误报告与发布竞态。
        let error = lock(&self.error);
        if error.is_some() || !measured.is_reusable() {
            return;
        }
        let Some(extra) = projection.payload_bytes() else {
            return;
        };
        let Some(locator) = &measured.cache_locator else {
            return;
        };
        let Some(key) = locator.key.upgrade() else {
            return;
        };
        let mut state = lock(&self.state);
        if state.catalog_stale
            || state.stamp != measured.stamp
            || projection.qualification.stamp != state.stamp
        {
            return;
        }
        let Some(entry) = state
            .layouts
            .peek(key.as_ref() as &dyn crate::TextLayoutKeyView)
        else {
            return;
        };
        if entry.serial != locator.serial || !std::ptr::eq(entry.value.as_ref(), measured) {
            return;
        }
        let old_extra = entry
            .projection
            .as_ref()
            .and_then(PaintProjection::payload_bytes)
            .unwrap_or(0);
        let Some(base) = entry.bytes.checked_sub(old_extra) else {
            return;
        };
        let Some(new_bytes) = base.checked_add(extra) else {
            return;
        };
        if new_bytes > state.max_bytes {
            return;
        }
        let Some(total) = state
            .bytes
            .checked_sub(entry.bytes)
            .and_then(|n| n.checked_add(new_bytes))
        else {
            return;
        };
        state
            .layouts
            .promote(key.as_ref() as &dyn crate::TextLayoutKeyView);
        let mut total = total;
        while total > state.max_bytes {
            // 目标为 MRU 且自身可容纳，因此只驱逐其他条目。
            let Some((_, old)) = state.layouts.pop_lru() else {
                return;
            };
            state.bytes -= old.bytes;
            state.glyphs -= old.glyphs;
            total -= old.bytes;
        }
        let entry = state
            .layouts
            .peek_mut(key.as_ref() as &dyn crate::TextLayoutKeyView)
            .expect("projection target remains MRU");
        entry.bytes = new_bytes;
        entry.projection = Some(projection);
        state.bytes = total;
    }
    pub fn try_measure_text_with_request_and_options(
        &self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Result<Arc<MeasuredText>, FontLoadError> {
        let chain = lock(&self.state).manager.resolve_chain(request);
        self.try_measure_text_with_chain(text, font_size, options, &chain)
    }
    pub(super) fn try_measure_text_with_chain(
        &self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        chain: &[FontId],
    ) -> Result<Arc<MeasuredText>, FontLoadError> {
        let result = (|| {
            if let Some(error) = *lock(&self.error) {
                return Err(error);
            }
            let mut state = lock(&self.state);
            if state.catalog_stale {
                return Err(FontLoadError::Invalid(
                    "font measurement catalog snapshot is stale",
                ));
            }
            if text.is_empty() || state.manager.database().is_empty() || chain.is_empty() {
                return Ok(Arc::new(MeasuredText {
                    geometry: Default::default(),
                    bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                    stamp: state.stamp,
                    glyphs: Vec::new(),
                    missing_clusters: Vec::new(),
                    compatibility_clusters: Vec::new(),
                    source_diagnostics: Vec::new(),
                    cache_locator: None,
                }));
            }
            let font_size = super::finite_non_negative(font_size);
            let limits = BackendLimits::default();
            let physical_px = font_size * f32::from_bits(state.stamp.scale_bits);
            if text.len() > limits.text_bytes
                || chain.len() > limits.faces
                || !physical_px.is_finite()
                || physical_px > limits.raster_dimension as f32
            {
                return Err(FontLoadError::AtlasCapacity);
            }
            // 保持公开兼容处理，同时绝不向后端传递 NaN。
            let max_width = options.max_width.map(super::finite_non_negative);
            let line_height = if options.line_height.is_finite() {
                options.line_height.max(0.1)
            } else {
                TextLayoutOptions::default().line_height
            };
            if font_size == 0.0 {
                return Ok(Arc::new(MeasuredText {
                    geometry: Default::default(),
                    bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                    stamp: state.stamp,
                    glyphs: Vec::new(),
                    missing_clusters: Vec::new(),
                    compatibility_clusters: Vec::new(),
                    source_diagnostics: Vec::new(),
                    cache_locator: None,
                }));
            }
            let mut lookup = crate::TextLayoutLookup {
                text,
                font_size_bits: font_size.to_bits(),
                max_width_bits: None,
                line_height_bits: line_height.to_bits(),
                tabular_nums: options.tabular_nums,
                chain,
            };
            let scale = f32::from_bits(state.stamp.scale_bits);
            if let Some(width) = max_width
                && !state
                    .layouts
                    .peek(&lookup as &dyn crate::TextLayoutKeyView)
                    .and_then(|entry| entry.single_line_fit_px)
                    .is_some_and(|required| required <= width * scale)
            {
                lookup.max_width_bits = Some(width.to_bits());
            }
            if let Some(cached) = state.layouts.get(&lookup as &dyn crate::TextLayoutKeyView) {
                let value = cached.value.clone();
                state.hits = state.hits.saturating_add(1);
                return Ok(value);
            }
            state.misses = state.misses.saturating_add(1);
            // 逻辑命中不获取后端租约，也不请求退役清理。
            let _retirement = state.manager.backend_scope();
            // 字体列表保留管理器精确的请求/后备顺序。
            // 后端覆盖选择完整字素，元数据按不可变来源身份共享。
            let mut valid_ids = Vec::new();
            let mut leases = Vec::new();
            let mut source_diagnostics = Vec::new();
            let mut last_source_error = FontLoadError::Invalid("no usable font face is registered");
            for id in chain {
                match state.manager.backend_face(*id) {
                    Ok(face) => {
                        valid_ids.push(*id);
                        leases.push(face);
                    }
                    Err(error @ FontLoadError::Invalid(_)) => {
                        last_source_error = error;
                        if let Some(source) = state.manager.source_identity(*id) {
                            source_diagnostics.push(MeasuredSourceDiagnostic {
                                font: *id,
                                source,
                                error,
                            });
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
            if leases.is_empty() {
                return Err(last_source_error);
            }
            let faces = leases
                .iter()
                .map(|face| (**face).clone())
                .collect::<Vec<_>>();
            let raw = layout::measure(
                text,
                &faces,
                LayoutOptions {
                    font_size,
                    scale,
                    line_height,
                    max_width,
                    tabular_nums: options.tabular_nums,
                    ..Default::default()
                },
                &[],
                BackendLimits::default(),
            )
            .map_err(backend_error)?;
            if raw.single_line_fit_px.is_some() {
                lookup.max_width_bits = None;
            }
            let mut glyphs = Vec::new();
            glyphs
                .try_reserve_exact(raw.glyphs.len())
                .map_err(|_| FontLoadError::Allocation)?;
            for glyph in raw.glyphs {
                let id = *valid_ids
                    .get(glyph.face)
                    .ok_or(FontLoadError::Invalid("measured font identity"))?;
                glyphs.push(MeasuredGlyph {
                    ink_rect: glyph.ink.map(bounds_rect),
                    paint_rect: glyph.paint.map(bounds_rect),
                    missing: glyph.missing,
                    logical_px: glyph.instance.ppem() / scale,
                    key: GlyphKey {
                        font_id: id.0,
                        source: glyph.source,
                        collection_index: glyph.collection_index,
                        glyph_index: glyph.glyph as usize,
                        instance: glyph.instance,
                    },
                });
            }
            source_diagnostics
                .try_reserve(raw.source_diagnostics.len())
                .map_err(|_| FontLoadError::Allocation)?;
            for diagnostic in raw.source_diagnostics {
                let font = *valid_ids
                    .get(diagnostic.face)
                    .ok_or(FontLoadError::Invalid("source diagnostic identity"))?;
                source_diagnostics.push(MeasuredSourceDiagnostic {
                    font,
                    source: diagnostic.source,
                    error: backend_error(diagnostic.error),
                });
            }
            let mut value = MeasuredText {
                geometry: raw.geometry,
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(raw.width, raw.height)),
                stamp: state.stamp,
                glyphs,
                missing_clusters: raw.missing_clusters,
                compatibility_clusters: raw.compatibility_clusters,
                source_diagnostics,
                cache_locator: None,
            };
            state
                .manager
                .touch_backend_faces(value.glyphs.iter().map(|glyph| FontId(glyph.key.font_id)));
            drop(faces);
            drop(leases);
            // 可选内联投影槽和定位器/key 所有权在逻辑准入时计费；
            // 动态 Vec 容量只在绘制时计费。
            let bytes = value
                .checked_conservative_bytes()
                .and_then(|n| n.checked_add(text.len()))
                .and_then(|n| {
                    chain
                        .len()
                        .checked_mul(std::mem::size_of::<FontId>())
                        .and_then(|b| n.checked_add(b))
                })
                .and_then(|n| n.checked_add(std::mem::size_of::<TextLayoutKey>()))
                .and_then(|n| n.checked_add(std::mem::size_of::<CachedMeasurement>()))
                .and_then(|n| n.checked_add(2 * std::mem::size_of::<usize>() + 64));
            let count = value.glyphs.len();
            let admission = bytes
                .filter(|bytes| {
                    value.is_reusable()
                        && *bytes <= state.max_bytes
                        && count <= TEXT_LAYOUT_CACHE_GLYPHS
                })
                .zip(state.next_serial.checked_add(1));
            let admission = admission.map(|(bytes, next)| {
                let serial = state.next_serial;
                state.next_serial = next;
                let key = Arc::new(TextLayoutKey {
                    text: text.to_owned(),
                    font_size_bits: lookup.font_size_bits,
                    max_width_bits: lookup.max_width_bits,
                    line_height_bits: lookup.line_height_bits,
                    tabular_nums: lookup.tabular_nums,
                    chain: chain.into(),
                });
                value.cache_locator = Some(MeasurementLocator {
                    key: Arc::downgrade(&key),
                    serial,
                });
                (crate::SharedTextLayoutKey(key), bytes, serial)
            });
            let value = Arc::new(value);
            if let Some((key, bytes, serial)) = admission {
                while state.layouts.len() >= TEXT_LAYOUT_CACHE_CAPACITY
                    || state.bytes.saturating_add(bytes) > state.max_bytes
                    || state.glyphs.saturating_add(count) > TEXT_LAYOUT_CACHE_GLYPHS
                {
                    let Some((_, old)) = state.layouts.pop_lru() else {
                        break;
                    };
                    state.bytes -= old.bytes;
                    state.glyphs -= old.glyphs;
                }
                state.bytes += bytes;
                state.glyphs += count;
                state.layouts.put(
                    key,
                    CachedMeasurement {
                        single_line_fit_px: raw.single_line_fit_px,
                        value: value.clone(),
                        bytes,
                        glyphs: count,
                        serial,
                        projection: None,
                    },
                );
            }
            Ok(value)
        })();
        if let Err(error) = result {
            self.record_error(error);
        }
        result
    }
}
impl State {
    fn retire_projections(&mut self, atlas: uuid::Uuid) {
        for (_, entry) in self.layouts.iter_mut() {
            if let Some(projection) = entry.projection.take_if(|p| p.qualification.atlas == atlas) {
                let bytes = projection
                    .payload_bytes()
                    .expect("admitted projection byte size");
                entry.bytes -= bytes;
                self.bytes -= bytes;
            }
        }
    }
    fn clear(&mut self) {
        // clear() 保留映射桶。退役时替换唯一 LRU，使旧桶/节点释放，
        // 新的空 LRU 再按需增长。
        self.layouts = lru::LruCache::sparse(
            const { std::num::NonZeroUsize::new(TEXT_LAYOUT_CACHE_CAPACITY).unwrap() },
        );
        self.bytes = 0;
        self.glyphs = 0;
    }
}
pub(super) fn bounds_rect(b: Bounds) -> Rect {
    Rect::from_min_max(Vec2::new(b.left, b.top), Vec2::new(b.right, b.bottom))
}
pub(super) fn backend_error(error: BackendError) -> FontLoadError {
    match error {
        BackendError::Source(error) => error,
        BackendError::Invalid(message) | BackendError::Unsupported(message) => {
            FontLoadError::Invalid(message)
        }
        BackendError::Budget(_) => FontLoadError::AtlasCapacity,
        BackendError::Allocation => FontLoadError::Allocation,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn resizing_single_line_reuses_one_entry_until_it_wraps() {
        let mut atlas = crate::FontAtlas::with_manager(FontManager::new());
        atlas.set_scale_factor(1.25);
        let service = atlas.measurement_service();
        let measure = |width| {
            service
                .try_measure_text_with_request_and_options(
                    "Cell 中文",
                    14.0,
                    TextLayoutOptions {
                        max_width: width,
                        ..Default::default()
                    },
                    &FontRequest::default(),
                )
                .unwrap()
        };
        let wide = measure(Some(400.0));
        assert_eq!(wide.geometry.lines.len(), 1);
        let before = service.cache_memory();
        for width in [Some(480.0), None, Some(200.0)] {
            assert!(Arc::ptr_eq(&wide, &measure(width)));
        }
        assert_eq!(before, service.cache_memory());
        assert_eq!(service.cache_stats(), (3, 1, 1));

        let narrow = measure(Some(1.0));
        assert!(narrow.geometry.lines.len() > 1);
        assert!(Arc::ptr_eq(&narrow, &measure(Some(1.0))));
        assert!(Arc::ptr_eq(&wide, &measure(Some(400.0))));
        assert_eq!(service.cache_stats(), (5, 2, 2));
    }

    #[test]
    fn legacy_admission_control_retains_fallback_after_the_same_source_file_is_restored() {
        let fixture =
            crate::FontSourceRecoveryFixture::new("legacy-logical-admission-control");
        let mut atlas = crate::FontAtlas::with_manager(fixture.manager.clone());
        let service = atlas.measurement_service();
        let stamp = service.measurement_stamp();
        fixture.hide();
        let options = TextLayoutOptions::default();
        let request = FontRequest::default();
        let fallback = service
            .try_measure_text_with_request_and_options("iiiiWW", 19.0, options, &request)
            .unwrap();
        assert!(!fallback.is_reusable());
        {
            // 将已移除的准入规则固定为对照，
            // 不切换生产后端，也不调用已拒绝该条目的新辅助函数。
            let mut state = lock(&service.state);
            let key = TextLayoutKey {
                text: "iiiiWW".into(),
                font_size_bits: 19.0f32.to_bits(),
                max_width_bits: None,
                line_height_bits: options.line_height.to_bits(),
                tabular_nums: options.tabular_nums,
                chain: state.manager.resolve_chain(&request).as_ref().into(),
            };
            let bytes = fallback.conservative_bytes();
            let glyphs = fallback.glyphs.len();
            state.bytes = bytes;
            state.glyphs = glyphs;
            state.layouts.put(
                crate::SharedTextLayoutKey(Arc::new(key)),
                CachedMeasurement {
                    single_line_fit_px: None,
                    value: fallback.clone(),
                    bytes,
                    glyphs,
                    serial: 0,
                    projection: None,
                },
            );
        }
        fixture.restore();
        assert_eq!(
            fixture.manager.resolve_fallback(&request, 'i').font,
            Some(fixture.primary)
        );
        let stale = service
            .try_measure_text_with_request_and_options("iiiiWW", 19.0, options, &request)
            .unwrap();
        assert_eq!(service.measurement_stamp(), stamp);
        assert!(Arc::ptr_eq(&fallback, &stale));
        assert!(!stale.source_diagnostics.is_empty());
        assert!(
            stale
                .glyphs
                .iter()
                .all(|glyph| glyph.key.font_id == fixture.fallback.0)
        );
    }
}

#[cfg(test)]
#[path = "paint_projection_tests.rs"]
mod paint_projection_tests;
