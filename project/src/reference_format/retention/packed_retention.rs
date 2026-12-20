use super::*;

const INDEX_PAGES: &str = ".cell/pack-index";
const SEGMENTS: &str = ".cell/segments";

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

