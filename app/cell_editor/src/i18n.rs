//! 编辑器国际化（i18n）与可单独下载/配置的语言包系统。
//!
//! 架构参考经典语言包机制：
//! - 首版本内置 `zh-CN`（简体中文，默认）与 `en-US`（English）标准 JSON 语言包；
//! - 支持从用户配置目录（桌面 `user://editor/locales/<locale>.json`，Web `localStorage`）
//!   加载外部下载或自定义的语言包，既可新增语种（如 `ja-JP`），也可覆盖内置词条；
//! - 词条解析遵循回退链：`当前语种外部包 -> 当前语种内置包 -> 语言包声明的 fallback -> zh-CN -> 原始 key`。

use std::collections::BTreeMap;
use std::sync::{OnceLock, RwLock};

use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};

#[cfg(not(target_arch = "wasm32"))]
use cell_storage::{
    DesktopFsStorage, OperationContext, Storage, StorageError, StorageScheme, VirtualPath,
};

pub(crate) const DEFAULT_LOCALE: &str = "zh-CN";
pub(crate) const ENGLISH_LOCALE: &str = "en-US";
pub(crate) const PACK_SCHEMA_VERSION: u32 = 1;

const BUILTIN_ZH_CN_JSON: &str = include_str!("../locales/zh-CN.json");
const BUILTIN_EN_US_JSON: &str = include_str!("../locales/en-US.json");

/// 语言包来源。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LanguagePackSource {
    Builtin,
    External,
}

/// 标准语言包 JSON 结构，可随编辑器内置或由外部单独下载安装。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct LanguagePack {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub locale: String,
    pub name: String,
    pub native_name: String,
    #[serde(default = "default_pack_version")]
    pub version: String,
    #[serde(default)]
    pub fallback: Option<String>,
    #[serde(default)]
    pub messages: BTreeMap<String, String>,
}

fn default_schema_version() -> u32 {
    PACK_SCHEMA_VERSION
}

fn default_pack_version() -> String {
    "1.0.0".to_owned()
}

impl LanguagePack {
    pub(crate) fn from_json_str(raw: &str) -> anyhow::Result<Self> {
        let mut pack: Self = serde_json::from_str(raw).context("语言包 JSON 解析失败")?;
        pack.locale = normalize_locale_tag(&pack.locale)
            .ok_or_else(|| anyhow::anyhow!("语言包 locale 标识无效：{}", pack.locale))?;
        ensure!(
            pack.schema_version == PACK_SCHEMA_VERSION,
            "不支持的语言包 schema_version：{}",
            pack.schema_version
        );
        ensure!(!pack.native_name.trim().is_empty(), "语言包 native_name 不能为空");
        if pack.name.trim().is_empty() {
            pack.name = pack.native_name.clone();
        }
        if let Some(fallback) = pack.fallback.take() {
            pack.fallback = normalize_locale_tag(&fallback);
        }
        Ok(pack)
    }

    pub(crate) fn meta(&self, source: LanguagePackSource) -> LanguagePackMeta {
        LanguagePackMeta {
            locale: self.locale.clone(),
            name: self.name.clone(),
            native_name: self.native_name.clone(),
            version: self.version.clone(),
            source,
        }
    }
}

/// 可供远端下载目录使用的语言包清单项。
#[cfg(test)]
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct LanguagePackManifestEntry {
    pub locale: String,
    pub name: String,
    pub native_name: String,
    pub version: String,
    pub url: String,
    #[serde(default)]
    pub sha256: Option<String>,
}

/// 远端或本地可下载语言包目录清单。
#[cfg(test)]
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct LanguagePackManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub packs: Vec<LanguagePackManifestEntry>,
}

#[cfg(test)]
impl LanguagePackManifest {
    pub(crate) fn from_json_str(raw: &str) -> anyhow::Result<Self> {
        let manifest: Self = serde_json::from_str(raw).context("语言包清单 JSON 解析失败")?;
        ensure!(
            manifest.schema_version == PACK_SCHEMA_VERSION,
            "不支持的语言包清单 schema_version：{}",
            manifest.schema_version
        );
        Ok(manifest)
    }
}

/// 界面下拉选项与状态栏展示用的语言包元数据。
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct LanguagePackMeta {
    pub locale: String,
    pub name: String,
    pub native_name: String,
    pub version: String,
    pub source: LanguagePackSource,
}

