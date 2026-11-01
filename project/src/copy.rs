use crate::reference_format as refs;
use crate::{
    ProjectChange, ProjectChangeSet, ProjectCommand, ProjectCommandError, ProjectCommandRequest,
    ProjectDependencyImpact, ProjectDocumentIdentityMap, ProjectDomainAdapter, ProjectErrorCode,
    ProjectResourceState, ProjectWorkingCopy,
};
use cell_id::NamespacedIdGenerator;
use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath};
use chrono::{DateTime, Utc};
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
    Ok(
        prepare_copy_recorded(storage, state, request, adapters, Utc::now(), None)
            .await?
            .proposal,
    )
}

/// 实际内容证据独立于语义Image身份；None是实际作者正文，Some是所属的确切不可变版本。
#[derive(Clone, Debug)]
pub(crate) struct CopyContentEvidence {
    pub(crate) owner: AssetId,
    pub(crate) revision: Option<AssetRevisionId>,
    pub(crate) content: db::BlobReference,
}

pub(crate) struct PreparedReferenceCopy {
    pub(crate) proposal: ProjectChangeSet,
    pub(crate) identity_map: ProjectDocumentIdentityMap,
    pub(crate) source_contents: Vec<CopyContentEvidence>,
    pub(crate) output_contents: Vec<CopyContentEvidence>,
    pub(crate) verified_bytes: BTreeMap<BlobId, Arc<[u8]>>,
    pub(crate) author_auxiliary: BTreeMap<AssetId, Vec<db::BlobReference>>,
}

pub(crate) struct ReferenceCopyContext<'a> {
    pub(crate) pending: &'a refs::ObjectBatch,
    pub(crate) owners: &'a BTreeMap<AssetId, refs::AuthorOwner>,
    pub(crate) budget: &'a mut refs::Budget,
}

