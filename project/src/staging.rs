use std::collections::BTreeSet;

use cell_id::{CellId, IdGenerator, IdGeneratorExt, SystemIdGenerator};
use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageCapabilities, StorageError, StorageFuture,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::BlobId;
use serde::{Deserialize, Serialize};

use crate::{
    ProjectResourceState, ProjectRevision,
    history::{RESOURCE_STATE_PATH, RESOURCE_STATE_SCHEMA_VERSION, StoredProjectResourceState},
};

cell_id::define_id!(pub struct ProjectCommitId("projectcommit"));

const COMMIT_SCHEMA_VERSION: u32 = 1;
const JOURNAL_ROOT: &str = ".cell/journal/commits";
const MANIFEST_FILE: &str = "commit.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectCommitPlan {
    pub before_generation: u64,
    pub after_generation: u64,
    pub mutations: Vec<StorageMutation>,
}

impl ProjectCommitPlan {
    pub fn new(before_generation: u64, after_generation: u64) -> Self {
        Self {
            before_generation,
            after_generation,
            mutations: Vec::new(),
        }
    }

    pub fn write(mut self, path: VirtualPath, bytes: impl Into<Vec<u8>>) -> Self {
        self.mutations.push(StorageMutation::Write {
            path,
            bytes: bytes.into(),
        });
        self
    }

    pub fn remove(mut self, path: VirtualPath) -> Self {
        self.mutations.push(StorageMutation::Remove { path });
        self
    }

    pub fn for_resource_state(
        before_revision: ProjectRevision,
        after_revision: ProjectRevision,
        state: &ProjectResourceState,
    ) -> Result<Self, ProjectCommitError> {
        let stored = StoredProjectResourceState {
            schema_version: RESOURCE_STATE_SCHEMA_VERSION,
            revision: after_revision,
            state: state.clone(),
        };
        Ok(Self::new(before_revision.value(), after_revision.value())
            .write(
                VirtualPath::new(StorageScheme::Project, RESOURCE_STATE_PATH)?,
                serde_json::to_vec(&stored)?,
            )
            .write(
                VirtualPath::new(StorageScheme::Project, ".cell/catalog.json")?,
                serde_json::to_vec(&state.catalog)?,
            ))
    }

