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
        self.authoritative_receipt(None).await.map_err(|e| {
            ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, e.to_string())
        })?;
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let head = publisher
            .head()
            .await
            .map_err(command_error)?
            .ok_or_else(|| command_error("managed Head missing"))?;
        let (manifest, manifest_hash) = read_manifest(&self.storage, query.project).await?;
        let mut settings = current_settings(&self.state);
        // Old projects have no accepted metadata yet. Display their existing informational
        // fields, but never replace the authoritative main entry with a stale opening Manifest.
        if self.state.catalog.project_metadata.is_none() {
            settings.author = manifest.author.clone();
            settings.description = manifest.description.clone();
            settings.version = manifest.version.clone();
            settings.icon = manifest.icon.clone();
            settings.raytracing_enabled = manifest.raytracing_enabled;
        }
        let disk_settings = manifest.settings();
        self.authorize_settings_main(principal, settings.main)?;
        self.authorize_settings_main(principal, disk_settings.main)?;
        let baseline = self.published_state.as_ref().unwrap_or(&self.state);
        let external_settings = (disk_settings != current_settings(baseline)
            || baseline
                .catalog
                .project_manifest_hash
                .is_some_and(|hash| hash != manifest_hash))
        .then_some(disk_settings);
        if publisher.head().await.map_err(command_error)? != Some(head.clone()) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Head changed during settings query",
            ));
        }
        Ok(ProjectSettingsView {
            project: query.project,
            revision: self.revision,
            settings,
            read_only: self.access_mode != ProjectAccessMode::Writable,
            manifest_hash,
            external_settings,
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
        let before = current_settings(&self.state);
        let mut after = self.state.clone();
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
        if let Some(asset) = settings.main {
            self.validate_entrypoint_target("main", asset, &after)?;
        }
        self.validate_entrypoint_transition(&self.state, &after)?;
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
        let mut change = ProjectChangeSet::from_states(
            ids.generate(),
            &request.label,
            None,
            &self.state,
            &after,
            forward,
            reverse,
            "project.settings.edit",
            crate::ProjectDependencyImpact {
                affected_assets: before.main.into_iter().chain(settings.main).collect(),
                blocking_dependents: Vec::new(),
            },
        )
        .with_settings_read_requirements(&self.state.catalog);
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
