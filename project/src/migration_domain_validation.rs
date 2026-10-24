//! Closed-project delta admission under the original envelope capabilities.
//! The Host supplies domain codecs; Project never names domain schema variants.
use std::{collections::BTreeMap, sync::Arc};

use cell_storage::AsyncStorage;
use db::BlobId;

use crate::{
    ProjectCommandError, ProjectCommitError, ProjectDomainAdapter, ProjectErrorCode,
    ProjectResourceOperation,
    publication::{ProjectHead, ProjectPublisher},
    session_recovery::{RecoveryHistoryEffect, RecoveryHistoryRecord, RecoveryLog},
    staging::BorrowedStorage,
};

/// Trusted Host registration, never deserialized from a project or command.
/// An empty registry admits empty projects; existing bodies need a registered
/// document codec or an explicit Host opaque-kind declaration. Every delta needs
/// a strict schema validator.
#[derive(Clone, Default)]
pub struct ProjectMigrationDomainRegistry {
    adapters: BTreeMap<String, Arc<dyn ProjectDomainAdapter>>,
    document_adapters: Vec<Arc<dyn ProjectDomainAdapter>>,
    opaque_kinds: Vec<db::AssetKind>,
}
impl ProjectMigrationDomainRegistry {
    pub fn new(adapters: Vec<Arc<dyn ProjectDomainAdapter>>) -> Result<Self, ProjectCommandError> {
        let mut registered = BTreeMap::new();
        for adapter in &adapters {
            let Some(schema) = adapter.working_state_schema() else {
                continue;
            };
            if registered
                .insert(schema.to_owned(), adapter.clone())
                .is_some()
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "duplicate migration domain schema registration",
                ));
            }
        }
        Ok(Self {
            adapters: registered,
            document_adapters: adapters,
            opaque_kinds: Vec::new(),
        })
    }

    /// Declare the Host's byte-preserved, non-author asset kinds explicitly.
    /// A registered document Adapter always takes precedence. Missing codecs
    /// are never inferred as opaque from a project-controlled kind string.
    pub fn with_opaque_kinds(
        mut self,
        kinds: Vec<db::AssetKind>,
    ) -> Result<Self, ProjectCommandError> {
        for kind in kinds {
            if self.opaque_kinds.contains(&kind) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "duplicate opaque migration asset kind declaration",
                ));
            }
            self.opaque_kinds.push(kind);
        }
        Ok(self)
    }

    fn validate(
        &self,
        operation: &ProjectResourceOperation,
        capabilities: &[String],
    ) -> Result<(), ProjectCommitError> {
        let ProjectResourceOperation::ApplyDomainDelta {
            asset,
            schema,
            before,
            after,
            delta,
            ..
        } = operation
        else {
            return Ok(());
        };
        let adapter = self
            .adapters
            .get(schema)
            .ok_or_else(|| invalid("persistent domain delta has no trusted migration validator"))?;
        if before.domain != after.domain || adapter.domain().as_str() != before.domain {
            return Err(invalid(
                "persistent delta domain does not match its registered codec",
            ));
        }
        let required = adapter
            .validate_persisted_delta(*asset, schema, delta)
            .map_err(|error| invalid(error.to_string()))?;
        if required
            .iter()
            .any(|required| !capabilities.iter().any(|available| available == required))
        {
            return Err(invalid(
                "persistent domain delta is not permitted by the original project capabilities",
            ));
        }
        Ok(())
    }
}

fn invalid(message: impl Into<String>) -> ProjectCommitError {
    ProjectCommitError::InvalidPlan(message.into())
}

// Existing recovery object closure is bounded by 512 MiB. Work caps prevent a
// hostile collection of tiny nested records from turning admission into a loop.
const MAX_OPERATIONS: usize = 100_000;
const MAX_RECORDS: usize = 20_000;
const MAX_DELTA_BYTES: usize = 8 * 1024 * 1024;
const MAX_TOTAL_DELTA_BYTES: usize = 512 * 1024 * 1024;

