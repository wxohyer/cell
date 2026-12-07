//! 字体注册、字族匹配与后备链解析。

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, OnceLock},
};

use super::backend::BackendFace;
#[cfg(test)]
use super::backend::BackendFace as Font;
use super::{
    cache::{BackendCacheResidency, BackendCacheStats, BackendFaceCache},
    data::{FaceBytes, FaceData},
};
use unicode_segmentation::UnicodeSegmentation;

use super::{FontId, FontLoadError};

const BUILTIN_FAMILY: &str = "Cell SimSun Fallback";
const UI_FAMILY: &str = "Cell Inter";
const MONOSPACE_FAMILY: &str = "Cell JetBrains Mono";
/// 显式数学专用字族，不加入普通 UI 后备链。
pub(crate) const MATH_FAMILY: &str = "Cell Math";
include!(concat!(env!("OUT_DIR"), "/bundled_fonts.rs"));

/// 目录拥有的不可变来源载荷。平台映射/数据库堆不可观测，不报告为零；
/// TTC 字体面共享应用字节拥有者。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FontSourceMemoryStats {
    pub registered_faces: usize,
    pub source_faces: usize,
    pub static_owners: usize,
    pub static_bytes: usize,
    pub application_owners: usize,
    pub application_bytes: usize,
    pub system_face_sources: usize,
    pub opaque_system_heap_bytes: Option<usize>,
}

/// 已注册字体面的来源；多个字体使用相同字族名时按此顺序解析。
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FontSourceKind {
    Application,
    System,
    BuiltIn,
}

/// 样式与字体请求接受的通用字族和命名字族选择器。
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum FontFamily {
    Named(String),
    SystemUi,
    SansSerif,
    Monospace,
}

impl FontFamily {
    /// 创建命名字族选择器，实际匹配在解析请求时执行。
    pub fn named(name: impl Into<String>) -> Self {
        Self::Named(name.into())
    }
}

/// 按优先级排列、类似 CSS 的字族列表。
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct FontFamilyList(Vec<FontFamily>);

impl FontFamilyList {
    pub fn new(families: impl IntoIterator<Item = FontFamily>) -> Self {
        Self(families.into_iter().collect())
    }

    /// 创建通用系统 UI 字族请求。
    pub fn system_ui() -> Self {
        Self(vec![FontFamily::SystemUi, FontFamily::SansSerif])
    }

    /// 创建通用等宽字族请求。
    pub fn monospace() -> Self {
        Self(vec![FontFamily::Monospace])
    }

    /// 读取列表中的字族优先顺序。
    pub fn families(&self) -> &[FontFamily] {
        &self.0
    }

    /// 解析 EUI 所需的 CSS `font-family` 子集，
    /// 保留带引号名称、逗号分隔后备项与通用系统字族。
    pub fn parse_css(value: &str) -> Result<Self, FontLoadError> {
        let mut families = Vec::new();
        for raw in value.split(',') {
            let name = raw.trim().trim_matches(['\'', '"']);
            if name.is_empty() {
                return Err(FontLoadError::InvalidFamilyList);
            }
            let family = match name.to_ascii_lowercase().as_str() {
                "system-ui" => FontFamily::SystemUi,
                "sans-serif" => FontFamily::SansSerif,
                "monospace" => FontFamily::Monospace,
                _ => FontFamily::Named(name.to_owned()),
            };
            families.push(family);
        }
        if families.is_empty() {
            return Err(FontLoadError::InvalidFamilyList);
        }
        Ok(Self(families))
    }
}

/// 控件与主题消费的语义排版角色。
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum FontRole {
    #[default]
    Ui,
    Body,
    Title,
    Code,
    Monospace,
}

/// 匹配字重的数值令牌；提供常用 400/600/700 常量。
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FontWeight(pub u16);

impl FontWeight {
    pub const REGULAR: Self = Self(400);
    pub const SEMIBOLD: Self = Self(600);
    pub const BOLD: Self = Self(700);
}

/// 字体面匹配时采用的常规或斜体样式。
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum FontStyle {
    #[default]
    Normal,
    Italic,
}

/// 布局与后备选择使用的字体请求。
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct FontRequest {
    pub role: FontRole,
    pub families: Option<FontFamilyList>,
    pub weight: FontWeight,
    pub style: FontStyle,
}

impl FontRequest {
    /// 以语义字体角色创建默认字重和样式的请求。
    pub fn role(role: FontRole) -> Self {
        Self {
            role,
            families: None,
            weight: FontWeight::REGULAR,
            style: FontStyle::Normal,
        }
    }

    /// 以显式字族优先列表创建字体请求。
    pub fn families(families: FontFamilyList) -> Self {
        Self {
            role: FontRole::Ui,
            families: Some(families),
            weight: FontWeight::REGULAR,
            style: FontStyle::Normal,
        }
    }

    /// 设置匹配字重，保留请求的其余选择条件。
    pub fn with_weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    /// 设置匹配字体样式，保留字族和语义角色。
    pub fn with_style(mut self, style: FontStyle) -> Self {
        self.style = style;
        self
    }
}

impl Default for FontRequest {
    fn default() -> Self {
        Self::role(FontRole::Ui)
    }
}

/// 字体解析结果的精确匹配、后备层级或未解析状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FontResolutionStatus {
    Exact,
    Fallback,
    BuiltInFallback,
    Unresolved,
}

/// 一次字体请求解析的诊断结果，关联本地 FontId、字族和来源，不拥有字形像素。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FontResolution {
    pub font: Option<FontId>,
    pub family: Option<String>,
    pub source: Option<FontSourceKind>,
    pub status: FontResolutionStatus,
}

/// 平台字体发现过程中产生的非致命诊断。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FontRegistrationReport {
    pub registered: usize,
    pub skipped: usize,
    pub warnings: Vec<String>,
}

/// 目录中的单字体面元数据，别名、字重与样式共享不可变 FaceData。
#[derive(Clone)]
struct FontFace {
    family_names: Vec<String>,
    source: FontSourceKind,
    weight: FontWeight,
    style: FontStyle,
    data: Arc<FaceData>,
}

/// 拥有已注册字体面及来源元数据的目录；不承担逐帧布局或像素准备。
#[derive(Clone, Default)]
pub struct FontDatabase {
    faces: Vec<FontFace>,
}

impl FontDatabase {
    /// 读取目录已注册字体面数量。
    pub fn len(&self) -> usize {
        self.faces.len()
    }

