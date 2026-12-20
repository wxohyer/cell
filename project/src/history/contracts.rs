//! Pure V3 session query/capability/folder/archive/asset-path contract DTOs.

use std::collections::BTreeSet;

use db::{AssetId, AssetPath, BlobId};
use serde::{Deserialize, Serialize};

use crate::{ProjectEditCursor, ProjectRevision};

// --- Resource Archive Contracts ---
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectResourceArchiveSource {
    Author,
    SelectedSaved,
    Published,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectResourceArchiveCoverage {
    MetadataOnly,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectResourceArchiveSourceQuery {
    pub project: db::ProjectId,
    pub expected_revision: ProjectRevision,
    pub expected_cursor: ProjectEditCursor,
    pub source: ProjectResourceArchiveSource,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectResourceArchiveEntrySummary {
    pub target: crate::ProjectEntryRef,
    pub folders: Vec<db::AssetPath>,
    pub assets: Vec<crate::ProjectAssetPathRecord>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectResourceArchiveSourceView {
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub source: ProjectResourceArchiveSource,
    pub source_token: db::BlobId,
    pub archive_token: db::BlobId,
    pub entries: Vec<ProjectResourceArchiveEntrySummary>,
    pub coverage: ProjectResourceArchiveCoverage,
    pub read_only: bool,
    pub author_dirty_vs_selected: bool,
}


// --- Asset Paths Contracts ---
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectAssetPathsSource {
    Author,
    SelectedSaved,
    Published,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectAssetPathsCoverage {
    AssetPathsOnly,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAssetPathsSourceQuery {
    pub project: db::ProjectId,
    pub expected_revision: ProjectRevision,
    pub expected_cursor: ProjectEditCursor,
    pub source: ProjectAssetPathsSource,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAssetPathRecord {
    pub asset: AssetId,
    pub path: AssetPath,
    pub display_name: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAssetPathsSourceView {
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub source: ProjectAssetPathsSource,
    pub source_token: BlobId,
    pub catalog_token: BlobId,
    pub explicit_root: bool,
    pub records: Vec<ProjectAssetPathRecord>,
    pub coverage: ProjectAssetPathsCoverage,
    pub read_only: bool,
    pub author_dirty_vs_selected: bool,
}

// --- Folders Contracts ---
pub const PROJECT_FOLDERS_MAX_COUNT: usize = 2048;
pub const PROJECT_FOLDERS_MAX_PATH_BYTES: usize = 1024;
pub const PROJECT_FOLDERS_MAX_TOTAL_PATH_BYTES: usize = 1024 * 1024;
pub const PROJECT_FOLDERS_MAX_DEPTH: usize = 512;
pub const PROJECT_FOLDERS_MAX_CREATE_NAME_BYTES: usize = 255;
pub const PROJECT_FOLDERS_OBJECT_BYTES: u64 = 8 * 1024 * 1024;
pub const PROJECT_FOLDERS_QUERY_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// 原Folder路径身份下的完整已删除纯目录子树，不包含资产墓碑载荷。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFolderTombstone {
    pub root: AssetPath,
    pub folders: Vec<AssetPath>,
}

pub(crate) struct DecodedFolderState {
    pub folders: BTreeSet<AssetPath>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectFoldersSource {
    Author,
    SelectedSaved,
    Published,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectFoldersCoverage {
    FoldersOnly,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFoldersSourceQuery {
    pub project: db::ProjectId,
    pub expected_revision: ProjectRevision,
    pub expected_cursor: ProjectEditCursor,
    pub source: ProjectFoldersSource,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFoldersSourceView {
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub source: ProjectFoldersSource,
    pub source_token: db::BlobId,
    pub folders_token: db::BlobId,
    pub archive_token: db::BlobId,
    /// path映射原ProjectEntryRef::Folder，没有新的FolderId。
    pub folders: Vec<AssetPath>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted_subtrees: Vec<ProjectFolderTombstone>,
    pub coverage: ProjectFoldersCoverage,
    pub read_only: bool,
    pub author_dirty_vs_selected: bool,
}

// --- Effective Capabilities Contracts ---
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEffectiveCapabilitiesQuery {
    pub project: db::ProjectId,
    pub expected_revision: ProjectRevision,
    pub expected_cursor: ProjectEditCursor,
    pub asset: Option<db::AssetId>,
    /// Host 请求的候选类型；不由 Core 猜测应用模板或按扩展名分派。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub create_kinds: Vec<db::AssetKind>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEffectiveCommandCapability {
    pub tag: String,
    /// 只表示该 Session 有正式 producer；不是语义 schema 的注册状态。
    pub implemented: bool,
    pub authorized: bool,
    /// 原 producer 存在、当前 Session 可写且原 Principal 已获所需权限。
    /// Busy、参数约束与物理来源仍须由正式 prepare 判定。
    pub supported: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEffectiveOperationCapability {
    pub operation: String,
    pub implemented: bool,
    pub authorized: bool,
    pub supported: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEffectiveAssetCreationCapability {
    pub kind: db::AssetKind,
    pub implemented: bool,
    pub authorized: bool,
    pub supported: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEffectiveCapabilities {
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub authority_profile: String,
    pub query_scope: String,
    pub asset: Option<db::AssetId>,
    pub normal_project_ready: bool,
    pub commands: Vec<ProjectEffectiveCommandCapability>,
    pub domain_operations: Vec<ProjectEffectiveOperationCapability>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asset_creation: Vec<ProjectEffectiveAssetCreationCapability>,
    pub settings_fields: Vec<String>,
    pub unchanged_settings_fields: Vec<String>,
    pub limitations: Vec<String>,
}
