//! Conservative, read-only reachability inventory. This module has no deletion API.
use crate::ProjectCommitError;
use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
use db::BlobId;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) use crate::reference_format::retention::validate_reference_retention_source;
pub use crate::reference_format::retention::{
    ReferenceRetentionInventory, ReferenceRetentionObject, ReferenceRetentionReason,
    ReferenceRetentionRole, reference_retention_inventory,
};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use crate::reference_format::retention::{
    plan_packed_collection, reference_collection_head, validate_reference_collection_source,
};

#[derive(Clone, Debug, Serialize)]
pub struct ProjectObjectRetention {
    pub path: String,
    pub hash: BlobId,
    pub bytes: u64,
    pub reachable: bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct ProjectRetentionReport {
    pub schema_version: u32,
    /// Always false: concurrent writers, unsupported formats and host-held plans need review.
    pub deletion_authorized: bool,
    pub root_files: Vec<String>,
    pub objects: Vec<ProjectObjectRetention>,
    pub missing_references: Vec<BlobId>,
    pub inventory_bytes: u64,
    pub notes: Vec<String>,
}

pub(crate) fn from_reference_inventory(
    inventory: ReferenceRetentionInventory,
) -> Result<ProjectRetentionReport, ProjectCommitError> {
    let inventory_bytes = inventory
        .retained_bytes
        .checked_add(inventory.candidate_bytes)
        .ok_or_else(|| error("pack inventory byte count overflowed"))?;
    let objects = inventory
        .retained
        .into_iter()
        .map(|object| (object, true))
        .chain(
            inventory
                .candidates
                .into_iter()
                .map(|object| (object, false)),
        )
        .map(|(object, reachable)| ProjectObjectRetention {
            path: object.path.path().into(),
            hash: object.digest,
            bytes: object.bytes,
            reachable,
        })
        .collect();
    Ok(ProjectRetentionReport {
        schema_version: 1,
        deletion_authorized: false,
        root_files: vec![crate::publication::PROJECT_HEAD_PATH.into()],
        objects,
        missing_references: Vec::new(),
        inventory_bytes,
        notes: vec!["Rows describe logical objects in the selected durable index. A physical segment can have multiple rows and requires a new index before reclamation.".into()],
    })
}
fn error(message: &str) -> ProjectCommitError {
    ProjectCommitError::RecoveryRequired {
        path: ".cell".into(),
        message: message.into(),
    }
}
fn path(s: &str) -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, s)
}
fn object_hash(name: &str) -> Option<BlobId> {
    if !(name.starts_with(".cell/objects/") || name.starts_with(".cell/publication/objects/")) {
        return None;
    }
    format!("blob:{}", name.rsplit('/').next()?).parse().ok()
}
fn references(
    value: &serde_json::Value,
    explicit: &mut BTreeSet<BlobId>,
    inline: &mut BTreeSet<BlobId>,
) {
    let mut stack = vec![value];
    while let Some(value) = stack.pop() {
        match value {
            serde_json::Value::String(s) => {
                if let Ok(hash) = s.parse() {
                    explicit.insert(hash);
                }
            }
            serde_json::Value::Array(a) => stack.extend(a),
            serde_json::Value::Object(o) => {
                if let Some(serde_json::Value::Array(bytes)) = o.get("bytes")
                    && let Some(bytes) = bytes
                        .iter()
                        .map(|n| n.as_u64().and_then(|n| u8::try_from(n).ok()))
                        .collect::<Option<Vec<_>>>()
                {
                    inline.insert(BlobId::for_bytes(&bytes));
                }
                for (key, value) in o {
                    if let Ok(hash) = key.parse() {
                        explicit.insert(hash);
                    }
                    stack.push(value);
                }
            }
            _ => {}
        }
    }
}
/// `volatile_roots` contains current state, Undo/Redo and any host-owned additional prepared plans.
/// Metadata are roots; all historical Head/journal references are kept.
/// Unknown JSON blob-like strings conservatively retain objects. Candidates never imply permission to delete.
pub async fn project_retention_report<S: AsyncStorage>(
    storage: &S,
    volatile_roots: &[serde_json::Value],
) -> Result<ProjectRetentionReport, ProjectCommitError> {
    const LIMIT: u64 = 512 * 1024 * 1024;
    let before = optional(storage, ".cell/HEAD.json").await?;
    let bootstrap = optional(storage, "project.json").await?;
    let packed = |bytes: &[u8]| {
        serde_json::from_slice::<serde_json::Value>(bytes)
            .ok()
            .is_some_and(|root| root["format"].as_str() == Some(crate::reference_format::FORMAT))
    };
    if before.as_deref().is_some_and(packed) || bootstrap.as_deref().is_some_and(packed) {
        return Err(error(
            "packed project retention requires the registered domain adapters",
        ));
    }
    let mut stack = vec![path(".cell")?];
    let mut files = BTreeMap::new();
    let mut bytes_total = 0u64;
    let mut entries_total = 0usize;
    while let Some(directory) = stack.pop() {
        let entries = match storage.list_async(&directory).await {
            Ok(e) => e,
            Err(StorageError::NotFound(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        entries_total += entries.len();
        if entries_total > 100_000 {
            return Err(error("retention inventory entry budget exceeded"));
        }
        for entry in entries {
            if entry.is_directory {
                stack.push(entry.path);
                continue;
            }
            if entry.len > LIMIT.saturating_sub(bytes_total) {
                return Err(error("retention inventory byte budget exceeded"));
            }
            let bytes = storage
                .read_async(
                    &entry.path,
                    &OperationContext::default().with_budget(LIMIT - bytes_total),
                )
                .await?;
            bytes_total += bytes.len() as u64;
            files.insert(entry.path.path().to_owned(), bytes);
        }
    }
    let mut objects: BTreeMap<BlobId, Vec<String>> = BTreeMap::new();
    let mut roots = Vec::new();
    let mut explicit = BTreeSet::new();
    let mut inline = BTreeSet::new();
    for (name, bytes) in &files {
        if let Some(hash) = object_hash(name) {
            if name.starts_with(".cell/publication/objects/") {
                crate::object_codec::decode(
                    bytes.clone(),
                    hash,
                    crate::object_codec::MAX_OBJECT_BYTES,
                )?;
            } else if BlobId::for_bytes(bytes) != hash {
                return Err(error(&format!("object digest mismatch: {name}")));
            }
            objects.entry(hash).or_default().push(name.clone());
        } else {
            roots.push(name.clone());
            if name.starts_with(".cell/recovery/") {
                let decoded = crate::session_recovery::RecoveryLog::decode(bytes)
                    .map_err(|_| error("cannot prove roots of malformed recovery log"))?;
                if !decoded.tail.is_empty() {
                    return Err(error("cannot prove roots of uncommitted recovery tail"));
                }
                // base_head is a provenance fingerprint, not a CAS object.
                let frames = serde_json::to_value(&decoded.log.frames)?;
                references(&frames, &mut explicit, &mut inline);
            } else if let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) {
                references(&value, &mut explicit, &mut inline);
            }
        }
    }
    for value in volatile_roots {
        references(value, &mut explicit, &mut inline);
    }
    let mut queue: Vec<_> = explicit
        .iter()
        .copied()
        .chain(
            inline
                .iter()
                .filter(|hash| objects.contains_key(hash))
                .copied(),
        )
        .collect();
    let mut reachable = BTreeSet::new();
    let mut missing = BTreeSet::new();
    while let Some(hash) = queue.pop() {
        if !reachable.insert(hash) {
            continue;
        }
        let Some(paths) = objects.get(&hash) else {
            missing.insert(hash);
            continue;
        };
        let stored = &files[&paths[0]];
        let decoded;
        let bytes = if paths[0].starts_with(".cell/publication/objects/") {
            decoded = crate::object_codec::decode(
                stored.clone(),
                hash,
                crate::object_codec::MAX_OBJECT_BYTES,
            )?;
            &decoded
        } else {
            stored
        };
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) {
            let mut children = BTreeSet::new();
            let mut bodies = BTreeSet::new();
            references(&value, &mut children, &mut bodies);
            queue.extend(children);
            queue.extend(bodies.into_iter().filter(|hash| objects.contains_key(hash)));
        }
    }
    if optional(storage, ".cell/HEAD.json").await? != before {
        return Err(error("Head changed during retention inventory"));
    }
    let mut inventory = Vec::new();
    for (hash, paths) in objects {
        for name in paths {
            inventory.push(ProjectObjectRetention {
                bytes: files[&name].len() as u64,
                path: name,
                hash,
                reachable: reachable.contains(&hash),
            });
        }
    }
    inventory.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(ProjectRetentionReport {schema_version:1,deletion_authorized:false,root_files:roots,objects:inventory,missing_references:missing.into_iter().collect(),inventory_bytes:bytes_total,notes:vec!["Conservative retention of current and historical Catalogs, active/retired revisions, Checkpoints, drafts, Undo/Redo roots, pending/archived journals.".into(),"Unknown formats and blob-like literal strings may over-retain. An unchanged Head is not a filesystem snapshot; acquire a writer lease for a stable diagnostic. No deletion is implemented or authorized.".into()]})
}
async fn optional<S: AsyncStorage>(
    storage: &S,
    name: &str,
) -> Result<Option<Vec<u8>>, ProjectCommitError> {
    match storage
        .read_async(
            &path(name)?,
            &OperationContext::default().with_budget(crate::reference_format::CONTROL_BYTES),
        )
        .await
    {
        Ok(b) => Ok(Some(b)),
        Err(StorageError::NotFound(_)) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_storage::{MemoryStorage, Storage};
    #[test]
    fn retains_history_pending_publication_and_undo_but_reports_orphan_without_writes() {
        pollster::block_on(async {
            let storage = MemoryStorage::default();
            let hashes: Vec<_> = (0..6)
                .map(|i| {
                    let bytes = vec![i; 4];
                    let hash = BlobId::for_bytes(&bytes);
                    storage
                        .write_atomic(
                            &path(&format!(".cell/publication/objects/{}", hash.hex())).unwrap(),
                            &bytes,
                            &OperationContext::default(),
                        )
                        .unwrap();
                    hash
                })
                .collect();
            for (name, value) in [
                (
                    ".cell/HEAD.json",
                    serde_json::json!({"catalog_hash":hashes[0]}),
                ),
                (
                    ".cell/publication/archive/old.json",
                    serde_json::json!({"session_hash":hashes[1]}),
                ),
                (
                    ".cell/publication/journal/pending.json",
                    serde_json::json!({"after":hashes[2]}),
                ),
                (
                    ".cell/publication/journal/retained.json",
                    serde_json::json!({"before":hashes[3]}),
                ),
            ] {
                storage
                    .write_atomic(
                        &path(name).unwrap(),
                        &serde_json::to_vec(&value).unwrap(),
                        &OperationContext::default(),
                    )
                    .unwrap();
            }
            let report =
                project_retention_report(&storage, &[serde_json::json!({"undo":hashes[4]})])
                    .await
                    .unwrap();
            assert!(!report.deletion_authorized);
            assert!(report.missing_references.is_empty());
            assert_eq!(report.objects.iter().filter(|o| o.reachable).count(), 5);
            assert_eq!(
                report.objects.iter().find(|o| !o.reachable).unwrap().hash,
                hashes[5]
            );
            // The orphan remains available: the inventory never applies mutations.
            assert_eq!(
                storage
                    .read(
                        &path(&format!(".cell/publication/objects/{}", hashes[5].hex())).unwrap(),
                        &OperationContext::default()
                    )
                    .unwrap(),
                vec![5; 4]
            );
        });
    }
}
