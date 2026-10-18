//! Transparent Native SessionPort observation for the Scene scalar regression.
//! Register this module from the owning test module; no production entry point is changed.
#![cfg(all(test, not(target_arch = "wasm32")))]

use crate::project_controller::ProjectController;
use cell_project::*;
use cell_storage::OperationContext;
use scene_editor::SceneResourceSnapshot;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

type PayloadIdentity = (db::AssetId, db::AssetRevisionId, String);

/// Monotonic observations. Request counts include unsuccessful and unpolled reads;
/// successful byte counts advance only when the delegated future returns Ok.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SceneReadCheckpoint {
    pub blob_requests: usize,
    pub payload_requests: usize,
    pub successful_blob_bytes: u64,
    pub successful_payload_bytes: u64,
}

#[derive(Default)]
struct Observations {
    requests: Vec<ProjectResourceBlobRequest>,
    payload_requests: usize,
    successful_blob_bytes: u64,
    successful_payload_bytes: u64,
}

pub(super) struct SceneScalarReadProbeState {
    project: db::ProjectId,
    payloads: BTreeSet<PayloadIdentity>,
    observations: Mutex<Observations>,
}

impl SceneScalarReadProbeState {
    /// Take operation checkpoints only after earlier reads have settled, so their
    /// delayed completions cannot contribute successful bytes to the next window.
    pub(super) fn checkpoint(&self) -> SceneReadCheckpoint {
        let observed = self.observations.lock().expect("Scene read probe poisoned");
        SceneReadCheckpoint {
            blob_requests: observed.requests.len(),
            payload_requests: observed.payload_requests,
            successful_blob_bytes: observed.successful_blob_bytes,
            successful_payload_bytes: observed.successful_payload_bytes,
        }
    }

    /// Exact requests for diagnostics; the checkpoint must come from this probe.
    pub(super) fn requests_since(
        &self,
        checkpoint: SceneReadCheckpoint,
    ) -> Vec<ProjectResourceBlobRequest> {
        let observed = self.observations.lock().expect("Scene read probe poisoned");
        assert!(
            checkpoint.blob_requests <= observed.requests.len(),
            "Scene read checkpoint is outside this probe's request history"
        );
        observed.requests[checkpoint.blob_requests..].to_vec()
    }

    fn record_request(&self, request: &ProjectResourceBlobRequest) -> bool {
        let payload = request.project == self.project
            && self
                .payloads
                .contains(&(request.asset, request.revision, request.role.clone()));
        let mut observed = self.observations.lock().expect("Scene read probe poisoned");
        observed.requests.push(request.clone());
        if payload {
            observed.payload_requests = observed
                .payload_requests
                .checked_add(1)
                .expect("Scene payload request counter overflow");
        }
        payload
    }

    fn record_success(&self, payload: bool, bytes: u64) {
        let mut observed = self.observations.lock().expect("Scene read probe poisoned");
        observed.successful_blob_bytes = observed
            .successful_blob_bytes
            .checked_add(bytes)
            .expect("Scene successful blob byte counter overflow");
        if payload {
            observed.successful_payload_bytes = observed
                .successful_payload_bytes
                .checked_add(bytes)
                .expect("Scene successful payload byte counter overflow");
        }
    }
}

/// Install after the real project's import, placement and residency have settled.
/// The original Session remains the authority behind the wrapper. Production's
/// normal binding check observes the wrapper; the fixture does not rewrite leases.
pub(super) fn install_scene_scalar_read_probe(
    controller: &mut ProjectController,
    baseline: &SceneResourceSnapshot,
) -> Arc<SceneScalarReadProbeState> {
    let inner = controller
        .session
        .as_ref()
        .expect("Scene scalar probe requires an open Session")
        .clone();
    assert_eq!(inner.manifest().project_id, baseline.project);
    let mut payloads = BTreeSet::new();
    for (asset, model) in &baseline.resources.models {
        assert_eq!(*asset, model.version.asset);
        for block in &model.document.blocks {
            payloads.insert((
                model.version.asset,
                model.version.revision,
                block.role.clone(),
            ));
        }
    }
    for (version, model) in &baseline.effect_models {
        for block in &model.blocks {
            payloads.insert((version.asset, version.revision, block.role.clone()));
        }
    }
    let state = Arc::new(SceneScalarReadProbeState {
        project: baseline.project,
        payloads,
        observations: Mutex::new(Observations::default()),
    });
    controller.session = Some(Arc::new(SceneScalarReadProbe {
        inner,
        state: state.clone(),
    }));
    state
}

