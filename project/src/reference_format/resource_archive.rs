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
    let original = (encoded.len() as u64)
        .checked_mul(16)
        .and_then(|n| n.checked_add((archive.entries.len() as u64).checked_mul(1024)?))
        .and_then(|n| n.checked_add(512))
        .ok_or_else(|| budget("archive hydration clone bound"))?;
    drop(encoded);
    b.work(original)?;
    let upper = hydrated_native_bound(archive).map_or(original, |native| native.min(original));
    b.stage(upper)?;
    b.resident(upper)?;
    // Result.collect的size_hint不保证精确容量；先支付并分配确切完整entry槽。
    let mut result = Vec::with_capacity(archive.entries.len());
    for entry in &archive.entries {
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
        result.push(ProjectResourceTombstone {
            target: entry.target.clone(),
            folders: entry.folders.clone(),
            assets: entry.assets.iter().map(|record| record.id).collect(),
            dependencies: entry.dependencies.clone(),
            entrypoints: entry.entrypoints.clone(),
            working_copies,
        });
    }
    Ok(result)
}

/// 完整实际输出树：归档AssetRecord/CodecIdentity/Image ref均不复制，只提取ID与domain。
/// 正文沿同一个ProjectDocumentBytes Arc共享，不能按归档JSON把它再次当正文分配。
fn hydrated_native_bound(archive: &ResourceArchive) -> Option<u64> {
    let ResourceArchive { entries } = archive;
    let mut native = native_allocation::Native(4096);
    native.vector::<ProjectResourceTombstone>(entries.len())?;
    for entry in entries {
        let ResourceArchiveEntry {
            target,
            folders,
            assets,
            dependencies,
            entrypoints,
            owners,
        } = entry;
        match target {
            crate::ProjectEntryRef::Folder { path } => native.text(path.as_str())?,
            crate::ProjectEntryRef::Project { id: _ } | crate::ProjectEntryRef::Asset { id: _ } => {
            }
        }
        native.vector::<db::AssetPath>(folders.len())?;
        for path in folders {
            native.text(path.as_str())?;
        }
        native.vector::<db::AssetId>(assets.len())?;
        native.vector::<db::DependencyEdge>(dependencies.len())?;
        for edge in dependencies {
            let db::DependencyEdge {
                source: _,
                target: _,
                pinned_revision: _,
                role,
            } = edge;
            native.text(role)?;
        }
        native.tree::<String, db::AssetId>(entrypoints.len())?;
        for role in entrypoints.keys() {
            native.text(role)?;
        }
        // 每个insert分裂分配的节点最终仍属于树；最终node上界覆盖这些节点，
        // 固定节点余量覆盖连接中间态。重复owner也按每次domain clone先付费。
        native.tree::<db::AssetId, ProjectWorkingCopy>(owners.len())?;
        for owner in owners {
            let ArchivedResourceOwner {
                author: _,
                codec,
                image: _,
                dirty_at_delete: _,
            } = owner;
            let CodecIdentity {
                domain,
                canonical_codec: _,
                canonical_version: _,
                working_schema: _,
                delta_version: _,
            } = codec;
            native.text(domain)?;
        }
    }
    Some(native.0)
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

#[cfg(test)]
mod hydration_native_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn fixture() -> (
        ResourceArchive,
        BTreeMap<(db::AssetId, ImageId), ProjectDocumentBytes>,
    ) {
        let mut ids = SequenceIdGenerator::new(0x716e0000);
        let project = ids.generate();
        let mut assets = Vec::new();
        let mut owners = Vec::new();
        let mut bodies = BTreeMap::new();
        for n in 0..2 {
            let id = ids.generate();
            let image = ids.generate();
            assets.push(db::AssetRecord {
                id,
                kind: db::AssetKind::Custom("custom".into()),
                path: db::AssetPath::new(format!("Archive/{n}.bin")).unwrap(),
                display_name: format!("asset-{n}"),
                tags: ["tag".into()].into(),
                current_revision: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            });
            owners.push(ArchivedResourceOwner {
                author: AuthorOwner {
                    pinned_content: Vec::new(),
                    auxiliary: Vec::new(),
                    owner: id,
                    image,
                    revision: n + 1,
                },
                codec: CodecIdentity {
                    domain: "qa.hydrated".into(),
                    canonical_codec: "canonical".into(),
                    canonical_version: 1,
                    working_schema: "working".into(),
                    delta_version: 1,
                },
                image: ObjectRef {
                    role: Role::Image,
                    version: VERSION,
                    project,
                    digest: db::BlobId::for_bytes(format!("image-{n}").as_bytes()),
                    length: 32,
                },
                dirty_at_delete: n == 0,
            });
            bodies.insert((id, image), format!("exact-body-{n}").into_bytes().into());
        }
        let archive = ResourceArchive {
            entries: vec![ResourceArchiveEntry {
                target: crate::ProjectEntryRef::Folder {
                    path: db::AssetPath::new("Archive").unwrap(),
                },
                folders: vec![db::AssetPath::new("Archive/Nested").unwrap()],
                dependencies: vec![db::DependencyEdge {
                    source: assets[0].id,
                    target: assets[1].id,
                    pinned_revision: None,
                    role: "inside".into(),
                }],
                entrypoints: BTreeMap::from([("main".into(), assets[0].id)]),
                assets,
                owners,
            }],
        };
        (archive, bodies)
    }
    fn old(
        archive: &ResourceArchive,
        bodies: &BTreeMap<(db::AssetId, ImageId), ProjectDocumentBytes>,
    ) -> Result<Vec<ProjectResourceTombstone>> {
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
                    assets: entry.assets.iter().map(|r| r.id).collect(),
                    dependencies: entry.dependencies.clone(),
                    entrypoints: entry.entrypoints.clone(),
                    working_copies,
                })
            })
            .collect()
    }
    #[test]
    fn hydrated_archive_native_shape_matches_old_bytes_and_shared_roots() {
        let (archive, bodies) = fixture();
        let original = archive.clone();
        let expected = old(&archive, &bodies).unwrap();
        let mut base_budget = Budget::cold();
        let actual = hydrate_verified(&archive, &bodies, &mut base_budget).unwrap();
        assert_eq!(
            serde_json::to_vec(&actual).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
        for (key, body) in &bodies {
            assert_eq!(
                actual[0].working_copies[&key.0].bytes.root_identity(),
                body.root_identity()
            );
            assert_eq!(
                expected[0].working_copies[&key.0].bytes.root_identity(),
                body.root_identity()
            );
        }
        let mut ignored = archive.clone();
        for record in &mut ignored.entries[0].assets {
            record.kind = db::AssetKind::Custom("x".repeat(128));
            record.path = db::AssetPath::new(format!("{}.bin", "p".repeat(1000))).unwrap();
            record.display_name = "长名称\\\"\\n".repeat(256);
            record.tags = (0..64)
                .map(|i| format!("tag-{i}-{}", "long".repeat(64)))
                .collect();
        }
        for owner in &mut ignored.entries[0].owners {
            owner.codec.canonical_codec = "ignored-codec".repeat(128);
            owner.codec.working_schema = "ignored-schema".repeat(128);
        }
        let mut ignored_budget = Budget::cold();
        let same = hydrate_verified(&ignored, &bodies, &mut ignored_budget).unwrap();
        assert_eq!(actual, same);
        assert_eq!(
            hydrated_native_bound(&archive),
            hydrated_native_bound(&ignored)
        );
        assert_eq!(
            base_budget.remaining_allowance().resident,
            ignored_budget.remaining_allowance().resident
        );
        assert!(ignored_budget.remaining_allowance().work < base_budget.remaining_allowance().work);
        let mutations: &[fn(&mut ResourceArchive)] = &[
            |a| {
                a.entries[0].target = crate::ProjectEntryRef::Folder {
                    path: db::AssetPath::new("long-target".repeat(64)).unwrap(),
                }
            },
            |a| {
                a.entries[0]
                    .folders
                    .push(db::AssetPath::new("long-folder".repeat(64)).unwrap())
            },
            |a| {
                let value = a.entries[0].assets[0].clone();
                a.entries[0].assets.push(value);
            },
            |a| {
                a.entries[0].dependencies[0]
                    .role
                    .push_str(&"long-role".repeat(128))
            },
            |a| {
                let entry = a.entries[0].entrypoints.pop_first().unwrap();
                a.entries[0]
                    .entrypoints
                    .insert(entry.0 + &"long-role".repeat(128), entry.1);
            },
            |a| {
                a.entries[0].owners[0]
                    .codec
                    .domain
                    .push_str(&"long-domain".repeat(64))
            },
            |a| {
                let value = a.entries[0].clone();
                a.entries.push(value);
            },
        ];
        for mutate in mutations {
            let mut grown = archive.clone();
            mutate(&mut grown);
            assert!(
                hydrated_native_bound(&grown).unwrap() > hydrated_native_bound(&archive).unwrap()
            );
        }
        let mut missing = bodies.clone();
        missing.pop_first();
        let mut duplicate = archive.clone();
        let duplicate_owner = duplicate.entries[0].owners[0].clone();
        duplicate.entries[0].owners.push(duplicate_owner);
        for (input, values) in [(&archive, &missing), (&duplicate, &bodies)] {
            let before = old(input, values).unwrap_err();
            let after = hydrate_verified(input, values, &mut Budget::cold()).unwrap_err();
            assert_eq!(before.code, after.code);
            assert_eq!(before.message, after.message);
        }
        let mut total = Budget::cold();
        let mut exhausted = total.take_allowance(0, 0, 0, 0, 0).unwrap();
        assert!(hydrate_verified(&archive, &bodies, &mut exhausted).is_err());
        assert_eq!(archive, original);
    }
}
