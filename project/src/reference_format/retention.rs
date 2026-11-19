//! Inventory at a settled reference HEAD. A successful report describes only
//! durable roots. The host owns live holder exclusion, planning and deletion.
use super::*;
use crate::{ProjectAccessMode, ProjectDomainAdapter};
use cell_storage::{
    AsyncStorage, OperationContext, StorageError, StorageMetadata, StorageScheme, VirtualPath,
};
use db::{BlobId, ProjectId};
use serde::{Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct ReferenceRetentionRole(&'static str);

impl ReferenceRetentionRole {
    pub fn as_str(self) -> &'static str {
        self.0
    }
}

impl From<Role> for ReferenceRetentionRole {
    fn from(role: Role) -> Self {
        Self(match role {
            Role::RawBody => "raw_body",
            Role::Catalog => "catalog",
            Role::Settings => "settings",
            Role::Folders => "folders",
            Role::ResourceArchive => "resource_archive",
            Role::PublishedCommit => "published_commit",
            Role::Image => "image",
            Role::IndexNode => "index_node",
            Role::AuthorOwner => "author_owner",
            Role::SavedOwner => "saved_owner",
            Role::HistoryEntry => "history_entry",
            Role::Effect => "effect",
            Role::Delta => "delta",
            Role::Diff => "diff",
            Role::Request => "request",
            Role::ImportProof => "import_proof",
            Role::HistoryNode => "history_node",
            Role::HistoryRoot => "history_root",
            Role::TerminalResult => "terminal_result",
            Role::StateRoot => "state_root",
            Role::WalFrame => "wal_frame",
            Role::Checkpoint => "checkpoint",
            Role::PublicationPlan => "publication_plan",
        })
    }
}

// Separate fixed maintenance bounds. These do not change recovery or history admission.
const MAX_INVENTORY_OBJECTS: usize = 262_144;
const MAX_INVENTORY_BYTES: u64 = 2 << 30;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceRetentionReason {
    ColdRecovery,
    PublishedVersion,
    CatalogRevision,
    ArchiveImage,
    ResultMaterial,
    OpaqueBody,
    CreationRecovery,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReferenceRetentionObject {
    #[serde(serialize_with = "serialize_path")]
    pub path: VirtualPath,
    pub digest: BlobId,
    pub bytes: u64,
    pub roles: BTreeSet<ReferenceRetentionRole>,
    pub reasons: BTreeSet<ReferenceRetentionReason>,
}

fn serialize_path<S: Serializer>(path: &VirtualPath, s: S) -> std::result::Result<S::Ok, S::Error> {
    s.serialize_str(path.path())
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReferenceRetentionInventory {
    pub project: ProjectId,
    pub head: BlobId,
    pub storage_generation: u64,
    pub retained: Vec<ReferenceRetentionObject>,
    pub candidates: Vec<ReferenceRetentionObject>,
    pub retained_bytes: u64,
    pub candidate_bytes: u64,
}

type CapturedRefs = BTreeMap<(BlobId, Role), ObjectRef>;

#[derive(Default)]
struct CapturedReads {
    refs: CapturedRefs,
    hydrated_archive_images: BTreeSet<BlobId>,
}

#[derive(Clone, Default)]
pub(super) struct ReadCapture(Arc<Mutex<CapturedReads>>);

impl ReadCapture {
    pub(super) fn record(&self, reference: &ObjectRef) -> Result<()> {
        use std::collections::btree_map::Entry;
        let mut capture = self.0.lock().map_err(io)?;
        let refs = &mut capture.refs;
        let count = refs.len();
        match refs.entry((reference.digest, reference.role)) {
            Entry::Vacant(slot) => {
                require(
                    count < MAX_INVENTORY_OBJECTS,
                    "retention capture object bound",
                )?;
                slot.insert(reference.clone());
            }
            Entry::Occupied(slot) => require(
                slot.get() == reference,
                "retention reference identity conflict",
            )?,
        }
        Ok(())
    }

    pub(super) fn archive_image(&self, reference: &ObjectRef) -> Result<()> {
        let mut capture = self.0.lock().map_err(io)?;
        require(
            capture.refs.get(&(reference.digest, Role::Image)) == Some(reference),
            "retention archive image was not byte verified",
        )?;
        capture.hydrated_archive_images.insert(reference.digest);
        Ok(())
    }

    fn finish(self) -> Result<CapturedReads> {
        let refs =
            Arc::try_unwrap(self.0).map_err(|_| invalid("retention capture still shared"))?;
        refs.into_inner().map_err(io)
    }
}

fn path(name: &str) -> Result<VirtualPath> {
    VirtualPath::new(StorageScheme::Project, name).map_err(io)
}

async fn list<S: AsyncStorage>(storage: &S, directory: &str) -> Result<Vec<StorageMetadata>> {
    let parent = path(directory)?;
    let children = match storage.list_async(&parent).await {
        Ok(children) => children,
        Err(StorageError::NotFound(missing)) if missing == parent => {
            confirm_directory_absent(storage, &parent).await?;
            Vec::new()
        }
        Err(error) => return Err(io(error)),
    };
    require(
        children.len() <= MAX_INVENTORY_OBJECTS,
        "retention listing bound",
    )?;
    for child in &children {
        require(
            child.path.parent().as_ref() == Some(&parent),
            "unexpected retention listing path",
        )?;
    }
    Ok(children)
}

async fn confirm_directory_absent<S: AsyncStorage>(
    storage: &S,
    directory: &VirtualPath,
) -> Result<()> {
    // Some native listing errors identify the containing directory when a
    // child disappears. Only a fresh metadata absence makes it optional.
    match storage.metadata_async(directory).await {
        Err(StorageError::NotFound(missing)) if &missing == directory => Ok(()),
        Err(error) => Err(io(error)),
        Ok(_) => Err(crate::ProjectCommandError::new(
            ProjectErrorCode::RecoveryRequired,
            format!(
                "retention directory listing was incomplete: {}",
                directory.path()
            ),
        )),
    }
}

fn control(path: &VirtualPath) -> crate::ProjectCommandError {
    crate::ProjectCommandError::new(
        ProjectErrorCode::RecoveryRequired,
        format!("unrecognized reference retention root: {}", path.path()),
    )
}

fn head_conflict() -> crate::ProjectCommandError {
    crate::ProjectCommandError::new(
        ProjectErrorCode::RevisionConflict,
        "reference retention HEAD changed",
    )
}

fn canonical_id(raw: &str) -> bool {
    raw.parse::<cell_id::CellId>()
        .is_ok_and(|id| id.to_string() == raw)
}

fn canonical_uint(raw: &str) -> bool {
    raw.parse::<u64>().is_ok_and(|n| n.to_string() == raw)
}

fn native_owner_metadata(name: &str) -> bool {
    name.strip_prefix(".cell/session.reclaim-")
        .is_some_and(canonical_id)
        || name
            .strip_prefix(".cell/session.owner-")
            .and_then(|rest| rest.strip_suffix(".tmp"))
            .is_some_and(canonical_id)
}

fn native_lease_journal_file(name: &str, directory: &str) -> bool {
    match directory {
        ".cell/journal/lease-heartbeats" => {
            if name.strip_suffix(".json").is_some_and(canonical_id) {
                return true;
            }
            name.strip_prefix(".heartbeat-")
                .and_then(|rest| rest.strip_suffix(".tmp"))
                .and_then(|rest| rest.rsplit_once('-'))
                .and_then(|(owner, seq)| owner.rsplit_once('-').map(|(id, pid)| (id, pid, seq)))
                .is_some_and(|(id, pid, seq)| {
                    canonical_id(id) && canonical_uint(pid) && canonical_uint(seq)
                })
        }
        ".cell/journal/stale-leases" => name.strip_suffix(".json").is_some_and(|rest| {
            if !rest.is_ascii() || rest.len() < 75 {
                return false;
            }
            let (id, rest) = rest.split_at(36);
            let (rest, contender) = rest.split_at(rest.len() - 36);
            canonical_id(id)
                && canonical_id(contender)
                && rest
                    .strip_prefix('-')
                    .and_then(|time| time.strip_suffix('-'))
                    .is_some_and(canonical_uint)
        }),
        _ => false,
    }
}

async fn source<S: AsyncStorage>(storage: &S, expected_head: BlobId) -> Result<Head> {
    // Reference recovery uses only HEAD. Alternate roots or pending inputs in
    // a reserved control location require their own retention protocol.
    for row in list(storage, ".cell").await? {
        match (row.path.path(), row.is_directory) {
            (
                ".cell/HEAD.json"
                | ".cell/creation-location.json"
                | ".cell/.DS_Store"
                | ".cell/session.lock",
                false,
            ) => {}
            (".cell/objects" | ".cell/refs" | ".cell/journal", true) => {}
            (name, false) if native_owner_metadata(name) => {}
            _ => return Err(control(&row.path)),
        }
    }
    if let Some(row) = list(storage, ".cell/refs").await?.first() {
        return Err(control(&row.path));
    }
    for row in list(storage, ".cell/journal").await? {
        let directory = row.path.path();
        if !row.is_directory
            || !matches!(
                directory,
                ".cell/journal/lease-heartbeats" | ".cell/journal/stale-leases"
            )
        {
            return Err(control(&row.path));
        }
        for child in list(storage, directory).await? {
            let name = child.path.path().rsplit('/').next().unwrap_or_default();
            if child.is_directory || !native_lease_journal_file(name, directory) {
                return Err(control(&child.path));
            }
        }
    }
    let (head, _) = ready_head(storage, Some(expected_head)).await?;
    codec::verify_bootstrap(storage, head.project, &OperationContext::default()).await?;
    Ok(head)
}

async fn ready_head<S: AsyncStorage>(
    storage: &S,
    expected_head: Option<BlobId>,
) -> Result<(Head, BlobId)> {
    let bytes = codec::head_bytes(storage)
        .await?
        .ok_or_else(head_conflict)?;
    let digest = BlobId::for_bytes(&bytes);
    if expected_head.is_some_and(|expected| expected != digest) {
        return Err(head_conflict());
    }
    let head: Head = decode(&bytes, Role::PublicationPlan, &mut Budget::hot())?;
    head.validate()?;
    if head.phase != Phase::Ready {
        return Err(crate::ProjectCommandError::new(
            ProjectErrorCode::RecoveryRequired,
            "pending publication blocks reference retention",
        ));
    }
    Ok((head, digest))
}

#[cfg(not(target_arch = "wasm32"))]
fn require_collection_profile(head: &Head) -> Result<()> {
    if !head.supports_object_collection() {
        return Err(crate::ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "project HEAD predates the object collection reader protocol",
        ));
    }
    Ok(())
}

/// Observe a settled HEAD for automatic collection planning. The caller binds
/// the resulting digest to its guarded source check before every deletion batch.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn reference_collection_head<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
    minimum_generation: u64,
) -> Result<BlobId> {
    let (head, digest) = ready_head(storage, None).await?;
    require_collection_profile(&head)?;
    if head.project != project || head.storage_generation < minimum_generation {
        return Err(head_conflict());
    }
    Ok(digest)
}

/// Cheap recheck of the durable root boundary for a host holding maintenance exclusion.
pub(crate) async fn validate_reference_retention_source<S: AsyncStorage>(
    storage: &S,
    expected_head: BlobId,
) -> Result<ProjectId> {
    Ok(source(storage, expected_head).await?.project)
}

/// Recheck the exact durable source and its reader protocol for a deletion batch.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn validate_reference_collection_source<S: AsyncStorage>(
    storage: &S,
    expected_head: BlobId,
) -> Result<ProjectId> {
    let head = source(storage, expected_head).await?;
    require_collection_profile(&head)?;
    Ok(head.project)
}

