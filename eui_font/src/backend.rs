//! 候选逐字形后端，不向外暴露图集、Fontdue 对象或借用的字体字节。
//! 拥有者限制输入及自身缓冲区；第三方内部分配不受硬字节分配器约束，
//! 候选晋级前须核对 F1 交付要求。
#[cfg(not(target_arch = "wasm32"))]
use super::data::FaceBytes;
use super::{FontLoadError, data::FaceData};
use harfrust::{
    BufferClusterLevel, BufferFlags, Direction, Feature, ShapeOptions, ShaperData, Tag,
    UnicodeBuffer,
};
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    instance::{LocationRef, NormalizedCoord, Size},
    outline::{
        DrawError, DrawSettings, Engine, GlyphStyles, Hinting, HintingInstance, HintingOptions,
        OutlineGlyphFormat, OutlinePen, SmoothMode, Target,
    },
    raw::{TableProvider, tables::glyf::bytecode::Opcode},
};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, OnceLock, Weak},
};
use unicode_segmentation::UnicodeSegmentation;
use vello_cpu::kurbo::{Affine, BezPath, PathEl, Shape};

/// 区分来源损坏、输入/能力不支持、预算和分配失败的后端错误，不把资源拒绝伪装为字体损坏。
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(super) enum BackendError {
    #[error("font source: {0}")]
    Source(#[from] FontLoadError),
    #[error("invalid font backend input: {0}")]
    Invalid(&'static str),
    #[error("unsupported font backend input: {0}")]
    Unsupported(&'static str),
    #[error("font backend resource budget exceeded: {0}")]
    Budget(&'static str),
    #[error("font backend allocation failed")]
    Allocation,
}
pub(super) type Result<T> = std::result::Result<T, BackendError>;

/// 字体后端单次工作和驻留实例的资源限制；不是对第三方内部分配的全堆硬限制。
#[derive(Clone, Copy, Debug)]
pub(super) struct BackendLimits {
    pub source_bytes: usize,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub mapped_source_bytes: usize,
    pub text_bytes: usize,
    pub glyphs: usize,
    pub path_elements: usize,
    pub draw_scratch_bytes: usize,
    pub raster_dimension: u16,
    pub raster_bytes: usize,
    /// 单次来源借用作用域的最大字形工作量，不是同时驻留位图数量。
    pub raster_batch_glyphs: usize,
    pub hint_instances: usize,
    pub shape_operations: u32,
    pub faces: usize,
}
impl Default for BackendLimits {
    fn default() -> Self {
        Self {
            source_bytes: 64 * 1024 * 1024,
            mapped_source_bytes: 256 * 1024 * 1024,
            text_bytes: 64 * 1024,
            glyphs: 64 * 1024,
            path_elements: 32 * 1024,
            draw_scratch_bytes: 4 * 1024 * 1024,
            raster_dimension: 4096,
            raster_bytes: 32 * 1024 * 1024,
            raster_batch_glyphs: 256,
            hint_instances: 2,
            shape_operations: 4 * 1024 * 1024,
            faces: 256,
        }
    }
}

/// 不做全局驻留：每次非空构造拥有一个不可变有界值。
/// 使用瘦 Arc，使常见默认位置不占据每个 key 内联的 Vec 存储。
struct CoordinateValues {
    values: Vec<i16>,
}
/// 可选共享坐标拥有者；默认位置不分配，非空/预留实例保留实际容量身份。
#[derive(Clone, Default)]
struct Coordinates(Option<Arc<CoordinateValues>>);
impl Coordinates {
    fn new(values: &[i16]) -> Self {
        if values.is_empty() {
            Self::default()
        } else {
            Self(Some(Arc::new(CoordinateValues {
                values: values.to_vec(),
            })))
        }
    }
    fn as_slice(&self) -> &[i16] {
        self.0.as_ref().map_or(&[], |owner| owner.values.as_slice())
    }
    fn capacity(&self) -> usize {
        self.0.as_ref().map_or(0, |owner| owner.values.capacity())
    }
    fn owner_block_bytes(&self) -> Option<usize> {
        if self.0.is_none() {
            return Some(0);
        }
        // 锁定 Rust 1.100.1 alloc/src/sync.rs:399-426：repr(C,align(2)) ArcInner
        // 先存两个 Atomic<usize> 计数，再存 T；Native/wasm usize 原子对齐至少为 2。
        // 这里计算请求的块布局，不计分配器取整。
        let header = std::alloc::Layout::array::<std::sync::atomic::AtomicUsize>(2).ok()?;
        let (block, _) = header
            .extend(std::alloc::Layout::new::<CoordinateValues>())
            .ok()?;
        Some(block.pad_to_align().size())
    }
    fn checked_bytes(capacity: usize, owner_block: usize) -> Option<usize> {
        capacity
            .checked_mul(std::mem::size_of::<i16>())?
            .checked_add(owner_block)
    }
    fn conservative_bytes(&self) -> Option<usize> {
        Self::checked_bytes(self.capacity(), self.owner_block_bytes()?)
    }
}
impl std::ops::Deref for Coordinates {
    type Target = [i16];
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}
impl std::fmt::Debug for Coordinates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_slice(), f)
    }
}
impl PartialEq for Coordinates {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl Eq for Coordinates {}
impl std::hash::Hash for Coordinates {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(self.as_slice(), state);
    }
}

/// 按轴顺序排列的归一化 F2Dot14 坐标，由三个库共享。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct InstanceKey {
    ppem_bits: u32,
    coords: Coordinates,
    hint: bool,
}
impl InstanceKey {
    fn validate(ppem: f32, coords: &[i16]) -> Result<()> {
        if !ppem.is_finite() || ppem <= 0.0 || ppem > 4096.0 {
            return Err(BackendError::Invalid(
                "ppem must be finite and in (0, 4096]",
            ));
        }
        if coords.len() > 64 || coords.iter().any(|c| !(-16384..=16384).contains(c)) {
            return Err(BackendError::Invalid("normalized variation coordinates"));
        }
        Ok(())
    }
    pub fn new(ppem: f32, coords: &[i16], hint: bool) -> Result<Self> {
        Self::validate(ppem, coords)?;
        Ok(Self {
            ppem_bits: ppem.to_bits(),
            coords: Coordinates::new(coords),
            hint,
        })
    }
    pub fn ppem(&self) -> f32 {
        f32::from_bits(self.ppem_bits)
    }
    pub fn with_ppem(&self, ppem: f32) -> Result<Self> {
        Self::validate(ppem, &self.coords)?;
        Ok(Self {
            ppem_bits: ppem.to_bits(),
            coords: self.coords.clone(),
            hint: self.hint,
        })
    }
    /// 可访问坐标载荷容量，保持原口径；不包含共享拥有者块。
    pub fn coordinates_bytes(&self) -> usize {
        self.coords.capacity() * std::mem::size_of::<i16>()
    }
    /// 每个引用计入完整请求的坐标拥有者块及载荷。
    /// 共享引用可能保守地重复计数；分配器取整不可观测。
    pub(super) fn coordinates_conservative_bytes(&self) -> Option<usize> {
        self.coords.conservative_bytes()
    }
    /// 仅原投影证明全部采样坐标容量为零时允许此路径。
    /// 保持实例位表示精确不变，不重新构造或归一化。
    pub(super) fn clone_with_proven_empty_coordinates(&self) -> Self {
        debug_assert_eq!(self.coordinates_bytes(), 0);
        Self {
            ppem_bits: self.ppem_bits,
            coords: Coordinates::default(),
            hint: self.hint,
        }
    }
    #[cfg(test)]
    pub(super) fn reserved_empty_coordinates_for_test(
        ppem: f32,
        hint: bool,
        capacity: usize,
    ) -> Self {
        let mut value = Self::new(ppem, &[], hint).unwrap();
        let mut reserved = Vec::new();
        reserved.reserve_exact(capacity);
        if reserved.capacity() != 0 {
            value.coords = Coordinates(Some(Arc::new(CoordinateValues { values: reserved })));
        }
        value
    }
    fn location(&self) -> Vec<NormalizedCoord> {
        self.coords
            .iter()
            .copied()
            .map(NormalizedCoord::from_bits)
            .collect()
    }
}

