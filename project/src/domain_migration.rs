//! Restartable, project-wide author-format barrier. Domain adapters only convert isolated bytes.
use crate::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_permission::PrincipalContext;
use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
use db::{AssetId, AssetRevision, BlobId, BlobReference, ProjectCheckpoint};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const ACTIVE: &str = ".cell/domain-migrations/active.json";
const LIMIT: usize = 256 * 1024 * 1024;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DomainMigrationEntry {
    pub asset: AssetId,
    pub retired: bool,
    pub image: String,
    pub from_schema: u32,
    pub to_schema: u32,
    pub before: BlobId,
    pub after: BlobId,
    pub identity_map: BTreeMap<String, String>,
}

pub struct ProjectDomainMigrationPlan {
    pub(crate) id: ProjectCommandId,
    pub(crate) principal: PrincipalContext,
    pub(crate) head: publication::ProjectHead,
    pub(crate) before: ProjectResourceState,
    pub(crate) after: ProjectResourceState,
    pub(crate) history: Vec<u8>,
    pub(crate) selected_assets: Vec<AssetId>,
    pub(crate) author_stamp: Option<(u64, usize, u64)>,
    pub(crate) label: String,
    estimated_size: usize,
    objects: BTreeMap<BlobId, Vec<u8>>,
    backups: BTreeMap<BlobId, Vec<u8>>,
    entries: Vec<DomainMigrationEntry>,
    checkpoint: db::ProjectCheckpointId,
    relation_objects: BTreeMap<BlobId, u64>,
    target_epoch: u32,
    manifest_before: Option<BlobId>,
}
impl ProjectDomainMigrationPlan {
    pub fn entries(&self) -> &[DomainMigrationEntry] {
        &self.entries
    }
    pub fn checkpoint(&self) -> db::ProjectCheckpointId {
        self.checkpoint
    }
    pub fn expected_revision(&self) -> ProjectRevision {
        ProjectRevision::new(self.head.generation)
    }
    pub fn needs_migration(&self) -> bool {
        self.head.schema_version < self.target_epoch || !self.entries.is_empty()
    }
    pub fn target_epoch(&self) -> u32 {
        self.target_epoch
    }
    pub fn history_backup_bytes(&self) -> usize {
        self.history.len()
    }
    pub fn estimated_size_bytes(&self) -> usize {
        self.estimated_size
    }
}

