//! Authorized reads of one immutable revision block from the live project session.

use cell_id::IdGenerator;
use cell_permission::PrincipalContext;
use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath};
use db::{AssetId, AssetRevisionId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};

use crate::{
    ProjectResourceSession, ProjectRevision, ProjectSessionErrorCode, ProjectSessionPortError,
};

const OPERATION: &str = "read resource blob";
const MAX_ROLE_BYTES: usize = 128;
// Head contains fixed-size identities and hashes. Metadata reads have their own small bound;
// request.max_bytes and OperationContext.byte_budget bound the requested payload.
const MAX_HEAD_BYTES: u64 = 4096;

/// An exact immutable block identity. `revision` never falls back to the current revision.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectResourceBlobRequest {
    pub project: ProjectId,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub role: String,
    pub max_bytes: u64,
    /// Fix this for every read in a resource snapshot to reject mixed project generations.
    pub expected_project_revision: Option<ProjectRevision>,
}

/// Verified payload plus the identities against which permissions and integrity were checked.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectResourceBlob {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub role: String,
    pub blob: BlobId,
    pub bytes: Vec<u8>,
}

/// Trusted composition view of the saved metadata root. This is not an
/// execution grant; each selected blob still requires current asset.view.
#[derive(Clone, Debug)]
pub struct ProjectSavedPublicationSnapshot {
    pub project_revision: ProjectRevision,
    pub catalog: db::ResourceCatalog,
    pub entrypoints: std::collections::BTreeMap<String, AssetId>,
}

impl<S, G> ProjectResourceSession<S, G>
where
    S: AsyncStorage,
    G: IdGenerator + Clone,
{
    /// Read the last published metadata root from this authority, never the
    /// accepted author Catalog or an independently reopened storage Session.
    pub async fn saved_publication_snapshot(
        &self,
        principal: &PrincipalContext,
        project: ProjectId,
        expected: ProjectRevision,
    ) -> Result<ProjectSavedPublicationSnapshot, ProjectSessionPortError> {
        if self.recovery_required() {
            return Err(error(
                ProjectSessionErrorCode::RecoveryRequired,
                "recover before saved publication read",
            ));
        }
        if project != self.state().catalog.project_id {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "saved publication belongs to another project",
            ));
        }
        if expected != self.revision() {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "saved publication baseline changed",
            ));
        }
        crate::external_plan::authorize(self.state(), principal, "project.view", None)
            .map_err(|e| ProjectSessionPortError::from_command(OPERATION, e.code, e.message))?;
        self.verify_read_authority(&OperationContext::default())
            .await?;
        let state = self.saved_publication_state();
        Ok(ProjectSavedPublicationSnapshot {
            project_revision: self.revision(),
            catalog: state.catalog.clone(),
            entrypoints: state.entrypoints.clone(),
        })
    }

    pub async fn read_saved_publication_blob(
        &self,
        principal: &PrincipalContext,
        request: &ProjectResourceBlobRequest,
        context: &OperationContext,
    ) -> Result<ProjectResourceBlob, ProjectSessionPortError> {
        self.read_resource_blob_in(principal, request, context, true)
            .await
    }

    /// Reads only the named block, without creating a working copy, cache, or history entry.
    /// Hosts bind `principal` to their session identity and retain exclusive operation ownership
    /// until this future completes or is dropped. Read-only managed sessions are supported.
    pub async fn read_resource_blob(
        &self,
        principal: &PrincipalContext,
        request: &ProjectResourceBlobRequest,
        context: &OperationContext,
    ) -> Result<ProjectResourceBlob, ProjectSessionPortError> {
        self.read_resource_blob_in(principal, request, context, false)
            .await
    }

    async fn read_resource_blob_in(
        &self,
        principal: &PrincipalContext,
        request: &ProjectResourceBlobRequest,
        context: &OperationContext,
        saved: bool,
    ) -> Result<ProjectResourceBlob, ProjectSessionPortError> {
        let state = if saved {
            self.saved_publication_state()
        } else {
            self.state()
        };
        context.check(0).map_err(storage_error)?;
        if self.recovery_required() {
            return Err(error(
                ProjectSessionErrorCode::RecoveryRequired,
                "recover before reading resource data",
            ));
        }
        if request.project != self.state().catalog.project_id {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "resource request belongs to another project",
            ));
        }
        if request.role.is_empty()
            || request.role.len() > MAX_ROLE_BYTES
            || request.role.chars().any(char::is_control)
        {
            return Err(error(
                ProjectSessionErrorCode::InvalidRequest,
                "resource role must contain 1..128 bytes without control characters",
            ));
        }
        // Authorize before returning asset/revision existence or role metadata, using the
        // session's authoritative policies rather than opening a second Catalog owner.
        crate::external_plan::authorize(self.state(), principal, "asset.view", Some(request.asset))
            .map_err(|e| ProjectSessionPortError::from_command(OPERATION, e.code, e.message))?;
        if request
            .expected_project_revision
            .is_some_and(|expected| expected != self.revision())
        {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "resource snapshot project revision is stale",
            ));
        }
        // 明确版本读取可访问已退休但身份仍保留的资源；Saved publication 的普通
        // payload 入口仍只接受物理活动资产，不能据此复活 CurrentAuthor。
        let known = state.catalog.assets.contains_key(&request.asset)
            || (!saved && state.catalog.retired_assets.contains_key(&request.asset));
        if !known {
            return Err(error(
                ProjectSessionErrorCode::NotFound,
                "resource asset is outside the requested identity scope",
            ));
        }
        let revision = state
            .catalog
            .revisions
            .get(&request.revision)
            .ok_or_else(|| {
                error(
                    ProjectSessionErrorCode::NotFound,
                    "resource revision does not exist",
                )
            })?;
        if revision.asset_id != request.asset {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "resource revision belongs to another asset",
            ));
        }
        let reference = revision
            .blobs
            .iter()
            .find(|blob| blob.role == request.role)
            .ok_or_else(|| {
                error(
                    ProjectSessionErrorCode::NotFound,
                    "resource revision has no requested role",
                )
            })?;
        context.check(reference.len).map_err(storage_error)?;
        if reference.len > request.max_bytes || usize::try_from(reference.len).is_err() {
            return Err(error(
                ProjectSessionErrorCode::BudgetExceeded,
                "resource block exceeds the requested byte limit",
            ));
        }

        let expected_head = self
            .last_publication()
            .and_then(|receipt| receipt.paths.get(crate::publication::PROJECT_HEAD_PATH))
            .copied()
            .flatten()
            .ok_or_else(|| {
                error(
                    ProjectSessionErrorCode::RecoveryRequired,
                    "session has no verified Head",
                )
            })?;
        self.verify_read_authority(context).await?;

        if request.role == "content"
            && let Some(runtime) = self.reference_runtime()
        {
            // 当前活动资产保原解析路径；明确旧版本读还可用已知退休身份校验正文。
            let adapter = if self.state().catalog.assets.contains_key(&request.asset) {
                self.adapter_for(request.asset)
            } else {
                self.known_adapter_for(request.asset)
            }
            .map_err(|e| ProjectSessionPortError::from_command(OPERATION, e.code, e.message))?;
            runtime
                .validate_saved_binding(self.storage(), request.asset, revision, adapter.as_ref())
                .await
                .map_err(|e| ProjectSessionPortError::from_command(OPERATION, e.code, e.message))?;
        }
        let path =
            crate::publication::resource_object_path(reference.blob).map_err(storage_error)?;
        let metadata = self
            .storage()
            .metadata_async(&path)
            .await
            .map_err(storage_error)?;
        context.check(0).map_err(storage_error)?;
        if metadata.is_directory || metadata.len != reference.len {
            return Err(error(
                ProjectSessionErrorCode::StorageUnavailable,
                "resource block metadata does not match its declared length",
            ));
        }
        // As in db::ResourceRepository::load_revision_blob, the declared length bounds the
        // allocation even if the object grows after metadata was checked.
        let bounded = context.clone().with_budget(reference.len);
        let bytes = self
            .storage()
            .read_async(&path, &bounded)
            .await
            .map_err(storage_error)?;
        bounded.check(bytes.len() as u64).map_err(storage_error)?;
        if bytes.len() as u64 != reference.len || BlobId::for_bytes(&bytes) != reference.blob {
            return Err(error(
                ProjectSessionErrorCode::StorageUnavailable,
                "resource block failed length or digest verification",
            ));
        }
        // A read-only session may share storage with another writer. Reject a Head switch
        // during I/O; never return bytes labelled with the old project generation.
        if request.role == "content" {
            self.validate_resource_document(state, request.asset, &bytes)
                .await
                .map_err(|e| ProjectSessionPortError::from_command(OPERATION, e.code, e.message))?;
        }
        self.verify_read_authority(context).await?;
        context.check(bytes.len() as u64).map_err(storage_error)?;
        Ok(ProjectResourceBlob {
            project: request.project,
            project_revision: self.revision(),
            asset: request.asset,
            revision: request.revision,
            role: request.role.clone(),
            blob: reference.blob,
            bytes,
        })
    }
}