/// Captures the exact before Head and its capability set once. Both normal
/// migration and explicit half-state recovery use this same admission object.
pub(crate) struct ProjectMigrationSourceValidation {
    registry: ProjectMigrationDomainRegistry,
    capabilities: Vec<String>,
    project: db::ProjectId,
    canonical_head: BlobId,
    operations: usize,
    records: usize,
    delta_bytes: usize,
    document_bytes: u64,
    recovery_payload_bytes: u64,
    validated_documents: std::collections::BTreeSet<(db::AssetId, String, BlobId)>,
    recovery_baseline: crate::ProjectResourceState,
    retained_recovery_anchor: Option<(crate::ProjectEditSessionId, u64)>,
    recovery_logs: BTreeMap<crate::ProjectEditSessionId, Vec<RecoveryLog>>,
}
impl ProjectMigrationSourceValidation {
    pub(crate) async fn from_head<S: AsyncStorage>(
        storage: &S,
        before: &ProjectHead,
        registry: &ProjectMigrationDomainRegistry,
    ) -> Result<Self, ProjectCommitError> {
        db::project_layout::validate_envelope_capabilities(
            before.schema_version,
            before.required_capabilities.as_deref(),
        )
        .map_err(invalid)?;
        let publisher = ProjectPublisher::new(BorrowedStorage(storage));
        let catalog = publisher.object(before.catalog_hash).await?;
        let session = publisher.object(before.session_hash).await?;
        let stored =
            crate::session_refs::decode(storage, before.generation, &catalog, &session).await?;
        let mut admission = Self {
            registry: registry.clone(),
            capabilities: before.required_capabilities.clone().unwrap_or_default(),
            project: stored.state.catalog.project_id,
            canonical_head: BlobId::for_bytes(&serde_json::to_vec(before)?),
            operations: 0,
            records: 0,
            delta_bytes: 0,
            document_bytes: 0,
            recovery_payload_bytes: 0,
            validated_documents: Default::default(),
            recovery_baseline: stored.state.clone(),
            retained_recovery_anchor: stored
                .retained
                .as_ref()
                .map(|root| (root.session, root.seq)),
            recovery_logs: Default::default(),
        };
        if let Some(published) = &stored.published_state {
            admission
                .validate_live_documents(storage, published)
                .await?;
        }
        admission
            .validate_live_documents(storage, &stored.state)
            .await?;
        if let Some(retained) = stored.retained {
            for record in retained.undo.iter().chain(&retained.redo) {
                admission.validate_record(record)?;
            }
        }
        Ok(admission)
    }

    async fn validate_live_documents<S: AsyncStorage>(
        &mut self,
        storage: &S,
        state: &crate::ProjectResourceState,
    ) -> Result<(), ProjectCommitError> {
        const MAX_DOCUMENT: u64 = 64 * 1024 * 1024;
        const MAX_DOCUMENT_TOTAL: u64 = 512 * 1024 * 1024;
        if state.catalog.assets.len() > MAX_OPERATIONS {
            return Err(invalid("migration live document inventory budget exceeded"));
        }
        for asset in state.catalog.assets.values() {
            let matching = self
                .registry
                .document_adapters
                .iter()
                .filter(|adapter| adapter.supports(&asset.kind))
                .collect::<Vec<_>>();
            let Some(adapter) = matching.first().cloned().cloned() else {
                let has_body = state.working_copies.contains_key(&asset.id)
                    || asset.current_revision.is_some();
                if !has_body || self.registry.opaque_kinds.contains(&asset.kind) {
                    continue;
                }
                return Err(invalid(
                    "live document has neither a registered codec nor a Host opaque-kind declaration",
                ));
            };
            if matching.len() != 1 {
                return Err(invalid(
                    "multiple migration document codecs claim one asset",
                ));
            }
            if let Some(copy) = state.working_copies.get(&asset.id) {
                if copy.domain != "cell.import" && copy.domain != adapter.domain().as_str() {
                    return Err(invalid(
                        "live working document domain differs from its registered codec",
                    ));
                }
                let bytes = copy
                    .bytes
                    .materialize(MAX_DOCUMENT as usize)
                    .map_err(|error| invalid(error.to_string()))?;
                let hash = BlobId::for_bytes(bytes);
                if self
                    .validated_documents
                    .insert((asset.id, adapter.domain().to_string(), hash))
                {
                    self.document_bytes = self
                        .document_bytes
                        .checked_add(bytes.len() as u64)
                        .filter(|total| *total <= MAX_DOCUMENT_TOTAL)
                        .ok_or_else(|| invalid("migration live document byte budget exceeded"))?;
                    adapter
                        .validate_document(bytes)
                        .map_err(|error| invalid(error.to_string()))?;
                }
            } else if let Some(revision) = asset.current_revision {
                let saved = state
                    .catalog
                    .revisions
                    .get(&revision)
                    .filter(|revision| revision.asset_id == asset.id)
                    .and_then(|revision| revision.blobs.iter().find(|blob| blob.role == "content"))
                    .ok_or_else(|| {
                        invalid("registered live document has no exact saved content")
                    })?;
                if saved.len > MAX_DOCUMENT {
                    return Err(invalid("migration live document exceeds byte budget"));
                }
                if self.validated_documents.insert((
                    asset.id,
                    adapter.domain().to_string(),
                    saved.blob,
                )) {
                    self.document_bytes = self
                        .document_bytes
                        .checked_add(saved.len)
                        .filter(|total| *total <= MAX_DOCUMENT_TOTAL)
                        .ok_or_else(|| invalid("migration live document byte budget exceeded"))?;
                    let bytes = crate::domain_relations::read_object(
                        storage,
                        saved.blob,
                        saved.len,
                        &cell_storage::OperationContext::default().with_budget(saved.len),
                    )
                    .await
                    .map_err(|error| invalid(error.to_string()))?;
                    adapter
                        .validate_document(&bytes)
                        .map_err(|error| invalid(error.to_string()))?;
                }
            }
        }
        Ok(())
    }