/// Extend the existing explicit migration plan; no alternate migration writer is introduced.
pub(crate) fn upgrade_settings_plan(
    plan: &mut ProjectDomainMigrationPlan,
    manifest: &db::ProjectManifest,
    hash: BlobId,
    bytes: Vec<u8>,
) -> Result<(), ProjectCommandError> {
    if manifest.project_id != plan.before.catalog.project_id {
        return Err(invalid("settings migration identity mismatch"));
    }
    if BlobId::for_bytes(&bytes) != hash {
        return Err(invalid("project.json changed during migration preparation"));
    }
    if plan.after.catalog.project_metadata.is_none() {
        plan.after.catalog.project_metadata = Some(manifest.settings().metadata());
        let mut mirror = manifest.clone();
        mirror.apply_settings(&crate::history::settings::current_settings(&plan.after));
        mirror.entrypoints.clone_from(&plan.after.entrypoints);
        mirror.updated_at = plan.after.catalog.updated_at;
        plan.after.catalog.project_manifest_hash = Some(BlobId::for_bytes(
            &crate::publication::readable_json_bytes(&mirror).map_err(command)?,
        ));
    }
    plan.manifest_before = Some(hash);
    plan.backups.insert(hash, bytes);
    plan.target_epoch = plan.target_epoch.max(crate::PROJECT_SETTINGS_EPOCH);
    plan.label = "升级项目设置格式".into();
    plan.estimated_size = plan
        .estimated_size
        .saturating_add(serde_json::to_vec(manifest).map_err(command)?.len());
    if plan.estimated_size > LIMIT {
        return Err(invalid("settings migration exceeds backup budget"));
    }
    plan.after.validate().map_err(command)?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Intent {
    schema: u32,
    id: ProjectCommandId,
    head: publication::ProjectHead,
    before: BlobId,
    after: BlobId,
    history: BlobId,
    objects: Vec<BlobId>,
    backups: Vec<BlobId>,
    entries: Vec<DomainMigrationEntry>,
    checkpoint: db::ProjectCheckpointId,
    complete: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    relation_objects: BTreeMap<BlobId, u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_epoch: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    manifest_before: Option<BlobId>,
}
impl Intent {
    fn validate_schema(&self) -> Result<(), ProjectCommitError> {
        if !matches!(self.schema, 1..=14)
            || (self.schema < 12 && self.manifest_before.is_some())
            || (self.schema == 1 && !self.relation_objects.is_empty())
            || (self.schema < 3 && (self.target_epoch.is_some() || self.head.schema_version > 4))
            || (self.schema == 3 && (self.target_epoch != Some(5) || self.head.schema_version > 5))
            || (self.schema == 4 && (self.target_epoch != Some(6) || self.head.schema_version > 6))
            || (self.schema == 5 && (self.target_epoch != Some(7) || self.head.schema_version > 7))
            || (self.schema == 6 && (self.target_epoch != Some(8) || self.head.schema_version > 8))
            || (self.schema == 7 && (self.target_epoch != Some(9) || self.head.schema_version > 9))
            || (self.schema == 8
                && (self.target_epoch != Some(10) || self.head.schema_version > 10))
            || (self.schema == 9
                && (self.target_epoch != Some(11) || self.head.schema_version > 11))
            || (self.schema == 10
                && (self.target_epoch != Some(12) || self.head.schema_version > 12))
            || (self.schema == 11
                && (self.target_epoch != Some(13) || self.head.schema_version > 13))
            || (self.schema == 12
                && (self.target_epoch != Some(14) || self.head.schema_version > 14))
            || (self.schema == 14
                && (self.target_epoch != Some(16) || self.head.schema_version > 16))
            || (self.schema == 13
                && (self.target_epoch != Some(15) || self.head.schema_version > 15))
        {
            return Err(conflict("unsupported domain migration intent"));
        }
        Ok(())
    }
    fn effective_epoch(&self) -> u32 {
        self.target_epoch.unwrap_or(self.head.schema_version.max(3))
    }
}
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn command(error: impl std::fmt::Display) -> ProjectCommandError {
    invalid(error.to_string())
}
fn conflict(message: impl Into<String>) -> ProjectCommitError {
    ProjectCommitError::RecoveryRequired {
        path: ACTIVE.into(),
        message: message.into(),
    }
}
fn path(value: &str) -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, value)
}
fn object_path(hash: BlobId) -> String {
    format!(".cell/domain-migrations/objects/{}", hash.hex())
}
async fn optional<S: AsyncStorage>(
    storage: &S,
    name: &str,
) -> Result<Option<Vec<u8>>, ProjectCommitError> {
    let path = path(name)?;
    match storage.metadata_async(&path).await {
        Ok(metadata) if metadata.len > LIMIT as u64 || metadata.is_directory => {
            return Err(conflict(
                "migration object exceeds budget or is a directory",
            ));
        }
        Ok(_) => {}
        Err(StorageError::NotFound(_)) => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let bytes = storage
        .read_async(&path, &OperationContext::default())
        .await?;
    if bytes.len() > LIMIT {
        return Err(conflict("migration object exceeds budget"));
    }
    Ok(Some(bytes))
}
async fn save<S: AsyncStorage>(storage: &S, bytes: &[u8]) -> Result<BlobId, ProjectCommitError> {
    if bytes.len() > LIMIT {
        return Err(conflict("migration backup exceeds 256 MiB"));
    }
    let hash = BlobId::for_bytes(bytes);
    let name = object_path(hash);
    if let Some(existing) = optional(storage, &name).await? {
        if existing != bytes {
            return Err(conflict("migration backup hash collision or corruption"));
        }
    } else {
        storage
            .write_atomic_async(&path(&name)?, bytes, &OperationContext::default())
            .await?;
    }
    Ok(hash)
}
async fn object<S: AsyncStorage>(storage: &S, hash: BlobId) -> Result<Vec<u8>, ProjectCommitError> {
    let bytes = optional(storage, &object_path(hash))
        .await?
        .ok_or_else(|| conflict("missing migration backup object"))?;
    if BlobId::for_bytes(&bytes) != hash {
        return Err(conflict("corrupt migration backup object"));
    }
    Ok(bytes)
}
pub(crate) async fn pending<S: AsyncStorage>(storage: &S) -> Result<bool, ProjectCommitError> {
    Ok(match optional(storage, ACTIVE).await? {
        Some(bytes) => {
            let intent: Intent = serde_json::from_slice(&bytes)?;
            intent.validate_schema()?;
            !intent.complete
        }
        None => false,
    })
}

fn working_copy(state: &ProjectResourceState, asset: AssetId) -> Option<&ProjectWorkingCopy> {
    state.working_copies.get(&asset).or_else(|| {
        state
            .tombstones
            .iter()
            .find_map(|tombstone| tombstone.working_copies.get(&asset))
    })
}
fn set_working_copy(state: &mut ProjectResourceState, asset: AssetId, copy: ProjectWorkingCopy) {
    if state.catalog.assets.contains_key(&asset) {
        state.working_copies.insert(asset, copy);
    } else if let Some(tombstone) = state
        .tombstones
        .iter_mut()
        .find(|tombstone| tombstone.assets.contains(&asset))
    {
        tombstone.working_copies.insert(asset, copy);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn prepare<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    principal: PrincipalContext,
    assets: &[AssetId],
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    history: Vec<u8>,
) -> Result<ProjectDomainMigrationPlan, ProjectCommandError> {
    crate::external_plan::authorize(state, &principal, "project.migrate", None)?;
    crate::external_plan::authorize(state, &principal, "project.checkpoint", None)?;
    let selected: BTreeSet<_> = assets.iter().copied().collect();
    if selected.len() != assets.len() || selected.len() > 4096 {
        return Err(invalid("migration needs at most 4096 distinct assets"));
    }
    for asset in state
        .catalog
        .assets
        .values()
        .filter(|asset| asset.current_revision.is_some())
    {
        crate::external_plan::authorize(state, &principal, "asset.view", Some(asset.id))?;
    }
    if pending(storage).await.map_err(command)? {
        return Err(invalid("recover the pending domain migration first"));
    }
    let publisher = publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
    let (head, catalog, session) = publisher
        .load_state()
        .await
        .map_err(command)?
        .ok_or_else(|| invalid("managed Head missing"))?;
    if head.generation != revision.value()
        || serde_json::from_slice::<db::ResourceCatalog>(&catalog).map_err(command)?
            != state.catalog
        || !crate::managed::session_matches(&session, state, revision).map_err(command)?
    {
        return Err(invalid("migration source differs from Head"));
    }
    if head.generation.checked_add(2).is_none() {
        return Err(invalid("migration generation overflow"));
    }
    let id: ProjectCommandId = SystemIdGenerator.generate();
    let ids = NamespacedIdGenerator::new(*id.as_raw());
    let mut after = state.clone();
    let mut target_epoch = head.schema_version.max(3);
    for adapter in adapters {
        target_epoch = target_epoch.max(adapter.minimum_project_epoch());
    }
    let checkpoint = ids.derive("domain-migration/checkpoint");
    after.catalog.checkpoints.insert(
        checkpoint,
        ProjectCheckpoint {
            id: checkpoint,
            author: principal.principal(),
            created_at: chrono::Utc::now(),
            message: "Before author identity migration (restore in an isolated legacy project)"
                .into(),
            revisions: state
                .catalog
                .assets
                .values()
                .filter_map(|asset| asset.current_revision.map(|revision| (asset.id, revision)))
                .collect(),
        },
    );
    let mut objects = BTreeMap::new();
    let mut backups = BTreeMap::new();
    let mut entries = Vec::new();
    let mut size = history
        .len()
        .saturating_add(serde_json::to_vec(state).map_err(command)?.len());
    if size > LIMIT {
        return Err(invalid("migration state/history backup exceeds 256 MiB"));
    }
    for asset in &selected {
        let asset = *asset;
        for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
            crate::external_plan::authorize(state, &principal, capability, Some(asset))?;
        }
        let record = state
            .catalog
            .assets
            .get(&asset)
            .or_else(|| state.catalog.retired_assets.get(&asset))
            .ok_or_else(|| invalid("migration asset missing"))?;
        let adapter = adapters
            .iter()
            .find(|adapter| adapter.supports(&record.kind))
            .ok_or_else(|| invalid("migration domain adapter missing"))?;
        let retired = state.catalog.retired_assets.contains_key(&asset);
        let mut baseline_migrated = false;
        let mut baseline_hash = None;
        if let Some(revision) = record.current_revision {
            let blob = state.catalog.revisions[&revision]
                .blobs
                .iter()
                .find(|blob| blob.role == "content")
                .ok_or_else(|| invalid("saved asset lacks primary content"))?;
            let hex = blob.blob.hex();
            let bytes = crate::external_plan::read_optional(
                storage,
                &format!(".cell/objects/{}/{hex}", &hex[..2]),
            )
            .await?
            .ok_or_else(|| invalid("saved migration source missing"))?;
            if BlobId::for_bytes(&bytes) != blob.blob || bytes.len() as u64 != blob.len {
                return Err(invalid("saved migration source hash mismatch"));
            }
            baseline_hash = Some(blob.blob);
            if let Some(migration) = adapter.migrate_document(asset, &bytes)? {
                target_epoch = target_epoch.max(adapter.minimum_document_epoch(&migration.bytes)?);
                crate::transaction::require_content_only_revision(
                    &state.catalog.revisions[&revision],
                )?;
                let hash = BlobId::for_bytes(&migration.bytes);
                size = size
                    .saturating_add(bytes.len())
                    .saturating_add(migration.bytes.len());
                backups.insert(blob.blob, bytes);
                entries.push(DomainMigrationEntry {
                    asset,
                    retired,
                    image: "saved".into(),
                    from_schema: migration.from_schema,
                    to_schema: migration.to_schema,
                    before: blob.blob,
                    after: hash,
                    identity_map: migration.identity_map,
                });
                let new_revision = ids.derive(format!("domain-migration/revision/{asset}"));
                after.catalog.revisions.insert(
                    new_revision,
                    AssetRevision {
                        id: new_revision,
                        asset_id: asset,
                        parent: Some(revision),
                        author: principal.principal(),
                        created_at: chrono::Utc::now(),
                        message: "Migrate persistent author identities".into(),
                        blobs: vec![BlobReference {
                            role: "content".into(),
                            blob: hash,
                            len: migration.bytes.len() as u64,
                        }],
                    },
                );
                if retired {
                    after
                        .catalog
                        .retired_assets
                        .get_mut(&asset)
                        .expect("known retired asset")
                        .current_revision = Some(new_revision);
                } else {
                    after
                        .catalog
                        .assets
                        .get_mut(&asset)
                        .expect("known asset")
                        .current_revision = Some(new_revision);
                }
                objects.insert(hash, migration.bytes);
                baseline_migrated = true;
            } else {
                target_epoch = target_epoch.max(adapter.minimum_document_epoch(&bytes)?);
            }
        }
        if let Some(copy) = working_copy(state, asset) {
            if !copy.dirty
                && baseline_hash.is_some_and(|hash| BlobId::for_bytes(&copy.bytes) != hash)
            {
                return Err(invalid("clean draft disagrees with saved baseline"));
            }
            match adapter.migrate_document(asset, &copy.bytes)? {
                Some(migration) => {
                    target_epoch =
                        target_epoch.max(adapter.minimum_document_epoch(&migration.bytes)?);
                    if baseline_hash.is_some() && !baseline_migrated {
                        return Err(invalid(
                            "mixed author epochs require an explicit recovery mapping",
                        ));
                    }
                    let before = BlobId::for_bytes(&copy.bytes);
                    let hash = BlobId::for_bytes(&migration.bytes);
                    backups.insert(before, copy.bytes.as_ref().clone());
                    backups.insert(hash, migration.bytes.clone());
                    entries.push(DomainMigrationEntry {
                        asset,
                        retired,
                        image: "working-copy".into(),
                        from_schema: migration.from_schema,
                        to_schema: migration.to_schema,
                        before,
                        after: hash,
                        identity_map: migration.identity_map,
                    });
                    size = size.saturating_add(migration.bytes.len());
                    set_working_copy(
                        &mut after,
                        asset,
                        ProjectWorkingCopy {
                            domain: adapter.domain().to_string(),
                            revision: copy
                                .revision
                                .checked_add(1)
                                .ok_or_else(|| invalid("working copy revision overflow"))?,
                            bytes: migration.bytes.into(),
                            dirty: copy.dirty,
                        },
                    );
                }
                None if baseline_migrated => {
                    return Err(invalid(
                        "mixed saved/draft author epochs require an explicit recovery mapping",
                    ));
                }
                None => {
                    target_epoch = target_epoch.max(adapter.minimum_document_epoch(&copy.bytes)?);
                }
            }
        } else if baseline_hash.is_none() && record.current_revision.is_none() {
            // Newly created domain assets have no persisted image yet: the normal read path
            // materializes the adapter's initial document on demand. An explicit runtime
            // migration must retain that same document at the migrated schema, otherwise the
            // project epoch and the first subsequent edit would disagree. It remains dirty
            // until the author explicitly saves it, because no Content baseline existed.
            let initial = adapter.create_document(asset)?;
            adapter.validate_document(&initial)?;
            target_epoch = target_epoch.max(adapter.minimum_document_epoch(&initial)?);
            if let Some(migration) = adapter.migrate_document(asset, &initial)? {
                target_epoch = target_epoch.max(adapter.minimum_document_epoch(&migration.bytes)?);
                let before = BlobId::for_bytes(&initial);
                let hash = BlobId::for_bytes(&migration.bytes);
                backups.insert(before, initial);
                backups.insert(hash, migration.bytes.clone());
                entries.push(DomainMigrationEntry {
                    asset,
                    retired,
                    image: "initial".into(),
                    from_schema: migration.from_schema,
                    to_schema: migration.to_schema,
                    before,
                    after: hash,
                    identity_map: migration.identity_map,
                });
                size = size.saturating_add(migration.bytes.len());
                set_working_copy(
                    &mut after,
                    asset,
                    ProjectWorkingCopy {
                        domain: adapter.domain().to_string(),
                        revision: 0,
                        bytes: migration.bytes.into(),
                        dirty: true,
                    },
                );
            }
        }
        if size > LIMIT {
            return Err(invalid(
                "domain migration exceeds 256 MiB; split the selected batch",
            ));
        }
    }
    let total = history
        .len()
        .saturating_add(serde_json::to_vec(state).map_err(command)?.len())
        .saturating_add(serde_json::to_vec(&after).map_err(command)?.len())
        .saturating_add(objects.values().map(Vec::len).sum::<usize>())
        .saturating_add(backups.values().map(Vec::len).sum::<usize>());
    if total > LIMIT {
        return Err(invalid("complete migration backup exceeds 256 MiB"));
    }
    after.catalog.updated_at = chrono::Utc::now().max(state.catalog.updated_at);
    after.validate().map_err(command)?;
    let relations = crate::domain_relations::validate_candidate(
        storage,
        &after,
        &principal,
        adapters,
        &objects,
        &OperationContext::default(),
    )
    .await?;
    target_epoch = target_epoch.max(relations.minimum_epoch);
    if !(3..=16).contains(&target_epoch) {
        return Err(invalid("unsupported migration target epoch"));
    }
    verify_existing_relations(storage, state, &relations.objects).await?;
    if publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage))
        .head()
        .await
        .map_err(command)?
        != Some(head.clone())
    {
        return Err(invalid(
            "migration Head changed during domain relation validation",
        ));
    }
    Ok(ProjectDomainMigrationPlan {
        id,
        principal,
        head,
        before: state.clone(),
        after,
        history,
        selected_assets: selected.into_iter().collect(),
        author_stamp: None,
        label: "Migrate persistent author identities".into(),
        estimated_size: total,
        objects,
        backups,
        entries,
        checkpoint,
        relation_objects: relations.objects,
        target_epoch,
        manifest_before: None,
    })
}

