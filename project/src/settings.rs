//! Revisioned project settings and the controlled project.json mirror.
use super::*;
use cell_storage::{OperationContext, StorageScheme, VirtualPath};
use db::{BlobId, ProjectId, ProjectManifest, ProjectSettings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
pub(crate) fn settings_candidate(
    state: &ProjectResourceState,
    settings: &ProjectSettings,
) -> Result<ProjectResourceState, ProjectCommandError> {
    settings.validate().map_err(command_error)?;
    let mut after = state.clone();
    after.catalog.project_name.clone_from(&settings.name);
    after.catalog.project_metadata = Some(settings.metadata());
    match settings.main {
        Some(asset) => {
            after.entrypoints.insert("main".into(), asset);
        }
        None => {
            after.entrypoints.remove("main");
        }
    }
    after.validate().map_err(command_error)?;
    Ok(after)
}

/// 原 whole-settings Command 的可逆操作和完整 Diff；Native/Web/cold共用。
pub(crate) fn settings_change(
    state: &ProjectResourceState,
    settings: &ProjectSettings,
    id: db::ChangeSetId,
    label: &str,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let before = current_settings(state);
    let after = settings_candidate(state, settings)?;
    let mut forward = vec![ProjectChange::ProjectSettingsChanged {
        before: Box::new(before.clone()),
        after: Box::new(settings.clone()),
    }];
    let mut reverse = vec![ProjectChange::ProjectSettingsChanged {
        before: Box::new(settings.clone()),
        after: Box::new(before.clone()),
    }];
    if before.main != settings.main {
        forward.push(ProjectChange::EntrypointChanged {
            role: "main".into(),
            before: before.main,
            after: settings.main,
        });
        reverse.push(ProjectChange::EntrypointChanged {
            role: "main".into(),
            before: settings.main,
            after: before.main,
        });
    }
    Ok(ProjectChangeSet::from_states(
        id,
        label,
        None,
        state,
        &after,
        forward,
        reverse,
        "project.settings.edit",
        crate::ProjectDependencyImpact {
            affected_assets: before.main.into_iter().chain(settings.main).collect(),
            blocking_dependents: Vec::new(),
        },
    )
    .with_settings_read_requirements(&state.catalog))
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// A pure Session check: external Manifest changes must remain queryable. Calling an
    /// authoritative file reader here would turn the candidate into a write/read barrier.
    pub(super) fn authorize_settings_main(
        &self,
        principal: &PrincipalContext,
        main: Option<db::AssetId>,
    ) -> Result<(), ProjectCommandError> {
        let Some(asset) = main else {
            return Ok(());
        };
        self.authorize_requirement(
            principal,
            &crate::AuthorizationRequirement::asset(&self.state.catalog, "asset.view", asset),
        )
        .map_err(|error| {
            ProjectCommandError::new(
                error.code,
                "main entrypoint is unavailable or not authorized",
            )
        })?;
        if self
            .state
            .catalog
            .assets
            .get(&asset)
            .is_none_or(|record| record.id != asset)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "main entrypoint is unavailable or not authorized",
            ));
        }
        Ok(())
    }

    /// 原Session三层设置的显式查询；caller必须绑定PR及作者cursor。
    pub async fn query_project_settings_source(
        &self,
        principal: &PrincipalContext,
        query: &ProjectSettingsSourceQuery,
    ) -> Result<ProjectSettingsSourceView, ProjectCommandError> {
        if query.expected_cursor != self.edit_cursor() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "settings source cursor changed",
            ));
        }
        let base = ProjectSettingsQuery {
            project: query.project,
            expected_revision: query.expected_revision,
        };
        let view = match query.source {
            ProjectSettingsSource::Author => self.query_project_settings(principal, &base).await?,
            ProjectSettingsSource::SelectedSaved => {
                self.query_selected_project_settings(principal, &base)
                    .await?
            }
            ProjectSettingsSource::Published => {
                self.query_published_project_settings(principal, &base)
                    .await?
            }
        };
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        if query.expected_cursor != self.edit_cursor() || query.expected_revision != self.revision {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "settings source changed during read",
            ));
        }
        Ok(ProjectSettingsSourceView {
            project: view.project,
            revision: view.revision,
            cursor: self.edit_cursor(),
            source: query.source,
            source_token: view.manifest_hash,
            settings: view.settings,
            read_only: view.read_only,
            author_dirty_vs_selected: self.has_unpublished_settings(),
        })
    }

    pub async fn query_project_settings(
        &self,
        principal: &PrincipalContext,
        query: &ProjectSettingsQuery,
    ) -> Result<ProjectSettingsView, ProjectCommandError> {
        if query.project != self.state.catalog.project_id {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "settings belong to another project",
            ));
        }
        self.authorize(principal, "project.view")?;
        if query.expected_revision != self.revision {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "project settings revision changed",
            ));
        }
        if let Some(reference) = &self.reference {
            self.read_authority_receipt().await.map_err(|e| {
                ProjectCommandError::new(ProjectErrorCode::RevisionConflict, e.to_string())
            })?;
            let settings = current_settings(&self.state);
            self.authorize_settings_main(principal, settings.main)?;
            // Public API retains the historical field name; the identity is the
            // actual selected Settings object, never the identity-only bootstrap.
            return Ok(ProjectSettingsView {
                project: query.project,
                revision: self.revision,
                settings,
                read_only: self.access_mode != ProjectAccessMode::Writable,
                manifest_hash: reference.settings.digest,
                external_settings: None,
            });
        }
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "settings query requires reference authority",
        ))
    }

    /// UndoSave解释的logical Saved Settings；与作者和真实PublishedCommit分别查询。
    pub async fn query_selected_project_settings(
        &self,
        principal: &PrincipalContext,
        query: &ProjectSettingsQuery,
    ) -> Result<ProjectSettingsView, ProjectCommandError> {
        if query.project != self.state.catalog.project_id {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "settings belong to another project",
            ));
        }
        self.authorize(principal, "project.view")?;
        if query.expected_revision != self.revision {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "selected settings revision changed",
            ));
        }
        let reference = self.reference.as_ref().ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "selected settings require reference authority",
            )
        })?;
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        let settings: ProjectSettings = crate::reference_format::read_mixed(
            &self.storage,
            &reference.pending,
            &reference.selected_settings,
            reference.project,
            crate::reference_format::Role::Settings,
            &mut crate::reference_format::Budget::cold(),
        )
        .await?;
        self.authorize_settings_main(principal, settings.main)?;
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(ProjectSettingsView {
            project: query.project,
            revision: self.revision,
            settings,
            read_only: true,
            manifest_hash: reference.selected_settings.digest,
            external_settings: None,
        })
    }

    /// 真实最后发布的 Settings；不把 UndoSave 的逻辑选择或当前作者值冒充物理保存。
    /// source token仍使用原字段名manifest_hash，但绑定确切Published Settings对象。
    pub async fn query_published_project_settings(
        &self,
        principal: &PrincipalContext,
        query: &ProjectSettingsQuery,
    ) -> Result<ProjectSettingsView, ProjectCommandError> {
        if query.project != self.state.catalog.project_id {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "settings belong to another project",
            ));
        }
        self.authorize(principal, "project.view")?;
        if query.expected_revision != self.revision {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "saved settings revision changed",
            ));
        }
        let reference = self.reference.as_ref().ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "saved settings require reference authority",
            )
        })?;
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        let mut budget = crate::reference_format::Budget::cold();
        let published: crate::reference_format::PublishedCommit =
            crate::reference_format::read_mixed(
                &self.storage,
                &crate::reference_format::ObjectBatch::default(),
                &reference.head.head.root_view.published_commit,
                reference.project,
                crate::reference_format::Role::PublishedCommit,
                &mut budget,
            )
            .await?;
        let settings = current_settings(self.published_state.as_ref().unwrap_or(&self.state));
        self.authorize_settings_main(principal, settings.main)?;
        let mut objects = crate::reference_format::ObjectBatch::default();
        let actual = objects.put(
            reference.project,
            crate::reference_format::Role::Settings,
            &settings,
            &mut budget,
        )?;
        if actual != published.settings {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "saved settings source metadata mismatch",
            ));
        }
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(ProjectSettingsView {
            project: query.project,
            revision: self.revision,
            settings,
            read_only: true,
            manifest_hash: published.settings.digest,
            external_settings: None,
        })
    }

    pub(super) async fn prepare_settings_change(
        &self,
        request: &ProjectCommandRequest,
        ids: &mut G,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        self.authorize(&request.principal, "project.settings.edit")?;
        let (manifest, actual_hash) =
            read_manifest(&self.storage, self.state.catalog.project_id).await?;
        let (settings, expected_manifest, external) = match &request.command {
            ProjectCommand::UpdateProjectSettings {
                settings,
                expected_manifest,
            } => (settings.clone(), *expected_manifest, false),
            ProjectCommand::RefreshProjectSettings { expected_manifest } => {
                (manifest.settings(), *expected_manifest, true)
            }
            _ => return Err(command_error("not a settings command")),
        };
        self.authorize_settings_main(
            &request.principal,
            self.state.entrypoints.get("main").copied(),
        )?;
        self.authorize_settings_main(&request.principal, settings.main)?;
        if actual_hash != expected_manifest {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "project.json changed after the settings form was loaded",
            ));
        }
        let baseline = self.published_state.as_ref().unwrap_or(&self.state);
        if !external
            && (baseline
                .catalog
                .project_manifest_hash
                .is_some_and(|hash| hash != actual_hash)
                || manifest.settings() != current_settings(baseline))
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "refresh the external project.json changes before saving settings",
            ));
        }
        settings.validate().map_err(command_error)?;
        // Refresh is intentionally limited to the mutable settings fields. Other entrypoint
        // roles and immutable identity/format fields cannot be changed by this form.
        if external
            && manifest
                .entrypoints
                .iter()
                .filter(|(role, _)| role.as_str() != "main")
                .collect::<BTreeMap<_, _>>()
                != self
                    .state
                    .entrypoints
                    .iter()
                    .filter(|(role, _)| role.as_str() != "main")
                    .collect::<BTreeMap<_, _>>()
        {
            return Err(command_error(
                "external changes to other entrypoint roles need a dedicated command",
            ));
        }
        let after = settings_candidate(&self.state, &settings)?;
        if let Some(asset) = settings.main {
            self.validate_entrypoint_target("main", asset, &after)?;
        }
        self.validate_entrypoint_transition(&self.state, &after)?;
        let mut change = settings_change(&self.state, &settings, ids.generate(), &request.label)?;
        change.external_inputs = Some(Arc::new(crate::staging::ExternalPublicationInputs {
            expected: BTreeMap::from([(MANIFEST_PATH.into(), Some(actual_hash))]),
            content: BTreeMap::new(),
        }));
        Ok(change)
    }

    /// Compute the exact mirror before publication and bind it to the candidate Catalog.
    /// All callers, including Undo/Redo and SetEntrypoint, share this path.
    pub(super) async fn bind_settings_manifest(
        &self,
        candidate: &mut ProjectResourceState,
        external: Option<&crate::staging::ExternalPublicationInputs>,
    ) -> Result<(), ProjectCommandError> {
        self.bind_settings_manifest_from(&self.state, candidate, external)
            .await
    }

    pub(super) async fn bind_settings_manifest_from(
        &self,
        before: &ProjectResourceState,
        candidate: &mut ProjectResourceState,
        external: Option<&crate::staging::ExternalPublicationInputs>,
    ) -> Result<(), ProjectCommandError> {
        if candidate.catalog.project_metadata.is_none() && before.catalog.project_metadata.is_none()
        {
            return Ok(());
        }
        let changed = current_settings(before) != current_settings(candidate)
            || before.entrypoints != candidate.entrypoints
            || external.is_some_and(|e| e.expected.contains_key(MANIFEST_PATH));
        if !changed {
            return Ok(());
        }
        let (mut manifest, actual_hash) =
            read_manifest(&self.storage, self.state.catalog.project_id).await?;
        let expected = external
            .and_then(|e| e.expected.get(MANIFEST_PATH))
            .copied()
            .flatten()
            .or(before.catalog.project_manifest_hash);
        if expected.is_some_and(|hash| hash != actual_hash) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "project.json changed before publication",
            ));
        }
        manifest.apply_settings(&current_settings(candidate));
        manifest.entrypoints.clone_from(&candidate.entrypoints);
        manifest.updated_at = candidate.catalog.updated_at;
        let bytes = crate::publication::readable_json_bytes(&manifest).map_err(command_error)?;
        candidate.catalog.project_manifest_hash = Some(BlobId::for_bytes(&bytes));
        Ok(())
    }
}

/// Derive a mirror only from a validated candidate, never from a frontend-supplied path/blob.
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "settings_tests.rs"]
mod tests;
