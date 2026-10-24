//! Explicit v1 → P1 envelope migration. No author command invokes this module.
//!
//! The cold migration copies a bounded, complete project file closure into a durable
//! private CAS before changing either visible envelope. It never removes history.
use crate::publication::{PROJECT_HEAD_PATH, ProjectHead, ProjectPublisher};
use crate::staging::BorrowedStorage;
use crate::{
    ProjectCommandId, ProjectCommitError, ProjectLocator, ProjectStoreError, ProjectStoreErrorCode,
};
use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
use db::{BlobId, ProjectId, ProjectManifest, ResourceCatalog};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const ROOT: &str = ".cell/migration/ui-author-delta";
// This unshipped candidate path never fenced the P0 reader. Refuse it explicitly.
const LEGACY_INTENT: &str = ".cell/migration/ui-author-delta/intent.json";
const TERMINAL: &str = ".cell/migration/ui-author-delta/terminal.json";
const MIGRATION_JOURNAL_ROOT: &str = ".cell/publication/journal";
pub(crate) const MIGRATION_JOURNAL_SCHEMA_VERSION: u32 = 2;
const ATTEMPTS: &str = ".cell/migration/ui-author-delta/attempts";
const MAX_ATTEMPTS: usize = 32;
const MAX_FILES: usize = 100_000;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileImage {
    path: String,
    hash: BlobId,
    len: u64,
}

