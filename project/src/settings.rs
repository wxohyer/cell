//! Revisioned project settings and the controlled project.json mirror.
use super::*;
use db::{BlobId, ProjectId, ProjectSettings};
use serde::{Deserialize, Serialize};


#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettingsQuery {
    pub project: ProjectId,
    pub expected_revision: ProjectRevision,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettingsView {
    pub project: ProjectId,
    pub revision: ProjectRevision,
    pub settings: ProjectSettings,
    pub read_only: bool,
    pub manifest_hash: BlobId,
    pub external_settings: Option<ProjectSettings>,
}

/// 设置的三个来源各自拥有准确身份；Saved选择不冒充真实发布或当前作者。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSettingsSource {
    Author,
    SelectedSaved,
    Published,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettingsSourceQuery {
    pub project: ProjectId,
    pub expected_revision: ProjectRevision,
    pub expected_cursor: crate::ProjectEditCursor,
    pub source: ProjectSettingsSource,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettingsSourceView {
    pub project: ProjectId,
    pub revision: ProjectRevision,
    pub cursor: crate::ProjectEditCursor,
    pub source: ProjectSettingsSource,
    /// 确切 typed Settings object 的digest，不是bootstrap文件摘要。
    pub source_token: BlobId,
    pub settings: ProjectSettings,
    pub read_only: bool,
    /// 作者相对logical Saved的dirty，不声称物理PublishedCommit等于Saved选择。
    pub author_dirty_vs_selected: bool,
}

