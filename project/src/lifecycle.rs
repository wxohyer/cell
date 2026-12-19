//! Host-bound commands for operations which precede a ProjectSession.
//! The Host supplies authority once. Requests cannot impersonate another principal.

use crate::{
    ProjectCommandId, ProjectCreateRequest, ProjectSessionHandle, ProjectStoreError,
    ProjectStoreErrorCode, ProjectStoreProvider, ProjectStoreRecord,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::{
    AuthorizationRequest, Effect, PolicyRule, PolicySet, PrincipalContext, ScopePath,
    SubjectSelector,
};
use serde::{Deserialize, Serialize};

const CREATE: &str = "project.lifecycle.create";
const IMPORT: &str = "project.lifecycle.import";
const RECOVER_CREATION: &str = "project.lifecycle.recover_creation";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ProjectLifecycleCommand {
    Create(ProjectCreateRequest),
    CreateWithProfile {
        request: ProjectCreateRequest,
        profile: String,
    },
    Import(crate::ProjectImportRequest),
    RecoverCreation(crate::ProjectCreationRecoveryRequest),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectLifecycleRequest {
    /// Create/Import use correlation only. Recovery binds the original publication.
    pub command_id: ProjectCommandId,
    pub command: ProjectLifecycleCommand,
}
impl ProjectLifecycleRequest {
    /// 恢复绑定原durable publication CID；它不是旧Create仅作correlation的外层ID。
    pub fn recover_creation(request: crate::ProjectCreationRecoveryRequest) -> Self {
        Self {
            command_id: request.context.publication().publication(),
            command: ProjectLifecycleCommand::RecoverCreation(request),
        }
    }
    pub fn import(request: crate::ProjectImportRequest) -> Self {
        Self {
            command_id: SystemIdGenerator.generate(),
            command: ProjectLifecycleCommand::Import(request),
        }
    }
    pub fn create_with_profile(request: ProjectCreateRequest, profile: String) -> Self {
        Self {
            command_id: SystemIdGenerator.generate(),
            command: ProjectLifecycleCommand::CreateWithProfile { request, profile },
        }
    }
    pub fn create(request: ProjectCreateRequest) -> Self {
        Self {
            command_id: SystemIdGenerator.generate(),
            command: ProjectLifecycleCommand::Create(request),
        }
    }
}

pub enum ProjectLifecycleOutcome {
    Created(ProjectSessionHandle),
    CreatedNeedsOpen {
        record: ProjectStoreRecord,
        error: ProjectStoreError,
    },
    Rejected(ProjectStoreError),
    /// A provider without a conclusive publication receipt must not encourage a blind retry.
    Unknown(ProjectStoreError),
}
pub struct ProjectLifecycleResult {
    pub command_id: ProjectCommandId,
    pub outcome: ProjectLifecycleOutcome,
}
impl ProjectLifecycleResult {
    /// Convenience for existing Host tasks. Published/unknown results retain their explicit type.
    pub fn into_session(self) -> Result<ProjectSessionHandle, ProjectStoreError> {
        match self.outcome {
            ProjectLifecycleOutcome::Created(session) => Ok(session),
            ProjectLifecycleOutcome::CreatedNeedsOpen { record, error } => {
                Err(ProjectStoreError::PublishedNeedsOpen {
                    record,
                    error: Box::new(error),
                })
            }
            ProjectLifecycleOutcome::Rejected(error) => Err(error),
            ProjectLifecycleOutcome::Unknown(error) => {
                Err(ProjectStoreError::OutcomeUnknown(Box::new(error)))
            }
        }
    }
}

/// A narrow capability handed to GUI, CLI or an authenticated agent by its trusted Host.
/// Provider storage and no-overwrite publication remain the only creation implementation.
pub struct ProjectLifecycleCommands<'a> {
    provider: &'a dyn ProjectStoreProvider,
    principal: PrincipalContext,
    policies: PolicySet,
    scope: ScopePath,
}
impl<'a> ProjectLifecycleCommands<'a> {
    pub async fn create_empty_document_project(
        &self,
        request: ProjectCreateRequest,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        self.create_empty_document_project_for_request(ProjectLifecycleRequest::create(request))
            .await
    }

    /// Preserve the original lifecycle command identity when publishing the
    /// project's initial checkpoint.
    pub async fn create_empty_document_project_for_request(
        &self,
        original: ProjectLifecycleRequest,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        let ProjectLifecycleCommand::Create(request) = original.command else {
            return Err(ProjectStoreError::Unsupported {
                operation: "create empty document project",
            });
        };
        self.create_document_project_for_command(
            request,
            crate::ProjectDocumentInitialState {
                main: None,
                assets: Vec::new(),
            },
            original.command_id,
        )
        .await
    }

    /// Create an independently versioned document project under the same
    /// trusted lifecycle capability used for ordinary project creation.
    pub async fn create_document_project(
        &self,
        request: ProjectCreateRequest,
        initial: crate::ProjectDocumentInitialState,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        self.create_document_project_for_command(request, initial, SystemIdGenerator.generate())
            .await
    }

    async fn create_document_project_for_command(
        &self,
        request: ProjectCreateRequest,
        initial: crate::ProjectDocumentInitialState,
        command: ProjectCommandId,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        let operation = "create document project";
        if !self.authorizes(CREATE) {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::PermissionDenied,
                operation,
                "project creation is not authorized",
            ));
        }
        if request.name.trim().is_empty()
            || request.name.len() > 255
            || request.name.chars().any(char::is_control)
        {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                operation,
                "project name is empty, invalid or too long",
            ));
        }
        self.provider
            .create_document_project(request, initial, command)
            .await
    }

    /// Capture the current author state of an open project (v1 or v3) and
    /// write a clean latest-format v3 document project to the target location.
    pub async fn save_project_as_document_project(
        &self,
        source: &dyn crate::ProjectSessionPort,
        request: ProjectCreateRequest,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        let operation = "save project as latest document format";
        if !self.authorizes(CREATE) {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::PermissionDenied,
                operation,
                "project creation is not authorized",
            ));
        }
        if request.name.trim().is_empty()
            || request.name.len() > 255
            || request.name.chars().any(char::is_control)
        {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                operation,
                "project name is empty, invalid or too long",
            ));
        }
        let snapshot = capture_project_save_as_snapshot(
            source,
            cell_storage::OperationContext::default(),
        )
        .await
        .map_err(|error| {
            let code = match error.code() {
                crate::ProjectSessionErrorCode::PermissionDenied => {
                    ProjectStoreErrorCode::PermissionDenied
                }
                crate::ProjectSessionErrorCode::Busy
                | crate::ProjectSessionErrorCode::LeaseBusy => ProjectStoreErrorCode::LeaseBusy,
                crate::ProjectSessionErrorCode::NotFound => ProjectStoreErrorCode::NotFound,
                crate::ProjectSessionErrorCode::RevisionConflict => ProjectStoreErrorCode::Conflict,
                crate::ProjectSessionErrorCode::InvalidRequest
                | crate::ProjectSessionErrorCode::InvalidTarget => {
                    ProjectStoreErrorCode::InvalidRequest
                }
                crate::ProjectSessionErrorCode::StorageUnavailable => {
                    ProjectStoreErrorCode::StorageUnavailable
                }
                _ => ProjectStoreErrorCode::Internal,
            };
            ProjectStoreError::provider_with_code(code, operation, error)
        })?;
        self.provider
            .create_document_project_from_snapshot(request, snapshot, SystemIdGenerator.generate())
            .await
    }

    pub async fn import_document_project_for_request(
        &self,
        original: ProjectLifecycleRequest,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        let operation = "import document project";
        let ProjectLifecycleCommand::Import(request) = original.command else {
            return Err(ProjectStoreError::Unsupported { operation });
        };
        if !self.authorizes(IMPORT) {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::PermissionDenied,
                operation,
                "project import is not authorized",
            ));
        }
        if !self.provider.capabilities().create {
            return Err(ProjectStoreError::Unsupported { operation });
        }
        self.provider.import_document_project(request).await
    }

    fn authorizes(&self, capability: &str) -> bool {
        let capability = capability.parse().expect("static capability");
        self.policies
            .authorize(AuthorizationRequest::new(
                &self.principal,
                &capability,
                &self.scope,
            ))
            .is_allowed()
    }
    /// Construct only at a trusted composition boundary, never from request-supplied identity.
    pub fn new(
        provider: &'a dyn ProjectStoreProvider,
        principal: PrincipalContext,
        policies: PolicySet,
        scope: ScopePath,
    ) -> Self {
        Self {
            provider,
            principal,
            policies,
            scope,
        }
    }

    /// Local desktop/browser owner authority. This is not remote authentication.
    /// Remote Hosts must use `new` with their authenticated subject and policy.
    pub fn trusted_local(provider: &'a dyn ProjectStoreProvider) -> Self {
        let mut ids = SystemIdGenerator;
        let principal = PrincipalContext::new(ids.generate());
        let scope: ScopePath = "project-store/local".parse().expect("static scope");
        let mut policies = PolicySet::new();
        for operation in [CREATE, IMPORT, RECOVER_CREATION] {
            policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    operation.parse().expect("static capability"),
                    scope.clone(),
                    Effect::Allow,
                ))
                .expect("unique policy");
        }
        Self::new(provider, principal, policies, scope)
    }

    pub async fn execute(&self, request: ProjectLifecycleRequest) -> ProjectLifecycleResult {
        let reject = |code, message| {
            ProjectLifecycleOutcome::Rejected(ProjectStoreError::provider_with_code(
                code,
                "project lifecycle command",
                message,
            ))
        };
        let capability = match &request.command {
            ProjectLifecycleCommand::Create(_)
            | ProjectLifecycleCommand::CreateWithProfile { .. } => CREATE,
            ProjectLifecycleCommand::Import(_) => IMPORT,
            ProjectLifecycleCommand::RecoverCreation(_) => RECOVER_CREATION,
        };
        let outcome = if !self.authorizes(capability) {
            reject(
                ProjectStoreErrorCode::PermissionDenied,
                "project lifecycle operation is not authorized",
            )
        } else if matches!(
            &request.command,
            ProjectLifecycleCommand::Create(_)
                | ProjectLifecycleCommand::CreateWithProfile { .. }
                | ProjectLifecycleCommand::Import(_)
        ) && !self.provider.capabilities().create
        {
            reject(
                ProjectStoreErrorCode::Unsupported,
                "provider cannot create projects",
            )
        } else if matches!(&request.command, ProjectLifecycleCommand::Create(create) | ProjectLifecycleCommand::CreateWithProfile { request: create, .. } if
            create.name.trim().is_empty()
            || create.name.len() > 255
            || create.name.chars().any(char::is_control))
        {
            reject(
                ProjectStoreErrorCode::InvalidRequest,
                "project name is empty, invalid or too long",
            )
        } else if matches!(&request.command, ProjectLifecycleCommand::RecoverCreation(recover) if recover.context.publication().publication() != request.command_id)
        {
            reject(
                ProjectStoreErrorCode::InvalidRequest,
                "creation recovery identity differs from original publication",
            )
        } else if let ProjectLifecycleCommand::RecoverCreation(recover) = &request.command
            && let Err(error) = recover.validate()
        {
            reject(ProjectStoreErrorCode::InvalidRequest, &error.message)
        } else {
            let result = match request.command {
                ProjectLifecycleCommand::Create(create) => {
                    self.provider.create_project(create).await
                }
                ProjectLifecycleCommand::CreateWithProfile { request, profile } => {
                    self.provider
                        .create_project_with_profile(request, profile)
                        .await
                }
                ProjectLifecycleCommand::Import(import) => {
                    self.provider.import_project(import).await
                }
                ProjectLifecycleCommand::RecoverCreation(recover) => {
                    self.provider.recover_project_creation(recover).await
                }
            };
            match result {
                Ok(session) => ProjectLifecycleOutcome::Created(session),
                Err(ProjectStoreError::PublishedNeedsOpen { record, error }) => {
                    ProjectLifecycleOutcome::CreatedNeedsOpen {
                        record,
                        error: *error,
                    }
                }
                Err(error) => match error.code() {
                    ProjectStoreErrorCode::InvalidRequest
                    | ProjectStoreErrorCode::InvalidLocator
                    | ProjectStoreErrorCode::AlreadyExists
                    | ProjectStoreErrorCode::PermissionDenied
                    | ProjectStoreErrorCode::AuthenticationRequired
                    | ProjectStoreErrorCode::Unsupported => {
                        ProjectLifecycleOutcome::Rejected(error)
                    }
                    _ => ProjectLifecycleOutcome::Unknown(error),
                },
            }
        };
        ProjectLifecycleResult {
            command_id: request.command_id,
            outcome,
        }
    }
}

