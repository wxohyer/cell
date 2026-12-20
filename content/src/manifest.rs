use serde::{Deserialize, Serialize};

pub const MANIFEST_SCHEMA_V1: u32 = 1;

/// 外部内容根目录总清单 (`cell_content/manifest.json`)。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootManifest {
    pub schema: u32,
    pub min_engine_version: String,
    pub runtime_fonts: String,
    pub runtime_environments: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starter_packs_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub templates_index: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub samples_index: Option<String>,
}

/// 外部后备字体角色。
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontManifestRole {
    Ui,
    Monospace,
    CjkFallback,
    Math,
}

/// 外部字体样式。
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontManifestStyle {
    Normal,
    Italic,
}

/// 已知字体的 hint 解释器兼容配置。
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HintCompatProfile {
    JetbrainsMonoLoopcall,
}

/// 外部字体清单项。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontEntry {
    pub id: String,
    pub role: FontManifestRole,
    pub family: String,
    pub weight: u16,
    pub style: FontManifestStyle,
    pub path: String,
    #[serde(default)]
    pub collection_index: u32,
    pub bytes: u64,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint_compat_profile: Option<HintCompatProfile>,
}

/// 运行时外部字体清单 (`runtime/fonts/manifest.json`)。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontManifest {
    pub schema: u32,
    pub fonts: Vec<FontEntry>,
}

/// 运行时环境贴图清单项。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentEntry {
    pub preset_index: usize,
    pub id: String,
    pub name: String,
    pub category: String,
    pub hdr_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_path: Option<String>,
    pub bytes: u64,
    pub sha256: String,
}

/// 运行时环境贴图清单 (`runtime/environments/manifest.json`)。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentManifest {
    pub schema: u32,
    pub environments: Vec<EnvironmentEntry>,
}

/// 内容包挂载域。
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackMount {
    Engine,
    Starter,
    User,
}

/// 只读内容包内的单资产索引项（不解压 `.cellpack` 即可浏览与搜索）。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackAssetEntry {
    pub asset_id: String,
    pub virtual_path: String,
    pub kind: String,
    pub display_name: String,
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub dependency_count: usize,
}

/// 内容包清单 (`pack.json`)。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackManifest {
    pub schema: u32,
    pub pack_id: String,
    pub mount: PackMount,
    pub display_name: String,
    pub version: String,
    pub package_file: String,
    pub package_sha256: String,
    pub package_bytes: u64,
    #[serde(default)]
    pub entries: Vec<PackAssetEntry>,
}

/// 项目模板与演示工程的可用性来源。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ContentAvailability {
    Bundled {
        project_file: String,
        sha256: String,
        bytes: u64,
    },
    Remote {
        download_url: String,
        sha256: String,
        bytes: u64,
    },
}

/// 模板或示例的分类索引 (`templates/index.json` 或 `samples/index.json`)。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogIndex {
    pub schema: u32,
    pub items: Vec<String>,
}

/// 项目模板清单 (`template.json`)。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateManifest {
    pub schema: u32,
    pub id: String,
    pub category: String,
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    pub min_engine_version: String,
    pub availability: ContentAvailability,
}

/// 演示工程清单 (`sample.json`)。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleManifest {
    pub schema: u32,
    pub id: String,
    pub category: String,
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    pub min_engine_version: String,
    pub availability: ContentAvailability,
}
