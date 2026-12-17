//! Portable author-resource snapshots. Both providers apply one validated package plan.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{Read, Write};

use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetPath, BlobId, BlobReference};
use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use serde::{Deserialize, Serialize};

use crate::*;

pub const RESOURCE_PACKAGE_MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_MANIFEST: usize = 80 * 1024 * 1024;
const MAGIC: &[u8; 8] = b"CELLPKB1";
const OPERATION: &str = "resource package";

#[derive(Clone, Debug)]
pub struct ResourcePackageExport {
    pub bytes: Vec<u8>,
    pub asset_count: usize,
    pub source: ResourcePackageSourceEvidence,
}

/// Read-only exact saved-version inventory derived from the encoded package.
/// It is not a second author model and carries no permissions or user state.
#[derive(Clone, Debug)]
pub struct SavedResourcePackageVersion {
    pub asset: AssetId,
    pub revision: db::AssetRevisionId,
    pub kind: AssetKind,
    pub document: BlobId,
    pub document_bytes: u64,
    pub references: Vec<ProjectDomainAssetReference>,
    /// Full exact role set, including content and auxiliary blocks.
    pub blobs: Vec<BlobReference>,
}
#[derive(Clone, Debug)]
pub struct SavedResourcePackageExport {
    pub package: ResourcePackageExport,
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub versions: Vec<SavedResourcePackageVersion>,
    /// Captured metadata/selection authority; saved bodies remain exact revisions.
    pub author_cursor: Option<ProjectEditCursor>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ExportPolicy {
    ConfirmedAuthor,
    SavedOnly,
}

/// Validate a package before a host prepares an import.
pub fn validate_resource_package(bytes: &[u8]) -> Result<(), ProjectSessionPortError> {
    decode(bytes).map(|_| ())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    schema: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_project: Option<db::ProjectId>,
    assets: Vec<PackageAsset>,
    objects: Vec<PackageObject>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PackageAsset {
    source: ImportAssetIdentity,
    kind: AssetKind,
    path: AssetPath,
    display_name: String,
    tags: BTreeSet<String>,
    document: Vec<u8>,
    #[serde(default)]
    raw_content: Option<BlobId>,
    references: Vec<ProjectDomainAssetReference>,
    blobs: Vec<BlobReference>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    saved_images: Vec<PackageSavedImage>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PackageSavedImage {
    revision: db::AssetRevisionId,
    hash: BlobId,
    document: Vec<u8>,
    references: Vec<ProjectDomainAssetReference>,
    blobs: Vec<BlobReference>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PackageObject {
    id: BlobId,
    len: u64,
}

fn invalid(message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(ProjectSessionErrorCode::InvalidRequest, OPERATION, message)
}
fn budget() -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::BudgetExceeded,
        OPERATION,
        "resource package exceeds its asset, descriptor, block or 512 MiB byte budget",
    )
}
fn convert(error: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command(OPERATION, error.code, error.message)
}
fn check(context: &OperationContext, bytes: u64) -> Result<(), ProjectSessionPortError> {
    context
        .check(bytes)
        .map_err(|e| crate::session_port::storage_port_error(OPERATION, &e))
}

/// One bounded frontier for initial selections, current/historical references
/// and companion fixed points. Seen includes queued and completed assets.
#[derive(Default)]
struct ExportFrontier {
    pending: VecDeque<AssetId>,
    seen: BTreeSet<AssetId>,
}
impl ExportFrontier {
    fn enqueue(
        &mut self,
        asset: AssetId,
        context: &OperationContext,
    ) -> Result<(), ProjectSessionPortError> {
        check(context, 0)?;
        if self.seen.contains(&asset) {
            return Ok(());
        }
        if self.seen.len() >= IMPORT_GRAPH_ASSETS {
            return Err(budget());
        }
        self.seen.insert(asset);
        self.pending.push_back(asset);
        Ok(())
    }
    fn pop(&mut self) -> Option<AssetId> {
        self.pending.pop_front()
    }
    fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

pub(crate) fn is_opaque_package_kind(kind: &AssetKind) -> bool {
    matches!(
        kind,
        AssetKind::Image | AssetKind::Audio | AssetKind::Font | AssetKind::Binary
    ) || matches!(kind, AssetKind::Custom(name) if name == "gaussian-splat")
}

impl<S: cell_storage::AsyncStorage, G: cell_id::IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Query catalog ownership established by registered domain adapters, never format names.
    pub fn resource_package_companions(
        &self,
        principal: &cell_permission::PrincipalContext,
        assets: &[AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<Vec<AssetId>, ProjectSessionPortError> {
        if self.recovery_required() {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RecoveryRequired,
                OPERATION,
                "recover before querying package ownership",
            ));
        }
        if self.revision() != expected_revision {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                OPERATION,
                "project changed while querying package ownership",
            ));
        }
        if assets.len() > IMPORT_GRAPH_ASSETS {
            return Err(budget());
        }
        let selected: BTreeSet<_> = assets.iter().copied().collect();
        for asset in &selected {
            crate::external_plan::authorize(self.state(), principal, "asset.view", Some(*asset))
                .map_err(convert)?;
            if !self.state().catalog.assets.contains_key(asset) {
                return Err(invalid(
                    "package ownership query references absent resource",
                ));
            }
        }
        let mut companions = BTreeSet::new();
        let mut scanned = 0usize;
        for edge in &self.state().catalog.dependencies {
            scanned += 1;
            if scanned > 1_000_000 {
                return Err(budget());
            }
            if !selected.contains(&edge.target) || selected.contains(&edge.source) {
                continue;
            }
            let target_kind = &self.state().catalog.assets[&edge.target].kind;
            let owner = self.adapter_for(edge.source).ok().is_some_and(|adapter| {
                adapter.packages_with_referenced_assets(target_kind)
                    && edge.role == format!("domain:{}", adapter.domain())
            });
            if !owner {
                continue;
            }
            crate::external_plan::authorize(
                self.state(),
                principal,
                "asset.view",
                Some(edge.source),
            )
            .map_err(convert)?;
            companions.insert(edge.source);
            if companions.len() + selected.len() > IMPORT_GRAPH_ASSETS {
                return Err(budget());
            }
        }
        Ok(companions.into_iter().collect())
    }
}