/// 后端使用的轴对齐边界值；调用阶段决定其物理或逻辑单位。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Bounds {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}
impl Bounds {
    pub fn translated(self, x: f32, y: f32) -> Self {
        Self {
            left: self.left + x,
            top: self.top + y,
            right: self.right + x,
            bottom: self.bottom + y,
        }
    }
    pub fn scaled(self, scale: f32) -> Self {
        Self {
            left: self.left * scale,
            top: self.top * scale,
            right: self.right * scale,
            bottom: self.bottom * scale,
        }
    }
    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}
/// 当前实例的上升、下降与行间距度量，供行布局合成。
#[derive(Clone, Copy, Debug)]
pub(super) struct LineMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub leading: f32,
}
/// 一次整形输出的字形和源簇关联，保留缺字标记，不保留借用字体字节。
#[derive(Clone, Debug)]
pub(super) struct ShapedGlyph {
    pub glyph: u32,
    pub cluster: Range<usize>,
    /// 设备像素坐标，相对整段原点和 y 向下的基线。
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    pub missing: bool,
}
/// 完整 LTR 段的整形结果，拥有字形列表及行度量。
#[derive(Clone, Debug)]
pub(super) struct ShapedRun {
    pub glyphs: Vec<ShapedGlyph>,
    pub advance: f32,
    pub metrics: LineMetrics,
    #[cfg(test)]
    pub script: RunScript,
}
/// 当前后端支持的脚本分类，用于确定整形脚本与语言以及兼容诊断。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RunScript {
    Latin,
    Han,
    Compatibility,
}
impl RunScript {
    #[cfg(test)]
    pub fn code(self) -> &'static str {
        match self {
            Self::Latin => "Latn",
            Self::Han => "Hani",
            Self::Compatibility => "Zyyy",
        }
    }
    #[cfg(test)]
    pub fn language_code(self) -> &'static str {
        self.language()
    }
    fn script(self) -> harfrust::Script {
        match self {
            Self::Latin => harfrust::script::LATIN,
            Self::Han => harfrust::script::HAN,
            Self::Compatibility => harfrust::script::COMMON,
        }
    }
    fn language(self) -> &'static str {
        match self {
            Self::Latin => "en",
            Self::Han => "zh",
            Self::Compatibility => "und",
        }
    }
}

