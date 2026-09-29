use crate::{
    ProjectChange, ProjectChangeSet, ProjectCommand, ProjectCommandError, ProjectCommandRequest,
    ProjectDependencyImpact, ProjectDocumentIdentityMap, ProjectDomainAdapter, ProjectErrorCode,
    ProjectResourceState, ProjectWorkingCopy,
};
use cell_id::NamespacedIdGenerator;
use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath};
use db::{AssetId, AssetKind, AssetRevisionId, BlobId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(crate) async fn prepare_copy<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    request: &ProjectCommandRequest,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let ProjectCommand::DuplicateAssets {
        assets,
        destination,
    } = &request.command
    else {
        return Err(invalid("copy command required"));
    };
    let selected: BTreeSet<_> = assets.iter().copied().collect();
    if selected.is_empty() || selected.len() != assets.len() || selected.len() > 4096 {
        return Err(invalid("copy requires 1..4096 distinct assets"));
    }
    let destination_path = crate::transaction::destination_folder(state, destination)?;
    let ids = NamespacedIdGenerator::new(*request.command_id.as_raw());
    let mapping: BTreeMap<AssetId, AssetId> = selected
        .iter()
        .map(|source| (*source, ids.derive(format!("copy/asset/{source}"))))
        .collect();
    let mut after = state.clone();
    let now = chrono::Utc::now();
    for (source, target) in &mapping {
        if state.catalog.assets.contains_key(target)
            || state.catalog.retired_assets.contains_key(target)
        {
            return Err(invalid("copy command identity was already used"));
        }
        let mut record = state
            .catalog
            .assets
            .get(source)
            .cloned()
            .ok_or_else(|| invalid("copy source does not exist"))?;
        record.id = *target;
        record.path =
            crate::transaction::next_copy_path(&after, destination_path.as_deref(), &record.path)?;
        record.display_name = record
            .path
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        record.current_revision = None;
        record.created_at = now;
        record.updated_at = now;
        after.catalog.assets.insert(*target, record);
    }
    let mut needed = BTreeSet::<(AssetId, AssetRevisionId)>::new();
    for source in &selected {
        if let Some(revision) = state.catalog.assets[source].current_revision {
            needed.insert((*source, revision));
        }
    }
    for edge in &state.catalog.dependencies {
        if selected.contains(&edge.source)
            && selected.contains(&edge.target)
            && let Some(revision) = edge.pinned_revision
        {
            needed.insert((edge.target, revision));
        }
    }
    // Discover the complete exact-version closure before allocating or rewriting
    // any image. The dependency index alone does not cover dirty author bodies.
    let mut input_budget = 0_usize;
    let mut reference_budget = 0_usize;
    let mut initial_documents = BTreeMap::new();
    for source in &selected {
        let original = &state.catalog.assets[source];
        let adapter = adapter_for(
            &original.kind,
            adapters,
            original.current_revision.is_none() && !state.working_copies.contains_key(source),
        )?;
        if let Some(copy) = state.working_copies.get(source) {
            input_budget = checked_budget(input_budget, copy.bytes.len() as u64)?;
            collect_pinned(
                adapter,
                &copy.bytes,
                &selected,
                &mut needed,
                &mut reference_budget,
            )?;
        } else if original.current_revision.is_none()
            && let Some(adapter) = adapter
        {
            let bytes = adapter.create_document(*source)?;
            input_budget = checked_budget(input_budget, bytes.len() as u64)?;
            collect_pinned(
                Some(adapter),
                &bytes,
                &selected,
                &mut needed,
                &mut reference_budget,
            )?;
            initial_documents.insert(*source, bytes);
        }
    }
    let mut images = BTreeMap::new();
    let mut pending = needed.clone();
    while let Some((source, old_revision)) = pending.pop_first() {
        if needed.len() > 16_384 {
            return Err(invalid("copy exact-version closure exceeds 16384 images"));
        }
        let revision = state.catalog.revisions.get(&old_revision).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "copy cannot reconstruct the referenced exact revision",
            )
        })?;
        if revision.asset_id != source {
            return Err(invalid("copy exact revision belongs to another source"));
        }
        let primary = revision
            .blobs
            .iter()
            .find(|blob| blob.role == "content")
            .ok_or_else(|| invalid("copy revision has no primary content"))?;
        input_budget = checked_budget(input_budget, primary.len)?;
        let hash = primary.blob.hex();
        let path = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{}", &hash[..2], hash),
        )
        .map_err(invalid)?;
        let bytes = storage
            .read_async(
                &path,
                &OperationContext::default().with_budget(64 * 1024 * 1024),
            )
            .await
            .map_err(invalid)?;
        if BlobId::for_bytes(&bytes) != primary.blob || bytes.len() as u64 != primary.len {
            return Err(invalid("copy source object failed integrity validation"));
        }
        let adapter = adapter_for(&state.catalog.assets[&source].kind, adapters, false)?;
        let mut discovered = BTreeSet::new();
        collect_pinned(
            adapter,
            &bytes,
            &selected,
            &mut discovered,
            &mut reference_budget,
        )?;
        for key in discovered {
            if needed.insert(key) {
                pending.insert(key);
            }
        }
        images.insert((source, old_revision), bytes);
    }
    let revision_map: BTreeMap<_, AssetRevisionId> = needed
        .iter()
        .map(|key| {
            (
                *key,
                ids.derive(format!("copy/revision/{}/{}", key.0, key.1)),
            )
        })
        .collect();
    let identities = ProjectDocumentIdentityMap {
        destination_project: Some(state.catalog.project_id),
        assets: mapping.clone(),
        revisions: revision_map.clone(),
    };
    let mut source_reads = selected.clone();
    let mut source_budget = 0usize;
    let mut new_objects = BTreeMap::new();
    let mut baselines = BTreeMap::new();
    for (source, old_revision) in &needed {
        let mut revision = state
            .catalog
            .revisions
            .get(old_revision)
            .cloned()
            .ok_or_else(|| invalid("copy revision does not exist"))?;
        if revision.asset_id != *source {
            return Err(invalid("copy revision belongs to another source"));
        }
        let primary = revision
            .blobs
            .iter_mut()
            .find(|blob| blob.role == "content")
            .ok_or_else(|| invalid("copy revision has no primary content"))?;
        let bytes = &images[&(*source, *old_revision)];
        let adapter = adapter_for(&state.catalog.assets[source].kind, adapters, false)?;
        let bytes = remap(
            storage,
            state,
            request,
            adapters,
            adapter,
            *source,
            mapping[source],
            bytes,
            &identities,
            true,
            &mut source_reads,
            &mut source_budget,
        )
        .await?;
        let new_hash = BlobId::for_bytes(&bytes);
        if new_hash != primary.blob {
            new_objects.insert(new_hash, bytes.clone());
        }
        primary.blob = new_hash;
        primary.len = bytes.len() as u64;
        revision.id = revision_map[&(*source, *old_revision)];
        if state.catalog.revisions.contains_key(&revision.id) {
            return Err(invalid("copy revision identity was already used"));
        }
        revision.asset_id = mapping[source];
        revision.parent = None;
        revision.author = request.principal.principal();
        revision.created_at = now;
        revision.message = format!("Copy of {source} at {old_revision}");
        if state.catalog.assets[source].current_revision == Some(*old_revision) {
            baselines.insert(*source, bytes);
        }
        after.catalog.revisions.insert(revision.id, revision);
    }
    for (source, target) in &mapping {
        let original = &state.catalog.assets[source];
        if let Some(revision) = original.current_revision {
            after
                .catalog
                .assets
                .get_mut(target)
                .unwrap()
                .current_revision = Some(revision_map[&(*source, revision)]);
        }
        let adapter = adapter_for(
            &original.kind,
            adapters,
            original.current_revision.is_none() && !state.working_copies.contains_key(source),
        )?;
        let domain = adapter
            .map(|adapter| adapter.domain().to_string())
            .unwrap_or_else(|| "cell.import".into());
        let copy = if let Some(copy) = state.working_copies.get(source) {
            let bytes = remap(
                storage,
                state,
                request,
                adapters,
                adapter,
                *source,
                *target,
                &copy.bytes,
                &identities,
                !copy.dirty && original.current_revision.is_some(),
                &mut source_reads,
                &mut source_budget,
            )
            .await?;
            Some(ProjectWorkingCopy {
                domain,
                revision: 0,
                bytes: bytes.into(),
                dirty: copy.dirty || original.current_revision.is_none(),
            })
        } else if let Some(bytes) = baselines.get(source) {
            Some(ProjectWorkingCopy {
                domain,
                revision: 0,
                bytes: bytes.clone().into(),
                dirty: false,
            })
        } else if let Some(adapter) = adapter {
            let source_bytes = &initial_documents[source];
            Some(ProjectWorkingCopy {
                domain,
                revision: 0,
                bytes: remap(
                    storage,
                    state,
                    request,
                    adapters,
                    Some(adapter),
                    *source,
                    *target,
                    source_bytes,
                    &identities,
                    false,
                    &mut source_reads,
                    &mut source_budget,
                )
                .await?
                .into(),
                dirty: true,
            })
        } else {
            None
        };
        if let Some(copy) = copy {
            after.working_copies.insert(*target, copy);
        }
    }
    for edge in &state.catalog.dependencies {
        if let Some(source) = mapping.get(&edge.source) {
            let mut copied = edge.clone();
            copied.source = *source;
            if let Some(target) = mapping.get(&edge.target) {
                copied.target = *target;
                copied.pinned_revision = edge
                    .pinned_revision
                    .map(|revision| revision_map[&(edge.target, revision)]);
            }
            after.catalog.dependencies.push(copied);
        }
    }
    after.catalog.updated_at = now;
    after.validate().map_err(invalid)?;
    let mut forward = Vec::new();
    let mut reverse = Vec::new();
    for target in mapping.values() {
        let entry = crate::transaction::asset_snapshot(
            after.catalog.project_id,
            &after.catalog.assets[target],
        );
        reverse.push(ProjectChange::EntryRemoved {
            target: entry.key.clone(),
        });
        forward.push(ProjectChange::EntryCreated {
            entry: Box::new(entry),
        });
        if let Some(copy) = after.working_copies.get(target) {
            forward.push(ProjectChange::WorkingCopyChanged {
                asset: *target,
                dirty: copy.dirty,
            });
        }
    }
    Ok(ProjectChangeSet::from_states(
        ids.derive("copy/change-set"),
        &request.label,
        request.merge_key.clone(),
        state,
        &after,
        forward,
        reverse,
        "project.resource.duplicate",
        ProjectDependencyImpact {
            affected_assets: mapping.values().copied().collect(),
            blocking_dependents: Vec::new(),
        },
    )
    .with_source_reads(&state.catalog, source_reads)
    .with_new_objects(new_objects))
}
fn adapter_for<'a>(
    kind: &AssetKind,
    adapters: &'a [Arc<dyn ProjectDomainAdapter>],
    empty: bool,
) -> Result<Option<&'a dyn ProjectDomainAdapter>, ProjectCommandError> {
    if let Some(adapter) = adapters.iter().find(|adapter| adapter.supports(kind)) {
        return Ok(Some(adapter.as_ref()));
    }
    if empty {
        return Ok(None);
    }
    if matches!(
        kind,
        AssetKind::Blueprint | AssetKind::Scene | AssetKind::Prefab
    ) || matches!(kind, AssetKind::Custom(value) if value == "ui")
    {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "structured copies require the matching domain adapter",
        ));
    }
    Ok(None)
}
async fn remap<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    request: &ProjectCommandRequest,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    adapter: Option<&dyn ProjectDomainAdapter>,
    source: AssetId,
    destination: AssetId,
    bytes: &[u8],
    identities: &ProjectDocumentIdentityMap,
    saved: bool,
    reads: &mut BTreeSet<AssetId>,
    source_budget: &mut usize,
) -> Result<Vec<u8>, ProjectCommandError> {
    if let Some(adapter) = adapter {
        for reference in adapter.referenced_assets(bytes)? {
            identities.remap(crate::ImportAssetIdentity {
                asset: reference.asset,
                revision: reference.pinned_revision,
            })?;
        }
        let sources = crate::domain_relations::resolve_query_sources(
            storage,
            state,
            &request.principal,
            adapters,
            adapter,
            source,
            bytes,
            &OperationContext::default().with_budget(64 * 1024 * 1024),
        )
        .await?;
        *source_budget = checked_budget(*source_budget, sources.retained_bytes() as u64)?;
        reads.extend(sources.asset_ids());
        let copied = adapter.duplicate_document_with_sources(
            source,
            destination,
            bytes,
            identities,
            &sources,
        )?;
        if saved {
            adapter.validate_commit(&copied)?;
        } else {
            adapter.validate_document(&copied)?;
        }
        Ok(copied)
    } else {
        Ok(bytes.to_vec())
    }
}
fn checked_budget(current: usize, bytes: u64) -> Result<usize, ProjectCommandError> {
    let next = usize::try_from(bytes)
        .ok()
        .and_then(|bytes| current.checked_add(bytes))
        .ok_or_else(|| invalid("copy budget overflow"))?;
    if next > 64 * 1024 * 1024 {
        return Err(invalid("copy input exceeds 64 MiB budget"));
    }
    Ok(next)
}
fn invalid(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
}

fn collect_pinned(
    adapter: Option<&dyn ProjectDomainAdapter>,
    bytes: &[u8],
    selected: &BTreeSet<AssetId>,
    needed: &mut BTreeSet<(AssetId, AssetRevisionId)>,
    reference_budget: &mut usize,
) -> Result<(), ProjectCommandError> {
    let Some(adapter) = adapter else {
        return Ok(());
    };
    for reference in adapter.referenced_assets(bytes)? {
        *reference_budget = reference_budget
            .checked_add(1)
            .ok_or_else(|| invalid("copy reference budget overflow"))?;
        if *reference_budget > 65_536 {
            return Err(invalid("copy reference closure exceeds 65536 references"));
        }
        if selected.contains(&reference.asset)
            && let Some(revision) = reference.pinned_revision
        {
            needed.insert((reference.asset, revision));
        }
    }
    Ok(())
}