#[derive(Default)]
struct Retained {
    roles: BTreeSet<Role>,
    reasons: BTreeSet<ReferenceRetentionReason>,
    length: u64,
}

#[derive(Default)]
struct Obligations {
    objects: BTreeMap<BlobId, Retained>,
}

impl Obligations {
    fn retain(&mut self, reference: &ObjectRef, reason: ReferenceRetentionReason) -> Result<()> {
        let retained = self.objects.entry(reference.digest).or_default();
        require(
            retained.length == 0 || retained.length == reference.length,
            "retention digest length conflict",
        )?;
        retained.length = reference.length;
        retained.roles.insert(reference.role);
        retained.reasons.insert(reason);
        require(
            self.objects.len() <= MAX_INVENTORY_OBJECTS,
            "retention obligation count",
        )
    }

    async fn verified_blob<S: AsyncStorage>(
        &mut self,
        storage: &S,
        project: ProjectId,
        blob: &db::BlobReference,
        reason: ReferenceRetentionReason,
        b: &mut Budget,
    ) -> Result<()> {
        self.verified_raw(
            storage,
            &ObjectRef {
                role: Role::RawBody,
                version: VERSION,
                project,
                digest: blob.blob,
                length: blob.len,
            },
            project,
            reason,
            b,
        )
        .await
    }