/// Capture the full Author state of an open v3 document project faithfully,
/// preserving each asset's exact kind, saved revision, and raw-vs-paged
/// storage representation.
pub(crate) async fn capture_document_session_save_as_snapshot(
    doc: &dyn crate::ProjectDocumentSessionPort,
    context: cell_storage::OperationContext,
) -> Result<crate::ProjectDocumentSnapshotState, crate::ProjectSessionPortError> {
    use crate::{
        ProjectAuthorDocumentRequest, ProjectDocumentBlobImport, ProjectDocumentSnapshotAsset,
        ProjectDocumentSnapshotState, ProjectDocumentSource, ProjectResourceBlobRequest,
        ProjectSessionErrorCode, ProjectSessionPortError,
    };
    const OP: &str = "capture project for save as";
    const MAX_READ_BYTES: u64 = 256 << 20;
    {
        let source_manifest = doc.project_manifest(ProjectDocumentSource::Author)?;
        let revision = doc.current_revision()?;
        let project = source_manifest.project_id;
        let explicit_folders = source_manifest.document_folder_paths().unwrap_or_default();

        let mut records = Vec::new();
        let mut after = None;
        loop {
            let page = doc
                .list_project_documents(ProjectDocumentSource::Author, after, 128)
                .await?;
            if page.has_inaccessible_assets {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    OP,
                    "项目包含无权访问的资源，无法完整另存为",
                ));
            }
            if page.revision != revision {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    OP,
                    "项目在另存为过程中发生了变化，请重试",
                ));
            }
            records.extend(page.assets);
            if let Some(next) = page.next_after {
                after = Some(next);
            } else {
                break;
            }
        }

        let mut assets = Vec::with_capacity(records.len());
        for record in records {
            let raw_manifest = if let Some(saved_rev) = record.current_revision {
                doc.raw_document_blob_manifest(
                    project,
                    record.id,
                    saved_rev,
                    revision,
                    context.clone(),
                )
                .await?
            } else {
                None
            };
            let is_raw = raw_manifest.is_some();
            let (bytes, blobs) = if let Some(raw_manifest) = raw_manifest {
                let saved_rev = record.current_revision.ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Internal,
                        OP,
                        "原始资源缺少已保存修订",
                    )
                })?;
                let content_ref = raw_manifest
                    .iter()
                    .find(|b| b.role == "content")
                    .ok_or_else(|| {
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::Internal,
                            OP,
                            "原始资源缺少 content 主体",
                        )
                    })?;
                let content = doc
                    .read_document_blob(
                        ProjectResourceBlobRequest {
                            project,
                            asset: record.id,
                            revision: saved_rev,
                            role: "content".into(),
                            max_bytes: content_ref.len.max(1),
                            expected_project_revision: Some(revision),
                        },
                        context.clone(),
                    )
                    .await?;
                let mut aux_blobs = Vec::new();
                for blob_ref in raw_manifest.into_iter().filter(|b| b.role != "content") {
                    let blob = doc
                        .read_document_blob(
                            ProjectResourceBlobRequest {
                                project,
                                asset: record.id,
                                revision: saved_rev,
                                role: blob_ref.role.clone(),
                                max_bytes: blob_ref.len.max(1),
                                expected_project_revision: Some(revision),
                            },
                            context.clone(),
                        )
                        .await?;
                    aux_blobs.push(ProjectDocumentBlobImport {
                        reference: blob_ref,
                        bytes: blob.bytes,
                    });
                }
                (content.bytes, aux_blobs)
            } else {
                let author = doc
                    .read_execution_document(
                        ProjectAuthorDocumentRequest {
                            project,
                            asset: record.id,
                            expected_project_revision: revision,
                            max_bytes: MAX_READ_BYTES,
                        },
                        None,
                        context.clone(),
                    )
                    .await?;
                (author.document.bytes.as_ref().clone(), Vec::new())
            };
            assets.push(ProjectDocumentSnapshotAsset {
                asset: db::AssetImport {
                    id: record.id,
                    kind: record.kind,
                    path: record.path,
                    display_name: record.display_name,
                    tags: record.tags,
                    message: String::new(),
                    bytes,
                },
                saved_revision: record.current_revision,
                store_as_raw: is_raw,
                blobs,
            });
        }

        Ok(ProjectDocumentSnapshotState {
            source_manifest,
            explicit_folders,
            assets,
        })
    }
}