/// Export selected resources/folders plus every transitive author reference at one revision.
/// Exact saved images remain separate from the current confirmed author image.
pub async fn export_resource_package(
    session: &dyn ProjectSessionPort,
    selection: &[ProjectEntryRef],
    context: OperationContext,
) -> Result<ResourcePackageExport, ProjectSessionPortError> {
    export_resource_package_inner(
        session,
        selection,
        None,
        ExportPolicy::ConfirmedAuthor,
        context,
    )
    .await
    .map(|result| result.package)
}

/// Export saved content only at the caller's exact ProjectRevision. Dirty author
/// bodies are never read or saved, and exact historical pins remain independent.
pub async fn export_saved_resource_package(
    session: &dyn ProjectSessionPort,
    selection: &[ProjectEntryRef],
    expected_revision: ProjectRevision,
    context: OperationContext,
) -> Result<SavedResourcePackageExport, ProjectSessionPortError> {
    export_resource_package_inner(
        session,
        selection,
        Some(expected_revision),
        ExportPolicy::SavedOnly,
        context,
    )
    .await
}

/// Some providers project only current raw revisions. Resolve missing Saved
/// inventories through the same exact authorized source, never a guessed pin.
async fn ensure_package_revision(
    session: &dyn ProjectSessionPort,
    project_revision: ProjectRevision,
    asset: AssetId,
    revision: db::AssetRevisionId,
    catalog: &mut db::ResourceCatalog,
    context: &OperationContext,
) -> Result<(), ProjectSessionPortError> {
    if let Some(found) = catalog.revisions.get(&revision) {
        return if found.asset_id == asset {
            Ok(())
        } else {
            Err(invalid("package exact source revision has a wrong owner"))
        };
    }
    let found = crate::retry_immutable_session_read(context, OPERATION, || {
        session.read_resource_package_revision(
            catalog.project_id,
            asset,
            revision,
            project_revision,
            context.clone(),
        )
    })
    .await?;
    if found.id != revision || found.asset_id != asset {
        return Err(invalid("package exact source revision has a wrong owner or pin"));
    }
    catalog.revisions.insert(revision, found);
    Ok(())
}

