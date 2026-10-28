//! Exact saved author images for a portable closure. No working document is created.
use crate::*;
use cell_id::IdGenerator;
use cell_permission::PrincipalContext;
use cell_storage::{AsyncStorage, OperationContext};
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSavedAuthorDocumentRequest {
    pub project: ProjectId,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub expected_project_revision: ProjectRevision,
    pub max_bytes: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectSavedAuthorDocument {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub kind: AssetKind,
    pub hash: BlobId,
    pub bytes: Vec<u8>,
    pub references: Vec<ProjectDomainAssetReference>,
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub async fn read_saved_author_document(
        &self,
        principal: &PrincipalContext,
        request: &ProjectSavedAuthorDocumentRequest,
        context: &OperationContext,
    ) -> Result<ProjectSavedAuthorDocument, ProjectSessionPortError> {
        let read = self
            .read_resource_blob(
                principal,
                &ProjectResourceBlobRequest {
                    project: request.project,
                    asset: request.asset,
                    revision: request.revision,
                    role: "content".into(),
                    max_bytes: request.max_bytes,
                    expected_project_revision: Some(request.expected_project_revision),
                },
                context,
            )
            .await?;
        // 明确immutable revision已由下层按当前权限核验；退休只改变可见性，不删除身份。
        let kind = self
            .state()
            .catalog
            .assets
            .get(&request.asset)
            .or_else(|| self.state().catalog.retired_assets.get(&request.asset))
            .ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::NotFound,
                    "read saved author document",
                    "resource identity is no longer known",
                )
            })?
            .kind
            .clone();
        let adapter = self.known_adapter_for(request.asset).map_err(|e| {
            ProjectSessionPortError::from_command("read saved author document", e.code, e.message)
        })?;
        adapter.validate_commit(&read.bytes).map_err(|e| {
            ProjectSessionPortError::from_command("read saved author document", e.code, e.message)
        })?;
        let references = adapter.referenced_assets(&read.bytes).map_err(|e| {
            ProjectSessionPortError::from_command("read saved author document", e.code, e.message)
        })?;
        if references.len() > IMPORT_GRAPH_REFERENCES {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::BudgetExceeded,
                "read saved author document",
                "saved document reference budget exceeded",
            ));
        }
        Ok(ProjectSavedAuthorDocument {
            project: read.project,
            project_revision: read.project_revision,
            asset: read.asset,
            revision: read.revision,
            kind,
            hash: read.blob,
            bytes: read.bytes,
            references,
        })
    }
}