    fn validate_record(
        &mut self,
        record: &RecoveryHistoryRecord,
    ) -> Result<(), ProjectCommitError> {
        self.records = self
            .records
            .checked_add(1)
            .filter(|n| *n <= MAX_RECORDS)
            .ok_or_else(|| invalid("migration history validation record budget exceeded"))?;
        self.validate_operations(&record.operations)
    }

    fn validate_operations(
        &mut self,
        operations: &[ProjectResourceOperation],
    ) -> Result<(), ProjectCommitError> {
        self.operations = self
            .operations
            .checked_add(operations.len())
            .filter(|n| *n <= MAX_OPERATIONS)
            .ok_or_else(|| invalid("migration history validation operation budget exceeded"))?;
        for operation in operations {
            if let ProjectResourceOperation::ApplyDomainDelta { delta, .. } = operation {
                let len = crate::history::bounded_json(delta, MAX_DELTA_BYTES)
                    .map_err(|error| invalid(error.to_string()))?;
                self.delta_bytes = self
                    .delta_bytes
                    .checked_add(len.len())
                    .filter(|n| *n <= MAX_TOTAL_DELTA_BYTES)
                    .ok_or_else(|| invalid("migration delta validation byte budget exceeded"))?;
                self.registry.validate(operation, &self.capabilities)?;
            }
        }
        Ok(())
    }

    /// Collect exact live segments. Finalization checks the complete prefix
    /// across every segment, never treats each file as an independent baseline.
    pub(crate) async fn validate_recovery_log<S: AsyncStorage>(
        &mut self,
        _storage: &S,
        source_path: &str,
        log: &RecoveryLog,
    ) -> Result<(), ProjectCommitError> {
        if log.header.base_head != self.canonical_head {
            return Ok(());
        }
        if log.header.project != self.project {
            return Err(invalid("recovery delta source belongs to another project"));
        }
        let epoch =
            crate::session_recovery::recovery_epoch_root(log.header.session, log.header.base_head)
                .map_err(|error| recovery_required(error.to_string()))?;
        if !source_path.starts_with(&format!("{}/", epoch.path())) {
            return Err(recovery_required(
                "recovery source path does not belong to its exact original epoch",
            ));
        }

        if self.recovery_logs.values().map(Vec::len).sum::<usize>() >= 2048
            || (!self.recovery_logs.contains_key(&log.header.session)
                && self.recovery_logs.len() >= 64)
        {
            return Err(recovery_required(
                "migration recovery segment/session budget exceeded",
            ));
        }
        self.recovery_logs
            .entry(log.header.session)
            .or_default()
            .push(log.clone());
        Ok(())
    }

