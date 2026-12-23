use std::collections::BTreeSet;

use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
use cell_permission::{PolicySet, PrincipalId};
use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
use chrono::Utc;

use crate::{
    AssetId, AssetImport, AssetKind, AssetPath, AssetRecord, AssetRevision, AssetRevisionId,
    BlobId, BlobReference, CATALOG_SCHEMA_VERSION, ProjectCheckpoint, ProjectCheckpointId,
    ProjectId, ResourceCatalog, ResourceError,
};

const CATALOG_PATH: &str = "catalog.json";
const PRIMARY_BLOB_ROLE: &str = "content";

/// Storage-neutral project resource repository.
///
/// The catalog contains only resource metadata and immutable revision records. Payloads are
/// content-addressed separately, so opening a project never reads or decodes asset bodies.
pub struct ResourceRepository<S, G = SystemIdGenerator> {
    storage: S,
    ids: G,
    catalog: ResourceCatalog,
}

impl<S> ResourceRepository<S, SystemIdGenerator>
where
    S: AsyncStorage,
{
    pub async fn create_with_system_ids(
        storage: S,
        project_name: impl Into<String>,
    ) -> Result<Self, ResourceError> {
        Self::create(storage, SystemIdGenerator, project_name).await
    }

    pub async fn open_with_system_ids(storage: S) -> Result<Self, ResourceError> {
        Self::open(storage, SystemIdGenerator).await
    }
}

