//! Current entrypoint authority and immutable composition policies.
use super::*;
use db::{AssetKind, ProjectId};


#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectEntrypointPolicy {
    pub role: String,
    pub allowed_kinds: Vec<AssetKind>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectEntrypointQuery {
    pub project: ProjectId,
    pub expected_revision: ProjectRevision,
    pub role: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectEntrypointView {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    /// Session-local policy version; replacing policy does not alter author revisions.
    pub policy_generation: u64,
    pub role: String,
    pub entry: Option<AuthorizedAssetEntry>,
    pub policy: Option<ProjectEntrypointPolicy>,
}

