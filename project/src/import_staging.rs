//! Explicit, bounded import writes. Prepared commands remain free of persistent writes.
use super::*;
use cell_id::IdGeneratorExt;
use cell_permission::PrincipalId;
use cell_storage::{OperationContext, StorageError, VirtualPath};
use db::{BlobId, ProjectId};
use std::collections::BTreeMap;

const MAX_CHUNK_BYTES: u64 = crate::publication::MAX_IMPORTED_OBJECT_BYTES;
const MAX_CHUNKS: u32 = 4096;
const MAX_ACTIVE_RUNS: usize = 8;
cell_id::define_id!(pub struct ImportRunId("importrun"));

/// Per-run limits, charged for every submitted chunk, including deduplication hits.
/// Session mutation serializes staging, so at most one chunk is in flight per session.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ImportBudget {
    pub chunk_bytes: u64,
    pub total_bytes: u64,
    pub chunks: u32,
}
impl Default for ImportBudget {
    fn default() -> Self {
        Self {
            chunk_bytes: MAX_CHUNK_BYTES,
            total_bytes: 512 * 1024 * 1024,
            chunks: MAX_CHUNKS,
        }
    }
}
impl ImportBudget {
    fn validate(self) -> Result<(), ProjectResourceSessionError> {
        if self.chunk_bytes == 0
            || self.chunk_bytes > MAX_CHUNK_BYTES
            || self.total_bytes == 0
            || self.total_bytes > MAX_CHUNK_BYTES * u64::from(MAX_CHUNKS)
            || self.chunks == 0
            || self.chunks > MAX_CHUNKS
        {
            return Err(invalid(
                "invalid import limits (at most 4 MiB per chunk and 4096 chunks)",
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ImportStats {
    pub submitted_bytes: u64,
    pub submitted_chunks: u32,
    pub unique_bytes: u64,
    pub unique_chunks: u32,
    pub largest_chunk: u64,
}
/// Host-owned handle. It cannot be constructed from client IDs or serialized for remote upload.
#[derive(Clone, Debug)]
pub struct ImportRun {
    binding: Arc<()>,
    id: ImportRunId,
}
impl ImportRun {
    pub fn id(&self) -> ImportRunId {
        self.id
    }
}
/// A reference to a verified chunk in a particular run. It contains no payload bytes.
#[derive(Clone, Debug)]
pub struct StagedBlob {
    run: ImportRunId,
    blob: BlobId,
    len: u64,
}
impl StagedBlob {
    pub fn blob_id(&self) -> BlobId {
        self.blob
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}
/// An immutable, non-cloneable seal. Later graph preparation consumes this value.
#[derive(Debug)]
pub struct SealedImport {
    run: ImportRun,
    stats: ImportStats,
    blobs: Vec<StagedBlob>,
}
impl SealedImport {
    pub fn run_id(&self) -> ImportRunId {
        self.run.id
    }
    pub fn stats(&self) -> ImportStats {
        self.stats
    }
    pub fn blobs(&self) -> &[StagedBlob] {
        &self.blobs
    }
    pub fn contains(&self, blob: &StagedBlob) -> bool {
        blob.run == self.run.id
            && self
                .blobs
                .iter()
                .any(|b| b.blob == blob.blob && b.len == blob.len)
    }
}
/// 纯图planner只需完整成员关系，不取得run、writer或接受授权。
pub(crate) trait ImportBlobSet {
    fn contains(&self, blob: &StagedBlob) -> bool;
}
impl ImportBlobSet for SealedImport {
    fn contains(&self, blob: &StagedBlob) -> bool {
        SealedImport::contains(self, blob)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Staging,
    Sealed,
    Cancelled,
    Consumed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct RunState {
    schema_version: u32,
    id: ImportRunId,
    project: ProjectId,
    principal: PrincipalId,
    head: Option<crate::publication::ProjectHead>,
    #[cfg(feature = "memory-first-authoring")]
    reference: Option<super::reference_import_source::ReferenceImportAnchor>,
    budget: ImportBudget,
    stats: ImportStats,
    phase: Phase,
    blobs: BTreeMap<BlobId, u64>,
}
#[derive(Default)]
pub(super) struct ImportRegistry {
    binding: Arc<()>,
    runs: BTreeMap<ImportRunId, RunState>,
    #[cfg(feature = "memory-first-authoring")]
    references: BTreeMap<ImportRunId, ReferenceRun>,
}
#[cfg(feature = "memory-first-authoring")]
struct ReferenceRun {
    source: super::reference_import_source::ReferenceImportSource,
    budget: std::sync::Mutex<crate::reference_format::Budget>,
    bytes: BTreeMap<BlobId, Arc<[u8]>>,
}
fn invalid(message: &str) -> ProjectResourceSessionError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message).into()
}
fn manifest_path(id: ImportRunId) -> Result<VirtualPath, StorageError> {
    VirtualPath::new(
        StorageScheme::Project,
        format!(".cell/imports/{}.json", id.as_raw()),
    )
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    fn import_access(
        &self,
        principal: &PrincipalContext,
    ) -> Result<(), ProjectResourceSessionError> {
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "import requires recovered session",
            )
            .into());
        }
        if self.access_mode != ProjectAccessMode::Writable {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "import requires writable session",
            )
            .into());
        }
        self.authorize(principal, "project.resource.import")?;
        Ok(())
    }
    fn import_run(
        &self,
        run: &ImportRun,
        principal: &PrincipalContext,
    ) -> Result<&RunState, ProjectResourceSessionError> {
        self.import_access(principal)?;
        if !Arc::ptr_eq(&run.binding, &self.imports.binding) {
            return Err(invalid("import belongs to a different session or provider"));
        }
        let state = self
            .imports
            .runs
            .get(&run.id)
            .ok_or_else(|| invalid("unknown or expired import"))?;
        if state.project != self.state.catalog.project_id
            || state.principal != principal.principal()
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "import principal or project mismatch",
            )
            .into());
        }
        Ok(state)
    }
    async fn validate_import_source(
        &self,
        state: &RunState,
    ) -> Result<(), ProjectResourceSessionError> {
        #[cfg(feature = "memory-first-authoring")]
        if state.reference.is_some() {
            let run = self
                .imports
                .references
                .get(&state.id)
                .ok_or_else(|| invalid("Reference import source retired"))?;
            let runtime = self
                .reference
                .as_ref()
                .ok_or_else(|| invalid("Reference import authority retired"))?;
            run.source.validate(
                runtime,
                self.revision,
                self.edit_cursor(),
                self.state_epoch,
                self.review_allocation_epoch,
                self.entrypoint_policy_generation,
            )?;
            let mut budget = run
                .budget
                .lock()
                .map_err(|_| invalid("Reference import budget poisoned"))?;
            let observed = run.source.observe(&self.storage, &mut budget).await?;
            observed.validate(runtime)?;
            return Ok(());
        }
        self.import_head(
            state
                .head
                .as_ref()
                .ok_or_else(|| invalid("import source missing"))?,
        )
        .await
    }

    async fn import_head(
        &self,
        expected: &crate::publication::ProjectHead,
    ) -> Result<(), ProjectResourceSessionError> {
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        if expected.generation != self.revision.value()
            || publisher.head().await?.as_ref() != Some(expected)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "import base Head has expired",
            )
            .into());
        }
        Ok(())
    }
    async fn write_import_manifest(
        &self,
        state: &RunState,
        context: &OperationContext,
    ) -> Result<(), ProjectResourceSessionError> {
        context.check(0)?;
        // Manifests are bounded metadata, separate from the caller's payload budget.
        let metadata_context = OperationContext {
            cancellation: context.cancellation.clone(),
            ..OperationContext::default().with_budget(1024 * 1024)
        };
        self.storage
            .write_atomic_async(
                &manifest_path(state.id)?,
                &serde_json::to_vec(state)?,
                &metadata_context,
            )
            .await?;
        Ok(())
    }
    /// Starts an explicit staging write, without changing Catalog, Revision or history.
    pub async fn begin_import(
        &mut self,
        principal: &PrincipalContext,
        expected_revision: ProjectRevision,
        budget: ImportBudget,
        context: &OperationContext,
    ) -> Result<ImportRun, ProjectResourceSessionError> {
        self.import_access(principal)?;
        budget.validate()?;
        context.check(0)?;
        if expected_revision != self.revision {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "import revision is stale",
            )
            .into());
        }
        #[cfg(feature = "memory-first-authoring")]
        if self.reference.is_some() {
            return self
                .begin_reference_import(principal, budget, context)
                .await;
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let head = publisher
            .head()
            .await?
            .ok_or_else(|| invalid("import requires managed Head"))?;
        self.import_head(&head).await?;
        self.imports.runs.retain(|_, state| {
            !matches!(state.phase, Phase::Cancelled | Phase::Consumed)
                && state.head.as_ref() == Some(&head)
        });
        if self.imports.runs.len() >= MAX_ACTIVE_RUNS {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "too many active imports",
            )
            .into());
        }
        let id = SystemIdGenerator.generate();
        let state = RunState {
            schema_version: 1,
            id,
            project: self.state.catalog.project_id,
            principal: principal.principal(),
            head: Some(head),
            #[cfg(feature = "memory-first-authoring")]
            reference: None,
            budget,
            stats: ImportStats::default(),
            phase: Phase::Staging,
            blobs: BTreeMap::new(),
        };
        self.write_import_manifest(&state, context).await?;
        self.imports.runs.insert(id, state);
        Ok(ImportRun {
            binding: self.imports.binding.clone(),
            id,
        })
    }
    pub fn import_stats(
        &self,
        run: &ImportRun,
        principal: &PrincipalContext,
    ) -> Result<ImportStats, ProjectResourceSessionError> {
        Ok(self.import_run(run, principal)?.stats)
    }
    pub async fn stage_import_blob(
        &mut self,
        run: &ImportRun,
        principal: &PrincipalContext,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<StagedBlob, ProjectResourceSessionError> {
        let mut state = self.import_run(run, principal)?.clone();
        if state.phase != Phase::Staging {
            return Err(invalid("import is no longer staging"));
        }
        self.validate_import_source(&state).await?;
        let len = bytes.len() as u64;
        context.check(len)?;
        if len > state.budget.chunk_bytes
            || len
                > state
                    .budget
                    .total_bytes
                    .saturating_sub(state.stats.submitted_bytes)
            || state.stats.submitted_chunks >= state.budget.chunks
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "import cumulative budget exceeded",
            )
            .into());
        }
        // Charge attempted work before I/O. A failed write or a cache hit does not
        // give the caller an unlimited retry/copy budget.
        state.stats.submitted_bytes += len;
        state.stats.submitted_chunks += 1;
        state.stats.largest_chunk = state.stats.largest_chunk.max(len);
        self.imports.runs.insert(run.id, state.clone());
        #[cfg(feature = "memory-first-authoring")]
        if state.reference.is_some() {
            return self.stage_reference_blob(run, state, bytes, context).await;
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let blob = publisher.store_object_bounded(bytes, context).await?;
        if state.blobs.insert(blob, len).is_none() {
            state.stats.unique_bytes += len;
            state.stats.unique_chunks += 1;
        }
        self.write_import_manifest(&state, context).await?;
        self.imports.runs.insert(run.id, state);
        Ok(StagedBlob {
            run: run.id,
            blob,
            len,
        })
    }
    pub async fn seal_import(
        &mut self,
        run: &ImportRun,
        principal: &PrincipalContext,
        context: &OperationContext,
    ) -> Result<SealedImport, ProjectResourceSessionError> {
        let mut state = self.import_run(run, principal)?.clone();
        if state.phase != Phase::Staging {
            return Err(invalid("import cannot be sealed twice"));
        }
        context.check(0)?;
        self.validate_import_source(&state).await?;
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        #[cfg(feature = "memory-first-authoring")]
        let reference = state.reference.is_some();
        #[cfg(not(feature = "memory-first-authoring"))]
        let reference = false;
        if !reference {
            for (&blob, &len) in &state.blobs {
                publisher.object_bounded(blob, len, context).await?;
            }
        }
        self.validate_import_source(&state).await?;
        state.phase = Phase::Sealed;
        self.write_import_manifest(&state, context).await?;
        let blobs = state
            .blobs
            .iter()
            .map(|(&blob, &len)| StagedBlob {
                run: run.id,
                blob,
                len,
            })
            .collect();
        let stats = state.stats;
        self.imports.runs.insert(run.id, state);
        Ok(SealedImport {
            run: run.clone(),
            stats,
            blobs,
        })
    }
    /// Cancel invalidates staging and sealed handles. CAS objects and the manifest
    /// are retained conservatively; cancellation never removes published bytes.
    pub async fn cancel_import(
        &mut self,
        run: &ImportRun,
        principal: &PrincipalContext,
        context: &OperationContext,
    ) -> Result<(), ProjectResourceSessionError> {
        let mut state = self.import_run(run, principal)?.clone();
        if state.phase == Phase::Consumed {
            return Err(invalid("import seal was already consumed"));
        }
        state.phase = Phase::Cancelled;
        // Invalidate in memory even if storage is unavailable while recording cancellation.
        self.imports.runs.insert(run.id, state.clone());
        self.write_import_manifest(&state, context).await
    }
    /// Retire an unknown local import only when its complete original Head is
    /// still installed and every publication intent is settled. Output/path
    /// absence or a matching revision number alone is never proof.
    pub async fn retire_import_if_not_published(
        &mut self,
        run: &ImportRun,
        principal: &PrincipalContext,
        context: &OperationContext,
    ) -> Result<bool, ProjectResourceSessionError> {
        let mut state = self.import_run(run, principal)?.clone();
        context.check(0)?;
        // A consumed seal may already be AcceptedInSession while disk Head is
        // unchanged. Disk-only publication absence cannot retire that authority.
        if state.phase == Phase::Consumed {
            return Ok(false);
        }
        #[cfg(feature = "memory-first-authoring")]
        if state.reference.is_some() {
            self.validate_import_source(&state).await?;
            state.phase = Phase::Cancelled;
            self.imports.runs.insert(run.id, state.clone());
            self.write_import_manifest(&state, context).await?;
            return Ok(true);
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let Some((head, _, _)) = publisher.load_state().await? else {
            return Err(invalid("original import publication is absent"));
        };
        if Some(&head) != state.head.as_ref() || head.generation != self.revision.value() {
            return Ok(false);
        }
        // Validate settled state, then repeat the exact Head check before retiring
        // even a consumed seal. No published bytes, assets or history are removed.
        if publisher.head().await?.as_ref() != state.head.as_ref() {
            return Ok(false);
        }
        context.check(0)?;
        state.phase = Phase::Cancelled;
        self.imports.runs.insert(run.id, state.clone());
        self.write_import_manifest(&state, context).await?;
        Ok(true)
    }

    pub(super) async fn validate_import_seal(
        &self,
        seal: &SealedImport,
        principal: &PrincipalContext,
        context: &OperationContext,
    ) -> Result<(crate::publication::ProjectHead, BTreeMap<BlobId, u64>), ProjectResourceSessionError>
    {
        let state = self.import_run(&seal.run, principal)?;
        if state.phase != Phase::Sealed {
            return Err(invalid(
                "import seal was cancelled, consumed, or is not sealed",
            ));
        }
        self.validate_import_source(&state).await?;
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        context.check(0)?;
        #[cfg(feature = "memory-first-authoring")]
        let reference = state.reference.is_some();
        #[cfg(not(feature = "memory-first-authoring"))]
        let reference = false;
        if !reference {
            for (&blob, &len) in &state.blobs {
                publisher.object_bounded(blob, len, context).await?;
            }
        }
        self.validate_import_source(&state).await?;
        Ok((
            state.head.clone().ok_or_else(|| {
                invalid("Reference import requires the Reference reviewed producer")
            })?,
            state.blobs.clone(),
        ))
    }

    /// 仅在同一独占调用已验证seal且原作者安装已返回Accepted之后执行。
    /// 不再验权或I/O，避免已接受作者被后置失败伪报为未接受。
    pub(super) fn mark_accepted_import_consumed(&mut self, seal: &SealedImport) {
        self.imports
            .runs
            .get_mut(&seal.run.id)
            .expect("validated import remains under exclusive Session")
            .phase = Phase::Consumed;
    }

    pub(super) fn consume_import_seal(
        &mut self,
        seal: &SealedImport,
        principal: &PrincipalContext,
    ) -> Result<(), ProjectResourceSessionError> {
        let state = self.import_run(&seal.run, principal)?;
        if state.phase != Phase::Sealed {
            return Err(invalid("import seal was cancelled or already consumed"));
        }
        // The registry is the live authority. Durable manifests remain conservative roots,
        // never resumable authorization; publication/history own committed reachability.
        self.imports
            .runs
            .get_mut(&seal.run.id)
            .expect("validated run")
            .phase = Phase::Consumed;
        Ok(())
    }
}