async fn verify_existing_relations<S: AsyncStorage>(
    storage: &S,
    before: &ProjectResourceState,
    objects: &BTreeMap<BlobId, u64>,
) -> Result<(), ProjectCommandError> {
    if objects.is_empty() {
        return Ok(());
    }
    let existing: BTreeMap<_, _> = before
        .catalog
        .revisions
        .values()
        .flat_map(|revision| &revision.blobs)
        .filter_map(|blob| objects.get(&blob.blob).map(|len| (blob.blob, *len)))
        .collect();
    crate::domain_relations::verify_stored_objects(storage, &existing, &OperationContext::default())
        .await
}

pub(crate) async fn validate_plan_relations<S: AsyncStorage>(
    storage: &S,
    plan: &ProjectDomainMigrationPlan,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
) -> Result<(), ProjectCommandError> {
    let evidence = crate::domain_relations::validate_candidate(
        storage,
        &plan.after,
        &plan.principal,
        adapters,
        &plan.objects,
        &OperationContext::default(),
    )
    .await?;
    if evidence.objects != plan.relation_objects || evidence.minimum_epoch > plan.target_epoch {
        return Err(invalid(
            "migration domain relation inputs changed after preparation",
        ));
    }
    for entry in &plan.entries {
        let record = plan
            .after
            .catalog
            .assets
            .get(&entry.asset)
            .or_else(|| plan.after.catalog.retired_assets.get(&entry.asset))
            .ok_or_else(|| invalid("migrated asset missing"))?;
        let adapter = adapters
            .iter()
            .find(|adapter| adapter.supports(&record.kind))
            .ok_or_else(|| invalid("migrated domain adapter missing"))?;
        let bytes = plan
            .objects
            .get(&entry.after)
            .or_else(|| plan.backups.get(&entry.after))
            .ok_or_else(|| invalid("migrated image missing"))?;
        if adapter.minimum_document_epoch(bytes)? > plan.target_epoch {
            return Err(invalid("migrated image requires a newer project epoch"));
        }
    }
    verify_existing_relations(storage, &plan.before, &evidence.objects).await
}