impl LanguagePackMeta {
    pub(crate) fn dropdown_label(&self) -> String {
        match self.source {
            LanguagePackSource::Builtin => self.native_name.clone(),
            LanguagePackSource::External => format!("{} ({})", self.native_name, self.locale),
        }
    }
}

/// 规范化 BCP-47 风格语言标识（例如 `zh_cn` -> `zh-CN`，`en` -> `en-US`）。
pub(crate) fn normalize_locale_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim().replace('_', "-");
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "zh" | "zh-cn" | "zh-hans" | "zh-hans-cn" => return Some(DEFAULT_LOCALE.to_owned()),
        "en" | "en-us" => return Some(ENGLISH_LOCALE.to_owned()),
        _ => {}
    }
    let parts: Vec<&str> = trimmed.split('-').filter(|s| !s.is_empty()).collect();
    if parts.is_empty()
        || !parts
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return None;
    }
    let mut normalized = Vec::with_capacity(parts.len());
    for (index, part) in parts.into_iter().enumerate() {
        if index == 0 {
            normalized.push(part.to_ascii_lowercase());
        } else if part.len() == 2 {
            normalized.push(part.to_ascii_uppercase());
        } else if part.len() == 4 {
            let mut chars = part.chars();
            let first = chars.next().map(|c| c.to_ascii_uppercase()).unwrap_or_default();
            let rest: String = chars.map(|c| c.to_ascii_lowercase()).collect();
            normalized.push(format!("{first}{rest}"));
        } else {
            normalized.push(part.to_ascii_lowercase());
        }
    }
    Some(normalized.join("-"))
}

/// 独立可测的语言包管理器，持有内置包、外部已安装包与当前激活语种。
#[derive(Clone, Debug)]
pub(crate) struct I18nCatalog {
    active_locale: String,
    builtin: BTreeMap<String, LanguagePack>,
    external: BTreeMap<String, LanguagePack>,
}

