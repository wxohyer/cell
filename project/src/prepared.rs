use crate::{
    AuthorizationRequirement, ProjectChange, ProjectChangeSet, ProjectCommandRequest,
    ProjectRevision,
};

/// A reviewed command with immutable inputs, allocated identities, and exact candidate operations.
/// This value is consumed on apply; it cannot be deserialized or edited by a caller.
pub struct PreparedProjectCommand<G = cell_id::SystemIdGenerator> {
    pub(crate) request: ProjectCommandRequest,
    pub(crate) change: ProjectChangeSet,
    pub(crate) next_ids: G,
    pub(crate) head: crate::publication::ProjectHead,
    pub(crate) state_hash: db::BlobId,
    pub(crate) adapter_count: usize,
}
impl<G> PreparedProjectCommand<G> {
    pub fn command_id(&self) -> crate::ProjectCommandId {
        self.request.command_id
    }
    pub fn expected_revision(&self) -> ProjectRevision {
        self.request.expected_revision
    }
    pub fn changes(&self) -> &[ProjectChange] {
        self.change.forward_changes()
    }
    pub fn authorization_requirements(&self) -> &[AuthorizationRequirement] {
        self.change.authorization_requirements(false)
    }
    pub fn affected_assets(&self) -> &[db::AssetId] {
        &self.change.affected_assets
    }
    pub fn estimated_size_bytes(&self) -> usize {
        db::ReversibleOperation::<crate::ProjectResourceState>::estimated_bytes(&self.change)
    }
}