#[cfg(feature = "memory-first-authoring")]
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    async fn begin_reference_import(
        &mut self,
        principal: &PrincipalContext,
        limits: ImportBudget,
        context: &OperationContext,
    ) -> Result<ImportRun, ProjectResourceSessionError> {
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| invalid("Reference import authority missing"))?;
        let cursor = self.edit_cursor();
        let mut budget = crate::reference_format::Budget::hot();
        let source = super::reference_import_source::ReferenceImportSource::capture(
            runtime,
            self.revision,
            cursor,
            self.state_epoch,
            self.review_allocation_epoch,
            self.entrypoint_policy_generation,
            &mut budget,
        )?;
        let observed = source.observe(&self.storage, &mut budget).await?;
        observed.validate(runtime)?;
        self.imports.runs.retain(|_, state| {
            !matches!(state.phase, Phase::Cancelled | Phase::Consumed)
                && state.reference.as_ref().is_some_and(|anchor| {
                    anchor.cursor == cursor && anchor.state_epoch == self.state_epoch
                })
        });
        self.imports
            .references
            .retain(|id, _| self.imports.runs.contains_key(id));
        if self.imports.runs.len() >= MAX_ACTIVE_RUNS {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "too many active imports",
            )
            .into());
        }
        let id = SystemIdGenerator.generate();
        let state = RunState {
            schema_version: 2,
            id,
            project: self.state.catalog.project_id,
            principal: principal.principal(),
            head: None,
            reference: Some(source.anchor().clone()),
            budget: limits,
            stats: ImportStats::default(),
            phase: Phase::Staging,
            blobs: BTreeMap::new(),
        };
        self.write_import_manifest(&state, context).await?;
        self.imports.references.insert(
            id,
            ReferenceRun {
                source,
                budget: std::sync::Mutex::new(budget),
                bytes: BTreeMap::new(),
            },
        );
        self.imports.runs.insert(id, state);
        Ok(ImportRun {
            binding: self.imports.binding.clone(),
            id,
        })
    }
    async fn stage_reference_blob(
        &mut self,
        run: &ImportRun,
        mut state: RunState,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<StagedBlob, ProjectResourceSessionError> {
        let stored = self
            .imports
            .references
            .get(&run.id)
            .ok_or_else(|| invalid("Reference import source missing"))?;
        let len = bytes.len() as u64;
        {
            let mut budget = stored
                .budget
                .lock()
                .map_err(|_| invalid("Reference import budget poisoned"))?;
            budget.work(
                len.checked_mul(2)
                    .ok_or_else(|| invalid("staged byte work overflow"))?,
            )?;
            budget.io(len)?;
            budget.stage(len)?;
            budget.resident(len)?;
        }
        let blob = BlobId::for_bytes(bytes);
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let actual = publisher
            .store_resource_object_bounded(bytes, context)
            .await?;
        if actual != blob {
            return Err(invalid("Reference staging digest mismatch"));
        }
        if state.blobs.insert(blob, len).is_none() {
            state.stats.unique_bytes += len;
            state.stats.unique_chunks += 1;
        }
        self.write_import_manifest(&state, context).await?;
        self.imports
            .references
            .get_mut(&run.id)
            .expect("same exclusive import")
            .bytes
            .entry(blob)
            .or_insert_with(|| Arc::from(bytes));
        self.imports.runs.insert(run.id, state);
        Ok(StagedBlob {
            run: run.id,
            blob,
            len,
        })
    }
    pub(super) async fn reference_import_material(
        &self,
        seal: &SealedImport,
        principal: &PrincipalContext,
        context: &OperationContext,
    ) -> Result<
        (
            super::reference_import_source::ReferenceImportSource,
            BTreeMap<BlobId, u64>,
            BTreeMap<BlobId, Arc<[u8]>>,
        ),
        ProjectResourceSessionError,
    > {
        context.check(0)?;
        let state = self.import_run(&seal.run, principal)?;
        if state.phase != Phase::Sealed || state.reference.is_none() {
            return Err(invalid("Reference import requires its original sealed run"));
        }
        self.validate_import_source(state).await?;
        let run = self
            .imports
            .references
            .get(&state.id)
            .ok_or_else(|| invalid("Reference import source missing"))?;
        if run.bytes.len() != state.blobs.len()
            || run
                .bytes
                .iter()
                .any(|(id, bytes)| state.blobs.get(id) != Some(&(bytes.len() as u64)))
        {
            return Err(invalid("Reference sealed bytes incomplete"));
        }
        Ok((run.source.clone(), state.blobs.clone(), run.bytes.clone()))
    }
}

