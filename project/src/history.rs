use cell_id::{IdGenerator, SystemIdGenerator};
use cell_permission::{AuthorizationRequest, CapabilityId, PrincipalContext, ScopePath};
use cell_storage::{AsyncStorage, StorageCapabilities, StorageScheme};
use db::{HistoryLimits, OperationHistory, OperationHistoryError};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::{
    ProjectAccessMode, ProjectChange, ProjectChangeSet, ProjectCommand, ProjectCommandError,
    ProjectCommandRequest, ProjectCommandResult, ProjectCommandStatus, ProjectDiagnostic,
    ProjectDomainAdapter, ProjectErrorCode, ProjectHistoryState, ProjectResourceState,
    ProjectRevision, commit_resource_state, initialize_resource_state, prepare_commit_working_copy,
    prepare_domain_change_set, prepare_resource_change_set, recover_resource_state,
};

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "domain_epoch_tests.rs"]
mod domain_epoch_tests;
#[cfg(test)]
#[path = "import_publication_session_tests.rs"]
mod import_publication_session_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "relation_publication_tests.rs"]
mod relation_publication_tests;

#[path = "author_read.rs"]
mod author_read;
#[path = "import_prepare.rs"]
mod import_prepare;
#[path = "import_staging.rs"]
mod import_staging;
#[path = "relation_validation.rs"]
mod relation_validation;
pub use author_read::{ProjectAuthorDocument, ProjectAuthorDocumentRequest};
pub use import_staging::{
    ImportBudget, ImportRun, ImportRunId, ImportStats, SealedImport, StagedBlob,
};

pub(crate) const RESOURCE_STATE_PATH: &str = ".cell/session/resource-state.json";
pub(crate) const RESOURCE_STATE_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct StoredProjectResourceState {
    pub(crate) schema_version: u32,
    pub(crate) revision: ProjectRevision,
    pub(crate) state: ProjectResourceState,
}

pub struct ProjectResourceSession<S, G = SystemIdGenerator> {
    storage: S,
    ids: G,
    state: ProjectResourceState,
    revision: ProjectRevision,
    history: OperationHistory<ProjectChangeSet>,
    access_mode: ProjectAccessMode,
    recovery_required: bool,
    domain_adapters: Vec<Arc<dyn ProjectDomainAdapter>>,
    relation_certificate: Option<relation_validation::RelationCertificate>,
    delta_journal: Option<crate::delta_journal::DeltaJournal>,
    last_publication: Option<crate::ProjectPublicationReceipt>,
    imports: import_staging::ImportRegistry,
}

impl<S> ProjectResourceSession<S, SystemIdGenerator>
where
    S: AsyncStorage,
{
    pub async fn create_with_system_ids(
        storage: S,
        state: ProjectResourceState,
        access_mode: ProjectAccessMode,
    ) -> Result<Self, ProjectResourceSessionError> {
        Self::create(
            storage,
            state,
            access_mode,
            SystemIdGenerator,
            HistoryLimits::default(),
        )
        .await
    }

    pub async fn open_with_system_ids(
        storage: S,
        access_mode: ProjectAccessMode,
    ) -> Result<Self, ProjectResourceSessionError> {
        Self::open(
            storage,
            access_mode,
            SystemIdGenerator,
            HistoryLimits::default(),
        )
        .await
    }
}