impl<S, G> ResourceRepository<S, G>
where
    S: AsyncStorage,
    G: IdGenerator,
{
    pub async fn create(
        storage: S,
        mut ids: G,
        project_name: impl Into<String>,
    ) -> Result<Self, ResourceError> {
        ensure_unmanaged_and_catalog_absent(&storage).await?;
        let catalog = ResourceCatalog::new(ids.generate::<ProjectId>(), project_name);
        let repository = Self {
            storage,
            ids,
            catalog,
        };
        repository
            .persist_catalog(&repository.catalog, &OperationContext::default())
            .await?;
        Ok(repository)
    }

    pub async fn open(storage: S, ids: G) -> Result<Self, ResourceError> {
        let bytes = match storage
            .read_async(
                &VirtualPath::new(StorageScheme::Project, "HEAD.json")?,
                &OperationContext::default(),
            )
            .await
        {
            Ok(head_bytes) => {
                // Strict current Head shape projection; the owning Project publisher
                // validates commit identity, ancestry and session semantics.
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Head {
                    schema_version: u32,
                    generation: u64,
                    commit_id: String,
                    parent_hash: Option<BlobId>,
                    catalog_hash: BlobId,
                    session_hash: BlobId,
                }
                let head: Head = serde_json::from_slice(&head_bytes)?;
                if head.schema_version != 1 {
                    return Err(ResourceError::InconsistentCatalog(
                        "unsupported publication Head schema version".into(),
                    ));
                }
                let _ = (
                    &head.generation,
                    &head.commit_id,
                    &head.parent_hash,
                    &head.session_hash,
                );
                let bytes = storage
                    .read_async(
                        &VirtualPath::new(
                            StorageScheme::Project,
                            format!("publication/objects/{}", head.catalog_hash.hex()),
                        )?,
                        &OperationContext::default().with_budget(64 * 1024 * 1024),
                    )
                    .await?;
                crate::publication_object_codec::decode(bytes, head.catalog_hash, 64 * 1024 * 1024)?
            }
            Err(StorageError::NotFound(_)) => {
                storage
                    .read_async(&catalog_path()?, &OperationContext::default())
                    .await?
            }
            Err(error) => return Err(error.into()),
        };
        let catalog: ResourceCatalog = serde_json::from_slice(&bytes)?;
        validate_catalog(&catalog)?;
        Ok(Self {
            storage,
            ids,
            catalog,
        })
    }

    pub fn catalog(&self) -> &ResourceCatalog {
        &self.catalog
    }

    pub fn storage(&self) -> &S {
        &self.storage
    }

    pub fn into_storage(self) -> S {
        self.storage
    }

    pub async fn create_asset(
        &mut self,
        kind: AssetKind,
        path: AssetPath,
        display_name: impl Into<String>,
    ) -> Result<AssetId, ResourceError> {
        ensure_unmanaged(&self.storage).await?;
        if self.catalog.asset_by_path(&path).is_some() {
            return Err(ResourceError::DuplicateAssetPath(path.as_str().to_owned()));
        }

        let id = self.ids.generate::<AssetId>();
        let now = Utc::now();
        let asset = AssetRecord {
            id,
            kind,
            path,
            display_name: display_name.into(),
            tags: BTreeSet::new(),
            current_revision: None,
            created_at: now,
            updated_at: now,
        };
        let mut next = self.catalog.clone();
        next.assets.insert(id, asset);
        next.updated_at = now;
        self.commit_catalog(next, &OperationContext::default())
            .await?;
        Ok(id)
    }

    pub async fn commit_revision(
        &mut self,
        asset_id: AssetId,
        bytes: &[u8],
        author: PrincipalId,
        message: impl Into<String>,
        context: &OperationContext,
    ) -> Result<AssetRevisionId, ResourceError> {
        ensure_unmanaged(&self.storage).await?;
        context.check(bytes.len() as u64)?;
        let parent = self
            .catalog
            .assets
            .get(&asset_id)
            .ok_or(ResourceError::AssetNotFound(asset_id))?
            .current_revision;
        let blob = BlobId::for_bytes(bytes);
        let object_path = blob_path(blob)?;

        match self.storage.metadata_async(&object_path).await {
            Ok(metadata) => {
                if metadata.is_directory || metadata.len != bytes.len() as u64 {
                    return Err(ResourceError::InconsistentCatalog(format!(
                        "content object {blob} has unexpected metadata"
                    )));
                }
            }
            Err(StorageError::NotFound(_)) => {
                self.storage
                    .write_atomic_async(&object_path, bytes, context)
                    .await?;
            }
            Err(error) => return Err(error.into()),
        }

        let revision_id = self.ids.generate::<AssetRevisionId>();
        let now = Utc::now();
        let revision = AssetRevision {
            id: revision_id,
            asset_id,
            parent,
            author,
            created_at: now,
            message: message.into(),
            blobs: vec![BlobReference {
                role: PRIMARY_BLOB_ROLE.to_owned(),
                blob,
                len: bytes.len() as u64,
            }],
        };

        let mut next = self.catalog.clone();
        next.revisions.insert(revision_id, revision);
        let asset = next
            .assets
            .get_mut(&asset_id)
            .expect("asset was validated before catalog clone");
        asset.current_revision = Some(revision_id);
        asset.updated_at = now;
        next.updated_at = now;
        self.commit_catalog(next, context).await?;
        Ok(revision_id)
    }

    /// Imports multiple new assets with one catalog publication.
    ///
    /// Content objects are written first and may remain unreachable if a later write fails. The
    /// catalog is atomically replaced only after every object is available, so readers observe
    /// either the catalog before the batch or the complete imported batch.
    pub async fn import_assets_atomically(
        &mut self,
        imports: Vec<AssetImport>,
        author: PrincipalId,
        context: &OperationContext,
    ) -> Result<Vec<(AssetId, AssetRevisionId)>, ResourceError> {
        ensure_unmanaged(&self.storage).await?;
        if imports.is_empty() {
            return Ok(Vec::new());
        }

        let mut asset_ids = self
            .catalog
            .assets
            .keys()
            .chain(self.catalog.retired_assets.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        let mut paths = self
            .catalog
            .assets
            .values()
            .map(|asset| asset.path.clone())
            .collect::<BTreeSet<_>>();
        for import in &imports {
            if !asset_ids.insert(import.id) {
                return Err(ResourceError::DuplicateAssetId(import.id));
            }
            if !paths.insert(import.path.clone()) {
                return Err(ResourceError::DuplicateAssetPath(
                    import.path.as_str().to_owned(),
                ));
            }
            context.check(import.bytes.len() as u64)?;
        }

        let mut blobs = Vec::with_capacity(imports.len());
        for import in &imports {
            let blob = BlobId::for_bytes(&import.bytes);
            let object_path = blob_path(blob)?;
            match self.storage.metadata_async(&object_path).await {
                Ok(metadata) => {
                    if metadata.is_directory || metadata.len != import.bytes.len() as u64 {
                        return Err(ResourceError::InconsistentCatalog(format!(
                            "content object {blob} has unexpected metadata"
                        )));
                    }
                }
                Err(StorageError::NotFound(_)) => {
                    self.storage
                        .write_atomic_async(&object_path, &import.bytes, context)
                        .await?;
                }
                Err(error) => return Err(error.into()),
            }
            blobs.push(blob);
        }

        let now = Utc::now();
        let mut next = self.catalog.clone();
        let mut imported = Vec::with_capacity(imports.len());
        for (import, blob) in imports.into_iter().zip(blobs) {
            let revision_id = self.ids.generate::<AssetRevisionId>();
            next.assets.insert(
                import.id,
                AssetRecord {
                    id: import.id,
                    kind: import.kind,
                    path: import.path,
                    display_name: import.display_name,
                    tags: import.tags,
                    current_revision: Some(revision_id),
                    created_at: now,
                    updated_at: now,
                },
            );
            next.revisions.insert(
                revision_id,
                AssetRevision {
                    id: revision_id,
                    asset_id: import.id,
                    parent: None,
                    author,
                    created_at: now,
                    message: import.message,
                    blobs: vec![BlobReference {
                        role: PRIMARY_BLOB_ROLE.to_owned(),
                        blob,
                        len: import.bytes.len() as u64,
                    }],
                },
            );
            imported.push((import.id, revision_id));
        }
        next.updated_at = now;
        self.commit_catalog(next, context).await?;
        Ok(imported)
    }

    pub async fn load_current(
        &self,
        asset_id: AssetId,
        context: &OperationContext,
    ) -> Result<Vec<u8>, ResourceError> {
        let revision_id = self
            .catalog
            .assets
            .get(&asset_id)
            .ok_or(ResourceError::AssetNotFound(asset_id))?
            .current_revision
            .ok_or(ResourceError::InconsistentCatalog(format!(
                "asset {asset_id} has no current revision"
            )))?;
        self.load_revision(revision_id, context).await
    }

    pub async fn load_revision(
        &self,
        revision_id: AssetRevisionId,
        context: &OperationContext,
    ) -> Result<Vec<u8>, ResourceError> {
        self.load_revision_blob(revision_id, PRIMARY_BLOB_ROLE, context)
            .await
            .map_err(|error| match error {
                ResourceError::BlobRoleNotFound { .. } => ResourceError::InconsistentCatalog(
                    format!("revision {revision_id} has no primary content"),
                ),
                other => other,
            })
    }

    /// Reads one declared blob without loading the other blobs of the revision.
    ///
    /// The declared length bounds the storage read even when the caller has no byte
    /// budget. Length, digest and cancellation are checked before returning bytes.
    /// A caller reading a resource graph must additionally own its aggregate budget.
    pub async fn load_revision_blob(
        &self,
        revision_id: AssetRevisionId,
        role: &str,
        context: &OperationContext,
    ) -> Result<Vec<u8>, ResourceError> {
        let revision = self
            .catalog
            .revisions
            .get(&revision_id)
            .ok_or(ResourceError::RevisionNotFound(revision_id))?;
        let reference = revision
            .blobs
            .iter()
            .find(|blob| blob.role == role)
            .ok_or_else(|| ResourceError::BlobRoleNotFound {
                revision: revision_id,
                role: role.to_owned(),
            })?;
        context.check(reference.len)?;
        let object_path = blob_path(reference.blob)?;
        let metadata = self.storage.metadata_async(&object_path).await?;
        if metadata.is_directory || metadata.len != reference.len {
            return Err(ResourceError::InconsistentCatalog(format!(
                "content object {} has unexpected metadata",
                reference.blob
            )));
        }
        // Keep the bound at the declared length if the object changes between the
        // metadata check and the actual read. Storage bounds the returned byte buffer
        // before allocation (IndexedDB may still load its single value in the browser).
        let bounded = context.clone().with_budget(reference.len);
        let bytes = self.storage.read_async(&object_path, &bounded).await?;
        bounded.check(bytes.len() as u64)?;
        if bytes.len() as u64 != reference.len || BlobId::for_bytes(&bytes) != reference.blob {
            return Err(ResourceError::InconsistentCatalog(format!(
                "content object {} failed length or hash validation",
                reference.blob
            )));
        }
        Ok(bytes)
    }

    pub async fn set_current_revision(
        &mut self,
        asset_id: AssetId,
        revision_id: AssetRevisionId,
    ) -> Result<(), ResourceError> {
        ensure_unmanaged(&self.storage).await?;
        let revision = self
            .catalog
            .revisions
            .get(&revision_id)
            .ok_or(ResourceError::RevisionNotFound(revision_id))?;
        if revision.asset_id != asset_id {
            return Err(ResourceError::RevisionAssetMismatch {
                asset: asset_id,
                revision: revision_id,
            });
        }
        if !self.catalog.assets.contains_key(&asset_id) {
            return Err(ResourceError::AssetNotFound(asset_id));
        }

        let now = Utc::now();
        let mut next = self.catalog.clone();
        let asset = next
            .assets
            .get_mut(&asset_id)
            .expect("asset was validated before catalog clone");
        asset.current_revision = Some(revision_id);
        asset.updated_at = now;
        next.updated_at = now;
        self.commit_catalog(next, &OperationContext::default())
            .await
    }

    pub async fn create_checkpoint(
        &mut self,
        author: PrincipalId,
        message: impl Into<String>,
    ) -> Result<ProjectCheckpointId, ResourceError> {
        ensure_unmanaged(&self.storage).await?;
        let id = self.ids.generate::<ProjectCheckpointId>();
        let now = Utc::now();
        let revisions = self
            .catalog
            .assets
            .iter()
            .filter_map(|(asset_id, asset)| {
                asset.current_revision.map(|revision| (*asset_id, revision))
            })
            .collect();
        let checkpoint = ProjectCheckpoint {
            id,
            created_at: now,
            author,
            message: message.into(),
            revisions,
        };
        let mut next = self.catalog.clone();
        next.checkpoints.insert(id, checkpoint);
        next.updated_at = now;
        self.commit_catalog(next, &OperationContext::default())
            .await?;
        Ok(id)
    }

    pub async fn replace_policies(&mut self, policies: PolicySet) -> Result<(), ResourceError> {
        ensure_unmanaged(&self.storage).await?;
        let mut next = self.catalog.clone();
        next.policies = policies;
        next.updated_at = Utc::now();
        self.commit_catalog(next, &OperationContext::default())
            .await
    }

    async fn commit_catalog(
        &mut self,
        next: ResourceCatalog,
        context: &OperationContext,
    ) -> Result<(), ResourceError> {
        validate_catalog(&next)?;
        self.persist_catalog(&next, context).await?;
        self.catalog = next;
        Ok(())
    }

    async fn persist_catalog(
        &self,
        catalog: &ResourceCatalog,
        context: &OperationContext,
    ) -> Result<(), ResourceError> {
        let mut bytes = serde_json::to_vec(catalog)?;
        bytes.push(b'\n');
        self.storage
            .write_atomic_async(&catalog_path()?, &bytes, context)
            .await?;
        Ok(())
    }
}

async fn ensure_unmanaged<S: AsyncStorage>(storage: &S) -> Result<(), ResourceError> {
    let head = VirtualPath::new(StorageScheme::Project, "HEAD.json")?;
    match storage.metadata_async(&head).await {
        Ok(_) => {
            return Err(ResourceError::InconsistentCatalog(
                "managed project writes require ProjectSession".into(),
            ));
        }
        Err(StorageError::NotFound(_)) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Creation must never replace an existing catalog with an empty one.
///
/// Any existing `catalog.json` — current schema, unsupported schema, or even
/// unreadable — blocks creation; callers must `open` the repository instead.
/// Checking metadata only also avoids reading an unbounded catalog body here.
/// Note this is a check-then-write sequence: the storage contract has no
/// exclusive-create operation, so concurrent creators are not serialized here.
async fn ensure_unmanaged_and_catalog_absent<S: AsyncStorage>(
    storage: &S,
) -> Result<(), ResourceError> {
    ensure_unmanaged(storage).await?;
    match storage.metadata_async(&catalog_path()?).await {
        Ok(_) => Err(ResourceError::InconsistentCatalog(
            "resource catalog already exists; open the repository instead of creating it".into(),
        )),
        Err(StorageError::NotFound(_)) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn catalog_path() -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, CATALOG_PATH)
}

fn blob_path(blob: BlobId) -> Result<VirtualPath, StorageError> {
    let hash = blob.hex();
    VirtualPath::new(
        StorageScheme::Project,
        format!("objects/{}/{}", &hash[..2], hash),
    )
}

/// Checks the same catalog invariants used when reopening a repository.
/// Callers preparing a transaction must validate its candidate before publishing.
pub fn validate_catalog(catalog: &ResourceCatalog) -> Result<(), ResourceError> {
    if let Some(metadata) = &catalog.project_metadata {
        metadata
            .validate()
            .map_err(ResourceError::InconsistentCatalog)?;
        crate::ProjectSettings {
            name: catalog.project_name.clone(),
            author: metadata.author.clone(),
            description: metadata.description.clone(),
            version: metadata.version.clone(),
            icon: metadata.icon.clone(),
            raytracing_enabled: metadata.raytracing_enabled,
            main: None,
        }
        .validate()
        .map_err(ResourceError::InconsistentCatalog)?;
    }
    if catalog.schema_version != CATALOG_SCHEMA_VERSION {
        return Err(ResourceError::UnsupportedSchema {
            expected: CATALOG_SCHEMA_VERSION,
            actual: catalog.schema_version,
        });
    }

    let inconsistent = |message: String| ResourceError::InconsistentCatalog(message);
    let mut paths = BTreeSet::new();
    for (asset_id, asset) in catalog.assets.iter().chain(&catalog.retired_assets) {
        if *asset_id != asset.id {
            return Err(inconsistent(format!(
                "asset key {asset_id} differs from identity {}",
                asset.id
            )));
        }
        AssetPath::new(asset.path.as_str())?;
        if catalog.assets.contains_key(asset_id) && catalog.retired_assets.contains_key(asset_id) {
            return Err(inconsistent(format!(
                "asset {asset_id} is both active and retired"
            )));
        }
        if catalog.assets.contains_key(asset_id) && !paths.insert(asset.path.clone()) {
            return Err(inconsistent(format!(
                "duplicate active path {}",
                asset.path.as_str()
            )));
        }
        if let Some(revision_id) = asset.current_revision {
            validate_revision_owner(catalog, *asset_id, revision_id)?;
        }
    }
    for (revision_id, revision) in &catalog.revisions {
        if *revision_id != revision.id {
            return Err(inconsistent(format!(
                "revision key {revision_id} differs from identity {}",
                revision.id
            )));
        }
        if !catalog.assets.contains_key(&revision.asset_id)
            && !catalog.retired_assets.contains_key(&revision.asset_id)
        {
            return Err(inconsistent(format!(
                "revision {revision_id} references missing asset {}",
                revision.asset_id
            )));
        }
        if let Some(parent) = revision.parent {
            validate_revision_owner(catalog, revision.asset_id, parent)?;
        }
        let mut roles = BTreeSet::new();
        if revision
            .blobs
            .iter()
            .any(|blob| blob.role.is_empty() || !roles.insert(&blob.role))
        {
            return Err(inconsistent(format!(
                "revision {revision_id} has empty or duplicate blob roles"
            )));
        }
    }
    // Each revision has at most one parent. Global coloring avoids rescanning completed chains.
    let mut complete = BTreeSet::new();
    for id in catalog.revisions.keys() {
        let mut visiting = BTreeSet::new();
        let mut next = Some(*id);
        while let Some(current) = next {
            if complete.contains(&current) {
                break;
            }
            if !visiting.insert(current) {
                return Err(inconsistent(format!(
                    "cyclic revision ancestry at {current}"
                )));
            }
            next = catalog.revisions[&current].parent;
        }
        complete.extend(visiting);
    }
    for (id, checkpoint) in &catalog.checkpoints {
        if id != &checkpoint.id {
            return Err(inconsistent(format!(
                "checkpoint key {id} differs from identity {}",
                checkpoint.id
            )));
        }
        for (asset, revision) in &checkpoint.revisions {
            validate_revision_owner(catalog, *asset, *revision)?;
        }
    }
    let mut edges = BTreeSet::new();
    for edge in &catalog.dependencies {
        if !catalog.assets.contains_key(&edge.source) || !catalog.assets.contains_key(&edge.target)
        {
            return Err(inconsistent(
                "active dependency references a missing or retired asset".into(),
            ));
        }
        if !edges.insert((edge.source, edge.target, edge.pinned_revision, &edge.role)) {
            return Err(inconsistent("duplicate dependency".into()));
        }
        if let Some(revision) = edge.pinned_revision {
            validate_revision_owner(catalog, edge.target, revision)?;
        }
    }

    Ok(())
}

fn validate_revision_owner(
    catalog: &ResourceCatalog,
    asset: AssetId,
    revision: AssetRevisionId,
) -> Result<(), ResourceError> {
    let record = catalog.revisions.get(&revision).ok_or_else(|| {
        ResourceError::InconsistentCatalog(format!(
            "asset {asset} references missing revision {revision}"
        ))
    })?;
    if record.asset_id != asset {
        return Err(ResourceError::RevisionAssetMismatch { asset, revision });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::{MemoryStorage, Storage};

    use super::*;

    fn principal(ids: &mut SequenceIdGenerator) -> PrincipalId {
        ids.generate()
    }

    async fn multi_blob_repository() -> (
        ResourceRepository<MemoryStorage, SequenceIdGenerator>,
        AssetRevisionId,
    ) {
        let mut repository = ResourceRepository::create(
            MemoryStorage::default(),
            SequenceIdGenerator::default(),
            "Multi-blob fixture",
        )
        .await
        .unwrap();
        let asset = repository
            .create_asset(
                AssetKind::Model,
                AssetPath::new("model.cellmodel").unwrap(),
                "Model",
            )
            .await
            .unwrap();
        let revision = repository
            .commit_revision(
                asset,
                b"model descriptor",
                SequenceIdGenerator::new(10_000).generate(),
                "fixture",
                &OperationContext::default(),
            )
            .await
            .unwrap();
        let mut catalog = repository.catalog.clone();
        for (role, bytes) in [
            ("mesh/positions/0", b"geometry payload".as_slice()),
            ("image/mip/0", b"texture payload".as_slice()),
        ] {
            let blob = BlobId::for_bytes(bytes);
            repository
                .storage
                .write_atomic(
                    &blob_path(blob).unwrap(),
                    bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            catalog
                .revisions
                .get_mut(&revision)
                .unwrap()
                .blobs
                .push(BlobReference {
                    role: role.into(),
                    blob,
                    len: bytes.len() as u64,
                });
        }
        repository
            .commit_catalog(catalog, &OperationContext::default())
            .await
            .unwrap();
        (repository, revision)
    }

    #[test]
    fn named_blobs_reopen_and_load_independently_of_other_roles() {
        pollster::block_on(async {
            let (repository, revision) = multi_blob_repository().await;
            let repository = ResourceRepository::open(
                repository.into_storage(),
                SequenceIdGenerator::new(20_000),
            )
            .await
            .unwrap();
            let missing = BlobId::for_bytes(b"texture payload");
            repository
                .storage
                .remove(&blob_path(missing).unwrap())
                .unwrap();
            let context = OperationContext::default();
            assert_eq!(
                repository.load_revision(revision, &context).await.unwrap(),
                b"model descriptor"
            );
            assert_eq!(
                repository
                    .load_revision_blob(revision, "mesh/positions/0", &context)
                    .await
                    .unwrap(),
                b"geometry payload"
            );
            assert!(matches!(
                repository
                    .load_revision_blob(revision, "image/mip/0", &context)
                    .await,
                Err(ResourceError::Storage(StorageError::NotFound(_)))
            ));
            assert!(
                matches!(repository.load_revision_blob(revision, "unknown", &context).await,
                Err(ResourceError::BlobRoleNotFound { revision: found, role }) if found == revision && role == "unknown")
            );
        });
    }

    #[test]
    fn named_blobs_reject_bad_metadata_and_same_length_corruption() {
        pollster::block_on(async {
            let (repository, revision) = multi_blob_repository().await;
            let path = blob_path(BlobId::for_bytes(b"geometry payload")).unwrap();
            let context = OperationContext::default();
            for damaged in [b"short".as_slice(), b"Geometry payload".as_slice()] {
                repository
                    .storage
                    .write_atomic(&path, damaged, &context)
                    .unwrap();
                assert!(matches!(
                    repository
                        .load_revision_blob(revision, "mesh/positions/0", &context)
                        .await,
                    Err(ResourceError::InconsistentCatalog(_))
                ));
            }
        });
    }

    #[test]
    fn named_blob_budget_and_cancellation_reject_before_storage_access() {
        pollster::block_on(async {
            let (repository, revision) = multi_blob_repository().await;
            repository
                .storage
                .remove(&blob_path(BlobId::for_bytes(b"geometry payload")).unwrap())
                .unwrap();
            // The missing object would return NotFound if the reader touched storage first.
            let limited = OperationContext::default().with_budget(4);
            assert!(matches!(
                repository
                    .load_revision_blob(revision, "mesh/positions/0", &limited)
                    .await,
                Err(ResourceError::Storage(StorageError::BudgetExceeded {
                    requested: 16,
                    budget: 4
                }))
            ));
            let cancelled = OperationContext::default();
            cancelled.cancellation.cancel();
            assert!(matches!(
                repository
                    .load_revision_blob(revision, "mesh/positions/0", &cancelled)
                    .await,
                Err(ResourceError::Storage(StorageError::Cancelled))
            ));
        });
    }

    #[test]
    fn multi_blob_catalog_rejects_duplicate_roles_without_publication() {
        pollster::block_on(async {
            let (mut repository, revision) = multi_blob_repository().await;
            let original = repository.catalog.clone();
            let mut duplicate = original.clone();
            let record = duplicate.revisions.get_mut(&revision).unwrap();
            record.blobs.push(record.blobs[1].clone());
            assert!(
                repository
                    .commit_catalog(duplicate, &OperationContext::default())
                    .await
                    .is_err()
            );
            assert_eq!(repository.catalog, original);
            let reopened = ResourceRepository::open(
                repository.into_storage(),
                SequenceIdGenerator::new(20_000),
            )
            .await
            .unwrap();
            assert_eq!(reopened.catalog, original);
        });
    }

    #[test]
    fn managed_head_blocks_cached_raw_writers_before_writing_objects() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(99_000);
            let author = ids.generate();
            let mut repository = ResourceRepository::create(
                MemoryStorage::default(),
                SequenceIdGenerator::default(),
                "Managed",
            )
            .await
            .unwrap();
            let asset = repository
                .create_asset(
                    AssetKind::Binary,
                    AssetPath::new("test.bin").unwrap(),
                    "test",
                )
                .await
                .unwrap();
            let bytes = serde_json::to_vec(repository.catalog()).unwrap();
            let hash = BlobId::for_bytes(&bytes);
            let head = serde_json::json!({"schema_version":1,"generation":0,"commit_id":"commit","parent_hash":null,"catalog_hash":hash,"session_hash":hash});
            repository
                .storage()
                .write_atomic(
                    &VirtualPath::new(
                        StorageScheme::Project,
                        format!("publication/objects/{}", hash.hex()),
                    )
                    .unwrap(),
                    &bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            repository
                .storage()
                .write_atomic(
                    &VirtualPath::new(StorageScheme::Project, "HEAD.json").unwrap(),
                    &serde_json::to_vec(&head).unwrap(),
                    &OperationContext::default(),
                )
                .unwrap();
            assert!(
                repository
                    .commit_revision(
                        asset,
                        b"must not write",
                        author,
                        "blocked",
                        &OperationContext::default()
                    )
                    .await
                    .is_err()
            );
            assert!(
                repository
                    .storage()
                    .metadata(&blob_path(BlobId::for_bytes(b"must not write")).unwrap())
                    .is_err()
            );
            assert!(
                repository
                    .create_asset(
                        AssetKind::Binary,
                        AssetPath::new("other.bin").unwrap(),
                        "other"
                    )
                    .await
                    .is_err()
            );
            assert!(
                repository
                    .create_checkpoint(author, "blocked")
                    .await
                    .is_err()
            );
            assert!(
                repository
                    .replace_policies(Default::default())
                    .await
                    .is_err()
            );
            let storage = repository.into_storage();
            let opened = ResourceRepository::open(storage, SequenceIdGenerator::default())
                .await
                .unwrap();
            assert!(opened.catalog().assets.contains_key(&asset));
            assert!(
                ResourceRepository::create(
                    opened.into_storage(),
                    SequenceIdGenerator::default(),
                    "overwrite"
                )
                .await
                .is_err()
            );
        });
    }

    /// Shared handle so a test can inspect storage after a failed `create`
    /// consumes its argument.
    #[derive(Clone)]
    struct SharedMemoryStorage(std::sync::Arc<MemoryStorage>);

    impl Storage for SharedMemoryStorage {
        fn capabilities(
            &self,
            scheme: StorageScheme,
        ) -> Result<cell_storage::StorageCapabilities, StorageError> {
            self.0.capabilities(scheme)
        }
        fn read(
            &self,
            path: &VirtualPath,
            context: &OperationContext,
        ) -> Result<Vec<u8>, StorageError> {
            self.0.read(path, context)
        }
        fn read_range(
            &self,
            path: &VirtualPath,
            range: cell_storage::ByteRange,
            context: &OperationContext,
        ) -> Result<Vec<u8>, StorageError> {
            self.0.read_range(path, range, context)
        }
        fn write_atomic(
            &self,
            path: &VirtualPath,
            bytes: &[u8],
            context: &OperationContext,
        ) -> Result<(), StorageError> {
            self.0.write_atomic(path, bytes, context)
        }
        fn metadata(
            &self,
            path: &VirtualPath,
        ) -> Result<cell_storage::StorageMetadata, StorageError> {
            self.0.metadata(path)
        }
        fn list(
            &self,
            directory: &VirtualPath,
        ) -> Result<Vec<cell_storage::StorageMetadata>, StorageError> {
            self.0.list(directory)
        }
        fn copy(
            &self,
            source: &VirtualPath,
            destination: &VirtualPath,
            context: &OperationContext,
        ) -> Result<(), StorageError> {
            self.0.copy(source, destination, context)
        }
        fn move_path(
            &self,
            source: &VirtualPath,
            destination: &VirtualPath,
            context: &OperationContext,
        ) -> Result<(), StorageError> {
            self.0.move_path(source, destination, context)
        }
        fn remove(&self, path: &VirtualPath) -> Result<(), StorageError> {
            self.0.remove(path)
        }
        fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
            self.0.flush(scheme)
        }
    }

    #[test]
    fn create_refuses_to_overwrite_existing_catalog() {
        pollster::block_on(async {
            let storage = SharedMemoryStorage(std::sync::Arc::new(MemoryStorage::default()));
            let mut author_ids = SequenceIdGenerator::new(10_000);
            let author = principal(&mut author_ids);
            let mut repository = ResourceRepository::create(
                storage.clone(),
                SequenceIdGenerator::default(),
                "Course",
            )
            .await
            .unwrap();
            let asset = repository
                .create_asset(
                    AssetKind::Binary,
                    AssetPath::new("files/a.bin").unwrap(),
                    "A",
                )
                .await
                .unwrap();
            repository
                .commit_revision(
                    asset,
                    b"precious bytes",
                    author,
                    "initial",
                    &OperationContext::default(),
                )
                .await
                .unwrap();
            let original_catalog = repository.catalog().clone();
            let original_bytes = storage
                .read(&catalog_path().unwrap(), &OperationContext::default())
                .unwrap();
            drop(repository);

            // Regression: creation over an existing catalog used to persist a
            // fresh empty catalog, silently discarding every asset/revision.
            let result = ResourceRepository::create(
                storage.clone(),
                SequenceIdGenerator::new(50_000),
                "Overwrite attempt",
            )
            .await;
            assert!(matches!(result, Err(ResourceError::InconsistentCatalog(_))));

            assert_eq!(
                storage
                    .read(&catalog_path().unwrap(), &OperationContext::default())
                    .unwrap(),
                original_bytes
            );
            let reopened = ResourceRepository::open(storage, SequenceIdGenerator::new(60_000))
                .await
                .unwrap();
            assert_eq!(reopened.catalog(), &original_catalog);
            assert_eq!(
                reopened
                    .load_current(asset, &OperationContext::default())
                    .await
                    .unwrap(),
                b"precious bytes"
            );
        });
    }

    #[test]
    fn catalog_validates_retirement_history_cycles_paths_and_checkpoint_ownership() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(20_000);
            let author = ids.generate();
            let mut repository = ResourceRepository::create(
                MemoryStorage::default(),
                SequenceIdGenerator::default(),
                "Integrity",
            )
            .await
            .unwrap();
            let a = repository
                .create_asset(AssetKind::Binary, AssetPath::new("a.bin").unwrap(), "a")
                .await
                .unwrap();
            let b = repository
                .create_asset(AssetKind::Binary, AssetPath::new("b.bin").unwrap(), "b")
                .await
                .unwrap();
            let a_rev = repository
                .commit_revision(a, b"a", author, "a", &OperationContext::default())
                .await
                .unwrap();
            let b_rev = repository
                .commit_revision(b, b"b", author, "b", &OperationContext::default())
                .await
                .unwrap();
            let original = repository.catalog().clone();
            let mut retired = original.clone();
            retired
                .retired_assets
                .insert(a, retired.assets.remove(&a).unwrap());
            validate_catalog(&retired).unwrap();
            retired.assets.get_mut(&b).unwrap().path = retired.retired_assets[&a].path.clone();
            validate_catalog(&retired).unwrap(); // Retired names are available to new resources.
            retired.assets.insert(a, retired.retired_assets[&a].clone());
            assert!(validate_catalog(&retired).is_err());
            let mut cyclic = original.clone();
            cyclic.revisions.get_mut(&a_rev).unwrap().parent = Some(a_rev);
            assert!(validate_catalog(&cyclic).is_err());
            let mut checkpoint = original.clone();
            let checkpoint_id = ids.generate();
            checkpoint.checkpoints.insert(
                checkpoint_id,
                ProjectCheckpoint {
                    id: checkpoint_id,
                    created_at: Utc::now(),
                    author,
                    message: "wrong owner".into(),
                    revisions: [(a, b_rev)].into(),
                },
            );
            assert!(validate_catalog(&checkpoint).is_err());
            assert!(serde_json::from_str::<AssetPath>(r#""../outside""#).is_err());
            assert!(serde_json::from_str::<AssetPath>(r#""C:outside""#).is_err());
        });
    }

    #[test]
    fn revisions_are_incremental_deduplicated_and_rollbackable() {
        pollster::block_on(async {
            let storage = MemoryStorage::default();
            let mut author_ids = SequenceIdGenerator::new(10_000);
            let author = principal(&mut author_ids);
            let mut repository =
                ResourceRepository::create(storage, SequenceIdGenerator::default(), "Course")
                    .await
                    .unwrap();
            let asset = repository
                .create_asset(
                    AssetKind::Blueprint,
                    AssetPath::new("lessons/intro.bp").unwrap(),
                    "Intro",
                )
                .await
                .unwrap();

            let first = repository
                .commit_revision(
                    asset,
                    b"version one",
                    author,
                    "initial",
                    &OperationContext::default(),
                )
                .await
                .unwrap();
            let second = repository
                .commit_revision(
                    asset,
                    b"version two",
                    author,
                    "edit",
                    &OperationContext::default(),
                )
                .await
                .unwrap();
            let duplicate_content = repository
                .commit_revision(
                    asset,
                    b"version two",
                    author,
                    "metadata-only revision",
                    &OperationContext::default(),
                )
                .await
                .unwrap();

            assert_ne!(first, second);
            assert_ne!(second, duplicate_content);
            assert_eq!(repository.catalog().revisions.len(), 3);
            let object_root = VirtualPath::new(StorageScheme::Project, "objects").unwrap();
            let prefix_count = repository
                .storage()
                .list(&object_root)
                .unwrap()
                .into_iter()
                .map(|prefix| repository.storage().list(&prefix.path).unwrap().len())
                .sum::<usize>();
            assert_eq!(prefix_count, 2);

            repository.set_current_revision(asset, first).await.unwrap();
            assert_eq!(
                repository
                    .load_current(asset, &OperationContext::default())
                    .await
                    .unwrap(),
                b"version one"
            );
        });
    }

    #[test]
    fn opening_reads_metadata_without_loading_asset_bodies() {
        pollster::block_on(async {
            let storage = MemoryStorage::default();
            let mut author_ids = SequenceIdGenerator::new(10_000);
            let author = principal(&mut author_ids);
            let mut repository =
                ResourceRepository::create(storage, SequenceIdGenerator::default(), "Course")
                    .await
                    .unwrap();
            let asset = repository
                .create_asset(
                    AssetKind::Image,
                    AssetPath::new("images/cover.png").unwrap(),
                    "Cover",
                )
                .await
                .unwrap();
            let revision = repository
                .commit_revision(
                    asset,
                    b"image-body",
                    author,
                    "import",
                    &OperationContext::default(),
                )
                .await
                .unwrap();
            let blob = repository.catalog().revisions[&revision].blobs[0].blob;
            let storage = repository.into_storage();
            storage.remove(&blob_path(blob).unwrap()).unwrap();

            let reopened = ResourceRepository::open(storage, SequenceIdGenerator::new(50_000))
                .await
                .unwrap();
            assert_eq!(reopened.catalog().assets.len(), 1);
            assert!(matches!(
                reopened
                    .load_current(asset, &OperationContext::default())
                    .await,
                Err(ResourceError::Storage(StorageError::NotFound(_)))
            ));
        });
    }

    #[test]
    fn failed_catalog_write_does_not_publish_in_memory_revision() {
        pollster::block_on(async {
            let storage = MemoryStorage::default();
            let mut author_ids = SequenceIdGenerator::new(10_000);
            let author = principal(&mut author_ids);
            let mut repository =
                ResourceRepository::create(storage, SequenceIdGenerator::default(), "Course")
                    .await
                    .unwrap();
            let asset = repository
                .create_asset(
                    AssetKind::Binary,
                    AssetPath::new("files/a.bin").unwrap(),
                    "A",
                )
                .await
                .unwrap();
            let first = repository
                .commit_revision(
                    asset,
                    b"same bytes",
                    author,
                    "first",
                    &OperationContext::default(),
                )
                .await
                .unwrap();

            repository.storage().inject_next_write_failure();
            assert!(
                repository
                    .commit_revision(
                        asset,
                        b"same bytes",
                        author,
                        "must fail",
                        &OperationContext::default(),
                    )
                    .await
                    .is_err()
            );
            assert_eq!(repository.catalog().revisions.len(), 1);
            assert_eq!(
                repository.catalog().assets[&asset].current_revision,
                Some(first)
            );

            let reopened = ResourceRepository::open(
                repository.into_storage(),
                SequenceIdGenerator::new(50_000),
            )
            .await
            .unwrap();
            assert_eq!(reopened.catalog().revisions.len(), 1);
            assert_eq!(
                reopened.catalog().assets[&asset].current_revision,
                Some(first)
            );
        });
    }

    #[test]
    fn failed_atomic_import_does_not_publish_any_asset() {
        pollster::block_on(async {
            let storage = MemoryStorage::default();
            let mut repository =
                ResourceRepository::create(storage, SequenceIdGenerator::default(), "Course")
                    .await
                    .unwrap();
            let mut external_ids = SequenceIdGenerator::new(20_000);
            let author = principal(&mut external_ids);
            let asset = external_ids.generate();
            let bytes = b"prewritten import object".to_vec();
            let blob = BlobId::for_bytes(&bytes);
            repository
                .storage()
                .insert_read_only(blob_path(blob).unwrap(), bytes.clone())
                .unwrap();
            repository.storage().inject_next_write_failure();

            let result = repository
                .import_assets_atomically(
                    vec![AssetImport {
                        id: asset,
                        kind: AssetKind::Binary,
                        path: AssetPath::new("imports/file.bin").unwrap(),
                        display_name: "File".to_owned(),
                        tags: BTreeSet::new(),
                        message: "Import".to_owned(),
                        bytes,
                    }],
                    author,
                    &OperationContext::default(),
                )
                .await;

            assert!(matches!(
                result,
                Err(ResourceError::Storage(StorageError::InjectedFailure(_)))
            ));
            assert!(repository.catalog().assets.is_empty());
            let reopened = ResourceRepository::open(
                repository.into_storage(),
                SequenceIdGenerator::new(50_000),
            )
            .await
            .unwrap();
            assert!(reopened.catalog().assets.is_empty());
        });
    }
}
