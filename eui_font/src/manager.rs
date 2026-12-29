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
#[cfg(feature = "math-formula")]
use unicode_segmentation::UnicodeSegmentation;

use super::{FontId, FontLoadError};

#[cfg(test)]
const UI_FAMILY: &str = "Cell Inter";
#[cfg(test)]
const MONOSPACE_FAMILY: &str = "Cell JetBrains Mono";
/// 显式数学专用字族，不加入普通 UI 后备链。
#[cfg(any(test, feature = "math-formula", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub const MATH_FAMILY: &str = "Cell Math";
const JETBRAINS_MONO_REGULAR_SHA256: [u8; 32] = [0xe6, 0xfd, 0x0d, 0x7e, 0x91, 0x55, 0x0b, 0x3e, 0xd2, 0xb7, 0x35, 0xd4, 0x31, 0x24, 0x74, 0x36, 0x2c, 0x47, 0x16, 0xed, 0xc4, 0xfc, 0x05, 0x77, 0xa0, 0xf6, 0x1e, 0xd7, 0x82, 0xd5, 0xae, 0xd1];
const JETBRAINS_MONO_SEMIBOLD_SHA256: [u8; 32] = [0x12, 0xd4, 0xb1, 0x8f, 0xe6, 0xe1, 0xaf, 0x52, 0x8e, 0x4b, 0xea, 0x69, 0xcb, 0x09, 0x97, 0xae, 0xff, 0x22, 0xf9, 0xe5, 0x2f, 0xcc, 0xff, 0xcf, 0x66, 0x34, 0x2d, 0xd8, 0x8a, 0xa3, 0x2a, 0xb8];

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
    BundledFallback,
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