    async fn verified_raw<S: AsyncStorage>(
        &mut self,
        storage: &S,
        reference: &ObjectRef,
        project: ProjectId,
        reason: ReferenceRetentionReason,
        b: &mut Budget,
    ) -> Result<()> {
        reference.check(project, reference.role)?;
        if self
            .objects
            .get(&reference.digest)
            .is_none_or(|row| !row.roles.contains(&reference.role))
        {
            codec::read_raw(storage, reference, project, reference.role, b).await?;
        }
        self.retain(reference, reason)
    }

    async fn catalog<S: AsyncStorage>(
        &mut self,
        storage: &S,
        project: ProjectId,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<db::ResourceCatalog> {
        let value: db::ResourceCatalog =
            codec::read(storage, reference, project, Role::Catalog, b).await?;
        require(
            value.project_id == project,
            "retention Catalog project identity",
        )?;
        crate::history::reference_dependencies::validate_catalog(&value, b)?;
        for revision in value.revisions.values() {
            for blob in &revision.blobs {
                self.verified_blob(
                    storage,
                    project,
                    blob,
                    ReferenceRetentionReason::CatalogRevision,
                    b,
                )
                .await?;
            }
        }
        Ok(value)
    }
}

async fn archive_images<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
    archive: &ResourceArchive,
    obligations: &mut Obligations,
    b: &mut Budget,
) -> Result<()> {
    let reason = ReferenceRetentionReason::ArchiveImage;
    for owner in archive.entries.iter().flat_map(|entry| &entry.owners) {
        let reference = &owner.image;
        let image: Image = codec::read(storage, reference, project, Role::Image, b).await?;
        require(
            image.id == owner.author.image
                && image.owner == owner.author.owner
                && image.author_revision == owner.author.revision
                && image.codec == owner.codec
                && image.pinned_content == owner.author.pinned_content
                && image.auxiliary == owner.author.auxiliary,
            "retention archived image identity",
        )?;
        match image.representation {
            Representation::Full { body, .. } => {
                body.check(project, Role::RawBody)?;
                obligations
                    .verified_raw(storage, &body, project, reason, b)
                    .await?;
            }
            // Archived aliases already witnessed by normal recovery have a
            // verified base lineage. An older publication has no ImageIndex
            // of its own with which to resolve a different Delta image.
            Representation::Delta { delta, .. } => {
                require(
                    obligations
                        .objects
                        .get(&reference.digest)
                        .is_some_and(|row| {
                            row.roles.contains(&Role::Image)
                                && row
                                    .reasons
                                    .contains(&ReferenceRetentionReason::ArchiveImage)
                        }),
                    "historical archive Delta base is unproven",
                )?;
                delta.check(project, Role::Delta)?;
                obligations
                    .verified_raw(storage, &delta, project, reason, b)
                    .await?;
            }
        }
        for blob in image.pinned_content.iter().chain(&image.auxiliary) {
            obligations
                .verified_blob(storage, project, blob, reason, b)
                .await?;
        }
        obligations.retain(reference, reason)?;
    }
    Ok(())
}