/// 字体面生命周期的后端工作计数及逐字形临时缓冲峰值，不等同当前驻留量。
#[derive(Clone, Debug, Default)]
pub(super) struct BackendStats {
    pub source_accesses: u64,
    pub shaper_builds: u64,
    pub style_builds: u64,
    pub hint_builds: u64,
    pub hint_compatibility_retries: u64,
    pub outline_draws: u64,
    pub rasterizations: u64,
    pub draw_scratch_peak: usize,
    pub rgba_peak: usize,
    pub path_peak: usize,
    pub raster_batches: u64,
    pub raster_batch_requests: u64,
    pub glyf_validation_visits: u64,
    pub glyf_validation_points: u64,
}
/// 可观察驻留量，与生命周期累计计数和临时峰值分开。
/// 容量载荷指可访问 Vec 存储，不等于分配器大小或传递堆。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct BackendResidency {
    /// 内联 FaceOwner 值，不含 Arc 分配头、来源和子级堆。
    pub owner_value_bytes: usize,
    pub shaper_ready: bool,
    pub styles_ready: bool,
    pub hint_instances: usize,
    pub hint_slots_capacity: usize,
    pub hint_slots_payload_bytes: usize,
    pub hint_key_coords_capacity_bytes: usize,
    /// 每个 key 引用计入前述载荷容量及共享 Arc/值块；
    /// 不代表唯一物理字节，不能与 hint_key_coords_capacity_bytes 再相加。
    pub hint_key_coordinate_owner_conservative_bytes: usize,
    /// None 表示锁定上游公开 API 无法观察，不得当作零。
    pub opaque_heap_bytes: Option<usize>,
}
/// 调用者拥有稳定 key；token 将请求映射回图集 key 及预期边界。
#[derive(Clone, Copy, Debug)]
pub(super) struct RasterBatchRequest<'a> {
    pub token: usize,
    pub source: uuid::Uuid,
    pub collection_index: u32,
    pub glyph: u32,
    pub instance: &'a InstanceKey,
}
/// 图集准入/提交的私有桥接接口。进入批处理前须取得全部字体租约。
/// 回调可校验目录身份、规划位置和提交像素；不得重入本后端或其元数据缓存/统计锁。
pub(super) trait RasterBatchTarget {
    type Admission;
    /// 拥有的分配器/key 检查点；仅含元数据，不收集字形位图。
    type Checkpoint;
    type Error;
    fn backend_error(error: BackendError) -> Self::Error;
    /// 任何写入前预留有界回滚日志并快照分配器状态。
    /// 返回 Err 必须保持目标不变。请求都是唯一未命中项；回滚集合不得包含预先缓存的 key。
    fn begin(
        &mut self,
        requests: &[RasterBatchRequest<'_>],
    ) -> std::result::Result<Self::Checkpoint, Self::Error>;
    /// 当前字形路径/边界已产生、任何 RGBA/R8 分配之前调用。
    fn admit(
        &mut self,
        request: &RasterBatchRequest<'_>,
        paint: Option<Bounds>,
    ) -> std::result::Result<Self::Admission, Self::Error>;
    /// 只携带当前字形位图调用；位图在下一个字形前释放。
    fn commit(
        &mut self,
        request: &RasterBatchRequest<'_>,
        admission: Self::Admission,
        bitmap: RasterGlyph,
    ) -> std::result::Result<(), Self::Error>;
    /// 全部来源作用域及其回调后戳校验成功后才调用。
    fn finish(&mut self, checkpoint: Self::Checkpoint);
    /// begin 之后每个 Result 失败路径都执行不可失败、无分配的清理。
    /// 移除本次全部新 key、清零日志中的临时像素矩形并回退分配器。
    /// 保留已扩容尺寸及旧 key UV 归一化；不得倒退 TextureVersion，
    /// 也不得丢弃旧 GPU/在途资源来伪造回滚。
    fn rollback(&mut self, checkpoint: Self::Checkpoint, requests: &[RasterBatchRequest<'_>]);
}
/// 一次字形栅格化的临时工作统计，不保留 RGBA 载荷。
struct RasterWork {
    rgba_bytes: usize,
}
/// 字体面互斥锁内的惰性整形数据、样式、有限 hint 实例与统计。
struct FaceState {
    validated_metrics: Option<(u16, u16)>,
    shaper: Option<ShaperData>,
    styles: Option<GlyphStyles>,
    hints: Vec<(InstanceKey, HintingInstance)>,
    stats: BackendStats,
}
/// 同一不可变字体源的共享拥有者；持有来源和串行后端状态，不永久持有映射借用。
struct FaceOwner {
    source: Arc<FaceData>,
    state: Mutex<FaceState>,
}
/// 克隆后与同一精确不可变来源的别名共享惰性元数据和 hint。
#[derive(Clone)]
pub(super) struct BackendFace(Arc<FaceOwner>);
impl BackendFace {
    pub fn new(source: Arc<FaceData>) -> Self {
        static OWNERS: OnceLock<Mutex<HashMap<uuid::Uuid, Weak<FaceOwner>>>> = OnceLock::new();
        let mut owners = OWNERS
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        owners.retain(|_, face| face.strong_count() > 0);
        if let Some(face) = owners.get(&source.key).and_then(Weak::upgrade) {
            return Self(face);
        }
        let owner = Arc::new(FaceOwner {
            source,
            state: Mutex::new(FaceState {
                validated_metrics: None,
                shaper: None,
                styles: None,
                hints: Vec::new(),
                stats: BackendStats::default(),
            }),
        });
        owners.insert(owner.source.key, Arc::downgrade(&owner));
        Self(owner)
    }
    pub fn source_key(&self) -> uuid::Uuid {
        self.0.source.key
    }
    pub fn collection_index(&self) -> u32 {
        self.0.source.collection_index
    }
    pub fn stats(&self) -> BackendStats {
        self.0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stats
            .clone()
    }
    pub fn resident_stats(&self) -> BackendResidency {
        let state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let shaper_ready = state.shaper.is_some();
        let styles_ready = state.styles.is_some();
        BackendResidency {
            owner_value_bytes: std::mem::size_of::<FaceOwner>(),
            shaper_ready,
            styles_ready,
            hint_instances: state.hints.len(),
            hint_slots_capacity: state.hints.capacity(),
            hint_slots_payload_bytes: state
                .hints
                .capacity()
                .saturating_mul(std::mem::size_of::<(InstanceKey, HintingInstance)>()),
            hint_key_coords_capacity_bytes: state
                .hints
                .iter()
                .map(|(key, _)| key.coordinates_bytes())
                .fold(0usize, usize::saturating_add),
            hint_key_coordinate_owner_conservative_bytes: state
                .hints
                .iter()
                .map(|(key, _)| key.coordinates_conservative_bytes().unwrap_or(usize::MAX))
                .fold(0usize, usize::saturating_add),
            opaque_heap_bytes: if shaper_ready || styles_ready || !state.hints.is_empty() {
                None
            } else {
                Some(0)
            },
        }
    }
    #[cfg(test)]
    pub fn source_manifest(&self) -> Result<serde_json::Value> {
        use sha2::{Digest, Sha256};
        let kind = match &self.0.source.bytes {
            FaceBytes::Static(_) => "bundled",
            FaceBytes::Application(_) => "application",
            #[cfg(not(target_arch = "wasm32"))]
            FaceBytes::System { .. } => "system",
            #[cfg(not(target_arch = "wasm32"))]
            FaceBytes::ExternalFile { .. } => "external_fallback",
        };
        let mut path = None::<String>;
        #[cfg(not(target_arch = "wasm32"))]
        if let FaceBytes::System { database, id, .. } = &self.0.source.bytes {
            if let Some((fontdb::Source::File(file) | fontdb::Source::SharedFile(file, _), _)) =
                database.face_source(*id)
            {
                path = Some(file.to_string_lossy().into_owned());
            }
        }
        self.0.source.with_bytes(|bytes| {
            let face=FontRef::from_index(bytes,self.collection_index())
                .map_err(|_|FontLoadError::Invalid("source manifest metadata"))?;
            let family=face.localized_strings(skrifa::string::StringId::FAMILY_NAME)
                .english_or_first().map(|name|name.to_string());
            let units_per_em=face.head().map_err(|_|FontLoadError::Invalid("source manifest head"))?.units_per_em();
            let sha=format!("{:x}",Sha256::digest(bytes));
            Ok(serde_json::json!({"source_uuid":self.source_key().to_string(),"source_kind":kind,
                "path":path,"bundled_identity":(kind=="bundled").then(||format!("sha256:{sha}")),
                "family":family,"collection_index":self.collection_index(),"source_bytes":bytes.len(),
                "sha256":sha,"units_per_em":units_per_em}))
        }).map_err(BackendError::Source)
    }
    #[cfg(test)]
    pub fn trim(&self) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.shaper = None;
        state.styles = None;
        state.hints.clear();
        state.hints.shrink_to_fit();
    }
    /// 平台映射关闭后，闭包不再拥有字节或 FontRef。
    fn with_access<T>(
        &self,
        limits: BackendLimits,
        action: impl FnOnce(&FaceAccess<'_>, &mut FaceState) -> Result<T>,
    ) -> Result<T> {
        self.0
            .source
            .with_bytes(|bytes| {
                Ok((|| {
                    let byte_limit = match &self.0.source.bytes {
                        #[cfg(not(target_arch = "wasm32"))]
                        FaceBytes::System { .. } => limits.mapped_source_bytes,
                        _ => limits.source_bytes,
                    };
                    if bytes.len() > byte_limit {
                        return Err(BackendError::Budget("source bytes"));
                    }
                    let font = FontRef::from_index(bytes, self.0.source.collection_index)
                        .map_err(|_| BackendError::Invalid("font or TTC index"))?;
                    let mut state = self
                        .0
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let (upem, count) = match state.validated_metrics {
                        Some(metrics) => metrics,
                        None => {
                            // Skrifa 度量有意容忍缺表；注册边界须拒绝损坏的必需表，
                            // 不能将零度量发布为有效文本。
                            let upem = font
                                .head()
                                .map_err(|_| BackendError::Invalid("head table"))?
                                .units_per_em();
                            let count = font
                                .maxp()
                                .map_err(|_| BackendError::Invalid("maxp table"))?
                                .num_glyphs();
                            if upem == 0 || count == 0 {
                                return Err(BackendError::Invalid("empty font metrics"));
                            }
                            font.hhea()
                                .map_err(|_| BackendError::Invalid("hhea table"))?;
                            font.hmtx()
                                .map_err(|_| BackendError::Invalid("hmtx table"))?;
                            font.cmap()
                                .map_err(|_| BackendError::Invalid("cmap table"))?;
                            state.validated_metrics = Some((upem, count));
                            (upem, count)
                        }
                    };
                    state.stats.source_accesses += 1;
                    action(
                        &FaceAccess {
                            font,
                            upem,
                            glyph_count: count,
                        },
                        &mut state,
                    )
                })())
            })
            .map_err(BackendError::Source)?
    }
    pub fn validate(&self, limits: BackendLimits) -> Result<()> {
        self.with_access(limits, |access, _| {
            if access.font.outline_glyphs().format().is_none() {
                return Err(BackendError::Unsupported(
                    "font has no scalable outline table",
                ));
            }
            Ok(())
        })
    }
    pub fn covers(&self, text: &str, limits: BackendLimits) -> Result<bool> {
        if text.len() > limits.text_bytes {
            return Err(BackendError::Budget("text bytes"));
        }
        self.with_access(limits, |access, _| {
            let cmap = access.font.charmap();
            Ok(text
                .chars()
                .all(|ch| is_ignorable(ch) || cmap.map(ch).is_some_and(|g| g.to_u32() != 0)))
        })
    }
    pub fn covered_clusters(&self, clusters: &[&str], limits: BackendLimits) -> Result<Vec<bool>> {
        if clusters.len() > limits.glyphs
            || clusters
                .iter()
                .try_fold(0usize, |n, s| n.checked_add(s.len()))
                .is_none_or(|bytes| bytes > limits.text_bytes)
        {
            return Err(BackendError::Budget("coverage input"));
        }
        self.with_access(limits, |access, _| {
            let cmap = access.font.charmap();
            let mut covered = Vec::new();
            covered
                .try_reserve_exact(clusters.len())
                .map_err(|_| BackendError::Allocation)?;
            for text in clusters {
                covered.push(
                    text.chars().all(|ch| {
                        is_ignorable(ch) || cmap.map(ch).is_some_and(|g| g.to_u32() != 0)
                    }),
                );
            }
            Ok(covered)
        })
    }
    pub fn line_metrics(
        &self,
        instance: &InstanceKey,
        limits: BackendLimits,
    ) -> Result<LineMetrics> {
        self.with_access(limits, |access, _| access.metrics(instance))
    }
    /// 以默认 kern/liga/mark 特性整形完整 LTR 段。
    /// 全部簇使用全局 UTF-8 偏移；调用者须保证段两端都在字素边界。
    #[cfg(test)]
    pub fn shape(
        &self,
        text: &str,
        byte_start: usize,
        instance: &InstanceKey,
        script: RunScript,
        limits: BackendLimits,
    ) -> Result<ShapedRun> {
        self.shape_with_features(text, byte_start, instance, script, limits, false)
    }

    /// 按可选 OpenType 特性（如 `tnum` 等宽数字）整形完整 LTR 段。
    pub fn shape_with_features(
        &self,
        text: &str,
        byte_start: usize,
        instance: &InstanceKey,
        script: RunScript,
        limits: BackendLimits,
        tabular_nums: bool,
    ) -> Result<ShapedRun> {
        byte_start
            .checked_add(text.len())
            .ok_or(BackendError::Budget("byte offset"))?;
        if text.len() > limits.text_bytes || text.len() > u32::MAX as usize {
            return Err(BackendError::Budget("shape text bytes"));
        }
        let count = text.chars().count();
        if count > limits.glyphs {
            return Err(BackendError::Budget("shape input characters"));
        }
        self.with_access(limits, |access, state| {
            access.validate_instance(instance)?;
            let shaper_data = state.shaper.get_or_insert_with(|| {
                state.stats.shaper_builds += 1;
                ShaperData::new(&access.font)
            });
            let coords = instance.location();
            let shape_instance =
                harfrust::ShaperInstance::from_coords(&access.font, coords.iter().copied());
            let shaper = shaper_data
                .shaper(&access.font)
                .instance(Some(&shape_instance))
                .build();
            let mut buffer = UnicodeBuffer::new();
            if !buffer.set_shaping_limits(limits.glyphs, limits.shape_operations) {
                return Err(BackendError::Invalid(
                    "shaping limits exceed backend supported range",
                ));
            }
            if !buffer.reserve(count) {
                return Err(BackendError::Allocation);
            }
            // 向 HarfRust 提供产品的 UAX29 字素簇。
            // 尤其是不支持的 emoji ZWJ 家庭序列，仍作为单个可编辑源簇。
            for (byte, grapheme) in text.grapheme_indices(true) {
                for ch in grapheme.chars() {
                    buffer.add(ch, byte as u32);
                }
            }
            if !buffer.successful() {
                return Err(BackendError::Budget("shaping input admission"));
            }
            buffer.set_direction(Direction::LeftToRight);
            buffer.set_script(script.script());
            buffer.set_language(
                script
                    .language()
                    .parse()
                    .map_err(|_| BackendError::Invalid("language"))?,
            );
            buffer.set_cluster_level(BufferClusterLevel::MonotoneGraphemes);
            buffer.set_flags(BufferFlags::BEGINNING_OF_TEXT | BufferFlags::END_OF_TEXT);
            let tnum = [Feature::new(Tag::new(b"tnum"), 1, ..)];
            let shape_options = if tabular_nums {
                ShapeOptions::default().features(&tnum)
            } else {
                ShapeOptions::default()
            };
            let shaped = shaper.shape(buffer, shape_options);
            if !shaped.successful() {
                return Err(BackendError::Budget("shaping output or operation budget"));
            }
            if shaped.len() > limits.glyphs || (!text.is_empty() && shaped.is_empty()) {
                return Err(BackendError::Budget(
                    "shape output glyphs or aborted shaping",
                ));
            }
            let infos = shaped.glyph_infos();
            let positions = shaped.glyph_positions();
            let mut glyphs = Vec::new();
            glyphs
                .try_reserve_exact(infos.len())
                .map_err(|_| BackendError::Allocation)?;
            let factor = instance.ppem() / access.upem as f32;
            let mut x = 0.0;
            let mut y = 0.0;
            let mut group_end = 0;
            let mut end_local = 0;
            for (i, (info, position)) in infos.iter().zip(positions).enumerate() {
                let start = info.cluster as usize;
                if i == group_end {
                    group_end = i + 1;
                    while group_end < infos.len() && infos[group_end].cluster == info.cluster {
                        group_end += 1;
                    }
                    end_local = infos
                        .get(group_end)
                        .map(|next| next.cluster as usize)
                        .unwrap_or(text.len());
                }
                if start >= end_local
                    || end_local > text.len()
                    || !text.is_char_boundary(start)
                    || !text.is_char_boundary(end_local)
                    || info.glyph_id >= access.glyph_count as u32
                {
                    return Err(BackendError::Invalid("shaper glyph or cluster"));
                }
                let missing =
                    info.glyph_id == 0 && !text[start..end_local].chars().all(is_ignorable);
                let advance = position.x_advance as f32 * factor;
                let gx = x + position.x_offset as f32 * factor;
                let gy = y - position.y_offset as f32 * factor;
                if ![advance, gx, gy].iter().all(|v| v.is_finite()) || advance < 0.0 {
                    return Err(BackendError::Invalid(
                        "nonfinite or backward LTR glyph metrics",
                    ));
                }
                glyphs.push(ShapedGlyph {
                    glyph: info.glyph_id,
                    cluster: (byte_start + start)..(byte_start + end_local),
                    x: gx,
                    y: gy,
                    advance,
                    missing,
                });
                x += advance;
                y -= position.y_advance as f32 * factor;
                if !x.is_finite() || !y.is_finite() {
                    return Err(BackendError::Budget("run advance"));
                }
            }
            Ok(ShapedRun {
                glyphs,
                advance: x,
                metrics: access.metrics(instance)?,
                #[cfg(test)]
                script,
            })
        })
    }
    #[cfg(test)]
    pub fn outline(
        &self,
        glyph: u32,
        instance: &InstanceKey,
        limits: BackendLimits,
    ) -> Result<GlyphOutline> {
        self.with_access(limits, |access, state| {
            self.draw_outline(access, state, glyph, instance, limits)
        })
    }
    /// 稀疏字形边界集合共用一次平台映射。
    /// 每字形结束后退役路径；调用者可去重度量，不保留轮廓或位图缓存。
    pub fn outline_bounds_batch(
        &self,
        glyphs: &[u32],
        instance: &InstanceKey,
        limits: BackendLimits,
    ) -> Result<Vec<GlyphBounds>> {
        if glyphs.len() > limits.glyphs {
            return Err(BackendError::Budget("bounds batch glyphs"));
        }
        let mut bounds = Vec::new();
        bounds
            .try_reserve_exact(glyphs.len())
            .map_err(|_| BackendError::Allocation)?;
        if glyphs.is_empty() {
            return Ok(bounds);
        }
        let scope_size = limits.raster_batch_glyphs.min(256);
        if scope_size == 0 {
            return Err(BackendError::Budget("bounds source-scope batch size"));
        }
        for chunk in glyphs.chunks(scope_size) {
            self.with_access(limits, |access, state| {
                let mut validation = GlyfValidationScope::for_requests(limits, chunk.len())?;
                for glyph in chunk {
                    let outline = self.draw_outline_with_validation(
                        access,
                        state,
                        *glyph,
                        instance,
                        limits,
                        Some(&mut validation),
                    )?;
                    bounds.push(GlyphBounds {
                        glyph: *glyph,
                        ink: outline.ink,
                        paint: outline.paint,
                    });
                }
                Ok(())
            })?;
        }
        Ok(bounds)
    }
    #[cfg(test)]
    fn draw_outline(
        &self,
        access: &FaceAccess<'_>,
        state: &mut FaceState,
        glyph: u32,
        instance: &InstanceKey,
        limits: BackendLimits,
    ) -> Result<GlyphOutline> {
        self.draw_outline_with_validation(access, state, glyph, instance, limits, None)
    }
    fn draw_outline_with_validation(
        &self,
        access: &FaceAccess<'_>,
        state: &mut FaceState,
        glyph: u32,
        instance: &InstanceKey,
        limits: BackendLimits,
        validation: Option<&mut GlyfValidationScope>,
    ) -> Result<GlyphOutline> {
        access.validate_instance(instance)?;
        if glyph >= access.glyph_count as u32 {
            return Err(BackendError::Invalid("glyph id"));
        }
        let outlines = access.font.outline_glyphs();
        if outlines.format() == Some(OutlineGlyphFormat::Glyf) {
            let (result, work) = validate_requested_glyf_work(
                &access.font,
                glyph,
                access.glyph_count,
                limits,
                validation,
            );
            state.stats.glyf_validation_visits = state
                .stats
                .glyf_validation_visits
                .saturating_add(work.visits as u64);
            state.stats.glyf_validation_points = state
                .stats
                .glyf_validation_points
                .saturating_add(work.points as u64);
            result?;
        }
        let Some(outline) = outlines.get(GlyphId::new(glyph)) else {
            let has_non_outline_glyph_table = outlines.format().is_none()
                || access.font.table_data(skrifa::Tag::new(b"CBDT")).is_some()
                || access.font.table_data(skrifa::Tag::new(b"sbix")).is_some()
                || access.font.table_data(skrifa::Tag::new(b"COLR")).is_some();
            if glyph == 0 || has_non_outline_glyph_table {
                return Ok(GlyphOutline {
                    path: BezPath::new(),
                    ink: None,
                    paint: None,
                    source: self.source_key(),
                    collection_index: self.collection_index(),
                    #[cfg(test)]
                    instance: instance.clone(),
                });
            }
            return Err(BackendError::Invalid("missing or damaged glyph outline"));
        };
        let scratch_size = outline.draw_memory_size(if instance.hint {
            Hinting::Embedded
        } else {
            Hinting::None
        });
        if scratch_size > limits.draw_scratch_bytes {
            return Err(BackendError::Budget("glyph draw scratch"));
        }
        let mut scratch = zeroed(scratch_size)?;
        let coords = instance.location();
        let location = LocationRef::new(&coords);
        let mut pen = CheckedPen::new(limits.path_elements);
        if instance.hint {
            if limits.hint_instances == 0 {
                return Err(BackendError::Budget("hint instance slots"));
            }
            while state.hints.len() > limits.hint_instances {
                state.hints.remove(0);
            }
            let at = state.hints.iter().position(|(key, _)| key == instance);
            let index = if let Some(at) = at {
                at
            } else {
                // Arc 支持的样式映射按字体面计算一次，不按 ppem 重算。
                let engine = if outlines.prefer_interpreter() {
                    Engine::Interpreter
                } else {
                    if state.styles.is_none() {
                        state.styles = Some(GlyphStyles::new(&outlines));
                        state.stats.style_builds += 1;
                    }
                    Engine::Auto(state.styles.clone())
                };
                let hinter = HintingInstance::new(
                    &outlines,
                    Size::new(instance.ppem()),
                    location,
                    HintingOptions {
                        engine,
                        target: hint_target(),
                    },
                )
                .map_err(|_| BackendError::Invalid("hinting program or instance"))?;
                while state.hints.len() >= limits.hint_instances {
                    state.hints.remove(0);
                }
                state
                    .hints
                    .try_reserve(1)
                    .map_err(|_| BackendError::Allocation)?;
                state.hints.push((instance.clone(), hinter));
                state.stats.hint_builds += 1;
                state.hints.len() - 1
            };
            match outline.draw(
                DrawSettings::hinted(&state.hints[index].1, true).with_memory(Some(&mut scratch)),
                &mut pen,
            ) {
                Ok(_) => {}
                Err(DrawError::HintingFailed(error)) => {
                    // 内置等宽字体的部分符号（如 →、≠）在 LOOPCALL 触及执行上限。
                    // VM 到此终止；与 Inter 的 CVT 兼容路径一样，只重画一次无指令轮廓。
                    if error.is_execution_budget_exceeded() {
                        if error.opcode != Some(Opcode::LOOPCALL)
                            || error.glyph_id.is_none()
                            || !super::manager::is_bundled_monospace(&self.0.source)
                        {
                            return Err(BackendError::Budget("glyph hint execution"));
                        }
                    }
                    // Non-budget hinting failures (e.g. CVT/zone quirks on system fallback fonts or .notdef)
                    // gracefully retry unhinted instead of poisoning the entire UI font atlas.
                    if let Some(error) = pen.error {
                        return Err(error);
                    }
                    state.stats.hint_compatibility_retries =
                        state.stats.hint_compatibility_retries.saturating_add(1);
                    scratch.fill(0);
                    pen = CheckedPen::new(limits.path_elements);
                    outline
                        .draw(
                            DrawSettings::unhinted(Size::new(instance.ppem()), location)
                                .with_memory(Some(&mut scratch)),
                            &mut pen,
                        )
                        .map_err(|_| BackendError::Invalid("damaged compatibility glyph"))?;
                }
                Err(_) => return Err(BackendError::Invalid("damaged hinted glyph")),
            }
        } else {
            outline
                .draw(
                    DrawSettings::unhinted(Size::new(instance.ppem()), location)
                        .with_memory(Some(&mut scratch)),
                    &mut pen,
                )
                .map_err(|_| BackendError::Invalid("damaged unhinted glyph"))?;
        }
        if let Some(error) = pen.error {
            return Err(error);
        }
        state.stats.outline_draws += 1;
        state.stats.draw_scratch_peak = state.stats.draw_scratch_peak.max(scratch_size);
        state.stats.path_peak = state
            .stats
            .path_peak
            .max(pen.elements.len() * std::mem::size_of::<PathEl>());
        let path = BezPath::from_vec(pen.elements);
        if path.elements().is_empty() {
            return Ok(GlyphOutline {
                path,
                ink: None,
                paint: None,
                source: self.source_key(),
                collection_index: self.collection_index(),
                #[cfg(test)]
                instance: instance.clone(),
            });
        }
        let ink = path.bounding_box();
        if ![ink.x0, ink.y0, ink.x1, ink.y1]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(BackendError::Invalid("glyph bounds"));
        }
        let bounds = Bounds {
            left: ink.x0 as f32,
            top: ink.y0 as f32,
            right: ink.x1 as f32,
            bottom: ink.y1 as f32,
        };
        let paint = Bounds {
            left: bounds.left.floor(),
            top: bounds.top.floor(),
            right: bounds.right.ceil(),
            bottom: bounds.bottom.ceil(),
        };
        Ok(GlyphOutline {
            path,
            ink: Some(bounds),
            paint: Some(paint),
            source: self.source_key(),
            collection_index: self.collection_index(),
            #[cfg(test)]
            instance: instance.clone(),
        })
    }
    /// 处理已去重的未命中列表。单个来源作用域最多准备 256 个请求，
    /// 但路径与位图始终严格逐字形处理。回调错误原样传播，调用者保留整候选失败门禁。
    pub fn rasterize_batch<T: RasterBatchTarget>(
        &self,
        requests: &[RasterBatchRequest<'_>],
        limits: BackendLimits,
        quality: bool,
        target: &mut T,
    ) -> std::result::Result<(), T::Error> {
        if requests.len() > limits.glyphs {
            return Err(T::backend_error(BackendError::Budget(
                "raster batch requests",
            )));
        }
        if requests.is_empty() {
            return Ok(());
        }
        if requests.iter().any(|request| {
            request.source != self.source_key()
                || request.collection_index != self.collection_index()
        }) {
            return Err(T::backend_error(BackendError::Invalid(
                "raster batch face identity",
            )));
        }
        let scope_size = limits.raster_batch_glyphs.min(256);
        if scope_size == 0 {
            return Err(T::backend_error(BackendError::Budget(
                "raster source-scope batch size",
            )));
        }
        // 全部回调后来源校验通过前，写入都只是临时状态。
        // 仅提交前的轻量戳校验无法封闭最后提交到回调后校验间的竞态。
        let checkpoint = target.begin(requests)?;
        let result = (|| -> std::result::Result<(), T::Error> {
            for chunk in requests.chunks(scope_size) {
                self.with_access(limits, |access, state| {
                    let mut validation = GlyfValidationScope::for_requests(limits, chunk.len())?;
                    state.stats.raster_batches = state.stats.raster_batches.saturating_add(1);
                    state.stats.raster_batch_requests = state
                        .stats
                        .raster_batch_requests
                        .saturating_add(chunk.len() as u64);
                    // 来源错误在外层，目标错误在内层；
                    // 使图集错误保留自己的领域/类型，不伪装为字体源损坏。
                    Ok((|| -> std::result::Result<(), T::Error> {
                        for request in chunk {
                            let outline = self
                                .draw_outline_with_validation(
                                    access,
                                    state,
                                    request.glyph,
                                    request.instance,
                                    limits,
                                    Some(&mut validation),
                                )
                                .map_err(T::backend_error)?;
                            let admission = target.admit(request, outline.paint)?;
                            let (bitmap, work) = self
                                .render_raster(&outline, limits, quality)
                                .map_err(T::backend_error)?;
                            Self::record_raster_work(state, work);
                            target.commit(request, admission, bitmap)?;
                            // 轮廓/路径、位图及 alpha 在本轮迭代结束时释放；
                            // 不建立整批 RGBA/路径集合，也不建立第二份持久字形缓存。
                        }
                        Ok(())
                    })())
                })
                .map_err(T::backend_error)??;
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                target.finish(checkpoint);
                Ok(())
            }
            Err(error) => {
                target.rollback(checkpoint, requests);
                Err(error)
            }
        }
    }
    #[cfg(test)]
    pub fn rasterize(
        &self,
        outline: &GlyphOutline,
        limits: BackendLimits,
        quality: bool,
    ) -> Result<RasterGlyph> {
        let (bitmap, work) = self.render_raster(outline, limits, quality)?;
        if work.is_some() {
            let mut state = self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Self::record_raster_work(&mut state, work);
        }
        Ok(bitmap)
    }
    fn record_raster_work(state: &mut FaceState, work: Option<RasterWork>) {
        if let Some(work) = work {
            state.stats.rasterizations = state.stats.rasterizations.saturating_add(1);
            state.stats.rgba_peak = state.stats.rgba_peak.max(work.rgba_bytes);
        }
    }
    /// 单字形与批量共享的渲染器，不锁 FaceState；
    /// 批准备通过已有可变状态更新计数，避免互斥锁重入。
    fn render_raster(
        &self,
        outline: &GlyphOutline,
        limits: BackendLimits,
        quality: bool,
    ) -> Result<(RasterGlyph, Option<RasterWork>)> {
        if outline.source != self.source_key()
            || outline.collection_index != self.collection_index()
        {
            return Err(BackendError::Invalid(
                "outline belongs to another font source or TTC face",
            ));
        }
        let Some(bounds) = outline.paint else {
            return Ok((
                RasterGlyph {
                    #[cfg(test)]
                    bounds: None,
                    width: 0,
                    height: 0,
                    alpha: Vec::new(),
                },
                None,
            ));
        };
        let width = bounds.right as f64 - bounds.left as f64;
        let height = bounds.bottom as f64 - bounds.top as f64;
        if !width.is_finite()
            || !height.is_finite()
            || width < 0.0
            || height < 0.0
            || width > limits.raster_dimension as f64
            || height > limits.raster_dimension as f64
        {
            return Err(BackendError::Budget("glyph raster dimensions"));
        }
        let width = width as u16;
        let height = height as u16;
        let pixels = (width as usize)
            .checked_mul(height as usize)
            .ok_or(BackendError::Budget("raster multiplication"))?;
        let rgba_bytes = pixels
            .checked_mul(4)
            .ok_or(BackendError::Budget("RGBA multiplication"))?;
        if rgba_bytes
            .checked_add(pixels)
            .is_none_or(|b| b > limits.raster_bytes)
        {
            return Err(BackendError::Budget("RGBA plus R8 scratch"));
        }
        if pixels == 0 {
            return Ok((
                RasterGlyph {
                    #[cfg(test)]
                    bounds: Some(bounds),
                    width,
                    height,
                    alpha: Vec::new(),
                },
                None,
            ));
        }
        let mut rgba = zeroed(rgba_bytes)?;
        let mut alpha = zeroed(pixels)?;
        let mut context = vello_cpu::RenderContext::new(width, height);
        context.set_transform(Affine::translate((
            -(bounds.left as f64),
            -(bounds.top as f64),
        )));
        context.set_paint(vello_cpu::color::OpaqueColor::<vello_cpu::color::Srgb>::WHITE);
        context.fill_path(&outline.path);
        context.flush();
        // 逐字形资源在此有意退役，避免大字形永久固定 Vello strips/tiles 于图集拥有者。
        // 其真实内部峰值仍须通过性能测量验收。
        let mut resources = vello_cpu::Resources::new();
        let target = vello_cpu::PixmapMut::new(width, height, &mut rgba)
            .ok_or(BackendError::Invalid("RGBA target"))?;
        context.render_with(
            target,
            &mut resources,
            vello_cpu::RasterizerSettings {
                render_mode: if quality {
                    vello_cpu::RenderMode::OptimizeQuality
                } else {
                    vello_cpu::RenderMode::OptimizeSpeed
                },
                ..Default::default()
            },
        );
        for (output, pixel) in alpha.iter_mut().zip(rgba.chunks_exact(4)) {
            *output = pixel[3];
        }
        Ok((
            RasterGlyph {
                #[cfg(test)]
                bounds: Some(bounds),
                width,
                height,
                alpha,
            },
            Some(RasterWork { rgba_bytes }),
        ))
    }
}
/// 来源映射回调内的字体借用与基础元数据；生命周期不超出当前来源访问。
struct FaceAccess<'a> {
    font: FontRef<'a>,
    upem: u16,
    glyph_count: u16,
}
impl FaceAccess<'_> {
    fn validate_instance(&self, instance: &InstanceKey) -> Result<()> {
        if !instance.coords.is_empty() && instance.coords.len() != self.font.axes().len() {
            return Err(BackendError::Invalid(
                "variation coordinates do not match face axis order",
            ));
        }
        Ok(())
    }
    fn metrics(&self, instance: &InstanceKey) -> Result<LineMetrics> {
        self.validate_instance(instance)?;
        let coords = instance.location();
        let metrics = self
            .font
            .metrics(Size::new(instance.ppem()), LocationRef::new(&coords));
        if ![metrics.ascent, metrics.descent, metrics.leading]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(BackendError::Invalid("font line metrics"));
        }
        Ok(LineMetrics {
            ascent: metrics.ascent.max(0.0),
            descent: (-metrics.descent).max(0.0),
            leading: metrics.leading,
        })
    }
}
/// 批量边界查询的单字形结果，仅保存墨迹/绘制矩形，不保存路径。
#[derive(Clone, Copy)]
pub(super) struct GlyphBounds {
    pub glyph: u32,
    pub ink: Option<Bounds>,
    pub paint: Option<Bounds>,
}
/// 当前字形的暂存轮廓与来源/实例证明，栅格化后逐字形释放。
pub(super) struct GlyphOutline {
    path: BezPath,
    source: uuid::Uuid,
    collection_index: u32,
    #[cfg(test)]
    pub instance: InstanceKey,
    pub ink: Option<Bounds>,
    pub paint: Option<Bounds>,
}
/// 当前字形的灰度像素与尺寸；提交图集后释放，不成为第二份持久位图缓存。
pub(super) struct RasterGlyph {
    #[cfg(test)]
    pub bounds: Option<Bounds>,
    pub width: u16,
    pub height: u16,
    pub alpha: Vec<u8>,
}

#[path = "backend_glyf.rs"]
mod glyf;
pub(super) use glyf::is_ignorable;
use glyf::*;

#[cfg(test)]
#[path = "backend_tests.rs"]
mod backend_tests;
