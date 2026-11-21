use crate::{
    AuthorizationRequirement, ProjectChange, ProjectChangeSet, ProjectCommandRequest,
    ProjectRevision,
};

/// A reviewed command with immutable inputs, allocated identities, and exact candidate operations.
/// This value is consumed on apply; it cannot be deserialized or edited by a caller.
pub struct PreparedProjectCommand<G = cell_id::SystemIdGenerator> {
    pub(crate) request: ProjectCommandRequest,
    pub(crate) outcome_ticket: crate::ProjectPreparedOutcomeTicket,
    pub(crate) change: ProjectChangeSet,
    pub(crate) next_ids: G,
    pub(crate) head: crate::publication::ProjectHead,
    /// Session-local generation of the in-memory author state. Every state replacement
    /// advances it, including a reload that retains the same published revision.
    pub(crate) state_epoch: u64,
    pub(crate) adapter_count: usize,
    pub(crate) import: Option<crate::import_graph::PreparedImport>,
}
impl<G> PreparedProjectCommand<G> {
    pub fn outcome_ticket(&self) -> crate::ProjectPreparedOutcomeTicket {
        self.outcome_ticket.clone()
    }
    pub fn command_id(&self) -> crate::ProjectCommandId {
        self.request.command_id
    }
    pub fn expected_revision(&self) -> ProjectRevision {
        self.request.expected_revision
    }
    pub fn changes(&self) -> &[ProjectChange] {
        self.change.forward_changes()
    }
    pub fn is_verified_domain_noop(&self) -> bool {
        self.change.is_verified_domain_noop()
    }
    pub fn authorization_requirements(&self) -> &[AuthorizationRequirement] {
        self.change.authorization_requirements(false)
    }
    pub fn affected_assets(&self) -> &[db::AssetId] {
        &self.change.affected_assets
    }
    pub fn imported_assets(
        &self,
    ) -> std::collections::BTreeMap<crate::CandidateAssetKey, crate::ImportAssetIdentity> {
        self.import
            .as_ref()
            .map(|import| import.assets.clone())
            .unwrap_or_default()
    }
    pub fn estimated_size_bytes(&self) -> usize {
        db::ReversibleOperation::<crate::ProjectResourceState>::estimated_bytes(&self.change)
    }
}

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
    Local(Box<PreparedProjectCommand>),
    Document(Box<crate::ProjectDocumentPreparedCommand>),
    DocumentProject(Box<crate::document_session::PreparedProjectDocumentCommand>),
    #[cfg(feature = "memory-first-authoring")]
    ReferenceImport(Box<crate::history::reference_import::PreparedReferenceImport>),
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
            PreparedCommandBody::Local(plan) => Ok(plan.outcome_ticket()),
            #[cfg(feature = "memory-first-authoring")]
            PreparedCommandBody::ReferenceImport(plan) => Ok(plan.control.ticket.clone()),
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
            PreparedCommandBody::Local(plan) => Some(plan.is_verified_domain_noop()),
            PreparedCommandBody::Document(plan) => Some(plan.is_verified_domain_noop()),
            PreparedCommandBody::DocumentProject(_) => Some(false),
            #[cfg(feature = "memory-first-authoring")]
            PreparedCommandBody::ReferenceImport(_) => Some(false),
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
            PreparedCommandBody::Local(plan) => Ok(plan.authorization_requirements()),
            PreparedCommandBody::Document(plan) => Ok(plan.authorization_requirements()),
            PreparedCommandBody::DocumentProject(plan) => Ok(&plan.requirements),
            #[cfg(feature = "memory-first-authoring")]
            PreparedCommandBody::ReferenceImport(plan) => {
                Ok(plan.plan.authorization_requirements())
            }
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
    #[cfg(feature = "memory-first-authoring")]
    pub fn author_result_query(
        &self,
        max_bytes: usize,
    ) -> Option<crate::ProjectCommandResultQuery> {
        match &self.body {
            PreparedCommandBody::ReferenceImport(prepared) => prepared.plan.result_query(max_bytes),
            _ => None,
        }
    }
    #[cfg(feature = "memory-first-authoring")]
    pub(crate) fn reference_import(
        plan: crate::ProjectPreparedSessionEdit,
        control: crate::history::reference_import::ReferenceImportControl,
    ) -> Self {
        let mut preview = plan.preview().clone();
        preview.imported_assets = control.assets.clone();
        Self {
            preview,
            body: PreparedCommandBody::ReferenceImport(Box::new(
                crate::history::reference_import::PreparedReferenceImport { plan, control },
            )),
        }
    }
    pub(crate) fn local(plan: PreparedProjectCommand) -> Self {
        Self {
            preview: ProjectCommandPreview {
                command_id: plan.command_id(),
                expected_revision: plan.expected_revision(),
                changes: plan.changes().to_vec(),
                affected_assets: plan.affected_assets().to_vec(),
                imported_assets: plan.imported_assets(),
                semantic_mapping: plan.change.semantic_mapping().to_vec(),
            },
            body: PreparedCommandBody::Local(Box::new(plan)),
        }
    }
    pub(crate) fn into_local(
        self,
    ) -> Result<PreparedProjectCommand, crate::ProjectSessionPortError> {
        match self.body {
            PreparedCommandBody::Local(plan) => Ok(*plan),
            _ => Err(crate::ProjectSessionPortError::new(
                crate::ProjectSessionErrorCode::InvalidRequest,
                "apply prepared command",
                "plan belongs to another provider",
            )),
        }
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
