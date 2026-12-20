use crate::{AuthorizationRequirement, ProjectChange, ProjectRevision};

/// Review material is serializable; the applicable plan is opaque and consumed exactly once.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectCommandPreview {
    pub command_id: crate::ProjectCommandId,
    pub expected_revision: ProjectRevision,
    pub changes: Vec<ProjectChange>,
    pub affected_assets: Vec<db::AssetId>,
    /// Stable declaration address migration for reviewed multi-resource extraction.
    /// This is informational and never rewrites another resource implicitly.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub semantic_mapping: Vec<(cell_semantics::SemanticRef, cell_semantics::SemanticRef)>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub imported_assets:
        std::collections::BTreeMap<crate::CandidateAssetKey, crate::ImportAssetIdentity>,
}
pub struct ProjectPreparedCommand {
    pub(crate) preview: ProjectCommandPreview,
    pub(crate) body: PreparedCommandBody,
}
pub(crate) enum PreparedCommandBody {
    Document(Box<crate::ProjectDocumentPreparedCommand>),
    DocumentProject(Box<crate::document_session::PreparedProjectDocumentCommand>),
}
impl ProjectPreparedCommand {
    pub fn document(plan: crate::ProjectDocumentPreparedCommand) -> Self {
        Self {
            preview: plan.preview().clone(),
            body: PreparedCommandBody::Document(Box::new(plan)),
        }
    }
    pub fn into_document(self) -> Option<crate::ProjectDocumentPreparedCommand> {
        match self.body {
            PreparedCommandBody::Document(plan) => Some(*plan),
            PreparedCommandBody::DocumentProject(_) => None,
        }
    }
    pub fn is_document_project_command(&self) -> bool {
        matches!(&self.body, PreparedCommandBody::DocumentProject(_))
    }
    /// The original result lookup ticket for a project-scoped document command.
    pub fn document_project_result_ticket(&self) -> Option<crate::ProjectDocumentCommandTicket> {
        match &self.body {
            PreparedCommandBody::DocumentProject(plan) => Some(plan.ticket.clone()),
            PreparedCommandBody::Document(_) => None,
        }
    }
    /// Keep this opaque ticket and the original session if an apply reply is lost.
    pub fn outcome_ticket(
        &self,
    ) -> Result<crate::ProjectPreparedOutcomeTicket, crate::ProjectSessionPortError> {
        match &self.body {
            PreparedCommandBody::Document(_) | PreparedCommandBody::DocumentProject(_) => {
                Err(crate::ProjectSessionPortError::new(
                    crate::ProjectSessionErrorCode::Unsupported,
                    "prepared outcome ticket",
                    "document session uses explicit command tickets instead of legacy prepared outcome tickets",
                ))
            }
        }
    }
    pub fn preview(&self) -> &ProjectCommandPreview {
        &self.preview
    }
    /// 仅暴露原本地准备已核验的领域 no-op 事实；空 Diff 本身不是此事实。
    pub fn is_verified_domain_noop(&self) -> Option<bool> {
        match &self.body {
            PreparedCommandBody::Document(plan) => Some(plan.is_verified_domain_noop()),
            PreparedCommandBody::DocumentProject(_) => Some(false),
        }
    }
    /// Complete local preparation requirements, including dependency reads. A Host may
    /// check these against its own narrower delegation grant before returning a preview.
    /// This observation is not permission to apply: the Session still reauthorizes the plan.
    pub fn authorization_requirements(
        &self,
    ) -> Result<&[AuthorizationRequirement], crate::ProjectSessionPortError> {
        match &self.body {
            PreparedCommandBody::Document(plan) => Ok(plan.authorization_requirements()),
            PreparedCommandBody::DocumentProject(plan) => Ok(&plan.requirements),
        }
    }

    pub fn affected_assets(&self) -> &[db::AssetId] {
        &self.preview.affected_assets
    }
}