pub(crate) async fn install<S: AsyncStorage>(
    storage: &S,
    plan: ProjectDomainMigrationPlan,
) -> Result<(), ProjectCommitError> {
    if pending(storage).await? {
        return Err(conflict("another migration is pending"));
    }
    let publisher = publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
    if publisher.head().await? != Some(plan.head.clone()) {
        return Err(conflict("migration Head changed before backup"));
    }
    if let Some(expected) = plan.manifest_before {
        if optional(storage, "project.json")
            .await?
            .map(|bytes| BlobId::for_bytes(&bytes))
            != Some(expected)
        {
            return Err(conflict("project.json changed before settings migration"));
        }
    }
    let before = save(storage, &serde_json::to_vec(&plan.before)?).await?;
    let after = save(storage, &serde_json::to_vec(&plan.after)?).await?;
    let history = save(storage, &plan.history).await?;
    for bytes in plan.objects.values().chain(plan.backups.values()) {
        save(storage, bytes).await?;
    }
    storage.flush_async(StorageScheme::Project).await?;
    let intent = Intent {
        // Older recovery code ignores unknown fields. A distinct intent schema is
        // necessary before publishing a barrier, not only in the final Head format.
        schema: if plan.target_epoch >= 16 {
            14
        } else if plan.target_epoch >= 15 {
            13
        } else if plan.target_epoch >= 14 {
            12
        } else if plan.target_epoch >= 13 {
            11
        } else if plan.target_epoch >= 12 {
            10
        } else if plan.target_epoch >= 11 {
            9
        } else if plan.target_epoch >= 10 {
            8
        } else if plan.target_epoch >= 9 {
            7
        } else if plan.target_epoch >= 8 {
            6
        } else if plan.target_epoch >= 7 {
            5
        } else if plan.target_epoch >= 6 {
            4
        } else if plan.target_epoch >= 5 {
            3
        } else if plan.relation_objects.is_empty() {
            1
        } else {
            2
        },
        id: plan.id,
        head: plan.head,
        before,
        after,
        history,
        objects: plan.objects.keys().copied().collect(),
        backups: plan.backups.keys().copied().collect(),
        entries: plan.entries,
        checkpoint: plan.checkpoint,
        complete: false,
        relation_objects: plan.relation_objects,
        target_epoch: (plan.target_epoch >= 5).then_some(plan.target_epoch),
        manifest_before: plan.manifest_before,
    };
    storage
        .write_atomic_async(
            &path(ACTIVE)?,
            &serde_json::to_vec(&intent)?,
            &OperationContext::default(),
        )
        .await?;
    storage.flush_async(StorageScheme::Project).await?;
    recover(storage).await
}

