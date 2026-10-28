//! 归档只保存真实墓碑元数据和Image引用；正文由原Image resolver实际校验、还原。
use super::*;
use crate::{ProjectDocumentBytes, ProjectResourceTombstone, ProjectWorkingCopy};
use cell_storage::AsyncStorage;
use std::collections::BTreeMap;

pub(crate) async fn read_mixed_metadata<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    project: db::ProjectId,
    reference: &ObjectRef,
    catalog: &db::ResourceCatalog,
    b: &mut Budget,
) -> Result<ResourceArchive> {
    let archive: ResourceArchive = read_mixed(
        storage,
        pending,
        reference,
        project,
        Role::ResourceArchive,
        b,
    )
    .await?;
    crate::history::reference_resource_save::validate_archive_layer(&archive, catalog, b)?;
    Ok(archive)
}

pub(crate) async fn read_metadata<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: &ObjectRef,
    catalog: &db::ResourceCatalog,
    b: &mut Budget,
) -> Result<ResourceArchive> {
    let archive: ResourceArchive =
        codec::read(storage, reference, project, Role::ResourceArchive, b).await?;
    crate::history::reference_resource_save::validate_archive_layer(&archive, catalog, b)?;
    Ok(archive)
}

/// 调用者必须先用原Image resolver核每个完整ref/owner/codec及其实际谱系；
/// 这里只共享已核正文，不把metadata里的dirty当当前Saved选择。
pub(crate) fn hydrate_verified(
    archive: &ResourceArchive,
    bodies: &BTreeMap<(db::AssetId, ImageId), ProjectDocumentBytes>,
    b: &mut Budget,
) -> Result<Vec<ProjectResourceTombstone>> {
    let encoded = codec::encode(archive, Role::ResourceArchive.cap(), b)?;
    let upper = (encoded.len() as u64)
        .checked_mul(16)
        .and_then(|n| n.checked_add((archive.entries.len() as u64).checked_mul(1024)?))
        .and_then(|n| n.checked_add(512))
        .ok_or_else(|| budget("archive hydration clone bound"))?;
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)?;
    archive
        .entries
        .iter()
        .map(|entry| {
            let mut working_copies = BTreeMap::new();
            for owner in &entry.owners {
                let bytes = bodies
                    .get(&(owner.author.owner, owner.author.image))
                    .ok_or_else(|| invalid("archive actual owner image not hydrated"))?
                    .clone();
                require(
                    working_copies
                        .insert(
                            owner.author.owner,
                            ProjectWorkingCopy {
                                domain: owner.codec.domain.clone(),
                                revision: owner.author.revision,
                                bytes,
                                dirty: owner.dirty_at_delete,
                            },
                        )
                        .is_none(),
                    "archive duplicate hydrated owner",
                )?;
            }
            Ok(ProjectResourceTombstone {
                target: entry.target.clone(),
                folders: entry.folders.clone(),
                assets: entry.assets.iter().map(|record| record.id).collect(),
                dependencies: entry.dependencies.clone(),
                entrypoints: entry.entrypoints.clone(),
                working_copies,
            })
        })
        .collect()
}

/// 同原CAS reader的RawBody exact-byte合同；只额外允许原已计费pending batch来源。
pub(crate) async fn read_mixed_raw<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    reference: &ObjectRef,
    project: db::ProjectId,
    b: &mut Budget,
) -> Result<Vec<u8>> {
    reference.check(project, Role::RawBody)?;
    b.resident(reference.length)?;
    if let Some(bytes) = pending.objects.get(&reference.digest) {
        b.visit()?;
        b.io(reference.length)?;
        b.stage(reference.length)?;
        b.work(reference.length)?;
        require(
            bytes.len() as u64 == reference.length
                && db::BlobId::for_bytes(bytes) == reference.digest,
            "pending RawBody exact byte identity",
        )?;
        Ok(bytes.to_vec())
    } else {
        codec::read_raw(storage, reference, project, Role::RawBody, b).await
    }
}