/// 字体目录中按字族去重聚合后的只读条目，用于编辑器字体选择器展示。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FontFamilyCatalogEntry {
    pub family: String,
    pub source: FontSourceKind,
    pub weights: Vec<FontWeight>,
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

    /// 按主字族名去重并聚合可用字重与最高优先级来源，不触发任何磁盘或后端解码。
    pub fn catalog_families(&self) -> Vec<FontFamilyCatalogEntry> {
        let mut by_key: std::collections::BTreeMap<String, FontFamilyCatalogEntry> =
            std::collections::BTreeMap::new();
        for face in &self.faces {
            let Some(primary) = face
                .family_names
                .first()
                .map(|name| name.trim())
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let key = primary.to_ascii_lowercase();
            let entry = by_key
                .entry(key)
                .or_insert_with(|| FontFamilyCatalogEntry {
                    family: primary.to_owned(),
                    source: face.source,
                    weights: Vec::new(),
                });
            if face.source < entry.source {
                entry.source = face.source;
            }
            if !entry.weights.contains(&face.weight) {
                entry.weights.push(face.weight);
            }
        }
        let mut entries: Vec<_> = by_key.into_values().collect();
        for entry in &mut entries {
            entry.weights.sort_unstable();
        }
        entries.sort_by(|left, right| {
            left.source
                .cmp(&right.source)
                .then_with(|| left.family.to_ascii_lowercase().cmp(&right.family.to_ascii_lowercase()))
        });
        entries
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
    /// 创建登记外部后备字体清单的管理器（启动零磁盘读取，缺目录时优雅降级）。
    pub fn new() -> Self {
        let mut manager = Self::empty();
        let _ = manager.register_default_external_fallbacks();
        manager
    }

    /// 从进程默认的外部内容目录加载后备字体清单（仅登记元数据，不读取 TTF 字节）。
    pub fn register_default_external_fallbacks(&mut self) -> FontRegistrationReport {
        #[cfg(not(target_arch = "wasm32"))]
        {
            match cell_content::ContentRegistry::global().load_font_manifest() {
                Ok(loaded) => self.register_external_fallback_manifest(&loaded),
                Err(error) => FontRegistrationReport {
                    registered: 0,
                    skipped: 0,
                    warnings: vec![format!(
                        "external fallback font manifest unavailable ({error}); relying on system/application fonts"
                    )],
                },
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            FontRegistrationReport {
                warnings: vec![
                    "wasm external fallback fonts are loaded asynchronously via host fetch".into(),
                ],
                ..FontRegistrationReport::default()
            }
        }
    }

    /// 按外部字体清单惰性登记后备字体（零磁盘 I/O，首次真正命中时再按 SHA-256 校验读取）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn register_external_fallback_manifest(
        &mut self,
        loaded: &cell_content::LoadedFontManifest,
    ) -> FontRegistrationReport {
        use cell_content::{FontManifestRole, FontManifestStyle, HintCompatProfile};

        let mut report = FontRegistrationReport::default();
        for entry in &loaded.manifest.fonts {
            let path = match loaded.resolve_font_path(entry) {
                Ok(path) => path,
                Err(error) => {
                    report.skipped += 1;
                    report.warnings.push(format!(
                        "skipped external font '{}': {error}",
                        entry.id
                    ));
                    continue;
                }
            };
            let expected_sha256 = match cell_content::decode_sha256_hex(&entry.sha256) {
                Ok(hash) => Some(hash),
                Err(error) => {
                    report.skipped += 1;
                    report.warnings.push(format!(
                        "skipped external font '{}': {error}",
                        entry.id
                    ));
                    continue;
                }
            };
            let hint_compat_loopcall =
                entry.hint_compat_profile == Some(HintCompatProfile::JetbrainsMonoLoopcall);
            let data = FaceData::new_lazy_external(
                path,
                entry.collection_index,
                expected_sha256,
                hint_compat_loopcall,
            );
            let style = match entry.style {
                FontManifestStyle::Normal => FontStyle::Normal,
                FontManifestStyle::Italic => FontStyle::Italic,
            };
            let weight = FontWeight(entry.weight);
            let (family, source_kind) = match entry.role {
                FontManifestRole::Ui => (entry.family.clone(), FontSourceKind::BundledFallback),
                FontManifestRole::Monospace => {
                    (entry.family.clone(), FontSourceKind::BundledFallback)
                }
                FontManifestRole::CjkFallback => {
                    (entry.family.clone(), FontSourceKind::BundledFallback)
                }
                FontManifestRole::Math => (MATH_FAMILY.to_owned(), FontSourceKind::Application),
            };
            match self
                .database
                .register_data(family, source_kind, data, weight, style)
            {
                Ok(id) => {
                    match entry.role {
                        FontManifestRole::Ui => self.push_system_ui(id),
                        FontManifestRole::Monospace => self.push_monospace(id),
                        FontManifestRole::CjkFallback => {
                            self.request_chains.clear();
                            self.built_in = Some(id);
                        }
                        FontManifestRole::Math => {
                            self.request_chains.clear();
                        }
                    }
                    report.registered += 1;
                }
                Err(error) => {
                    report.skipped += 1;
                    report.warnings.push(format!(
                        "failed to register external font '{}': {error}",
                        entry.id
                    ));
                }
            }
        }
        report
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

    /// 创建 EUI 场景复用的缓存平台默认管理器：系统原生字体优先，外部后备字体惰性兜底。
    pub fn platform_default() -> Self {
        static PLATFORM_DEFAULT: OnceLock<FontManager> = OnceLock::new();
        PLATFORM_DEFAULT
            .get_or_init(|| {
                let mut manager = Self::empty();
                let _ = manager.register_system_fonts();
                let _ = manager.register_default_external_fallbacks();
                manager
            })
            .clone()
    }

    /// 只读访问注册目录，不准备后端或像素。
    pub fn database(&self) -> &FontDatabase {
        &self.database
    }

    /// 返回当前管理器中已登记的全部去重字族目录（不触发字体文件解码）。
    pub fn available_families(&self) -> Vec<FontFamilyCatalogEntry> {
        self.database.catalog_families()
    }

    /// 解析属性面板输入的 CSS `font-family` 字符串（空值回退默认 UI 角色），返回实际命中结果。
    pub fn resolve_family_spec(
        &self,
        family_spec: Option<&str>,
        weight: FontWeight,
    ) -> FontResolution {
        let trimmed = family_spec.map(str::trim).filter(|value| !value.is_empty());
        let request = match trimmed {
            Some(spec) => match FontFamilyList::parse_css(spec) {
                Ok(families) => FontRequest::families(families).with_weight(weight),
                Err(_) => {
                    return FontResolution {
                        font: None,
                        family: None,
                        source: None,
                        status: FontResolutionStatus::Unresolved,
                    };
                }
            },
            None => FontRequest::role(FontRole::Ui).with_weight(weight),
        };
        self.resolve_font(&request)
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
        result.extend(self.sorted_faces(&self.system_fallbacks, request));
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
                    if !self.system_ui.is_empty() {
                        result.extend(self.sorted_faces(&self.system_ui, request));
                    } else {
                        result.extend(self.resolve_named_role_defaults(FontRole::Ui, request));
                    }
                }
                FontFamily::Monospace => {
                    if !self.monospace.is_empty() {
                        result.extend(self.sorted_faces(&self.monospace, request));
                    } else {
                        result.extend(self.resolve_named_role_defaults(FontRole::Monospace, request));
                    }
                }
            }
        }
        deduplicate(&mut result);
        result
    }

    fn resolve_named_role_defaults(&self, role: FontRole, request: &FontRequest) -> Vec<FontId> {
        let mut result = Vec::new();
        for family in self.default_family(role).families() {
            if let FontFamily::Named(name) = family {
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
        }
        result
    }

    fn sorted_faces(&self, ids: &[FontId], request: &FontRequest) -> Vec<FontId> {
        let mut ids = ids.to_vec();
        ids.sort_by_key(|id| {
            self.database
                .faces
                .get(id.0 as usize)
                .map(|face| face_rank(face, request))
                .unwrap_or((FontSourceKind::BundledFallback, 1, u16::MAX))
        });
        ids
    }

    /// cmap 校验将缺字与来源不可用区分开。
    #[cfg(feature = "math-formula")]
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
                #[cfg(not(target_arch = "wasm32"))]
                FaceBytes::ExternalFile { loaded, .. } => {
                    if let Some(Ok(bytes)) = loaded.get()
                        && applications.insert((bytes.as_ptr() as usize, bytes.len()))
                    {
                        stats.application_owners += 1;
                        stats.application_bytes =
                            stats.application_bytes.saturating_add(bytes.len());
                    }
                }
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
                    #[cfg(not(target_arch = "wasm32"))]
                    FaceBytes::ExternalFile {
                        path,
                        expected_sha256,
                        hint_compat_loopcall,
                        loaded,
                    } => FaceBytes::ExternalFile {
                        path: path.clone(),
                        expected_sha256: *expected_sha256,
                        hint_compat_loopcall: *hint_compat_loopcall,
                        loaded: loaded.clone(),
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

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn push_system_ui(&mut self, id: FontId) {
        self.request_chains.clear();
        self.system_ui.push(id);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn push_system_fallback(&mut self, id: FontId) {
        self.request_chains.clear();
        self.system_fallbacks.push(id);
    }

    #[cfg(not(target_arch = "wasm32"))]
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
        let status = if face.source == FontSourceKind::BundledFallback {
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
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
#[doc(hidden)]
pub struct FontSourceRecoveryFixture {
    pub manager: FontManager,
    pub primary: FontId,
    pub fallback: FontId,
    pub primary_source: uuid::Uuid,
    directory: std::path::PathBuf,
    path: std::path::PathBuf,
    hidden: std::path::PathBuf,
}
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
impl FontSourceRecoveryFixture {
    pub fn new(label: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("cell-font-source-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("primary.ttf");
        let hidden = directory.join("primary-unavailable.ttf");
        std::fs::write(&path, read_fixture_font_by_id("cell-jetbrains-mono-regular")).unwrap();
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
            .register_font("Stable Inter", &read_fixture_font_by_id("cell-inter-regular"))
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
    pub fn families() -> FontFamilyList {
        FontFamilyList::new([
            FontFamily::named("Transient Mono"),
            FontFamily::named("Stable Inter"),
        ])
    }
    pub fn primary_file_path(&self) -> &std::path::Path {
        &self.path
    }
    pub fn reloaded_manager(&self) -> FontManager {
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
    pub fn hide(&self) {
        std::fs::rename(&self.path, &self.hidden).unwrap();
    }
    pub fn restore(&self) {
        std::fs::rename(&self.hidden, &self.path).unwrap();
    }
}
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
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

/// 只在 hint 失败后核实经清单 SHA-256 校验的官方 JetBrains Mono 来源，
/// 不以外部可指定的字族名或 FontId 授权。
pub(super) fn is_bundled_monospace(source: &FaceData) -> bool {
    if source.collection_index != 0 {
        return false;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        matches!(
            &source.bytes,
            FaceBytes::ExternalFile {
                hint_compat_loopcall: true,
                expected_sha256: Some(hash),
                ..
            } if *hash == JETBRAINS_MONO_REGULAR_SHA256 || *hash == JETBRAINS_MONO_SEMIBOLD_SHA256
        )
    }
    #[cfg(target_arch = "wasm32")]
    {
        matches!(
            &source.bytes,
            FaceBytes::Application(bytes)
                if {
                    let hash = sha256_bytes(bytes.as_ref());
                    hash == JETBRAINS_MONO_REGULAR_SHA256
                        || hash == JETBRAINS_MONO_SEMIBOLD_SHA256
                }
        )
    }
}

/// Pure-Rust FIPS 180-4 SHA-256 used on `wasm32` to verify bundled JetBrains Mono
/// bytes without pulling the `sha2` crate into Web builds.
#[cfg(any(target_arch = "wasm32", test))]
fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let pad_len = (64 - ((data.len() + 9) % 64)) % 64;
    let compress = |block: &[u8], h: &mut [u32; 8]| {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    };
    let mut chunks = data.chunks_exact(64);
    for block in &mut chunks {
        compress(block, &mut h);
    }
    let mut tail = Vec::with_capacity(chunks.remainder().len() + 1 + pad_len + 8);
    tail.extend_from_slice(chunks.remainder());
    tail.push(0x80);
    tail.resize(tail.len() + pad_len, 0);
    tail.extend_from_slice(&bit_len.to_be_bytes());
    for block in tail.chunks_exact(64) {
        compress(block, &mut h);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
pub(super) fn read_fixture_font_by_id(id: &str) -> Vec<u8> {
    let loaded = cell_content::ContentRegistry::global()
        .load_font_manifest()
        .expect("workspace cell_content fonts manifest should exist for tests");
    let entry = loaded
        .manifest
        .fonts
        .iter()
        .find(|font| font.id == id)
        .unwrap_or_else(|| panic!("fixture font '{id}' missing from manifest"));
    let path = loaded.resolve_font_path(entry).expect("valid font path");
    std::fs::read(path).expect("read fixture font")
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
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn test_font_bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| read_fixture_font_by_id("cell-inter-regular"))
}

#[cfg(test)]
#[path = "manager_tests.rs"]
mod tests;
