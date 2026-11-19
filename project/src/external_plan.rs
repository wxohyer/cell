//! Explicit, hash-bound reception of external author files. No UI or filesystem assumptions.
use crate::*;
use cell_id::{IdGenerator, IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_permission::PrincipalContext;
use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, AssetRevision, BlobId, BlobReference,
    ReversibleOperation,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalChangeKind {
    Updated,
    Added,
    Deleted,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ExternalChangeEntry {
    pub path: String,
    pub asset: Option<AssetId>,
    pub kind: ExternalChangeKind,
    pub hash: Option<BlobId>,
    pub dirty: bool,
    pub suspected_move_from: Vec<AssetId>,
    pub diagnostic: Option<String>,
}

/// Bytes and expected generation are private; callers cannot change a reviewed plan in place.
#[derive(Debug)]
pub struct ExternalChangePlan {
    pub(crate) command: ProjectCommandId,
    pub(crate) revision: ProjectRevision,
    pub(crate) principal: PrincipalContext,
    pub(crate) head: publication::ProjectHead,
    entries: Vec<ExternalChangeEntry>,
    bytes: BTreeMap<String, Option<Vec<u8>>>,
}
impl ExternalChangePlan {
    pub fn entries(&self) -> &[ExternalChangeEntry] {
        &self.entries
    }
    pub fn expected_revision(&self) -> ProjectRevision {
        self.revision
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExternalChangeResolution {
    AcceptExternal,
    /// Publishes the current local draft (or saved image) as a new saved revision.
    KeepLocal,
    /// Preserves the local saved/draft images under a new identity, then accepts external bytes.
    SaveLocalCopy {
        destination: ProjectEntryRef,
    },
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn io(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
}
pub(crate) fn authorize(
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    capability: &str,
    asset: Option<AssetId>,
) -> Result<(), ProjectCommandError> {
    authorize_catalog(&state.catalog, principal, capability, asset)
}

pub(crate) fn authorize_catalog(
    catalog: &db::ResourceCatalog,
    principal: &PrincipalContext,
    capability: &str,
    asset: Option<AssetId>,
) -> Result<(), ProjectCommandError> {
    let required = match asset {
        Some(asset) => AuthorizationRequirement::asset(catalog, capability, asset),
        None => AuthorizationRequirement::project(catalog, capability),
    };
    if catalog
        .policies
        .authorize(cell_permission::AuthorizationRequest {
            principal,
            capability: &required.capability,
            scope: &required.scope,
        })
        .is_allowed()
    {
        Ok(())
    } else {
        Err(ProjectCommandError::new(
            ProjectErrorCode::PermissionDenied,
            format!("{} at {} is denied", required.capability, required.scope),
        ))
    }
}

pub(crate) async fn read_optional<S: AsyncStorage>(
    storage: &S,
    path: &str,
) -> Result<Option<Vec<u8>>, ProjectCommandError> {
    let path = VirtualPath::new(StorageScheme::Project, path).map_err(io)?;
    let context = OperationContext::default();
    match storage.metadata_async(&path).await {
        Ok(metadata) => {
            if metadata.len > 64 * 1024 * 1024 {
                return Err(invalid("external file exceeds 64 MiB"));
            }
        }
        Err(StorageError::NotFound(_)) => return Ok(None),
        Err(error) => return Err(io(error)),
    }
    let bytes = storage.read_async(&path, &context).await.map_err(io)?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err(invalid("external file exceeds 64 MiB"));
    }
    Ok(Some(bytes))
}

pub(crate) async fn prepare<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    principal: PrincipalContext,
    paths: &[String],
    adapters: &[Arc<dyn ProjectDomainAdapter>],
) -> Result<ExternalChangePlan, ProjectCommandError> {
    authorize(state, &principal, "project.resource.reconcile", None)?;
    let unique: BTreeSet<_> = paths.iter().collect();
    if paths.is_empty() || paths.len() != unique.len() || paths.len() > 4096 {
        return Err(invalid(
            "external plan needs 1..4096 distinct Content paths",
        ));
    }
    let publisher = publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
    let (head, catalog, _) = publisher
        .load_state()
        .await
        .map_err(io)?
        .ok_or_else(|| invalid("managed Head missing"))?;
    if head.generation != revision.value()
        || serde_json::from_slice::<db::ResourceCatalog>(&catalog).map_err(io)? != state.catalog
    {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::RevisionConflict,
            "reload the current Head before planning external changes",
        ));
    }
    let mut entries = Vec::new();
    let mut images = BTreeMap::new();
    let mut size = 0usize;
    for path in unique {
        let relative = path
            .strip_prefix("Content/")
            .ok_or_else(|| invalid("external plan only accepts Content files"))?;
        let asset_path = AssetPath::new(relative).map_err(io)?;
        let canonical = VirtualPath::new(StorageScheme::Project, path).map_err(io)?;
        if canonical.path() != path {
            return Err(invalid("external path must be canonical"));
        }
        let asset = state.catalog.asset_by_path(&asset_path);
        if let Some(asset) = asset {
            authorize(state, &principal, "asset.view", Some(asset.id))?;
        } else {
            authorize(state, &principal, "project.resource.import", None)?;
        }
        let bytes = read_optional(storage, path).await?;
        size = size.saturating_add(bytes.as_ref().map_or(0, Vec::len));
        if size > 64 * 1024 * 1024 {
            return Err(invalid("external plan exceeds 64 MiB"));
        }
        let kind = match (asset, &bytes) {
            (Some(_), Some(_)) => ExternalChangeKind::Updated,
            (Some(_), None) => ExternalChangeKind::Deleted,
            (None, Some(_)) => ExternalChangeKind::Added,
            (None, None) => {
                return Err(invalid("external path is absent and has no asset identity"));
            }
        };
        let asset_kind = asset
            .map(|asset| asset.kind.clone())
            .unwrap_or_else(|| crate::transaction::imported_kind(relative));
        let diagnostic = bytes.as_ref().and_then(|bytes| {
            validate(adapters, &asset_kind, relative, bytes)
                .err()
                .map(|error| error.to_string())
        });
        entries.push(ExternalChangeEntry {
            path: path.clone(),
            asset: asset.map(|asset| asset.id),
            kind,
            hash: bytes.as_ref().map(|bytes| BlobId::for_bytes(bytes)),
            dirty: asset.is_some_and(|asset| {
                state
                    .working_copies
                    .get(&asset.id)
                    .is_some_and(|copy| copy.dirty)
            }),
            suspected_move_from: Vec::new(),
            diagnostic,
        });
        images.insert(path.clone(), bytes);
    }
    let deleted = entries
        .iter()
        .filter(|entry| entry.kind == ExternalChangeKind::Deleted)
        .filter_map(|entry| {
            let asset = entry.asset?;
            let revision = state.catalog.assets[&asset].current_revision?;
            let hash = state.catalog.revisions[&revision]
                .blobs
                .iter()
                .find(|blob| blob.role == "content")?
                .blob;
            Some((asset, hash))
        })
        .collect::<Vec<_>>();
    for entry in &mut entries {
        if entry.kind == ExternalChangeKind::Added {
            entry.suspected_move_from = deleted
                .iter()
                .filter(|(_, hash)| Some(*hash) == entry.hash)
                .map(|(asset, _)| *asset)
                .collect();
        }
    }
    Ok(ExternalChangePlan {
        command: SystemIdGenerator.generate(),
        revision,
        principal,
        head,
        entries,
        bytes: images,
    })
}

fn validate(
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    kind: &AssetKind,
    path: &str,
    bytes: &[u8],
) -> Result<String, ProjectCommandError> {
    if let Some(adapter) = adapters.iter().find(|adapter| adapter.supports(kind)) {
        adapter.validate_content_only_commit(kind, bytes)?;
        Ok(adapter.domain().to_string())
    } else if crate::transaction::import_requires_adapter(path)
        || matches!(
            kind,
            AssetKind::Scene | AssetKind::Prefab | AssetKind::Blueprint | AssetKind::Custom(_)
        )
    {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "register a domain adapter before importing structured author content",
        ))
    } else {
        Ok("cell.import".into())
    }
}

