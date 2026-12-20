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
    Remote {
        session: String,
        token: String,
        binding: db::BlobId,
    },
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
            _ => None,
        }
    }
    pub fn is_document_project_command(&self) -> bool {
        matches!(&self.body, PreparedCommandBody::DocumentProject(_))
    }
    /// The original result lookup ticket for a project-scoped document command.
    pub fn document_project_result_ticket(&self) -> Option<crate::ProjectDocumentCommandTicket> {
        match &self.body {
            PreparedCommandBody::DocumentProject(plan) => Some(plan.ticket.clone()),
            _ => None,
        }
    }
    /// Keep this opaque ticket and the original session if an apply reply is lost.
    pub fn outcome_ticket(
        &self,
    ) -> Result<crate::ProjectPreparedOutcomeTicket, crate::ProjectSessionPortError> {
        match &self.body {
            PreparedCommandBody::Remote { .. }
            | PreparedCommandBody::Document(_)
            | PreparedCommandBody::DocumentProject(_) => Err(crate::ProjectSessionPortError::new(
                crate::ProjectSessionErrorCode::Unsupported,
                "prepared outcome ticket",
                "remote provider has no local prepared outcome evidence",
            )),
        }
    }
    pub fn preview(&self) -> &ProjectCommandPreview {
        &self.preview
    }
    /// 仅暴露原本地准备已核验的领域 no-op 事实；空 Diff 本身不是此事实。
    /// 远程协议未携带同等证据时返回 None，不替远程空预览背书。
    pub fn is_verified_domain_noop(&self) -> Option<bool> {
        match &self.body {
            PreparedCommandBody::Document(plan) => Some(plan.is_verified_domain_noop()),
            PreparedCommandBody::DocumentProject(_) => Some(false),
            PreparedCommandBody::Remote { .. } => None,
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
            PreparedCommandBody::Remote { .. } => Err(crate::ProjectSessionPortError::new(
                crate::ProjectSessionErrorCode::Unsupported,
                "prepared authorization requirements",
                "remote protocol does not provide complete authorization requirements",
            )),
        }
    }

    pub fn affected_assets(&self) -> &[db::AssetId] {
        &self.preview.affected_assets
    }
}

#[cfg(test)]
mod observation_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn empty_remote_preview_does_not_imply_verified_domain_noop() {
        let mut ids = SequenceIdGenerator::new(0x715eef);
        let plan = ProjectPreparedCommand {
            preview: ProjectCommandPreview {
                command_id: ids.generate(),
                expected_revision: ProjectRevision::INITIAL,
                changes: Vec::new(),
                affected_assets: Vec::new(),
                semantic_mapping: Vec::new(),
                imported_assets: Default::default(),
            },
            body: PreparedCommandBody::Remote {
                session: "remote".into(),
                token: "opaque".into(),
                binding: db::BlobId::for_bytes(b"remote-no-local-proof"),
            },
        };
        assert!(plan.preview().changes.is_empty());
        assert_eq!(plan.is_verified_domain_noop(), None);
    }
}