    fn validate(&self) -> Result<(), ProjectCommitError> {
        if self.after_generation <= self.before_generation {
            return Err(ProjectCommitError::InvalidPlan(
                "after generation must be greater than before generation".into(),
            ));
        }
        if self.mutations.is_empty() {
            return Err(ProjectCommitError::InvalidPlan(
                "commit plan requires at least one mutation".into(),
            ));
        }
        let mut targets = BTreeSet::new();
        for mutation in &self.mutations {
            let target = mutation.path();
            if target.scheme() != StorageScheme::Project || target.is_root() {
                return Err(ProjectCommitError::InvalidPlan(format!(
                    "commit target must be a non-root project path: {target}"
                )));
            }
            if target.path() == JOURNAL_ROOT
                || target
                    .path()
                    .strip_prefix(JOURNAL_ROOT)
                    .is_some_and(|suffix| suffix.starts_with('/'))
            {
                return Err(ProjectCommitError::InvalidPlan(format!(
                    "commit target cannot modify its own journal: {target}"
                )));
            }
            if !targets.insert(target.clone()) {
                return Err(ProjectCommitError::InvalidPlan(format!(
                    "duplicate commit target: {target}"
                )));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreparedProjectCommit {
    pub id: ProjectCommitId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectCommitPhase {
    Prepared,
    Applying,
    Applied,
    Reverting,
    Reverted,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectRecoveryReport {
    pub applied: Vec<ProjectCommitId>,
    pub reverted: Vec<ProjectCommitId>,
    pub unchanged: Vec<ProjectCommitId>,
}

pub struct ProjectStaging<S, G = SystemIdGenerator> {
    storage: S,
    ids: G,
}

pub(crate) async fn commit_resource_state<S: AsyncStorage>(
    storage: &S,
    before_revision: ProjectRevision,
    after_revision: ProjectRevision,
    before_state: &ProjectResourceState,
    after_state: &ProjectResourceState,
) -> Result<ProjectCommitId, ProjectCommitError> {
    let mut plan =
        ProjectCommitPlan::for_resource_state(before_revision, after_revision, after_state)?;
    let mut sources = std::collections::BTreeMap::<VirtualPath, Option<Vec<u8>>>::new();
    let assets = before_state
        .catalog
        .assets
        .keys()
        .chain(after_state.catalog.assets.keys())
        .copied()
        .collect::<BTreeSet<_>>();
    for asset in assets {
        let before_asset = before_state.catalog.assets.get(&asset);
        let after_asset = after_state.catalog.assets.get(&asset);
        if let Some(before_asset) = before_asset
            && after_asset.is_none_or(|after| after.path != before_asset.path)
        {
            sources.insert(content_path(&before_asset.path)?, None);
        }
        if let (Some(after_asset), Some(copy)) =
            (after_asset, after_state.working_copies.get(&asset))
            && !copy.dirty
        {
            let changed = before_asset.is_none_or(|before| before.path != after_asset.path)
                || before_state
                    .working_copies
                    .get(&asset)
                    .is_none_or(|before| before.dirty || before.bytes != copy.bytes);
            if changed {
                sources.insert(content_path(&after_asset.path)?, Some(copy.bytes.clone()));
            }
        }
    }
    for (revision_id, revision) in &after_state.catalog.revisions {
        if before_state.catalog.revisions.contains_key(revision_id) {
            continue;
        }
        let Some(copy) = after_state.working_copies.get(&revision.asset_id) else {
            continue;
        };
        for blob in &revision.blobs {
            if db::BlobId::for_bytes(&copy.bytes) == blob.blob {
                sources.insert(object_path(blob.blob)?, Some(copy.bytes.clone()));
            }
        }
    }
    for (path, bytes) in sources {
        plan = match bytes {
            Some(bytes) => plan.write(path, bytes),
            None => plan.remove(path),
        };
    }
    let mut staging = ProjectStaging::with_system_ids(BorrowedStorage(storage));
    let prepared = staging.prepare(plan).await?;
    // A durable manifest now exists. Even a read/validation failure must prevent
    // later commits until recovery has classified this transaction.
    staging
        .publish(prepared)
        .await
        .map_err(|error| ProjectCommitError::PublishIncomplete {
            id: prepared.id,
            message: error.to_string(),
        })?;
    Ok(prepared.id)
}

fn content_path(path: &db::AssetPath) -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, format!("Content/{}", path.as_str()))
}

fn object_path(blob: db::BlobId) -> Result<VirtualPath, StorageError> {
    let hash = blob.hex();
    VirtualPath::new(
        StorageScheme::Project,
        format!(".cell/objects/{}/{}", &hash[..2], hash),
    )
}

pub(crate) async fn initialize_resource_state<S: AsyncStorage>(
    storage: &S,
    revision: ProjectRevision,
    state: &ProjectResourceState,
) -> Result<(), ProjectCommitError> {
    let stored = StoredProjectResourceState {
        schema_version: RESOURCE_STATE_SCHEMA_VERSION,
        revision,
        state: state.clone(),
    };
    let mutations = vec![
        StorageMutation::Write {
            path: VirtualPath::new(StorageScheme::Project, RESOURCE_STATE_PATH)?,
            bytes: serde_json::to_vec(&stored)?,
        },
        StorageMutation::Write {
            path: VirtualPath::new(StorageScheme::Project, ".cell/catalog.json")?,
            bytes: serde_json::to_vec(&state.catalog)?,
        },
    ];
    let capabilities = storage.capabilities_async(StorageScheme::Project).await?;
    if capabilities.atomic_batch {
        storage
            .apply_batch_atomic_async(&mutations, &OperationContext::default())
            .await?;
    } else {
        let plan = ProjectCommitPlan::new(0, 1)
            .write(
                VirtualPath::new(StorageScheme::Project, RESOURCE_STATE_PATH)?,
                serde_json::to_vec(&stored)?,
            )
            .write(
                VirtualPath::new(StorageScheme::Project, ".cell/catalog.json")?,
                serde_json::to_vec(&state.catalog)?,
            );
        let mut staging = ProjectStaging::with_system_ids(BorrowedStorage(storage));
        let prepared = staging.prepare(plan).await?;
        staging.publish(prepared).await?;
    }
    Ok(())
}

pub(crate) async fn recover_resource_state<S: AsyncStorage>(
    storage: &S,
) -> Result<ProjectRecoveryReport, ProjectCommitError> {
    ProjectStaging::with_system_ids(BorrowedStorage(storage))
        .recover()
        .await
}

struct BorrowedStorage<'a, S: ?Sized>(&'a S);

impl<S: AsyncStorage + ?Sized> AsyncStorage for BorrowedStorage<'_, S> {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        self.0.capabilities_async(scheme)
    }

    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.0.read_async(path, context)
    }