/// 私有冷重建材料：没有 registry binding，不能向任何live Session授权或提交。
pub(super) struct ReplayImportMaterial {
    pub graph: crate::ImportCandidateGraph,
    pub staged: BTreeMap<BlobId, u64>,
    origin: ImportRunId,
}
impl ReplayImportMaterial {
    pub(super) fn new(staged: BTreeMap<BlobId, u64>, command: crate::ProjectCommandId) -> Self {
        let origin = cell_id::NamespacedIdGenerator::new(*command.as_raw())
            .derive("import-proof-data-only-origin");
        Self {
            graph: Default::default(),
            staged,
            origin,
        }
    }
    pub(super) fn blobs<'a>(
        &self,
        rows: impl Iterator<Item = (&'a String, BlobId, u64)>,
    ) -> Result<Vec<crate::ImportCandidateBlob>, ProjectCommandError> {
        rows.map(|(role, blob, len)| {
            if self.staged.get(&blob) != Some(&len) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "replay auxiliary source not declared",
                ));
            }
            Ok(crate::ImportCandidateBlob {
                role: role.clone(),
                blob: StagedBlob {
                    run: self.origin,
                    blob,
                    len,
                },
            })
        })
        .collect()
    }
}

impl ImportBlobSet for ReplayImportMaterial {
    fn contains(&self, blob: &StagedBlob) -> bool {
        blob.run == self.origin && self.staged.get(&blob.blob) == Some(&blob.len)
    }
}