    /// Read-only reconstruction uses the same patch/typed operation reducers as
    /// normal recovery. It validates only the effective current-body prefix, not
    /// every branch of the retained Undo/Redo graph.
    pub(crate) async fn finish_recovery_validation<S: AsyncStorage>(
        &mut self,
        storage: &S,
    ) -> Result<(), ProjectCommitError> {
        let sessions = std::mem::take(&mut self.recovery_logs);
        let mut total_frames = 0usize;
        for (session, mut segments) in sessions {
            segments.sort_by_key(|segment| segment.header.first_seq);
            let first = segments
                .first()
                .ok_or_else(|| recovery_required("empty recovery session"))?
                .header
                .first_seq;
            if self
                .retained_recovery_anchor
                .is_some_and(|(owner, seq)| owner != session || seq != first.saturating_sub(1))
            {
                return Err(recovery_required(
                    "recovery prefix does not follow its exact retained author root",
                ));
            }
            let mut next = first;
            let mut commands = std::collections::BTreeSet::new();
            let mut candidate = self.recovery_baseline.clone();
            for segment in segments {
                if segment.header.session != session || segment.header.first_seq != next {
                    return Err(recovery_required(
                        "recovery segments are not one complete continuous prefix",
                    ));
                }
                for encoded in &segment.frames {
                    total_frames = total_frames
                        .checked_add(1)
                        .filter(|n| *n <= 10_000)
                        .ok_or_else(|| {
                            recovery_required("migration recovery frame work budget exceeded")
                        })?;
                    if encoded.seq != next || !commands.insert(encoded.command_id) {
                        return Err(recovery_required(
                            "recovery frame sequence or command identity is not continuous",
                        ));
                    }
                    if let Some(payload) = &encoded.object_payload {
                        self.recovery_payload_bytes = self
                            .recovery_payload_bytes
                            .checked_add(payload.len)
                            .filter(|total| {
                                *total <= crate::session_recovery::MAX_RECOVERY_OBJECT_BYTES as u64
                            })
                            .ok_or_else(|| {
                                recovery_required(
                                    "migration recovery payload validation byte budget exceeded",
                                )
                            })?;
                    }
                    let frame = encoded
                        .materialize(storage)
                        .await
                        .map_err(|error| recovery_required(error.to_string()))?;
                    if (frame.seq == first) != frame.history_seed.is_some() {
                        return Err(recovery_required(
                            "recovery history seed must belong to the first complete frame",
                        ));
                    }
                    if frame.history.is_none() {
                        return Err(recovery_required(
                            "recovery frame has no supported history effect",
                        ));
                    }
                    self.validate_operations(&frame.operations)?;
                    if let Some(
                        RecoveryHistoryEffect::Execute { entry }
                        | RecoveryHistoryEffect::Checkpoint { entry },
                    ) = &frame.history
                    {
                        self.validate_record(entry)?;
                    }
                    if let Some(seed) = &frame.history_seed {
                        for record in seed.undo.iter().chain(&seed.redo) {
                            self.validate_record(record)?;
                        }
                    }
                    crate::domain::initialize_recovery_working_states(
                        &mut candidate,
                        &self.registry.document_adapters,
                        &frame.operations,
                    )
                    .map_err(|error| recovery_required(error.to_string()))?;
                    frame
                        .apply_to_state(&mut candidate)
                        .map_err(|error| recovery_required(error.to_string()))?;
                    // In particular, byte fallback patches can install a body
                    // absent from the saved/retained root checked in from_head.
                    self.validate_live_documents(storage, &candidate)
                        .await
                        .map_err(|error| recovery_required(error.to_string()))?;
                    next = next
                        .checked_add(1)
                        .ok_or_else(|| recovery_required("recovery sequence overflow"))?;
                }
            }
            if next == first {
                return Err(recovery_required(
                    "recovery session contains no complete frames",
                ));
            }
            self.validate_live_documents(storage, &candidate)
                .await
                .map_err(|error| recovery_required(error.to_string()))?;
        }
        Ok(())
    }
}

fn recovery_required(message: impl Into<String>) -> ProjectCommitError {
    ProjectCommitError::RecoveryRequired {
        path: ".cell/recovery".into(),
        message: message.into(),
    }
}