    fn read_range_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.0.read_range_async(path, range, context)
    }

    fn write_atomic_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        bytes: &'a [u8],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.0.write_atomic_async(path, bytes, context)
    }

    fn apply_batch_atomic_async<'a>(
        &'a self,
        mutations: &'a [StorageMutation],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.0.apply_batch_atomic_async(mutations, context)
    }

    fn metadata_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        self.0.metadata_async(path)
    }

    fn list_async<'a>(
        &'a self,
        directory: &'a VirtualPath,
    ) -> StorageFuture<'a, Vec<StorageMetadata>> {
        self.0.list_async(directory)
    }

    fn copy_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.0.copy_async(source, destination, context)
    }

    fn move_path_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.0.move_path_async(source, destination, context)
    }

    fn remove_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        self.0.remove_async(path)
    }

    fn flush_async(&self, scheme: StorageScheme) -> StorageFuture<'_, ()> {
        self.0.flush_async(scheme)
    }
}

impl<S> ProjectStaging<S, SystemIdGenerator>
where
    S: AsyncStorage,
{
    pub fn with_system_ids(storage: S) -> Self {
        Self::new(storage, SystemIdGenerator)
    }
}

impl<S, G> ProjectStaging<S, G>
where
    S: AsyncStorage,
    G: IdGenerator,
{
    pub fn new(storage: S, ids: G) -> Self {
        Self { storage, ids }
    }

    pub fn storage(&self) -> &S {
        &self.storage
    }

    pub fn into_storage(self) -> S {
        self.storage
    }

    pub async fn prepare(
        &mut self,
        plan: ProjectCommitPlan,
    ) -> Result<PreparedProjectCommit, ProjectCommitError> {
        plan.validate()?;
        let id = self.ids.generate::<ProjectCommitId>();
        let context = OperationContext::default();
        let mut mutations = Vec::with_capacity(plan.mutations.len());
        for (index, mutation) in plan.mutations.into_iter().enumerate() {
            let target = mutation.path().clone();
            let before = match self.storage.read_async(&target, &context).await {
                Ok(bytes) => Some(self.stage_value(id, index, "before", &bytes).await?),
                Err(StorageError::NotFound(_)) => None,
                Err(error) => return Err(error.into()),
            };
            let after = match mutation {
                StorageMutation::Write { bytes, .. } => {
                    Some(self.stage_value(id, index, "after", &bytes).await?)
                }
                StorageMutation::Remove { .. } => None,
            };
            mutations.push(StagedMutation {
                target: target.to_string(),
                before,
                after,
            });
        }
        let manifest = StoredCommitManifest {
            schema_version: COMMIT_SCHEMA_VERSION,
            id,
            before_generation: plan.before_generation,
            after_generation: plan.after_generation,
            phase: ProjectCommitPhase::Prepared,
            mutations,
        };
        // Atomic replacement can report a flush error after the manifest became
        // visible. Treat that uncertainty as requiring recovery, not a clean abort.
        self.write_manifest(&manifest).await.map_err(|error| {
            ProjectCommitError::PublishIncomplete {
                id,
                message: error.to_string(),
            }
        })?;
        Ok(PreparedProjectCommit { id })
    }

    pub async fn publish(&self, prepared: PreparedProjectCommit) -> Result<(), ProjectCommitError> {
        let manifest = self.load_manifest(prepared.id).await?;
        match manifest.phase {
            ProjectCommitPhase::Applied => return Ok(()),
            ProjectCommitPhase::Prepared | ProjectCommitPhase::Applying => {}
            ProjectCommitPhase::Reverting | ProjectCommitPhase::Reverted => {
                return Err(ProjectCommitError::InvalidPhase {
                    id: prepared.id,
                    phase: manifest.phase,
                    operation: "publish",
                });
            }
        }
        self.apply_manifest(manifest, false).await
    }

    pub async fn revert(&self, id: ProjectCommitId) -> Result<(), ProjectCommitError> {
        let manifest = self.load_manifest(id).await?;
        match manifest.phase {
            ProjectCommitPhase::Reverted => return Ok(()),
            ProjectCommitPhase::Applied | ProjectCommitPhase::Reverting => {}
            ProjectCommitPhase::Prepared | ProjectCommitPhase::Applying => {
                return Err(ProjectCommitError::InvalidPhase {
                    id,
                    phase: manifest.phase,
                    operation: "revert",
                });
            }
        }
        self.apply_manifest(manifest, true).await
    }

    pub async fn reapply(&self, id: ProjectCommitId) -> Result<(), ProjectCommitError> {
        let manifest = self.load_manifest(id).await?;
        match manifest.phase {
            ProjectCommitPhase::Applied => return Ok(()),
            ProjectCommitPhase::Reverted => {}
            _ => {
                return Err(ProjectCommitError::InvalidPhase {
                    id,
                    phase: manifest.phase,
                    operation: "reapply",
                });
            }
        }
        self.apply_manifest(manifest, false).await
    }

    pub async fn recover(&self) -> Result<ProjectRecoveryReport, ProjectCommitError> {
        let root = journal_root()?;
        let entries = match self.storage.list_async(&root).await {
            Ok(entries) => entries,
            Err(StorageError::NotFound(_)) => return Ok(ProjectRecoveryReport::default()),
            Err(error) => return Err(error.into()),
        };
        let mut report = ProjectRecoveryReport::default();
        for entry in entries {
            if !entry.is_directory {
                continue;
            }
            let Some(id_text) = entry.path.path().rsplit('/').next() else {
                continue;
            };
            let id = id_text
                .parse::<CellId>()
                .map(ProjectCommitId::from_raw)
                .map_err(|error| ProjectCommitError::RecoveryRequired {
                    path: entry.path.to_string(),
                    message: error.to_string(),
                })?;
            let manifest = match self.load_manifest(id).await {
                Ok(manifest) => manifest,
                Err(ProjectCommitError::Storage(StorageError::NotFound(_))) => {
                    // Stage values written before the authoritative manifest are unreachable
                    // preparation garbage, not a partially published commit.
                    continue;
                }
                Err(error) => {
                    return Err(ProjectCommitError::RecoveryRequired {
                        path: entry.path.to_string(),
                        message: error.to_string(),
                    });
                }
            };
            match manifest.phase {
                ProjectCommitPhase::Prepared | ProjectCommitPhase::Applying => {
                    self.apply_manifest(manifest, false)
                        .await
                        .map_err(|error| ProjectCommitError::RecoveryRequired {
                            path: entry.path.to_string(),
                            message: error.to_string(),
                        })?;
                    report.applied.push(id);
                }
                ProjectCommitPhase::Reverting => {
                    self.apply_manifest(manifest, true).await.map_err(|error| {
                        ProjectCommitError::RecoveryRequired {
                            path: entry.path.to_string(),
                            message: error.to_string(),
                        }
                    })?;
                    report.reverted.push(id);
                }
                ProjectCommitPhase::Applied | ProjectCommitPhase::Reverted => {
                    report.unchanged.push(id);
                }
            }
        }
        Ok(report)
    }

    pub async fn phase(
        &self,
        id: ProjectCommitId,
    ) -> Result<ProjectCommitPhase, ProjectCommitError> {
        Ok(self.load_manifest(id).await?.phase)
    }

    async fn stage_value(
        &self,
        id: ProjectCommitId,
        index: usize,
        side: &str,
        bytes: &[u8],
    ) -> Result<StoredValue, ProjectCommitError> {
        let path = staged_value_path(id, side, index)?;
        self.storage
            .write_atomic_async(&path, bytes, &OperationContext::default())
            .await?;
        Ok(StoredValue {
            path: path.to_string(),
            blob: BlobId::for_bytes(bytes),
            len: bytes.len() as u64,
        })
    }

    async fn apply_manifest(
        &self,
        mut manifest: StoredCommitManifest,
        reverse: bool,
    ) -> Result<(), ProjectCommitError> {
        let in_progress = if reverse {
            ProjectCommitPhase::Reverting
        } else {
            ProjectCommitPhase::Applying
        };
        let completed = if reverse {
            ProjectCommitPhase::Reverted
        } else {
            ProjectCommitPhase::Applied
        };
        let capabilities = self
            .storage
            .capabilities_async(StorageScheme::Project)
            .await?;
        self.verify_staged_values(&manifest, reverse).await?;
        if capabilities.atomic_batch {
            let mut batch = self.storage_mutations(&manifest, reverse).await?;
            manifest.phase = completed;
            batch.push(StorageMutation::Write {
                path: manifest_path(manifest.id)?,
                bytes: serde_json::to_vec(&manifest)?,
            });
            self.storage
                .apply_batch_atomic_async(&batch, &OperationContext::default())
                .await
                .map_err(|error| ProjectCommitError::PublishIncomplete {
                    id: manifest.id,
                    message: error.to_string(),
                })?;
        } else {
            manifest.phase = in_progress;
            self.write_manifest(&manifest).await?;
            for mutation in self.storage_mutations(&manifest, reverse).await? {
                apply_storage_mutation(&self.storage, &mutation)
                    .await
                    .map_err(|error| ProjectCommitError::PublishIncomplete {
                        id: manifest.id,
                        message: error.to_string(),
                    })?;
            }
            self.storage.flush_async(StorageScheme::Project).await?;
            manifest.phase = completed;
            self.write_manifest(&manifest).await?;
        }
        Ok(())
    }

    async fn verify_staged_values(
        &self,
        manifest: &StoredCommitManifest,
        reverse: bool,
    ) -> Result<(), ProjectCommitError> {
        for mutation in &manifest.mutations {
            let value = if reverse {
                mutation.before.as_ref()
            } else {
                mutation.after.as_ref()
            };
            if let Some(value) = value {
                let _ = self.load_staged_value(value).await?;
            }
        }
        Ok(())
    }

    async fn storage_mutations(
        &self,
        manifest: &StoredCommitManifest,
        reverse: bool,
    ) -> Result<Vec<StorageMutation>, ProjectCommitError> {
        let mut mutations = Vec::with_capacity(manifest.mutations.len());
        for mutation in &manifest.mutations {
            let target = mutation.target.parse::<VirtualPath>()?;
            let value = if reverse {
                mutation.before.as_ref()
            } else {
                mutation.after.as_ref()
            };
            mutations.push(match value {
                Some(value) => StorageMutation::Write {
                    path: target,
                    bytes: self.load_staged_value(value).await?,
                },
                None => StorageMutation::Remove { path: target },
            });
        }
        Ok(mutations)
    }

    async fn load_staged_value(&self, value: &StoredValue) -> Result<Vec<u8>, ProjectCommitError> {
        let path = value.path.parse::<VirtualPath>()?;
        let bytes = self
            .storage
            .read_async(&path, &OperationContext::default())
            .await?;
        if bytes.len() as u64 != value.len || BlobId::for_bytes(&bytes) != value.blob {
            return Err(ProjectCommitError::CorruptStage {
                path: value.path.clone(),
            });
        }
        Ok(bytes)
    }

    async fn load_manifest(
        &self,
        id: ProjectCommitId,
    ) -> Result<StoredCommitManifest, ProjectCommitError> {
        let bytes = self
            .storage
            .read_async(&manifest_path(id)?, &OperationContext::default())
            .await?;
        let manifest: StoredCommitManifest = serde_json::from_slice(&bytes)?;
        if manifest.schema_version != COMMIT_SCHEMA_VERSION || manifest.id != id {
            return Err(ProjectCommitError::CorruptManifest { id });
        }
        Ok(manifest)
    }

    async fn write_manifest(
        &self,
        manifest: &StoredCommitManifest,
    ) -> Result<(), ProjectCommitError> {
        self.storage
            .write_atomic_async(
                &manifest_path(manifest.id)?,
                &serde_json::to_vec(manifest)?,
                &OperationContext::default(),
            )
            .await?;
        Ok(())
    }
}

