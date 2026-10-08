use std::collections::BTreeSet;

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageCapabilities, StorageError, StorageFuture,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::BlobId;

use crate::{ProjectResourceState, ProjectRevision};

cell_id::define_id!(pub struct ProjectCommitId("projectcommit"));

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
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectRecoveryReport {
    pub applied: Vec<ProjectCommitId>,
    pub reverted: Vec<ProjectCommitId>,
    pub unchanged: Vec<ProjectCommitId>,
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
    commit_resource_state_with_session(
        storage,
        before_revision,
        after_revision,
        before_state,
        after_state,
        new_objects,
        staged_objects,
        external,
        relation_objects,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn commit_resource_state_with_session<S: AsyncStorage>(
    storage: &S,
    before_revision: ProjectRevision,
    after_revision: ProjectRevision,
    before_state: &ProjectResourceState,
    after_state: &ProjectResourceState,
    new_objects: &std::collections::BTreeMap<BlobId, Vec<u8>>,
    staged_objects: &std::collections::BTreeMap<BlobId, u64>,
    external: Option<&ExternalPublicationInputs>,
    relation_objects: &std::collections::BTreeMap<BlobId, u64>,
    retained_session: Option<&[u8]>,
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
                // Content/<asset>. A changed clean working copy still needs materializing
                // when a save or history transition changes its accepted bytes.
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
                // Undo of a first save has no committed Content baseline. Its
                // accepted dirty body remains in Session, while the saved-only
                // mirror must become absent so Redo sees the same precondition.
                sources.insert(content_path(&after_asset.path)?, bytes);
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
    let session_image = match retained_session {
        Some(bytes) => bytes.to_vec(),
        None => crate::session_refs::persist_readable(storage, after_state, after_revision).await?,
    };
    let prepared = publisher
        .prepare_checked_with_project_manifest(
            id,
            &head,
            after_revision.value(),
            &crate::publication::readable_json_bytes(&after_state.catalog)?,
            &session_image,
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
    crate::managed::recover(storage).await?;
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
    #[error("project commit {id} publication is incomplete: {message}")]
    PublishIncomplete {
        id: ProjectCommitId,
        message: String,
    },
    #[error("project recovery is required at {path}: {message}")]
    RecoveryRequired { path: String, message: String },
}
