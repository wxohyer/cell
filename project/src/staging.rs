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
                crate::publication::readable_json_bytes(&stored)?,
            )
            .write(
                VirtualPath::new(StorageScheme::Project, ".cell/catalog.json")?,
                crate::publication::readable_json_bytes(&state.catalog)?,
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

/// Exact images published by this session, used to acknowledge only our own writes.
#[derive(Clone, Debug, Default)]
pub struct ProjectPublicationReceipt {
    pub paths: std::collections::BTreeMap<String, Option<BlobId>>,
    /// Exact Head storage image written by publication or observed while opening.
    /// `paths[HEAD]` remains the canonical semantic Head digest used by reads.
    pub head_storage_image: Option<BlobId>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ExternalPublicationInputs {
    pub expected: std::collections::BTreeMap<String, Option<BlobId>>,
    pub content: std::collections::BTreeMap<String, Option<Vec<u8>>>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn commit_resource_state<S: AsyncStorage>(
    storage: &S,
    before_revision: ProjectRevision,
    after_revision: ProjectRevision,
    before_state: &ProjectResourceState,
    after_state: &ProjectResourceState,
    new_objects: &std::collections::BTreeMap<BlobId, Vec<u8>>,
    staged_objects: &std::collections::BTreeMap<BlobId, u64>,
    external: Option<&ExternalPublicationInputs>,
    relation_objects: &std::collections::BTreeMap<BlobId, u64>,
) -> Result<ProjectPublicationReceipt, ProjectCommitError> {
    // Large data enters as validated CAS references. Primary descriptors stay small
    // and use the normal Content path; no staged payload is cloned into this plan.
    for (hash, len) in staged_objects {
        let mut referenced = false;
        for blob in after_state
            .catalog
            .revisions
            .values()
            .flat_map(|revision| &revision.blobs)
        {
            if blob.blob == *hash {
                if blob.len != *len {
                    return Err(ProjectCommitError::InvalidPlan(
                        "staged object must be a matching non-primary blob".into(),
                    ));
                }
                referenced |= blob.role != "content";
            }
        }
        if !referenced || new_objects.contains_key(hash) {
            return Err(ProjectCommitError::InvalidPlan(
                "unreferenced or duplicate staged object".into(),
            ));
        }
    }
    let mut plan = ProjectCommitPlan::new(before_revision.value(), after_revision.value());
    let mut sources = std::collections::BTreeMap::<VirtualPath, Option<Vec<u8>>>::new();
    let mut retained_objects =
        newly_referenced_objects(before_state, after_state, new_objects, staged_objects)?;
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
        if let Some(after_asset) = after_asset {
            let copy = after_state.working_copies.get(&asset);
            let changed = before_asset.is_none_or(|before| {
                before.path != after_asset.path
                    || before.current_revision != after_asset.current_revision
            }) || copy.is_some_and(|copy| {
                // A clean initial document is virtual until its first author edit or save:
                // there is no committed revision whose bytes should be materialized at
                // Content/<asset>. Migration may nevertheless persist that document in the
                // session state so the upgraded schema is visible immediately.
                !copy.dirty
                    && before_state
                        .working_copies
                        .get(&asset)
                        .is_some_and(|before| before.dirty || before.bytes != copy.bytes)
            });
            if changed {
                // Redo/restore can activate a retained revision without any new objects.
                // Verify its non-primary blocks before making that resource visible again.
                if let Some(revision_id) = after_asset.current_revision {
                    for blob in &after_state.catalog.revisions[&revision_id].blobs {
                        if blob.role == "content" || staged_objects.contains_key(&blob.blob) {
                            continue;
                        }
                        if let Some(bytes) = new_objects.get(&blob.blob) {
                            if bytes.len() as u64 != blob.len
                                || BlobId::for_bytes(bytes) != blob.blob
                            {
                                return Err(ProjectCommitError::InvalidPlan(
                                    "candidate blob hash or length mismatch".into(),
                                ));
                            }
                            continue;
                        }
                        if retained_objects
                            .insert(blob.blob, blob.len)
                            .is_some_and(|len| len != blob.len)
                        {
                            return Err(ProjectCommitError::InvalidPlan(
                                "inconsistent retained blob length".into(),
                            ));
                        }
                    }
                }
                // Content is the committed baseline, even when a dirty draft exists.
                let bytes = if let Some(revision) = after_asset.current_revision {
                    let revision = &after_state.catalog.revisions[&revision];
                    let blob = revision
                        .blobs
                        .iter()
                        .find(|blob| blob.role == "content")
                        .ok_or_else(|| {
                            ProjectCommitError::InvalidPlan(
                                "revision has no primary content".into(),
                            )
                        })?;
                    let bytes = if let Some(bytes) = new_objects.get(&blob.blob) {
                        bytes.clone()
                    } else if let Some(copy) =
                        copy.filter(|copy| BlobId::for_bytes(&copy.bytes) == blob.blob)
                    {
                        copy.bytes.as_ref().clone()
                    } else {
                        storage
                            .read_async(&object_path(blob.blob)?, &OperationContext::default())
                            .await?
                    };
                    if BlobId::for_bytes(&bytes) != blob.blob || bytes.len() as u64 != blob.len {
                        return Err(ProjectCommitError::InvalidPlan(
                            "primary content hash or length mismatch".into(),
                        ));
                    }
                    Some(bytes)
                } else {
                    copy.filter(|copy| !copy.dirty)
                        .map(|copy| copy.bytes.as_ref().clone())
                };
                if let Some(bytes) = bytes {
                    sources.insert(content_path(&after_asset.path)?, Some(bytes));
                }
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
            if !staged_objects.contains_key(&blob.blob)
                && db::BlobId::for_bytes(&copy.bytes) == blob.blob
            {
                sources.insert(object_path(blob.blob)?, Some(copy.bytes.as_ref().clone()));
            }
        }
    }
    let referenced = after_state
        .catalog
        .revisions
        .values()
        .flat_map(|revision| revision.blobs.iter().map(|blob| blob.blob))
        .collect::<BTreeSet<_>>();
    for (hash, bytes) in new_objects {
        if BlobId::for_bytes(bytes) != *hash || !referenced.contains(hash) {
            return Err(ProjectCommitError::InvalidPlan(
                "unreferenced or mismatched prepared object".into(),
            ));
        }
        sources.insert(object_path(*hash)?, Some(bytes.clone()));
    }
    if let Some(external) = external {
        for (path, bytes) in &external.content {
            let target = VirtualPath::new(StorageScheme::Project, path)?;
            if !target.path().starts_with("Content/") {
                return Err(ProjectCommitError::InvalidPlan(
                    "external target outside Content".into(),
                ));
            }
            sources.insert(target, bytes.clone());
        }
    }
    // Preserve every saved descriptor used by domain relationship validation, including
    // unchanged dependencies that `newly_referenced_objects` intentionally skips.
    let published_objects: BTreeSet<_> = if relation_objects.is_empty() {
        BTreeSet::new()
    } else {
        before_state
            .catalog
            .revisions
            .values()
            .flat_map(|revision| revision.blobs.iter().map(|blob| blob.blob))
            .collect()
    };
    for (&hash, &len) in relation_objects {
        let target = object_path(hash)?;
        if let Some(Some(bytes)) = sources.get(&target) {
            if bytes.len() as u64 != len || BlobId::for_bytes(bytes) != hash {
                return Err(ProjectCommitError::InvalidPlan(
                    "domain relation descriptor differs from publication bytes".into(),
                ));
            }
            if !published_objects.contains(&hash) {
                // The immutable write is itself guarded by the publication journal.
                continue;
            }
            // Do not repair an existing damaged object from a matching working copy: the
            // reviewed relation depended on its original immutable saved image.
            sources.remove(&target);
        }
        if staged_objects
            .get(&hash)
            .is_some_and(|stored_len| *stored_len == len)
        {
            continue;
        }
        if retained_objects
            .insert(hash, len)
            .is_some_and(|stored_len| stored_len != len)
        {
            return Err(ProjectCommitError::InvalidPlan(
                "inconsistent domain relation descriptor length".into(),
            ));
        }
    }
    let mut expectations = std::collections::BTreeMap::new();
    for path in sources
        .keys()
        .filter(|path| path.path().starts_with("Content/"))
    {
        let expected =
            if let Some(value) = external.and_then(|inputs| inputs.expected.get(path.path())) {
                *value
            } else {
                let relative = &path.path()["Content/".len()..];
                // An initial clean working copy without an AssetRevision is still
                // virtual: it has no committed Content image to protect yet.
                before_state
                    .catalog
                    .assets
                    .values()
                    .find(|asset| asset.path.as_str() == relative)
                    .and_then(|asset| {
                        asset
                            .current_revision
                            .and_then(|revision| before_state.catalog.revisions.get(&revision))
                            .and_then(|revision| {
                                revision.blobs.iter().find(|blob| blob.role == "content")
                            })
                            .map(|blob| blob.blob)
                    })
            };
        expectations.insert(path.clone(), expected);
    }
    for (path, bytes) in sources {
        plan = match bytes {
            Some(bytes) => plan.write(path, bytes),
            None => plan.remove(path),
        };
    }
    let publisher = crate::publication::ProjectPublisher::new(BorrowedStorage(storage));
    let (head, catalog, session) = publisher
        .load_state()
        .await?
        .ok_or_else(|| ProjectCommitError::InvalidPlan("managed Head missing".into()))?;
    if head.generation != before_revision.value()
        || serde_json::from_slice::<db::ResourceCatalog>(&catalog)? != before_state.catalog
        || !crate::managed::session_matches(&session, before_state, before_revision)?
    {
        return Err(ProjectCommitError::RecoveryRequired {
            path: crate::publication::PROJECT_HEAD_PATH.into(),
            message: "session differs from published Head".into(),
        });
    }
    let id = SystemIdGenerator.generate();
    let manifest = crate::history::settings::manifest_publication(
        storage,
        before_state,
        after_state,
        external,
    )
    .await?;
    let manifest_hash = manifest.as_ref().map(|(bytes, _)| BlobId::for_bytes(bytes));
    let prepared = publisher
        .prepare_checked_with_project_manifest(
            id,
            &head,
            after_revision.value(),
            &crate::publication::readable_json_bytes(&after_state.catalog)?,
            &crate::session_refs::persist_readable_for_epoch(
                storage,
                after_state,
                after_revision,
                head.schema_version,
            )
            .await?,
            &plan.mutations,
            &expectations,
            staged_objects,
            &retained_objects,
            manifest,
        )
        .await?;
    let head = publisher.publish(prepared).await?;
    let mut paths = plan
        .mutations
        .iter()
        .map(|mutation| {
            let hash = match mutation {
                StorageMutation::Write { bytes, .. } => Some(BlobId::for_bytes(bytes)),
                StorageMutation::Remove { .. } => None,
            };
            (mutation.path().path().to_owned(), hash)
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    if let Some(hash) = manifest_hash.or(after_state.catalog.project_manifest_hash) {
        paths.insert("project.json".into(), Some(hash));
    }
    for hash in staged_objects.keys() {
        paths.insert(object_path(*hash)?.path().to_owned(), Some(*hash));
    }
    paths.insert(
        crate::publication::PROJECT_HEAD_PATH.into(),
        Some(BlobId::for_bytes(&serde_json::to_vec(&head)?)),
    );
    Ok(ProjectPublicationReceipt {
        paths,
        head_storage_image: Some(BlobId::for_bytes(&crate::publication::head_storage_bytes(
            &head,
        )?)),
    })
}

fn content_path(path: &db::AssetPath) -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, format!("Content/{}", path.as_str()))
}

/// Exact versions newly made reachable by dependencies, including floating edges
/// whose target advanced. Historical pinned versions are independent of current.
pub(crate) fn newly_referenced_objects(
    before: &ProjectResourceState,
    after: &ProjectResourceState,
    new_objects: &std::collections::BTreeMap<BlobId, Vec<u8>>,
    staged: &std::collections::BTreeMap<BlobId, u64>,
) -> Result<std::collections::BTreeMap<BlobId, u64>, ProjectCommitError> {
    let effective = |state: &ProjectResourceState, edge: &db::DependencyEdge| {
        edge.pinned_revision.or_else(|| {
            state
                .catalog
                .assets
                .get(&edge.target)
                .and_then(|a| a.current_revision)
        })
    };
    let previous: BTreeSet<_> = before
        .catalog
        .dependencies
        .iter()
        .map(|edge| {
            (
                edge.source,
                edge.target,
                edge.role.as_str(),
                effective(before, edge),
            )
        })
        .collect();
    let mut retained = std::collections::BTreeMap::new();
    let mut visited = BTreeSet::new();
    for edge in &after.catalog.dependencies {
        let revision = effective(after, edge);
        if previous.contains(&(edge.source, edge.target, edge.role.as_str(), revision)) {
            continue;
        }
        let Some(revision) = revision else { continue };
        if !visited.insert((edge.target, revision)) {
            continue;
        }
        let revision = after
            .catalog
            .revisions
            .get(&revision)
            .filter(|r| r.asset_id == edge.target)
            .ok_or_else(|| {
                ProjectCommitError::InvalidPlan(
                    "referenced revision missing or has another owner".into(),
                )
            })?;
        for blob in &revision.blobs {
            // Existing single-document commits materialize a new primary object
            // from their working copy in this publication, without new_objects.
            if blob.role == "content"
                && !before.catalog.revisions.contains_key(&revision.id)
                && after
                    .working_copies
                    .get(&revision.asset_id)
                    .is_some_and(|copy| {
                        copy.bytes.len() as u64 == blob.len
                            && BlobId::for_bytes(&copy.bytes) == blob.blob
                    })
            {
                continue;
            }
            if let Some(bytes) = new_objects.get(&blob.blob) {
                if bytes.len() as u64 != blob.len || BlobId::for_bytes(bytes) != blob.blob {
                    return Err(ProjectCommitError::InvalidPlan(
                        "referenced candidate blob mismatch".into(),
                    ));
                }
                continue;
            }
            if let Some(len) = staged.get(&blob.blob) {
                if *len != blob.len {
                    return Err(ProjectCommitError::InvalidPlan(
                        "referenced staged blob length mismatch".into(),
                    ));
                }
                continue;
            }
            if retained
                .insert(blob.blob, blob.len)
                .is_some_and(|len| len != blob.len)
            {
                return Err(ProjectCommitError::InvalidPlan(
                    "referenced blob length disagreement".into(),
                ));
            }
            if retained.len() > 100_000 {
                return Err(ProjectCommitError::InvalidPlan(
                    "retained object dependency budget exceeded".into(),
                ));
            }
        }
    }
    Ok(retained)
}

fn object_path(blob: db::BlobId) -> Result<VirtualPath, StorageError> {
    crate::publication::resource_object_path(blob)
}

pub(crate) async fn initialize_resource_state<S: AsyncStorage>(
    storage: &S,
    revision: ProjectRevision,
    state: &ProjectResourceState,
) -> Result<(), ProjectCommitError> {
    crate::managed::initialize(storage, revision, state).await
}

pub(crate) async fn recover_resource_state<S: AsyncStorage>(
    storage: &S,
) -> Result<ProjectRecoveryReport, ProjectCommitError> {
    crate::managed::open_or_migrate(storage).await?;
    Ok(ProjectRecoveryReport::default())
}

pub(crate) struct BorrowedStorage<'a, S: ?Sized>(pub(crate) &'a S);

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
        self.require_legacy().await?;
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
        self.require_legacy().await?;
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
        self.require_legacy().await?;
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
        self.require_legacy().await?;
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
        self.require_legacy().await?;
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

    /// Only called on an isolated legacy copy by the format migrator.
    pub(crate) async fn recover_legacy_for_migration(&self) -> Result<(), ProjectCommitError> {
        let entries = match self.storage.list_async(&journal_root()?).await {
            Ok(entries) => entries,
            Err(StorageError::NotFound(_)) => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let mut manifests = Vec::new();
        for entry in entries {
            if !entry.is_directory {
                continue;
            }
            let raw = entry.path.path().rsplit('/').next().unwrap_or_default();
            let id = ProjectCommitId::from_raw(
                raw.parse::<CellId>()
                    .map_err(|error| ProjectCommitError::InvalidPlan(error.to_string()))?,
            );
            let manifest = match self.load_manifest(id).await {
                Ok(manifest) => manifest,
                Err(ProjectCommitError::Storage(StorageError::NotFound(_))) => continue,
                Err(error) => return Err(error),
            };
            if matches!(
                manifest.phase,
                ProjectCommitPhase::Reverting | ProjectCommitPhase::Reverted
            ) {
                return Err(ProjectCommitError::InvalidPlan(
                    "legacy reversal has ambiguous project generation; manual diagnosis required"
                        .into(),
                ));
            }
            let mut generation = manifest.after_generation;
            for mutation in &manifest.mutations {
                let target: VirtualPath = mutation.target.parse()?;
                if target.scheme() != StorageScheme::Project
                    || !(target.path().starts_with("Content/")
                        || target.path().starts_with(".cell/objects/")
                        || matches!(target.path(), ".cell/catalog.json" | RESOURCE_STATE_PATH))
                {
                    return Err(ProjectCommitError::InvalidPlan(
                        "legacy journal has an unexpected project target".into(),
                    ));
                }
                for value in [&mutation.before, &mutation.after].into_iter().flatten() {
                    self.load_staged_value(value).await?;
                }
                if target.path() == RESOURCE_STATE_PATH {
                    let value = mutation.after.as_ref().ok_or_else(|| {
                        ProjectCommitError::InvalidPlan(
                            "legacy journal removes session state".into(),
                        )
                    })?;
                    let json: serde_json::Value =
                        serde_json::from_slice(&self.load_staged_value(value).await?)?;
                    let revision = json["revision"].as_u64().ok_or_else(|| {
                        ProjectCommitError::InvalidPlan("legacy session generation missing".into())
                    })?;
                    // The old Desktop initializer used plan 0->1 with stored revision 0.
                    if revision == 0
                        && manifest.before_generation == 0
                        && manifest.after_generation == 1
                    {
                        generation = 0;
                    } else if revision != generation {
                        return Err(ProjectCommitError::InvalidPlan(
                            "legacy session and journal generations disagree".into(),
                        ));
                    }
                }
            }
            manifests.push((generation, manifest));
        }
        manifests.sort_by_key(|(generation, _)| *generation);
        let mut latest =
            std::collections::BTreeMap::<String, (Option<StoredValue>, Option<StoredValue>)>::new();
        let mut prior_generation = None;
        for (generation, manifest) in &manifests {
            if prior_generation
                .is_some_and(|prior| prior >= *generation || manifest.before_generation != prior)
            {
                return Err(ProjectCommitError::InvalidPlan(
                    "legacy journals fork or have an unprovable generation gap".into(),
                ));
            }
            if *generation != 0 && manifest.before_generation.checked_add(1) != Some(*generation) {
                return Err(ProjectCommitError::InvalidPlan(
                    "legacy generation must advance once".into(),
                ));
            }
            prior_generation = Some(*generation);
            for mutation in &manifest.mutations {
                if let Some((_, previous)) = latest.get(&mutation.target)
                    && previous.as_ref().map(|v| v.blob) != mutation.before.as_ref().map(|v| v.blob)
                {
                    return Err(ProjectCommitError::InvalidPlan(
                        "legacy target history is discontinuous".into(),
                    ));
                }
                latest.insert(
                    mutation.target.clone(),
                    (mutation.before.clone(), mutation.after.clone()),
                );
            }
        }
        // Validate all author files before reconstructing; never silently accept unknown bytes.
        for (target, (before, after)) in &latest {
            let target: VirtualPath = target.parse()?;
            let actual = match self
                .storage
                .read_async(&target, &OperationContext::default())
                .await
            {
                Ok(bytes) => Some(BlobId::for_bytes(&bytes)),
                Err(StorageError::NotFound(_)) => None,
                Err(error) => return Err(error.into()),
            };
            if actual != before.as_ref().map(|v| v.blob) && actual != after.as_ref().map(|v| v.blob)
            {
                return Err(ProjectCommitError::RecoveryRequired {
                    path: target.to_string(),
                    message: "legacy target has unknown external content".into(),
                });
            }
        }
        for (_, manifest) in manifests {
            self.apply_manifest(manifest, false).await?;
        }
        Ok(())
    }

    pub async fn phase(
        &self,
        id: ProjectCommitId,
    ) -> Result<ProjectCommitPhase, ProjectCommitError> {
        Ok(self.load_manifest(id).await?.phase)
    }

    async fn require_legacy(&self) -> Result<(), ProjectCommitError> {
        for reserved in [
            crate::publication::PROJECT_HEAD_PATH,
            ".cell/migrations/v2/intent.json",
        ] {
            match self
                .storage
                .metadata_async(&VirtualPath::new(StorageScheme::Project, reserved)?)
                .await
            {
                Ok(_) => {
                    return Err(ProjectCommitError::InvalidPlan(
                        "legacy staging cannot mutate a managed project".into(),
                    ));
                }
                Err(StorageError::NotFound(_)) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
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
    #[error("content precondition changed at {path}")]
    PreconditionConflict { path: String },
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