pub(crate) async fn recover<S: AsyncStorage>(storage: &S) -> Result<(), ProjectCommitError> {
    let Some(bytes) = optional(storage, ACTIVE).await? else {
        return Ok(());
    };
    let mut intent: Intent = serde_json::from_slice(&bytes)?;
    intent.validate_schema()?;
    if intent.complete {
        return Ok(());
    }
    let before: ProjectResourceState =
        serde_json::from_slice(&object(storage, intent.before).await?)?;
    let after: ProjectResourceState =
        serde_json::from_slice(&object(storage, intent.after).await?)?;
    let original_catalog = optional(
        storage,
        &format!(
            ".cell/publication/objects/{}",
            intent.head.catalog_hash.hex()
        ),
    )
    .await?
    .ok_or_else(|| conflict("original Head catalog missing"))?;
    let original_session = optional(
        storage,
        &format!(
            ".cell/publication/objects/{}",
            intent.head.session_hash.hex()
        ),
    )
    .await?
    .ok_or_else(|| conflict("original Head session missing"))?;
    if BlobId::for_bytes(&original_catalog) != intent.head.catalog_hash
        || BlobId::for_bytes(&original_session) != intent.head.session_hash
        || serde_json::from_slice::<db::ResourceCatalog>(&original_catalog)? != before.catalog
        || !crate::managed::session_matches(
            &original_session,
            &before,
            ProjectRevision::new(intent.head.generation),
        )?
        || before.catalog.project_id != after.catalog.project_id
        || before.catalog.policies != after.catalog.policies
    {
        return Err(conflict(
            "migration source does not match its original Head",
        ));
    }
    before
        .validate()
        .map_err(|error| conflict(error.to_string()))?;
    after
        .validate()
        .map_err(|error| conflict(error.to_string()))?;
    object(storage, intent.history).await?;
    for hash in &intent.backups {
        object(storage, *hash).await?;
    }
    let mut objects = BTreeMap::new();
    for hash in &intent.objects {
        objects.insert(*hash, object(storage, *hash).await?);
    }
    let barrier_generation = intent
        .head
        .generation
        .checked_add(1)
        .ok_or_else(|| conflict("migration generation overflow"))?;
    let final_generation = barrier_generation
        .checked_add(1)
        .ok_or_else(|| conflict("migration generation overflow"))?;
    let mut barrier_state = before.clone();
    let checkpoint = after
        .catalog
        .checkpoints
        .get(&intent.checkpoint)
        .ok_or_else(|| conflict("migration checkpoint missing"))?
        .clone();
    barrier_state
        .catalog
        .checkpoints
        .insert(intent.checkpoint, checkpoint);
    let publisher = publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
    if publisher.head().await? == Some(intent.head.clone()) {
        let id = NamespacedIdGenerator::new(*intent.id.as_raw()).derive("domain-migration/barrier");
        let ready = publisher
            .prepare_format_barrier(
                id,
                &intent.head,
                barrier_generation,
                &serde_json::to_vec(&barrier_state.catalog)?,
                &crate::session_refs::persist_for_epoch(
                    storage,
                    &barrier_state,
                    ProjectRevision::new(barrier_generation),
                    intent.head.schema_version,
                )
                .await?,
                intent.effective_epoch(),
            )
            .await?;
        publisher.publish(ready).await?;
    }
    publisher.recover().await?;
    let (head, catalog, session) = publisher
        .load_state()
        .await?
        .ok_or_else(|| conflict("migration Head missing"))?;
    if head.schema_version != intent.effective_epoch() {
        return Err(conflict("author migration barrier is absent"));
    }
    if head.generation == barrier_generation {
        if serde_json::from_slice::<db::ResourceCatalog>(&catalog)? != barrier_state.catalog
            || !crate::managed::session_matches(
                &session,
                &barrier_state,
                ProjectRevision::new(barrier_generation),
            )?
        {
            return Err(conflict("barrier state changed"));
        }
        let settings_external =
            intent
                .manifest_before
                .map(|hash| crate::staging::ExternalPublicationInputs {
                    expected: BTreeMap::from([("project.json".into(), Some(hash))]),
                    content: BTreeMap::new(),
                });
        crate::commit_resource_state(
            storage,
            ProjectRevision::new(barrier_generation),
            ProjectRevision::new(final_generation),
            &barrier_state,
            &after,
            &objects,
            &Default::default(),
            settings_external.as_ref(),
            &intent.relation_objects,
        )
        .await?;
    }
    let (head, catalog, session) = publisher
        .load_state()
        .await?
        .ok_or_else(|| conflict("migration result missing"))?;
    if head.generation != final_generation
        || head.schema_version != intent.effective_epoch()
        || serde_json::from_slice::<db::ResourceCatalog>(&catalog)? != after.catalog
        || !crate::managed::session_matches(
            &session,
            &after,
            ProjectRevision::new(final_generation),
        )?
    {
        return Err(conflict("migration final state differs from plan"));
    }
    intent.complete = true;
    let bytes = serde_json::to_vec(&intent)?;
    storage
        .write_atomic_async(
            &path(&format!(
                ".cell/domain-migrations/records/{}.json",
                intent.id.as_raw()
            ))?,
            &bytes,
            &OperationContext::default(),
        )
        .await?;
    storage.flush_async(StorageScheme::Project).await?;
    storage
        .write_atomic_async(&path(ACTIVE)?, &bytes, &OperationContext::default())
        .await?;
    storage.flush_async(StorageScheme::Project).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::CrashStorage;
    use cell_id::SequenceIdGenerator;
    use cell_permission::{Effect, PolicyRule, SubjectSelector};
    use cell_storage::Storage;
    use std::sync::atomic::Ordering;

    struct Adapter;
    impl ProjectDomainAdapter for Adapter {
        fn minimum_project_epoch(&self) -> u32 {
            3
        }
        fn domain(&self) -> cell_semantics::SemanticName {
            "test.migration".parse().unwrap()
        }
        fn supports(&self, kind: &db::AssetKind) -> bool {
            *kind == db::AssetKind::Binary
        }
        fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            Ok(b"v2 new".to_vec())
        }
        fn apply_action(
            &self,
            _: AssetId,
            _: &[u8],
            _: u64,
            _: &cell_semantics::SemanticActionRequest,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            Err(invalid("unused action"))
        }
        fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
            if bytes.starts_with(b"v2") {
                Ok(())
            } else {
                Err(invalid("legacy document requires migration"))
            }
        }
        fn migrate_document(
            &self,
            _: AssetId,
            bytes: &[u8],
        ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
            if bytes.starts_with(b"v2") {
                return Ok(None);
            }
            if !bytes.starts_with(b"v1") {
                return Err(invalid("unknown author image"));
            }
            let mut converted = bytes.to_vec();
            converted[1] = b'2';
            Ok(Some(ProjectDomainMigration {
                from_schema: 1,
                to_schema: 2,
                bytes: converted,
                identity_map: BTreeMap::from([("old/1".into(), "persistent/example".into())]),
            }))
        }
    }

    async fn fixture() -> (
        ProjectResourceSession<CrashStorage, SequenceIdGenerator>,
        PrincipalContext,
        AssetId,
    ) {
        let mut ids = SequenceIdGenerator::new(5000);
        let principal = PrincipalContext::new(ids.generate());
        let asset: AssetId = ids.generate();
        let revision = ids.generate();
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Identity migration");
        for capability in [
            "project.migrate",
            "project.checkpoint",
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.rename",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        let hash = BlobId::for_bytes(b"v1 saved");
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                path: db::AssetPath::new("old.bin").unwrap(),
                kind: db::AssetKind::Binary,
                display_name: "old".into(),
                tags: Default::default(),
                current_revision: Some(revision),
                created_at: now,
                updated_at: now,
            },
        );
        catalog.revisions.insert(
            revision,
            AssetRevision {
                id: revision,
                asset_id: asset,
                parent: None,
                author: principal.principal(),
                created_at: now,
                message: "legacy saved image".into(),
                blobs: vec![BlobReference {
                    role: "content".into(),
                    blob: hash,
                    len: 8,
                }],
            },
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: "test.migration".into(),
                revision: 7,
                bytes: b"v1 draft".to_vec().into(),
                dirty: true,
            },
        );
        let storage = CrashStorage::default();
        let hex = hash.hex();
        storage
            .write_atomic(
                &path(&format!(".cell/objects/{}/{hex}", &hex[..2])).unwrap(),
                b"v1 saved",
                &OperationContext::default(),
            )
            .unwrap();
        storage
            .write_atomic(
                &path("Content/old.bin").unwrap(),
                b"v1 saved",
                &OperationContext::default(),
            )
            .unwrap();
        let mut session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(100_000),
            Default::default(),
        )
        .await
        .unwrap();
        // Shape of an actual v2 publication, before the new author epoch was introduced.
        let publisher =
            publication::ProjectPublisher::new(crate::staging::BorrowedStorage(session.storage()));
        let mut head = publisher.head().await.unwrap().unwrap();
        head.schema_version = 2;
        head.session_hash = publisher
            .store_object(
                &crate::managed::session_bytes(session.state(), session.revision()).unwrap(),
            )
            .await
            .unwrap();
        let journal_path = path(&format!(
            ".cell/publication/archive/{}.json",
            head.commit_id.as_raw()
        ))
        .unwrap();
        let mut journal: serde_json::Value = serde_json::from_slice(
            &session
                .storage()
                .read(&journal_path, &OperationContext::default())
                .unwrap(),
        )
        .unwrap();
        journal["after"] = serde_json::to_value(&head).unwrap();
        session
            .storage()
            .write_atomic(
                &journal_path,
                &serde_json::to_vec(&journal).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        session
            .storage()
            .write_atomic(
                &path(publication::PROJECT_HEAD_PATH).unwrap(),
                &serde_json::to_vec(&head).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        session.register_domain_adapter(Arc::new(Adapter)).unwrap();
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "history before migration".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: asset },
                name: "author.bin".into(),
            },
        };
        assert_eq!(
            session.execute(&request).await.status,
            ProjectCommandStatus::Applied
        );
        session.storage().writes.store(0, Ordering::SeqCst);
        (session, principal, asset)
    }

    #[test]
    fn every_migration_write_boundary_recovers_without_crossing_the_old_history_segment() {
        pollster::block_on(async {
            let (mut session, principal, asset) = fixture().await;
            let plan = session
                .prepare_domain_migration(principal, &[asset])
                .await
                .unwrap();
            assert_eq!(plan.entries().len(), 2);
            assert!(plan.history_backup_bytes() > 100);
            let result = session.apply_domain_migration(plan).await;
            assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
            let writes = session.storage().writes.load(Ordering::SeqCst);
            assert!(!session.history_state().can_undo);
            for fail_at in 1..=writes {
                let (mut session, principal, asset) = fixture().await;
                let plan = session
                    .prepare_domain_migration(principal.clone(), &[asset])
                    .await
                    .unwrap();
                session.storage().fail_at.store(fail_at, Ordering::SeqCst);
                let _ = session.apply_domain_migration(plan).await;
                session.storage().fail_at.store(0, Ordering::SeqCst);
                if pending(session.storage()).await.unwrap() {
                    assert!(crate::managed::load(session.storage()).await.is_err());
                }
                let mut reopened = ProjectResourceSession::open(
                    session.into_storage(),
                    ProjectAccessMode::Writable,
                    SequenceIdGenerator::new(200_000),
                    Default::default(),
                )
                .await
                .unwrap_or_else(|error| panic!("boundary {fail_at}: {error}"));
                reopened.register_domain_adapter(Arc::new(Adapter)).unwrap();
                let retry = reopened
                    .prepare_domain_migration(principal, &[asset])
                    .await
                    .unwrap();
                if retry.needs_migration() {
                    let result = reopened.apply_domain_migration(retry).await;
                    assert_eq!(
                        result.status,
                        ProjectCommandStatus::Applied,
                        "boundary {fail_at}: {result:?}"
                    );
                }
                assert_eq!(
                    reopened.state().working_copies[&asset].bytes.as_slice(),
                    b"v2 draft"
                );
                assert!(reopened.state().working_copies[&asset].dirty);
                assert_eq!(
                    reopened
                        .storage()
                        .read(
                            &path("Content/author.bin").unwrap(),
                            &OperationContext::default()
                        )
                        .unwrap(),
                    b"v2 saved"
                );
                assert!(!reopened.history_state().can_undo);
                assert_eq!(
                    publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
                        reopened.storage()
                    ))
                    .head()
                    .await
                    .unwrap()
                    .unwrap()
                    .schema_version,
                    4
                );
                assert!(!pending(reopened.storage()).await.unwrap());
            }
        });
    }
}