async fn published_versions<S: AsyncStorage>(
    storage: &S,
    head: &Head,
    obligations: &mut Obligations,
    b: &mut Budget,
) -> Result<BTreeSet<BlobId>> {
    let mut versions = BTreeSet::new();
    let mut catalogs = BTreeSet::new();
    let mut next = Some(head.root_view.published_commit.clone());
    let project = head.project;
    let mut generation = None;
    while let Some(reference) = next {
        require(
            versions.insert(reference.digest),
            "retention published history cycle",
        )?;
        let published: PublishedCommit =
            codec::read(storage, &reference, project, Role::PublishedCommit, b).await?;
        require(
            generation.is_none_or(|value| published.publication_generation == value)
                && published.publication_generation > 0
                && (published.publication_generation == 1) == published.parent.is_none(),
            "retention published history generation",
        )?;
        generation = published.publication_generation.checked_sub(1);
        let catalog = obligations
            .catalog(storage, project, &published.catalog, b)
            .await?;
        catalogs.insert(published.catalog.digest);
        let settings: db::ProjectSettings =
            codec::read(storage, &published.settings, project, Role::Settings, b).await?;
        settings.validate().map_err(io)?;
        require(
            settings.name == catalog.project_name,
            "retention published settings identity",
        )?;
        let _ =
            super::load::read_folders(storage, project, published.folders.as_ref(), &catalog, b)
                .await?;
        let owners = Index::load(storage, &published.owners, project, b).await?;
        require(
            owners.len() == catalog.assets.len() as u64,
            "retention published owner count",
        )?;
        for (key, reference) in owners.entries(b)? {
            let owner: SavedOwner =
                codec::read(storage, reference, project, Role::SavedOwner, b).await?;
            require(
                key == owner.owner.to_string()
                    && catalog
                        .assets
                        .get(&owner.owner)
                        .is_some_and(|asset| asset.current_revision == Some(owner.revision))
                    && catalog
                        .revisions
                        .get(&owner.revision)
                        .is_some_and(|revision| {
                            revision.asset_id == owner.owner
                                && revision.created_at == owner.updated_at
                        }),
                "retention published selection identity",
            )?;
        }
        let archive =
            resource_archive::read_metadata(storage, project, &published.archive, &catalog, b)
                .await?;
        archive_images(storage, project, &archive, obligations, b).await?;
        next = published.parent;
    }
    Ok(catalogs)
}

