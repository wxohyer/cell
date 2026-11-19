use super::*;

struct PhysicalFiles {
    pages: BTreeMap<BlobId, StorageMetadata>,
    segments: BTreeMap<BlobId, StorageMetadata>,
}

async fn scan_files<S: AsyncStorage>(
    storage: &S,
    directory: &str,
    b: &mut Budget,
) -> Result<BTreeMap<BlobId, StorageMetadata>> {
    let mut files = BTreeMap::new();
    for shard in list(storage, directory).await? {
        let prefix = shard.path.path().rsplit('/').next().unwrap_or_default();
        require(
            shard.is_directory
                && prefix.len() == 2
                && prefix
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "noncanonical packed directory shard",
        )?;
        for file in list(storage, shard.path.path()).await? {
            b.visit()?;
            b.stage(192)?;
            require(
                files.len() < MAX_INVENTORY_OBJECTS,
                "pack file inventory bound",
            )?;
            let digest = pack_store::collectible_path_digest(&file.path)
                .ok_or_else(|| control(&file.path))?;
            require(
                !file.is_directory && file.len > 0,
                "invalid packed physical file",
            )?;
            require(
                files.insert(digest, file).is_none(),
                "duplicate packed physical file",
            )?;
        }
    }
    Ok(files)
}

impl PhysicalFiles {
    async fn read<S: AsyncStorage>(
        storage: &S,
        index: &pack_store::Inventory,
        b: &mut Budget,
    ) -> Result<Self> {
        let pages = scan_files(storage, ".cell/pack-index", b).await?;
        let segments = scan_files(storage, ".cell/segments", b).await?;
        for (&id, loc) in &index.entries {
            let file = segments
                .get(&loc.segment)
                .ok_or_else(|| invalid(format!("missing segment for packed object {id}")))?;
            require(
                loc.end() <= file.len,
                "packed object location exceeds segment",
            )?;
        }
        require(
            index.pages.iter().all(|id| pages.contains_key(id)),
            "missing packed index page",
        )?;
        Ok(Self { pages, segments })
    }
}

fn classify(
    head: &Head,
    head_digest: BlobId,
    index: &pack_store::Inventory,
    mut obligations: Obligations,
) -> Result<(ReferenceRetentionInventory, pack_store::Entries)> {
    let mut report = ReferenceRetentionInventory {
        project: head.project,
        head: head_digest,
        storage_generation: head.storage_generation,
        retained: Vec::new(),
        candidates: Vec::new(),
        retained_bytes: 0,
        candidate_bytes: 0,
    };
    let mut live = BTreeMap::new();
    for (&digest, &location) in &index.entries {
        let (roles, mut reasons) = if let Some(object) = obligations.objects.remove(&digest) {
            require(
                location.length == object.length,
                "retained object pack length mismatch",
            )?;
            (
                object
                    .roles
                    .into_iter()
                    .map(ReferenceRetentionRole::from)
                    .collect(),
                object.reasons,
            )
        } else {
            (BTreeSet::new(), BTreeSet::new())
        };
        if reasons.is_empty() {
            if location.is_opaque() {
                reasons.insert(ReferenceRetentionReason::OpaqueBody);
            }
            if location.is_result_material() {
                reasons.insert(ReferenceRetentionReason::ResultMaterial);
            }
        }
        let entry = ReferenceRetentionObject {
            path: pack_store::segment_path(location.segment)?,
            digest,
            bytes: location.length,
            roles,
            reasons,
        };
        let total = if entry.reasons.is_empty() {
            report.candidates.push(entry);
            &mut report.candidate_bytes
        } else {
            live.insert(digest, location);
            report.retained.push(entry);
            &mut report.retained_bytes
        };
        *total = total
            .checked_add(location.length)
            .ok_or_else(|| budget("packed inventory length"))?;
    }
    require(
        obligations.objects.is_empty(),
        "packed index omitted retained objects",
    )?;
    Ok((report, live))
}

fn root(head: &Head) -> Result<BlobId> {
    head.pack_index
        .ok_or_else(|| invalid("missing HEAD pack index"))
}