#[cfg(test)]
mod parametric_epoch_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn epoch16_requires_its_own_strict_recovery_intent() {
        let mut ids = SequenceIdGenerator::new(86_001);
        let blob = BlobId::for_bytes(b"parametric epoch barrier");
        let mut intent = Intent {
            schema: 14,
            id: ids.generate(),
            head: publication::ProjectHead {
                schema_version: 15,
                generation: 1,
                commit_id: ids.generate(),
                parent_hash: None,
                catalog_hash: blob,
                session_hash: blob,
            },
            before: blob,
            after: blob,
            history: blob,
            objects: vec![],
            backups: vec![],
            entries: vec![],
            checkpoint: ids.generate(),
            complete: false,
            relation_objects: BTreeMap::new(),
            target_epoch: Some(16),
            manifest_before: None,
        };
        assert!(intent.validate_schema().is_ok());
        intent.schema = 13;
        assert!(
            intent.validate_schema().is_err(),
            "epoch15 recovery format cannot publish epoch16"
        );
        intent.schema = 14;
        intent.target_epoch = Some(15);
        assert!(
            intent.validate_schema().is_err(),
            "epoch16 intent cannot downgrade its declared target"
        );
        intent.target_epoch = Some(16);
        intent.head.schema_version = 17;
        assert!(
            intent.validate_schema().is_err(),
            "future Head cannot be replayed by this writer"
        );
    }
}