impl Default for I18nCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl I18nCatalog {
    pub(crate) fn new() -> Self {
        let mut builtin = BTreeMap::new();
        for raw in [BUILTIN_ZH_CN_JSON, BUILTIN_EN_US_JSON] {
            let pack = LanguagePack::from_json_str(raw).expect("builtin language pack is valid");
            builtin.insert(pack.locale.clone(), pack);
        }
        Self {
            active_locale: DEFAULT_LOCALE.to_owned(),
            builtin,
            external: BTreeMap::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn active_locale(&self) -> &str {
        &self.active_locale
    }

    pub(crate) fn set_locale(&mut self, locale: &str) -> String {
        let normalized = normalize_locale_tag(locale).unwrap_or_else(|| DEFAULT_LOCALE.to_owned());
        if self.has_locale(&normalized) {
            self.active_locale = normalized.clone();
        } else {
            self.active_locale = DEFAULT_LOCALE.to_owned();
        }
        self.active_locale.clone()
    }

    pub(crate) fn has_locale(&self, locale: &str) -> bool {
        self.external.contains_key(locale) || self.builtin.contains_key(locale)
    }

    pub(crate) fn install_external_pack(&mut self, pack: LanguagePack) -> LanguagePackMeta {
        let meta = pack.meta(LanguagePackSource::External);
        self.external.insert(pack.locale.clone(), pack);
        meta
    }

    #[cfg(test)]
    pub(crate) fn remove_external_pack(&mut self, locale: &str) -> bool {
        let normalized = normalize_locale_tag(locale).unwrap_or_else(|| locale.to_owned());
        let removed = self.external.remove(&normalized).is_some();
        if removed && self.active_locale == normalized && !self.builtin.contains_key(&normalized) {
            self.active_locale = DEFAULT_LOCALE.to_owned();
        }
        removed
    }

    pub(crate) fn available_locales(&self) -> Vec<LanguagePackMeta> {
        let mut result = Vec::new();
        // 首版本内置顺序固定：简体中文、English，随后按字母序追加已安装的外部语种。
        for builtin_code in [DEFAULT_LOCALE, ENGLISH_LOCALE] {
            if let Some(ext) = self.external.get(builtin_code) {
                result.push(ext.meta(LanguagePackSource::External));
            } else if let Some(pack) = self.builtin.get(builtin_code) {
                result.push(pack.meta(LanguagePackSource::Builtin));
            }
        }
        for (locale, pack) in &self.external {
            if locale != DEFAULT_LOCALE && locale != ENGLISH_LOCALE {
                result.push(pack.meta(LanguagePackSource::External));
            }
        }
        result
    }

    pub(crate) fn active_pack_meta(&self) -> LanguagePackMeta {
        if let Some(ext) = self.external.get(&self.active_locale) {
            return ext.meta(LanguagePackSource::External);
        }
        if let Some(pack) = self.builtin.get(&self.active_locale) {
            return pack.meta(LanguagePackSource::Builtin);
        }
        self.builtin[DEFAULT_LOCALE].meta(LanguagePackSource::Builtin)
    }

    pub(crate) fn translate(&self, key: &str) -> String {
        if let Some(value) = self.lookup_in_locale(&self.active_locale, key) {
            return value.to_owned();
        }
        if let Some(fallback) = self.fallback_locale(&self.active_locale)
            && fallback != self.active_locale
            && let Some(value) = self.lookup_in_locale(fallback, key)
        {
            return value.to_owned();
        }
        if self.active_locale != DEFAULT_LOCALE
            && let Some(value) = self.lookup_in_locale(DEFAULT_LOCALE, key)
        {
            return value.to_owned();
        }
        key.to_owned()
    }

    pub(crate) fn translate_with_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut text = self.translate(key);
        for (name, value) in args {
            let placeholder = format!("{{{name}}}");
            text = text.replace(&placeholder, value);
        }
        text
    }

    fn lookup_in_locale(&self, locale: &str, key: &str) -> Option<&str> {
        if let Some(ext) = self.external.get(locale)
            && let Some(value) = ext.messages.get(key)
        {
            return Some(value.as_str());
        }
        self.builtin
            .get(locale)
            .and_then(|pack| pack.messages.get(key))
            .map(String::as_str)
    }

    fn fallback_locale(&self, locale: &str) -> Option<&str> {
        self.external
            .get(locale)
            .and_then(|pack| pack.fallback.as_deref())
            .or_else(|| {
                self.builtin
                    .get(locale)
                    .and_then(|pack| pack.fallback.as_deref())
            })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn load_external_packs_from_storage(
        &mut self,
        store: &dyn Storage,
    ) -> anyhow::Result<usize> {
        let dir = locales_virtual_dir();
        let entries = match store.list(&dir) {
            Ok(entries) => entries,
            Err(StorageError::NotFound(_)) => return Ok(0),
            Err(error) => return Err(error.into()),
        };
        let mut loaded = 0;
        for entry in entries {
            if entry.is_directory {
                continue;
            }
            let raw_path = entry.path.to_string();
            let name = raw_path.rsplit('/').next().unwrap_or(&raw_path);
            if !name.ends_with(".json") || name == "manifest.json" {
                continue;
            }
            let Ok(bytes) = store.read(&entry.path, &OperationContext::default()) else {
                continue;
            };
            let Ok(raw) = std::str::from_utf8(&bytes) else {
                continue;
            };
            match LanguagePack::from_json_str(raw) {
                Ok(pack) => {
                    self.install_external_pack(pack);
                    loaded += 1;
                }
                Err(error) => {
                    log::warn!("跳过无效的外部语言包 {name}：{error}");
                }
            }
        }
        Ok(loaded)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn save_external_pack_to_storage(
        &mut self,
        store: &dyn Storage,
        raw_json: &str,
    ) -> anyhow::Result<LanguagePackMeta> {
        let pack = LanguagePack::from_json_str(raw_json)?;
        let path: VirtualPath = format!("user://editor/locales/{}.json", pack.locale)
            .parse()
            .context("语言包保存路径无效")?;
        let serialized = serde_json::to_vec_pretty(&pack)?;
        store.write_atomic(&path, &serialized, &OperationContext::default())?;
        Ok(self.install_external_pack(pack))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn locales_virtual_dir() -> VirtualPath {
    "user://editor/locales"
        .parse()
        .expect("static locales directory")
}

#[cfg(not(target_arch = "wasm32"))]
fn desktop_storage() -> anyhow::Result<DesktopFsStorage> {
    let root = cell_project::DesktopProjectStoreProvider::default_user_state_root()
        .ok_or_else(|| anyhow::anyhow!("找不到编辑器用户数据目录"))?;
    Ok(DesktopFsStorage::builder()
        .mount(StorageScheme::User, root)
        .build()?)
}

fn global_catalog() -> &'static RwLock<I18nCatalog> {
    static CATALOG: OnceLock<RwLock<I18nCatalog>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut catalog = I18nCatalog::new();
        load_persisted_external_packs(&mut catalog);
        RwLock::new(catalog)
    })
}

fn load_persisted_external_packs(catalog: &mut I18nCatalog) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(store) = desktop_storage()
        && let Err(error) = catalog.load_external_packs_from_storage(&store)
    {
        log::warn!("加载外部语言包失败：{error}");
    }
    #[cfg(target_arch = "wasm32")]
    if let Ok(storage) = web_storage()
        && let Ok(Some(index_json)) = storage.get_item(WEB_PACK_INDEX_KEY)
        && let Ok(locales) = serde_json::from_str::<Vec<String>>(&index_json)
    {
        for locale in locales {
            let key = format!("{WEB_PACK_PREFIX}{locale}");
            if let Ok(Some(raw)) = storage.get_item(&key)
                && let Ok(pack) = LanguagePack::from_json_str(&raw)
            {
                catalog.install_external_pack(pack);
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
const WEB_PACK_INDEX_KEY: &str = "cell.editor.locale_packs.index";
#[cfg(target_arch = "wasm32")]
const WEB_PACK_PREFIX: &str = "cell.editor.locale_pack.";

#[cfg(target_arch = "wasm32")]
fn web_storage() -> anyhow::Result<web_sys::Storage> {
    web_sys::window()
        .ok_or_else(|| anyhow::anyhow!("找不到编辑器窗口"))?
        .local_storage()
        .map_err(|error| anyhow::anyhow!("无法访问浏览器存储：{error:?}"))?
        .ok_or_else(|| anyhow::anyhow!("浏览器存储不可用"))
}

/// 初始化或切换当前全局语言。
pub(crate) fn set_locale(locale: &str) -> String {
    let mut catalog = global_catalog()
        .write()
        .expect("i18n catalog write lock poisoned");
    catalog.set_locale(locale)
}

/// 获取当前激活的语言标识。
#[cfg(test)]
pub(crate) fn current_locale() -> String {
    global_catalog()
        .read()
        .expect("i18n catalog read lock poisoned")
        .active_locale()
        .to_owned()
}

/// 列出所有可用语言（内置 + 已安装的外部语言包）。
pub(crate) fn available_locales() -> Vec<LanguagePackMeta> {
    global_catalog()
        .read()
        .expect("i18n catalog read lock poisoned")
        .available_locales()
}

/// 获取当前激活语言包的元数据。
pub(crate) fn active_pack_meta() -> LanguagePackMeta {
    global_catalog()
        .read()
        .expect("i18n catalog read lock poisoned")
        .active_pack_meta()
}

/// 按键翻译文本，自动按回退链解析。
pub(crate) fn t(key: &str) -> String {
    global_catalog()
        .read()
        .expect("i18n catalog read lock poisoned")
        .translate(key)
}

/// 按键翻译文本并替换 `{name}` 占位参数。
pub(crate) fn t_args(key: &str, args: &[(&str, &str)]) -> String {
    global_catalog()
        .read()
        .expect("i18n catalog read lock poisoned")
        .translate_with_args(key, args)
}

/// 安装并持久化一份外部下载或自定义的 JSON 语言包。
#[allow(dead_code)]
pub(crate) fn install_external_pack_json(raw_json: &str) -> anyhow::Result<LanguagePackMeta> {
    let mut catalog = global_catalog()
        .write()
        .expect("i18n catalog write lock poisoned");
    #[cfg(not(target_arch = "wasm32"))]
    {
        let store = desktop_storage()?;
        catalog.save_external_pack_to_storage(&store, raw_json)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let pack = LanguagePack::from_json_str(raw_json)?;
        let storage = web_storage()?;
        let serialized = serde_json::to_string(&pack)?;
        storage
            .set_item(&format!("{WEB_PACK_PREFIX}{}", pack.locale), &serialized)
            .map_err(|error| anyhow::anyhow!("无法保存浏览器语言包：{error:?}"))?;
        let mut index: Vec<String> = storage
            .get_item(WEB_PACK_INDEX_KEY)
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if !index.iter().any(|item| item == &pack.locale) {
            index.push(pack.locale.clone());
            let _ = storage.set_item(WEB_PACK_INDEX_KEY, &serde_json::to_string(&index)?);
        }
        Ok(catalog.install_external_pack(pack))
    }
}

/// 返回外部语言包存放位置的展示说明。
pub(crate) fn external_packs_location_hint() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        cell_project::DesktopProjectStoreProvider::default_user_state_root()
            .map(|root| root.join("editor").join("locales").display().to_string())
            .unwrap_or_else(|| "user://editor/locales".to_owned())
    }
    #[cfg(target_arch = "wasm32")]
    {
        "localStorage (cell.editor.locale_pack.*)".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_packs_contain_chinese_and_english_and_resolve_fallback() {
        let mut catalog = I18nCatalog::new();
        assert_eq!(catalog.active_locale(), DEFAULT_LOCALE);
        assert_eq!(catalog.translate("settings.category.general"), "常规");
        assert_eq!(catalog.translate("settings.language.title"), "语言");

        let locales = catalog.available_locales();
        assert_eq!(locales.len(), 2);
        assert_eq!(locales[0].locale, "zh-CN");
        assert_eq!(locales[1].locale, "en-US");

        catalog.set_locale("en-US");
        assert_eq!(catalog.active_locale(), "en-US");
        assert_eq!(catalog.translate("settings.category.general"), "General");
        assert_eq!(catalog.translate("settings.language.title"), "Language");
        assert_eq!(
            catalog.translate_with_args("settings.summary.count", &[("count", "12")]),
            "12 settings"
        );
        // 未知 key 安全回退为原始 key
        assert_eq!(catalog.translate("unknown.key.demo"), "unknown.key.demo");
    }

    #[test]
    fn external_language_pack_adds_locale_and_overlays_builtin() {
        let mut catalog = I18nCatalog::new();
        let ja_json = r#"{
            "schema_version": 1,
            "locale": "ja_jp",
            "name": "Japanese",
            "native_name": "日本語",
            "version": "1.2.0",
            "fallback": "en-US",
            "messages": {
                "settings.category.general": "一般",
                "settings.language.title": "言語"
            }
        }"#;
        let pack = LanguagePack::from_json_str(ja_json).unwrap();
        assert_eq!(pack.locale, "ja-JP");
        let meta = catalog.install_external_pack(pack);
        assert_eq!(meta.source, LanguagePackSource::External);

        catalog.set_locale("ja-JP");
        assert_eq!(catalog.translate("settings.category.general"), "一般");
        // 未翻译的词条按 fallback -> en-US 回退
        assert_eq!(catalog.translate("settings.category.appearance"), "Appearance");

        // 卸载后自动回退到默认语言
        assert!(catalog.remove_external_pack("ja-JP"));
        assert_eq!(catalog.active_locale(), DEFAULT_LOCALE);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn external_packs_persist_and_reload_from_storage() {
        let store = cell_storage::MemoryStorage::default();
        let mut writer = I18nCatalog::new();
        let custom_en = r#"{
            "schema_version": 1,
            "locale": "en-US",
            "name": "English (Custom)",
            "native_name": "English",
            "version": "2.0.0",
            "fallback": "zh-CN",
            "messages": {
                "settings.title": "Custom Preferences"
            }
        }"#;
        writer
            .save_external_pack_to_storage(&store, custom_en)
            .unwrap();

        let mut reader = I18nCatalog::new();
        assert_eq!(reader.load_external_packs_from_storage(&store).unwrap(), 1);
        reader.set_locale("en-US");
        // 外部包覆盖的词条生效，其余词条继续从内置 en-US 继承
        assert_eq!(reader.translate("settings.title"), "Custom Preferences");
        assert_eq!(reader.translate("settings.category.general"), "General");
    }

    #[test]
    fn manifest_parses_downloadable_pack_entries() {
        let raw = r#"{
            "schema_version": 1,
            "packs": [
                {
                    "locale": "ja-JP",
                    "name": "Japanese",
                    "native_name": "日本語",
                    "version": "1.0.0",
                    "url": "https://example.invalid/locales/ja-JP.json",
                    "sha256": "deadbeef"
                }
            ]
        }"#;
        let manifest = LanguagePackManifest::from_json_str(raw).unwrap();
        assert_eq!(manifest.packs.len(), 1);
        assert_eq!(manifest.packs[0].locale, "ja-JP");
    }
}