    /// 查询目录是否尚无字体面。
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    fn register_data(
        &mut self,
        family: String,
        source: FontSourceKind,
        data: Arc<FaceData>,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<FontId, FontLoadError> {
        let index = u16::try_from(self.faces.len()).map_err(|_| FontLoadError::TooManyFonts)?;
        self.faces.push(FontFace {
            family_names: vec![family],
            source,
            weight,
            style,
            data,
        });
        Ok(FontId(index))
    }

    fn application_data(
        &self,
        bytes: &[u8],
        collection_index: u32,
    ) -> Result<Arc<FaceData>, FontLoadError> {
        if bytes.len() > super::backend::BackendLimits::default().source_bytes {
            return Err(FontLoadError::AtlasCapacity);
        }
        // 这是注册阶段，不是逐帧执行。比较精确不可变字节，
        // 复用同一字体面的别名/样式，不依赖有损哈希或字族名称缓存 key。
        if let Some(face) = self
            .faces
            .iter()
            .find(|face| face.data.same_application(bytes, collection_index))
        {
            return Ok(face.data.clone());
        }
        let owner = self
            .faces
            .iter()
            .find_map(|face| face.data.shared_application_bytes(bytes))
            .unwrap_or_else(|| FaceBytes::Application(Arc::from(bytes)));
        // 新的 TTC 字体面保留自身 UUID/index；同一面的别名共享同一 FaceData，
        // 不同字体面仅共享不可变来源字节。
        FaceData::new(owner, collection_index)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn add_alias(&mut self, id: FontId, family: &str) {
        let Some(face) = self.faces.get_mut(id.0 as usize) else {
            return;
        };
        if !face
            .family_names
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(family))
        {
            face.family_names.push(family.to_owned());
        }
    }

    fn data(&self, id: FontId) -> Option<&Arc<FaceData>> {
        self.faces.get(id.0 as usize).map(|face| &face.data)
    }
}

// FontId 只在当前目录内有效。克隆目录后，两个管理器可以独立注册字体。
struct RequestChains(Mutex<lru::LruCache<FontRequest, Arc<[FontId]>>>);

impl Default for RequestChains {
    fn default() -> Self {
        Self(Mutex::new(lru::LruCache::sparse(
            const { std::num::NonZeroUsize::new(64).unwrap() },
        )))
    }
}

impl Clone for RequestChains {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl RequestChains {
    fn clear(&mut self) {
        self.0.get_mut().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// 平台无关字体服务，拥有注册目录并解析确定性的后备链。
/// 平台发现保持在窄 cfg 适配器中；布局与绘制共享其来源身份，不另建字体目录。
#[derive(Clone)]
pub struct FontManager {
    database: FontDatabase,
    system_ui: Vec<FontId>,
    system_fallbacks: Vec<FontId>,
    monospace: Vec<FontId>,
    built_in: Option<FontId>,
    system_fonts_registered: bool,
    defaults: [FontFamilyList; 5],
    cache: Arc<BackendFaceCache>,
    request_chains: RequestChains,
}

impl Drop for FontManager {
    fn drop(&mut self) {
        self.database.faces.clear();
        self.cache.retire_idle();
    }
}

impl FontManager {
    /// 创建具有确定性 UI、等宽字体和最终 Cell 内置 CJK 后备的管理器。
    /// 损坏的内置字体会被跳过，避免阻止 UI 启动。
    pub fn new() -> Self {
        let mut manager = Self::empty();
        manager.register_bundled_defaults();
        if let Ok(data) = bundled_source(Bundled::Chinese)
            && let Ok(id) = manager.database.register_data(
                BUILTIN_FAMILY.to_owned(),
                FontSourceKind::BuiltIn,
                data,
                FontWeight::REGULAR,
                FontStyle::Normal,
            )
        {
            manager.built_in = Some(id);
        }
        // 在原五个内置字体后追加，保持 FontId 稳定。
        // 注册仅保留不可变字节和元数据，轮廓保持惰性。
        manager.register_bundled_math();
        manager
    }

    fn register_bundled_math(&mut self) {
        for (source, style) in [
            (Bundled::MathRegular, FontStyle::Normal),
            (Bundled::MathItalic, FontStyle::Italic),
        ] {
            if let Ok(data) = bundled_source(source) {
                let _ = self.database.register_data(
                    MATH_FAMILY.to_owned(),
                    FontSourceKind::Application,
                    data,
                    FontWeight::REGULAR,
                    style,
                );
            }
        }
    }

    fn register_bundled_defaults(&mut self) {
        for (source, weight, monospace) in [
            (Bundled::UiRegular, FontWeight::REGULAR, false),
            (Bundled::UiSemibold, FontWeight::SEMIBOLD, false),
            (Bundled::MonoRegular, FontWeight::REGULAR, true),
            (Bundled::MonoSemibold, FontWeight::SEMIBOLD, true),
        ] {
            if let Ok(data) = bundled_source(source)
                && let Ok(id) = self.database.register_data(
                    if monospace {
                        MONOSPACE_FAMILY
                    } else {
                        UI_FAMILY
                    }
                    .to_owned(),
                    FontSourceKind::Application,
                    data,
                    weight,
                    FontStyle::Normal,
                )
            {
                if monospace {
                    self.push_monospace(id);
                } else {
                    self.push_system_ui(id);
                }
            }
        }
    }

    /// 创建无字体面的管理器，仍初始化角色默认字族；用于显式控制字体来源的宿主。
    pub fn empty() -> Self {
        Self {
            database: FontDatabase::default(),
            system_ui: Vec::new(),
            system_fallbacks: Vec::new(),
            monospace: Vec::new(),
            built_in: None,
            system_fonts_registered: false,
            cache: BackendFaceCache::shared(),
            request_chains: RequestChains::default(),
            defaults: std::array::from_fn(|index| {
                if index == FontRole::Monospace as usize || index == FontRole::Code as usize {
                    FontFamilyList::monospace()
                } else {
                    FontFamilyList::system_ui()
                }
            }),
        }
    }

    /// 创建 EUI 场景复用的缓存平台默认管理器。
    pub fn platform_default() -> Self {
        static PLATFORM_DEFAULT: OnceLock<FontManager> = OnceLock::new();
        PLATFORM_DEFAULT
            .get_or_init(|| {
                let mut manager = Self::new();
                let _ = manager.register_system_fonts();
                manager
            })
            .clone()
    }

    /// 只读访问注册目录，不准备后端或像素。
    pub fn database(&self) -> &FontDatabase {
        &self.database
    }

    /// 以默认常规字重和样式注册应用字体，返回管理器本地 FontId。
    pub fn register_font(
        &mut self,
        family: impl Into<String>,
        bytes: &[u8],
    ) -> Result<FontId, FontLoadError> {
        self.register_font_variant(family, bytes, FontWeight::REGULAR, FontStyle::Normal)
    }

    /// 以指定字重和样式注册字体面，校验来源并复用相同不可变字体数据。
    pub fn register_font_variant(
        &mut self,
        family: impl Into<String>,
        bytes: &[u8],
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<FontId, FontLoadError> {
        let _retirement = self.backend_scope();
        let data = self.database.application_data(bytes, 0)?;
        // 显式注册立即校验必需表和可缩放轮廓格式；
        // 整形数据、hint 实例和单个轮廓仍惰性构造。
        self.cache.acquire(&data)?;
        self.request_chains.clear();
        self.database.register_data(
            family.into(),
            FontSourceKind::Application,
            data,
            weight,
            style,
        )
    }

    /// 注册集合中的指定字体面；保留独立集合索引，必需元数据校验失败不加入目录。
    pub fn register_font_collection_face(
        &mut self,
        family: impl Into<String>,
        bytes: &[u8],
        collection_index: u32,
    ) -> Result<FontId, FontLoadError> {
        let _retirement = self.backend_scope();
        let data = self.database.application_data(bytes, collection_index)?;
        self.cache.acquire(&data)?;
        self.request_chains.clear();
        self.database.register_data(
            family.into(),
            FontSourceKind::Application,
            data,
            FontWeight::REGULAR,
            FontStyle::Normal,
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn register_system_face(
        &mut self,
        family: &str,
        database: Arc<fontdb::Database>,
        id: fontdb::ID,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<FontId, FontLoadError> {
        let data = super::data::system_data(database, id)?;
        self.request_chains.clear();
        self.database.register_data(
            family.to_owned(),
            FontSourceKind::System,
            data,
            weight,
            style,
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn add_family_alias(&mut self, id: FontId, family: &str) {
        self.request_chains.clear();
        self.database.add_alias(id, family);
    }

    /// 替换指定语义角色的默认字族列表；通过 Scene/FontAtlas 配置入口调用以传播缓存失效。
    pub fn set_default_family(&mut self, role: FontRole, families: FontFamilyList) {
        self.request_chains.clear();
        self.defaults[role as usize] = families;
    }

    /// 读取某个语义角色的默认字族优先列表。
    pub fn default_family(&self, role: FontRole) -> &FontFamilyList {
        &self.defaults[role as usize]
    }

    /// 按请求顺序解析首个可用字体，返回精确匹配或后备诊断，不生成字形像素。
    pub fn resolve_font(&self, request: &FontRequest) -> FontResolution {
        let requested = self.resolve_requested_chain(request);
        if let Some(id) = requested.first().copied() {
            return self.resolution_for(Some(id), false);
        }
        let chain = self.resolve_chain(request);
        self.resolution_for(chain.first().copied(), true)
    }

    /// 为单个字符查询确定性后备结果；完整字素簇的正式选择由布局后端负责。
    pub fn resolve_fallback(&self, request: &FontRequest, character: char) -> FontResolution {
        let requested = self.resolve_requested_chain(request);
        let requested_ids = requested.iter().copied().collect::<HashSet<_>>();
        let chain = self.resolve_chain(request);
        for &id in chain.iter() {
            if self
                .database
                .data(id)
                .and_then(|data| data.covered(&[character]).ok())
                .is_some_and(|coverage| coverage[0])
            {
                return self.resolution_for(Some(id), !requested_ids.contains(&id));
            }
        }
        self.resolution_for(None, true)
    }

    /// 把请求解析为去重且有序的管理器本地字体链，供同一逻辑测量入口使用。
    pub(crate) fn resolve_chain(&self, request: &FontRequest) -> Arc<[FontId]> {
        let mut chains = self
            .request_chains
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(chain) = chains.get(request) {
            return Arc::clone(chain);
        }
        let mut result = self.resolve_requested_chain(request);
        result.extend(self.sorted_faces(&self.system_ui, request));
        result.extend(self.system_fallbacks.iter().copied());
        if let Some(id) = self.built_in {
            result.push(id);
        }
        deduplicate(&mut result);
        let chain: Arc<[FontId]> = result.into();
        chains.put(request.clone(), Arc::clone(&chain));
        chain
    }

    fn resolve_requested_chain(&self, request: &FontRequest) -> Vec<FontId> {
        let families = request
            .families
            .as_ref()
            .unwrap_or_else(|| self.default_family(request.role));
        let mut result = Vec::new();
        for family in families.families() {
            match family {
                FontFamily::Named(name) => {
                    let mut matches = self
                        .database
                        .faces
                        .iter()
                        .enumerate()
                        .filter(|(_, face)| {
                            face.family_names
                                .iter()
                                .any(|candidate| candidate.eq_ignore_ascii_case(name))
                        })
                        .collect::<Vec<_>>();
                    matches.sort_by_key(|(_, face)| face_rank(face, request));
                    result.extend(matches.into_iter().map(|(index, _)| FontId(index as u16)));
                }
                FontFamily::SystemUi | FontFamily::SansSerif => {
                    result.extend(self.sorted_faces(&self.system_ui, request));
                }
                FontFamily::Monospace => {
                    result.extend(self.sorted_faces(&self.monospace, request));
                }
            }
        }
        deduplicate(&mut result);
        result
    }

    fn sorted_faces(&self, ids: &[FontId], request: &FontRequest) -> Vec<FontId> {
        let mut ids = ids.to_vec();
        ids.sort_by_key(|id| {
            self.database
                .faces
                .get(id.0 as usize)
                .map(|face| face_rank(face, request))
                .unwrap_or((FontSourceKind::BuiltIn, 1, u16::MAX))
        });
        ids
    }

    /// cmap 校验将缺字与来源不可用区分开。
    pub(crate) fn try_formula_text_supported(
        &self,
        text: &str,
        request: &FontRequest,
    ) -> Result<bool, FontLoadError> {
        if text.len() > super::backend::BackendLimits::default().text_bytes {
            return Err(FontLoadError::AtlasCapacity);
        }
        let mut remaining: Vec<&str> = text
            .graphemes(true)
            .filter(|g| !g.chars().all(char::is_control))
            .collect();
        if remaining.is_empty() {
            return Ok(true);
        }
        let mut source_error = None;
        let chain = self.resolve_chain(request);
        if chain.len() > super::backend::BackendLimits::default().faces {
            return Err(FontLoadError::AtlasCapacity);
        }
        for &id in chain.iter() {
            let Some(data) = self.database.data(id) else {
                continue;
            };
            match data.covered_clusters(&remaining) {
                Ok(covered) => {
                    remaining = remaining
                        .into_iter()
                        .zip(covered)
                        .filter_map(|(c, present)| (!present).then_some(c))
                        .collect();
                    if remaining.is_empty() {
                        return Ok(true);
                    }
                }
                Err(error) => source_error = Some(error),
            }
        }
        if remaining.is_empty() {
            Ok(true)
        } else if let Some(error) = source_error {
            Err(error)
        } else {
            Ok(false)
        }
    }

    pub(crate) fn chain_with_primary(&self, primary: FontId) -> Vec<FontId> {
        let mut result = vec![primary];
        result.extend_from_slice(&self.resolve_chain(&FontRequest::default()));
        deduplicate(&mut result);
        result
    }

    /// 按目录来源身份取得惰性后端租约，不预先展开全部后备字体。
    pub(super) fn backend_face(&self, id: FontId) -> Result<Arc<BackendFace>, FontLoadError> {
        let source = self.database.data(id).ok_or(FontLoadError::Invalid(
            "font identity is not registered in this atlas",
        ))?;
        self.cache.acquire_candidate(source)
    }
    /// 建立后端缓存活动作用域，推迟自动清理，直到对应租约批处理结束。
    pub(super) fn backend_scope(&self) -> super::cache::BackendCacheScope {
        self.cache.scope()
    }
    /// 校验本地 FontId 是否仍对应同一不可变来源 UUID 和集合索引。
    pub(super) fn matches_source(&self, id: FontId, key: uuid::Uuid, index: u32) -> bool {
        self.database
            .data(id)
            .is_some_and(|source| source.key == key && source.collection_index == index)
    }
    /// 查询本地字体面的稳定来源 UUID。
    pub(super) fn source_identity(&self, id: FontId) -> Option<uuid::Uuid> {
        self.database.data(id).map(|source| source.key)
    }
    #[cfg(test)]
    pub(super) fn candidate_source(&self, id: FontId) -> Result<Arc<FaceData>, FontLoadError> {
        self.database
            .data(id)
            .cloned()
            .ok_or(FontLoadError::Invalid("font identity is not registered"))
    }

    /// 返回实际字体后端组合的诊断名称。
    pub fn backend_name(&self) -> &'static str {
        "skrifa-harfrust-vello-cpu"
    }
    /// 显式空闲/压力操作；不移除目录身份或调用者仍持有的 Arc。
    pub fn trim_unused_backend_faces(&self) -> usize {
        self.cache.trim_unused()
    }

    /// 读取共享后端缓存的累计工作统计。
    pub fn backend_cache_stats(&self) -> BackendCacheStats {
        self.cache.backend_stats()
    }
    /// 读取共享后端缓存当前可观察驻留量。
    pub fn backend_residency(&self) -> BackendCacheResidency {
        self.cache.residency()
    }
    /// 对不可变来源身份和共享字节去重计数；系统数据库内部堆保持未知。
    pub fn source_memory_stats(&self) -> FontSourceMemoryStats {
        let mut stats = FontSourceMemoryStats {
            registered_faces: self.database.faces.len(),
            ..Default::default()
        };
        let mut faces = HashSet::new();
        let mut statics = HashSet::new();
        let mut applications = HashSet::new();
        for face in &self.database.faces {
            if !faces.insert(face.data.key) {
                continue;
            }
            match &face.data.bytes {
                FaceBytes::Static(bytes) => {
                    if statics.insert((bytes.as_ptr() as usize, bytes.len())) {
                        stats.static_owners += 1;
                        stats.static_bytes = stats.static_bytes.saturating_add(bytes.len());
                    }
                }
                FaceBytes::Application(bytes) => {
                    if applications.insert((bytes.as_ptr() as usize, bytes.len())) {
                        stats.application_owners += 1;
                        stats.application_bytes =
                            stats.application_bytes.saturating_add(bytes.len());
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                FaceBytes::System { .. } => stats.system_face_sources += 1,
            }
        }
        stats.source_faces = faces.len();
        stats.opaque_system_heap_bytes = if stats.system_face_sources == 0 {
            Some(0)
        } else {
            None
        };
        stats
    }
    /// 按实际使用的本地字体链更新缓存新近度，不创建额外来源拥有者。
    pub(crate) fn touch_backend_faces(&self, ids: impl IntoIterator<Item = FontId>) {
        self.cache.touch(
            ids.into_iter()
                .filter_map(|id| self.database.data(id).map(|data| data.key)),
        );
    }

    #[cfg(test)]
    pub(super) fn isolate_parsed_cache(&mut self) {
        self.cache = BackendFaceCache::isolated();
        // 后端拥有者按不可变来源身份共享，不依赖元数据缓存实例。
        // 统计敏感测试采用独立身份，仍保留别名、字节和平台适配器，不复制字体字节。
        let mut identities = std::collections::HashMap::new();
        for face in &mut self.database.faces {
            let data = identities.entry(face.data.key).or_insert_with(|| {
                let bytes = match &face.data.bytes {
                    FaceBytes::Static(bytes) => FaceBytes::Static(bytes),
                    FaceBytes::Application(bytes) => FaceBytes::Application(bytes.clone()),
                    #[cfg(not(target_arch = "wasm32"))]
                    FaceBytes::System {
                        database,
                        id,
                        stamp,
                    } => FaceBytes::System {
                        database: database.clone(),
                        id: *id,
                        stamp: stamp.clone(),
                    },
                };
                Arc::new(FaceData {
                    key: uuid::Uuid::new_v4(),
                    collection_index: face.data.collection_index,
                    bytes,
                })
            });
            face.data = data.clone();
        }
    }

    #[cfg(test)]
    pub(super) fn prepare_text(
        &self,
        text: &str,
        chain: &[FontId],
    ) -> Result<PreparedFonts, FontLoadError> {
        let mut candidates = chain
            .iter()
            .copied()
            .filter(|id| self.database.data(*id).is_some())
            .collect::<Vec<_>>();
        let mut last_error = FontLoadError::Invalid("no usable font face is registered");
        loop {
            if candidates.is_empty() {
                return Err(last_error);
            }
            let mut selected = std::collections::HashMap::new();
            let mut unresolved = text
                .chars()
                .filter(|c| !c.is_control())
                .collect::<HashSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            let mut invalid = Vec::new();
            for id in &candidates {
                if unresolved.is_empty() {
                    break;
                }
                let data = self.database.data(*id).unwrap();
                match data.covered(&unresolved) {
                    Ok(covered) => {
                        let mut remaining = Vec::new();
                        for (character, covered) in unresolved.into_iter().zip(covered) {
                            if covered {
                                selected.insert(character, *id);
                            } else {
                                remaining.push(character);
                            }
                        }
                        unresolved = remaining;
                    }
                    Err(error) => {
                        invalid.push(*id);
                        last_error = error;
                    }
                }
            }
            if !invalid.is_empty() {
                candidates.retain(|id| !invalid.contains(id));
                continue;
            }
            let last = *candidates.last().unwrap();
            for character in unresolved {
                selected.insert(character, last);
            }
            for character in text.chars().filter(|c| c.is_control()) {
                selected.insert(character, candidates[0]);
            }
            let mut ids = selected.values().copied().collect::<Vec<_>>();
            ids.sort_by_key(|id| id.0);
            ids.dedup();
            let mut fonts = Vec::new();
            for id in &ids {
                match self.backend_face(*id) {
                    Ok(font) => fonts.push(font),
                    Err(error) => {
                        invalid.push(*id);
                        last_error = error;
                    }
                }
            }
            if !invalid.is_empty() {
                drop(fonts);
                candidates.retain(|id| !invalid.contains(id));
                continue;
            }
            return Ok(PreparedFonts {
                ids,
                fonts,
                selected,
            });
        }
    }

    /// 至多执行一次窄平台字体发现；后续调用返回空报告，不重复注册。
    pub fn register_system_fonts(&mut self) -> FontRegistrationReport {
        if self.system_fonts_registered {
            return FontRegistrationReport::default();
        }
        let report = super::system::register_system_fonts(self);
        self.system_fonts_registered = true;
        report
    }

    pub(crate) fn push_system_ui(&mut self, id: FontId) {
        self.request_chains.clear();
        self.system_ui.push(id);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn push_system_fallback(&mut self, id: FontId) {
        self.request_chains.clear();
        self.system_fallbacks.push(id);
    }

    pub(crate) fn push_monospace(&mut self, id: FontId) {
        self.request_chains.clear();
        self.monospace.push(id);
    }

    fn resolution_for(&self, id: Option<FontId>, fallback: bool) -> FontResolution {
        let Some(id) = id else {
            return FontResolution {
                font: None,
                family: None,
                source: None,
                status: FontResolutionStatus::Unresolved,
            };
        };
        let Some(face) = self.database.faces.get(id.0 as usize) else {
            return FontResolution {
                font: None,
                family: None,
                source: None,
                status: FontResolutionStatus::Unresolved,
            };
        };
        let status = if face.source == FontSourceKind::BuiltIn {
            FontResolutionStatus::BuiltInFallback
        } else if fallback {
            FontResolutionStatus::Fallback
        } else {
            FontResolutionStatus::Exact
        };
        FontResolution {
            font: Some(id),
            family: face.family_names.first().cloned(),
            source: Some(face.source),
            status,
        }
    }
}

impl Default for FontManager {
    fn default() -> Self {
        Self::platform_default()
    }
}

/// 原生来源适配器回归夹具。测试运行器将 TMPDIR 放入生成物根目录；
/// 字节来自未修改内置字体，不替换目录。
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) struct FontSourceRecoveryFixture {
    pub manager: FontManager,
    pub primary: FontId,
    pub fallback: FontId,
    pub primary_source: uuid::Uuid,
    directory: std::path::PathBuf,
    path: std::path::PathBuf,
    hidden: std::path::PathBuf,
}
#[cfg(all(test, not(target_arch = "wasm32")))]
impl FontSourceRecoveryFixture {
    pub(crate) fn new(label: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("cell-font-source-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("primary.ttf");
        let hidden = directory.join("primary-unavailable.ttf");
        std::fs::write(&path, MONOSPACE_REGULAR_FONT).unwrap();
        let mut database = fontdb::Database::new();
        database.load_font_file(&path).unwrap();
        let id = database.faces().next().unwrap().id;
        let mut manager = FontManager::empty();
        manager.cache = BackendFaceCache::isolated();
        let primary = manager
            .register_system_face(
                "Transient Mono",
                Arc::new(database),
                id,
                FontWeight::REGULAR,
                FontStyle::Normal,
            )
            .unwrap();
        let fallback = manager
            .register_font("Stable Inter", UI_REGULAR_FONT)
            .unwrap();
        manager.set_default_family(FontRole::Ui, Self::families());
        let primary_source = manager.source_identity(primary).unwrap();
        let _ = label; // 接受描述性测试标签，但不将其用作文件系统路径。
        Self {
            manager,
            primary,
            fallback,
            primary_source,
            directory,
            path,
            hidden,
        }
    }
    /// 读取列表中的字族优先顺序。
    pub(crate) fn families() -> FontFamilyList {
        FontFamilyList::new([
            FontFamily::named("Transient Mono"),
            FontFamily::named("Stable Inter"),
        ])
    }
    pub(crate) fn primary_file_path(&self) -> &std::path::Path {
        &self.path
    }
    pub(crate) fn reloaded_manager(&self) -> FontManager {
        let mut database = fontdb::Database::new();
        database.load_font_file(&self.path).unwrap();
        let id = database.faces().next().unwrap().id;
        let mut manager = FontManager::empty();
        manager.cache = BackendFaceCache::isolated();
        let primary = manager
            .register_system_face(
                "Transient Mono",
                Arc::new(database),
                id,
                FontWeight::REGULAR,
                FontStyle::Normal,
            )
            .unwrap();
        manager.set_default_family(
            FontRole::Ui,
            FontFamilyList::new([FontFamily::named("Transient Mono")]),
        );
        assert_eq!(primary, FontId(0));
        manager
    }
    pub(crate) fn hide(&self) {
        std::fs::rename(&self.path, &self.hidden).unwrap();
    }
    pub(crate) fn restore(&self) {
        std::fs::rename(&self.hidden, &self.path).unwrap();
    }
}
#[cfg(all(test, not(target_arch = "wasm32")))]
impl Drop for FontSourceRecoveryFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn face_rank(face: &FontFace, request: &FontRequest) -> (FontSourceKind, u8, u16) {
    (
        face.source,
        u8::from(face.style != request.style),
        face.weight.0.abs_diff(request.weight.0),
    )
}

fn deduplicate(ids: &mut Vec<FontId>) {
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(*id));
}

/// 内置字体资源索引，供稳定默认目录和测试夹具定位不可变源字节。
#[derive(Clone, Copy)]
enum Bundled {
    UiRegular,
    UiSemibold,
    MonoRegular,
    MonoSemibold,
    Chinese,
    MathRegular,
    MathItalic,
}
fn bundled_source(which: Bundled) -> Result<Arc<FaceData>, FontLoadError> {
    static SOURCES: OnceLock<[Result<Arc<FaceData>, FontLoadError>; 7]> = OnceLock::new();
    SOURCES.get_or_init(|| {
        [
            UI_REGULAR_FONT,
            UI_SEMIBOLD_FONT,
            MONOSPACE_REGULAR_FONT,
            MONOSPACE_SEMIBOLD_FONT,
            BUILTIN_FONT,
            MATH_REGULAR_FONT,
            MATH_ITALIC_FONT,
        ]
        .map(|bytes| FaceData::new(FaceBytes::Static(bytes), 0))
    })[which as usize]
        .clone()
}

/// 仅供测试的字体准备结果，拥有选中字体租约及字符到本地 FontId 的映射。
#[cfg(test)]
pub(super) struct PreparedFonts {
    pub ids: Vec<FontId>,
    pub fonts: Vec<Arc<Font>>,
    pub selected: std::collections::HashMap<char, FontId>,
}
#[cfg(test)]
impl PreparedFonts {
    pub fn dense_index(&self, character: char) -> usize {
        self.ids
            .iter()
            .position(|id| Some(id) == self.selected.get(&character))
            .unwrap_or(0)
    }
}
#[cfg(test)]
pub(super) fn test_font_bytes() -> &'static [u8] {
    UI_REGULAR_FONT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_chain_reuses_results_until_its_own_catalog_changes() {
        let mut manager = FontManager::new();
        let request = FontRequest::default();
        let ui = manager.resolve_chain(&request);
        assert!(Arc::ptr_eq(&ui, &manager.resolve_chain(&request)));

        let snapshot = manager.clone();
        manager.set_default_family(FontRole::Ui, FontFamilyList::monospace());
        let mono = manager.resolve_chain(&request);
        assert_ne!(ui.first(), mono.first());
        assert_eq!(snapshot.resolve_chain(&request), ui);

        let named = FontRequest::families(FontFamilyList::new([FontFamily::named("New Face")]));
        let previous = manager.resolve_chain(&named);
        let id = manager.register_font("New Face", UI_REGULAR_FONT).unwrap();
        assert_ne!(previous.first(), Some(&id));
        assert_eq!(manager.resolve_chain(&named).first(), Some(&id));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn same_source_rename_recovery_retries_same_text_instead_of_retaining_fallback_layout() {
        let fixture = FontSourceRecoveryFixture::new("logical-cache-source-recovery");
        let mut atlas = super::super::FontAtlas::with_manager(fixture.manager.clone());
        let stamp = atlas.measurement_stamp();
        fixture.hide();
        let fallback = atlas
            .try_measure_text_with_request_and_options(
                "iiiiWW",
                19.0,
                super::super::TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        assert!(!fallback.is_reusable());
        assert!(!fallback.source_diagnostics.is_empty());
        assert!(
            fallback
                .glyphs
                .iter()
                .all(|glyph| glyph.key.font_id == fixture.fallback.0)
        );
        assert_eq!(atlas.text_layout_cache_stats().2, 0);
        fixture.restore();
        assert_eq!(
            atlas.font_manager().source_identity(fixture.primary),
            Some(fixture.primary_source)
        );
        assert_eq!(atlas.measurement_stamp(), stamp);
        let recovered = atlas
            .try_measure_text_with_request_and_options(
                "iiiiWW",
                19.0,
                super::super::TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        assert!(recovered.is_reusable());
        assert!(recovered.source_diagnostics.is_empty());
        assert!(
            recovered
                .glyphs
                .iter()
                .all(|glyph| glyph.key.source == fixture.primary_source)
        );
        assert_ne!(recovered.bounds.width(), fallback.bounds.width());
        let repeated = atlas
            .try_measure_text_with_request_and_options(
                "iiiiWW",
                19.0,
                super::super::TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        assert!(Arc::ptr_eq(&recovered, &repeated));
        assert_eq!(atlas.glyph_rasterizations(), 0);
        assert_eq!(atlas.last_error(), None);
    }

    #[test]
    fn unused_over_budget_fallback_stays_lazy_but_a_required_source_budget_is_not_swallowed() {
        let limits = super::super::backend::BackendLimits::default();
        let mut bytes = vec![0; limits.source_bytes + 1];
        bytes[..UI_REGULAR_FONT.len()].copy_from_slice(UI_REGULAR_FONT);
        // 平台目录可引用有效大字体集合而不展开它。
        // 使用填充构造确定且有界的替代，避免依赖机器特定字体。
        let source = FaceData::new(FaceBytes::Application(Arc::from(bytes)), 0).unwrap();
        let mut manager = FontManager::new();
        manager.cache = BackendFaceCache::isolated();
        let oversized_id = manager
            .database
            .register_data(
                "Oversized".into(),
                FontSourceKind::System,
                source.clone(),
                FontWeight::REGULAR,
                FontStyle::Normal,
            )
            .unwrap();
        // 这是已暂停候选所用的立即预检：
        // 布局尚未发现主字体已覆盖文本就会失败。
        assert!(matches!(
            manager.cache.acquire(&source),
            Err(FontLoadError::AtlasCapacity)
        ));
        let request = FontRequest::families(FontFamilyList::new([
            FontFamily::named(UI_FAMILY),
            FontFamily::named("Oversized"),
        ]));
        let mut atlas = super::super::FontAtlas::with_manager(manager);
        let version = atlas.texture_version();
        let measured = atlas
            .try_measure_text_with_request_and_options(
                "Latin ABC",
                18.0,
                super::super::TextLayoutOptions::default(),
                &request,
            )
            .unwrap();
        assert!(measured.bounds.width() > 0.0);
        assert!(
            measured
                .glyphs
                .iter()
                .all(|glyph| glyph.key.source != source.key)
        );
        assert_eq!(
            atlas
                .font_manager()
                .backend_face(oversized_id)
                .unwrap()
                .stats()
                .source_accesses,
            0
        );
        let required = FontRequest::families(FontFamilyList::new([FontFamily::named("Oversized")]));
        assert_eq!(
            atlas
                .try_measure_text_with_request_and_options(
                    "Latin ABC",
                    18.0,
                    super::super::TextLayoutOptions::default(),
                    &required
                )
                .unwrap_err(),
            FontLoadError::AtlasCapacity
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasCapacity));
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.glyph_rasterizations(), 0);
    }

    #[test]
    fn register_only_manager_drop_releases_its_application_bytes_without_a_layout() {
        let cache = BackendFaceCache::isolated();
        for _ in 0..20 {
            let weak = {
                let mut manager = FontManager::empty();
                manager.cache = cache.clone();
                let id = manager
                    .register_font("Application", UI_REGULAR_FONT)
                    .unwrap();
                Arc::downgrade(&manager.candidate_source(id).unwrap())
            };
            assert!(weak.upgrade().is_none());
            assert_eq!(cache.backend_stats().metadata_faces, 0);
        }
    }

    #[test]
    fn default_catalog_and_cjk_coverage_do_not_expand_any_outlines() {
        let mut manager = FontManager::new();
        manager.isolate_parsed_cache();
        assert_eq!(manager.database().len(), 7);
        assert_eq!(
            manager
                .resolve_fallback(&FontRequest::default(), '中')
                .source,
            Some(FontSourceKind::BuiltIn)
        );
        let coverage = manager.backend_cache_stats();
        assert_eq!(coverage.metadata_builds, 0);
        assert_eq!(coverage.outline_draws, 0);
        assert_eq!(coverage.rasterizations, 0);
        let prepared = manager
            .prepare_text("Latin 123", &manager.resolve_chain(&FontRequest::default()))
            .unwrap();
        assert_eq!(prepared.fonts.len(), 1);
        let prepared_stats = manager.backend_cache_stats();
        assert_eq!(prepared_stats.metadata_builds, 1);
        assert_eq!(prepared_stats.outline_draws, 0);
        assert_eq!(prepared_stats.rasterizations, 0);
        assert_ne!(Some(prepared.ids[0]), manager.built_in);
    }

    #[test]
    fn bundled_math_faces_are_explicit_and_preserve_existing_ui_font_ids() {
        let manager = FontManager::new();
        let families: Vec<_> = manager
            .database
            .faces
            .iter()
            .map(|face| face.family_names[0].as_str())
            .collect();
        assert_eq!(
            &families[..4],
            &[UI_FAMILY, UI_FAMILY, MONOSPACE_FAMILY, MONOSPACE_FAMILY]
        );
        assert_eq!(manager.built_in, Some(FontId(4)));
        assert_eq!(&families[5..], &[MATH_FAMILY, MATH_FAMILY]);
        assert_eq!(
            manager.resolve_font(&FontRequest::default()).font,
            Some(FontId(0))
        );
        assert_eq!(
            manager
                .resolve_font(&FontRequest::role(FontRole::Monospace))
                .font,
            Some(FontId(2))
        );
        for (style, id, text) in [
            (FontStyle::Normal, 5, "0123456789+-=()√Δ∞"),
            (FontStyle::Italic, 6, "abcdefghijklmnopqrstuvwxyzαβγθλπσφω"),
        ] {
            let request =
                FontRequest::families(FontFamilyList::new([FontFamily::named(MATH_FAMILY)]))
                    .with_style(style);
            let resolved = manager.resolve_font(&request);
            assert_eq!(resolved.font, Some(FontId(id)));
            assert_eq!(resolved.family.as_deref(), Some(MATH_FAMILY));
            for ch in text.chars() {
                assert_eq!(
                    manager.resolve_fallback(&request, ch).font,
                    Some(FontId(id)),
                    "{ch} {style:?}"
                );
            }
        }
        // FontManager::new 也是 wasm 目录，不需要平台发现。
        for family in [UI_FAMILY, MONOSPACE_FAMILY] {
            let request = FontRequest::families(FontFamilyList::new([FontFamily::named(family)]));
            assert_eq!(
                manager.resolve_font(&request).family.as_deref(),
                Some(family)
            );
        }
    }

    #[test]
    fn clone_keeps_local_registry_but_shares_selected_parsed_face() {
        let mut manager = FontManager::new();
        manager.cache = BackendFaceCache::isolated();
        let original = manager
            .prepare_text("abc", &manager.resolve_chain(&FontRequest::default()))
            .unwrap();
        let mut cloned = manager.clone();
        cloned.register_font("Local Only", UI_REGULAR_FONT).unwrap();
        assert_eq!(cloned.database().len(), manager.database().len() + 1);
        let request = FontRequest::families(FontFamilyList::new([FontFamily::named("Local Only")]));
        assert_ne!(
            manager.resolve_font(&request).family.as_deref(),
            Some("Local Only")
        );
        let clone_prepared = cloned
            .prepare_text("abc", &cloned.resolve_chain(&request))
            .unwrap();
        assert!(Arc::ptr_eq(&original.fonts[0], &clone_prepared.fonts[0]));
        assert_eq!(manager.backend_cache_stats().metadata_builds, 1);
    }

    #[test]
    fn dense_layout_indices_are_not_stable_font_ids() {
        let mut manager = FontManager::empty();
        manager.cache = BackendFaceCache::isolated();
        manager.register_font("First", UI_REGULAR_FONT).unwrap();
        let last = manager.register_font("Last", UI_SEMIBOLD_FONT).unwrap();
        let prepared = manager.prepare_text("A", &[last]).unwrap();
        assert_eq!(last.0, 1);
        assert_eq!(prepared.ids, [last]);
        assert_eq!(prepared.dense_index('A'), 0);
        assert!(Arc::ptr_eq(
            &prepared.fonts[0],
            &manager.backend_face(last).unwrap()
        ));
        drop(prepared);
        manager.trim_unused_backend_faces();
        assert!(
            manager
                .backend_face(last)
                .unwrap()
                .covers("A", super::super::backend::BackendLimits::default())
                .unwrap()
        );
        assert_eq!(
            manager
                .resolve_font(&FontRequest::families(FontFamilyList::new([
                    FontFamily::named("Last")
                ])))
                .font,
            Some(last)
        );
    }

    #[test]
    fn fixed_latin_coverage_keeps_cjk_and_missing_scalars_out_of_the_primary_face() {
        let source = bundled_source(Bundled::UiRegular).unwrap();
        let samples = ['A', 'z', 'é', '中', '\u{0301}', '🦀', '\u{10ffff}'];
        assert_eq!(
            source.covered(&samples).unwrap(),
            [true, true, true, false, true, false, false]
        );
    }

    #[test]
    fn unavailable_first_face_reaches_valid_fallback_without_reusing_ids() {
        let mut manager = FontManager::empty();
        manager.cache = BackendFaceCache::isolated();
        let broken = manager
            .database
            .register_data(
                "Broken".into(),
                FontSourceKind::System,
                Arc::new(FaceData {
                    key: uuid::Uuid::new_v4(),
                    collection_index: 0,
                    bytes: FaceBytes::Application(Arc::from(&b"invalid font"[..])),
                }),
                FontWeight::REGULAR,
                FontStyle::Normal,
            )
            .unwrap();
        let good = manager.register_font("Good", UI_REGULAR_FONT).unwrap();
        let prepared = manager.prepare_text("abc", &[broken, good]).unwrap();
        assert_eq!(prepared.ids, [good]);
        assert_eq!(broken.0, 0);
        assert_eq!(good.0, 1);
    }

    #[test]
    fn css_family_parser_preserves_named_and_generic_fallbacks() {
        let list = FontFamilyList::parse_css(
            r#""PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif"#,
        )
        .unwrap();
        assert_eq!(list.families().len(), 4);
        assert_eq!(list.families()[0], FontFamily::named("PingFang SC"));
        assert_eq!(list.families()[2], FontFamily::SystemUi);
    }

    #[test]
    fn missing_named_family_reaches_builtin_chinese_fallback() {
        let manager = FontManager::new();
        let request = FontRequest::families(FontFamilyList::new([FontFamily::named("Missing")]));
        let resolution = manager.resolve_fallback(&request, '中');
        assert_eq!(resolution.status, FontResolutionStatus::BuiltInFallback);
        assert_eq!(resolution.source, Some(FontSourceKind::BuiltIn));
    }

    #[test]
    fn missing_scalar_resolution_reports_unresolved_instead_of_claiming_builtin_coverage() {
        let manager = FontManager::new();
        let resolution = manager.resolve_fallback(&FontRequest::default(), '\u{10ffff}');
        assert_eq!(resolution.status, FontResolutionStatus::Unresolved);
        assert_eq!(resolution.font, None);
        assert_eq!(resolution.source, None);
    }

    #[test]
    fn bundled_ui_font_is_the_cross_platform_latin_default() {
        let manager = FontManager::new();
        let resolution = manager.resolve_fallback(&FontRequest::default(), 'A');
        assert_eq!(resolution.family.as_deref(), Some(UI_FAMILY));
        assert_eq!(resolution.source, Some(FontSourceKind::Application));
        assert_eq!(resolution.status, FontResolutionStatus::Exact);
    }

    #[test]
    fn bundled_monospace_font_is_the_cross_platform_code_default() {
        let manager = FontManager::new();
        let resolution = manager.resolve_fallback(
            &FontRequest::role(FontRole::Code).with_weight(FontWeight::SEMIBOLD),
            'A',
        );
        assert_eq!(resolution.family.as_deref(), Some(MONOSPACE_FAMILY));
        assert_eq!(resolution.source, Some(FontSourceKind::Application));
        assert_eq!(resolution.status, FontResolutionStatus::Exact);
    }

    #[test]
    fn invalid_application_font_is_recoverable() {
        let mut manager = FontManager::new();
        assert!(matches!(
            manager.register_font("Broken", b"not a font"),
            Err(FontLoadError::Invalid(_))
        ));
    }

    #[test]
    fn requested_weight_and_style_select_the_closest_registered_face() {
        let mut manager = FontManager::empty();
        let regular = manager
            .register_font_variant(
                "Typography Test",
                BUILTIN_FONT,
                FontWeight::REGULAR,
                FontStyle::Normal,
            )
            .unwrap();
        let semibold_italic = manager
            .register_font_variant(
                "Typography Test",
                BUILTIN_FONT,
                FontWeight::SEMIBOLD,
                FontStyle::Italic,
            )
            .unwrap();
        let families = FontFamilyList::new([FontFamily::named("Typography Test")]);

        assert_eq!(
            manager
                .resolve_font(&FontRequest::families(families.clone()))
                .font,
            Some(regular)
        );
        assert_eq!(
            manager
                .resolve_font(
                    &FontRequest::families(families)
                        .with_weight(FontWeight::SEMIBOLD)
                        .with_style(FontStyle::Italic)
                )
                .font,
            Some(semibold_italic)
        );
    }

    #[test]
    fn empty_database_reports_unresolved_without_panicking() {
        let manager = FontManager::empty();
        assert_eq!(
            manager
                .resolve_fallback(&FontRequest::default(), 'A')
                .status,
            FontResolutionStatus::Unresolved
        );
    }

    #[test]
    fn registering_system_fonts_is_idempotent() {
        let mut manager = FontManager::new();
        let _ = manager.register_system_fonts();
        let count = manager.database().len();
        let second = manager.register_system_fonts();
        assert_eq!(manager.database().len(), count);
        assert_eq!(second.registered, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_platform_default_prefers_the_bundled_face_for_latin() {
        let manager = FontManager::platform_default();
        let resolution = manager.resolve_fallback(&FontRequest::default(), 'A');
        assert_eq!(resolution.family.as_deref(), Some(UI_FAMILY));
        assert_eq!(resolution.source, Some(FontSourceKind::Application));
    }
}

#[cfg(test)]
mod source_ownership_f3_tests {
    use super::*;
    #[test]
    fn collection_faces_share_bytes_but_keep_distinct_face_identities_and_metadata() {
        let bytes = super::super::data::test_two_face_collection();
        let mut manager = FontManager::empty();
        manager.isolate_parsed_cache();
        let a = manager
            .register_font_collection_face("Collection UI", &bytes, 0)
            .unwrap();
        let b = manager
            .register_font_collection_face("Collection Mono", &bytes, 1)
            .unwrap();
        let alias = manager
            .register_font_collection_face("Collection Alias", &bytes, 0)
            .unwrap();
        let source_a = manager.database.data(a).unwrap();
        let source_b = manager.database.data(b).unwrap();
        assert_ne!(source_a.key, source_b.key);
        assert_eq!(
            (source_a.collection_index, source_b.collection_index),
            (0, 1)
        );
        assert!(Arc::ptr_eq(source_a, manager.database.data(alias).unwrap()));
        let (FaceBytes::Application(bytes_a), FaceBytes::Application(bytes_b)) =
            (&source_a.bytes, &source_b.bytes)
        else {
            panic!("application collection expected")
        };
        assert!(Arc::ptr_eq(bytes_a, bytes_b));
        let stats = manager.source_memory_stats();
        assert_eq!(stats.registered_faces, 3);
        assert_eq!(stats.source_faces, 2);
        assert_eq!(stats.application_owners, 1);
        assert_eq!(stats.application_bytes, bytes.len());
        assert_eq!(stats.opaque_system_heap_bytes, Some(0));
        assert_eq!(manager.backend_cache_stats().metadata_builds, 2);
    }
}