/// An exact, read-only proposal. A changed source requires a new explicit plan.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFormatMigrationPlan {
    command_id: ProjectCommandId,
    project_id: ProjectId,
    project_name: String,
    manifest_hash: BlobId,
    head_hash: BlobId,
    files: Vec<FileImage>,
}
impl ProjectFormatMigrationPlan {
    pub fn command_id(&self) -> ProjectCommandId {
        self.command_id
    }
    pub fn project_id(&self) -> ProjectId {
        self.project_id
    }
    /// Display name captured from the same validated Manifest as this plan.
    pub fn project_name(&self) -> &str {
        &self.project_name
    }
    pub fn manifest_hash(&self) -> BlobId {
        self.manifest_hash
    }
    pub fn head_hash(&self) -> BlobId {
        self.head_hash
    }
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
    pub fn protected_bytes(&self) -> u64 {
        self.files
            .iter()
            .fold(0u64, |total, f| total.saturating_add(f.len))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectFormatMigrationRequest {
    pub locator: ProjectLocator,
    pub plan: ProjectFormatMigrationPlan,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectFormatMigrationDirection {
    Complete,
    RollBack,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectFormatMigrationRecoveryRequest {
    pub locator: ProjectLocator,
    pub command_id: ProjectCommandId,
    pub direction: ProjectFormatMigrationDirection,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFormatMigrationProof {
    pub schema_version: u32,
    pub command_id: ProjectCommandId,
    pub project_id: ProjectId,
    pub intent_hash: BlobId,
    pub plan_hash: BlobId,
    pub direction: ProjectFormatMigrationDirection,
    pub manifest_hash: BlobId,
    pub head_hash: BlobId,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "proof")]
pub enum ProjectFormatMigrationState {
    NotStarted,
    Pending,
    Settled(ProjectFormatMigrationProof),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MigrationJournalV2 {
    schema_version: u32,
    kind: MigrationJournalKind,
    plan: ProjectFormatMigrationPlan,
    before: Vec<FileImage>,
    after: Vec<FileImage>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum MigrationJournalKind {
    UiAuthorDeltaMigration,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TerminalIndex {
    schema_version: u32,
    kind: MigrationTerminalKind,
    command_id: ProjectCommandId,
    intent_hash: BlobId,
    proof_hash: BlobId,
    direction: ProjectFormatMigrationDirection,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum MigrationTerminalKind {
    UiAuthorDeltaMigrationTerminal,
}

fn migration_journal_path(command_id: ProjectCommandId) -> String {
    format!("{MIGRATION_JOURNAL_ROOT}/{}.json", command_id.as_raw())
}

/// A candidate validation may exclude only the exact migration record whose
/// complete protected closure was admitted by the explicit recovery handler.
pub(crate) struct MigrationJournalAdmission {
    command_id: ProjectCommandId,
    intent_hash: BlobId,
}
impl MigrationJournalAdmission {
    pub(crate) fn allows(&self, name: &str, raw: &[u8]) -> bool {
        name == migration_journal_path(self.command_id)
            && BlobId::for_bytes(raw) == self.intent_hash
    }
}

/// Strict role dispatch shared with the publication scanner. Ordinary v1
/// publication records retain their original codec and are validated there.
pub(crate) fn is_migration_journal(name: &str, raw: &[u8]) -> Result<bool, ProjectCommitError> {
    Ok(decode_migration_journal(name, raw)?.is_some())
}
fn decode_migration_journal(
    name: &str,
    raw: &[u8],
) -> Result<Option<MigrationJournalV2>, ProjectCommitError> {
    #[derive(Deserialize)]
    struct Header {
        schema_version: u32,
    }
    let header: Header = serde_json::from_slice(raw)?;
    match header.schema_version {
        1 => Ok(None),
        MIGRATION_JOURNAL_SCHEMA_VERSION => {
            let intent: MigrationJournalV2 = serde_json::from_slice(raw)?;
            validate_intent_identity(&intent)?;
            if name != migration_journal_path(intent.plan.command_id) {
                return Err(invalid(
                    "migration journal filename/command identity mismatch",
                ));
            }
            Ok(Some(intent))
        }
        _ => Err(invalid("unsupported publication journal role/schema")),
    }
}
async fn active_intent<S: AsyncStorage>(
    storage: &S,
) -> Result<Option<(MigrationJournalV2, Vec<u8>)>, ProjectCommitError> {
    if optional(storage, LEGACY_INTENT).await?.is_some() {
        return Err(invalid(
            "unshipped migration intent lacks the P0 reader guard; preserve it for explicit investigation",
        ));
    }
    let entries = match storage.list_async(&path(MIGRATION_JOURNAL_ROOT)?).await {
        Ok(entries) => entries,
        Err(StorageError::NotFound(_)) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if entries.len() > MAX_FILES {
        return Err(invalid("publication journal limit exceeded"));
    }
    let mut active = None;
    let mut total = 0u64;
    for entry in entries {
        if entry.is_directory {
            return Err(invalid("unexpected publication journal directory"));
        }
        total = total
            .checked_add(entry.len)
            .filter(|total| *total <= MAX_BYTES)
            .ok_or_else(|| invalid("migration journal scan byte budget exceeded"))?;
        let raw = read(storage, entry.path.path()).await?;
        if let Some(intent) = decode_migration_journal(entry.path.path(), &raw)? {
            if active.is_some() {
                return Err(invalid("multiple active migration journals"));
            }
            active = Some((intent, raw));
        }
    }
    Ok(active)
}
async fn required_active_intent<S: AsyncStorage>(
    storage: &S,
    command_id: ProjectCommandId,
) -> Result<(MigrationJournalV2, Vec<u8>), ProjectCommitError> {
    let active = active_intent(storage)
        .await?
        .ok_or_else(|| invalid("active migration journal missing"))?;
    if active.0.plan.command_id != command_id {
        return Err(invalid("migration recovery command identity mismatch"));
    }
    Ok(active)
}

fn invalid(message: impl Into<String>) -> ProjectCommitError {
    ProjectCommitError::InvalidPlan(message.into())
}
fn path(value: &str) -> Result<VirtualPath, ProjectCommitError> {
    Ok(VirtualPath::new(StorageScheme::Project, value)?)
}
fn bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, ProjectCommitError> {
    crate::publication::readable_json_bytes(value)
}
async fn read<S: AsyncStorage>(storage: &S, name: &str) -> Result<Vec<u8>, ProjectCommitError> {
    let p = path(name)?;
    let meta = storage.metadata_async(&p).await?;
    if meta.is_directory || meta.len > MAX_BYTES {
        return Err(invalid("migration file budget exceeded"));
    }
    Ok(storage
        .read_async(&p, &OperationContext::default().with_budget(meta.len))
        .await?)
}
async fn optional<S: AsyncStorage>(
    storage: &S,
    name: &str,
) -> Result<Option<Vec<u8>>, ProjectCommitError> {
    match read(storage, name).await {
        Ok(v) => Ok(Some(v)),
        Err(ProjectCommitError::Storage(StorageError::NotFound(_))) => Ok(None),
        Err(e) => Err(e),
    }
}
fn excluded(name: &str) -> bool {
    name == ROOT
        || name.starts_with(&format!("{ROOT}/"))
        || name == ".cell/session.lock"
        || name.starts_with(".cell/session.lock.")
        || name.starts_with(".cell/session.reclaim-")
        || name.starts_with(".cell/session.owner-")
        || name.starts_with(".cell/journal/lease-heartbeats/")
        || name.starts_with(".cell/journal/stale-leases/")
}
async fn inventory<S: AsyncStorage>(storage: &S) -> Result<Vec<FileImage>, ProjectCommitError> {
    let active_path = active_intent(storage)
        .await?
        .map(|(intent, _)| migration_journal_path(intent.plan.command_id));
    let mut pending = vec![VirtualPath::root(StorageScheme::Project)];
    let mut files = BTreeMap::new();
    let mut count = 0usize;
    let mut total = 0u64;
    while let Some(dir) = pending.pop() {
        for entry in storage.list_async(&dir).await? {
            if excluded(entry.path.path()) || active_path.as_deref() == Some(entry.path.path()) {
                continue;
            }
            count += 1;
            if count > MAX_FILES {
                return Err(invalid("migration closure file budget exceeded"));
            }
            if entry.is_directory {
                pending.push(entry.path);
                continue;
            }
            total = total
                .checked_add(entry.len)
                .filter(|n| *n <= MAX_BYTES)
                .ok_or_else(|| invalid("migration closure byte budget exceeded"))?;
            let data = read(storage, entry.path.path()).await?;
            if data.len() as u64 != entry.len {
                return Err(invalid("migration source changed during inventory"));
            }
            files.insert(
                entry.path.path().to_owned(),
                FileImage {
                    path: entry.path.path().to_owned(),
                    hash: BlobId::for_bytes(&data),
                    len: data.len() as u64,
                },
            );
        }
    }
    Ok(files.into_values().collect())
}
fn image<'a>(files: &'a [FileImage], name: &str) -> Result<&'a FileImage, ProjectCommitError> {
    files
        .iter()
        .find(|f| f.path == name)
        .ok_or_else(|| invalid(format!("migration closure missing {name}")))
}
fn backup_path(hash: BlobId) -> String {
    format!("{ROOT}/objects/{}", hash.hex())
}
async fn backup_read<S: AsyncStorage>(
    storage: &S,
    item: &FileImage,
) -> Result<Vec<u8>, ProjectCommitError> {
    let data = read(storage, &backup_path(item.hash)).await?;
    if data.len() as u64 != item.len || BlobId::for_bytes(&data) != item.hash {
        return Err(invalid("migration protected closure digest mismatch"));
    }
    Ok(data)
}
async fn write<S: AsyncStorage>(
    storage: &S,
    name: &str,
    data: &[u8],
    check: &mut impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<(), ProjectCommitError> {
    check()?;
    storage
        .write_atomic_async(&path(name)?, data, &OperationContext::default())
        .await?;
    check()?;
    Ok(())
}
async fn flush<S: AsyncStorage>(
    storage: &S,
    check: &mut impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<(), ProjectCommitError> {
    check()?;
    storage.flush_async(StorageScheme::Project).await?;
    check()?;
    Ok(())
}
async fn flush_parent<S: AsyncStorage>(
    storage: &S,
    name: &str,
    check: &mut impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<(), ProjectCommitError> {
    check()?;
    storage.flush_parent_async(&path(name)?).await?;
    check()?;
    Ok(())
}
async fn protect<S: AsyncStorage>(
    storage: &S,
    files: &[FileImage],
    check: &mut impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<(), ProjectCommitError> {
    for item in files {
        let data = read(storage, &item.path).await?;
        if BlobId::for_bytes(&data) != item.hash || data.len() as u64 != item.len {
            return Err(invalid("migration source changed before protection"));
        }
        write(storage, &backup_path(item.hash), &data, check).await?;
    }
    flush(storage, check).await
}

fn attempt_intent_path(command_id: ProjectCommandId) -> String {
    format!("{ATTEMPTS}/{}/intent.json", command_id.as_raw())
}
fn proof_path(command_id: ProjectCommandId) -> String {
    format!("{ATTEMPTS}/{}/proof.json", command_id.as_raw())
}
async fn lookup_intent<S: AsyncStorage>(
    storage: &S,
    command_id: ProjectCommandId,
) -> Result<Option<(MigrationJournalV2, Vec<u8>)>, ProjectCommitError> {
    if let Some((intent, raw)) = active_intent(storage).await? {
        if intent.plan.command_id == command_id {
            return Ok(Some((intent, raw)));
        }
    }
    let Some(raw) = optional(storage, &attempt_intent_path(command_id)).await? else {
        return Ok(None);
    };
    let intent: MigrationJournalV2 = serde_json::from_slice(&raw)?;
    validate_intent_identity(&intent)?;
    if intent.plan.command_id != command_id {
        return Err(invalid("migration attempt index identity mismatch"));
    }
    Ok(Some((intent, raw)))
}
async fn persist_attempt_intent<S: AsyncStorage>(
    storage: &S,
    intent: &MigrationJournalV2,
    raw: &[u8],
    check: &mut impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<(), ProjectCommitError> {
    let name = attempt_intent_path(intent.plan.command_id);
    if let Some(previous) = optional(storage, &name).await? {
        if previous != raw {
            return Err(invalid("migration attempt intent is immutable"));
        }
    } else {
        write(storage, &name, raw, check).await?;
    }
    flush(storage, check).await?;
    if read(storage, &name).await? != raw {
        return Err(invalid("migration attempt intent readback mismatch"));
    }
    Ok(())
}
async fn check_attempt_budget<S: AsyncStorage>(storage: &S) -> Result<(), ProjectCommitError> {
    let entries = match storage.list_async(&path(ATTEMPTS)?).await {
        Ok(v) => v,
        Err(StorageError::NotFound(_)) => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    if entries.len() >= MAX_ATTEMPTS || entries.iter().any(|e| !e.is_directory) {
        return Err(invalid(
            "migration attempt limit reached or invalid attempt index",
        ));
    }
    Ok(())
}

async fn terminal_result<S: AsyncStorage>(
    storage: &S,
) -> Result<Option<(MigrationJournalV2, Vec<u8>, ProjectFormatMigrationProof)>, ProjectCommitError>
{
    let Some(raw_index) = optional(storage, TERMINAL).await? else {
        return Ok(None);
    };
    let index: TerminalIndex = serde_json::from_slice(&raw_index)?;
    if index.schema_version != 1 {
        return Err(invalid("unsupported migration terminal index"));
    }
    let raw = read(storage, &attempt_intent_path(index.command_id)).await?;
    let intent: MigrationJournalV2 = serde_json::from_slice(&raw)?;
    validate_intent_identity(&intent)?;
    let raw_proof = read(storage, &proof_path(index.command_id)).await?;
    let proof: ProjectFormatMigrationProof = serde_json::from_slice(&raw_proof)?;
    validate_proof(&intent, &raw, &proof)?;
    if index.command_id != intent.plan.command_id
        || index.intent_hash != BlobId::for_bytes(&raw)
        || index.proof_hash != BlobId::for_bytes(&raw_proof)
        || index.direction != proof.direction
    {
        return Err(invalid("migration terminal index identity mismatch"));
    }
    Ok(Some((intent, raw, proof)))
}

pub(crate) async fn ordinary_open_gate<S: AsyncStorage>(
    storage: &S,
) -> Result<(), ProjectCommitError> {
    // The guard remains authoritative even when a terminal proof is visible:
    // cleanup and its flush must complete through the original explicit command.
    if active_intent(storage).await?.is_some() {
        return Err(invalid(
            "explicit migration recovery required before opening project",
        ));
    }
    if let Some((intent, _, proof)) = terminal_result(storage).await? {
        validate_active_terminal_envelopes(storage, &intent, &proof).await?;
    }
    Ok(())
}

/// The active result constrains the current envelope generation, while its
/// immutable historical hashes continue to describe the original result only.
/// Ordinary edits and Save may change every root hash without violating this gate.
async fn validate_active_terminal_envelopes<S: AsyncStorage>(
    storage: &S,
    intent: &MigrationJournalV2,
    proof: &ProjectFormatMigrationProof,
) -> Result<(), ProjectCommitError> {
    let manifest: ProjectManifest = serde_json::from_slice(&read(storage, "project.json").await?)?;
    manifest
        .validate()
        .map_err(|error| invalid(error.to_string()))?;
    if manifest.project_id != intent.plan.project_id {
        return Err(invalid("migration intent belongs to another project"));
    }
    let head = ProjectPublisher::new(BorrowedStorage(storage))
        .head()
        .await?
        .ok_or_else(|| invalid("active migration result has no current Head"))?;
    if manifest.format_version != head.schema_version
        || manifest.required_capabilities != head.required_capabilities
    {
        return Err(invalid(
            "current project envelopes disagree with the active migration result",
        ));
    }
    let matches_result = match proof.direction {
        ProjectFormatMigrationDirection::Complete => {
            manifest.format_version == db::project_layout::PROJECT_CAPABILITY_FORMAT_VERSION
                && manifest
                    .required_capabilities
                    .as_ref()
                    .is_some_and(|capabilities| {
                        capabilities.iter().any(|capability| {
                            capability == db::project_layout::UI_AUTHOR_DELTA_CAPABILITY
                        })
                    })
        }
        ProjectFormatMigrationDirection::RollBack => {
            manifest.format_version == 1 && manifest.required_capabilities.is_none()
        }
    };
    if !matches_result {
        return Err(invalid(
            "current project envelopes contradict the active migration terminal direction",
        ));
    }
    Ok(())
}

/// Writer-only admission after the platform lease is held. Ordinary open may
/// observe a proof written by a failed caller; it must confirm durability before
/// accepting another author command, without replaying migration.
pub(crate) async fn confirm_ordinary_open<S: AsyncStorage>(
    storage: &S,
    check: &mut impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<(), ProjectCommitError> {
    ordinary_open_gate(storage).await?;
    if let Some((intent, _, proof)) = terminal_result(storage).await? {
        confirm_result(storage, intent.plan.command_id, &proof, check).await?;
        validate_active_terminal_envelopes(storage, &intent, &proof).await?;
    }
    Ok(())
}
async fn inspect<S: AsyncStorage>(
    storage: &S,
) -> Result<Option<(ProjectId, ProjectCommandId)>, ProjectCommitError> {
    Ok(active_intent(storage)
        .await?
        .map(|(intent, _)| (intent.plan.project_id, intent.plan.command_id)))
}

fn validate_proof(
    intent: &MigrationJournalV2,
    raw: &[u8],
    proof: &ProjectFormatMigrationProof,
) -> Result<(), ProjectCommitError> {
    let files = match proof.direction {
        ProjectFormatMigrationDirection::Complete => &intent.after,
        ProjectFormatMigrationDirection::RollBack => &intent.before,
    };
    if proof.schema_version != 1
        || proof.command_id != intent.plan.command_id
        || proof.project_id != intent.plan.project_id
        || proof.intent_hash != BlobId::for_bytes(raw)
        || proof.plan_hash != BlobId::for_bytes(&bytes(&intent.plan)?)
        || proof.manifest_hash != image(files, "project.json")?.hash
        || proof.head_hash != image(files, PROJECT_HEAD_PATH)?.hash
    {
        return Err(invalid(
            "migration result proof does not match durable intent",
        ));
    }
    Ok(())
}
fn validate_intent_identity(intent: &MigrationJournalV2) -> Result<(), ProjectCommitError> {
    if intent.schema_version != MIGRATION_JOURNAL_SCHEMA_VERSION
        || intent.before != intent.plan.files
        || intent.before.len() > MAX_FILES
        || intent.after.len() > MAX_FILES
        || image(&intent.before, "project.json")?.hash != intent.plan.manifest_hash
        || image(&intent.before, PROJECT_HEAD_PATH)?.hash != intent.plan.head_hash
    {
        return Err(invalid("invalid migration intent identity"));
    }
    for files in [&intent.before, &intent.after] {
        let mut previous = None;
        let mut total = 0u64;
        for f in files {
            if excluded(&f.path)
                || f.path == migration_journal_path(intent.plan.command_id)
                || path(&f.path)?.path() != f.path
                || previous.is_some_and(|v: &str| v >= f.path.as_str())
            {
                return Err(invalid("invalid migration closure paths"));
            }
            previous = Some(&f.path);
            total = total
                .checked_add(f.len)
                .filter(|n| *n <= MAX_BYTES)
                .ok_or_else(|| invalid("migration closure budget exceeded"))?;
        }
    }
    // P1 rewrites only the two visible envelopes. Every existing body, pin,
    // publication receipt, history object and recovery file remains byte-exact.
    for old in &intent.before {
        let new = image(&intent.after, &old.path)?;
        if old.path != "project.json" && old.path != PROJECT_HEAD_PATH && old != new {
            return Err(invalid(
                "migration intent changes an existing non-envelope file",
            ));
        }
    }
    Ok(())
}

pub(crate) async fn plan<S: AsyncStorage>(
    storage: &S,
    command_id: ProjectCommandId,
) -> Result<ProjectFormatMigrationPlan, ProjectCommitError> {
    plan_with_domains(
        storage,
        command_id,
        &crate::ProjectMigrationDomainRegistry::default(),
    )
    .await
}

pub(crate) async fn plan_with_domains<S: AsyncStorage>(
    storage: &S,
    command_id: ProjectCommandId,
    registry: &crate::ProjectMigrationDomainRegistry,
) -> Result<ProjectFormatMigrationPlan, ProjectCommitError> {
    if lookup_intent(storage, command_id).await?.is_some() {
        return Err(invalid(
            "migration command ID is already bound; query its original result",
        ));
    }
    if active_intent(storage).await?.is_some() {
        return Err(invalid("active migration requires explicit recovery"));
    }
    if let Some((_, _, proof)) = terminal_result(storage).await? {
        if proof.direction != ProjectFormatMigrationDirection::RollBack {
            return Err(invalid("completed upgrade cannot be migrated again"));
        }
    }
    check_attempt_budget(storage).await?;
    crate::managed::preflight(storage).await?;
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    let (head, _, _) = publisher
        .load_state()
        .await?
        .ok_or_else(|| invalid("migration requires managed project Head"))?;
    let manifest_bytes = read(storage, "project.json").await?;
    let manifest: ProjectManifest = serde_json::from_slice(&manifest_bytes)?;
    if manifest.format_version != 1 || head.schema_version != 1 {
        return Err(invalid("migration requires current v1 source"));
    }
    // The lifecycle CID deterministically names this publication commit. Never
    // reuse an existing persistent commit identity, including aborted/prepared.
    let commit = crate::ProjectCommitId::from_raw(*command_id.as_raw());
    let mut ancestor = head.clone();
    let mut remaining = MAX_FILES;
    loop {
        if ancestor.commit_id == commit {
            return Err(invalid(
                "migration command ID reuses a published commit identity",
            ));
        }
        let Some(parent) = ancestor.parent_hash else {
            break;
        };
        remaining = remaining
            .checked_sub(1)
            .ok_or_else(|| invalid("migration ancestry budget exceeded"))?;
        ancestor = serde_json::from_slice(&publisher.object(parent).await?)?;
    }
    for kind in ["journal", "archive"] {
        if optional(
            storage,
            &format!(".cell/publication/{kind}/{}.json", command_id.as_raw()),
        )
        .await?
        .is_some()
        {
            return Err(invalid(
                "migration command ID reuses an existing publication intent",
            ));
        }
    }
    // Decode both saved and retained state before freezing the complete closure.
    crate::managed::load(storage).await?;
    let files = inventory(storage).await?;
    let mut admission =
        crate::migration_domain_validation::ProjectMigrationSourceValidation::from_head(
            storage, &head, registry,
        )
        .await?;
    for file in &files {
        if file.path.starts_with(".cell/recovery/") && file.path.ends_with(".rec") {
            let decoded =
                crate::session_recovery::RecoveryLog::decode(&read(storage, &file.path).await?)
                    .map_err(|error| invalid(error.to_string()))?;
            admission
                .validate_recovery_log(storage, &file.path, &decoded.log)
                .await?;
        }
    }
    admission.finish_recovery_validation(storage).await?;
    Ok(ProjectFormatMigrationPlan {
        command_id,
        project_id: manifest.project_id,
        project_name: manifest.name.clone(),
        manifest_hash: BlobId::for_bytes(&manifest_bytes),
        head_hash: image(&files, PROJECT_HEAD_PATH)?.hash,
        files,
    })
}

pub(crate) async fn query<S: AsyncStorage>(
    storage: &S,
    command_id: ProjectCommandId,
) -> Result<ProjectFormatMigrationState, ProjectCommitError> {
    if let Some((intent, raw)) = active_intent(storage).await? {
        if intent.plan.command_id == command_id {
            if let Some(raw_proof) = optional(storage, &proof_path(command_id)).await? {
                let proof = serde_json::from_slice(&raw_proof)?;
                validate_proof(&intent, &raw, &proof)?;
            }
            return Ok(ProjectFormatMigrationState::Pending);
        }
    }
    let Some((intent, raw)) = lookup_intent(storage, command_id).await? else {
        return Ok(ProjectFormatMigrationState::NotStarted);
    };
    match optional(storage, &proof_path(intent.plan.command_id)).await? {
        None => Ok(ProjectFormatMigrationState::Pending),
        Some(raw_proof) => {
            let proof = serde_json::from_slice(&raw_proof)?;
            validate_proof(&intent, &raw, &proof)?;
            Ok(ProjectFormatMigrationState::Settled(proof))
        }
    }
}

pub(crate) async fn execute<S: AsyncStorage>(
    storage: &S,
    expected: &ProjectFormatMigrationPlan,
    check: impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<ProjectFormatMigrationProof, ProjectCommitError> {
    execute_with_domains(
        storage,
        expected,
        &crate::ProjectMigrationDomainRegistry::default(),
        check,
    )
    .await
}

pub(crate) async fn execute_with_domains<S: AsyncStorage>(
    storage: &S,
    expected: &ProjectFormatMigrationPlan,
    registry: &crate::ProjectMigrationDomainRegistry,
    mut check: impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<ProjectFormatMigrationProof, ProjectCommitError> {
    if let Some((intent, _)) = lookup_intent(storage, expected.command_id).await? {
        if intent.plan != *expected {
            return Err(invalid("migration command reused with different plan"));
        }
        return match query(storage, expected.command_id).await? {
            ProjectFormatMigrationState::Settled(p) => {
                confirm_result(storage, expected.command_id, &p, &mut check).await
            }
            _ => Err(invalid(
                "migration outcome pending; query then explicit recovery required",
            )),
        };
    }
    check()?;
    // A preceding rollback is terminal and its exact CID remains queryable.
    if let Some((intent, _, proof)) = terminal_result(storage).await? {
        if proof.direction != ProjectFormatMigrationDirection::RollBack {
            return Err(invalid("completed upgrade cannot be migrated again"));
        }
        confirm_result(storage, intent.plan.command_id, &proof, &mut check).await?;
    }
    if plan_with_domains(storage, expected.command_id, registry).await? != *expected {
        return Err(invalid(
            "migration source is stale; original plan was not applied",
        ));
    }
    // Unknown backends must reject before the first authoritative intent,
    // rather than strand a migration at its final absence-confirmation step.
    flush_parent(storage, "project.json", &mut check).await?;
    protect(storage, &expected.files, &mut check).await?;
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    let old_head = publisher
        .head()
        .await?
        .ok_or_else(|| invalid("Head disappeared"))?;
    let mut admission =
        crate::migration_domain_validation::ProjectMigrationSourceValidation::from_head(
            storage, &old_head, registry,
        )
        .await?;
    let mut manifest: ProjectManifest =
        serde_json::from_slice(&read(storage, "project.json").await?)?;
    manifest.format_version = db::project_layout::PROJECT_CAPABILITY_FORMAT_VERSION;
    manifest.required_capabilities =
        Some(vec![db::project_layout::UI_AUTHOR_DELTA_CAPABILITY.into()]);
    let manifest_bytes = bytes(&manifest)?;
    let manifest_hash = BlobId::for_bytes(&manifest_bytes);
    let generation = old_head
        .generation
        .checked_add(1)
        .ok_or_else(|| invalid("migration generation exhausted"))?;
    let mut catalog: ResourceCatalog =
        serde_json::from_slice(&publisher.object(old_head.catalog_hash).await?)?;
    catalog.project_manifest_hash = Some(manifest_hash);
    let session = crate::session_refs::migrate_envelope_session(
        storage,
        &publisher.object(old_head.session_hash).await?,
        old_head.generation,
        generation,
        manifest_hash,
    )
    .await?;
    check()?;
    let head = ProjectHead {
        schema_version: db::project_layout::PROJECT_CAPABILITY_FORMAT_VERSION,
        required_capabilities: manifest.required_capabilities.clone(),
        generation,
        commit_id: crate::ProjectCommitId::from_raw(*expected.command_id.as_raw()),
        parent_hash: Some(
            publisher
                .store_object(&serde_json::to_vec(&old_head)?)
                .await?,
        ),
        catalog_hash: publisher.store_object(&bytes(&catalog)?).await?,
        session_hash: publisher.store_object(&session).await?,
    };
    let head_bytes = bytes(&head)?;
    // RecoveryHeader uses the canonical semantic Head digest from publication
    // receipts. Plan/proof hashes above deliberately retain exact storage bytes.
    let old_recovery_head = BlobId::for_bytes(&serde_json::to_vec(&old_head)?);
    let new_recovery_head = BlobId::for_bytes(&serde_json::to_vec(&head)?);
    let mut mutations = BTreeMap::from([
        ("project.json".to_owned(), manifest_bytes),
        (PROJECT_HEAD_PATH.to_owned(), head_bytes),
    ]);
    // Copy valid old recovery segments to an explicitly rebased epoch. Original
    // segments stay byte-exact and protected for rollback and diagnostics.
    for file in &expected.files {
        if file.path.starts_with(".cell/recovery/") && file.path.ends_with(".rec") {
            let data = read(storage, &file.path).await?;
            let decoded = crate::session_recovery::RecoveryLog::decode(&data)
                .map_err(|e| invalid(e.to_string()))?;
            if !decoded.tail.is_empty() {
                return Err(invalid("settle truncated recovery before migration"));
            }
            admission
                .validate_recovery_log(storage, &file.path, &decoded.log)
                .await?;
            let mut log = decoded.log;
            if log.header.base_head == old_recovery_head {
                log.header.base_head = new_recovery_head;
                let name = file
                    .path
                    .rsplit('/')
                    .next()
                    .ok_or_else(|| invalid("recovery path missing name"))?;
                let epoch = crate::session_recovery::recovery_epoch_root(
                    log.header.session,
                    new_recovery_head,
                )
                .map_err(|e| invalid(e.to_string()))?;
                mutations.insert(
                    format!("{}/{}", epoch.path(), name),
                    log.encode().map_err(|e| invalid(e.to_string()))?,
                );
            }
        }
    }
    admission.finish_recovery_validation(storage).await?;
    // Keeping original epochs must not make either completion or rollback
    // exceed the existing recovery reader's budget. Refuse before durable intent.
    check_recovery_budget(storage, &mutations).await?;
    let mut after: BTreeMap<String, FileImage> = inventory(storage)
        .await?
        .into_iter()
        .map(|f| (f.path.clone(), f))
        .collect();
    for (name, data) in &mutations {
        let item = FileImage {
            path: name.clone(),
            hash: BlobId::for_bytes(data),
            len: data.len() as u64,
        };
        write(storage, &backup_path(item.hash), data, &mut check).await?;
        after.insert(name.clone(), item);
    }
    // New immutable publication objects also belong to the protected new closure.
    let after = after.into_values().collect::<Vec<_>>();
    for file in &after {
        if !mutations.contains_key(&file.path) {
            let data = read(storage, &file.path).await?;
            write(storage, &backup_path(file.hash), &data, &mut check).await?;
        }
    }
    let intent = MigrationJournalV2 {
        schema_version: MIGRATION_JOURNAL_SCHEMA_VERSION,
        kind: MigrationJournalKind::UiAuthorDeltaMigration,
        plan: expected.clone(),
        before: expected.files.clone(),
        after,
    };
    validate_intent_identity(&intent)?;
    let raw = bytes(&intent)?;
    flush(storage, &mut check).await?;
    // Last exact source check before the first durable intent. New staging CAS
    // objects are permitted; every original path must still match its plan.
    for file in &expected.files {
        if BlobId::for_bytes(&read(storage, &file.path).await?) != file.hash {
            return Err(invalid("migration source changed before intent"));
        }
    }
    // One atomic record is both the first authoritative intent and the old
    // reader's mandatory publication-journal rejection boundary.
    write(
        storage,
        &migration_journal_path(expected.command_id),
        &raw,
        &mut check,
    )
    .await?;
    flush(storage, &mut check).await?;
    // From here, any uncertain error is resolved only by the original intent.
    settle(
        storage,
        &intent,
        &raw,
        ProjectFormatMigrationDirection::Complete,
        registry,
        &mut check,
    )
    .await
}

async fn check_recovery_budget<S: AsyncStorage>(
    storage: &S,
    mutations: &BTreeMap<String, Vec<u8>>,
) -> Result<(), ProjectCommitError> {
    let mut pending = vec![path(".cell/recovery")?];
    let mut entries = std::collections::BTreeSet::new();
    let mut logs = BTreeMap::new();
    while let Some(directory) = pending.pop() {
        let children = match storage.list_async(&directory).await {
            Ok(children) => children,
            Err(StorageError::NotFound(_)) => continue,
            Err(error) => return Err(error.into()),
        };
        for child in children {
            entries.insert(child.path.path().to_owned());
            if child.is_directory {
                pending.push(child.path);
            } else if child.path.path().ends_with(".rec") {
                logs.insert(child.path.path().to_owned(), child.len);
            }
            if entries.len() > 2048 {
                return Err(invalid("migration exceeds existing recovery entry budget"));
            }
        }
    }
    for (name, data) in mutations {
        if !name.starts_with(".cell/recovery/") || !name.ends_with(".rec") {
            continue;
        }
        logs.insert(name.clone(), data.len() as u64);
        let mut part = name.as_str();
        while part != ".cell/recovery" {
            entries.insert(part.to_owned());
            part = part
                .rsplit_once('/')
                .ok_or_else(|| invalid("invalid recovery target path"))?
                .0;
        }
    }
    let total = logs
        .values()
        .try_fold(0u64, |n, len| n.checked_add(*len))
        .ok_or_else(|| invalid("recovery byte accounting overflow"))?;
    if entries.len() > 2048 || total > crate::session_recovery::MAX_RECOVERY_LOG_BYTES as u64 {
        return Err(invalid(
            "migration plus preserved recovery exceeds existing reader budget",
        ));
    }
    Ok(())
}

/// Read-only recovery admission. It runs before acquiring a writer lease and is
/// repeated after acquisition. Only exact old/new images from this intent pass.
pub(crate) async fn validate_recovery<S: AsyncStorage>(
    storage: &S,
    command_id: ProjectCommandId,
) -> Result<(), ProjectCommitError> {
    validate_recovery_with_domains(
        storage,
        command_id,
        &crate::ProjectMigrationDomainRegistry::default(),
    )
    .await
}

pub(crate) async fn validate_recovery_with_domains<S: AsyncStorage>(
    storage: &S,
    command_id: ProjectCommandId,
    registry: &crate::ProjectMigrationDomainRegistry,
) -> Result<(), ProjectCommitError> {
    let (intent, _raw) = required_active_intent(storage, command_id).await?;
    validate_intent_identity(&intent)?;
    if intent.plan.command_id != command_id {
        return Err(invalid("migration recovery command identity mismatch"));
    }
    for file in intent.before.iter().chain(&intent.after) {
        backup_read(storage, file).await?;
    }
    let before_manifest: ProjectManifest = serde_json::from_slice(
        &backup_read(storage, image(&intent.before, "project.json")?).await?,
    )?;
    let after_manifest: ProjectManifest = serde_json::from_slice(
        &backup_read(storage, image(&intent.after, "project.json")?).await?,
    )?;
    before_manifest
        .validate()
        .map_err(|e| invalid(e.to_string()))?;
    after_manifest
        .validate()
        .map_err(|e| invalid(e.to_string()))?;
    let before_head: ProjectHead = serde_json::from_slice(
        &backup_read(storage, image(&intent.before, PROJECT_HEAD_PATH)?).await?,
    )?;
    let after_head: ProjectHead = serde_json::from_slice(
        &backup_read(storage, image(&intent.after, PROJECT_HEAD_PATH)?).await?,
    )?;
    db::project_layout::validate_envelope_capabilities(
        before_head.schema_version,
        before_head.required_capabilities.as_deref(),
    )
    .map_err(invalid)?;
    db::project_layout::validate_envelope_capabilities(
        after_head.schema_version,
        after_head.required_capabilities.as_deref(),
    )
    .map_err(invalid)?;
    let mut expected_manifest = before_manifest.clone();
    expected_manifest.format_version = 2;
    expected_manifest.required_capabilities =
        Some(vec![db::project_layout::UI_AUTHOR_DELTA_CAPABILITY.into()]);
    if before_manifest.project_id != intent.plan.project_id
        || before_manifest.name != intent.plan.project_name
        || before_manifest.format_version != 1
        || before_head.schema_version != 1
        || after_manifest != expected_manifest
        || after_head.schema_version != 2
        || after_head.required_capabilities != after_manifest.required_capabilities
        || before_head.generation.checked_add(1) != Some(after_head.generation)
        || after_head.parent_hash != Some(BlobId::for_bytes(&serde_json::to_vec(&before_head)?))
        || after_head.commit_id != crate::ProjectCommitId::from_raw(*command_id.as_raw())
    {
        return Err(invalid(
            "migration before/after envelopes are not the authorized v1 to P1 transition",
        ));
    }
    // A recovery epoch may only rebind a complete original log to the exact new
    // Head. No frame, payload identity, history seed or sequence may change.
    let mut admission =
        crate::migration_domain_validation::ProjectMigrationSourceValidation::from_head(
            storage,
            &before_head,
            registry,
        )
        .await?;
    let before_recovery_head = BlobId::for_bytes(&serde_json::to_vec(&before_head)?);
    let after_recovery_head = BlobId::for_bytes(&serde_json::to_vec(&after_head)?);
    let mut mapped_recovery = BTreeMap::new();
    for old in &intent.before {
        if old.path.starts_with(".cell/recovery/") && old.path.ends_with(".rec") {
            let decoded =
                crate::session_recovery::RecoveryLog::decode(&backup_read(storage, old).await?)
                    .map_err(|e| invalid(e.to_string()))?;
            if !decoded.tail.is_empty() {
                return Err(invalid("migration source recovery has a truncated tail"));
            }
            admission
                .validate_recovery_log(storage, &old.path, &decoded.log)
                .await?;
            let mut log = decoded.log;
            if log.header.base_head == before_recovery_head {
                log.header.base_head = after_recovery_head;
                let epoch = crate::session_recovery::recovery_epoch_root(
                    log.header.session,
                    after_recovery_head,
                )
                .map_err(|e| invalid(e.to_string()))?;
                let name = old
                    .path
                    .rsplit('/')
                    .next()
                    .ok_or_else(|| invalid("invalid recovery source path"))?;
                let target = format!("{}/{}", epoch.path(), name);
                let encoded = log.encode().map_err(|e| invalid(e.to_string()))?;
                let expected = FileImage {
                    path: target.clone(),
                    hash: BlobId::for_bytes(&encoded),
                    len: encoded.len() as u64,
                };
                if image(&intent.after, &target)? != &expected {
                    return Err(invalid(
                        "migration changes recovery frames beyond their Head binding",
                    ));
                }
                mapped_recovery.insert(target, expected);
            }
        }
    }
    admission.finish_recovery_validation(storage).await?;
    for file in &intent.after {
        if intent.before.iter().any(|old| old.path == file.path) {
            continue;
        }
        if !file.path.starts_with(".cell/publication/objects/")
            && !mapped_recovery.contains_key(&file.path)
        {
            return Err(invalid("migration creates unrelated project content"));
        }
    }
    // Every live project file belongs to one of the complete protected images.
    // Partial new staging is allowed; missing or changed original files are not.
    let actual: BTreeMap<_, _> = inventory(storage)
        .await?
        .into_iter()
        .map(|f| (f.path.clone(), f))
        .collect();
    for old in &intent.before {
        let current = actual
            .get(&old.path)
            .ok_or_else(|| invalid("original migration closure file disappeared"))?;
        if current != old && Some(current) != intent.after.iter().find(|f| f.path == old.path) {
            return Err(invalid(
                "migration half-state contains an unrelated source change",
            ));
        }
    }
    for current in actual.values() {
        if !intent.before.contains(current) && !intent.after.contains(current) {
            return Err(invalid("migration half-state contains unprotected files"));
        }
    }
    // The protected candidate catalog must bind the exact new Manifest.
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    let catalog: ResourceCatalog =
        serde_json::from_slice(&publisher.object(after_head.catalog_hash).await?)?;
    if catalog.project_id != intent.plan.project_id
        || catalog.project_manifest_hash != Some(image(&intent.after, "project.json")?.hash)
    {
        return Err(invalid(
            "migration candidate catalog does not bind new Manifest",
        ));
    }
    db::validate_catalog(&catalog).map_err(|e| invalid(e.to_string()))?;
    let mut expected_catalog: ResourceCatalog =
        serde_json::from_slice(&publisher.object(before_head.catalog_hash).await?)?;
    expected_catalog.project_manifest_hash = catalog.project_manifest_hash;
    if catalog != expected_catalog {
        return Err(invalid("migration candidate changes catalog content"));
    }
    // Use the actual typed Session reader for both protected roots before
    // writer acquisition. The generic JSON comparison below then proves the
    // complete retained author/history payload changed only as allowed.
    for head in [&before_head, &after_head] {
        crate::session_refs::decode(
            storage,
            head.generation,
            &publisher.object(head.catalog_hash).await?,
            &publisher.object(head.session_hash).await?,
        )
        .await?;
    }
    validate_session_rewrite(
        &publisher,
        &before_head,
        &after_head,
        image(&intent.after, "project.json")?.hash,
    )
    .await?;
    Ok(())
}

// Validation is read-only: never call the writer helper while admitting recovery.
async fn validate_session_rewrite<S: AsyncStorage>(
    publisher: &ProjectPublisher<S>,
    before: &ProjectHead,
    after: &ProjectHead,
    manifest_hash: BlobId,
) -> Result<(), ProjectCommitError> {
    let mut old: serde_json::Value =
        serde_json::from_slice(&publisher.object(before.session_hash).await?)?;
    let new: serde_json::Value =
        serde_json::from_slice(&publisher.object(after.session_hash).await?)?;
    if old.get("revision").and_then(|v| v.as_u64()) != Some(before.generation)
        || new.get("revision").and_then(|v| v.as_u64()) != Some(after.generation)
    {
        return Err(invalid("migration Session revision mismatch"));
    }
    old["revision"] = after.generation.into();
    if let Some(old_ref) = old.get("retained_author").filter(|v| !v.is_null()).cloned() {
        let new_ref = new
            .get("retained_author")
            .ok_or_else(|| invalid("migration drops retained author"))?;
        let old_hash: BlobId = serde_json::from_value(old_ref["blob"].clone())?;
        let new_hash: BlobId = serde_json::from_value(new_ref["blob"].clone())?;
        let old_bytes = publisher.object(old_hash).await?;
        let new_bytes = publisher.object(new_hash).await?;
        if old_ref["len"].as_u64() != Some(old_bytes.len() as u64)
            || new_ref["len"].as_u64() != Some(new_bytes.len() as u64)
        {
            return Err(invalid("migration retained author length mismatch"));
        }
        let mut old_author: serde_json::Value = serde_json::from_slice(&old_bytes)?;
        let new_author: serde_json::Value = serde_json::from_slice(&new_bytes)?;
        old_author["record"]["revision"] = after.generation.into();
        old_author["catalog"]["project_manifest_hash"] = serde_json::to_value(manifest_hash)?;
        if old_author != new_author {
            return Err(invalid("migration changes retained author/history"));
        }
        let mut expected_ref = old_ref;
        expected_ref["blob"] = serde_json::to_value(new_hash)?;
        expected_ref["len"] = (new_bytes.len() as u64).into();
        if &expected_ref != new_ref {
            return Err(invalid("migration changes retained author identity"));
        }
        old["retained_author"] = new_ref.clone();
    }
    if old != new {
        return Err(invalid(
            "migration changes Session content beyond envelope revision",
        ));
    }
    Ok(())
}

pub(crate) async fn recover<S: AsyncStorage>(
    storage: &S,
    command_id: ProjectCommandId,
    direction: ProjectFormatMigrationDirection,
    check: impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<ProjectFormatMigrationProof, ProjectCommitError> {
    recover_with_domains(
        storage,
        command_id,
        direction,
        &crate::ProjectMigrationDomainRegistry::default(),
        check,
    )
    .await
}

pub(crate) async fn recover_with_domains<S: AsyncStorage>(
    storage: &S,
    command_id: ProjectCommandId,
    direction: ProjectFormatMigrationDirection,
    registry: &crate::ProjectMigrationDomainRegistry,
    mut check: impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<ProjectFormatMigrationProof, ProjectCommitError> {
    if let Some((intent, raw)) = lookup_intent(storage, command_id).await? {
        if let Some(raw_proof) = optional(storage, &proof_path(command_id)).await? {
            let proof: ProjectFormatMigrationProof = serde_json::from_slice(&raw_proof)?;
            validate_proof(&intent, &raw, &proof)?;
            if proof.direction != direction {
                return Err(invalid(
                    "migration is already terminal in the other direction",
                ));
            }
            // Proof exists: finish durability/cleanup only. Never reinstall roots.
            return confirm_result(storage, command_id, &proof, &mut check).await;
        }
    }
    check()?;
    validate_recovery_with_domains(storage, command_id, registry).await?;
    let (intent, raw) = required_active_intent(storage, command_id).await?;
    settle(storage, &intent, &raw, direction, registry, &mut check).await
}
async fn settle<S: AsyncStorage>(
    storage: &S,
    intent: &MigrationJournalV2,
    raw: &[u8],
    direction: ProjectFormatMigrationDirection,
    registry: &crate::ProjectMigrationDomainRegistry,
    check: &mut impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<ProjectFormatMigrationProof, ProjectCommitError> {
    validate_recovery_with_domains(storage, intent.plan.command_id, registry).await?;
    persist_attempt_intent(storage, intent, raw, check).await?;
    let selected = match direction {
        ProjectFormatMigrationDirection::Complete => &intent.after,
        ProjectFormatMigrationDirection::RollBack => &intent.before,
    };
    // Install additional new immutable objects/epochs before switching envelopes.
    for file in selected {
        if file.path == "project.json" || file.path == PROJECT_HEAD_PATH {
            continue;
        }
        let current = optional(storage, &file.path).await?;
        if current.as_deref().map(BlobId::for_bytes) != Some(file.hash) {
            write(
                storage,
                &file.path,
                &backup_read(storage, file).await?,
                check,
            )
            .await?;
        }
    }
    flush(storage, check).await?;
    for name in ["project.json", PROJECT_HEAD_PATH] {
        let data = backup_read(storage, image(selected, name)?).await?;
        write(storage, name, &data, check).await?;
        flush(storage, check).await?;
        if read(storage, name).await? != data {
            return Err(invalid("migration envelope readback mismatch"));
        }
    }
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    publisher
        .preflight_for_migration(&MigrationJournalAdmission {
            command_id: intent.plan.command_id,
            intent_hash: BlobId::for_bytes(raw),
        })
        .await?;
    crate::session_recovery::preflight(storage)
        .await
        .map_err(|e| invalid(e.to_string()))?;
    // Reuse the normal settled-publication read and typed Session decoder with
    // admission for this exact guard only; ordinary state loading remains gated.
    let (head, _, catalog, session) = publisher
        .load_state_for_migration(&MigrationJournalAdmission {
            command_id: intent.plan.command_id,
            intent_hash: BlobId::for_bytes(raw),
        })
        .await?
        .ok_or_else(|| invalid("migration terminal Head missing"))?;
    let state = crate::session_refs::decode(storage, head.generation, &catalog, &session).await?;
    state.state.validate().map_err(|e| invalid(e.to_string()))?;
    let proof = ProjectFormatMigrationProof {
        schema_version: 1,
        command_id: intent.plan.command_id,
        project_id: intent.plan.project_id,
        intent_hash: BlobId::for_bytes(raw),
        plan_hash: BlobId::for_bytes(&bytes(&intent.plan)?),
        direction,
        manifest_hash: image(selected, "project.json")?.hash,
        head_hash: image(selected, PROJECT_HEAD_PATH)?.hash,
    };
    let proof_bytes = bytes(&proof)?;
    if let Some(existing) = optional(storage, &proof_path(intent.plan.command_id)).await? {
        if existing != proof_bytes {
            return Err(invalid("migration result is immutable"));
        }
    } else {
        write(
            storage,
            &proof_path(intent.plan.command_id),
            &proof_bytes,
            check,
        )
        .await?;
    }
    flush(storage, check).await?;
    if read(storage, &proof_path(intent.plan.command_id)).await? != proof_bytes {
        return Err(invalid("migration result readback mismatch"));
    }
    validate_proof(intent, raw, &proof)?;
    confirm_result(storage, intent.plan.command_id, &proof, check).await
}

// A visible proof is an observation until the sole writer has confirmed its
// flush. In particular, an error after proof write but before flush is Unknown.
async fn confirm_result<S: AsyncStorage>(
    storage: &S,
    command_id: ProjectCommandId,
    expected: &ProjectFormatMigrationProof,
    check: &mut impl FnMut() -> Result<(), ProjectCommitError>,
) -> Result<ProjectFormatMigrationProof, ProjectCommitError> {
    check()?;
    let (intent, intent_image) = lookup_intent(storage, command_id)
        .await?
        .ok_or_else(|| invalid("migration result intent missing"))?;
    let proof_image = read(storage, &proof_path(command_id)).await?;
    let observed: ProjectFormatMigrationProof = serde_json::from_slice(&proof_image)?;
    validate_proof(&intent, &intent_image, &observed)?;
    if &observed != expected {
        return Err(invalid(
            "migration result changed before durability confirmation",
        ));
    }
    persist_attempt_intent(storage, &intent, &intent_image, check).await?;
    flush(storage, check).await?;
    let (_, current_intent) = lookup_intent(storage, command_id)
        .await?
        .ok_or_else(|| invalid("migration result intent disappeared"))?;
    if current_intent != intent_image
        || read(storage, &proof_path(command_id)).await? != proof_image
    {
        return Err(invalid(
            "migration result changed during durability confirmation",
        ));
    }
    if let Some((active, active_image)) = active_intent(storage).await? {
        if active.plan.command_id == command_id {
            if active_image != intent_image {
                return Err(invalid(
                    "active migration record differs from its immutable attempt",
                ));
            }
            // An existing proof is a cleanup obligation, never permission to
            // replay old roots over current work. The chosen closure must match.
            let selected = match expected.direction {
                ProjectFormatMigrationDirection::Complete => &intent.after,
                ProjectFormatMigrationDirection::RollBack => &intent.before,
            };
            for file in selected {
                let current = read(storage, &file.path).await?;
                if current.len() as u64 != file.len || BlobId::for_bytes(&current) != file.hash {
                    return Err(invalid("terminal migration closure changed before cleanup"));
                }
            }
            for current in inventory(storage).await? {
                if !intent.before.contains(&current) && !intent.after.contains(&current) {
                    return Err(invalid("terminal migration contains unprotected files"));
                }
            }
            validate_active_terminal_envelopes(storage, &intent, expected).await?;
            ProjectPublisher::new(BorrowedStorage(storage))
                .preflight_for_migration(&MigrationJournalAdmission {
                    command_id,
                    intent_hash: BlobId::for_bytes(&intent_image),
                })
                .await?;
            let index = TerminalIndex {
                schema_version: 1,
                kind: MigrationTerminalKind::UiAuthorDeltaMigrationTerminal,
                command_id,
                intent_hash: BlobId::for_bytes(&intent_image),
                proof_hash: BlobId::for_bytes(&proof_image),
                direction: expected.direction,
            };
            let index_image = bytes(&index)?;
            write(storage, TERMINAL, &index_image, check).await?;
            flush(storage, check).await?;
            if read(storage, TERMINAL).await? != index_image {
                return Err(invalid("migration terminal index readback mismatch"));
            }
            // Guard cleanup happens only after every chosen root and terminal
            // receipt is durable. A failure here remains Unknown under this CID.
            if required_active_intent(storage, command_id).await?.1 != intent_image {
                return Err(invalid("migration guard changed before cleanup"));
            }
            check()?;
            storage
                .remove_async(&path(&migration_journal_path(command_id))?)
                .await?;
            check()?;
            flush(storage, check).await?;
            if active_intent(storage).await?.is_some() {
                return Err(invalid("migration guard remains after cleanup"));
            }
        }
    }
    // A prior unlink may have become visible before its directory sync failed.
    // Confirm this original CID's absence through the Storage Port even when
    // no active record is currently visible. Historical queries synchronize the
    // same parent without deleting or recreating any newer guard.
    if terminal_result(storage).await?.is_none() {
        return Err(invalid(
            "migration terminal index missing before result confirmation",
        ));
    }
    let guard_name = migration_journal_path(command_id);
    if optional(storage, &guard_name).await?.is_some() {
        return Err(invalid(
            "migration guard remains before absence confirmation",
        ));
    }
    flush_parent(storage, &guard_name, check).await?;
    flush(storage, check).await?;
    if optional(storage, &guard_name).await?.is_some() {
        return Err(invalid(
            "migration guard reappeared during absence confirmation",
        ));
    }
    Ok(expected.clone())
}

#[cfg(not(target_arch = "wasm32"))]
async fn confirm_desktop_result(
    root: &std::path::Path,
    expected: &ProjectFormatMigrationProof,
) -> Result<ProjectFormatMigrationProof, ProjectStoreError> {
    let layout = db::ProjectLayout::new(root)
        .map_err(|e| store_error(ProjectStoreErrorCode::InvalidLocator, e))?;
    let mut lease = crate::ProjectWriteLease::acquire(&layout, expected.project_id)
        .map_err(|e| store_error(ProjectStoreErrorCode::LeaseBusy, e))?;
    let storage = desktop_storage(root, true)?;
    confirm_result(&storage, expected.command_id, expected, &mut || {
        if let Some(error) = lease.health_error() {
            return Err(invalid(error));
        }
        lease.heartbeat().map_err(|e| invalid(e.to_string()))
    })
    .await
    .map_err(|e| {
        ProjectStoreError::OutcomeUnknown(Box::new(store_error(
            ProjectStoreErrorCode::StorageUnavailable,
            e,
        )))
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn desktop_storage(
    root: &std::path::Path,
    writable: bool,
) -> Result<cell_storage::DesktopFsStorage, ProjectStoreError> {
    let builder = cell_storage::DesktopFsStorage::builder();
    let result = if writable {
        builder.mount(StorageScheme::Project, root).build()
    } else {
        builder
            .mount_read_only(StorageScheme::Project, root)
            .build()
    };
    result.map_err(|e| store_error(ProjectStoreErrorCode::StorageUnavailable, e))
}
fn store_error(code: ProjectStoreErrorCode, error: impl std::fmt::Display) -> ProjectStoreError {
    ProjectStoreError::provider_with_code(code, "explicit project format migration", error)
}
#[cfg(not(target_arch = "wasm32"))]
pub async fn inspect_desktop_format_migration(
    root: impl AsRef<std::path::Path>,
) -> Result<Option<ProjectCommandId>, ProjectStoreError> {
    let storage = desktop_storage(root.as_ref(), false)?;
    Ok(inspect(&storage)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?
        .map(|(_, command)| command))
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn plan_desktop_format_migration(
    root: impl AsRef<std::path::Path>,
    command_id: ProjectCommandId,
) -> Result<ProjectFormatMigrationPlan, ProjectStoreError> {
    plan_desktop_format_migration_with_domains(
        root,
        command_id,
        &crate::ProjectMigrationDomainRegistry::default(),
    )
    .await
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn plan_desktop_format_migration_with_domains(
    root: impl AsRef<std::path::Path>,
    command_id: ProjectCommandId,
    registry: &crate::ProjectMigrationDomainRegistry,
) -> Result<ProjectFormatMigrationPlan, ProjectStoreError> {
    let storage = desktop_storage(root.as_ref(), false)?;
    plan_with_domains(&storage, command_id, registry)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))
}
#[cfg(not(target_arch = "wasm32"))]
pub async fn query_desktop_format_migration(
    root: impl AsRef<std::path::Path>,
    command_id: ProjectCommandId,
) -> Result<ProjectFormatMigrationState, ProjectStoreError> {
    let storage = desktop_storage(root.as_ref(), false)?;
    let observed = query(&storage, command_id)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?;
    match observed {
        ProjectFormatMigrationState::Settled(proof) => Ok(ProjectFormatMigrationState::Settled(
            confirm_desktop_result(root.as_ref(), &proof).await?,
        )),
        state => Ok(state),
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub async fn execute_desktop_format_migration(
    root: impl AsRef<std::path::Path>,
    expected: &ProjectFormatMigrationPlan,
) -> Result<ProjectFormatMigrationProof, ProjectStoreError> {
    execute_desktop_format_migration_with_domains(
        root,
        expected,
        &crate::ProjectMigrationDomainRegistry::default(),
    )
    .await
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn execute_desktop_format_migration_with_domains(
    root: impl AsRef<std::path::Path>,
    expected: &ProjectFormatMigrationPlan,
    registry: &crate::ProjectMigrationDomainRegistry,
) -> Result<ProjectFormatMigrationProof, ProjectStoreError> {
    let root = root.as_ref();
    let readonly = desktop_storage(root, false)?;
    if let ProjectFormatMigrationState::Settled(proof) = query(&readonly, expected.command_id)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?
    {
        if proof.plan_hash
            != BlobId::for_bytes(
                &bytes(expected)
                    .map_err(|e| store_error(ProjectStoreErrorCode::InvalidRequest, e))?,
            )
        {
            return Err(store_error(
                ProjectStoreErrorCode::Conflict,
                "migration command reused with another plan",
            ));
        }
        return confirm_desktop_result(root, &proof).await;
    }
    if plan_with_domains(&readonly, expected.command_id, registry)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?
        != *expected
    {
        return Err(store_error(
            ProjectStoreErrorCode::Conflict,
            "migration plan source changed",
        ));
    }
    let layout = db::ProjectLayout::new(root)
        .map_err(|e| store_error(ProjectStoreErrorCode::InvalidLocator, e))?;
    let mut lease = crate::ProjectWriteLease::acquire(&layout, expected.project_id)
        .map_err(|e| store_error(ProjectStoreErrorCode::LeaseBusy, e))?;
    let storage = desktop_storage(root, true)?;
    let result = execute_with_domains(&storage, expected, registry, || {
        if let Some(error) = lease.health_error() {
            return Err(invalid(error));
        }
        lease.heartbeat().map_err(|e| invalid(e.to_string()))
    })
    .await;
    match result {
        Ok(proof) => Ok(proof),
        Err(error) => match lookup_intent(&storage, expected.command_id).await {
            Ok(None) => Err(store_error(ProjectStoreErrorCode::Conflict, error)),
            _ => Err(ProjectStoreError::OutcomeUnknown(Box::new(store_error(
                ProjectStoreErrorCode::StorageUnavailable,
                error,
            )))),
        },
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub async fn recover_desktop_format_migration(
    root: impl AsRef<std::path::Path>,
    command_id: ProjectCommandId,
    direction: ProjectFormatMigrationDirection,
) -> Result<ProjectFormatMigrationProof, ProjectStoreError> {
    recover_desktop_format_migration_with_domains(
        root,
        command_id,
        direction,
        &crate::ProjectMigrationDomainRegistry::default(),
    )
    .await
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn recover_desktop_format_migration_with_domains(
    root: impl AsRef<std::path::Path>,
    command_id: ProjectCommandId,
    direction: ProjectFormatMigrationDirection,
    registry: &crate::ProjectMigrationDomainRegistry,
) -> Result<ProjectFormatMigrationProof, ProjectStoreError> {
    let root = root.as_ref();
    let readonly = desktop_storage(root, false)?;
    if let ProjectFormatMigrationState::Settled(proof) = query(&readonly, command_id)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?
    {
        if proof.direction != direction {
            return Err(store_error(
                ProjectStoreErrorCode::Conflict,
                "migration already settled in another direction",
            ));
        }
        return confirm_desktop_result(root, &proof).await;
    }
    validate_recovery_with_domains(&readonly, command_id, registry)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?;
    let raw = read(&readonly, &migration_journal_path(command_id))
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?;
    let intent: MigrationJournalV2 = serde_json::from_slice(&raw)
        .map_err(|e| store_error(ProjectStoreErrorCode::InvalidRequest, e))?;
    let layout = db::ProjectLayout::new(root)
        .map_err(|e| store_error(ProjectStoreErrorCode::InvalidLocator, e))?;
    let mut lease = crate::ProjectWriteLease::acquire(&layout, intent.plan.project_id)
        .map_err(|e| store_error(ProjectStoreErrorCode::LeaseBusy, e))?;
    let storage = desktop_storage(root, true)?;
    // Recheck the exact intent, not merely its command ID, after lease acquisition.
    if read(&storage, &migration_journal_path(command_id))
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?
        != raw
    {
        return Err(store_error(
            ProjectStoreErrorCode::Conflict,
            "migration intent changed during lease acquisition",
        ));
    }
    recover_with_domains(&storage, command_id, direction, registry, || {
        if let Some(error) = lease.health_error() {
            return Err(invalid(error));
        }
        lease.heartbeat().map_err(|e| invalid(e.to_string()))
    })
    .await
    .map_err(|e| {
        ProjectStoreError::OutcomeUnknown(Box::new(store_error(
            ProjectStoreErrorCode::StorageUnavailable,
            e,
        )))
    })
}

#[cfg(target_arch = "wasm32")]
pub async fn inspect_web_format_migration(
    database: &str,
    project: ProjectId,
) -> Result<Option<ProjectCommandId>, ProjectStoreError> {
    let storage = cell_storage::WebHybridStorage::open(database)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::StorageUnavailable, e))?;
    let inspected = inspect(&storage)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?;
    match inspected {
        Some((actual, _)) if actual != project => Err(store_error(
            ProjectStoreErrorCode::Conflict,
            "database project identity mismatch",
        )),
        value => Ok(value.map(|(_, command)| command)),
    }
}

#[cfg(target_arch = "wasm32")]
pub async fn plan_web_format_migration(
    database: &str,
    project: ProjectId,
    command_id: ProjectCommandId,
) -> Result<ProjectFormatMigrationPlan, ProjectStoreError> {
    plan_web_format_migration_with_domains(
        database,
        project,
        command_id,
        &crate::ProjectMigrationDomainRegistry::default(),
    )
    .await
}

#[cfg(target_arch = "wasm32")]
pub async fn plan_web_format_migration_with_domains(
    database: &str,
    project: ProjectId,
    command_id: ProjectCommandId,
    registry: &crate::ProjectMigrationDomainRegistry,
) -> Result<ProjectFormatMigrationPlan, ProjectStoreError> {
    let storage = cell_storage::WebHybridStorage::open(database)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::StorageUnavailable, e))?;
    let result = plan_with_domains(&storage, command_id, registry)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?;
    if result.project_id != project {
        return Err(store_error(
            ProjectStoreErrorCode::Conflict,
            "database project identity mismatch",
        ));
    }
    Ok(result)
}
#[cfg(target_arch = "wasm32")]
pub async fn query_web_format_migration(
    database: &str,
    project: ProjectId,
    command_id: ProjectCommandId,
) -> Result<ProjectFormatMigrationState, ProjectStoreError> {
    let storage = cell_storage::WebHybridStorage::open(database)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::StorageUnavailable, e))?;
    let state = query(&storage, command_id)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?;
    if let ProjectFormatMigrationState::Settled(proof) = &state {
        if proof.project_id != project {
            return Err(store_error(
                ProjectStoreErrorCode::Conflict,
                "database project identity mismatch",
            ));
        }
    }
    match state {
        ProjectFormatMigrationState::Settled(proof) => {
            let _lease = crate::WebProjectWriteLease::acquire(project)
                .await
                .map_err(|e| store_error(ProjectStoreErrorCode::LeaseBusy, e))?;
            let proof = confirm_result(&storage, command_id, &proof, &mut || Ok(()))
                .await
                .map_err(|e| {
                    ProjectStoreError::OutcomeUnknown(Box::new(store_error(
                        ProjectStoreErrorCode::StorageUnavailable,
                        e,
                    )))
                })?;
            Ok(ProjectFormatMigrationState::Settled(proof))
        }
        state => Ok(state),
    }
}
#[cfg(target_arch = "wasm32")]
pub async fn execute_web_format_migration(
    database: &str,
    project: ProjectId,
    expected: &ProjectFormatMigrationPlan,
) -> Result<ProjectFormatMigrationProof, ProjectStoreError> {
    execute_web_format_migration_with_domains(
        database,
        project,
        expected,
        &crate::ProjectMigrationDomainRegistry::default(),
    )
    .await
}

#[cfg(target_arch = "wasm32")]
pub async fn execute_web_format_migration_with_domains(
    database: &str,
    project: ProjectId,
    expected: &ProjectFormatMigrationPlan,
    registry: &crate::ProjectMigrationDomainRegistry,
) -> Result<ProjectFormatMigrationProof, ProjectStoreError> {
    if expected.project_id != project {
        return Err(store_error(
            ProjectStoreErrorCode::Conflict,
            "database project identity mismatch",
        ));
    }
    let storage = cell_storage::WebHybridStorage::open(database)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::StorageUnavailable, e))?;
    if let ProjectFormatMigrationState::Settled(proof) = query(&storage, expected.command_id)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?
    {
        if proof.plan_hash
            != BlobId::for_bytes(
                &bytes(expected)
                    .map_err(|e| store_error(ProjectStoreErrorCode::InvalidRequest, e))?,
            )
        {
            return Err(store_error(
                ProjectStoreErrorCode::Conflict,
                "migration command reused with another plan",
            ));
        }
        let _lease = crate::WebProjectWriteLease::acquire(project)
            .await
            .map_err(|e| store_error(ProjectStoreErrorCode::LeaseBusy, e))?;
        return confirm_result(&storage, expected.command_id, &proof, &mut || Ok(()))
            .await
            .map_err(|e| {
                ProjectStoreError::OutcomeUnknown(Box::new(store_error(
                    ProjectStoreErrorCode::StorageUnavailable,
                    e,
                )))
            });
    }
    if plan_with_domains(&storage, expected.command_id, registry)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?
        != *expected
    {
        return Err(store_error(
            ProjectStoreErrorCode::Conflict,
            "migration plan source changed",
        ));
    }
    let _lease = crate::WebProjectWriteLease::acquire(project)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::LeaseBusy, e))?;
    // Web Locks holds exclusivity until this future and every awaited I/O retire.
    match execute_with_domains(&storage, expected, registry, || Ok(())).await {
        Ok(proof) => Ok(proof),
        Err(error) => match lookup_intent(&storage, expected.command_id).await {
            Ok(None) => Err(store_error(ProjectStoreErrorCode::Conflict, error)),
            _ => Err(ProjectStoreError::OutcomeUnknown(Box::new(store_error(
                ProjectStoreErrorCode::StorageUnavailable,
                error,
            )))),
        },
    }
}
#[cfg(target_arch = "wasm32")]
pub async fn recover_web_format_migration(
    database: &str,
    project: ProjectId,
    command_id: ProjectCommandId,
    direction: ProjectFormatMigrationDirection,
) -> Result<ProjectFormatMigrationProof, ProjectStoreError> {
    recover_web_format_migration_with_domains(
        database,
        project,
        command_id,
        direction,
        &crate::ProjectMigrationDomainRegistry::default(),
    )
    .await
}

#[cfg(target_arch = "wasm32")]
pub async fn recover_web_format_migration_with_domains(
    database: &str,
    project: ProjectId,
    command_id: ProjectCommandId,
    direction: ProjectFormatMigrationDirection,
    registry: &crate::ProjectMigrationDomainRegistry,
) -> Result<ProjectFormatMigrationProof, ProjectStoreError> {
    let storage = cell_storage::WebHybridStorage::open(database)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::StorageUnavailable, e))?;
    if let ProjectFormatMigrationState::Settled(proof) = query(&storage, command_id)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?
    {
        if proof.project_id != project || proof.direction != direction {
            return Err(store_error(
                ProjectStoreErrorCode::Conflict,
                "migration result does not match selected project/direction",
            ));
        }
        let _lease = crate::WebProjectWriteLease::acquire(project)
            .await
            .map_err(|e| store_error(ProjectStoreErrorCode::LeaseBusy, e))?;
        return confirm_result(&storage, command_id, &proof, &mut || Ok(()))
            .await
            .map_err(|e| {
                ProjectStoreError::OutcomeUnknown(Box::new(store_error(
                    ProjectStoreErrorCode::StorageUnavailable,
                    e,
                )))
            });
    }
    validate_recovery_with_domains(&storage, command_id, registry)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?;
    let raw = read(&storage, &migration_journal_path(command_id))
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?;
    let intent: MigrationJournalV2 = serde_json::from_slice(&raw)
        .map_err(|e| store_error(ProjectStoreErrorCode::InvalidRequest, e))?;
    if intent.plan.project_id != project {
        return Err(store_error(
            ProjectStoreErrorCode::Conflict,
            "database project identity mismatch",
        ));
    }
    let _lease = crate::WebProjectWriteLease::acquire(project)
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::LeaseBusy, e))?;
    if read(&storage, &migration_journal_path(command_id))
        .await
        .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))?
        != raw
    {
        return Err(store_error(
            ProjectStoreErrorCode::Conflict,
            "migration intent changed during lease acquisition",
        ));
    }
    recover_with_domains(&storage, command_id, direction, registry, || Ok(()))
        .await
        .map_err(|e| {
            ProjectStoreError::OutcomeUnknown(Box::new(store_error(
                ProjectStoreErrorCode::StorageUnavailable,
                e,
            )))
        })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "format_migration_qa.rs"]
mod qa;
