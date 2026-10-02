//! Current entrypoint authority and immutable composition policies.
use super::*;
use db::{AssetId, AssetKind, ProjectId, ReversibleOperation};
use std::collections::BTreeSet;

const MAX_POLICIES: usize = 128;
const MAX_KINDS: usize = 64;
const MAX_POLICY_BYTES: usize = 64 * 1024;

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

fn error(code: ProjectErrorCode, message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(code, message)
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Trusted composition only. No persistent state, author revision, or history changes.
    /// Equal declarations are idempotent even if their kind ordering differs.
    pub fn register_entrypoint_policy(
        &mut self,
        mut policy: ProjectEntrypointPolicy,
    ) -> Result<(), ProjectCommandError> {
        crate::transaction::validate_entrypoint_role(&policy.role)?;
        if policy.allowed_kinds.len() > MAX_KINDS
            || policy.allowed_kinds.iter().any(|kind| {
                matches!(kind,
                AssetKind::Custom(value) if value.is_empty() || value.len() > 128)
            })
        {
            return Err(error(
                ProjectErrorCode::InvalidRequest,
                "invalid entrypoint kind declaration",
            ));
        }
        policy
            .allowed_kinds
            .sort_by_cached_key(|kind| serde_json::to_string(kind).expect("AssetKind serializes"));
        policy.allowed_kinds.dedup();
        if self.entrypoint_policies.get(&policy.role) == Some(&policy) {
            return Ok(());
        }
        let mut policies = self.entrypoint_policies.clone();
        policies.insert(policy.role.clone(), policy);
        if policies.len() > MAX_POLICIES {
            return Err(error(
                ProjectErrorCode::BudgetExceeded,
                "too many entrypoint policies",
            ));
        }
        asset_query::bounded_json(&policies, MAX_POLICY_BYTES)?;
        let state_epoch = self
            .state_epoch
            .checked_add(1)
            .ok_or_else(|| error(ProjectErrorCode::RevisionOverflow, "state epoch exhausted"))?;
        let generation = self
            .entrypoint_policy_generation
            .checked_add(1)
            .ok_or_else(|| {
                error(
                    ProjectErrorCode::RevisionOverflow,
                    "entrypoint policy generation exhausted",
                )
            })?;
        self.entrypoint_policies = policies;
        self.state_epoch = state_epoch;
        self.entrypoint_policy_generation = generation;
        Ok(())
    }

    pub async fn query_entrypoint(
        &self,
        principal: &PrincipalContext,
        query: &ProjectEntrypointQuery,
    ) -> Result<ProjectEntrypointView, ProjectCommandError> {
        crate::transaction::validate_entrypoint_role(&query.role)?;
        if query.project != self.state.catalog.project_id {
            return Err(error(
                ProjectErrorCode::InvalidTarget,
                "entrypoint project mismatch",
            ));
        }
        crate::external_plan::authorize(&self.state, principal, "project.view", None)?;
        if query.expected_revision != self.revision {
            return Err(error(
                ProjectErrorCode::RevisionConflict,
                "entrypoint project revision changed",
            ));
        }
        if self.recovery_required {
            return Err(error(
                ProjectErrorCode::RecoveryRequired,
                "recover before entrypoint query",
            ));
        }
        // This includes the empty-role case: absence is not a fallback to an opening cache.
        self.authoritative_receipt().await.map_err(|_| {
            error(
                ProjectErrorCode::RevisionConflict,
                "entrypoint Head changed",
            )
        })?;
        let entry = match self.state.entrypoints.get(&query.role) {
            Some(asset) => Some(
                self.read_asset_metadata(principal, query.project, *asset, query.expected_revision)
                    .await
                    .map_err(|cause| {
                        error(
                            cause.code,
                            "entrypoint target is unavailable or not authorized",
                        )
                    })?,
            ),
            None => None,
        };
        let view = ProjectEntrypointView {
            project: query.project,
            project_revision: self.revision,
            policy_generation: self.entrypoint_policy_generation,
            role: query.role.clone(),
            entry,
            policy: self.entrypoint_policies.get(&query.role).cloned(),
        };
        asset_query::bounded_json(&view, asset_query::ASSET_QUERY_MAX_BYTES)?;
        self.authoritative_receipt().await.map_err(|_| {
            error(
                ProjectErrorCode::RevisionConflict,
                "entrypoint Head changed",
            )
        })?;
        Ok(view)
    }

    pub(super) fn validate_entrypoint_target(
        &self,
        role: &str,
        asset: AssetId,
        candidate: &ProjectResourceState,
    ) -> Result<(), ProjectCommandError> {
        let kind = &candidate
            .catalog
            .assets
            .get(&asset)
            .ok_or_else(|| {
                error(
                    ProjectErrorCode::InvalidTarget,
                    "entrypoint target is not active",
                )
            })?
            .kind;
        let policy = self.entrypoint_policies.get(role);
        // Main is a declared program entry, never an arbitrary asset reference.
        if role == "main" && policy.is_none() {
            return Err(error(
                ProjectErrorCode::Unsupported,
                "main entrypoint policy is not registered",
            ));
        }
        if policy.is_some_and(|policy| !policy.allowed_kinds.contains(kind)) {
            return Err(error(
                ProjectErrorCode::Unsupported,
                format!("asset kind is unsupported for entrypoint {role}"),
            ));
        }
        Ok(())
    }

    /// Validate only changed roles/target kinds so legacy configuration can be repaired
    /// without blocking unrelated author edits. Clearing an entry is always permitted.
    pub(super) fn validate_entrypoint_transition(
        &self,
        before: &ProjectResourceState,
        candidate: &ProjectResourceState,
    ) -> Result<(), ProjectCommandError> {
        let roles: BTreeSet<_> = before
            .entrypoints
            .keys()
            .chain(candidate.entrypoints.keys())
            .collect();
        for role in roles {
            let old = before.entrypoints.get(role);
            let new = candidate.entrypoints.get(role);
            let kind_changed = old == new
                && new.is_some_and(|id| {
                    before.catalog.assets.get(id).map(|a| &a.kind)
                        != candidate.catalog.assets.get(id).map(|a| &a.kind)
                });
            if old != new || kind_changed {
                if let Some(asset) = new {
                    self.validate_entrypoint_target(role, *asset, candidate)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn validate_entrypoint_change(
        &self,
        principal: &PrincipalContext,
        change: &ProjectChangeSet,
    ) -> Result<(), ProjectCommandError> {
        let relevant = change.operations().iter().any(|op| match op {
            crate::ProjectResourceOperation::SetEntrypoint { .. } => true,
            crate::ProjectResourceOperation::SetAsset { id, before, after } => {
                self.state.entrypoints.values().any(|entry| entry == id)
                    && before.as_ref().map(|a| &a.kind) != after.as_ref().map(|a| &a.kind)
            }
            _ => false,
        });
        if relevant {
            self.authorize_change_set(principal, change, false)?;
            let mut candidate = self.state.clone();
            change
                .clone()
                .apply(&mut candidate)
                .map_err(|e| error(ProjectErrorCode::InvalidRequest, e.to_string()))?;
            self.validate_entrypoint_transition(&self.state, &candidate)?;
        }
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "entrypoint_tests.rs"]
mod tests;