pub(crate) async fn verify_head<S: AsyncStorage>(
    storage: &S,
    expected: BlobId,
    context: &OperationContext,
) -> Result<(), ProjectSessionPortError> {
    context.check(0).map_err(storage_error)?;
    let path = VirtualPath::new(
        StorageScheme::Project,
        crate::publication::PROJECT_HEAD_PATH,
    )
    .map_err(storage_error)?;
    let bounded = context.clone().with_budget(MAX_HEAD_BYTES);
    let bytes = storage
        .read_async(&path, &bounded)
        .await
        .map_err(storage_error)?;
    bounded.check(bytes.len() as u64).map_err(storage_error)?;
    let mut budget = crate::reference_format::Budget::cold();
    let head: crate::reference_format::Head = crate::reference_format::decode(
        &bytes,
        crate::reference_format::Role::PublicationPlan,
        &mut budget,
    )
    .map_err(|_| {
        error(
            ProjectSessionErrorCode::StorageUnavailable,
            "project reference HEAD is invalid",
        )
    })?;
    head.validate().map_err(|_| {
        error(
            ProjectSessionErrorCode::StorageUnavailable,
            "project reference HEAD violates its contract",
        )
    })?;
    if BlobId::for_bytes(&bytes) != expected {
        return Err(error(
            ProjectSessionErrorCode::RevisionConflict,
            "project HEAD changed; reload the resource snapshot",
        ));
    }
    Ok(())
}

fn error(code: ProjectSessionErrorCode, message: &str) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, OPERATION, message)
}

fn storage_error(error: cell_storage::StorageError) -> ProjectSessionPortError {
    crate::session_port::storage_port_error(OPERATION, &error)
}