pub async fn capture_project_save_as_snapshot(
    source: &dyn crate::ProjectSessionPort,
    context: cell_storage::OperationContext,
) -> Result<crate::ProjectDocumentSnapshotState, crate::ProjectSessionPortError> {
    use crate::{
        ProjectAuthorDocumentRequest, ProjectDocumentBlobImport, ProjectDocumentSnapshotAsset,
        ProjectDocumentSnapshotState, ProjectEntryKind, ProjectEntryRef,
        ProjectResourceBlobRequest, ProjectRevision, ProjectSessionErrorCode,
        ProjectSessionPortError,
    };
    const OP: &str = "capture project for save as";
    const MAX_READ_BYTES: u64 = 256 << 20;

    if let Some(doc) = source.document_session() {
        return capture_document_session_save_as_snapshot(doc, context).await;
    }

    // Legacy v1 / ReferenceSession path
    let source_manifest = source.manifest().clone();
    let explorer = source.current_explorer_snapshot()?;
    let catalog = source.current_catalog()?;
    let revision = ProjectRevision::new(explorer.generation);
    let project = explorer.project_id;
    let mut explicit_folders = source_manifest.document_folder_paths().unwrap_or_default();
    for entry in &explorer.entries {
        if entry.kind == ProjectEntryKind::Folder
            && let ProjectEntryRef::Folder { path } = &entry.key
        {
            explicit_folders.insert(path.clone());
        }
    }

    let mut assets = Vec::with_capacity(catalog.assets.len());
    for record in catalog.assets.values() {
        let is_opaque = matches!(
            &record.kind,
            db::AssetKind::Image | db::AssetKind::Audio | db::AssetKind::Binary
        ) || matches!(&record.kind, db::AssetKind::Custom(name) if name == "gaussian-splat");
        let (bytes, blobs) = if is_opaque {
            let saved_rev = record.current_revision.ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::InvalidRequest,
                    OP,
                    "原始资源缺少已保存内容",
                )
            })?;
            let content = source
                .read_resource_blob(
                    ProjectResourceBlobRequest {
                        project,
                        asset: record.id,
                        revision: saved_rev,
                        role: "content".into(),
                        max_bytes: MAX_READ_BYTES,
                        expected_project_revision: Some(revision),
                    },
                    context.clone(),
                )
                .await?;
            (content.bytes, Vec::new())
        } else {
            let author = source
                .read_author_document(
                    ProjectAuthorDocumentRequest {
                        project,
                        asset: record.id,
                        expected_project_revision: revision,
                        max_bytes: MAX_READ_BYTES,
                    },
                    context.clone(),
                )
                .await?;
            let mut aux_blobs = Vec::new();
            if let Some(saved_rev) = record.current_revision {
                let rev_record = match catalog.revisions.get(&saved_rev) {
                    Some(found) => found.clone(),
                    None => {
                        source
                            .read_resource_package_revision(
                                project,
                                record.id,
                                saved_rev,
                                revision,
                                context.clone(),
                            )
                            .await?
                    }
                };
                for blob_ref in rev_record.blobs.into_iter().filter(|b| b.role != "content") {
                    let blob = source
                        .read_resource_blob(
                            ProjectResourceBlobRequest {
                                project,
                                asset: record.id,
                                revision: saved_rev,
                                role: blob_ref.role.clone(),
                                max_bytes: blob_ref.len.max(1),
                                expected_project_revision: Some(revision),
                            },
                            context.clone(),
                        )
                        .await?;
                    aux_blobs.push(ProjectDocumentBlobImport {
                        reference: blob_ref,
                        bytes: blob.bytes,
                    });
                }
            }
            (author.document.bytes.as_ref().clone(), aux_blobs)
        };
        let is_paged_document_kind = matches!(
            &record.kind,
            db::AssetKind::Scene
                | db::AssetKind::Blueprint
                | db::AssetKind::Prefab
                | db::AssetKind::Effect
        ) || matches!(
            &record.kind,
            db::AssetKind::Custom(name)
                if matches!(
                    name.as_str(),
                    "cell.effect"
                        | "ui"
                        | "render_recipe"
                        | "blueprint_library"
                        | "function_package"
                )
        );
        let store_as_raw = is_opaque || !blobs.is_empty() || !is_paged_document_kind;
        assets.push(ProjectDocumentSnapshotAsset {
            asset: db::AssetImport {
                id: record.id,
                kind: record.kind.clone(),
                path: record.path.clone(),
                display_name: record.display_name.clone(),
                tags: record.tags.clone(),
                message: String::new(),
                bytes,
            },
            saved_revision: record.current_revision,
            store_as_raw,
            blobs,
        });
    }

    Ok(ProjectDocumentSnapshotState {
        source_manifest,
        explicit_folders,
        assets,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{ProjectAccessMode, ProjectLocator, ProjectStoreCapabilities, ProjectStoreFuture};
    use std::cell::Cell;
    struct Probe(Cell<usize>);
    impl ProjectStoreProvider for Probe {
        fn capabilities(&self) -> ProjectStoreCapabilities {
            ProjectStoreCapabilities {
                create: true,
                ..Default::default()
            }
        }
        fn create_project(
            &self,
            _: ProjectCreateRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            self.0.set(self.0.get() + 1);
            Box::pin(async {
                Err(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::Transport,
                    "create",
                    "lost receipt",
                ))
            })
        }
        fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            unreachable!()
        }
        fn open_project(
            &self,
            _: ProjectLocator,
            _: ProjectAccessMode,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            unreachable!()
        }
        fn read_user_state(
            &self,
            _: db::ProjectId,
            _: &str,
        ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
            unreachable!()
        }
        fn write_user_state(
            &self,
            _: db::ProjectId,
            _: &str,
            _: Vec<u8>,
        ) -> ProjectStoreFuture<'_, ()> {
            unreachable!()
        }
    }

    #[test]
    fn authority_is_bound_before_request_and_unknown_results_are_not_retried() {
        let provider = Probe(Cell::new(0));
        let denied = ProjectLifecycleCommands::new(
            &provider,
            PrincipalContext::new(SystemIdGenerator.generate()),
            PolicySet::new(),
            "project-store/local".parse().unwrap(),
        );
        let request = || {
            ProjectLifecycleRequest::create(ProjectCreateRequest {
                name: "Example".into(),
                locator: None,
            })
        };
        assert!(matches!(
            pollster::block_on(denied.execute(request())).outcome,
            ProjectLifecycleOutcome::Rejected(_)
        ));
        assert_eq!(provider.0.get(), 0);
        assert!(matches!(
            pollster::block_on(denied.execute(ProjectLifecycleRequest::import(crate::ProjectImportRequest { files: Vec::new() }))).outcome,
            ProjectLifecycleOutcome::Rejected(error) if error.code() == ProjectStoreErrorCode::PermissionDenied
        ));
        assert_eq!(provider.0.get(), 0);
        let allowed = ProjectLifecycleCommands::trusted_local(&provider);
        let r = request();
        let id = r.command_id;
        let result = pollster::block_on(allowed.execute(r));
        assert_eq!(result.command_id, id);
        assert!(matches!(
            result.outcome,
            ProjectLifecycleOutcome::Unknown(_)
        ));
        assert_eq!(provider.0.get(), 1);
        assert!(matches!(
            pollster::block_on(allowed.execute(ProjectLifecycleRequest::create(
                ProjectCreateRequest {
                    name: "\n".into(),
                    locator: None,
                }
            )))
            .outcome,
            ProjectLifecycleOutcome::Rejected(_)
        ));
        assert_eq!(provider.0.get(), 1);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn save_project_as_rewrites_latest_v3_format_and_normalizes_legacy_effect_kind() {
        use std::collections::BTreeSet;

        let dir = tempfile::tempdir().expect("tempdir");
        let snapshot_root = dir.path().join("SnapshotSeed.cell");
        let legacy_root = dir.path().join("LegacyV1.cell");
        let saved_as_root = dir.path().join("SavedCopy.cell");
        let provider = crate::DesktopProjectStoreProvider::new();

        // 1. Verify create_document_project_from_snapshot writes latest v3 format,
        //    faithfully preserves asset kinds, saved revisions, raw-vs-paged storage mode
        //    (including raw Material without auxiliary blobs), manifest settings, and folders.
        let mut source_manifest =
            db::ProjectManifest::new(SystemIdGenerator.generate(), "Original");
        source_manifest.raytracing_enabled = true;
        source_manifest.description = "save-as test description".into();

        let effect_id: db::AssetId = SystemIdGenerator.generate();
        let raw_id: db::AssetId = SystemIdGenerator.generate();
        let raw_material_id: db::AssetId = SystemIdGenerator.generate();
        let pinned_effect_rev: db::AssetRevisionId = SystemIdGenerator.generate();
        let pinned_raw_rev: db::AssetRevisionId = SystemIdGenerator.generate();
        let pinned_material_rev: db::AssetRevisionId = SystemIdGenerator.generate();
        let aux_blob = b"auxiliary-texture-bytes".to_vec();
        let aux_digest = db::BlobId::for_bytes(&aux_blob);
        let raw_body = b"primary-raw-payload".to_vec();
        let material_body = br#"{"format":"cell-material","version":1}"#.to_vec();
        let effect_body = br#"{"name":"LegacyFire","version":1}"#.to_vec();

        let mut explicit_folders = BTreeSet::new();
        explicit_folders.insert(db::AssetPath::new("Effects/Fire").expect("folder path"));

        let seed_snapshot = crate::ProjectDocumentSnapshotState {
            source_manifest,
            explicit_folders,
            assets: vec![
                crate::ProjectDocumentSnapshotAsset {
                    asset: db::AssetImport {
                        id: effect_id,
                        kind: db::AssetKind::Custom("cell.effect".into()),
                        path: db::AssetPath::new("Effects/Fire/Flame.effect")
                            .expect("effect path"),
                        display_name: "Flame".into(),
                        tags: BTreeSet::new(),
                        message: String::new(),
                        bytes: effect_body.clone(),
                    },
                    saved_revision: Some(pinned_effect_rev),
                    store_as_raw: false,
                    blobs: Vec::new(),
                },
                crate::ProjectDocumentSnapshotAsset {
                    asset: db::AssetImport {
                        id: raw_material_id,
                        kind: db::AssetKind::Material,
                        path: db::AssetPath::new("Materials/Body.cellmaterial")
                            .expect("material path"),
                        display_name: "Body".into(),
                        tags: BTreeSet::new(),
                        message: String::new(),
                        bytes: material_body.clone(),
                    },
                    saved_revision: Some(pinned_material_rev),
                    store_as_raw: true,
                    blobs: Vec::new(),
                },
                crate::ProjectDocumentSnapshotAsset {
                    asset: db::AssetImport {
                        id: raw_id,
                        kind: db::AssetKind::Image,
                        path: db::AssetPath::new("Textures/Spark.png").expect("raw path"),
                        display_name: "Spark".into(),
                        tags: BTreeSet::new(),
                        message: String::new(),
                        bytes: raw_body.clone(),
                    },
                    saved_revision: Some(pinned_raw_rev),
                    store_as_raw: true,
                    blobs: vec![crate::ProjectDocumentBlobImport {
                        reference: db::BlobReference {
                            role: "image.pixels".into(),
                            blob: aux_digest,
                            len: aux_blob.len() as u64,
                        },
                        bytes: aux_blob.clone(),
                    }],
                },
            ],
        };

        let created = pollster::block_on(provider.create_document_project_from_snapshot(
            ProjectCreateRequest {
                name: "SnapshotSeed".into(),
                locator: Some(ProjectLocator::DesktopPath(snapshot_root.clone())),
            },
            seed_snapshot,
            SystemIdGenerator.generate(),
        ))
        .expect("create snapshot v3 project");
        drop(created);

        let descriptor_json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(snapshot_root.join("project.json")).expect("read project.json"),
        )
        .expect("parse project.json");
        assert_eq!(
            descriptor_json.get("format").and_then(|v| v.as_str()),
            Some(db::DOCUMENT_STORAGE_FORMAT)
        );
        assert_eq!(
            descriptor_json.get("version").and_then(|v| v.as_u64()),
            Some(u64::from(db::DOCUMENT_STORAGE_VERSION))
        );

        let reopened = pollster::block_on(provider.open_document_project(
            ProjectLocator::DesktopPath(snapshot_root),
            ProjectAccessMode::Writable,
        ))
        .expect("reopen snapshot v3 project");
        let reopened_manifest = reopened
            .project_manifest(crate::ProjectDocumentSource::Author)
            .expect("manifest");
        assert_eq!(reopened_manifest.format, db::DOCUMENT_STORAGE_FORMAT);
        assert_eq!(
            reopened_manifest.format_version,
            db::DOCUMENT_STORAGE_VERSION
        );
        assert_eq!(reopened_manifest.name, "SnapshotSeed");
        assert!(reopened_manifest.raytracing_enabled);
        assert_eq!(reopened_manifest.description, "save-as test description");
        let reopened_project = reopened_manifest.project_id;
        let reopened_revision = reopened.current_revision().expect("revision");
        let docs = pollster::block_on(reopened.list_project_documents(
            crate::ProjectDocumentSource::Author,
            None,
            64,
        ))
        .expect("list docs");
        assert_eq!(docs.assets.len(), 3);

        let saved_effect = docs
            .assets
            .iter()
            .find(|doc| doc.id == effect_id)
            .expect("effect asset preserved");
        assert_eq!(saved_effect.kind, db::AssetKind::Custom("cell.effect".into()));
        assert_eq!(saved_effect.path.as_str(), "Effects/Fire/Flame.effect");
        assert_eq!(saved_effect.current_revision, Some(pinned_effect_rev));

        let saved_material = docs
            .assets
            .iter()
            .find(|doc| doc.id == raw_material_id)
            .expect("material asset preserved");
        assert_eq!(saved_material.kind, db::AssetKind::Material);
        assert_eq!(saved_material.current_revision, Some(pinned_material_rev));
        let material_raw_manifest = pollster::block_on(reopened.raw_document_blob_manifest(
            reopened_project,
            raw_material_id,
            pinned_material_rev,
            reopened_revision,
            cell_storage::OperationContext::default(),
        ))
        .expect("read material raw manifest")
        .expect("raw material must keep raw_document_blob_manifest");
        assert!(material_raw_manifest.iter().any(|b| b.role == "content"));

        let saved_raw = docs
            .assets
            .iter()
            .find(|doc| doc.id == raw_id)
            .expect("raw asset preserved");
        assert_eq!(saved_raw.kind, db::AssetKind::Image);
        let saved_raw_rev = saved_raw.current_revision.expect("raw revision");
        assert_eq!(saved_raw_rev, pinned_raw_rev);

        let raw_manifest = pollster::block_on(reopened.raw_document_blob_manifest(
            reopened_project,
            raw_id,
            saved_raw_rev,
            reopened_revision,
            cell_storage::OperationContext::default(),
        ))
        .expect("read raw manifest")
        .expect("raw manifest present");
        assert!(raw_manifest.iter().any(|b| b.blob == aux_digest));

        let read_raw = pollster::block_on(reopened.read_document_blob(
            crate::ProjectResourceBlobRequest {
                project: reopened_project,
                asset: raw_id,
                revision: saved_raw_rev,
                role: "content".into(),
                max_bytes: raw_body.len() as u64,
                expected_project_revision: Some(reopened_revision),
            },
            cell_storage::OperationContext::default(),
        ))
        .expect("read raw content");
        assert_eq!(read_raw.bytes.as_slice(), raw_body.as_slice());

        let read_aux = pollster::block_on(reopened.read_document_blob(
            crate::ProjectResourceBlobRequest {
                project: reopened_project,
                asset: raw_id,
                revision: saved_raw_rev,
                role: "image.pixels".into(),
                max_bytes: aux_blob.len() as u64,
                expected_project_revision: Some(reopened_revision),
            },
            cell_storage::OperationContext::default(),
        ))
        .expect("read aux blob");
        assert_eq!(read_aux.bytes.as_slice(), aux_blob.as_slice());

        // 2b. Verify capturing and re-saving an open v3 document session succeeds
        //     (regression test for directory page limit <= 128).
        let v3_to_v3_root = dir.path().join("v3_to_v3_copy.cell");
        let v3_snapshot = pollster::block_on(capture_document_session_save_as_snapshot(
            reopened.as_ref(),
            cell_storage::OperationContext::default(),
        ))
        .expect("capture open v3 project for save as");
        let saved_from_v3 = pollster::block_on(provider.create_document_project_from_snapshot(
            ProjectCreateRequest {
                name: "ReSavedV3".into(),
                locator: Some(ProjectLocator::DesktopPath(v3_to_v3_root)),
            },
            v3_snapshot,
            SystemIdGenerator.generate(),
        ))
        .expect("save open v3 project as v3");
        let saved_from_v3_manifest = saved_from_v3
            .project_manifest(crate::ProjectDocumentSource::Author)
            .expect("re-saved v3 manifest");
        assert_ne!(saved_from_v3_manifest.project_id, reopened_project);
        assert_eq!(saved_from_v3_manifest.name, "ReSavedV3");
        assert!(saved_from_v3_manifest.raytracing_enabled);
        let saved_from_v3_docs = pollster::block_on(saved_from_v3.list_project_documents(
            crate::ProjectDocumentSource::Author,
            None,
            128,
        ))
        .expect("list re-saved v3 docs");
        assert_eq!(saved_from_v3_docs.assets.len(), 3);
        let saved_v3_project = saved_from_v3_manifest.project_id;
        let saved_v3_rev = saved_from_v3.current_revision().expect("re-saved v3 rev");
        assert!(
            pollster::block_on(saved_from_v3.raw_document_blob_manifest(
                saved_v3_project,
                raw_material_id,
                pinned_material_rev,
                saved_v3_rev,
                cell_storage::OperationContext::default(),
            ))
            .expect("read re-saved material raw manifest")
            .is_some(),
            "v3 -> v3 Save As must preserve raw storage mode for Material"
        );
        assert_eq!(
            saved_from_v3_docs
                .assets
                .iter()
                .find(|doc| doc.id == effect_id)
                .and_then(|doc| doc.current_revision),
            Some(pinned_effect_rev),
            "v3 -> v3 Save As must preserve effect saved_revision"
        );
        assert_eq!(
            saved_from_v3_docs
                .assets
                .iter()
                .find(|doc| doc.id == raw_id)
                .and_then(|doc| doc.current_revision),
            Some(pinned_raw_rev),
            "v3 -> v3 Save As must preserve raw saved_revision"
        );
        drop(saved_from_v3);
        drop(reopened);

        // 3. Verify ProjectLifecycleCommands::save_project_as_document_project upgrades an open
        //    v1 project session into a brand-new v3 document project.
        let v1_session = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "LegacyV1".into(),
            locator: Some(ProjectLocator::DesktopPath(legacy_root)),
        }))
        .expect("create v1 project");
        let v1_id = v1_session.manifest().project_id;
        let commands = ProjectLifecycleCommands::trusted_local(&provider);
        let saved_v3 = pollster::block_on(commands.save_project_as_document_project(
            v1_session.as_ref(),
            ProjectCreateRequest {
                name: "SavedCopy".into(),
                locator: Some(ProjectLocator::DesktopPath(saved_as_root.clone())),
            },
        ))
        .expect("save v1 project as v3");
        let saved_v3_manifest = saved_v3
            .project_manifest(crate::ProjectDocumentSource::Author)
            .expect("saved v3 manifest");
        assert_ne!(saved_v3_manifest.project_id, v1_id);
        assert_eq!(saved_v3_manifest.format, db::DOCUMENT_STORAGE_FORMAT);
        assert_eq!(
            saved_v3_manifest.format_version,
            db::DOCUMENT_STORAGE_VERSION
        );
        assert_eq!(saved_v3_manifest.name, "SavedCopy");
        drop(saved_v3);
        drop(v1_session);

        let v3_descriptor: serde_json::Value = serde_json::from_slice(
            &std::fs::read(saved_as_root.join("project.json")).expect("read v3 project.json"),
        )
        .expect("parse v3 project.json");
        assert_eq!(
            v3_descriptor.get("format").and_then(|v| v.as_str()),
            Some(db::DOCUMENT_STORAGE_FORMAT)
        );
        assert_eq!(
            v3_descriptor.get("version").and_then(|v| v.as_u64()),
            Some(u64::from(db::DOCUMENT_STORAGE_VERSION))
        );
    }
}