impl<S, G> ProjectResourceSession<S, G>
where
    S: AsyncStorage,
    G: IdGenerator + Clone,
{
    pub async fn create(
        storage: S,
        state: ProjectResourceState,
        access_mode: ProjectAccessMode,
        ids: G,
        limits: HistoryLimits,
    ) -> Result<Self, ProjectResourceSessionError> {
        if access_mode != ProjectAccessMode::Writable {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    ProjectErrorCode::PermissionDenied,
                    "creating persistent state requires writable access",
                ),
            ));
        }
        state.validate()?;
        require_atomic_replace(storage.capabilities_async(StorageScheme::Project).await?)?;
        let mut session = Self {
            storage,
            ids,
            state,
            revision: ProjectRevision::INITIAL,
            history: OperationHistory::new(limits),
            access_mode,
            recovery_required: false,
            domain_adapters: Vec::new(),
            relation_certificate: None,
            delta_journal: None,
            last_publication: None,
            imports: import_staging::ImportRegistry::default(),
        };
        initialize_resource_state(&session.storage, session.revision, &session.state).await?;
        session.last_publication = Some(session.authoritative_receipt().await?);
        Ok(session)
    }

    pub async fn open(
        storage: S,
        access_mode: ProjectAccessMode,
        ids: G,
        limits: HistoryLimits,
    ) -> Result<Self, ProjectResourceSessionError> {
        if access_mode == ProjectAccessMode::Writable {
            require_atomic_replace(storage.capabilities_async(StorageScheme::Project).await?)?;
        }
        if access_mode == ProjectAccessMode::Writable {
            recover_resource_state(&storage).await?;
        }
        let stored = crate::managed::load(&storage).await?;
        stored.state.validate()?;
        let mut session = Self {
            storage,
            ids,
            state: stored.state,
            revision: stored.revision,
            history: OperationHistory::new(limits),
            access_mode,
            recovery_required: false,
            domain_adapters: Vec::new(),
            relation_certificate: None,
            delta_journal: None,
            last_publication: None,
            imports: import_staging::ImportRegistry::default(),
        };
        session.last_publication = Some(session.authoritative_receipt().await?);
        Ok(session)
    }

    async fn authoritative_receipt(
        &self,
    ) -> Result<crate::ProjectPublicationReceipt, ProjectResourceSessionError> {
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let (head, catalog, session) = publisher
            .load_state()
            .await?
            .ok_or_else(|| crate::ProjectCommitError::InvalidPlan("managed Head missing".into()))?;
        if head.generation != self.revision.value()
            || serde_json::from_slice::<db::ResourceCatalog>(&catalog)? != self.state.catalog
            || !crate::managed::session_matches(&session, &self.state, self.revision)?
        {
            return Err(crate::ProjectCommitError::RecoveryRequired {
                path: crate::publication::PROJECT_HEAD_PATH.into(),
                message: "Head changed while loading session".into(),
            }
            .into());
        }
        let mut receipt = crate::ProjectPublicationReceipt::default();
        receipt.paths.insert(
            crate::publication::PROJECT_HEAD_PATH.into(),
            Some(db::BlobId::for_bytes(
                &serde_json::to_vec(&head).map_err(crate::ProjectCommitError::from)?,
            )),
        );
        for asset in self.state.catalog.assets.values() {
            let hash = asset
                .current_revision
                .and_then(|revision| self.state.catalog.revisions.get(&revision))
                .and_then(|revision| revision.blobs.iter().find(|blob| blob.role == "content"))
                .map(|blob| blob.blob)
                .or_else(|| {
                    self.state
                        .working_copies
                        .get(&asset.id)
                        .filter(|copy| !copy.dirty)
                        .map(|copy| db::BlobId::for_bytes(&copy.bytes))
                });
            receipt
                .paths
                .insert(format!("Content/{}", asset.path.as_str()), hash);
        }
        Ok(receipt)
    }

    pub fn last_publication(&self) -> Option<&crate::ProjectPublicationReceipt> {
        self.last_publication.as_ref()
    }

    pub fn state(&self) -> &ProjectResourceState {
        &self.state
    }

    pub fn storage(&self) -> &S {
        &self.storage
    }

    pub const fn revision(&self) -> ProjectRevision {
        self.revision
    }

    pub const fn access_mode(&self) -> ProjectAccessMode {
        self.access_mode
    }

    /// Read-only retention inventory including this session's current Undo and Redo roots.
    pub async fn retention_report(
        &self,
    ) -> Result<crate::retention::ProjectRetentionReport, crate::ProjectCommitError> {
        let (undo, redo) = self.history.entries_for_backup();
        let mut roots = vec![serde_json::to_value(&self.state)?];
        roots.extend(undo.iter().chain(redo).map(ProjectChangeSet::backup_record));
        crate::retention::project_retention_report(&self.storage, &roots).await
    }

    pub fn history_state(&self) -> ProjectHistoryState {
        history_state(&self.history)
    }

    pub fn has_uncommitted_changes(&self) -> bool {
        self.history.can_undo() || self.state.working_copies.values().any(|copy| copy.dirty)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn mark_interrupted_publication(&mut self) {
        self.recovery_required = true;
    }

    pub const fn recovery_required(&self) -> bool {
        self.recovery_required
    }

    pub fn into_storage(self) -> S {
        self.storage
    }

    pub fn register_domain_adapter(
        &mut self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectCommandError> {
        if self
            .domain_adapters
            .iter()
            .any(|existing| existing.domain() == adapter.domain())
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                format!("domain adapter {} is already registered", adapter.domain()),
            ));
        }
        self.domain_adapters.push(adapter);
        self.relation_certificate = None;
        Ok(())
    }

    pub fn domain_adapter_names(&self) -> Vec<String> {
        let mut names = self
            .domain_adapters
            .iter()
            .map(|adapter| adapter.domain().as_str().to_owned())
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    pub fn domain_adapter_count(&self) -> usize {
        self.domain_adapters.len()
    }

    /// Opts this session into the standalone Delta Journal recovery gate. The journal is
    /// intentionally not used as a second write authority yet; enabling it only proves that
    /// the backend can persist, reload, verify, and truncate an unfinished journal tail.
    pub async fn enable_delta_journal(&mut self) -> Result<Vec<u64>, ProjectResourceSessionError> {
        if self.access_mode != ProjectAccessMode::Writable {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    ProjectErrorCode::PermissionDenied,
                    "Delta Journal requires writable access",
                ),
            ));
        }
        let capabilities = self
            .storage
            .capabilities_async(StorageScheme::Project)
            .await?;
        if !capabilities.atomic_replace || !capabilities.durable_flush {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "backend cannot provide the Delta Journal replacement and durable flush barrier",
                ),
            ));
        }
        let mut journal = crate::delta_journal::load_delta_journal(
            &self.storage,
            &cell_storage::OperationContext::default(),
        )
        .await?;
        let discarded = journal.discard_prepared_tail()?;
        if !discarded.is_empty() {
            crate::delta_journal::persist_delta_journal(
                &self.storage,
                &journal,
                &cell_storage::OperationContext::default(),
            )
            .await?;
        }
        self.delta_journal = Some(journal);
        Ok(discarded)
    }

    pub fn delta_journal_enabled(&self) -> bool {
        self.delta_journal.is_some()
    }

    /// Replays committed Journal Deltas only when the in-memory author root is exactly the
    /// record's precondition. A gap, mismatch, unsupported payload, or relation failure is
    /// surfaced as RecoveryRequired; recovery never guesses a newer base or silently rebases.
    pub async fn recover_delta_journal(
        &mut self,
        principal: &PrincipalContext,
    ) -> Result<usize, ProjectResourceSessionError> {
        let Some(journal) = self.delta_journal.as_ref() else {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "Delta Journal is not enabled for this session",
                ),
            ));
        };
        let records = journal.records().to_vec();
        let mut recovered = 0usize;
        for record in records {
            if record.state != crate::delta_journal::DeltaJournalState::Committed
                || record.after_revision <= self.revision.value()
            {
                continue;
            }
            if record.before_revision != self.revision.value() {
                self.recovery_required = true;
                return Err(ProjectResourceSessionError::Command(
                    ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        "Delta Journal revision gap requires explicit recovery",
                    ),
                ));
            }
            let current_hash = db::BlobId::for_bytes(&serde_json::to_vec(&self.state)?);
            if current_hash != record.precondition {
                self.recovery_required = true;
                return Err(ProjectResourceSessionError::Command(
                    ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        "Delta Journal precondition does not match the current author root",
                    ),
                ));
            }
            let payload = record.replay_payload().map_err(|error| {
                self.recovery_required = true;
                ProjectResourceSessionError::DeltaJournalProtocol(error)
            })?;
            let mut candidate = self.state.clone();
            payload.apply_to(&mut candidate).map_err(|message| {
                self.recovery_required = true;
                ProjectResourceSessionError::Command(ProjectCommandError::new(
                    ProjectErrorCode::RecoveryRequired,
                    format!("Delta Journal replay failed: {message}"),
                ))
            })?;
            let evidence = self
                .validate_candidate_relations(
                    principal,
                    &candidate,
                    &Default::default(),
                    &cell_storage::OperationContext::default(),
                    None,
                )
                .await
                .map_err(|error| {
                    self.recovery_required = true;
                    ProjectResourceSessionError::Command(error)
                })?;
            self.persist_candidate_objects(
                ProjectRevision::new(record.after_revision),
                &candidate,
                &Default::default(),
                &Default::default(),
                None,
                &evidence.objects,
            )
            .await?;
            self.state = candidate;
            self.revision = ProjectRevision::new(record.after_revision);
            self.history.clear();
            self.refresh_relation_certificate(principal, &evidence);
            recovered += 1;
        }
        Ok(recovered)
    }

    pub async fn replace_policies_from_trusted_host(
        &mut self,
        policies: cell_permission::PolicySet,
    ) -> Result<(), ProjectResourceSessionError> {
        if self.recovery_required || self.access_mode != ProjectAccessMode::Writable {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    if self.recovery_required {
                        ProjectErrorCode::RecoveryRequired
                    } else {
                        ProjectErrorCode::PermissionDenied
                    },
                    "policy update requires a healthy writable session",
                ),
            ));
        }
        if self.state.catalog.policies == policies {
            return Ok(());
        }
        let mut candidate = self.state.clone();
        candidate.catalog.policies = policies;
        let next_revision = self.next_revision()?;
        self.persist_candidate(next_revision, &candidate).await?;
        self.state = candidate;
        self.revision = next_revision;
        self.relation_certificate = None;
        Ok(())
    }

    pub async fn reload_from_storage(&mut self) -> Result<(), ProjectResourceSessionError> {
        if self.has_uncommitted_changes() {
            return Err(ProjectResourceSessionError::DirtyExternalReload);
        }
        if self.access_mode == ProjectAccessMode::Writable {
            recover_resource_state(&self.storage).await?;
        }
        let stored = crate::managed::load(&self.storage).await?;
        stored.state.validate()?;
        let before_state = self.state.clone();
        let before_revision = self.revision;
        self.state = stored.state;
        self.revision = stored.revision;
        let receipt = match self.authoritative_receipt().await {
            Ok(mut receipt) => {
                for asset in before_state.catalog.assets.values() {
                    receipt
                        .paths
                        .entry(format!("Content/{}", asset.path.as_str()))
                        .or_insert(None);
                }
                receipt
            }
            Err(error) => {
                self.state = before_state;
                self.revision = before_revision;
                return Err(error);
            }
        };
        self.last_publication = Some(receipt);
        self.history.clear();
        self.recovery_required = false;
        self.relation_certificate = None;
        Ok(())
    }

    /// Trusted local host document read; does not create a working copy or history entry.
    /// Saved-only and initial documents have revision 0, matching semantic action expectations.
    pub async fn read_domain_document(
        &self,
        principal: &PrincipalContext,
        asset: db::AssetId,
    ) -> Result<crate::ProjectWorkingCopy, ProjectCommandError> {
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "recover before domain document read",
            ));
        }
        self.authoritative_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        let document = crate::domain_query::read_document(
            &self.storage,
            &self.state,
            principal,
            &self.domain_adapters,
            asset,
        )
        .await?;
        self.authoritative_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(document)
    }

    pub async fn query_domain(
        &self,
        principal: &PrincipalContext,
        request: &crate::ProjectDomainQuery,
    ) -> Result<crate::ProjectDomainView, ProjectCommandError> {
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "recover before domain query",
            ));
        }
        self.authoritative_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        let view = crate::domain_query::query(
            &self.storage,
            &self.state,
            self.revision,
            self.access_mode,
            principal,
            &self.domain_adapters,
            request,
        )
        .await?;
        self.authoritative_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(view)
    }

    pub async fn prepare_domain_migration(
        &self,
        principal: PrincipalContext,
        assets: &[db::AssetId],
    ) -> Result<crate::ProjectDomainMigrationPlan, ProjectCommandError> {
        let (undo, redo) = self.history.entries_for_backup();
        let history = serde_json::to_vec(&serde_json::json!({"schema": 1,
            "undo": undo.iter().map(ProjectChangeSet::backup_record).collect::<Vec<_>>(),
            "redo": redo.iter().map(ProjectChangeSet::backup_record).collect::<Vec<_>>()
        }))
        .map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })?;
        crate::domain_migration::prepare(
            &self.storage,
            &self.state,
            self.revision,
            principal,
            assets,
            &self.domain_adapters,
            history,
        )
        .await
    }

    pub async fn apply_domain_migration(
        &mut self,
        plan: crate::ProjectDomainMigrationPlan,
    ) -> ProjectCommandResult {
        let assets = plan
            .entries()
            .iter()
            .map(|entry| entry.asset)
            .collect::<std::collections::BTreeSet<_>>();
        let request = ProjectCommandRequest {
            command_id: plan.id,
            expected_revision: plan.expected_revision(),
            principal: plan.principal.clone(),
            label: "Migrate persistent author identities".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::MigrateDomains {
                assets: assets.iter().copied().collect(),
            },
        };
        if let Err(error) = self.validate_request(&request) {
            return self.failure(&request, error);
        }
        if self.state != plan.before {
            return self.failure(
                &request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "migration state changed",
                ),
            );
        }
        for capability in ["project.migrate", "project.checkpoint"] {
            if let Err(error) = self.authorize(&request.principal, capability) {
                return self.failure(&request, error);
            }
        }
        if let Err(error) = crate::domain_migration::validate_plan_relations(
            &self.storage,
            &plan,
            &self.domain_adapters,
        )
        .await
        {
            return self.failure(&request, error);
        }
        for asset in &assets {
            for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
                if let Err(error) = crate::external_plan::authorize(
                    &self.state,
                    &request.principal,
                    capability,
                    Some(*asset),
                ) {
                    return self.failure(&request, error);
                }
            }
        }
        if !plan.needs_migration() {
            return self.validated(&request);
        }
        let checkpoint = plan.checkpoint();
        let before_head = plan.head.clone();
        if let Err(error) = crate::domain_migration::install(&self.storage, plan).await {
            let publisher = crate::publication::ProjectPublisher::new(
                crate::staging::BorrowedStorage(&self.storage),
            );
            self.recovery_required = crate::domain_migration::pending(&self.storage)
                .await
                .unwrap_or(true)
                || publisher.head().await.ok().flatten() != Some(before_head);
            return self.failure(&request, persistence_error(error.into()));
        }
        let loaded = match crate::managed::load(&self.storage).await {
            Ok(loaded) => loaded,
            Err(error) => {
                self.recovery_required = true;
                return self.failure(&request, persistence_error(error.into()));
            }
        };
        self.state = loaded.state;
        self.revision = loaded.revision;
        self.history.clear();
        self.relation_certificate = None;
        self.last_publication = match self.authoritative_receipt().await {
            Ok(receipt) => Some(receipt),
            Err(error) => {
                self.recovery_required = true;
                return self.failure(&request, persistence_error(error));
            }
        };
        let mut changes = vec![ProjectChange::CheckpointCreated { checkpoint }];
        changes.extend(assets.into_iter().map(|asset| {
            ProjectChange::WorkingCopyChanged {
                asset,
                dirty: self
                    .state
                    .working_copies
                    .get(&asset)
                    .is_some_and(|copy| copy.dirty),
            }
        }));
        self.applied(&request, self.revision, changes, self.history_state())
    }

    pub async fn prepare_external_changes(
        &self,
        principal: PrincipalContext,
        paths: &[String],
    ) -> Result<crate::ExternalChangePlan, ProjectCommandError> {
        crate::external_plan::prepare(
            &self.storage,
            &self.state,
            self.revision,
            principal,
            paths,
            &self.domain_adapters,
        )
        .await
    }

    pub async fn apply_external_changes(
        &mut self,
        plan: crate::ExternalChangePlan,
        resolutions: &std::collections::BTreeMap<String, crate::ExternalChangeResolution>,
    ) -> ProjectCommandResult {
        let request = ProjectCommandRequest {
            command_id: plan.command,
            expected_revision: plan.revision,
            principal: plan.principal.clone(),
            label: "Resolve external author content".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ReloadExternalChanges,
        };
        if let Err(error) = self.validate_request(&request) {
            return self.failure(&request, error);
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        match publisher.head().await {
            Ok(Some(head)) if head == plan.head => {}
            _ => {
                return self.failure(
                    &request,
                    ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        "external plan Head changed",
                    ),
                );
            }
        }
        // Re-read every reviewed source before building the candidate. The publication kernel
        // also compares these hashes when capturing before-images and again before each write.
        for entry in plan.entries() {
            match crate::external_plan::read_optional(&self.storage, &entry.path).await {
                Ok(bytes)
                    if bytes.as_ref().map(|bytes| db::BlobId::for_bytes(bytes)) == entry.hash => {}
                Ok(_) => {
                    return self.failure(
                        &request,
                        ProjectCommandError::new(
                            ProjectErrorCode::RevisionConflict,
                            "external content changed after planning",
                        ),
                    );
                }
                Err(error) => return self.failure(&request, error),
            }
        }
        let mut ids = self.ids.clone();
        let change = match crate::external_plan::build(
            &self.storage,
            &self.state,
            &plan,
            resolutions,
            &self.domain_adapters,
            &mut ids,
        )
        .await
        {
            Ok(change) => change,
            Err(error) => return self.failure(&request, error),
        };
        let change = match self.complete_domain_dependencies(&request.principal, change) {
            Ok(change) => change,
            Err(error) => return self.failure(&request, error),
        };
        let change = match self
            .complete_domain_relations(
                &request.principal,
                change,
                &cell_storage::OperationContext::default(),
            )
            .await
        {
            Ok(change) => change,
            Err(error) => return self.failure(&request, error),
        };
        if let Err(error) = self.authorize_change_set(&request.principal, &change, false) {
            return self.failure(&request, error);
        }
        if let Err(error) = self.check_deleted_domain_references(&change).await {
            return self.failure(&request, error);
        }
        let forward = change.forward_changes().to_vec();
        match self
            .commit_change_set(&request.principal, change, ids, forward)
            .await
        {
            Ok((revision, changes, history)) => self.applied(&request, revision, changes, history),
            Err(error) => self.failure(&request, error),
        }
    }

    /// Prepares a committable review object; it performs no persistent writes.
    pub async fn prepare_command(
        &self,
        request: &ProjectCommandRequest,
    ) -> Result<crate::PreparedProjectCommand<G>, ProjectCommandError> {
        self.validate_request(request)?;
        if request.dry_run
            || matches!(
                request.command,
                ProjectCommand::Undo
                    | ProjectCommand::Redo
                    | ProjectCommand::CreateCheckpoint { .. }
            )
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "prepare_command needs a regular command with dry_run=false; preparing itself never commits",
            ));
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let head = publisher
            .head()
            .await
            .map_err(|error| persistence_error(error.into()))?
            .ok_or_else(|| {
                ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, "managed Head missing")
            })?;
        if head.generation != self.revision.value() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Head changed before preparation",
            ));
        }
        let mut next_ids = self.ids.clone();
        let change = self.prepare_change_set(request, &mut next_ids).await?;
        let change = self.complete_domain_dependencies(&request.principal, change)?;
        let change = self
            .complete_domain_relations(
                &request.principal,
                change,
                &cell_storage::OperationContext::default(),
            )
            .await?;
        self.check_deleted_domain_references(&change).await?;
        self.authorize_change_set(&request.principal, &change, false)?;
        self.ensure_change_epoch(&change).await?;
        if publisher
            .head()
            .await
            .map_err(|error| persistence_error(error.into()))?
            != Some(head.clone())
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Head changed while preparing command",
            ));
        }
        let state_hash =
            db::BlobId::for_bytes(&serde_json::to_vec(&self.state).map_err(|error| {
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
            })?);
        Ok(crate::PreparedProjectCommand {
            request: request.clone(),
            change,
            next_ids,
            head,
            state_hash,
            adapter_count: self.domain_adapters.len(),
            import: None,
        })
    }

    pub async fn apply_prepared(
        &mut self,
        prepared: crate::PreparedProjectCommand<G>,
    ) -> ProjectCommandResult {
        let request = &prepared.request;
        if let Err(error) = self.validate_request(request) {
            return self.failure(request, error);
        }
        let current_hash = match serde_json::to_vec(&self.state) {
            Ok(bytes) => db::BlobId::for_bytes(&bytes),
            Err(error) => {
                return self.failure(
                    request,
                    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string()),
                );
            }
        };
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        if current_hash != prepared.state_hash
            || self.domain_adapters.len() != prepared.adapter_count
            || !matches!(publisher.head().await, Ok(Some(head)) if head == prepared.head)
        {
            return self.failure(request, ProjectCommandError::new(ProjectErrorCode::RevisionConflict,
                "reviewed command no longer matches this project, Head, state, or adapter registry"));
        }
        if let Err(error) = self.authorize_change_set(&request.principal, &prepared.change, false) {
            return self.failure(request, error);
        }
        if matches!(request.command, ProjectCommand::ImportResourceGraph { .. })
            != prepared.import.is_some()
        {
            return self.failure(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "import command requires its bound sealed graph",
                ),
            );
        }
        if let Some(import) = &prepared.import {
            let sealed = match self
                .validate_import_seal(&import.seal, &request.principal, &import.context)
                .await
            {
                Ok((_, blobs)) => blobs,
                Err(error) => return self.failure(request, import_prepare::import_error(error)),
            };
            if sealed != *prepared.change.staged_objects {
                return self.failure(
                    request,
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        "prepared graph no longer matches its seal",
                    ),
                );
            }
            if let Err(error) = self.consume_import_seal(&import.seal, &request.principal) {
                return self.failure(request, import_prepare::import_error(error));
            }
        }
        let changes = prepared.change.forward_changes().to_vec();
        match self
            .commit_change_set(
                &request.principal,
                prepared.change,
                prepared.next_ids,
                changes,
            )
            .await
        {
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    pub async fn prepare(
        &self,
        request: &ProjectCommandRequest,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        self.validate_request(request)?;
        if matches!(request.command, ProjectCommand::Undo | ProjectCommand::Redo) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "Undo and Redo are prepared from project history",
            ));
        }
        let mut ids = self.ids.clone();
        let prepared = self.prepare_change_set(request, &mut ids).await?;
        let prepared = self.complete_domain_dependencies(&request.principal, prepared)?;
        let prepared = self
            .complete_domain_relations(
                &request.principal,
                prepared,
                &cell_storage::OperationContext::default(),
            )
            .await?;
        self.check_deleted_domain_references(&prepared).await?;
        self.authorize_change_set(&request.principal, &prepared, false)?;
        self.ensure_change_epoch(&prepared).await?;
        Ok(prepared)
    }

    pub async fn execute(&mut self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        if let Err(error) = self.validate_request(request) {
            return self.failure(request, error);
        }
        match request.command {
            ProjectCommand::MigrateDomains { ref assets } => {
                match self
                    .prepare_domain_migration(request.principal.clone(), assets)
                    .await
                {
                    Ok(_) if request.dry_run => self.validated(request),
                    Ok(plan) => {
                        let mut result = self.apply_domain_migration(plan).await;
                        result.command_id = request.command_id;
                        result
                    }
                    Err(error) => self.failure(request, error),
                }
            }
            ProjectCommand::Undo => self.undo(request).await,
            ProjectCommand::Redo => self.redo(request).await,
            ProjectCommand::CreateCheckpoint { ref message } => {
                self.create_checkpoint(request, message).await
            }
            _ => {
                if request.dry_run {
                    return match self.prepare(request).await {
                        Ok(_) => self.validated(request),
                        Err(error) => self.failure(request, error),
                    };
                }
                match self.prepare_command(request).await {
                    Ok(prepared) => self.apply_prepared(prepared).await,
                    Err(error) => self.failure(request, error),
                }
            }
        }
    }

    async fn prepare_change_set(
        &self,
        request: &ProjectCommandRequest,
        ids: &mut G,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        match &request.command {
            ProjectCommand::DuplicateAssets { assets, .. } => {
                self.authorize(&request.principal, "project.resource.duplicate")?;
                self.authorize(&request.principal, "project.resource.create")?;
                for asset in assets {
                    self.authorize_requirement(
                        &request.principal,
                        &crate::AuthorizationRequirement::asset(
                            &self.state.catalog,
                            "asset.view",
                            *asset,
                        ),
                    )?;
                }
                crate::copy::prepare_copy(
                    &self.storage,
                    &self.state,
                    request,
                    &self.domain_adapters,
                )
                .await
            }

            ProjectCommand::ApplySemanticAction {
                asset,
                request: action,
            } => {
                self.authorize_requirement(
                    &request.principal,
                    &crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        "project.domain.edit",
                        *asset,
                    ),
                )?;
                let adapter = self.adapter_for(*asset)?;
                let baseline = if !self.state.working_copies.contains_key(asset) {
                    if let Some(revision) = self.state.catalog.assets[asset].current_revision {
                        let blob = self.state.catalog.revisions[&revision]
                            .blobs
                            .iter()
                            .find(|blob| blob.role == "content")
                            .ok_or_else(|| {
                                ProjectCommandError::new(
                                    ProjectErrorCode::InvalidRequest,
                                    "saved document lacks content",
                                )
                            })?;
                        let hex = blob.blob.hex();
                        let bytes = crate::external_plan::read_optional(
                            &self.storage,
                            &format!(".cell/objects/{}/{hex}", &hex[..2]),
                        )
                        .await?
                        .ok_or_else(|| {
                            ProjectCommandError::new(
                                ProjectErrorCode::InvalidRequest,
                                "saved document object missing",
                            )
                        })?;
                        if db::BlobId::for_bytes(&bytes) != blob.blob
                            || bytes.len() as u64 != blob.len
                        {
                            return Err(ProjectCommandError::new(
                                ProjectErrorCode::InvalidRequest,
                                "saved document hash or size mismatch",
                            ));
                        }
                        Some(bytes)
                    } else {
                        None
                    }
                } else {
                    None
                };
                prepare_domain_change_set(
                    &self.state,
                    *asset,
                    action,
                    &request.label,
                    request.merge_key.clone(),
                    adapter.as_ref(),
                    &request.principal,
                    baseline,
                    ids,
                )
            }
            ProjectCommand::CommitWorkingCopy { asset, .. } => {
                let adapter = self.adapter_for(*asset)?;
                let copy = self.state.working_copies.get(asset).ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::TargetNotFound,
                        "working copy missing",
                    )
                })?;
                let reads = crate::transaction::validate_domain_references(
                    &self.state,
                    &request.principal,
                    adapter.as_ref(),
                    &copy.bytes,
                )?;
                prepare_commit_working_copy(
                    &self.state,
                    *asset,
                    &request.label,
                    adapter.as_ref(),
                    request.principal.principal(),
                    ids,
                )
                .map(|change| change.with_source_reads(&self.state.catalog, reads))
            }
            ProjectCommand::ImportFiles { files, .. } => {
                for file in files {
                    let kind = crate::transaction::imported_kind(&file.name);
                    if let Some(adapter) = self.domain_adapters.iter().find(|a| a.supports(&kind)) {
                        adapter.validate_content_only_commit(&kind, &file.bytes)?;
                    } else if crate::transaction::import_requires_adapter(&file.name) {
                        return Err(ProjectCommandError::new(
                            ProjectErrorCode::Unsupported,
                            "canonical author resource import requires a domain adapter",
                        ));
                    }
                }
                prepare_resource_change_set(
                    &self.state,
                    &request.command,
                    &request.label,
                    request.merge_key.clone(),
                    request.principal.principal(),
                    ids,
                )
            }
            _ => prepare_resource_change_set(
                &self.state,
                &request.command,
                &request.label,
                request.merge_key.clone(),
                request.principal.principal(),
                ids,
            ),
        }
    }

    pub(crate) fn adapter_for(
        &self,
        asset: db::AssetId,
    ) -> Result<Arc<dyn ProjectDomainAdapter>, ProjectCommandError> {
        let kind = &self
            .state
            .catalog
            .assets
            .get(&asset)
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::TargetNotFound,
                    format!("asset {asset} does not exist"),
                )
            })?
            .kind;
        self.domain_adapters
            .iter()
            .find(|adapter| adapter.supports(kind))
            .cloned()
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    format!("no domain adapter is registered for {kind:?}"),
                )
            })
    }

    #[doc(hidden)]
    pub async fn execute_with_operation_failure(
        &mut self,
        request: &ProjectCommandRequest,
        applied_operations: usize,
    ) -> ProjectCommandResult {
        if let Err(error) = self.validate_request(request) {
            return self.failure(request, error);
        }
        let mut next_ids = self.ids.clone();
        let mut change_set = match prepare_resource_change_set(
            &self.state,
            &request.command,
            &request.label,
            request.merge_key.clone(),
            request.principal.principal(),
            &mut next_ids,
        ) {
            Ok(change_set) => change_set,
            Err(error) => return self.failure(request, error),
        };
        if let Err(error) = self.authorize_change_set(&request.principal, &change_set, false) {
            return self.failure(request, error);
        }
        change_set = match self
            .complete_domain_relations(
                &request.principal,
                change_set,
                &cell_storage::OperationContext::default(),
            )
            .await
        {
            Ok(change) => change,
            Err(error) => return self.failure(request, error),
        };
        if request.dry_run {
            return self.validated(request);
        }
        change_set.inject_failure_after(applied_operations);
        let changes = change_set.forward_changes().to_vec();
        match self
            .commit_change_set(&request.principal, change_set, next_ids, changes)
            .await
        {
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    async fn undo(&mut self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        let Some(change_set) = self.history.next_undo() else {
            return self.failure(
                request,
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, "nothing to undo"),
            );
        };
        if let Err(error) = self.authorize_history_change_set(&request.principal, change_set, true)
        {
            return self.failure(request, error);
        }
        let changes = change_set.reverse_changes().to_vec();
        match self.commit_history_move(request, changes, true).await {
            Ok(_) if request.dry_run => self.validated(request),
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    async fn redo(&mut self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        let Some(change_set) = self.history.next_redo() else {
            return self.failure(
                request,
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, "nothing to redo"),
            );
        };
        if let Err(error) = self.authorize_history_change_set(&request.principal, change_set, false)
        {
            return self.failure(request, error);
        }
        let changes = change_set.forward_changes().to_vec();
        match self.commit_history_move(request, changes, false).await {
            Ok(_) if request.dry_run => self.validated(request),
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    async fn create_checkpoint(
        &mut self,
        request: &ProjectCommandRequest,
        message: &str,
    ) -> ProjectCommandResult {
        if let Err(error) = self.authorize(&request.principal, "project.checkpoint") {
            return self.failure(request, error);
        }
        for (asset, record) in &self.state.catalog.assets {
            if record.current_revision.is_some()
                && let Err(error) = self.authorize_requirement(
                    &request.principal,
                    &crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        "asset.view",
                        *asset,
                    ),
                )
            {
                return self.failure(request, error);
            }
        }
        let evidence = match self
            .validate_candidate_relations(
                &request.principal,
                &self.state,
                &Default::default(),
                &cell_storage::OperationContext::default(),
                None,
            )
            .await
        {
            Ok(evidence) => evidence,
            Err(error) => return self.failure(request, error),
        };
        if request.dry_run {
            return self.validated(request);
        }
        let next_revision = match self.next_revision() {
            Ok(revision) => revision,
            Err(error) => return self.failure(request, error),
        };
        let mut ids = self.ids.clone();
        let checkpoint = cell_id::IdGeneratorExt::generate::<db::ProjectCheckpointId>(&mut ids);
        let mut candidate = self.state.clone();
        candidate.catalog.checkpoints.insert(
            checkpoint,
            db::ProjectCheckpoint {
                id: checkpoint,
                created_at: chrono::Utc::now(),
                author: request.principal.principal(),
                message: message.to_owned(),
                revisions: candidate
                    .catalog
                    .assets
                    .iter()
                    .filter_map(|(asset, record)| {
                        record.current_revision.map(|revision| (*asset, revision))
                    })
                    .collect(),
            },
        );
        candidate.catalog.updated_at = chrono::Utc::now();
        if let Err(error) = self
            .persist_candidate_objects(
                next_revision,
                &candidate,
                &Default::default(),
                &Default::default(),
                None,
                &evidence.objects,
            )
            .await
        {
            return self.failure(request, persistence_error(error));
        }
        self.state = candidate;
        self.ids = ids;
        self.revision = next_revision;
        self.applied(
            request,
            next_revision,
            vec![ProjectChange::CheckpointCreated { checkpoint }],
            self.history_state(),
        )
    }

    async fn commit_change_set(
        &mut self,
        principal: &PrincipalContext,
        change_set: ProjectChangeSet,
        next_ids: G,
        changes: Vec<ProjectChange>,
    ) -> Result<(ProjectRevision, Vec<ProjectChange>, ProjectHistoryState), ProjectCommandError>
    {
        self.ensure_change_epoch(&change_set).await?;
        let new_objects = change_set.new_objects();
        let staged_objects = change_set.staged_objects.clone();
        let external = change_set.external_inputs.clone();
        let reviewed_evidence = change_set.relation_evidence.clone();
        let next_revision = self.next_revision()?;
        let journal_payload = self.delta_journal.is_some().then(|| {
            serde_json::to_vec(&crate::delta_journal::DeltaReplayPayload::forward(
                change_set.operations().to_vec(),
            ))
            .map_err(|error| {
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
            })
        });
        let journal_payload = journal_payload.transpose()?;
        let journal_operation = format!("changeset:{}", change_set.id);
        let relation_roots = self
            .relation_certificate_matches(principal)
            .then(|| self.relation_roots_for_change(&change_set, &self.state));
        let mut candidate_state = self.state.clone();
        let prepared_history = self
            .history
            .prepare_execute(&mut candidate_state, change_set)
            .map_err(history_error)?;
        candidate_state
            .retain_published_history(&self.state)
            .map_err(operation_error)?;
        candidate_state.catalog.updated_at = chrono::Utc::now().max(self.state.catalog.updated_at);
        candidate_state.validate().map_err(operation_error)?;
        let evidence = self
            .validate_candidate_relations(
                principal,
                &candidate_state,
                &new_objects,
                &cell_storage::OperationContext::default(),
                relation_roots.as_ref(),
            )
            .await?;
        if evidence.objects != reviewed_evidence.objects
            || evidence.assets != reviewed_evidence.assets
            || evidence.minimum_epoch != reviewed_evidence.minimum_epoch
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "domain relation reads changed after preparation",
            ));
        }
        let journal_sequence = self
            .prepare_delta_journal(next_revision, journal_operation, journal_payload)
            .await?;
        self.persist_candidate_objects(
            next_revision,
            &candidate_state,
            &new_objects,
            &staged_objects,
            external.as_deref(),
            &evidence.objects,
        )
        .await
        .map_err(persistence_error)?;
        self.commit_delta_journal(journal_sequence).await?;
        self.state = candidate_state;
        self.history
            .commit_prepared::<ProjectResourceState>(prepared_history);
        self.ids = next_ids;
        self.revision = next_revision;
        self.refresh_relation_certificate(principal, &evidence);
        Ok((next_revision, changes, self.history_state()))
    }

    async fn commit_history_move(
        &mut self,
        request: &ProjectCommandRequest,
        changes: Vec<ProjectChange>,
        undo: bool,
    ) -> Result<(ProjectRevision, Vec<ProjectChange>, ProjectHistoryState), ProjectCommandError>
    {
        let next_revision = self.next_revision()?;
        let replay_operations = self.delta_journal.as_ref().and_then(|_| {
            if undo {
                self.history
                    .next_undo()
                    .map(|change| change.operations().to_vec())
            } else {
                self.history
                    .next_redo()
                    .map(|change| change.operations().to_vec())
            }
        });
        let journal_payload = replay_operations.map(|operations| {
            let payload = if undo {
                crate::delta_journal::DeltaReplayPayload::reverse(operations)
            } else {
                crate::delta_journal::DeltaReplayPayload::forward(operations)
            };
            serde_json::to_vec(&payload).map_err(|error| {
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
            })
        });
        let journal_payload = journal_payload.transpose()?;
        let mut candidate_state = self.state.clone();
        let changed = if undo {
            self.history.prepare_undo(&mut candidate_state)
        } else {
            self.history.prepare_redo(&mut candidate_state)
        }
        .map_err(history_error)?;
        if !changed {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                if undo {
                    "nothing to undo"
                } else {
                    "nothing to redo"
                },
            ));
        }
        candidate_state
            .retain_published_history(&self.state)
            .map_err(operation_error)?;
        candidate_state.catalog.updated_at = chrono::Utc::now().max(self.state.catalog.updated_at);
        candidate_state.validate().map_err(operation_error)?;
        let evidence = self
            .validate_candidate_relations(
                &request.principal,
                &candidate_state,
                &Default::default(),
                &cell_storage::OperationContext::default(),
                None,
            )
            .await?;
        if request.dry_run {
            return Ok((self.revision, changes, self.history_state()));
        }
        let journal_sequence = self
            .prepare_delta_journal(
                next_revision,
                if undo { "history.undo" } else { "history.redo" }.into(),
                journal_payload,
            )
            .await?;
        self.persist_candidate_objects(
            next_revision,
            &candidate_state,
            &Default::default(),
            &Default::default(),
            None,
            &evidence.objects,
        )
        .await
        .map_err(persistence_error)?;
        self.commit_delta_journal(journal_sequence).await?;
        self.state = candidate_state;
        if undo {
            self.history.commit_undo::<ProjectResourceState>();
        } else {
            self.history.commit_redo::<ProjectResourceState>();
        }
        self.revision = next_revision;
        self.refresh_relation_certificate(&request.principal, &evidence);
        Ok((next_revision, changes, self.history_state()))
    }

    async fn prepare_delta_journal(
        &mut self,
        next_revision: ProjectRevision,
        operation: String,
        payload: Option<Vec<u8>>,
    ) -> Result<Option<u64>, ProjectCommandError> {
        let Some(payload) = payload else {
            return Ok(None);
        };
        let before = serde_json::to_vec(&self.state).map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, error.to_string())
        })?;
        let precondition = db::BlobId::for_bytes(&before);
        let Some(journal) = self.delta_journal.as_mut() else {
            return Ok(None);
        };
        let sequence = journal.records().len() as u64;
        let record = crate::delta_journal::DeltaJournalRecord::prepared(
            sequence,
            self.state.catalog.project_id.to_string(),
            operation.clone(),
            self.revision.value(),
            next_revision.value(),
            operation,
            1,
            payload,
            precondition,
        )
        .map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, error.to_string())
        })?;
        journal.append_prepared(record).map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, error.to_string())
        })?;
        let image = journal.clone();
        crate::delta_journal::persist_delta_journal(
            &self.storage,
            &image,
            &cell_storage::OperationContext::default(),
        )
        .await
        .map_err(|error| {
            self.recovery_required = true;
            ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, error.to_string())
        })?;
        Ok(Some(sequence))
    }

    async fn commit_delta_journal(
        &mut self,
        sequence: Option<u64>,
    ) -> Result<(), ProjectCommandError> {
        let Some(sequence) = sequence else {
            return Ok(());
        };
        let Some(journal) = self.delta_journal.as_mut() else {
            self.recovery_required = true;
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "Delta Journal disappeared before its commit boundary",
            ));
        };
        journal.commit(sequence).map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, error.to_string())
        })?;
        let image = journal.clone();
        crate::delta_journal::persist_delta_journal(
            &self.storage,
            &image,
            &cell_storage::OperationContext::default(),
        )
        .await
        .map_err(|error| {
            self.recovery_required = true;
            ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, error.to_string())
        })
    }

    async fn persist_candidate(
        &mut self,
        revision: ProjectRevision,
        candidate: &ProjectResourceState,
    ) -> Result<(), ProjectResourceSessionError> {
        self.persist_candidate_objects(
            revision,
            candidate,
            &Default::default(),
            &Default::default(),
            None,
            &Default::default(),
        )
        .await
    }

    async fn persist_candidate_objects(
        &mut self,
        next_revision: ProjectRevision,
        candidate: &ProjectResourceState,
        new_objects: &std::collections::BTreeMap<db::BlobId, Vec<u8>>,
        staged_objects: &std::collections::BTreeMap<db::BlobId, u64>,
        external: Option<&crate::staging::ExternalPublicationInputs>,
        relation_objects: &std::collections::BTreeMap<db::BlobId, u64>,
    ) -> Result<(), ProjectResourceSessionError> {
        candidate.validate()?;
        match commit_resource_state(
            &self.storage,
            self.revision,
            next_revision,
            &self.state,
            candidate,
            new_objects,
            staged_objects,
            external,
            relation_objects,
        )
        .await
        {
            Ok(receipt) => {
                self.last_publication = Some(receipt);
                Ok(())
            }
            Err(error) => {
                self.recovery_required |= matches!(
                    error,
                    crate::ProjectCommitError::PublishIncomplete { .. }
                        | crate::ProjectCommitError::RecoveryRequired { .. }
                );
                Err(error.into())
            }
        }
    }

    async fn ensure_change_epoch(
        &self,
        change: &ProjectChangeSet,
    ) -> Result<(), ProjectCommandError> {
        let mut minimum = 2;
        for operation in change.operations() {
            if let crate::ProjectResourceOperation::SetWorkingCopy {
                asset,
                after: Some(copy),
                ..
            } = operation
            {
                let kind = self
                    .state
                    .catalog
                    .assets
                    .get(asset)
                    .map(|record| &record.kind)
                    .or_else(|| {
                        change
                            .operations()
                            .iter()
                            .find_map(|operation| match operation {
                                crate::ProjectResourceOperation::SetAsset {
                                    id,
                                    after: Some(record),
                                    ..
                                } if id == asset => Some(&record.kind),
                                _ => None,
                            })
                    });
                if let Some(adapter) = kind.and_then(|kind| {
                    self.domain_adapters
                        .iter()
                        .find(|adapter| adapter.supports(kind))
                }) {
                    minimum = minimum.max(adapter.minimum_document_epoch(&copy.bytes)?);
                }
            }
        }
        if minimum > 2 {
            let publisher = crate::publication::ProjectPublisher::new(
                crate::staging::BorrowedStorage(&self.storage),
            );
            if publisher
                .head()
                .await
                .map_err(|error| persistence_error(error.into()))?
                .is_none_or(|head| head.schema_version < minimum)
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "prepare and apply a project domain migration before writing this author format",
                ));
            }
        }
        Ok(())
    }

    fn validate_request(&self, request: &ProjectCommandRequest) -> Result<(), ProjectCommandError> {
        if request.expected_revision != self.revision {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                format!(
                    "expected revision {}, current revision {}",
                    request.expected_revision.value(),
                    self.revision.value()
                ),
            ));
        }
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "project session requires journal recovery before accepting commands",
            ));
        }
        if self.access_mode != ProjectAccessMode::Writable {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "project resource session is read-only",
            ));
        }
        Ok(())
    }

    async fn check_deleted_domain_references(
        &self,
        change: &ProjectChangeSet,
    ) -> Result<(), ProjectCommandError> {
        let deleted: std::collections::BTreeSet<_> = change
            .operations()
            .iter()
            .filter_map(|operation| match operation {
                crate::ProjectResourceOperation::SetAsset {
                    id, after: None, ..
                } => Some(*id),
                _ => None,
            })
            .collect();
        if deleted.is_empty() {
            return Ok(());
        }
        let mut remaining = 256usize * 1024 * 1024;
        // A legacy catalog may not yet have a domain dependency index. Do not trust absence
        // of an edge as proof that deletion is safe. This internal check returns no source data.
        for record in self
            .state
            .catalog
            .assets
            .values()
            .filter(|asset| !deleted.contains(&asset.id))
        {
            let Some(adapter) = self
                .domain_adapters
                .iter()
                .find(|adapter| adapter.supports(&record.kind))
            else {
                continue;
            };
            let changed_copy =
                change
                    .operations()
                    .iter()
                    .find_map(|operation| match operation {
                        crate::ProjectResourceOperation::SetWorkingCopy {
                            asset, after, ..
                        } if *asset == record.id => Some(after.as_deref()),
                        _ => None,
                    });
            let cached = changed_copy.unwrap_or_else(|| self.state.working_copies.get(&record.id));
            let bytes = if let Some(copy) = cached {
                copy.bytes.clone()
            } else if let Some(revision) = record.current_revision {
                let blob = self.state.catalog.revisions[&revision]
                    .blobs
                    .iter()
                    .find(|blob| blob.role == "content")
                    .ok_or_else(|| {
                        ProjectCommandError::new(
                            ProjectErrorCode::InvalidTarget,
                            "domain baseline has no content",
                        )
                    })?;
                if blob.len > remaining as u64 {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "deletion dependency scan exceeds 256 MiB",
                    ));
                }
                let hex = blob.blob.hex();
                let bytes = crate::external_plan::read_optional(
                    &self.storage,
                    &format!(".cell/objects/{}/{hex}", &hex[..2]),
                )
                .await?
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidTarget,
                        "domain baseline missing",
                    )
                })?;
                if bytes.len() as u64 != blob.len || db::BlobId::for_bytes(&bytes) != blob.blob {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::InvalidTarget,
                        "domain baseline integrity mismatch",
                    ));
                }
                bytes
            } else {
                continue;
            };
            remaining = remaining.checked_sub(bytes.len()).ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "deletion dependency scan exceeds 256 MiB",
                )
            })?;
            if adapter
                .referenced_assets(&bytes)?
                .iter()
                .any(|reference| deleted.contains(&reference.asset))
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidTarget,
                    "deletion is blocked by an active domain reference",
                ));
            }
        }
        Ok(())
    }

    fn referenced_state(&self, change: &ProjectChangeSet, reverse: bool) -> ProjectResourceState {
        let mut state = self.state.clone();
        for operation in change.operations() {
            if let crate::ProjectResourceOperation::SetAsset { id, before, after } = operation {
                match if reverse { before } else { after } {
                    Some(record) => {
                        state.catalog.assets.insert(*id, *record.clone());
                    }
                    None => {
                        state.catalog.assets.remove(id);
                    }
                }
            }
            if let crate::ProjectResourceOperation::SetRevisionRecord { id, before, after } =
                operation
            {
                match if reverse { before } else { after } {
                    Some(record) => {
                        state.catalog.revisions.insert(*id, *record.clone());
                    }
                    None => {
                        state.catalog.revisions.remove(id);
                    }
                }
            }
        }
        state
    }

    fn check_reference_changes(
        &self,
        principal: &PrincipalContext,
        change: &ProjectChangeSet,
        reverse: bool,
    ) -> Result<
        Vec<(
            db::AssetId,
            String,
            std::collections::BTreeSet<(db::AssetId, Option<db::AssetRevisionId>)>,
        )>,
        ProjectCommandError,
    > {
        let state = self.referenced_state(change, reverse);
        let mut records = Vec::new();
        for operation in change.operations() {
            if let crate::ProjectResourceOperation::SetWorkingCopy {
                asset,
                before,
                after,
            } = operation
            {
                let Some(copy) = (if reverse { before } else { after }) else {
                    continue;
                };
                let Some(record) = state.catalog.assets.get(asset) else {
                    continue;
                };
                if let Some(adapter) = self
                    .domain_adapters
                    .iter()
                    .find(|adapter| adapter.supports(&record.kind))
                {
                    let reads = crate::transaction::validate_domain_reference_details(
                        &state,
                        principal,
                        adapter.as_ref(),
                        &copy.bytes,
                    )?;
                    records.push((
                        *asset,
                        format!("domain:{}", adapter.domain()),
                        reads
                            .into_iter()
                            .map(|reference| (reference.asset, reference.pinned_revision))
                            .collect(),
                    ));
                }
            }
        }
        Ok(records)
    }

    fn complete_domain_dependencies(
        &self,
        principal: &PrincipalContext,
        mut change: ProjectChangeSet,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        let references = self.check_reference_changes(principal, &change, false)?;
        let before = change
            .operations()
            .iter()
            .rev()
            .find_map(|operation| match operation {
                crate::ProjectResourceOperation::SetDependencies { after, .. } => {
                    Some(after.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| self.state.catalog.dependencies.clone());
        let mut after = before.clone();
        let mut reads = std::collections::BTreeSet::new();
        for (source, role, targets) in references {
            after.retain(|edge| !(edge.source == source && edge.role == role));
            after.extend(targets.iter().map(|(target, revision)| db::DependencyEdge {
                source,
                target: *target,
                pinned_revision: *revision,
                role: role.clone(),
            }));
            reads.extend(targets.into_iter().map(|(asset, _)| asset));
        }
        if before != after {
            change.append_operation(crate::ProjectResourceOperation::SetDependencies {
                before,
                after,
            });
        }
        Ok(change.with_source_reads(&self.state.catalog, reads))
    }

    fn authorize_history_change_set(
        &self,
        principal: &PrincipalContext,
        change_set: &ProjectChangeSet,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        self.check_reference_changes(principal, change_set, reverse)?;
        for requirement in change_set.requirements_for_history(&self.state.catalog, reverse) {
            self.authorize_requirement(principal, &requirement)?;
        }
        Ok(())
    }

    fn authorize_change_set(
        &self,
        principal: &PrincipalContext,
        change_set: &ProjectChangeSet,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        self.check_reference_changes(principal, change_set, reverse)?;
        for requirement in change_set.authorization_requirements(reverse) {
            self.authorize_requirement(principal, requirement)?;
        }
        Ok(())
    }
    fn authorize_requirement(
        &self,
        principal: &PrincipalContext,
        requirement: &crate::AuthorizationRequirement,
    ) -> Result<(), ProjectCommandError> {
        let decision = self
            .state
            .catalog
            .policies
            .authorize(AuthorizationRequest::new(
                principal,
                &requirement.capability,
                &requirement.scope,
            ));
        if decision.is_allowed() {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                format!(
                    "permission denied for {} on {}",
                    requirement.capability, requirement.scope
                ),
            ))
        }
    }

    fn authorize(
        &self,
        principal: &PrincipalContext,
        capability: &str,
    ) -> Result<(), ProjectCommandError> {
        let capability = capability.parse::<CapabilityId>().map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })?;
        let scope = project_scope(self.state.catalog.project_id)?;
        let request = AuthorizationRequest::new(principal, &capability, &scope);
        let decision = self.state.catalog.policies.authorize(request);
        if decision.is_allowed() {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                format!("permission denied for {capability} on {scope}"),
            ))
        }
    }

    fn next_revision(&self) -> Result<ProjectRevision, ProjectCommandError> {
        self.revision.next().map_err(|_| {
            ProjectCommandError::new(
                ProjectErrorCode::RevisionOverflow,
                "project revision overflow",
            )
        })
    }

    fn validated(&self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        ProjectCommandResult {
            command_id: request.command_id,
            status: ProjectCommandStatus::Validated,
            revision: self.revision,
            diff: crate::ProjectDiff::empty(self.revision, self.history_state()),
            history: self.history_state(),
            diagnostics: Vec::new(),
        }
    }

    fn applied(
        &self,
        request: &ProjectCommandRequest,
        revision: ProjectRevision,
        changes: Vec<ProjectChange>,
        history: ProjectHistoryState,
    ) -> ProjectCommandResult {
        ProjectCommandResult {
            command_id: request.command_id,
            status: ProjectCommandStatus::Applied,
            revision,
            diff: crate::ProjectDiff {
                from_revision: ProjectRevision::new(revision.value() - 1),
                to_revision: revision,
                changes,
                history,
            },
            history,
            diagnostics: Vec::new(),
        }
    }

    fn failure(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> ProjectCommandResult {
        let status = match error.code {
            ProjectErrorCode::RevisionConflict => ProjectCommandStatus::Conflict,
            ProjectErrorCode::Unsupported => ProjectCommandStatus::Unsupported,
            _ => ProjectCommandStatus::Rejected,
        };
        ProjectCommandResult {
            command_id: request.command_id,
            status,
            revision: self.revision,
            diff: crate::ProjectDiff::empty(self.revision, self.history_state()),
            history: self.history_state(),
            diagnostics: vec![ProjectDiagnostic::new(error.code, error.message)],
        }
    }
}

