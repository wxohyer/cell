//! Revisioned project settings and the controlled project.json mirror.
use super::*;
use cell_storage::{OperationContext, StorageScheme, VirtualPath};
use db::{BlobId, ProjectId, ProjectManifest, ProjectSettings};
use serde::{Deserialize, Serialize};

pub(crate) const MANIFEST_PATH: &str = "project.json";
const MANIFEST_LIMIT: usize = 64 * 1024;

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

pub(crate) fn current_settings(state: &ProjectResourceState) -> ProjectSettings {
    let metadata = state.catalog.project_metadata.clone().unwrap_or_default();
    ProjectSettings {
        name: state.catalog.project_name.clone(),
        author: metadata.author,
        description: metadata.description,
        version: metadata.version,
        icon: metadata.icon,
        raytracing_enabled: metadata.raytracing_enabled,
        main: state.entrypoints.get("main").copied(),
    }
}

fn command_error(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
}

pub(crate) async fn read_manifest<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
) -> Result<(ProjectManifest, BlobId), ProjectCommandError> {
    let path = VirtualPath::new(StorageScheme::Project, MANIFEST_PATH).map_err(command_error)?;
    let metadata = storage.metadata_async(&path).await.map_err(command_error)?;
    if metadata.is_directory || metadata.len > MANIFEST_LIMIT as u64 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "project.json exceeds the 64 KiB settings budget",
        ));
    }
    let bytes = storage
        .read_async(&path, &OperationContext::default())
        .await
        .map_err(command_error)?;
    if bytes.len() > MANIFEST_LIMIT {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "project.json exceeds the settings budget",
        ));
    }
    let manifest: ProjectManifest = serde_json::from_slice(&bytes).map_err(command_error)?;
    manifest.validate().map_err(command_error)?;
    if manifest.project_id != project {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::InvalidTarget,
            "project.json belongs to another project",
        ));
    }
    Ok((manifest, BlobId::for_bytes(&bytes)))
}

/// 所有 Settings producer 复用同一纯候选；不读镜像文件、不发布或分配身份。
pub(crate) async fn manifest_publication<S: AsyncStorage>(
    storage: &S,
    before: &ProjectResourceState,
    after: &ProjectResourceState,
    external: Option<&crate::staging::ExternalPublicationInputs>,
) -> Result<Option<(Vec<u8>, BlobId)>, crate::ProjectCommitError> {
    if before.catalog.project_manifest_hash == after.catalog.project_manifest_hash
        && !external.is_some_and(|inputs| inputs.expected.contains_key(MANIFEST_PATH))
    {
        return Ok(None);
    }
    let Some(after_hash) = after.catalog.project_manifest_hash else {
        return Ok(None);
    };
    let (mut manifest, actual_hash) = read_manifest(storage, after.catalog.project_id)
        .await
        .map_err(|e| crate::ProjectCommitError::InvalidPlan(e.to_string()))?;
    let expected = external
        .and_then(|e| e.expected.get(MANIFEST_PATH))
        .copied()
        .flatten()
        .or(before.catalog.project_manifest_hash)
        .unwrap_or(actual_hash);
    if actual_hash != expected {
        return Err(crate::ProjectCommitError::PreconditionConflict {
            path: MANIFEST_PATH.into(),
        });
    }
    manifest.apply_settings(&current_settings(after));
    manifest.entrypoints.clone_from(&after.entrypoints);
    manifest.updated_at = after.catalog.updated_at;
    let bytes = crate::publication::readable_json_bytes(&manifest)?;
    if BlobId::for_bytes(&bytes) != after_hash {
        return Err(crate::ProjectCommitError::PreconditionConflict {
            path: MANIFEST_PATH.into(),
        });
    }
    Ok(Some((bytes, expected)))
}