pub(super) async fn report<S: AsyncStorage>(
    storage: &S,
    head: &Head,
    head_digest: BlobId,
    obligations: Obligations,
) -> Result<ReferenceRetentionInventory> {
    let mut b = Budget::cold();
    let index = pack_store::inventory(storage, root(head)?, MAX_INVENTORY_OBJECTS, &mut b).await?;
    PhysicalFiles::read(storage, &index, &mut b).await?;
    let (report, _) = classify(head, head_digest, &index, obligations)?;
    Ok(report)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct PackedCollection {
    source: BlobId,
    update: Option<(pack_store::PreparedPack, Vec<u8>)>,
    pub remove: Vec<VirtualPath>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn plan_packed_collection<S: AsyncStorage>(
    storage: &S,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    expected_head: BlobId,
) -> Result<PackedCollection> {
    let mut head = source(storage, expected_head).await?;
    let obligations = typed_obligations(storage, domains, limits, expected_head, &head).await?;
    let mut b = Budget::cold();
    let current = root(&head)?;
    let index = pack_store::inventory(storage, current, MAX_INVENTORY_OBJECTS, &mut b).await?;
    let physical = PhysicalFiles::read(storage, &index, &mut b).await?;
    let (_, live) = classify(&head, expected_head, &index, obligations)?;
    let lengths = physical
        .segments
        .iter()
        .map(|(&id, meta)| (id, meta.len))
        .collect();
    let (pack, live_segments, live_pages) = if head.storage_generation == 2 {
        // Preserve the exact initial HEAD while a retained creation receipt may
        // still need to acknowledge its original directory handoff.
        let segments = index
            .entries
            .values()
            .map(|location| location.segment)
            .collect();
        (None, segments, index.pages)
    } else {
        let (pack, segments, pages) =
            pack_store::PreparedPack::for_collection(storage, &index, live, &lengths, &mut b)
                .await?;
        ((current != pack.root).then_some(pack), segments, pages)
    };
    let remove = physical
        .pages
        .into_iter()
        .filter(|(id, _)| !live_pages.contains(id))
        .chain(
            physical
                .segments
                .into_iter()
                .filter(|(id, _)| !live_segments.contains(id)),
        )
        .chain(scan_files(storage, ".cell/publish-plans", &mut b).await?)
        .map(|(_, metadata)| metadata.path)
        .collect();
    let update = if let Some(pack) = pack {
        head.pack_index = Some(pack.root);
        head.storage_generation = head
            .storage_generation
            .checked_add(2)
            .ok_or_else(|| budget("pack maintenance generation"))?;
        head.validate()?;
        let bytes = encode(&head, CONTROL_BYTES, &mut b)?;
        Some((pack, bytes))
    } else {
        None
    };
    validate_reference_retention_source(storage, expected_head).await?;
    Ok(PackedCollection {
        source: expected_head,
        update,
        remove,
    })
}

#[cfg(not(target_arch = "wasm32"))]
impl PackedCollection {
    /// Called with the native project mount exclusively held. If any write or
    /// readback fails, the caller must leave every source file intact.
    pub(crate) async fn publish<S: AsyncStorage>(&self, storage: &S) -> Result<BlobId> {
        validate_reference_collection_source(storage, self.source).await?;
        let Some((pack, bytes)) = &self.update else {
            return Ok(self.source);
        };
        pack.persist(storage, &mut Budget::cold()).await?;
        validate_reference_collection_source(storage, self.source).await?;
        let path = path(crate::publication::PROJECT_HEAD_PATH)?;
        storage
            .write_atomic_async(
                &path,
                bytes,
                &OperationContext::default().with_budget(CONTROL_BYTES),
            )
            .await
            .map_err(io)?;
        let digest = BlobId::for_bytes(bytes);
        validate_reference_collection_source(storage, digest).await?;
        Ok(digest)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_storage::Storage;

    #[test]
    fn failed_head_switch_leaves_source_pack_and_exact_head() {
        pollster::block_on(async {
            let (storage, mut head, _) = super::super::tests::fixture().await;
            head.storage_generation = 4;
            let mut batch = ObjectBatch::default();
            let mut b = Budget::cold();
            let retained = batch
                .raw(head.project, Arc::from(b"retained raw".as_slice()), &mut b)
                .unwrap();
            batch
                .put(
                    head.project,
                    Role::Settings,
                    &"obsolete settings".repeat(128),
                    &mut b,
                )
                .unwrap();
            let (head, source) = super::super::tests::attach_pack(&storage, head, &batch).await;
            let plan = plan_packed_collection(&storage, &[], db::HistoryLimits::default(), source)
                .await
                .unwrap();
            assert!(!plan.remove.is_empty());
            let (pack, _) = plan
                .update
                .as_ref()
                .expect("sparse segment requires an index switch");
            pack.persist(&storage, &mut b).await.unwrap();
            storage.inject_next_write_failure();
            assert!(plan.publish(&storage).await.is_err());
            assert_eq!(ready_head(&storage, Some(source)).await.unwrap().1, source);
            assert!(
                plan.remove
                    .iter()
                    .all(|path| storage.metadata(path).is_ok())
            );
            b.bind_pack(&head).unwrap();
            assert_eq!(
                codec::read_raw(&storage, &retained, retained.project, Role::RawBody, &mut b)
                    .await
                    .unwrap(),
                b"retained raw"
            );
            let final_digest = plan.publish(&storage).await.unwrap();
            assert_ne!(source, final_digest);
            let (final_head, _) = ready_head(&storage, Some(final_digest)).await.unwrap();
            assert_eq!(head.root_view, final_head.root_view);
            for path in plan.remove {
                storage.remove(&path).unwrap();
            }
            b.bind_pack(&final_head).unwrap();
            assert_eq!(
                codec::read_raw(&storage, &retained, retained.project, Role::RawBody, &mut b)
                    .await
                    .unwrap(),
                b"retained raw"
            );
        });
    }
}