pub(crate) async fn build<S: AsyncStorage, G: IdGenerator>(
    storage: &S,
    state: &ProjectResourceState,
    plan: &ExternalChangePlan,
    resolutions: &BTreeMap<String, ExternalChangeResolution>,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    ids: &mut G,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    if resolutions.len() != plan.entries.len()
        || plan
            .entries
            .iter()
            .any(|entry| !resolutions.contains_key(&entry.path))
    {
        return Err(invalid(
            "every external path requires exactly one explicit resolution",
        ));
    }
    let namespace = NamespacedIdGenerator::new(*plan.command.as_raw());
    let mut after = state.clone();
    let mut objects = BTreeMap::new();
    let mut publication = crate::staging::ExternalPublicationInputs::default();
    let mut forward = Vec::new();
    let mut reverse = Vec::new();
    let mut extra = Vec::new();
    let mut deletions = Vec::new();
    for entry in &plan.entries {
        publication.expected.insert(entry.path.clone(), entry.hash);
        let resolution = &resolutions[&entry.path];
        if let ExternalChangeResolution::SaveLocalCopy { destination } = resolution {
            let asset = entry
                .asset
                .ok_or_else(|| invalid("new external file has no local image to copy"))?;
            authorize(state, &plan.principal, "project.resource.duplicate", None)?;
            authorize(state, &plan.principal, "project.resource.create", None)?;
            authorize(state, &plan.principal, "asset.view", Some(asset))?;
            let request = ProjectCommandRequest {
                command_id: namespace.derive(format!("preserve/{asset}")),
                expected_revision: plan.revision,
                principal: plan.principal.clone(),
                label: "preserve local external conflict".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::DuplicateAssets {
                    assets: vec![asset],
                    destination: destination.clone(),
                },
            };
            let mut copied = crate::copy::prepare_copy(storage, &after, &request, adapters).await?;
            extra.extend_from_slice(copied.authorization_requirements(false));
            objects.extend(
                copied
                    .new_objects()
                    .iter()
                    .map(|(id, bytes)| (*id, bytes.clone())),
            );
            forward.extend_from_slice(copied.forward_changes());
            reverse.extend_from_slice(copied.reverse_changes());
            copied.apply(&mut after).map_err(io)?;
        }
        if entry.kind == ExternalChangeKind::Deleted
            && *resolution != ExternalChangeResolution::KeepLocal
        {
            deletions.push(ProjectEntryRef::Asset {
                id: entry.asset.expect("known deleted asset"),
            });
            publication.content.insert(entry.path.clone(), None);
            continue;
        }
        let asset = match entry.asset {
            Some(asset) => asset,
            None => {
                if *resolution == ExternalChangeResolution::KeepLocal {
                    return Err(invalid("new file has no local image"));
                }
                authorize(state, &plan.principal, "project.resource.import", None)?;
                authorize(state, &plan.principal, "project.resource.create", None)?;
                let relative = entry.path.strip_prefix("Content/").expect("validated path");
                let path = AssetPath::new(relative).map_err(io)?;
                if !after.path_is_available(&path) {
                    return Err(invalid("external import path collides with project layout"));
                }
                let id = namespace.derive(format!("external/asset/{relative}"));
                if after.catalog.retired_assets.contains_key(&id) {
                    return Err(invalid("external plan identity already retired"));
                }
                let now = chrono::Utc::now();
                let record = AssetRecord {
                    id,
                    path,
                    kind: crate::transaction::imported_kind(relative),
                    display_name: relative.rsplit('/').next().unwrap_or(relative).into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                };
                let mut parent = relative;
                while let Some((prefix, _)) = parent.rsplit_once('/') {
                    after.folders.insert(AssetPath::new(prefix).map_err(io)?);
                    parent = prefix;
                }
                forward.push(ProjectChange::EntryCreated {
                    entry: Box::new(crate::transaction::asset_snapshot(
                        after.catalog.project_id,
                        &record,
                    )),
                });
                reverse.push(ProjectChange::EntryRemoved {
                    target: ProjectEntryRef::Asset { id },
                });
                after.catalog.assets.insert(id, record);
                id
            }
        };
        let bytes = if *resolution == ExternalChangeResolution::KeepLocal {
            if let Some(copy) = state.working_copies.get(&asset) {
                copy.bytes.as_ref().clone()
            } else {
                let revision = state.catalog.assets[&asset]
                    .current_revision
                    .ok_or_else(|| invalid("no local saved or draft image"))?;
                let blob = state.catalog.revisions[&revision]
                    .blobs
                    .iter()
                    .find(|blob| blob.role == "content")
                    .ok_or_else(|| invalid("missing primary blob"))?;
                let hex = blob.blob.hex();
                let bytes = read_optional(storage, &format!(".cell/objects/{}/{hex}", &hex[..2]))
                    .await?
                    .ok_or_else(|| invalid("missing local baseline"))?;
                if BlobId::for_bytes(&bytes) != blob.blob {
                    return Err(invalid("local baseline hash mismatch"));
                }
                bytes
            }
        } else {
            plan.bytes[&entry.path]
                .clone()
                .ok_or_else(|| invalid("missing external bytes"))?
        };
        if let Some(revision) = after.catalog.current_revision(asset) {
            crate::transaction::require_content_only_revision(revision)?;
        }
        let record = &after.catalog.assets[&asset];
        let domain = validate(adapters, &record.kind, record.path.as_str(), &bytes)?;
        let previous = after.catalog.assets[&asset].current_revision;
        let revision = namespace.derive(format!("external/revision/{asset}"));
        let hash = BlobId::for_bytes(&bytes);
        let old_copy = after.working_copies.get(&asset);
        let copy_revision = old_copy.map_or(Ok(0), |copy| {
            copy.revision
                .checked_add(1)
                .ok_or_else(|| invalid("draft revision overflow"))
        })?;
        reverse.push(ProjectChange::WorkingCopyChanged {
            asset,
            dirty: old_copy.is_some_and(|copy| copy.dirty),
        });
        after.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain,
                revision: copy_revision,
                bytes: bytes.clone().into(),
                dirty: false,
            },
        );
        after.catalog.revisions.insert(
            revision,
            AssetRevision {
                id: revision,
                asset_id: asset,
                parent: previous,
                author: plan.principal.principal(),
                created_at: chrono::Utc::now(),
                message: "Resolve external author content".into(),
                blobs: vec![BlobReference {
                    role: "content".into(),
                    blob: hash,
                    len: bytes.len() as u64,
                }],
            },
        );
        after
            .catalog
            .assets
            .get_mut(&asset)
            .expect("inserted asset")
            .current_revision = Some(revision);
        objects.insert(hash, bytes.clone());
        publication.content.insert(entry.path.clone(), Some(bytes));
        forward.extend([
            ProjectChange::AssetRevisionChanged {
                asset,
                before: previous,
                after: Some(revision),
            },
            ProjectChange::WorkingCopyChanged {
                asset,
                dirty: false,
            },
        ]);
        reverse.push(ProjectChange::AssetRevisionChanged {
            asset,
            before: Some(revision),
            after: previous,
        });
    }
    if !deletions.is_empty() {
        let mut deleted = crate::prepare_resource_change_set(
            &after,
            &ProjectCommand::DeleteEntries { targets: deletions },
            "Accept external deletions",
            None,
            plan.principal.principal(),
            ids,
        )?;
        extra.extend_from_slice(deleted.authorization_requirements(false));
        forward.extend_from_slice(deleted.forward_changes());
        reverse.extend_from_slice(deleted.reverse_changes());
        deleted.apply(&mut after).map_err(io)?;
    }
    after.catalog.updated_at = chrono::Utc::now().max(state.catalog.updated_at);
    after.validate().map_err(io)?;
    let affected = plan
        .entries
        .iter()
        .filter_map(|entry| entry.asset)
        .collect();
    let mut change = ProjectChangeSet::from_states(
        namespace.derive("external/changeset"),
        "Resolve external author content",
        None,
        state,
        &after,
        forward,
        reverse,
        "project.resource.reconcile",
        ProjectDependencyImpact {
            affected_assets: affected,
            blocking_dependents: Vec::new(),
        },
    )
    .with_new_objects(objects)
    .with_additional_requirements(extra);
    change.external_inputs = Some(Arc::new(publication));
    Ok(change)
}