/// 原不可变pending对象的只读Storage视图；不持writer，不改变HEAD或作品规则。
pub(crate) struct PendingObjects<'a, S> {
    pub storage: &'a S,
    pub pending: &'a ObjectBatch,
}
impl<S> PendingObjects<'_, S> {
    fn bytes(&self, path: &cell_storage::VirtualPath) -> Option<&std::sync::Arc<[u8]>> {
        if path.scheme() != cell_storage::StorageScheme::Project {
            return None;
        }
        let text = path.path();
        let rest = text.strip_prefix(".cell/objects/")?;
        let (prefix, hex) = rest.split_once('/')?;
        if hex.len() != 64
            || prefix.len() != 2
            || prefix != &hex[..2]
            || !hex.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return None;
        }
        let id: db::BlobId = format!("blob:{hex}").parse().ok()?;
        self.pending.objects.get(&id)
    }
}
impl<S: AsyncStorage> AsyncStorage for PendingObjects<'_, S> {
    fn capabilities_async(
        &self,
        scheme: cell_storage::StorageScheme,
    ) -> cell_storage::StorageFuture<'_, cell_storage::StorageCapabilities> {
        Box::pin(async move {
            let mut caps = self.storage.capabilities_async(scheme).await?;
            caps.read_only = true;
            caps.atomic_replace = false;
            caps.atomic_batch = false;
            Ok(caps)
        })
    }
    fn read_async<'a>(
        &'a self,
        path: &'a cell_storage::VirtualPath,
        context: &'a cell_storage::OperationContext,
    ) -> cell_storage::StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            if let Some(bytes) = self.bytes(path) {
                context.check(bytes.len() as u64)?;
                Ok(bytes.to_vec())
            } else {
                self.storage.read_async(path, context).await
            }
        })
    }
    fn read_range_async<'a>(
        &'a self,
        path: &'a cell_storage::VirtualPath,
        range: cell_storage::ByteRange,
        context: &'a cell_storage::OperationContext,
    ) -> cell_storage::StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            if let Some(bytes) = self.bytes(path) {
                context.check(range.length)?;
                let end = range
                    .offset
                    .checked_add(range.length)
                    .filter(|end| *end <= bytes.len() as u64)
                    .ok_or_else(|| cell_storage::StorageError::InvalidRange {
                        path: path.clone(),
                        offset: range.offset,
                        length: range.length,
                        size: bytes.len() as u64,
                    })?;
                Ok(bytes[range.offset as usize..end as usize].to_vec())
            } else {
                self.storage.read_range_async(path, range, context).await
            }
        })
    }
    fn metadata_async<'a>(
        &'a self,
        path: &'a cell_storage::VirtualPath,
    ) -> cell_storage::StorageFuture<'a, cell_storage::StorageMetadata> {
        Box::pin(async move {
            if let Some(bytes) = self.bytes(path) {
                Ok(cell_storage::StorageMetadata {
                    path: path.clone(),
                    len: bytes.len() as u64,
                    is_directory: false,
                    read_only: true,
                })
            } else {
                self.storage.metadata_async(path).await
            }
        })
    }
    fn list_async<'a>(
        &'a self,
        path: &'a cell_storage::VirtualPath,
    ) -> cell_storage::StorageFuture<'a, Vec<cell_storage::StorageMetadata>> {
        self.storage.list_async(path)
    }
    fn write_atomic_async<'a>(
        &'a self,
        path: &'a cell_storage::VirtualPath,
        _bytes: &'a [u8],
        _context: &'a cell_storage::OperationContext,
    ) -> cell_storage::StorageFuture<'a, ()> {
        Box::pin(async move { Err(cell_storage::StorageError::ReadOnly(path.clone())) })
    }
    fn apply_batch_atomic_async<'a>(
        &'a self,
        _values: &'a [cell_storage::StorageMutation],
        _context: &'a cell_storage::OperationContext,
    ) -> cell_storage::StorageFuture<'a, ()> {
        Box::pin(async {
            Err(cell_storage::StorageError::Unsupported(
                "pending resource readonly view",
            ))
        })
    }
    fn copy_async<'a>(
        &'a self,
        _source: &'a cell_storage::VirtualPath,
        target: &'a cell_storage::VirtualPath,
        _context: &'a cell_storage::OperationContext,
    ) -> cell_storage::StorageFuture<'a, ()> {
        Box::pin(async move { Err(cell_storage::StorageError::ReadOnly(target.clone())) })
    }
    fn move_path_async<'a>(
        &'a self,
        _source: &'a cell_storage::VirtualPath,
        target: &'a cell_storage::VirtualPath,
        _context: &'a cell_storage::OperationContext,
    ) -> cell_storage::StorageFuture<'a, ()> {
        Box::pin(async move { Err(cell_storage::StorageError::ReadOnly(target.clone())) })
    }
    fn remove_async<'a>(
        &'a self,
        path: &'a cell_storage::VirtualPath,
    ) -> cell_storage::StorageFuture<'a, ()> {
        Box::pin(async move { Err(cell_storage::StorageError::ReadOnly(path.clone())) })
    }
    fn flush_async(
        &self,
        _scheme: cell_storage::StorageScheme,
    ) -> cell_storage::StorageFuture<'_, ()> {
        Box::pin(async {
            Err(cell_storage::StorageError::Unsupported(
                "pending resource readonly view flush",
            ))
        })
    }
}