fn history_state(history: &OperationHistory<ProjectChangeSet>) -> ProjectHistoryState {
    ProjectHistoryState {
        can_undo: history.can_undo(),
        can_redo: history.can_redo(),
        undo_len: history.undo_len(),
        redo_len: history.redo_len(),
    }
}

fn require_atomic_replace(
    capabilities: StorageCapabilities,
) -> Result<(), ProjectResourceSessionError> {
    if capabilities.read_only || !capabilities.atomic_replace {
        Err(ProjectResourceSessionError::AtomicReplaceRequired)
    } else {
        Ok(())
    }
}

fn project_scope(project: db::ProjectId) -> Result<ScopePath, ProjectCommandError> {
    "project"
        .parse::<ScopePath>()
        .and_then(|scope| scope.child(project.to_string()))
        .map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })
}

fn history_error<E: std::error::Error>(error: OperationHistoryError<E>) -> ProjectCommandError {
    match error {
        OperationHistoryError::OperationTooLarge { estimated, limit } => ProjectCommandError::new(
            ProjectErrorCode::InvalidRequest,
            format!("operation history size {estimated} exceeds budget {limit}"),
        ),
        OperationHistoryError::Operation(error) => {
            ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
        }
    }
}

fn operation_error(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
}

fn persistence_error(error: ProjectResourceSessionError) -> ProjectCommandError {
    let code = match &error {
        ProjectResourceSessionError::Commit(crate::ProjectCommitError::PreconditionConflict {
            ..
        }) => ProjectErrorCode::RevisionConflict,
        ProjectResourceSessionError::Commit(
            crate::ProjectCommitError::PublishIncomplete { .. }
            | crate::ProjectCommitError::RecoveryRequired { .. },
        ) => ProjectErrorCode::RecoveryRequired,
        _ => ProjectErrorCode::OperationFailed,
    };
    ProjectCommandError::new(code, error.to_string())
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectResourceSessionError {
    #[error(transparent)]
    Command(#[from] ProjectCommandError),
    #[error(transparent)]
    Storage(#[from] cell_storage::StorageError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Operation(#[from] crate::ProjectResourceOperationError),
    #[error(transparent)]
    Commit(#[from] crate::ProjectCommitError),
    #[error(transparent)]
    DeltaJournal(#[from] crate::delta_journal::DeltaJournalStorageError),
    #[error(transparent)]
    DeltaJournalProtocol(#[from] crate::delta_journal::DeltaJournalError),
    #[error("resource transaction state schema {actual} is unsupported; expected {expected}")]
    UnsupportedSchema { expected: u32, actual: u32 },
    #[error("resource transaction storage must provide writable atomic replacement")]
    AtomicReplaceRequired,
    #[error("dirty project session cannot reload external changes")]
    DirtyExternalReload,
}