async fn export_resource_package_inner(
    session: &dyn ProjectSessionPort,
    selection: &[ProjectEntryRef],
    expected_revision: Option<ProjectRevision>,
    policy: ExportPolicy,
    context: OperationContext,
) -> Result<SavedResourcePackageExport, ProjectSessionPortError> {
    check(&context, 0)?;
    if selection.is_empty() || selection.len() > IMPORT_GRAPH_ASSETS {
        return Err(invalid("select resources or folders to export"));
    }
    let author_cursor = crate::retry_immutable_session_read(&context, OPERATION, || {
        std::future::ready(session.author_cursor())
    })
    .await?;
    let snapshot = crate::retry_immutable_session_read(&context, OPERATION, || {
        std::future::ready(session.current_explorer_snapshot())
    })
    .await?;
    let revision = ProjectRevision::new(snapshot.generation);
    if expected_revision.is_some_and(|expected| expected != revision) {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::RevisionConflict,
            OPERATION,
            "project changed before saved package export",
        ));
    }
    let head = crate::retry_immutable_session_read(&context, OPERATION, || {
        session.capture_resource_package_source(
            snapshot.project_id,
            revision,
            author_cursor,
            context.clone(),
        )
    })
    .await?;
    let mut catalog = crate::retry_immutable_session_read(&context, OPERATION, || {
        std::future::ready(session.resource_package_catalog(selection))
    })
    .await?;
    if policy == ExportPolicy::SavedOnly
        && (catalog.project_id != snapshot.project_id
            || session.manifest().project_id != snapshot.project_id)
    {
        return Err(invalid("saved package source project identity differs"));
    }
    let mut pending = ExportFrontier::default();
    let mut selected = BTreeSet::new();
    for entry in selection {
        check(&context, 0)?;
        if !selected.insert(entry) {
            continue;
        }
        if !snapshot
            .entries
            .iter()
            .any(|candidate| &candidate.key == entry)
        {
            return Err(invalid("selected resource or folder is no longer present"));
        }
        match entry {
            ProjectEntryRef::Asset { id } => pending.enqueue(*id, &context)?,
            ProjectEntryRef::Project { id } if *id == snapshot.project_id => {
                for id in catalog.assets.keys() {
                    pending.enqueue(*id, &context)?;
                }
            }
            ProjectEntryRef::Folder { path } => {
                let prefix = format!("{}/", path.as_str());
                for asset in catalog.assets.values() {
                    check(&context, 0)?;
                    if asset.path.as_str().starts_with(&prefix) {
                        pending.enqueue(asset.id, &context)?;
                    }
                }
            }
            _ => return Err(invalid("export selection belongs to another project")),
        }
    }
    let mut assets: BTreeMap<AssetId, PackageAsset> = BTreeMap::new();
    let mut objects = BTreeMap::<BlobId, Vec<u8>>::new();
    let mut pinned_targets = BTreeSet::new();
    let mut dirty = BTreeSet::new();
    let mut total = 0u64;
    let mut descriptor_bytes = 0usize;
    let mut reference_count = 0usize;
    let mut needed_saved = BTreeSet::new();
    let mut loaded_saved = BTreeSet::new();
    loop {
        let Some(id) = pending.pop() else {
            if let Some((asset, pin)) = needed_saved
                .iter()
                .find(|key| !loaded_saved.contains(*key))
                .copied()
            {
                ensure_package_revision(session, revision, asset, pin, &mut catalog, &context).await?;
                let record = &catalog.assets[&asset];
                let version = catalog
                    .revisions
                    .get(&pin)
                    .filter(|r| r.asset_id == asset)
                    .ok_or_else(|| {
                        invalid("package exact source revision is absent or has a wrong owner")
                    })?;
                let (hash, document, references) = if is_opaque_package_kind(&record.kind) {
                    let read = crate::retry_immutable_session_read(&context, OPERATION, || {
                        session.read_resource_package_blob(
                            ProjectResourceBlobRequest {
                                project: snapshot.project_id,
                                asset,
                                revision: pin,
                                role: "content".into(),
                                max_bytes: RESOURCE_PACKAGE_MAX_BYTES.saturating_sub(total),
                                expected_project_revision: Some(revision),
                            },
                            context.clone(),
                        )
                    })
                    .await?;
                    if policy == ExportPolicy::SavedOnly {
                        check_saved_blob(
                            &read,
                            snapshot.project_id,
                            revision,
                            asset,
                            pin,
                            "content",
                            version,
                        )?;
                    }
                    (read.blob, read.bytes, Vec::new())
                } else {
                    let read = crate::retry_immutable_session_read(&context, OPERATION, || {
                        session.read_saved_author_document(
                            ProjectSavedAuthorDocumentRequest {
                                project: snapshot.project_id,
                                asset,
                                revision: pin,
                                expected_project_revision: revision,
                                max_bytes: IMPORT_DESCRIPTOR_BYTES as u64,
                            },
                            context.clone(),
                        )
                    })
                    .await?;
                    if policy == ExportPolicy::SavedOnly
                        && (read.project != snapshot.project_id
                            || read.project_revision != revision
                            || read.asset != asset
                            || read.revision != pin
                            || read.kind != record.kind)
                    {
                        return Err(invalid("historical saved document identity differs"));
                    }
                    (read.hash, read.bytes, read.references)
                };
                total = total
                    .checked_add(document.len() as u64)
                    .ok_or_else(budget)?;
                if !is_opaque_package_kind(&record.kind) {
                    descriptor_bytes = descriptor_bytes
                        .checked_add(document.len())
                        .ok_or_else(budget)?;
                }
                reference_count = reference_count
                    .checked_add(references.len())
                    .ok_or_else(budget)?;
                if total > RESOURCE_PACKAGE_MAX_BYTES
                    || descriptor_bytes > IMPORT_GRAPH_DESCRIPTOR_BYTES
                    || reference_count > IMPORT_GRAPH_REFERENCES
                {
                    return Err(budget());
                }
                if policy == ExportPolicy::SavedOnly {
                    reference_count = reference_count
                        .checked_add(version.blobs.iter().filter(|b| b.role != "content").count())
                        .ok_or_else(budget)?;
                    if reference_count > IMPORT_GRAPH_REFERENCES {
                        return Err(budget());
                    }
                }
                let blobs: Vec<_> = version
                    .blobs
                    .iter()
                    .filter(|b| b.role != "content")
                    .cloned()
                    .collect();
                for blob in &blobs {
                    if !objects.contains_key(&blob.blob) {
                        let read = crate::retry_immutable_session_read(&context, OPERATION, || {
                            session.read_resource_package_blob(
                                ProjectResourceBlobRequest {
                                    project: snapshot.project_id,
                                    asset,
                                    revision: pin,
                                    role: blob.role.clone(),
                                    max_bytes: blob.len,
                                    expected_project_revision: Some(revision),
                                },
                                context.clone(),
                            )
                        })
                        .await?;
                        if policy == ExportPolicy::SavedOnly {
                            check_saved_blob(
                                &read,
                                snapshot.project_id,
                                revision,
                                asset,
                                pin,
                                &blob.role,
                                version,
                            )?;
                        }
                        total = total
                            .checked_add(read.bytes.len() as u64)
                            .ok_or_else(budget)?;
                        objects.insert(read.blob, read.bytes);
                    }
                }
                for reference in &references {
                    pending.enqueue(reference.asset, &context)?;
                    if let Some(pin) = reference.pinned_revision {
                        needed_saved.insert((reference.asset, pin));
                    }
                }
                assets
                    .get_mut(&asset)
                    .ok_or_else(|| invalid("historical package asset has no author image"))?
                    .saved_images
                    .push(PackageSavedImage {
                        revision: pin,
                        hash,
                        document,
                        references,
                        blobs,
                    });
                loaded_saved.insert((asset, pin));
                check(&context, total)?;
                continue;
            }
            let included: Vec<_> = assets.keys().copied().collect();
            let companions = crate::retry_immutable_session_read(&context, OPERATION, || {
                std::future::ready(session.resource_package_companions(&included, revision))
            })
            .await?;
            for companion in companions {
                pending.enqueue(companion, &context)?;
            }
            if pending.is_empty() {
                break;
            }
            continue;
        };
        if assets.contains_key(&id) {
            continue;
        }
        if assets.len() >= IMPORT_GRAPH_ASSETS {
            return Err(budget());
        }
        if policy == ExportPolicy::SavedOnly {
            crate::retry_immutable_session_read(&context, OPERATION, || {
                std::future::ready(session.authorize_asset_views(
                    snapshot.project_id,
                    &[id],
                    revision,
                ))
            })
            .await?;
        }
        if let Some(pin) = catalog.assets.get(&id).and_then(|record| record.current_revision) {
            ensure_package_revision(session, revision, id, pin, &mut catalog, &context).await?;
        }
        let record = catalog
            .assets
            .get(&id)
            .ok_or_else(|| invalid("package references an absent resource"))?;
        if is_opaque_package_kind(&record.kind) {
            let saved = record
                .current_revision
                .ok_or_else(|| invalid("raw resource has no saved bytes"))?;
            if catalog.revisions.get(&saved).is_none_or(|revision| {
                revision.blobs.len() != 1 || revision.blobs[0].role != "content"
            }) {
                return Err(invalid(
                    "byte-only resource must have exactly one content role",
                ));
            }
            let content = crate::retry_immutable_session_read(&context, OPERATION, || {
                session.read_resource_package_blob(
                    ProjectResourceBlobRequest {
                        project: snapshot.project_id,
                        asset: id,
                        revision: saved,
                        role: "content".into(),
                        max_bytes: RESOURCE_PACKAGE_MAX_BYTES.saturating_sub(total),
                        expected_project_revision: Some(revision),
                    },
                    context.clone(),
                )
            })
            .await?;
            if policy == ExportPolicy::SavedOnly {
                check_saved_blob(
                    &content,
                    snapshot.project_id,
                    revision,
                    id,
                    saved,
                    "content",
                    &catalog.revisions[&saved],
                )?;
            }
            total = total
                .checked_add(content.bytes.len() as u64)
                .ok_or_else(budget)?;
            if total > RESOURCE_PACKAGE_MAX_BYTES {
                return Err(budget());
            }
            check(&context, total)?;
            objects.insert(content.blob, content.bytes);
            assets.insert(
                id,
                PackageAsset {
                    source: ImportAssetIdentity {
                        asset: id,
                        revision: Some(saved),
                    },
                    kind: record.kind.clone(),
                    path: record.path.clone(),
                    display_name: record.display_name.clone(),
                    tags: record.tags.clone(),
                    document: vec![],
                    raw_content: Some(content.blob),
                    references: vec![],
                    blobs: vec![],
                    saved_images: vec![PackageSavedImage {
                        revision: saved,
                        hash: content.blob,
                        document: objects[&content.blob].clone(),
                        references: Vec::new(),
                        blobs: Vec::new(),
                    }],
                },
            );
            loaded_saved.insert((id, saved));
            continue;
        }
        let (document, source_revision, references, author_dirty) =
            if policy == ExportPolicy::SavedOnly {
                let pin = record
                    .current_revision
                    .ok_or_else(|| invalid("saved package resource has no saved revision"))?;
                let saved = crate::retry_immutable_session_read(&context, OPERATION, || {
                    session.read_saved_author_document(
                        ProjectSavedAuthorDocumentRequest {
                            project: snapshot.project_id,
                            asset: id,
                            revision: pin,
                            expected_project_revision: revision,
                            max_bytes: IMPORT_DESCRIPTOR_BYTES as u64,
                        },
                        context.clone(),
                    )
                })
                .await?;
                let version = catalog
                    .revisions
                    .get(&pin)
                    .filter(|v| v.asset_id == id)
                    .ok_or_else(|| invalid("saved package revision owner differs"))?;
                if saved.project != snapshot.project_id
                    || saved.project_revision != revision
                    || saved.asset != id
                    || saved.revision != pin
                    || saved.kind != record.kind
                    || saved.hash != BlobId::for_bytes(&saved.bytes)
                    || version.blobs.iter().filter(|b| b.role == "content").count() != 1
                    || version
                        .blobs
                        .iter()
                        .find(|b| b.role == "content")
                        .is_none_or(|b| b.blob != saved.hash || b.len != saved.bytes.len() as u64)
                {
                    return Err(invalid(
                        "saved package document identity/length/digest differs",
                    ));
                }
                (saved.bytes, Some(pin), saved.references, false)
            } else {
                let author = crate::retry_immutable_session_read(&context, OPERATION, || {
                    session.read_author_document(
                        ProjectAuthorDocumentRequest {
                            project: snapshot.project_id,
                            asset: id,
                            expected_project_revision: revision,
                            max_bytes: IMPORT_DESCRIPTOR_BYTES as u64,
                        },
                        context.clone(),
                    )
                })
                .await?;
                (
                    author.document.bytes.as_ref().clone(),
                    author.saved_revision,
                    author.references,
                    author.document.dirty,
                )
            };
        descriptor_bytes = descriptor_bytes
            .checked_add(document.len())
            .ok_or_else(budget)?;
        reference_count = reference_count
            .checked_add(references.len())
            .ok_or_else(budget)?;
        if descriptor_bytes > IMPORT_GRAPH_DESCRIPTOR_BYTES
            || reference_count > IMPORT_GRAPH_REFERENCES
        {
            return Err(budget());
        }
        if author_dirty {
            dirty.insert(id);
        }
        for reference in &references {
            let target = catalog
                .assets
                .get(&reference.asset)
                .ok_or_else(|| invalid("package references an absent resource"))?;
            if let Some(revision) = reference.pinned_revision {
                needed_saved.insert((reference.asset, revision));
                if reference.pinned_revision == target.current_revision {
                    pinned_targets.insert(reference.asset);
                }
            }
            pending.enqueue(reference.asset, &context)?;
        }
        let blobs = record
            .current_revision
            .and_then(|r| catalog.revisions.get(&r))
            .map(|r| {
                r.blobs
                    .iter()
                    .filter(|b| b.role != "content")
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        reference_count = reference_count
            .checked_add(blobs.len())
            .ok_or_else(budget)?;
        if reference_count > IMPORT_GRAPH_REFERENCES {
            return Err(budget());
        }
        total = total
            .checked_add(document.len() as u64)
            .ok_or_else(budget)?;
        for blob in &blobs {
            if blob.len > ImportBudget::default().chunk_bytes {
                return Err(budget());
            }
            if objects.contains_key(&blob.blob) {
                continue;
            }
            total = total.checked_add(blob.len).ok_or_else(budget)?;
            if total > RESOURCE_PACKAGE_MAX_BYTES {
                return Err(budget());
            }
            check(&context, total)?;
            let data = crate::retry_immutable_session_read(&context, OPERATION, || {
                session.read_resource_package_blob(
                    ProjectResourceBlobRequest {
                        project: snapshot.project_id,
                        asset: id,
                        revision: record.current_revision.unwrap(),
                        role: blob.role.clone(),
                        max_bytes: blob.len,
                        expected_project_revision: Some(revision),
                    },
                    context.clone(),
                )
            })
            .await?;
            if policy == ExportPolicy::SavedOnly {
                check_saved_blob(
                    &data,
                    snapshot.project_id,
                    revision,
                    id,
                    record.current_revision.unwrap(),
                    &blob.role,
                    &catalog.revisions[&record.current_revision.unwrap()],
                )?;
            }
            objects.insert(blob.blob, data.bytes);
        }
        assets.insert(
            id,
            PackageAsset {
                source: ImportAssetIdentity {
                    asset: id,
                    revision: source_revision,
                },
                kind: record.kind.clone(),
                path: record.path.clone(),
                display_name: record.display_name.clone(),
                tags: record.tags.clone(),
                document,
                raw_content: None,
                references,
                blobs,
                saved_images: Vec::new(),
            },
        );
        if let Some(pin) = record.current_revision {
            needed_saved.insert((id, pin));
        }
    }
    if pinned_targets.iter().any(|id| dirty.contains(id)) {
        return Err(invalid(
            "a pinned dependency has unsaved changes; save it before packaging",
        ));
    }
    if crate::retry_immutable_session_read(&context, OPERATION, || {
        std::future::ready(session.current_explorer_snapshot())
    })
    .await?
    .generation
        != revision.value()
    {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::RevisionConflict,
            OPERATION,
            "project changed during package export",
        ));
    }
    let package = Package {
        schema: 1,
        source_project: Some(snapshot.project_id),
        assets: assets.into_values().collect(),
        objects: objects
            .iter()
            .map(|(id, bytes)| PackageObject {
                id: *id,
                len: bytes.len() as u64,
            })
            .collect(),
    };
    validate(&package)?;
    let asset_count = package.assets.len();
    let bytes = encode(&package, &objects)?;
    check(&context, total)?;
    let versions = if policy == ExportPolicy::SavedOnly {
        saved_version_inventory(&package, &catalog)?
    } else {
        Vec::new()
    };
    {
        let latest = crate::retry_immutable_session_read(&context, OPERATION, || {
            std::future::ready(session.current_explorer_snapshot())
        })
        .await?;
        if latest.project_id != snapshot.project_id
            || latest.generation != revision.value()
            || crate::retry_immutable_session_read(&context, OPERATION, || {
                std::future::ready(session.author_cursor())
            })
            .await?
                != author_cursor
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                OPERATION,
                "project changed during saved package encoding",
            ));
        }
    }
    let sources = package
        .assets
        .iter()
        .map(|asset| {
            Ok(crate::history::ResourcePackageAssetSource {
                record: catalog.assets[&asset.source.asset].clone(),
                author: policy == ExportPolicy::ConfirmedAuthor && asset.raw_content.is_none(),
                content: asset
                    .raw_content
                    .unwrap_or_else(|| BlobId::for_bytes(&asset.document)),
                bytes: asset
                    .raw_content
                    .map(|id| objects[&id].len() as u64)
                    .unwrap_or(asset.document.len() as u64),
                versions: asset
                    .saved_images
                    .iter()
                    .map(|image| {
                        catalog
                            .revisions
                            .get(&image.revision)
                            .map(crate::history::ResourcePackageVersionSource::new)
                            .ok_or_else(|| invalid("package source version absent"))
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            })
        })
        .collect::<Result<Vec<_>, ProjectSessionPortError>>()?;
    let source = ResourcePackageSourceEvidence::new(
        head,
        if policy == ExportPolicy::SavedOnly {
            ResourcePackageSourcePolicy::Saved
        } else {
            ResourcePackageSourcePolicy::ConfirmedAuthor
        },
        sources,
    );
    crate::retry_immutable_session_read(&context, OPERATION, || {
        std::future::ready(source.verify_current(session))
    })
    .await?;
    Ok(SavedResourcePackageExport {
        package: ResourcePackageExport {
            bytes,
            asset_count,
            source,
        },
        project: snapshot.project_id,
        revision,
        versions,
        author_cursor,
    })
}

fn check_saved_blob(
    read: &ProjectResourceBlob,
    project: db::ProjectId,
    expected: ProjectRevision,
    asset: AssetId,
    pin: db::AssetRevisionId,
    role: &str,
    version: &db::AssetRevision,
) -> Result<(), ProjectSessionPortError> {
    let declared = version
        .blobs
        .iter()
        .find(|blob| blob.role == role)
        .ok_or_else(|| invalid("saved blob role absent"))?;
    if read.project != project
        || read.project_revision != expected
        || read.asset != asset
        || read.revision != pin
        || read.role != role
        || read.blob != declared.blob
        || read.bytes.len() as u64 != declared.len
        || BlobId::for_bytes(&read.bytes) != declared.blob
    {
        return Err(invalid("saved blob identity/role/length/digest differs"));
    }
    Ok(())
}

fn saved_version_inventory(
    package: &Package,
    catalog: &db::ResourceCatalog,
) -> Result<Vec<SavedResourcePackageVersion>, ProjectSessionPortError> {
    let mut versions = BTreeMap::new();
    for asset in &package.assets {
        for image in &asset.saved_images {
            let declared = catalog
                .revisions
                .get(&image.revision)
                .filter(|v| v.asset_id == asset.source.asset)
                .ok_or_else(|| invalid("saved inventory revision owner differs"))?;
            let mut blobs = image.blobs.clone();
            blobs.push(BlobReference {
                role: "content".into(),
                blob: image.hash,
                len: image.document.len() as u64,
            });
            blobs.sort_by(|a, b| a.role.cmp(&b.role));
            let mut expected = declared.blobs.clone();
            expected.sort_by(|a, b| a.role.cmp(&b.role));
            if blobs != expected || image.hash != BlobId::for_bytes(&image.document) {
                return Err(invalid(
                    "saved inventory role/length/digest differs from exact catalog revision",
                ));
            }
            if versions
                .insert(
                    (asset.source.asset, image.revision),
                    SavedResourcePackageVersion {
                        asset: asset.source.asset,
                        revision: image.revision,
                        kind: asset.kind.clone(),
                        document: image.hash,
                        document_bytes: image.document.len() as u64,
                        references: image.references.clone(),
                        blobs,
                    },
                )
                .is_some()
            {
                return Err(invalid("duplicate saved inventory version"));
            }
        }
        let current = asset
            .source
            .revision
            .ok_or_else(|| invalid("saved package current revision missing"))?;
        let current_image = asset
            .saved_images
            .iter()
            .find(|image| image.revision == current)
            .ok_or_else(|| invalid("saved package current image missing"))?;
        if asset.references != current_image.references
            || asset.blobs != current_image.blobs
            || asset.raw_content.map_or_else(
                || {
                    BlobId::for_bytes(&asset.document) != current_image.hash
                        || asset.document.len() != current_image.document.len()
                },
                |raw| raw != current_image.hash,
            )
        {
            return Err(invalid(
                "saved package primary image differs from its exact saved snapshot",
            ));
        }
    }
    Ok(versions.into_values().collect())
}

fn encode(
    package: &Package,
    objects: &BTreeMap<BlobId, Vec<u8>>,
) -> Result<Vec<u8>, ProjectSessionPortError> {
    let manifest = serde_json::to_vec(package).map_err(|e| invalid(e.to_string()))?;
    if manifest.len() > MAX_MANIFEST {
        return Err(budget());
    }
    let mut writer = GzEncoder::new(Vec::new(), Compression::fast());
    writer
        .write_all(MAGIC)
        .and_then(|_| writer.write_all(&(manifest.len() as u64).to_le_bytes()))
        .and_then(|_| writer.write_all(&manifest))
        .map_err(|e| invalid(e.to_string()))?;
    for object in &package.objects {
        let data = objects
            .get(&object.id)
            .ok_or_else(|| invalid("package object is missing"))?;
        writer.write_all(data).map_err(|e| invalid(e.to_string()))?;
    }
    let bytes = writer.finish().map_err(|e| invalid(e.to_string()))?;
    if bytes.len() as u64 > RESOURCE_PACKAGE_MAX_BYTES {
        return Err(budget());
    }
    Ok(bytes)
}

fn validate(package: &Package) -> Result<(), ProjectSessionPortError> {
    if package.schema != 1 || package.source_project.is_none() {
        return Err(invalid("unsupported resource package version"));
    }
    if package.assets.is_empty()
        || package.assets.len() > IMPORT_GRAPH_ASSETS
        || package.objects.len() > 4096
    {
        return Err(budget());
    }
    let mut identities = BTreeMap::new();
    let mut paths = BTreeSet::new();
    let mut descriptors = 0usize;
    let mut references = 0usize;
    let mut objects = BTreeMap::new();
    let mut total = 0u64;
    let mut used_objects = BTreeSet::new();
    let mut exact = BTreeSet::new();
    for object in &package.objects {
        if object.len > RESOURCE_PACKAGE_MAX_BYTES
            || objects.insert(object.id, object.len).is_some()
        {
            return Err(invalid("duplicate or oversized package object"));
        }
        total = total.checked_add(object.len).ok_or_else(budget)?;
    }
    for asset in &package.assets {
        for image in &asset.saved_images {
            if !exact.insert((asset.source.asset, image.revision))
                || BlobId::for_bytes(&image.document) != image.hash
            {
                return Err(invalid("duplicate/corrupt exact package source"));
            }
            if !is_opaque_package_kind(&asset.kind)
                && image.document.len() > IMPORT_DESCRIPTOR_BYTES
            {
                return Err(budget());
            }
            descriptors = descriptors
                .checked_add(if is_opaque_package_kind(&asset.kind) {
                    0
                } else {
                    image.document.len()
                })
                .ok_or_else(budget)?;
            total = total
                .checked_add(image.document.len() as u64)
                .ok_or_else(budget)?;
            references = references
                .checked_add(image.references.len() + image.blobs.len())
                .ok_or_else(budget)?;
            let mut roles = BTreeSet::new();
            for blob in &image.blobs {
                if blob.role == "content"
                    || !roles.insert(&blob.role)
                    || objects.get(&blob.blob) != Some(&blob.len)
                {
                    return Err(invalid("historical package roles/blocks invalid"));
                }
                used_objects.insert(blob.blob);
            }
        }
        if asset
            .source
            .revision
            .is_some_and(|pin| !exact.contains(&(asset.source.asset, pin)))
        {
            return Err(invalid("package source has no exact saved baseline"));
        }
        if identities
            .insert(asset.source.asset, asset.source.revision)
            .is_some()
            || !paths.insert(&asset.path)
        {
            return Err(invalid("duplicate package resource identity or path"));
        }
        if asset.document.len() > IMPORT_DESCRIPTOR_BYTES {
            return Err(budget());
        }
        if let Some(raw) = asset.raw_content {
            used_objects.insert(raw);
            if !is_opaque_package_kind(&asset.kind)
                || !asset.document.is_empty()
                || !asset.references.is_empty()
                || !asset.blobs.is_empty()
                || !objects.contains_key(&raw)
            {
                return Err(invalid("invalid byte-only packaged resource"));
            }
        } else if is_opaque_package_kind(&asset.kind) {
            return Err(invalid("byte-only resource is missing its content object"));
        }
        descriptors = descriptors
            .checked_add(asset.document.len())
            .ok_or_else(budget)?;
        references = references
            .checked_add(asset.references.len() + asset.blobs.len())
            .ok_or_else(budget)?;
        if asset.path.as_str().len() > 1024
            || asset.path.as_str().split('/').count() > 30
            || asset.display_name.len() > 1024
            || asset.tags.len() > 64
            || asset.tags.iter().any(|tag| tag.len() > 256)
        {
            return Err(budget());
        }
        let mut roles = BTreeSet::new();
        for blob in &asset.blobs {
            used_objects.insert(blob.blob);
            if blob.len > ImportBudget::default().chunk_bytes {
                return Err(budget());
            }
            if blob.role == "content"
                || blob.role.is_empty()
                || blob.role.len() > 128
                || !roles.insert(&blob.role)
                || objects.get(&blob.blob) != Some(&blob.len)
            {
                return Err(invalid("invalid or missing package resource block"));
            }
        }
    }
    if used_objects.len() != objects.len() {
        return Err(invalid("package contains unreferenced objects"));
    }
    total = total.checked_add(descriptors as u64).ok_or_else(budget)?;
    if descriptors > IMPORT_GRAPH_DESCRIPTOR_BYTES
        || references > IMPORT_GRAPH_REFERENCES
        || total > RESOURCE_PACKAGE_MAX_BYTES
    {
        return Err(budget());
    }
    for asset in &package.assets {
        for reference in asset
            .references
            .iter()
            .chain(asset.saved_images.iter().flat_map(|i| &i.references))
        {
            let _revision = identities
                .get(&reference.asset)
                .ok_or_else(|| invalid("package dependency is missing"))?;
            if reference
                .pinned_revision
                .is_some_and(|pin| !exact.contains(&(reference.asset, pin)))
            {
                return Err(invalid("package pinned dependency version does not match"));
            }
        }
    }
    Ok(())
}

fn decode(bytes: &[u8]) -> Result<(Package, BTreeMap<BlobId, Vec<u8>>), ProjectSessionPortError> {
    if bytes.len() as u64 > RESOURCE_PACKAGE_MAX_BYTES {
        return Err(budget());
    }
    let mut reader = GzDecoder::new(bytes);
    let mut header = [0u8; 16];
    reader
        .read_exact(&mut header)
        .map_err(|e| invalid(format!("invalid resource package: {e}")))?;
    if &header[..8] != MAGIC {
        return Err(invalid("not a Cell resource package"));
    }
    let length = u64::from_le_bytes(header[8..].try_into().unwrap());
    if length > MAX_MANIFEST as u64 {
        return Err(budget());
    }
    let mut manifest = vec![0; length as usize];
    reader
        .read_exact(&mut manifest)
        .map_err(|e| invalid(e.to_string()))?;
    let package: Package = serde_json::from_slice(&manifest).map_err(|e| invalid(e.to_string()))?;
    validate(&package)?;
    let mut objects = BTreeMap::new();
    for object in &package.objects {
        let mut data = vec![0; object.len as usize];
        reader
            .read_exact(&mut data)
            .map_err(|e| invalid(e.to_string()))?;
        if BlobId::for_bytes(&data) != object.id {
            return Err(invalid("package block checksum mismatch"));
        }
        objects.insert(object.id, data);
    }
    if reader.read(&mut [0]).map_err(|e| invalid(e.to_string()))? != 0 {
        return Err(invalid("resource package contains trailing data"));
    }
    if !reader.get_ref().is_empty() {
        return Err(invalid(
            "resource package contains trailing compressed bytes",
        ));
    }
    Ok((package, objects))
}

#[path = "document_package_import.rs"]
pub(crate) mod document_import;

/// Import an externally selected package through one ordinary graph transaction.
pub async fn import_resource_package(
    session: &dyn ProjectSessionPort,
    bytes: &[u8],
    destination: ProjectEntryRef,
    expected_revision: ProjectRevision,
    context: OperationContext,
) -> Result<ProjectCommandResult, ProjectSessionPortError> {
    let prepared = if let Some(documents) = session.document_session() {
        use cell_id::IdGeneratorExt;
        documents
            .prepare_portable_package_import(
                bytes,
                destination,
                expected_revision,
                cell_id::SystemIdGenerator.generate(),
                context,
            )
            .await?
    } else {
        prepare_resource_package_import(session, bytes, destination, expected_revision, context)
            .await?
            .1
    };
    // Keep the caller's original revision through dispatch. Both providers consume
    // the original plan once; never cancel or retry a lost publication receipt.
    session.apply_prepared(prepared).await
}

/// Decode, validate and stage one package, returning the original sealed plan.
/// Preparation does not accept an author edit or publish Head. Callers select
/// apply_prepared or accept_prepared_session_edit with their frozen baseline.
/// The run permits cleanup of a typed rejection; a dispatched transport error
/// must retain it for reconciliation rather than cancellation or blind retry.
pub async fn prepare_resource_package_import(
    session: &dyn ProjectSessionPort,
    bytes: &[u8],
    destination: ProjectEntryRef,
    expected_revision: ProjectRevision,
    context: OperationContext,
) -> Result<(ImportRun, ProjectPreparedCommand), ProjectSessionPortError> {
    prepare_resource_package_import_retained(
        session,
        bytes,
        destination,
        expected_revision,
        context,
    )
    .await
    .map_err(|failure| failure.error)
}

/// The original run is retained when failed preparation cleanup is not confirmed.
#[derive(Debug)]
pub struct ResourcePackageImportError {
    pub error: ProjectSessionPortError,
    pub run: Option<ImportRun>,
}
pub async fn prepare_resource_package_import_retained(
    session: &dyn ProjectSessionPort,
    bytes: &[u8],
    destination: ProjectEntryRef,
    expected_revision: ProjectRevision,
    context: OperationContext,
) -> Result<(ImportRun, ProjectPreparedCommand), ResourcePackageImportError> {
    let mut retained = None;
    prepare_resource_package_import_inner(
        session,
        bytes,
        destination,
        expected_revision,
        context,
        &mut retained,
    )
    .await
    .map_err(|error| ResourcePackageImportError {
        error,
        run: retained,
    })
}

async fn prepare_resource_package_import_inner(
    session: &dyn ProjectSessionPort,
    bytes: &[u8],
    destination: ProjectEntryRef,
    expected_revision: ProjectRevision,
    context: OperationContext,
    retained: &mut Option<ImportRun>,
) -> Result<(ImportRun, ProjectPreparedCommand), ProjectSessionPortError> {
    check(&context, bytes.len() as u64)?;
    let (package, objects) = decode(bytes)?;
    let snapshot = session.current_explorer_snapshot()?;
    if snapshot.generation != expected_revision.value() {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::RevisionConflict,
            OPERATION,
            "project changed before package import",
        ));
    }
    let destination_path = match &destination {
        ProjectEntryRef::Project { id } if *id == snapshot.project_id => String::new(),
        ProjectEntryRef::Folder { path }
            if snapshot
                .entries
                .iter()
                .any(|entry| entry.key == destination) =>
        {
            format!("{}/", path.as_str())
        }
        _ => {
            return Err(invalid(
                "package import destination must be a project root or folder",
            ));
        }
    };
    let mut folder = String::new();
    for index in 1..=10_000 {
        let candidate = if index == 1 {
            "Imported Package".to_owned()
        } else {
            format!("Imported Package ({index})")
        };
        let full = format!("{destination_path}{candidate}");
        if !snapshot
            .entries
            .iter()
            .filter_map(|entry| entry.relative_path.as_ref())
            .any(|path| path.as_str() == full || path.as_str().starts_with(&format!("{full}/")))
        {
            folder = candidate;
            break;
        }
    }
    if folder.is_empty() {
        return Err(invalid("no available package destination folder"));
    }
    let run = session
        .begin_import(ImportBudget::default(), expected_revision, context.clone())
        .await?;
    *retained = Some(run.clone());
    let prepared = async {
        let mut staged = BTreeMap::new();
        let auxiliary: BTreeSet<_> = package
            .assets
            .iter()
            .flat_map(|asset| {
                asset
                    .blobs
                    .iter()
                    .chain(asset.saved_images.iter().flat_map(|i| i.blobs.iter()))
                    .map(|b| b.blob)
            })
            .collect();
        for (id, bytes) in &objects {
            if !auxiliary.contains(id) {
                continue;
            }
            staged.insert(
                *id,
                session
                    .stage_import_blob(&run, bytes, context.clone())
                    .await?,
            );
        }
        let mut graph = ImportCandidateGraph {
            package_project: package.source_project,
            ..Default::default()
        };
        for asset in package.assets {
            let key = CandidateAssetKey::new(asset.source.asset.to_string()).map_err(convert)?;
            graph.package_sources.insert(key.clone(), asset.source);
            let mut bindings = BTreeMap::new();
            for reference in asset.references {
                let target =
                    CandidateAssetKey::new(reference.asset.to_string()).map_err(convert)?;
                bindings.insert(
                    format!(
                        "{}:{}",
                        reference.asset,
                        reference.pinned_revision.is_some()
                    ),
                    if let Some(revision) = reference.pinned_revision {
                        ImportAssetTarget::CandidateRevision {
                            key: target,
                            source_revision: revision,
                        }
                    } else {
                        ImportAssetTarget::Candidate {
                            key: target,
                            pinned: false,
                        }
                    },
                );
            }
            if !asset.saved_images.is_empty() {
                graph.package_saved_images.insert(
                    key.clone(),
                    asset
                        .saved_images
                        .into_iter()
                        .map(|image| ImportPackageSavedImage {
                            revision: image.revision,
                            hash: image.hash,
                            document: image.document,
                            blobs: image
                                .blobs
                                .into_iter()
                                .map(|b| ImportCandidateBlob {
                                    role: b.role,
                                    blob: staged[&b.blob].clone(),
                                })
                                .collect(),
                        })
                        .collect(),
                );
            }
            graph.assets.push(ImportCandidateAsset {
                key,
                kind: asset.kind,
                path: AssetPath::new(format!("{folder}/{}", asset.path.as_str()))
                    .map_err(|e| invalid(e.to_string()))?,
                display_name: asset.display_name,
                tags: asset.tags,
                document: asset
                    .raw_content
                    .map(|id| objects[&id].clone())
                    .unwrap_or(asset.document),
                blobs: asset
                    .blobs
                    .into_iter()
                    .map(|blob| ImportCandidateBlob {
                        role: blob.role,
                        blob: staged[&blob.blob].clone(),
                    })
                    .collect(),
                bindings,
            });
        }
        let seal = session.seal_import(&run, context.clone()).await?;
        session
            .prepare_import_graph(
                seal,
                graph,
                destination,
                "导入资源包".into(),
                expected_revision,
                context.clone(),
            )
            .await
    }
    .await;
    match prepared {
        Ok(prepared) => {
            *retained = None;
            Ok((run, prepared))
        }
        Err(error) => {
            if let Err(cleanup) = session
                .cancel_import(&run, OperationContext::default())
                .await
            {
                return Err(ProjectSessionPortError::new(
                    cleanup.code(),
                    OPERATION,
                    format!(
                        "{}; import staging cleanup also failed: {}",
                        error.provider_message(),
                        cleanup.provider_message()
                    ),
                ));
            }
            *retained = None;
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    pub(super) fn fixture() -> (Package, BTreeMap<BlobId, Vec<u8>>) {
        let mut ids = SequenceIdGenerator::new(982_000);
        let bytes = b"portable resource bytes".to_vec();
        let hash = BlobId::for_bytes(&bytes);
        let asset_id = ids.generate();
        let revision_id = ids.generate();
        (
            Package {
                schema: 1,
                source_project: Some(ids.generate()),
                assets: vec![PackageAsset {
                    source: ImportAssetIdentity {
                        asset: asset_id,
                        revision: Some(revision_id),
                    },
                    kind: AssetKind::Binary,
                    path: AssetPath::new("leaf.bin").unwrap(),
                    display_name: "leaf".into(),
                    tags: Default::default(),
                    document: vec![],
                    raw_content: Some(hash),
                    references: vec![],
                    blobs: vec![],
                    saved_images: vec![PackageSavedImage {
                        revision: revision_id,
                        hash,
                        document: bytes.clone(),
                        references: vec![],
                        blobs: vec![],
                    }],
                }],
                objects: vec![PackageObject {
                    id: hash,
                    len: bytes.len() as u64,
                }],
            },
            BTreeMap::from([(hash, bytes)]),
        )
    }

    #[test]
    fn rejects_trailing_members_truncation_and_hash_damage() {
        let (package, mut objects) = fixture();
        let bytes = encode(&package, &objects).unwrap();
        assert!(decode(&bytes).is_ok());
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
        let mut trailing = bytes.clone();
        trailing.extend_from_slice(b"junk");
        assert!(decode(&trailing).is_err());
        let mut multiple = bytes.clone();
        multiple.extend_from_slice(&bytes);
        assert!(decode(&multiple).is_err());
        objects.values_mut().next().unwrap()[0] ^= 1;
        assert!(decode(&encode(&package, &objects).unwrap()).is_err());
    }

    #[test]
    fn rejects_oversized_declarations_and_invalid_paths_before_payload_allocation() {
        let mut writer = GzEncoder::new(Vec::new(), Compression::fast());
        writer.write_all(MAGIC).unwrap();
        writer.write_all(&u64::MAX.to_le_bytes()).unwrap();
        assert_eq!(
            decode(&writer.finish().unwrap()).err().unwrap().code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        let (package, _) = fixture();
        let mut manifest = serde_json::to_value(package).unwrap();
        manifest["assets"][0]["path"] = "../outside.bin".into();
        assert!(serde_json::from_value::<Package>(manifest).is_err());
    }

    #[test]
    fn rejects_unknown_version_duplicate_identity_and_missing_dependencies() {
        let (mut package, _) = fixture();
        package.schema = 2;
        assert!(validate(&package).is_err());
        package.schema = 1;
        let copy: PackageAsset =
            serde_json::from_value(serde_json::to_value(&package.assets[0]).unwrap()).unwrap();
        package.assets.push(copy);
        assert!(validate(&package).is_err());
        package.assets.pop();
        package.assets[0].kind = AssetKind::Material;
        package.assets[0].raw_content = None;
        package.objects.clear();
        package.assets[0]
            .references
            .push(ProjectDomainAssetReference {
                asset: SequenceIdGenerator::new(983_000).generate(),
                expected_kind: None,
                pinned_revision: None,
            });
        assert!(validate(&package).is_err());
    }
}