async fn apply_storage_mutation<S: AsyncStorage>(
    storage: &S,
    mutation: &StorageMutation,
) -> Result<(), StorageError> {
    match mutation {
        StorageMutation::Write { path, bytes } => {
            storage
                .write_atomic_async(path, bytes, &OperationContext::default())
                .await
        }
        StorageMutation::Remove { path } => match storage.remove_async(path).await {
            Ok(()) | Err(StorageError::NotFound(_)) => Ok(()),
            Err(error) => Err(error),
        },
    }
}

fn journal_root() -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, JOURNAL_ROOT)
}

fn commit_root(id: ProjectCommitId) -> Result<VirtualPath, StorageError> {
    journal_root()?.join(id.as_raw().to_string())
}

fn manifest_path(id: ProjectCommitId) -> Result<VirtualPath, StorageError> {
    commit_root(id)?.join(MANIFEST_FILE)
}

fn staged_value_path(
    id: ProjectCommitId,
    side: &str,
    index: usize,
) -> Result<VirtualPath, StorageError> {
    commit_root(id)?.join(format!("{side}/{index:08}.bin"))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct StoredValue {
    path: String,
    blob: BlobId,
    len: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct StagedMutation {
    target: String,
    before: Option<StoredValue>,
    after: Option<StoredValue>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct StoredCommitManifest {
    schema_version: u32,
    id: ProjectCommitId,
    before_generation: u64,
    after_generation: u64,
    phase: ProjectCommitPhase,
    mutations: Vec<StagedMutation>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectCommitError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("invalid project commit plan: {0}")]
    InvalidPlan(String),
    #[error("project commit {id} is in phase {phase:?}; cannot {operation}")]
    InvalidPhase {
        id: ProjectCommitId,
        phase: ProjectCommitPhase,
        operation: &'static str,
    },
    #[error("project commit manifest is corrupt: {id}")]
    CorruptManifest { id: ProjectCommitId },
    #[error("staged project value is corrupt or incomplete: {path}")]
    CorruptStage { path: String },
    #[error("project commit {id} publication is incomplete: {message}")]
    PublishIncomplete {
        id: ProjectCommitId,
        message: String,
    },
    #[error("project recovery is required at {path}: {message}")]
    RecoveryRequired { path: String, message: String },
}
