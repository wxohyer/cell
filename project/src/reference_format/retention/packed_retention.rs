use super::*;

const INDEX_PAGES: &str = ".cell/pack-index";
const SEGMENTS: &str = ".cell/segments";
#[cfg(not(target_arch = "wasm32"))]
const PUBLISH_PLANS: &str = ".cell/publish-plans";

async fn list_shards<S: AsyncStorage>(
    storage: &S,
    directory: &str,
) -> Result<BTreeSet<VirtualPath>> {
    let mut shards = BTreeSet::new();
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
        require(
            shards.insert(shard.path),
            "duplicate packed directory shard",
        )?;
    }
    Ok(shards)
}

async fn scan_shard<S: AsyncStorage>(
    storage: &S,
    shard: &VirtualPath,
    mut visit: impl FnMut(BlobId, VirtualPath),
) -> Result<()> {
    // Each canonical digest belongs to a single shard. A sorted shard is
    // enough to detect duplicates from a backend without retaining all files.
    let mut files = list(storage, shard.path()).await?;
    files.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    let mut previous = None;
    for file in files {
        let digest =
            pack_store::collectible_path_digest(&file.path).ok_or_else(|| control(&file.path))?;
        require(
            !file.is_directory && file.len > 0,
            "invalid packed physical file",
        )?;
        require(previous != Some(digest), "duplicate packed physical file")?;
        previous = Some(digest);
        visit(digest, file.path);
    }
    Ok(())
}

async fn preflight<S: AsyncStorage>(storage: &S, directories: &[&str]) -> Result<()> {
    for directory in directories {
        for shard in list_shards(storage, directory).await? {
            scan_shard(storage, &shard, |_, _| {}).await?;
        }
    }
    Ok(())
}

async fn verified_segment_lengths<S: AsyncStorage>(
    storage: &S,
    index: &pack_store::Inventory,
    b: &mut Budget,
) -> Result<BTreeMap<BlobId, u64>> {
    use std::collections::btree_map::Entry;

    // The index traversal already read and verified every selected page.
    // Only segments selected by that index are needed for checking ranges
    // and choosing which segments to repack.
    let mut lengths = BTreeMap::new();
    for location in index.entries.values() {
        let length = match lengths.entry(location.segment) {
            Entry::Occupied(slot) => *slot.get(),
            Entry::Vacant(slot) => {
                b.visit()?;
                b.stage(64)?;
                let path = pack_store::segment_path(location.segment)?;
                let file = storage.metadata_async(&path).await.map_err(io)?;
                require(
                    file.path == path && !file.is_directory && file.len > 0,
                    "invalid packed segment file",
                )?;
                *slot.insert(file.len)
            }
        };
        require(
            location.end() <= length,
            "packed object location exceeds segment",
        )?;
    }
    Ok(lengths)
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
    verified_segment_lengths(storage, &index, &mut b).await?;
    preflight(storage, &[INDEX_PAGES, SEGMENTS]).await?;
    let (report, _) = classify(head, head_digest, &index, obligations)?;
    Ok(report)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct PackedCollection {
    source: BlobId,
    update: Option<(pack_store::PreparedPack, Vec<u8>)>,
    live_segments: BTreeSet<BlobId>,
    live_pages: BTreeSet<BlobId>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct PackedSweepDirectory<'a> {
    directory: &'static str,
    live: Option<&'a BTreeSet<BlobId>>,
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
    let lengths = verified_segment_lengths(storage, &index, &mut b).await?;
    let (_, live) = classify(&head, expected_head, &index, obligations)?;
    let (pack, live_segments, live_pages) = if head.storage_generation == 2 {
        // Preserve the exact initial HEAD while a retained creation receipt may
        // still need to acknowledge its original directory handoff.
        let segments = lengths.into_keys().collect();
        (None, segments, index.pages)
    } else {
        let (pack, segments, pages) =
            pack_store::PreparedPack::for_collection(storage, &index, live, &lengths, &mut b)
                .await?;
        ((current != pack.root).then_some(pack), segments, pages)
    };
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
        live_segments,
        live_pages,
    })
}

#[cfg(not(target_arch = "wasm32"))]
impl PackedCollection {
    /// Called with the native project mount exclusively held. If any write or
    /// readback fails, the caller must leave every source file intact.
    pub(crate) async fn publish<S: AsyncStorage>(&self, storage: &S) -> Result<BlobId> {
        validate_reference_collection_source(storage, self.source).await?;
        // A foreign path in any shard must stop the sweep before publication
        // or deletion. Inventory one shard at a time while writers are excluded.
        preflight(storage, &[INDEX_PAGES, SEGMENTS, PUBLISH_PLANS]).await?;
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

    pub(crate) fn sweep_directories(&self) -> [PackedSweepDirectory<'_>; 3] {
        [
            PackedSweepDirectory {
                directory: INDEX_PAGES,
                live: Some(&self.live_pages),
            },
            PackedSweepDirectory {
                directory: SEGMENTS,
                live: Some(&self.live_segments),
            },
            PackedSweepDirectory {
                directory: PUBLISH_PLANS,
                live: None,
            },
        ]
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl PackedSweepDirectory<'_> {
    pub(crate) async fn shards<S: AsyncStorage>(
        &self,
        storage: &S,
    ) -> Result<BTreeSet<VirtualPath>> {
        list_shards(storage, self.directory).await
    }

    pub(crate) async fn candidates<S: AsyncStorage>(
        &self,
        storage: &S,
        shard: &VirtualPath,
    ) -> Result<Vec<VirtualPath>> {
        let mut candidates = Vec::new();
        scan_shard(storage, shard, |digest, path| {
            if self.live.is_none_or(|live| !live.contains(&digest)) {
                candidates.push(path);
            }
        })
        .await?;
        Ok(candidates)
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
            let (pack, _) = plan
                .update
                .as_ref()
                .expect("sparse segment requires an index switch");
            let mut remove = Vec::new();
            for directory in plan.sweep_directories() {
                for shard in directory.shards(&storage).await.unwrap() {
                    remove.extend(directory.candidates(&storage, &shard).await.unwrap());
                }
            }
            assert!(!remove.is_empty());
            let foreign = path(".cell/publish-plans/ff/foreign").unwrap();
            storage
                .write_atomic(&foreign, b"foreign", &OperationContext::default())
                .unwrap();
            assert_eq!(
                plan.publish(&storage).await.unwrap_err().code,
                ProjectErrorCode::RecoveryRequired,
            );
            assert_eq!(ready_head(&storage, Some(source)).await.unwrap().1, source);
            storage.remove(&foreign).unwrap();

            pack.persist(&storage, &mut b).await.unwrap();
            storage.inject_next_write_failure();
            assert!(plan.publish(&storage).await.is_err());
            assert_eq!(ready_head(&storage, Some(source)).await.unwrap().1, source);
            assert!(remove.iter().all(|path| storage.metadata(path).is_ok()));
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
            for path in remove {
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