struct SceneScalarReadProbe {
    inner: ProjectSessionHandle,
    state: Arc<SceneScalarReadProbeState>,
}

// Keep every non-observed method as a direct delegate, including optional
// capabilities, so wrapping never selects a default Unsupported or read-only lane.
macro_rules! forward_methods {
    ($(
        $(#[$attribute:meta])*
        fn $name:ident $(<$generic:lifetime>)? (
            &$($borrow:lifetime)? self $(, $argument:ident: $type:ty)* $(,)?
        ) -> $result:ty;
    )*) => {
        $(
            $(#[$attribute])*
            fn $name $(<$generic>)? (
                &$($borrow)? self $(, $argument: $type)*
            ) -> $result {
                self.inner.$name($($argument),*)
            }
        )*
    };
}

impl ProjectSessionQueryPort for SceneScalarReadProbe {
    forward_methods! {
        fn authorize_asset_views(&self, project: db::ProjectId, assets: &[db::AssetId], revision: ProjectRevision) -> Result<(), ProjectSessionPortError>;
        fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError>;
        #[cfg(feature = "memory-authoring-test")]
        fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError>;
        #[cfg(feature = "memory-authoring-test")]
        fn session_is_fully_published(&self, project: db::ProjectId, cursor: ProjectEditCursor) -> Result<bool, ProjectSessionPortError>;
        #[cfg(feature = "memory-authoring-test")]
        fn session_author_image(&self, project: db::ProjectId, asset: db::AssetId, revision: ProjectRevision, cursor: ProjectEditCursor, max_bytes: u64) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError>;
        #[cfg(feature = "memory-authoring-test")]
        fn recovery_candidates(&self) -> ProjectSessionFuture<'_, Vec<cell_project::session_recovery::RecoveryCandidate>>;
        #[cfg(feature = "memory-authoring-test")]
        fn reconcile_session_recovery(&self, request: cell_project::session_recovery::RecoveryReconciliationRequest) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport>;
        fn resource_package_companions(&self, assets: &[db::AssetId], revision: ProjectRevision) -> Result<Vec<db::AssetId>, ProjectSessionPortError>;
        fn read_author_document(&self, request: ProjectAuthorDocumentRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectAuthorDocument>;
        fn read_saved_author_document(&self, request: ProjectSavedAuthorDocumentRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument>;
        fn saved_publication_snapshot(&self, project: db::ProjectId, expected: ProjectRevision) -> ProjectSessionFuture<'_, cell_project::ProjectSavedPublicationSnapshot>;
        fn read_asset_metadata(&self, project: db::ProjectId, asset: db::AssetId, revision: ProjectRevision) -> ProjectSessionFuture<'_, AuthorizedAssetEntry>;
        fn query_assets(&self, request: ProjectAssetQuery) -> ProjectSessionFuture<'_, ProjectAssetPage>;
        fn query_domain(&self, request: ProjectDomainQuery) -> ProjectSessionFuture<'_, ProjectDomainView>;
        fn query_entrypoint(&self, query: ProjectEntrypointQuery) -> ProjectSessionFuture<'_, ProjectEntrypointView>;
        fn manifest(&self) -> &db::ProjectManifest;
        fn query_project_settings(&self, query: ProjectSettingsQuery) -> ProjectSessionFuture<'_, ProjectSettingsView>;
        fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError>;
        fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;
        fn current_browser_snapshot(&self, location: Option<&ProjectEntryRef>) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError>;
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError>;
    }

    fn read_saved_publication_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        // Preserve the same attempt/success accounting as ordinary exact reads.
        let payload = self.state.record_request(&request);
        let read = self.inner.read_saved_publication_blob(request, context);
        Box::pin(async move {
            let result = read.await;
            if let Ok(blob) = &result {
                self.state.record_success(payload, blob.bytes.len() as u64);
            }
            result
        })
    }

    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        // Observe the attempt before delegation, even if the resulting future is
        // never polled or the provider rejects it. Do not hold the probe lock over IO.
        let payload = self.state.record_request(&request);
        let read = self.inner.read_resource_blob(request, context);
        Box::pin(async move {
            let result = read.await;
            if let Ok(blob) = &result {
                self.state.record_success(payload, blob.bytes.len() as u64);
            }
            result
        })
    }
}

impl ProjectSessionAdapterPort for SceneScalarReadProbe {
    forward_methods! {
        fn configure_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), ProjectSessionPortError>;
        fn register_entrypoint_policy(&self, policy: ProjectEntrypointPolicy) -> Result<(), ProjectSessionPortError>;
        fn register_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), ProjectSessionPortError>;
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError>;
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError>;
    }
}

