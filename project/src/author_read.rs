//! Complete authorized author input, independent of paged semantic projections.
use super::*;
use cell_permission::PrincipalContext;
use cell_storage::OperationContext;
use db::{AssetId, AssetRevisionId, ProjectId};

const OPERATION: &str = "read author document";
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAuthorDocumentRequest {
    pub project: ProjectId,
    pub asset: AssetId,
    pub expected_project_revision: ProjectRevision,
    pub max_bytes: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectAuthorDocument {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub asset: AssetId,
    /// Current saved version, independent of the working document's revision counter.
    pub saved_revision: Option<AssetRevisionId>,
    /// Working copy first, otherwise saved or initial document; reads never create a copy.
    pub document: crate::ProjectWorkingCopy,
    /// Domain-validated references from the exact author bytes returned above.
    pub references: Vec<crate::ProjectDomainAssetReference>,
}
fn error(
    code: crate::ProjectSessionErrorCode,
    message: impl Into<String>,
) -> crate::ProjectSessionPortError {
    crate::ProjectSessionPortError::new(code, OPERATION, message)
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Resolve the internal import marker only on a returned author view. The
    /// accepted working copy and its shared byte/typed body remain unchanged.
    pub(super) fn import_author_view(
        &self,
        asset: AssetId,
        mut document: crate::ProjectWorkingCopy,
    ) -> Result<crate::ProjectWorkingCopy, ProjectCommandError> {
        if document.domain == "cell.import" {
            document.domain = self.adapter_for(asset)?.domain().to_string();
        }
        Ok(document)
    }

    pub async fn read_author_document(
        &self,
        principal: &PrincipalContext,
        request: &ProjectAuthorDocumentRequest,
        context: &OperationContext,
    ) -> Result<ProjectAuthorDocument, crate::ProjectSessionPortError> {
        use crate::ProjectSessionErrorCode as Code;
        context
            .check(0)
            .map_err(|e| crate::session_port::storage_port_error(OPERATION, &e))?;
        if self.recovery_required {
            return Err(error(
                Code::RecoveryRequired,
                "recover before reading author input",
            ));
        }
        if request.project != self.state.catalog.project_id {
            return Err(error(
                Code::InvalidTarget,
                "author input belongs to another project",
            ));
        }
        crate::external_plan::authorize(&self.state, principal, "asset.view", Some(request.asset))
            .map_err(|e| {
                crate::ProjectSessionPortError::from_command(OPERATION, e.code, e.message)
            })?;
        if request.expected_project_revision != self.revision {
            return Err(error(
                Code::RevisionConflict,
                "author input project revision is stale",
            ));
        }
        let expected_head = self
            .last_publication
            .as_ref()
            .and_then(|receipt| receipt.paths.get(crate::publication::PROJECT_HEAD_PATH))
            .copied()
            .flatten()
            .ok_or_else(|| error(Code::RecoveryRequired, "session has no verified Head"))?;
        self.verify_read_authority(context).await?;
        let bounded = context.clone().with_budget(
            context
                .byte_budget
                .unwrap_or(request.max_bytes)
                .min(request.max_bytes),
        );
        let document = crate::domain_query::read_document_with_context(
            &self.storage,
            &self.state,
            principal,
            &self.domain_adapters,
            request.asset,
            &bounded,
            self.reference_runtime().map(|runtime| &runtime.head.head),
        )
        .await
        .map_err(|e| crate::ProjectSessionPortError::from_command(OPERATION, e.code, e.message))?;
        self.verify_read_authority(context).await?;
        context
            .check(document.bytes.size_upper_bound() as u64)
            .map_err(|e| crate::session_port::storage_port_error(OPERATION, &e))?;
        let asset = &self.state.catalog.assets[&request.asset];
        let adapter = self
            .domain_adapters
            .iter()
            .find(|adapter| adapter.supports(&asset.kind))
            .ok_or_else(|| error(Code::Unsupported, "asset has no domain adapter"))?;
        let references = if let Some(root) = document.bytes.working_state().filter(|r| {
            r.referenced_assets().is_empty()
                && adapter.supports_independent_working_read(request.asset, r.as_ref())
        }) {
            root.referenced_assets().to_vec()
        } else {
            adapter.referenced_assets(&document.bytes).map_err(|e| {
                crate::ProjectSessionPortError::from_command(OPERATION, e.code, e.message)
            })?
        };
        if references.len() > crate::IMPORT_GRAPH_REFERENCES {
            return Err(error(
                Code::BudgetExceeded,
                "author references exceed budget",
            ));
        }
        let document = self
            .import_author_view(request.asset, document)
            .map_err(|cause| {
                crate::ProjectSessionPortError::from_command(OPERATION, cause.code, cause.message)
            })?;
        Ok(ProjectAuthorDocument {
            project: request.project,
            project_revision: self.revision,
            asset: request.asset,
            saved_revision: asset.current_revision,
            document,
            references,
        })
    }
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "import_author_view_tests.rs"]
mod import_author_view_tests;
