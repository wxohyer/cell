//! Managed state serialization and restartable format installation. All mutations require a lease.
use crate::history::{RESOURCE_STATE_PATH, StoredProjectResourceState};
use crate::publication::{PreparedPublication, ProjectPublisher};
use crate::staging::{BorrowedStorage, ProjectStaging};
use crate::{
    ProjectCommitError, ProjectCommitId, ProjectResourceState, ProjectResourceTombstone,
    ProjectRevision, ProjectWorkingCopy,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_storage::{
    AsyncStorage, MemoryStorage, OperationContext, StorageError, StorageMutation, StorageScheme,
    VirtualPath,
};
use db::{AssetId, AssetPath, BlobId, ResourceCatalog};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
const ROOT: &str = ".cell/migrations/v2";
const INTENT: &str = ".cell/migrations/v2/intent.json";
const CATALOG: &str = ".cell/catalog.json";
const LIMIT: u64 = 256 * 1024 * 1024;

#[derive(PartialEq, Serialize, Deserialize)]
struct SessionRecord {
    schema_version: u32,
    revision: ProjectRevision,
    folders: BTreeSet<AssetPath>,
    tombstones: Vec<ProjectResourceTombstone>,
    entrypoints: BTreeMap<String, AssetId>,
    working_copies: BTreeMap<AssetId, ProjectWorkingCopy>,
}
pub(crate) fn session_bytes(
    state: &ProjectResourceState,
    revision: ProjectRevision,
) -> Result<Vec<u8>, ProjectCommitError> {
    Ok(serde_json::to_vec(&session_record(state, revision))?)
}
pub(crate) fn session_bytes_readable(
    state: &ProjectResourceState,
    revision: ProjectRevision,
) -> Result<Vec<u8>, ProjectCommitError> {
    crate::publication::readable_json_bytes(&session_record(state, revision))
}
fn session_record(state: &ProjectResourceState, revision: ProjectRevision) -> SessionRecord {
    SessionRecord {
        schema_version: 2,
        revision,
        folders: state.folders.clone(),
        tombstones: state.tombstones.clone(),
        entrypoints: state.entrypoints.clone(),
        working_copies: state.working_copies.clone(),
    }
}
pub(crate) fn session_matches(
    bytes: &[u8],
    state: &ProjectResourceState,
    revision: ProjectRevision,
) -> Result<bool, ProjectCommitError> {
    if serde_json::from_slice::<serde_json::Value>(bytes)?["schema_version"] == 3 {
        return crate::session_refs::matches(bytes, state, revision);
    }
    let stored: SessionRecord = serde_json::from_slice(bytes)?;
    let current: SessionRecord = serde_json::from_slice(&session_bytes(state, revision)?)?;
    Ok(stored == current)
}

pub(crate) async fn load<S: AsyncStorage>(
    storage: &S,
) -> Result<StoredProjectResourceState, ProjectCommitError> {
    if crate::session_refs::pending(storage).await? {
        return Err(conflict("draft format migration requires writer recovery"));
    }
    if crate::domain_migration::pending(storage).await? {
        return Err(conflict(
            "domain identity migration requires writer recovery",
        ));
    }
    if let Some(intent) = read_optional(storage, INTENT).await? {
        let intent: InstallIntent = serde_json::from_slice(&intent)?;
        if !intent.complete {
            return Err(conflict("format installation requires writer recovery"));
        }
    }
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    let Some((head, catalog, session)) = publisher.load_state().await? else {
        return Err(StorageError::NotFound(vpath(RESOURCE_STATE_PATH)?).into());
    };
    if head.schema_version < 4
        && serde_json::from_slice::<serde_json::Value>(&session)?["schema_version"] == 3
    {
        return Err(conflict("draft references require Head epoch 4"));
    }
    let settings_catalog: ResourceCatalog = serde_json::from_slice(&catalog)?;
    if head.schema_version < crate::PROJECT_SETTINGS_EPOCH
        && (settings_catalog.project_metadata.is_some()
            || settings_catalog.project_manifest_hash.is_some())
    {
        return Err(conflict("accepted project settings require Head epoch 14"));
    }
    crate::session_refs::decode(storage, head.generation, &catalog, &session).await
}
pub(crate) fn decode_state(
    generation: u64,
    catalog: &[u8],
    session: &[u8],
) -> Result<StoredProjectResourceState, ProjectCommitError> {
    let catalog: ResourceCatalog = serde_json::from_slice(catalog)?;
    let session: SessionRecord = serde_json::from_slice(session)?;
    if session.schema_version != 2 || session.revision.value() != generation {
        return Err(conflict("Head and Session generations disagree"));
    }
    let state = ProjectResourceState {
        catalog,
        folders: session.folders,
        tombstones: session.tombstones,
        entrypoints: session.entrypoints,
        working_copies: session.working_copies,
    };
    state
        .validate()
        .map_err(|error| conflict(&error.to_string()))?;
    Ok(StoredProjectResourceState {
        schema_version: 2,
        revision: session.revision,
        state,
    })
}

#[derive(Serialize, Deserialize)]
struct InstallFile {
    path: String,
    before: Option<BlobId>,
    after: Option<BlobId>,
}
#[derive(Serialize, Deserialize)]
struct InstallIntent {
    schema_version: u32,
    commit_id: ProjectCommitId,
    generation: u64,
    catalog: BlobId,
    session: BlobId,
    // Exact original inputs, including legacy journals, remain available for diagnosis.
    backup: BTreeMap<String, BlobId>,
    files: Vec<InstallFile>,
    complete: bool,
}

pub(crate) async fn open_or_migrate<S: AsyncStorage>(
    storage: &S,
) -> Result<(), ProjectCommitError> {
    if crate::session_refs::pending(storage).await? {
        crate::session_refs::upgrade(storage).await?;
    }
    crate::domain_migration::recover(storage).await?;
    if read_optional(storage, INTENT).await?.is_some() {
        resume(storage).await?;
    }
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    if publisher.head().await?.is_some() {
        publisher.recover().await?;
        crate::session_refs::upgrade(storage).await?;
        return Ok(());
    }
    let original = snapshot(storage).await?;
    if !original.contains_key(RESOURCE_STATE_PATH) && !original.contains_key(CATALOG) {
        return Err(StorageError::NotFound(vpath(RESOURCE_STATE_PATH)?).into());
    }
    let isolated = MemoryStorage::default();
    for (path, bytes) in &original {
        isolated
            .write_atomic_async(&vpath(path)?, bytes, &OperationContext::default())
            .await?;
    }
    ProjectStaging::with_system_ids(BorrowedStorage(&isolated))
        .recover_legacy_for_migration()
        .await?;
    let mut recovered = snapshot(&isolated).await?;
    let (revision, state) = convert_legacy(&recovered)?;
    state
        .validate()
        .map_err(|error| conflict(&error.to_string()))?;
    verify_blobs(&isolated, &state).await?;
    for asset in state.catalog.assets.values() {
        let content_path = format!("Content/{}", asset.path.as_str());
        let baseline = if let Some(revision) = asset.current_revision {
            let revision = &state.catalog.revisions[&revision];
            let blob = revision
                .blobs
                .iter()
                .find(|blob| blob.role == "content")
                .ok_or_else(|| conflict("active legacy revision has no primary content"))?;
            let hash = blob.blob.hex();
            Some(
                isolated
                    .read_async(
                        &vpath(&format!(".cell/objects/{}/{}", &hash[..2], hash))?,
                        &OperationContext::default(),
                    )
                    .await?,
            )
        } else {
            state
                .working_copies
                .get(&asset.id)
                .filter(|copy| !copy.dirty)
                .map(|copy| copy.bytes.as_ref().clone())
        };
        if let Some(bytes) = baseline {
            match recovered.get(&content_path) {
                Some(current) if current != &bytes => {
                    return Err(conflict(
                        "legacy author content differs from saved baseline; preserve and resolve external content before migration",
                    ));
                }
                Some(_) => {}
                None => {
                    recovered.insert(content_path, bytes);
                }
            }
        }
    }

    let mut mutations = Vec::new();
    for target in original
        .keys()
        .chain(recovered.keys())
        .collect::<BTreeSet<_>>()
    {
        if (target.starts_with("Content/") || target.starts_with(".cell/objects/"))
            && original.get(target) != recovered.get(target)
        {
            mutations.push((target.clone(), recovered.get(target).cloned()));
        }
    }
    install(storage, revision, &state, original, mutations).await
}

pub(crate) async fn initialize<S: AsyncStorage>(
    storage: &S,
    revision: ProjectRevision,
    state: &ProjectResourceState,
) -> Result<(), ProjectCommitError> {
    if read_optional(storage, INTENT).await?.is_some() {
        return Err(conflict(
            "existing format installation must be opened, not recreated",
        ));
    }
    if ProjectPublisher::new(BorrowedStorage(storage))
        .head()
        .await?
        .is_some()
    {
        return Err(conflict("cannot recreate a published project"));
    }
    let original = snapshot(storage).await?;
    install(storage, revision, state, original, Vec::new()).await
}

async fn install<S: AsyncStorage>(
    storage: &S,
    revision: ProjectRevision,
    state: &ProjectResourceState,
    original: BTreeMap<String, Vec<u8>>,
    mut mutations: Vec<(String, Option<Vec<u8>>)>,
) -> Result<(), ProjectCommitError> {
    let mut backup = BTreeMap::new();
    for (path, bytes) in &original {
        backup.insert(path.clone(), save_object(storage, bytes).await?);
    }
    state
        .validate()
        .map_err(|error| conflict(&error.to_string()))?;
    let barrier = crate::publication::readable_json_bytes(&serde_json::json!({
        "schema_version": 0,
        "managed_format": 2,
        "authority": "HEAD.json",
    }))?;
    mutations.push((CATALOG.into(), Some(barrier.clone())));
    mutations.push((RESOURCE_STATE_PATH.into(), Some(barrier)));
    if let Some(bytes) = original.get("project.json") {
        let mut manifest: db::ProjectManifest = serde_json::from_slice(bytes)?;
        if manifest.project_id != state.catalog.project_id {
            return Err(conflict("manifest and Catalog identities disagree"));
        }
        manifest.format_version = 2;
        manifest
            .validate()
            .map_err(|error| conflict(&error.to_string()))?;
        mutations.push((
            "project.json".into(),
            Some(crate::publication::readable_json_bytes(&manifest)?),
        ));
    }
    let mut files = Vec::new();
    for (path, after) in mutations {
        files.push(InstallFile {
            before: backup.get(&path).copied(),
            path,
            after: match after {
                Some(bytes) => Some(save_object(storage, &bytes).await?),
                None => None,
            },
        });
    }
    let intent = InstallIntent {
        schema_version: 2,
        commit_id: SystemIdGenerator.generate(),
        generation: revision.value(),
        catalog: save_object(
            storage,
            &crate::publication::readable_json_bytes(&state.catalog)?,
        )
        .await?,
        session: save_object(
            storage,
            &crate::session_refs::persist_readable(storage, state, revision).await?,
        )
        .await?,
        backup,
        files,
        complete: false,
    };
    write_intent(storage, &intent).await?;
    resume(storage).await
}

async fn resume<S: AsyncStorage>(storage: &S) -> Result<(), ProjectCommitError> {
    let mut intent: InstallIntent = serde_json::from_slice(
        &storage
            .read_async(&vpath(INTENT)?, &OperationContext::default())
            .await?,
    )?;
    if intent.schema_version != 2 {
        return Err(conflict("unsupported migration intent"));
    }
    if intent.complete {
        return Ok(());
    }
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    let catalog = read_object(storage, intent.catalog).await?;
    let session = read_object(storage, intent.session).await?;
    let targets = intent
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect::<BTreeSet<_>>();
    let current_inputs = snapshot(storage).await?;
    for (path, hash) in &intent.backup {
        // Targets may already contain their recorded after image; verify below.
        if !targets.contains(path.as_str())
            && current_inputs
                .get(path)
                .map(|bytes| BlobId::for_bytes(bytes))
                != Some(*hash)
        {
            return Err(conflict("migration input changed after backup"));
        }
        read_object(storage, *hash).await?;
    }
    if current_inputs
        .keys()
        .any(|path| !intent.backup.contains_key(path) && !targets.contains(path.as_str()))
    {
        return Err(conflict("new author files appeared during migration"));
    }
    let decoded =
        crate::session_refs::decode(storage, intent.generation, &catalog, &session).await?;
    for revision in decoded.state.catalog.revisions.values() {
        for blob in &revision.blobs {
            let hash = blob.blob.hex();
            let path = format!(".cell/objects/{}/{}", &hash[..2], hash);
            let bytes = if let Some(file) = intent.files.iter().find(|file| file.path == path) {
                read_object(
                    storage,
                    file.after
                        .ok_or_else(|| conflict("migration removes a referenced object"))?,
                )
                .await?
            } else {
                storage
                    .read_async(&vpath(&path)?, &OperationContext::default())
                    .await?
            };
            if BlobId::for_bytes(&bytes) != blob.blob || bytes.len() as u64 != blob.len {
                return Err(conflict("migration references corrupt content"));
            }
        }
    }
    let mut content = Vec::new();
    let mut barriers = Vec::new();
    let mut unique = BTreeSet::new();
    for file in &intent.files {
        let path = vpath(&file.path)?;
        if !unique.insert(&file.path) {
            return Err(conflict("duplicate migration target"));
        }
        let is_content =
            file.path.starts_with("Content/") || file.path.starts_with(".cell/objects/");
        if !is_content
            && !matches!(
                file.path.as_str(),
                CATALOG | RESOURCE_STATE_PATH | "project.json"
            )
        {
            return Err(conflict("invalid migration target"));
        }
        let actual = read_optional(storage, &file.path)
            .await?
            .map(|bytes| BlobId::for_bytes(&bytes));
        if actual != file.before && actual != file.after {
            return Err(conflict(
                "migration target changed outside its before/after images",
            ));
        }
        let mutation = match file.after {
            Some(hash) => StorageMutation::Write {
                path,
                bytes: read_object(storage, hash).await?,
            },
            None => StorageMutation::Remove { path },
        };
        if is_content {
            content.push(mutation);
        } else {
            barriers.push(mutation);
        }
    }
    if let Some(head) = publisher.head().await? {
        if head.commit_id != intent.commit_id
            || head.catalog_hash != intent.catalog
            || head.session_hash != intent.session
        {
            return Err(conflict("migration Head differs from recorded publication"));
        }
        publisher.recover().await?;
    } else {
        let ready = PreparedPublication(intent.commit_id);
        let journal = format!(
            ".cell/publication/journal/{}.json",
            intent.commit_id.as_raw()
        );
        if read_optional(storage, &journal).await?.is_none() {
            if decoded.state.catalog.project_metadata.is_some() {
                publisher
                    .prepare_initial_settings(
                        intent.commit_id,
                        intent.generation,
                        &catalog,
                        &session,
                        &content,
                    )
                    .await?;
            } else {
                publisher
                    .prepare(
                        intent.commit_id,
                        None,
                        intent.generation,
                        &catalog,
                        &session,
                        &content,
                    )
                    .await?;
            }
        }
        // Old readers must reject before any new-format state becomes writable.
        for mutation in &barriers {
            apply(storage, mutation).await?;
        }
        storage.flush_async(StorageScheme::Project).await?;
        publisher.publish(ready).await?;
    }
    let (_, loaded_catalog, loaded_session) = publisher
        .load_state()
        .await?
        .ok_or_else(|| conflict("migration Head missing"))?;
    if loaded_catalog != catalog || loaded_session != session {
        return Err(conflict("migration verification differs"));
    }
    intent.complete = true;
    write_intent(storage, &intent).await
}

fn convert_legacy(
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<(ProjectRevision, ProjectResourceState), ProjectCommitError> {
    let manifest = files
        .get("project.json")
        .map(|bytes| serde_json::from_slice::<db::ProjectManifest>(bytes))
        .transpose()?;
    let (revision, mut value) = if let Some(bytes) = files.get(RESOURCE_STATE_PATH) {
        let value: serde_json::Value = serde_json::from_slice(bytes)?;
        if value["schema_version"] != 1 {
            return Err(conflict("unsupported legacy session schema"));
        }
        let revision = value["revision"]
            .as_u64()
            .ok_or_else(|| conflict("legacy session has no generation"))?;
        (ProjectRevision::new(revision), value["state"].clone())
    } else {
        let catalog: ResourceCatalog = serde_json::from_slice(
            files
                .get(CATALOG)
                .ok_or_else(|| conflict("legacy Catalog missing"))?,
        )?;
        let mut upgraded = catalog;
        if !matches!(upgraded.schema_version, 1 | 2) {
            return Err(conflict("unsupported legacy Catalog schema"));
        }
        upgraded.schema_version = 2;
        let state = ProjectResourceState::new(
            upgraded,
            manifest
                .as_ref()
                .map(|m| m.entrypoints.clone())
                .unwrap_or_default(),
        )
        .map_err(|error| conflict(&error.to_string()))?;
        return Ok((ProjectRevision::INITIAL, state));
    };
    if let Some(bytes) = files.get(CATALOG) {
        let disk_catalog: serde_json::Value = serde_json::from_slice(bytes)?;
        if disk_catalog != value["catalog"] {
            return Err(conflict(
                "legacy Catalog and Session disagree after isolated recovery",
            ));
        }
    }
    let version = value["catalog"]["schema_version"]
        .as_u64()
        .ok_or_else(|| conflict("legacy Catalog schema missing"))?;
    if !matches!(version, 1 | 2) {
        return Err(conflict("unsupported legacy Catalog schema"));
    }
    value["catalog"]["schema_version"] = 2.into();
    let mut retired = value["catalog"]["retired_assets"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    if let Some(tombstones) = value["tombstones"].as_array_mut() {
        for tombstone in tombstones {
            if let Some(assets) = tombstone["assets"].as_array_mut() {
                for asset in assets {
                    if asset.is_object() {
                        let id = asset["id"]
                            .as_str()
                            .ok_or_else(|| conflict("legacy tombstone identity missing"))?
                            .to_owned();
                        if retired.insert(id.clone(), asset.clone()).is_some() {
                            return Err(conflict("duplicate legacy retired identity"));
                        }
                        *asset = id.into();
                    }
                }
            }
        }
    }
    value["catalog"]["retired_assets"] = retired.into();
    let mut state: ProjectResourceState = serde_json::from_value(value)?;
    // Every explicit (owner, revision) reference must have an owned baseline, including
    // retired identities and historical checkpoints. Keep the original source history intact.
    let mut references: BTreeSet<_> = state
        .catalog
        .assets
        .values()
        .chain(state.catalog.retired_assets.values())
        .filter_map(|asset| asset.current_revision.map(|revision| (asset.id, revision)))
        .collect();
    references.extend(state.catalog.checkpoints.values().flat_map(|checkpoint| {
        checkpoint
            .revisions
            .iter()
            .map(|(asset, revision)| (*asset, *revision))
    }));
    let mut mapping = BTreeMap::new();
    for (asset, revision) in references {
        if !state.catalog.assets.contains_key(&asset)
            && !state.catalog.retired_assets.contains_key(&asset)
        {
            return Err(conflict(
                "legacy revision reference has no preserved asset identity",
            ));
        }
        let source = state
            .catalog
            .revisions
            .get(&revision)
            .ok_or_else(|| conflict("legacy referenced revision missing"))?;
        if source.asset_id != asset {
            let mut owned = source.clone();
            owned.id = cell_id::NamespacedIdGenerator::new(*asset.as_raw())
                .derive(format!("legacy/v2/owned-revision/{revision}"));
            owned.asset_id = asset;
            owned.parent = None;
            if state
                .catalog
                .revisions
                .get(&owned.id)
                .is_some_and(|existing| existing != &owned)
            {
                return Err(conflict("legacy owned revision identity collision"));
            }
            mapping.insert((asset, revision), owned.id);
            state.catalog.revisions.insert(owned.id, owned);
        }
    }
    for asset in state
        .catalog
        .assets
        .values_mut()
        .chain(state.catalog.retired_assets.values_mut())
    {
        if let Some(revision) = asset.current_revision {
            asset.current_revision = Some(*mapping.get(&(asset.id, revision)).unwrap_or(&revision));
        }
    }
    for checkpoint in state.catalog.checkpoints.values_mut() {
        for (asset, revision) in &mut checkpoint.revisions {
            *revision = *mapping.get(&(*asset, *revision)).unwrap_or(revision);
        }
    }
    let removed: Vec<_> = state
        .catalog
        .dependencies
        .iter()
        .filter(|edge| state.catalog.retired_assets.contains_key(&edge.source))
        .cloned()
        .collect();
    state
        .catalog
        .dependencies
        .retain(|edge| !state.catalog.retired_assets.contains_key(&edge.source));
    for tombstone in &mut state.tombstones {
        tombstone.dependencies.extend(
            removed
                .iter()
                .filter(|edge| tombstone.assets.contains(&edge.source))
                .cloned(),
        );
    }
    Ok((revision, state))
}

async fn verify_blobs<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
) -> Result<(), ProjectCommitError> {
    for revision in state.catalog.revisions.values() {
        for blob in &revision.blobs {
            let hash = blob.blob.hex();
            let bytes = storage
                .read_async(
                    &vpath(&format!(".cell/objects/{}/{}", &hash[..2], hash))?,
                    &OperationContext::default(),
                )
                .await?;
            if BlobId::for_bytes(&bytes) != blob.blob || bytes.len() as u64 != blob.len {
                return Err(conflict("legacy revision object is corrupt"));
            }
        }
    }
    Ok(())
}
async fn snapshot<S: AsyncStorage>(
    storage: &S,
) -> Result<BTreeMap<String, Vec<u8>>, ProjectCommitError> {
    let mut result = BTreeMap::new();
    let mut budget = 0_u64;
    let mut queue = vec![
        "Content".to_owned(),
        ".cell/objects".to_owned(),
        ".cell/journal/commits".to_owned(),
    ];
    for file in [CATALOG, RESOURCE_STATE_PATH, "project.json"] {
        if let Some(bytes) = read_optional(storage, file).await? {
            budget += bytes.len() as u64;
            result.insert(file.into(), bytes);
        }
    }
    let mut seen = BTreeSet::new();
    while let Some(directory) = queue.pop() {
        if budget > LIMIT || !seen.insert(directory.clone()) || seen.len() > 100_000 {
            return Err(conflict("migration traversal budget exceeded"));
        }
        let entries = match storage.list_async(&vpath(&directory)?).await {
            Ok(entries) => entries,
            Err(StorageError::NotFound(_)) => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            if entry.is_directory {
                queue.push(entry.path.path().to_owned());
            } else {
                budget = budget
                    .checked_add(entry.len)
                    .ok_or_else(|| conflict("migration size overflow"))?;
                if budget > LIMIT || result.len() >= 100_000 {
                    return Err(conflict(
                        "project exceeds in-memory migration budget; staged disk migration required",
                    ));
                }
                let bytes = storage
                    .read_async(
                        &entry.path,
                        &OperationContext::default().with_budget(LIMIT - (budget - entry.len)),
                    )
                    .await?;
                result.insert(entry.path.path().to_owned(), bytes);
            }
        }
    }
    Ok(result)
}
async fn read_optional<S: AsyncStorage>(
    storage: &S,
    path: &str,
) -> Result<Option<Vec<u8>>, ProjectCommitError> {
    match storage
        .read_async(&vpath(path)?, &OperationContext::default())
        .await
    {
        Ok(bytes) => Ok(Some(bytes)),
        Err(StorageError::NotFound(_)) => Ok(None),
        Err(error) => Err(error.into()),
    }
}
fn vpath(path: &str) -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, path)
}
fn object_path(hash: BlobId) -> String {
    format!("{ROOT}/objects/{}", hash.hex())
}
async fn save_object<S: AsyncStorage>(
    storage: &S,
    bytes: &[u8],
) -> Result<BlobId, ProjectCommitError> {
    let hash = BlobId::for_bytes(bytes);
    let path = object_path(hash);
    if let Some(existing) = read_optional(storage, &path).await? {
        if existing != bytes {
            return Err(conflict("migration object changed"));
        }
    } else {
        storage
            .write_atomic_async(&vpath(&path)?, bytes, &OperationContext::default())
            .await?;
    }
    Ok(hash)
}
async fn read_object<S: AsyncStorage>(
    storage: &S,
    hash: BlobId,
) -> Result<Vec<u8>, ProjectCommitError> {
    let bytes = storage
        .read_async(&vpath(&object_path(hash))?, &OperationContext::default())
        .await?;
    if BlobId::for_bytes(&bytes) != hash {
        return Err(conflict("migration object hash mismatch"));
    }
    Ok(bytes)
}
async fn write_intent<S: AsyncStorage>(
    storage: &S,
    intent: &InstallIntent,
) -> Result<(), ProjectCommitError> {
    storage
        .write_atomic_async(
            &vpath(INTENT)?,
            &serde_json::to_vec(intent)?,
            &OperationContext::default(),
        )
        .await
        .map_err(|error| ProjectCommitError::PublishIncomplete {
            id: intent.commit_id,
            message: error.to_string(),
        })
}
async fn apply<S: AsyncStorage>(
    storage: &S,
    mutation: &StorageMutation,
) -> Result<(), ProjectCommitError> {
    match mutation {
        StorageMutation::Write { path, bytes } => {
            storage
                .write_atomic_async(path, bytes, &OperationContext::default())
                .await?
        }
        StorageMutation::Remove { path } => match storage.remove_async(path).await {
            Ok(()) | Err(StorageError::NotFound(_)) => {}
            Err(error) => return Err(error.into()),
        },
    }
    Ok(())
}
fn conflict(message: &str) -> ProjectCommitError {
    ProjectCommitError::RecoveryRequired {
        path: INTENT.into(),
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::CrashStorage;
    use cell_id::SequenceIdGenerator;
    use cell_storage::Storage;
    use std::sync::atomic::Ordering;

    fn legacy_state() -> ProjectResourceState {
        let mut ids = SequenceIdGenerator::default();
        ProjectResourceState::new(
            ResourceCatalog::new(ids.generate(), "Legacy"),
            BTreeMap::new(),
        )
        .unwrap()
    }
    async fn write_legacy<S: AsyncStorage>(storage: &S, state: &ProjectResourceState) {
        let mut catalog = serde_json::to_value(&state.catalog).unwrap();
        catalog["schema_version"] = 1.into();
        catalog.as_object_mut().unwrap().remove("retired_assets");
        let mut raw_state = serde_json::to_value(state).unwrap();
        raw_state["catalog"] = catalog.clone();
        let mut manifest = db::ProjectManifest::new(state.catalog.project_id, "Legacy");
        manifest.format_version = 1;
        for (path, bytes) in [
            (CATALOG, serde_json::to_vec(&catalog).unwrap()),
            (
                RESOURCE_STATE_PATH,
                serde_json::to_vec(
                    &serde_json::json!({"schema_version":1,"revision":0,"state":raw_state}),
                )
                .unwrap(),
            ),
            ("project.json", serde_json::to_vec(&manifest).unwrap()),
            ("Content/unregistered.txt", b"author text".to_vec()),
        ] {
            storage
                .write_atomic_async(&vpath(path).unwrap(), &bytes, &OperationContext::default())
                .await
                .unwrap();
        }
    }
    #[test]
    fn every_migration_write_failure_preserves_backup_and_can_resume() {
        pollster::block_on(async {
            let state = legacy_state();
            let mut count = 1;
            let mut fault = 0;
            while fault <= count {
                let storage = CrashStorage::default();
                write_legacy(&storage, &state).await;
                let before = snapshot(&storage).await.unwrap();
                storage.writes.store(0, Ordering::SeqCst);
                storage.fail_at.store(fault, Ordering::SeqCst);
                let result = open_or_migrate(&storage).await;
                if fault == 0 {
                    result.unwrap();
                    count = storage.writes.load(Ordering::SeqCst);
                    assert!(count > 10);
                } else {
                    assert!(result.is_err(), "fault {fault}");
                }
                storage.fail_at.store(0, Ordering::SeqCst);
                open_or_migrate(&storage).await.unwrap();
                let loaded = load(&storage).await.unwrap();
                assert_eq!(loaded.state, state);
                assert_eq!(loaded.revision, ProjectRevision::INITIAL);
                let intent: InstallIntent = serde_json::from_slice(
                    &read_optional(&storage, INTENT).await.unwrap().unwrap(),
                )
                .unwrap();
                assert!(intent.complete);
                for (path, bytes) in &before {
                    assert_eq!(
                        &read_object(&storage, intent.backup[path]).await.unwrap(),
                        bytes
                    );
                }
                assert_eq!(
                    read_optional(&storage, "Content/unregistered.txt")
                        .await
                        .unwrap()
                        .unwrap(),
                    b"author text"
                );
                let manifest: db::ProjectManifest = serde_json::from_slice(
                    &read_optional(&storage, "project.json")
                        .await
                        .unwrap()
                        .unwrap(),
                )
                .unwrap();
                assert_eq!(manifest.format_version, 2);
                let barrier: serde_json::Value = serde_json::from_slice(
                    &read_optional(&storage, CATALOG).await.unwrap().unwrap(),
                )
                .unwrap();
                assert_eq!(barrier["schema_version"], 0);
                let count_before_read = storage.writes.load(Ordering::SeqCst);
                load(&storage).await.unwrap();
                assert_eq!(storage.writes.load(Ordering::SeqCst), count_before_read);
                fault += 1;
            }
        });
    }
    #[test]
    fn legacy_stale_applying_is_reconstructed_in_isolation_and_forks_are_rejected() {
        pollster::block_on(async {
            let state = legacy_state();
            for fork in [false, true] {
                let storage = MemoryStorage::default();
                write_legacy(&storage, &state).await;
                let mut staging =
                    ProjectStaging::new(BorrowedStorage(&storage), SequenceIdGenerator::new(100));
                let mut next = state.clone();
                next.folders.insert(AssetPath::new("One").unwrap());
                let a = staging
                    .prepare(
                        crate::ProjectCommitPlan::for_resource_state(
                            ProjectRevision::new(0),
                            ProjectRevision::new(1),
                            &next,
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                staging.publish(a).await.unwrap();
                let mut later = next.clone();
                later.folders.insert(AssetPath::new("Two").unwrap());
                let b = staging
                    .prepare(
                        crate::ProjectCommitPlan::for_resource_state(
                            ProjectRevision::new(if fork { 0 } else { 1 }),
                            ProjectRevision::new(if fork { 1 } else { 2 }),
                            &later,
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                staging.publish(b).await.unwrap();
                let path = format!(".cell/journal/commits/{}/commit.json", a.id.as_raw());
                let mut first: serde_json::Value =
                    serde_json::from_slice(&read_optional(&storage, &path).await.unwrap().unwrap())
                        .unwrap();
                first["phase"] = "applying".into();
                storage
                    .write_atomic(
                        &vpath(&path).unwrap(),
                        &serde_json::to_vec(&first).unwrap(),
                        &OperationContext::default(),
                    )
                    .unwrap();
                let before = snapshot(&storage).await.unwrap();
                if fork {
                    assert!(open_or_migrate(&storage).await.is_err());
                    assert_eq!(snapshot(&storage).await.unwrap(), before);
                    assert!(read_optional(&storage, INTENT).await.unwrap().is_none());
                } else {
                    open_or_migrate(&storage).await.unwrap();
                    let loaded = load(&storage).await.unwrap();
                    assert_eq!(loaded.state, later);
                    assert_eq!(loaded.revision.value(), 2);
                }
            }
        });
    }
    #[test]
    fn desktop_v1_open_migrates_then_read_only_reopens_without_writes() {
        pollster::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("Legacy.cell");
            let state = legacy_state();
            db::ProjectWorkspace::create(
                &root,
                db::ProjectManifest::new(state.catalog.project_id, "Legacy"),
            )
            .unwrap();
            let storage = cell_storage::DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &root)
                .build()
                .unwrap();
            write_legacy(&storage, &state).await;
            assert!(db::ProjectWorkspace::open(&root).is_err());
            assert!(db::ProjectWorkspace::open_for_migration(&root).is_ok());
            let session =
                crate::DesktopProjectSession::open(&root, crate::ProjectAccessMode::Writable)
                    .await
                    .unwrap();
            let generation = session.revision();
            assert_eq!(session.manifest().format_version, 2);
            drop(session);
            let head = std::fs::read(root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();
            let read_only =
                crate::DesktopProjectSession::open(&root, crate::ProjectAccessMode::ReadOnly)
                    .await
                    .unwrap();
            assert_eq!(read_only.revision(), generation);
            assert_eq!(
                std::fs::read(root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
                head
            );
            assert_eq!(read_only.access_mode(), crate::ProjectAccessMode::ReadOnly);
        });
    }

    #[test]
    fn migration_converts_tombstone_identity_without_erasing_revision_or_checkpoint() {
        let mut ids = SequenceIdGenerator::default();
        let mut state = legacy_state();
        let asset = ids.generate::<AssetId>();
        let revision = ids.generate::<db::AssetRevisionId>();
        let checkpoint = ids.generate::<db::ProjectCheckpointId>();
        let author = ids.generate();
        let record = db::AssetRecord {
            id: asset,
            kind: db::AssetKind::Binary,
            path: AssetPath::new("saved.txt").unwrap(),
            display_name: "saved".into(),
            tags: BTreeSet::new(),
            current_revision: Some(revision),
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        };
        state.catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: asset,
                parent: None,
                author,
                created_at: chrono::Utc::now(),
                message: "permanent".into(),
                blobs: vec![],
            },
        );
        state.catalog.checkpoints.insert(
            checkpoint,
            db::ProjectCheckpoint {
                id: checkpoint,
                author,
                created_at: chrono::Utc::now(),
                message: "keep".into(),
                revisions: [(asset, revision)].into(),
            },
        );
        let mut value = serde_json::to_value(state).unwrap();
        value["catalog"]["schema_version"] = 1.into();
        value["tombstones"] = serde_json::json!([{"target":{"entry":"asset","id":asset},"folders":[],"assets":[record],"entrypoints":{}}]);
        let mut files = BTreeMap::new();
        files.insert(
            CATALOG.into(),
            serde_json::to_vec(&value["catalog"]).unwrap(),
        );
        files.insert(
            RESOURCE_STATE_PATH.into(),
            serde_json::to_vec(&serde_json::json!({"schema_version":1,"revision":5,"state":value}))
                .unwrap(),
        );
        let (generation, upgraded) = convert_legacy(&files).unwrap();
        upgraded.validate().unwrap();
        assert_eq!(generation.value(), 5);
        assert_eq!(upgraded.tombstones[0].assets, vec![asset]);
        assert!(upgraded.catalog.retired_assets.contains_key(&asset));
        assert!(upgraded.catalog.revisions.contains_key(&revision));
        assert!(upgraded.catalog.checkpoints.contains_key(&checkpoint));
    }
    #[test]
    fn legacy_foreign_checkpoint_and_retired_baselines_share_stable_owned_mapping() {
        let mut ids = SequenceIdGenerator::new(40_000);
        let mut state = legacy_state();
        let source = ids.generate::<AssetId>();
        let copy = ids.generate::<AssetId>();
        let revision = ids.generate::<db::AssetRevisionId>();
        let checkpoint = ids.generate::<db::ProjectCheckpointId>();
        let author = ids.generate();
        let now = chrono::Utc::now();
        let original = db::AssetRecord {
            id: source,
            kind: db::AssetKind::Binary,
            path: AssetPath::new("source.bin").unwrap(),
            display_name: "source".into(),
            tags: Default::default(),
            current_revision: Some(revision),
            created_at: now,
            updated_at: now,
        };
        state.catalog.assets.insert(source, original.clone());
        let mut duplicate = original;
        duplicate.id = copy;
        duplicate.path = AssetPath::new("copy.bin").unwrap();
        state.catalog.retired_assets.insert(copy, duplicate);
        state.catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: source,
                parent: None,
                author,
                created_at: now,
                message: "preserved".into(),
                blobs: vec![],
            },
        );
        state.catalog.checkpoints.insert(
            checkpoint,
            db::ProjectCheckpoint {
                id: checkpoint,
                author,
                created_at: now,
                message: "copies".into(),
                revisions: [(source, revision), (copy, revision)].into(),
            },
        );
        let mut value = serde_json::to_value(state).unwrap();
        value["catalog"]["schema_version"] = 1.into();
        let files = BTreeMap::from([
            (
                CATALOG.into(),
                serde_json::to_vec(&value["catalog"]).unwrap(),
            ),
            (
                RESOURCE_STATE_PATH.into(),
                serde_json::to_vec(
                    &serde_json::json!({"schema_version":1,"revision":5,"state":value}),
                )
                .unwrap(),
            ),
        ]);
        let (_, first) = convert_legacy(&files).unwrap();
        let (_, second) = convert_legacy(&files).unwrap();
        first.validate().unwrap();
        assert_eq!(first, second);
        let owned = first.catalog.retired_assets[&copy]
            .current_revision
            .unwrap();
        assert_ne!(owned, revision);
        assert_eq!(first.catalog.revisions[&owned].asset_id, copy);
        assert_eq!(
            first.catalog.checkpoints[&checkpoint].revisions[&copy],
            owned
        );
        assert_eq!(
            first.catalog.checkpoints[&checkpoint].revisions[&source],
            revision
        );
        assert_eq!(first.catalog.revisions[&revision].asset_id, source);
    }
    #[test]
    fn legacy_staging_rejects_all_mutating_entrypoints_on_managed_project() {
        pollster::block_on(async {
            let storage = MemoryStorage::default();
            let state = legacy_state();
            initialize(&storage, ProjectRevision::INITIAL, &state)
                .await
                .unwrap();
            let mut staging =
                ProjectStaging::new(BorrowedStorage(&storage), SequenceIdGenerator::default());
            let plan = crate::ProjectCommitPlan::new(0, 1)
                .write(vpath("Content/x").unwrap(), b"x".to_vec());
            assert!(staging.prepare(plan).await.is_err());
            let id = SystemIdGenerator.generate();
            assert!(
                staging
                    .publish(crate::PreparedProjectCommit { id })
                    .await
                    .is_err()
            );
            assert!(staging.revert(id).await.is_err());
            assert!(staging.reapply(id).await.is_err());
            assert!(staging.recover().await.is_err());
            load(&storage).await.unwrap();
        });
    }
}
