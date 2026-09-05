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
        let bytes = storage
            .read_async(&catalog_path()?, &OperationContext::default())
            .await?;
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
        if imports.is_empty() {
            return Ok(Vec::new());
        }

        let mut asset_ids = self.catalog.assets.keys().copied().collect::<BTreeSet<_>>();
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
        let revision = self
            .catalog
            .revisions
            .get(&revision_id)
            .ok_or(ResourceError::RevisionNotFound(revision_id))?;
        let primary = revision
            .blobs
            .iter()
            .find(|blob| blob.role == PRIMARY_BLOB_ROLE)
            .ok_or_else(|| {
                ResourceError::InconsistentCatalog(format!(
                    "revision {revision_id} has no primary content"
                ))
            })?;
        let bytes = self
            .storage
            .read_async(&blob_path(primary.blob)?, context)
            .await?;
        if bytes.len() as u64 != primary.len || BlobId::for_bytes(&bytes) != primary.blob {
            return Err(ResourceError::InconsistentCatalog(format!(
                "content object {} failed length or hash validation",
                primary.blob
            )));
        }
        Ok(bytes)
    }

    pub async fn set_current_revision(
        &mut self,
        asset_id: AssetId,
        revision_id: AssetRevisionId,
    ) -> Result<(), ResourceError> {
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
        let bytes = serde_json::to_vec(catalog)?;
        self.storage
            .write_atomic_async(&catalog_path()?, &bytes, context)
            .await?;
        Ok(())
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
    if catalog.schema_version != CATALOG_SCHEMA_VERSION {
        return Err(ResourceError::UnsupportedSchema {
            expected: CATALOG_SCHEMA_VERSION,
            actual: catalog.schema_version,
        });
    }

    let mut paths = BTreeSet::new();
    for (asset_id, asset) in &catalog.assets {
        if *asset_id != asset.id {
            return Err(ResourceError::InconsistentCatalog(format!(
                "asset map key {asset_id} differs from record id {}",
                asset.id
            )));
        }
        if !paths.insert(asset.path.clone()) {
            return Err(ResourceError::InconsistentCatalog(format!(
                "duplicate asset path {}",
                asset.path.as_str()
            )));
        }
        if let Some(revision_id) = asset.current_revision {
            let revision = catalog.revisions.get(&revision_id).ok_or_else(|| {
                ResourceError::InconsistentCatalog(format!(
                    "asset {asset_id} references missing revision {revision_id}"
                ))
            })?;
            if revision.asset_id != *asset_id {
                return Err(ResourceError::RevisionAssetMismatch {
                    asset: *asset_id,
                    revision: revision_id,
                });
            }
        }
    }

    for (revision_id, revision) in &catalog.revisions {
        if *revision_id != revision.id {
            return Err(ResourceError::InconsistentCatalog(format!(
                "revision map key {revision_id} differs from record id {}",
                revision.id
            )));
        }
        if !catalog.assets.contains_key(&revision.asset_id) {
            return Err(ResourceError::InconsistentCatalog(format!(
                "revision {revision_id} references missing asset {}",
                revision.asset_id
            )));
        }
        if let Some(parent) = revision.parent {
            let parent_revision = catalog.revisions.get(&parent).ok_or_else(|| {
                ResourceError::InconsistentCatalog(format!(
                    "revision {revision_id} references missing parent {parent}"
                ))
            })?;
            if parent_revision.asset_id != revision.asset_id {
                return Err(ResourceError::InconsistentCatalog(format!(
                    "revision {revision_id} and parent {parent} belong to different assets"
                )));
            }
        }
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
                    AssetPath::new("lessons/intro.blueprint").unwrap(),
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