fn apparent_role(bytes: &[u8], project: ProjectId) -> Result<Role> {
    // This is a role label for an otherwise unreachable file. Reachability
    // never follows fields from this probe, including digest-shaped strings.
    let probe = &bytes[..bytes.len().min(256)];
    let Some(rest) = probe.strip_prefix(b"{\"role\":\"") else {
        return Ok(Role::RawBody);
    };
    let Some(split) = rest.iter().position(|&byte| byte == b'"') else {
        return Ok(Role::RawBody);
    };
    let Some(header) = rest[split + 1..].strip_prefix(b",\"version\":") else {
        return Ok(Role::RawBody);
    };
    if !header
        .windows(b",\"project\":\"project:".len())
        .any(|window| window == b",\"project\":\"project:")
    {
        return Ok(Role::RawBody);
    }
    let prefix = format!("{VERSION},\"project\":\"{project}\",\"payload\":");
    require(
        header.starts_with(prefix.as_bytes()),
        "unsupported CAS envelope identity in retention inventory",
    )?;
    let mut quoted = &probe[b"{\"role\":".len()..];
    quoted = &quoted[..split + 2];
    let role = serde_json::from_slice(&quoted)
        .map_err(|_| invalid("unknown CAS envelope role in retention inventory"))?;
    require(
        role != Role::RawBody,
        "RawBody cannot use reference envelope namespace",
    )?;
    Ok(role)
}

