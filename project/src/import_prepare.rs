//! Candidate graph preparation; all writes are deferred to existing ChangeSet publication.
use super::*;
use crate::{
    CandidateAssetKey, IMPORT_DESCRIPTOR_BYTES, IMPORT_GRAPH_ASSETS, IMPORT_GRAPH_DESCRIPTOR_BYTES,
    IMPORT_GRAPH_REFERENCES, ImportAssetIdentity, ImportAssetTarget, ImportCandidateGraph,
    ImportDocumentContext, ProjectWorkingCopy,
};
use cell_id::NamespacedIdGenerator;
use cell_storage::{OperationContext, StorageError};
use db::{AssetId, AssetPath, AssetRevisionId, BlobId, BlobReference};
use std::collections::{BTreeMap, BTreeSet};
#[path = "import_graph_plan.rs"]
pub(super) mod import_graph_plan;
#[path = "import_package_sources.rs"]
mod import_package_sources;

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn budget(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, message)
}
pub(super) fn import_error(error: ProjectResourceSessionError) -> ProjectCommandError {
    match error {
        ProjectResourceSessionError::Command(error) => error,
        ProjectResourceSessionError::Storage(error)
        | ProjectResourceSessionError::Commit(crate::ProjectCommitError::Storage(error)) => {
            storage_error(error)
        }
        error => persistence_error(error),
    }
}
fn storage_error(error: StorageError) -> ProjectCommandError {
    let code = match error {
        StorageError::Cancelled => ProjectErrorCode::Cancelled,
        StorageError::BudgetExceeded { .. } | StorageError::SizeLimitExceeded { .. } => {
            ProjectErrorCode::BudgetExceeded
        }
        _ => ProjectErrorCode::OperationFailed,
    };
    ProjectCommandError::new(code, error.to_string())
}
fn limited_text(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Allocate identities once, validate a complete sealed graph and return an opaque plan.
    /// Reads only: no manifest, CAS, Content, Catalog, Head or history writes occur here.
    pub async fn prepare_import_graph(
        &self,
        request: &ProjectCommandRequest,
        seal: SealedImport,
        graph: ImportCandidateGraph,
        context: &OperationContext,
    ) -> Result<crate::PreparedProjectCommand<G>, ProjectCommandError> {
        self.validate_request(request)?;
        let ProjectCommand::ImportResourceGraph { .. } = &request.command else {
            return Err(invalid(
                "candidate graph requires ImportResourceGraph command",
            ));
        };
        if !limited_text(&request.label, 1024) {
            return Err(budget(
                "import label must contain at most 1024 bytes without control characters",
            ));
        }
        if request.dry_run || request.merge_key.is_some() {
            return Err(invalid(
                "graph preparation requires dry_run=false and no merge key",
            ));
        }
        if graph.assets.is_empty() || graph.assets.len() > IMPORT_GRAPH_ASSETS {
            return Err(budget("candidate graph requires 1..2048 assets"));
        }
        context.check(0).map_err(storage_error)?;
        let (head, staged) = self
            .validate_import_seal(&seal, &request.principal, context)
            .await
            .map_err(import_error)?;
        let planned = import_graph_plan::plan_import_graph(
            &self.storage,
            &self.state,
            &self.domain_adapters,
            request,
            &seal,
            &graph,
            &staged,
            chrono::Utc::now(),
            None,
            context,
            None,
        )
        .await?;
        let identities = planned.assets;
        let change = planned.change;
        let change = self.complete_domain_dependencies(&request.principal, change)?;
        let change = self
            .complete_domain_relations(&request.principal, change, context)
            .await?;
        self.authorize_change_set(&request.principal, &change, false)?;
        if db::ReversibleOperation::<ProjectResourceState>::estimated_bytes(&change)
            > self.history.limits().max_bytes()
        {
            return Err(budget("prepared graph exceeds project history budget"));
        }
        self.validate_change_documents(&change).await?;
        self.validate_import_seal(&seal, &request.principal, context)
            .await
            .map_err(import_error)?;
        Ok(crate::PreparedProjectCommand {
            outcome_ticket: self
                .prepared_outcomes
                .ticket(self.state.catalog.project_id, request),
            request: request.clone(),
            change,
            next_ids: self.ids.clone(),
            head,
            state_epoch: self.state_epoch,
            adapter_count: self.domain_adapters.len(),
            import: Some(crate::import_graph::PreparedImport {
                seal,
                assets: identities,
                context: context.clone(),
            }),
        })
    }
}

fn validate_candidate_dag(
    state: &ProjectResourceState,
    identities: &BTreeMap<CandidateAssetKey, ImportAssetIdentity>,
) -> Result<(), ProjectCommandError> {
    let mut remaining: BTreeMap<AssetId, BTreeSet<AssetId>> = identities
        .values()
        .map(|i| (i.asset, BTreeSet::new()))
        .collect();
    for edge in &state.catalog.dependencies {
        if remaining.contains_key(&edge.target)
            && let Some(targets) = remaining.get_mut(&edge.source)
        {
            targets.insert(edge.target);
        }
    }
    while !remaining.is_empty() {
        let ready: BTreeSet<_> = remaining
            .iter()
            .filter(|(_, targets)| targets.is_empty())
            .map(|(asset, _)| *asset)
            .collect();
        if ready.is_empty() {
            return Err(invalid("candidate dependency graph contains a cycle"));
        }
        for asset in &ready {
            remaining.remove(asset);
        }
        for targets in remaining.values_mut() {
            targets.retain(|asset| !ready.contains(asset));
        }
    }
    Ok(())
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "session_import_accept_tests.rs"]
mod session_import_accept_tests;