impl ProjectSessionCommandPort for SceneScalarReadProbe {
    forward_methods! {
        fn execute_command_at_revision(&self, command: ProjectCommand, label: String, revision: ProjectRevision) -> ProjectSessionFuture<'_, ProjectCommandResult>;
        #[cfg(feature = "memory-authoring-test")]
        fn accept_session_edit(&self, id: ProjectCommandId, command: ProjectCommand, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
        #[cfg(feature = "memory-authoring-test")]
        fn accept_prepared_session_edit(&self, plan: ProjectPreparedCommand, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
        #[cfg(feature = "memory-authoring-test")]
        fn save_all_session_edits(&self, id: ProjectCommandId, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionSaveResult>;
        #[cfg(feature = "memory-authoring-test")]
        fn save_document_session_edits(&self, id: ProjectCommandId, asset: db::AssetId, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionSaveResult>;
        #[cfg(feature = "memory-authoring-test")]
        fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64>;
        #[cfg(feature = "memory-authoring-test")]
        fn restore_session_recovery(&self, paths: Vec<cell_storage::VirtualPath>) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport>;
        fn begin_import(&self, budget: ImportBudget, revision: ProjectRevision, context: OperationContext) -> ProjectSessionFuture<'_, ImportRun>;
        fn stage_import_blob<'a>(&'a self, run: &'a ImportRun, bytes: &'a [u8], context: OperationContext) -> ProjectSessionFuture<'a, StagedBlob>;
        fn seal_import<'a>(&'a self, run: &'a ImportRun, context: OperationContext) -> ProjectSessionFuture<'a, SealedImport>;
        fn cancel_import<'a>(&'a self, run: &'a ImportRun, context: OperationContext) -> ProjectSessionFuture<'a, ()>;
        fn prepare_import_graph(&self, seal: SealedImport, graph: ImportCandidateGraph, destination: ProjectEntryRef, label: String, revision: ProjectRevision, context: OperationContext) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
        fn prepare_command(&self, command: ProjectCommand, label: String, revision: ProjectRevision) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
        fn apply_prepared(&self, plan: ProjectPreparedCommand) -> ProjectSessionFuture<'_, ProjectCommandResult>;
        fn execute_command<'a>(&'a self, command: ProjectCommand, label: String) -> ProjectSessionFuture<'a, ProjectCommandResult>;
    }
}

impl ProjectSessionExternalPort for SceneScalarReadProbe {
    forward_methods! {
        fn poll_external_changes(&self) -> Result<ProjectSessionExternalState, ProjectSessionPortError>;
        fn prepare_external_changes(&self) -> ProjectSessionFuture<'_, ExternalChangePlan>;
        fn apply_external_changes(&self, plan: ExternalChangePlan, resolutions: BTreeMap<String, ExternalChangeResolution>) -> ProjectSessionFuture<'_, ProjectCommandResult>;
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()>;
    }
}