/// 两格式共用确切版本闭包、原CID命名空间与Adapter复制器；原prepare记录一次时刻，重放只接收它。
pub(crate) async fn prepare_copy_recorded<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    request: &ProjectCommandRequest,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    now: DateTime<Utc>,
    mut reference: Option<ReferenceCopyContext<'_>>,
) -> Result<PreparedReferenceCopy, ProjectCommandError> {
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
    let mut source_contents = Vec::new();
    let mut output_contents = Vec::new();
    let mut verified_bytes = BTreeMap::<BlobId, Arc<[u8]>>::new();
    let mut author_auxiliary = BTreeMap::new();
    for source in &selected {
        let original = &state.catalog.assets[source];
        let adapter = adapter_for(
            &original.kind,
            adapters,
            original.current_revision.is_none() && !state.working_copies.contains_key(source),
        )?;
        if let Some(copy) = state.working_copies.get(source) {
            input_budget = checked_budget(input_budget, copy.bytes.len() as u64)?;
            charge_body_pass(&mut reference, copy.bytes.len() as u64, 3, 0)?;
            source_contents.push(content_evidence(*source, None, &copy.bytes));
            if reference.is_some() {
                charge_body_pass(
                    &mut reference,
                    copy.bytes.len() as u64,
                    1,
                    copy.bytes.len() as u64,
                )?;
                verified_bytes
                    .entry(BlobId::for_bytes(&copy.bytes))
                    .or_insert_with(|| Arc::from(copy.bytes.as_slice()));
            }
            let auxiliary = if let Some(context) = reference.as_mut() {
                let slot = context
                    .owners
                    .get(source)
                    .ok_or_else(|| invalid("copy original author owner missing"))?;
                refs::require(
                    slot.owner == *source && slot.revision == copy.revision,
                    "copy original author complete owner/revision binding",
                )?;
                crate::history::reference_dependencies::clone_blobs(
                    &slot.auxiliary,
                    context.budget,
                )?
            } else {
                Vec::new()
            };
            for blob in &auxiliary {
                input_budget = checked_budget(input_budget, blob.len)?;
                let bytes = read_copy_content(storage, blob, &mut reference).await?;
                if let Some(context) = reference.as_mut() {
                    charge(context.budget, blob.len, 1, blob.len)?;
                    verified_bytes
                        .entry(blob.blob)
                        .or_insert_with(|| Arc::from(bytes.as_slice()));
                }
                source_contents.push(CopyContentEvidence {
                    owner: *source,
                    revision: None,
                    content: blob.clone(),
                });
            }
            if let (Some(context), Some(adapter)) = (reference.as_mut(), adapter) {
                let mut validated = refs::ObjectBatch::default();
                for blob in &auxiliary {
                    validated.raw(
                        state.catalog.project_id,
                        verified_bytes[&blob.blob].clone(),
                        context.budget,
                    )?;
                }
                refs::verify_auxiliary(
                    storage,
                    &validated,
                    state.catalog.project_id,
                    *source,
                    None,
                    &original.kind,
                    &copy.bytes,
                    &auxiliary,
                    adapter,
                    context.budget,
                )
                .await?;
            }
            author_auxiliary.insert(mapping[source], auxiliary);
            collect_pinned(
                adapter,
                &copy.bytes,
                &selected,
                &mut needed,
                &mut reference_budget,
                state,
                &mut reference,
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
                state,
                &mut reference,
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
        if revision.id != old_revision || revision.asset_id != source {
            return Err(invalid("copy exact revision belongs to another source"));
        }
        let primary = revision
            .blobs
            .iter()
            .find(|blob| blob.role == "content")
            .ok_or_else(|| invalid("copy revision has no primary content"))?;
        let auxiliary = if let Some(context) = reference.as_mut() {
            crate::history::reference_dependencies::auxiliary(&revision.blobs, context.budget)?
        } else {
            Vec::new()
        };
        input_budget = checked_budget(input_budget, primary.len)?;
        let bytes = read_copy_content(storage, primary, &mut reference).await?;
        source_contents.push(CopyContentEvidence {
            owner: source,
            revision: Some(old_revision),
            content: primary.clone(),
        });
        let record = state
            .catalog
            .assets
            .get(&source)
            .ok_or_else(|| invalid("copy exact source is not active"))?;
        let adapter = adapter_for(&record.kind, adapters, false)?;
        if let Some(context) = reference.as_mut() {
            let mut validated = refs::ObjectBatch::default();
            let body: Arc<[u8]> = Arc::from(bytes.as_slice());
            validated.raw(state.catalog.project_id, body.clone(), context.budget)?;
            verified_bytes.entry(primary.blob).or_insert(body);
        }
        for blob in &auxiliary {
            input_budget = checked_budget(input_budget, blob.len)?;
            let data = read_copy_content(storage, blob, &mut reference).await?;
            if let Some(context) = reference.as_mut() {
                charge(context.budget, blob.len, 1, blob.len)?;
                verified_bytes
                    .entry(blob.blob)
                    .or_insert_with(|| Arc::from(data.as_slice()));
            }
            source_contents.push(CopyContentEvidence {
                owner: source,
                revision: Some(old_revision),
                content: blob.clone(),
            });
        }
        if let (Some(context), Some(adapter)) = (reference.as_mut(), adapter) {
            let mut validated = refs::ObjectBatch::default();
            for blob in &auxiliary {
                let data = verified_bytes
                    .get(&blob.blob)
                    .ok_or_else(|| invalid("copy validated auxiliary bytes missing"))?;
                validated.raw(state.catalog.project_id, data.clone(), context.budget)?;
            }
            refs::verify_auxiliary(
                storage,
                &validated,
                state.catalog.project_id,
                source,
                Some(old_revision),
                &record.kind,
                &bytes,
                &auxiliary,
                adapter,
                context.budget,
            )
            .await?;
        }
        let mut discovered = BTreeSet::new();
        collect_pinned(
            adapter,
            &bytes,
            &selected,
            &mut discovered,
            &mut reference_budget,
            state,
            &mut reference,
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
    let reference_sources = if let Some(context) = reference.as_mut() {
        Some(reference_sources(
            state,
            &selected,
            &images,
            context.budget,
        )?)
    } else {
        None
    };
    let mut copier = DocumentCopier {
        storage,
        state,
        principal: &request.principal,
        adapters,
        identities: &identities,
        reads: selected.clone(),
        source_budget: 0,
        reference: reference.as_mut(),
        reference_sources: reference_sources.as_ref(),
    };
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
        let bytes = copier
            .remap(adapter, *source, mapping[source], bytes, true)
            .await?;
        let new_hash = BlobId::for_bytes(&bytes);
        if new_hash != primary.blob || copier.reference.is_some() {
            copier.charge(bytes.len() as u64, 2, bytes.len() as u64)?;
            new_objects.insert(new_hash, bytes.clone());
        }
        primary.blob = new_hash;
        primary.len = bytes.len() as u64;
        revision.id = revision_map[&(*source, *old_revision)];
        output_contents.push(CopyContentEvidence {
            owner: mapping[source],
            revision: Some(revision.id),
            content: primary.clone(),
        });
        if copier.reference.is_some() {
            copier.charge(bytes.len() as u64, 1, bytes.len() as u64)?;
            verified_bytes
                .entry(new_hash)
                .or_insert_with(|| Arc::from(bytes.as_slice()));
            for blob in revision.blobs.iter().filter(|blob| blob.role != "content") {
                output_contents.push(CopyContentEvidence {
                    owner: mapping[source],
                    revision: Some(revision.id),
                    content: blob.clone(),
                });
            }
        }
        if let (Some(context), Some(adapter)) = (copier.reference.as_mut(), adapter) {
            let auxiliary =
                crate::history::reference_dependencies::auxiliary(&revision.blobs, context.budget)?;
            let mut validated = refs::ObjectBatch::default();
            for blob in &auxiliary {
                let data = verified_bytes
                    .get(&blob.blob)
                    .ok_or_else(|| invalid("copied auxiliary source bytes missing"))?;
                validated.raw(state.catalog.project_id, data.clone(), context.budget)?;
            }
            refs::verify_auxiliary(
                storage,
                &validated,
                state.catalog.project_id,
                mapping[source],
                Some(revision.id),
                &state.catalog.assets[source].kind,
                &bytes,
                &auxiliary,
                adapter,
                context.budget,
            )
            .await?;
        }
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
            let bytes = copier
                .remap(
                    adapter,
                    *source,
                    *target,
                    &copy.bytes,
                    !copy.dirty && original.current_revision.is_some(),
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
                bytes: {
                    copier.charge(bytes.len() as u64, 1, bytes.len() as u64)?;
                    bytes.clone().into()
                },
                dirty: false,
            })
        } else if let Some(adapter) = adapter {
            let source_bytes = &initial_documents[source];
            Some(ProjectWorkingCopy {
                domain,
                revision: 0,
                bytes: copier
                    .remap(Some(adapter), *source, *target, source_bytes, false)
                    .await?
                    .into(),
                dirty: true,
            })
        } else {
            None
        };
        if let Some(copy) = copy {
            copier.charge(copy.bytes.len() as u64, 2, 0)?;
            output_contents.push(content_evidence(*target, None, &copy.bytes));
            if copier.reference.is_some() {
                copier.charge(copy.bytes.len() as u64, 1, copy.bytes.len() as u64)?;
                verified_bytes
                    .entry(BlobId::for_bytes(&copy.bytes))
                    .or_insert_with(|| Arc::from(copy.bytes.as_slice()));
            }
            if let (Some(context), Some(adapter)) = (copier.reference.as_mut(), adapter) {
                let auxiliary = author_auxiliary
                    .get(target)
                    .ok_or_else(|| invalid("copy target author auxiliary table incomplete"))?;
                let mut validated = refs::ObjectBatch::default();
                for blob in auxiliary {
                    let data = verified_bytes
                        .get(&blob.blob)
                        .ok_or_else(|| invalid("copy target author auxiliary source missing"))?;
                    validated.raw(state.catalog.project_id, data.clone(), context.budget)?;
                    output_contents.push(CopyContentEvidence {
                        owner: *target,
                        revision: None,
                        content: blob.clone(),
                    });
                }
                refs::verify_auxiliary(
                    storage,
                    &validated,
                    state.catalog.project_id,
                    *target,
                    None,
                    &original.kind,
                    &copy.bytes,
                    auxiliary,
                    adapter,
                    context.budget,
                )
                .await?;
            }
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
    let proposal = ProjectChangeSet::from_states(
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
    .with_source_reads(&state.catalog, copier.reads)
    .with_new_objects(new_objects);
    Ok(PreparedReferenceCopy {
        proposal,
        identity_map: identities,
        source_contents,
        output_contents,
        verified_bytes,
        author_auxiliary,
    })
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
/// Shared copy inputs and cumulative read budget for every saved and author image
/// in one command. The caller uses the collected reads in the final ChangeSet.
struct DocumentCopier<'a, 'b, S> {
    storage: &'a S,
    state: &'a ProjectResourceState,
    principal: &'a cell_permission::PrincipalContext,
    adapters: &'a [Arc<dyn ProjectDomainAdapter>],
    identities: &'a ProjectDocumentIdentityMap,
    reads: BTreeSet<AssetId>,
    source_budget: usize,
    reference: Option<&'a mut ReferenceCopyContext<'b>>,
    reference_sources: Option<&'a crate::ProjectDomainDescriptors>,
}

impl<S: AsyncStorage> DocumentCopier<'_, '_, S> {
    fn charge(
        &mut self,
        bytes: u64,
        passes: u64,
        allocation: u64,
    ) -> Result<(), ProjectCommandError> {
        if let Some(context) = self.reference.as_mut() {
            charge(context.budget, bytes, passes, allocation)?;
        }
        Ok(())
    }
    async fn remap(
        &mut self,
        adapter: Option<&dyn ProjectDomainAdapter>,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        saved: bool,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if let Some(adapter) = adapter {
            // 可信native codec合同约束成功返回值与可控pass，不是任意Adapter内部的分配器沙箱。
            let output_bound =
                if self.reference.is_some() {
                    let bound = adapter
                        .duplicate_document_size_upper_bound(bytes.len())
                        .ok_or_else(|| unsupported("copy domain has no bounded duplicate codec"))?
                        as u64;
                    let descriptor = adapter
                        .persistence_descriptor()
                        .ok_or_else(|| unsupported("copy domain has no canonical profile"))?;
                    refs::require(
                        bound > 0 && bytes.len() as u64 <= descriptor.max_body_bytes,
                        "copy codec input bound",
                    )?;
                    let capacity = bound
                        .checked_mul(2)
                        .and_then(|n| n.checked_add(128))
                        .ok_or_else(|| refs::budget("copy output capacity"))?;
                    self.charge(
                        bytes.len() as u64,
                        16,
                        capacity
                            .checked_add((bytes.len() as u64).checked_mul(16).ok_or_else(|| {
                                refs::budget("copy controlled codec source bound")
                            })?)
                            .ok_or_else(|| refs::budget("copy controlled codec allocation"))?,
                    )?;
                    self.charge(capacity, 8, 0)?;
                    Some((bound, capacity, descriptor.max_body_bytes))
                } else {
                    None
                };
            for reference in adapter.referenced_assets(bytes)? {
                self.identities.remap(crate::ImportAssetIdentity {
                    asset: reference.asset,
                    revision: reference.pinned_revision,
                })?;
            }
            let legacy_sources;
            let sources = if let Some(sources) = self.reference_sources {
                self.charge(bytes.len() as u64, 8, 0)?;
                if adapter.query_source_requirements(source, bytes, sources)?
                    != crate::ProjectDomainRelationCheck::Complete
                {
                    return Err(unsupported(
                        "copy requires sources outside the registered reference profile",
                    ));
                }
                sources
            } else {
                legacy_sources = crate::domain_relations::resolve_query_sources(
                    self.storage,
                    self.state,
                    self.principal,
                    self.adapters,
                    crate::domain_relations::DomainSourceDocument {
                        adapter,
                        asset: source,
                        bytes,
                    },
                    &OperationContext::default().with_budget(64 * 1024 * 1024),
                )
                .await?;
                &legacy_sources
            };
            self.source_budget =
                checked_budget(self.source_budget, sources.retained_bytes() as u64)?;
            self.reads.extend(sources.asset_ids());
            let copied = adapter.duplicate_document_with_sources(
                source,
                destination,
                bytes,
                self.identities,
                sources,
            )?;
            if let Some((bound, capacity, document_limit)) = output_bound {
                refs::require(
                    !copied.is_empty()
                        && copied.len() as u64 <= bound
                        && copied.len() as u64 <= document_limit,
                    "copy codec output length",
                )?;
                if copied.capacity() as u64 > capacity {
                    return Err(refs::budget("copy codec returned excess capacity"));
                }
            }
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
    state: &ProjectResourceState,
    reference_context: &mut Option<ReferenceCopyContext<'_>>,
) -> Result<(), ProjectCommandError> {
    let Some(adapter) = adapter else {
        return Ok(());
    };
    charge_body_pass(
        reference_context,
        bytes.len() as u64,
        8,
        bytes.len() as u64 * 4,
    )?;
    for reference in adapter.referenced_assets(bytes)? {
        if reference_context.is_some() && !selected.contains(&reference.asset) {
            return Err(unsupported(
                "external, Library and Shared copy sources are outside the reference profile",
            ));
        }
        if reference_context.is_some() {
            let record = state
                .catalog
                .assets
                .get(&reference.asset)
                .ok_or_else(|| invalid("copy reference source is not active"))?;
            if reference
                .expected_kind
                .as_ref()
                .is_some_and(|kind| kind != &record.kind)
            {
                return Err(invalid("copy source reference kind differs"));
            }
        }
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

fn unsupported(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}

fn charge(
    budget: &mut refs::Budget,
    bytes: u64,
    passes: u64,
    allocation: u64,
) -> Result<(), ProjectCommandError> {
    let work = bytes
        .checked_mul(passes)
        .ok_or_else(|| refs::budget("copy controlled work overflow"))?;
    budget.work(work)?;
    budget.stage(allocation)?;
    budget.resident(allocation)
}

fn charge_body_pass(
    context: &mut Option<ReferenceCopyContext<'_>>,
    bytes: u64,
    passes: u64,
    allocation: u64,
) -> Result<(), ProjectCommandError> {
    if let Some(context) = context {
        charge(context.budget, bytes, passes, allocation)?;
    }
    Ok(())
}

fn content_evidence(
    owner: AssetId,
    revision: Option<AssetRevisionId>,
    bytes: &[u8],
) -> CopyContentEvidence {
    CopyContentEvidence {
        owner,
        revision,
        content: db::BlobReference {
            role: "content".into(),
            blob: BlobId::for_bytes(bytes),
            len: bytes.len() as u64,
        },
    }
}

/// 和旧copy共用CAS地址、确切hash/len；pending是实际原批次字节，不能用cache存在性充当证明。
async fn read_copy_content<S: AsyncStorage>(
    storage: &S,
    content: &db::BlobReference,
    reference: &mut Option<ReferenceCopyContext<'_>>,
) -> Result<Vec<u8>, ProjectCommandError> {
    let hash = content.blob.hex();
    let path = VirtualPath::new(
        StorageScheme::Project,
        format!(".cell/objects/{}/{}", &hash[..2], hash),
    )
    .map_err(invalid)?;
    let bytes = if let Some(context) = reference {
        let capacity = content
            .len
            .checked_mul(2)
            .and_then(|n| n.checked_add(128))
            .ok_or_else(|| refs::budget("copy CAS capacity"))?;
        // 预收read/hash与成功返回缓冲容量；storage/native内部临时堆不是RSS沙箱。
        context.budget.visit()?;
        charge(context.budget, content.len, 3, capacity)?;
        let bytes = if let Some(bytes) = context.pending.objects.get(&content.blob) {
            refs::require(
                bytes.len() as u64 == content.len,
                "copy pending source length",
            )?;
            bytes.to_vec()
        } else {
            context.budget.io(content.len)?;
            let metadata = storage.metadata_async(&path).await.map_err(refs::io)?;
            refs::require(
                !metadata.is_directory && metadata.len == content.len,
                "copy CAS exact source length",
            )?;
            storage
                .read_async(&path, &OperationContext::default().with_budget(content.len))
                .await
                .map_err(refs::io)?
        };
        if bytes.capacity() as u64 > capacity {
            return Err(refs::budget("copy CAS returned excess capacity"));
        }
        bytes
    } else {
        storage
            .read_async(
                &path,
                &OperationContext::default().with_budget(64 * 1024 * 1024),
            )
            .await
            .map_err(invalid)?
    };
    if BlobId::for_bytes(&bytes) != content.blob || bytes.len() as u64 != content.len {
        return Err(invalid("copy source object failed integrity validation"));
    }
    Ok(bytes)
}

/// 同一原source闭包的只读descriptor表。所有版本先按owner/原revision核实，
/// Arc副本及from_verified_package的hash pass均在分配之前消费同一原job预算。
fn reference_sources(
    state: &ProjectResourceState,
    selected: &BTreeSet<AssetId>,
    images: &BTreeMap<(AssetId, AssetRevisionId), Vec<u8>>,
    budget: &mut refs::Budget,
) -> Result<crate::ProjectDomainDescriptors, ProjectCommandError> {
    let mut saved = Vec::new();
    let mut author = Vec::new();
    for (&(owner, revision), bytes) in images {
        charge(budget, bytes.len() as u64, 3, bytes.len() as u64)?;
        saved.push(crate::ProjectDomainDescriptor {
            asset: owner,
            revision,
            kind: state.catalog.assets[&owner].kind.clone(),
            hash: BlobId::for_bytes(bytes),
            bytes: Arc::from(bytes.as_slice()),
        });
    }
    for &owner in selected {
        let copy = state
            .working_copies
            .get(&owner)
            .ok_or_else(|| invalid("reference copy requires its complete author source"))?;
        charge(budget, copy.bytes.len() as u64, 3, copy.bytes.len() as u64)?;
        author.push(crate::ProjectDomainAuthorDescriptor {
            project: state.catalog.project_id,
            asset: owner,
            kind: state.catalog.assets[&owner].kind.clone(),
            document_revision: copy.revision,
            saved_revision: state.catalog.assets[&owner].current_revision,
            dirty: copy.dirty,
            hash: BlobId::for_bytes(&copy.bytes),
            bytes: Arc::from(copy.bytes.as_slice()),
        });
    }
    crate::ProjectDomainDescriptors::from_verified_package(state.catalog.project_id, author, saved)
}