async fn inventory_objects<S: AsyncStorage>(
    storage: &S,
    head: Head,
    head_digest: BlobId,
    state: &ObjectRef,
    mut obligations: Obligations,
) -> Result<ReferenceRetentionInventory> {
    let mut report = ReferenceRetentionInventory {
        project: head.project,
        head: head_digest,
        storage_generation: head.storage_generation,
        retained: Vec::new(),
        candidates: Vec::new(),
        retained_bytes: 0,
        candidate_bytes: 0,
    };
    let mut count = 0;
    let mut total = 0u64;
    let mut candidate_validation = Budget::cold();
    let mut previous_shard = None;
    let mut shards = list(storage, ".cell/objects").await?;
    shards.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    for shard in shards {
        let prefix = shard.path.path().rsplit('/').next().unwrap_or_default();
        require(
            shard.is_directory
                && prefix.len() == 2
                && prefix
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                && previous_shard.as_ref() != Some(&shard.path),
            "noncanonical reference CAS shard",
        )?;
        let mut files = list(storage, shard.path.path()).await?;
        files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        let mut previous_digest = None;
        for row in files {
            count += 1;
            require(
                count <= MAX_INVENTORY_OBJECTS,
                "retention inventory object bound",
            )?;
            total = total
                .checked_add(row.len)
                .ok_or_else(|| budget("retention inventory byte overflow"))?;
            require(
                total <= MAX_INVENTORY_BYTES,
                "retention inventory byte bound",
            )?;
            let name = row.path.path().rsplit('/').next().unwrap_or_default();
            let digest: BlobId = format!("blob:{name}")
                .parse()
                .map_err(|_| invalid("malformed reference CAS filename"))?;
            require(
                !row.is_directory
                    && row.len > 0
                    && row.len <= Role::RawBody.cap()
                    && previous_digest != Some(digest)
                    && row.path == crate::publication::resource_object_path(digest).map_err(io)?,
                "noncanonical reference CAS object",
            )?;
            previous_digest = Some(digest);
            let retained = if let Some(retained) = obligations.objects.remove(&digest) {
                require(
                    row.len == retained.length,
                    "retention verified object length moved",
                )?;
                retained
            } else {
                let bytes = storage
                    .read_if_length_matches_async(
                        &row.path,
                        row.len,
                        &OperationContext::default().with_budget(row.len),
                    )
                    .await
                    .map_err(io)?
                    .ok_or_else(|| invalid("retention candidate length moved"))?;
                require(
                    bytes.len() as u64 == row.len && BlobId::for_bytes(&bytes) == digest,
                    "retention candidate CAS digest mismatch",
                )?;
                let role = apparent_role(&bytes, head.project)?;
                let reason = if role == Role::PublicationPlan {
                    let plan: PublicationPlan = codec::decode_envelope(
                        &bytes,
                        head.project,
                        role,
                        &mut candidate_validation,
                    )?;
                    if plan.source.is_none() {
                        // An explicitly retained creation recovery hint
                        // locates the original plan by digest, even at Ready.
                        // Current initial roots are already covered by open.
                        require(
                            plan.source_digest.is_none()
                                && BlobId::for_bytes(&plan.final_head) == plan.final_digest
                                && (plan.final_digest != head_digest
                                    || plan.roots.as_slice() == std::slice::from_ref(state)),
                            "retention creation plan source or current roots",
                        )?;
                        Some(ReferenceRetentionReason::CreationRecovery)
                    } else {
                        None
                    }
                } else if role == Role::RawBody {
                    Some(ReferenceRetentionReason::OpaqueBody)
                } else {
                    declared::decode_payload(
                        &bytes,
                        head.project,
                        role,
                        &mut candidate_validation,
                    )?;
                    // Result and command causes may share exact content. Keep
                    // even unreferenced Request and Diff for this pass.
                    matches!(role, Role::Request | Role::Diff)
                        .then_some(ReferenceRetentionReason::ResultMaterial)
                };
                Retained {
                    roles: BTreeSet::from([role]),
                    reasons: reason.into_iter().collect(),
                    length: row.len,
                }
            };
            let object = ReferenceRetentionObject {
                path: row.path,
                digest,
                bytes: row.len,
                roles: retained
                    .roles
                    .into_iter()
                    .map(ReferenceRetentionRole::from)
                    .collect(),
                reasons: retained.reasons,
            };
            if object.reasons.is_empty() {
                report.candidate_bytes += object.bytes;
                report.candidates.push(object);
            } else {
                report.retained_bytes += object.bytes;
                report.retained.push(object);
            }
        }
        previous_shard = Some(shard.path);
    }
    require(
        obligations.objects.is_empty(),
        "reference CAS listing omitted retained objects",
    )?;
    Ok(report)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

/// Read-only typed retention inventory for an exact Ready reference-format HEAD.
/// The caller must separately exclude live readers and writers before using candidates.
pub async fn reference_retention_inventory<S: AsyncStorage>(
    storage: &S,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    expected_head: BlobId,
) -> Result<ReferenceRetentionInventory> {
    let head = source(storage, expected_head).await?;
    let capture = ReadCapture::default();
    let mut b = Budget::cold();
    b.set_retention_capture(capture.clone());
    let loaded = open_with_budget(
        storage,
        ProjectAccessMode::ReadOnly,
        domains,
        limits,
        None,
        Some(expected_head),
        &mut b,
    )
    .await?;
    let state = loaded.runtime.state_root.clone();
    drop(loaded);
    drop(b);
    let mut obligations = Obligations::default();
    let captured = capture.finish()?;
    for reference in captured.refs.values() {
        obligations.retain(reference, ReferenceRetentionReason::ColdRecovery)?;
        if reference.role == Role::Image
            && captured.hydrated_archive_images.contains(&reference.digest)
        {
            obligations.retain(reference, ReferenceRetentionReason::ArchiveImage)?;
        }
    }

    let capture = ReadCapture::default();
    let mut b = Budget::cold();
    b.set_retention_capture(capture.clone());
    let published_catalogs = published_versions(storage, &head, &mut obligations, &mut b).await?;
    drop(b);
    for reference in capture.finish()?.refs.values() {
        obligations.retain(reference, ReferenceRetentionReason::PublishedVersion)?;
    }

    let mut b = Budget::cold();
    for reference in captured.refs.values().filter(|reference| {
        reference.role == Role::Catalog && !published_catalogs.contains(&reference.digest)
    }) {
        obligations
            .catalog(storage, head.project, reference, &mut b)
            .await?;
    }
    let checkpoint: Checkpoint = codec::read(
        storage,
        &head.root_view.checkpoint,
        head.project,
        Role::Checkpoint,
        &mut b,
    )
    .await?;
    require(
        checkpoint.reanchored.is_empty(),
        "unsupported checkpoint reanchoring in retention inventory",
    )?;
    let report = inventory_objects(storage, head, expected_head, &state, obligations).await?;
    validate_reference_retention_source(storage, expected_head).await?;
    Ok(report)
}
