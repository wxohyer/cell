#![allow(dead_code)]
use std::collections::BTreeSet;

use cell_id::{IdGenerator, IdGeneratorExt};
use chrono::Utc;
use db::{
    AssetId, AssetPath, AssetRecord, AssetRevision, AssetRevisionId, BlobId, BlobReference,
    ChangeSetId,
};

use crate::{
    ProjectChange, ProjectChangeSet, ProjectCommand, ProjectCommandError, ProjectDependencyImpact,
    ProjectDomainAdapter, ProjectEntryKind, ProjectEntryRef, ProjectEntrySnapshot,
    ProjectEntryState, ProjectErrorCode, ProjectResourceState, ProjectResourceTombstone,
    ProjectWorkingCopy,
};

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_domain_change_set_with_sources<G: IdGenerator>(
    state: &ProjectResourceState,
    asset: AssetId,
    request: &cell_semantics::SemanticActionRequest,
    label: &str,
    merge_key: Option<String>,
    adapter: &dyn ProjectDomainAdapter,
    principal: &cell_permission::PrincipalContext,
    baseline: Option<Vec<u8>>,
    ids: &mut G,
    descriptors: &crate::ProjectDomainDescriptors,
    context: &crate::ProjectDomainActionContext<'_>,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    prepare_domain_change_set_with_sources_in(
        state,
        asset,
        request,
        label,
        merge_key,
        adapter,
        principal,
        baseline,
        &mut || ids.generate(),
        descriptors,
        context,
        None,
    )
}

/// Reference Full 与原完整 reducer 共用同一校验/ChangeSet 构造，不再尝试 typed no-op。
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_reference_full_change_set(
    state: &ProjectResourceState,
    asset: AssetId,
    request: &cell_semantics::SemanticActionRequest,
    label: &str,
    adapter: &dyn ProjectDomainAdapter,
    principal: &cell_permission::PrincipalContext,
    descriptors: &crate::ProjectDomainDescriptors,
    context: &crate::ProjectDomainActionContext<'_>,
    id: ChangeSetId,
    upper: crate::ProjectDomainFullActionUpperBound,
    reuse_after: Option<&crate::ProjectDocumentBytes>,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    prepare_domain_change_set_with_sources_in(
        state,
        asset,
        request,
        label,
        None,
        adapter,
        principal,
        None,
        &mut || id,
        descriptors,
        context,
        Some((id, upper, reuse_after)),
    )
    .map(|change| {
        change
            .with_project_view_requirement(&state.catalog)
            .with_source_reads(&state.catalog, [asset])
    })
}

#[allow(clippy::too_many_arguments)]
fn prepare_domain_change_set_with_sources_in(
    state: &ProjectResourceState,
    asset: AssetId,
    request: &cell_semantics::SemanticActionRequest,
    label: &str,
    merge_key: Option<String>,
    adapter: &dyn ProjectDomainAdapter,
    principal: &cell_permission::PrincipalContext,
    baseline: Option<Vec<u8>>,
    allocate_id: &mut dyn FnMut() -> ChangeSetId,
    descriptors: &crate::ProjectDomainDescriptors,
    context: &crate::ProjectDomainActionContext<'_>,
    reference_full: Option<(
        ChangeSetId,
        crate::ProjectDomainFullActionUpperBound,
        Option<&crate::ProjectDocumentBytes>,
    )>,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let record = state
        .catalog
        .assets
        .get(&asset)
        .ok_or_else(|| not_found(format!("asset {asset}")))?;
    if !adapter.supports(&record.kind) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            format!(
                "adapter {} does not support {:?}",
                adapter.domain(),
                record.kind
            ),
        ));
    }
    let mut before_copy = match state.working_copies.get(&asset) {
        Some(copy) => copy.clone(),
        None => ProjectWorkingCopy {
            domain: adapter.domain().to_string(),
            revision: 0,
            bytes: match baseline {
                Some(bytes) => bytes.into(),
                None => adapter.create_document(asset)?.into(),
            },
            dirty: false,
        },
    };
    if before_copy.domain == "cell.import" {
        adapter.validate_document(&before_copy.bytes)?;
        before_copy.domain = adapter.domain().to_string();
    }
    if before_copy.domain != adapter.domain().to_string() {
        return Err(invalid(format!(
            "working copy domain {} does not match {}",
            before_copy.domain,
            adapter.domain()
        )));
    }
    if reference_full.is_none()
        && adapter.supports_noop_action(request)
        && merge_key.is_none()
        && state
            .working_copies
            .get(&asset)
            .is_none_or(|copy| copy.domain == before_copy.domain)
        && let Some(schema) = adapter.working_state_schema()
    {
        // Durable commands already have the complete authorized source image.
        // Only an explicitly opted-in action opens a typed proof; legacy
        // adapters retain their original byte/reducer costs and semantics.
        let body = match before_copy.bytes.working_state() {
            Some(body) if body.schema() == schema => Some(body.clone()),
            _ => adapter.open_working_state(asset, &before_copy.bytes)?,
        };
        if let Some(body) = body.filter(|body| body.schema() == schema) {
            validate_domain_reference_list(state, principal, body.referenced_assets())?;
            if adapter.validate_relations(asset, &before_copy.bytes, descriptors)?
                == crate::ProjectDomainRelationCheck::Complete
                && let Some(prepared) =
                    body.prepare_action_with_context(asset, before_copy.revision, request, None)?
                && crate::domain::verified_noop_action(
                    body.as_ref(),
                    asset,
                    before_copy.revision,
                    request,
                    &prepared,
                )?
            {
                return Ok(ProjectChangeSet::from_verified_domain_noop(
                    reference_full.map(|r| r.0).unwrap_or_else(|| allocate_id()),
                    label,
                    &state.catalog,
                    asset,
                )
                .with_source_reads(
                    &state.catalog,
                    body.referenced_assets().iter().map(|r| r.asset),
                ));
            }
        }
    }
    let mut applied = adapter.apply_action_with_context(
        asset,
        &before_copy.bytes,
        before_copy.revision,
        request,
        descriptors,
        context,
    )?;
    adapter.validate_document(&applied.bytes)?;
    let full_root = if let Some((_, upper, reuse_after)) = reference_full {
        let capacity = upper
            .output_bytes
            .checked_mul(2)
            .and_then(|n| n.checked_add(128))
            .ok_or_else(|| invalid("Full output capacity overflow"))?;
        if applied.bytes.len() as u64 > upper.output_bytes
            || applied.bytes.capacity() as u64 > capacity
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "Full reducer output bound",
            ));
        }
        let before_canonical = adapter.canonical_image_bytes(asset, &before_copy.bytes)?;
        let canonical = adapter.canonical_image_bytes(asset, &applied.bytes)?;
        if canonical.len() as u64 > upper.output_bytes || canonical.capacity() as u64 > capacity {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "Full canonical output bound",
            ));
        }
        adapter.validate_document(&canonical)?;
        if canonical != before_canonical
            && (applied.diff.changes.is_empty() || applied.reverse_diff.changes.is_empty())
        {
            return Err(invalid(
                "changed canonical Full body requires complete paired semantic Diff",
            ));
        }
        // 完整字节比较已结束，后续只使用候选正文与已验证根。
        drop(before_canonical);
        let profile = adapter
            .persistence_descriptor()
            .ok_or_else(|| invalid("Full profile missing"))?;
        let root = if let Some(reused) = reuse_after {
            if reused.materialize(profile.max_body_bytes as usize)? != canonical.as_slice() {
                return Err(invalid(
                    "Full recomputed canonical differs from verified cached after",
                ));
            }
            reused
                .working_state()
                .cloned()
                .ok_or_else(|| invalid("Full verified cached after root missing"))?
        } else {
            adapter
                .open_working_state(asset, &canonical)?
                .ok_or_else(|| invalid("Full owning root missing"))?
        };
        if root.schema() != profile.working_schema || !root.referenced_assets().is_empty() {
            return Err(invalid(
                "Full owning root codec or reference profile differs",
            ));
        }
        applied.bytes = canonical;
        Some(root)
    } else {
        None
    };
    let source_reads =
        validate_domain_reference_details(state, principal, adapter, &applied.bytes)?;
    let source_read_pairs = source_reads
        .iter()
        .map(|reference| (reference.asset, reference.pinned_revision))
        .collect::<BTreeSet<_>>();
    let role = format!("domain:{}", adapter.domain());
    let dependency_change = {
        let deps = &state.catalog.dependencies;
        let suffix_start = deps.len().saturating_sub(source_read_pairs.len());
        let has_matching_prefix = deps[..suffix_start]
            .iter()
            .any(|edge| edge.source == asset && edge.role == role);
        let matches_suffix = !has_matching_prefix
            && deps[suffix_start..].len() == source_read_pairs.len()
            && deps[suffix_start..]
                .iter()
                .zip(source_read_pairs.iter())
                .all(|(edge, (target, pinned_revision))| {
                    edge.source == asset
                        && edge.role == role
                        && edge.target == *target
                        && edge.pinned_revision == *pinned_revision
                });
        if matches_suffix {
            None
        } else {
            let before_dependencies = deps.clone();
            let mut after_dependencies = Vec::with_capacity(deps.len() + source_read_pairs.len());
            after_dependencies.extend(
                deps.iter()
                    .filter(|edge| !(edge.source == asset && edge.role == role))
                    .cloned(),
            );
            after_dependencies.extend(source_read_pairs.iter().map(|(target, pinned_revision)| {
                db::DependencyEdge {
                    source: asset,
                    target: *target,
                    pinned_revision: *pinned_revision,
                    role: role.clone(),
                }
            }));
            (before_dependencies != after_dependencies)
                .then_some((before_dependencies, after_dependencies))
        }
    };
    if reference_full.is_some() && (dependency_change.is_some() || !source_reads.is_empty()) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "Full first profile cannot change or introduce dependencies",
        ));
    }
    // The existing byte reducer has already checked the exact target, action,
    // source permissions and candidate document. Only explicit domain opt-in and
    // complete identical author bytes can prove no change; empty Diff alone cannot.
    if adapter.supports_byte_noop_action(request)
        && merge_key.is_none()
        && state
            .working_copies
            .get(&asset)
            .is_none_or(|copy| copy.domain == before_copy.domain)
        && applied.bytes.as_slice() == before_copy.bytes.as_ref().as_slice()
        && applied.diff.changes.is_empty()
        && applied.reverse_diff.changes.is_empty()
        && dependency_change.is_none()
        && adapter.validate_relations(asset, &applied.bytes, descriptors)?
            == crate::ProjectDomainRelationCheck::Complete
    {
        return Ok(ProjectChangeSet::from_verified_domain_noop(
            reference_full.map(|r| r.0).unwrap_or_else(|| allocate_id()),
            label,
            &state.catalog,
            asset,
        )
        .with_source_reads(
            &state.catalog,
            source_reads.into_iter().map(|reference| reference.asset),
        ));
    }
    let next_revision = before_copy
        .revision
        .checked_add(1)
        .ok_or_else(|| invalid("working copy revision overflow"))?;
    let after_copy = ProjectWorkingCopy {
        domain: before_copy.domain.clone(),
        revision: next_revision,
        bytes: if let Some(reused) = reference_full.and_then(|value| value.2) {
            // 冷重放已逐字验证复用根，临时重算正文不进入历史所有权。
            drop(applied.bytes);
            reused.clone()
        } else if let Some(root) = full_root {
            crate::ProjectDocumentBytes::with_baseline(root, applied.bytes)
        } else {
            applied.bytes.into()
        },
        dirty: true,
    };
    let before_working_copy = state.working_copies.get(&asset).cloned();
    let forward = vec![
        ProjectChange::Semantic {
            asset,
            diff: applied.diff.clone(),
            before_author_revision: Some(before_copy.revision),
            after_author_revision: Some(next_revision),
        },
        ProjectChange::WorkingCopyChanged { asset, dirty: true },
    ];
    let reverse = vec![
        ProjectChange::Semantic {
            asset,
            diff: applied.reverse_diff,
            before_author_revision: Some(next_revision),
            after_author_revision: Some(before_copy.revision),
        },
        ProjectChange::WorkingCopyChanged {
            asset,
            dirty: before_copy.dirty,
        },
    ];
    Ok(ProjectChangeSet::from_domain_edit(
        reference_full.map(|r| r.0).unwrap_or_else(|| allocate_id()),
        label,
        merge_key,
        &state.catalog,
        asset,
        before_working_copy,
        before_copy,
        after_copy,
        dependency_change,
        forward,
        reverse,
        "project.domain.edit",
        ProjectDependencyImpact {
            affected_assets: vec![asset],
            blocking_dependents: Vec::new(),
        },
    )
    .with_source_reads(
        &state.catalog,
        source_reads.into_iter().map(|reference| reference.asset),
    ))
}

pub(crate) fn prepare_commit_working_copy<G: IdGenerator>(
    state: &ProjectResourceState,
    asset: AssetId,
    label: &str,
    adapter: &dyn ProjectDomainAdapter,
    author: cell_permission::PrincipalId,
    ids: &mut G,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let before = state
        .working_copies
        .get(&asset)
        .cloned()
        .ok_or_else(|| not_found(format!("working copy {asset}")))?;
    let kind = &state.catalog.assets[&asset].kind;
    let content_ref = BlobReference {
        role: "content".into(),
        blob: BlobId::for_bytes(&before.bytes),
        len: before.bytes.len() as u64,
    };
    let next_blobs = match state.catalog.current_revision(asset) {
        Some(revision)
            if adapter.supports_preserved_blob_commit(kind)
                && revision.blobs.iter().any(|b| b.role != "content") =>
        {
            let mut blobs = Vec::with_capacity(revision.blobs.len().max(1));
            blobs.push(content_ref);
            blobs.extend(
                revision
                    .blobs
                    .iter()
                    .filter(|b| b.role != "content")
                    .cloned(),
            );
            adapter.validate_resolved_import_manifest(kind, &before.bytes, &blobs)?;
            blobs
        }
        Some(revision) => {
            require_content_only_revision(revision)?;
            adapter.validate_content_only_commit(kind, &before.bytes)?;
            vec![content_ref]
        }
        None => {
            adapter.validate_content_only_commit(kind, &before.bytes)?;
            vec![content_ref]
        }
    };
    if !before.dirty {
        return Err(invalid("working copy is already clean"));
    }
    let mut after = state.clone();
    let before_revision = after.catalog.assets[&asset].current_revision;
    let revision_id = ids.generate::<AssetRevisionId>();
    after.catalog.revisions.insert(
        revision_id,
        AssetRevision {
            id: revision_id,
            asset_id: asset,
            parent: before_revision,
            author,
            created_at: Utc::now(),
            message: label.to_owned(),
            blobs: next_blobs,
        },
    );
    after
        .catalog
        .assets
        .get_mut(&asset)
        .expect("working copy asset was validated")
        .current_revision = Some(revision_id);
    after.catalog.updated_at = Utc::now();
    after
        .working_copies
        .get_mut(&asset)
        .expect("working copy was validated")
        .dirty = false;
    Ok(ProjectChangeSet::from_states(
        ids.generate::<ChangeSetId>(),
        label,
        None,
        state,
        &after,
        vec![
            ProjectChange::AssetRevisionChanged {
                asset,
                before: before_revision,
                after: Some(revision_id),
            },
            ProjectChange::WorkingCopyChanged {
                asset,
                dirty: false,
            },
        ],
        vec![
            ProjectChange::AssetRevisionChanged {
                asset,
                before: Some(revision_id),
                after: before_revision,
            },
            ProjectChange::WorkingCopyChanged { asset, dirty: true },
        ],
        "project.domain.commit",
        ProjectDependencyImpact {
            affected_assets: vec![asset],
            blocking_dependents: Vec::new(),
        },
    ))
}

pub(crate) struct ProjectCreateFolderCandidate {
    pub state: ProjectResourceState,
    pub forward: Vec<ProjectChange>,
    pub reverse: Vec<ProjectChange>,
}

/// 唯一CreateFolder候选，不读时钟；旧wrapper保其统一timestamp策略。
pub(crate) fn prepare_create_folder_candidate(
    state: &ProjectResourceState,
    parent: &ProjectEntryRef,
    name: &str,
) -> Result<ProjectCreateFolderCandidate, ProjectCommandError> {
    let path = child_path(state, parent, name)?;
    if !state.path_is_available(&path) {
        return Err(path_conflict(&path));
    }
    let mut after = state.clone();
    after.folders.insert(path.clone());
    after.validate().map_err(operation_error)?;
    let entry = folder_snapshot(after.catalog.project_id, path);
    Ok(ProjectCreateFolderCandidate {
        state: after,
        forward: vec![ProjectChange::EntryCreated {
            entry: Box::new(entry.clone()),
        }],
        reverse: vec![ProjectChange::EntryRemoved { target: entry.key }],
    })
}

pub(crate) struct ProjectResourcePathCandidate {
    pub state: ProjectResourceState,
    pub forward: Vec<ProjectChange>,
    pub reverse: Vec<ProjectChange>,
    pub affected: BTreeSet<AssetId>,
}

/// 原Rename/Move共用候选；时钟只属于旧资源wrapper，不参与reference重放。
pub(crate) fn prepare_resource_path_candidate(
    state: &ProjectResourceState,
    command: &ProjectCommand,
) -> Result<ProjectResourcePathCandidate, ProjectCommandError> {
    // Validate cheap command invariants before cloning the full project state.
    match command {
        ProjectCommand::RenameEntry { name, .. } => validate_name(name)?,
        ProjectCommand::MoveEntries { targets, .. } | ProjectCommand::DeleteEntries { targets } => {
            validate_target_batch(targets)?
        }
        _ => {}
    }
    let mut after = state.clone();
    let mut forward = Vec::new();
    let mut reverse = Vec::new();
    let mut affected = BTreeSet::new();
    match command {
        ProjectCommand::RenameEntry { target, name } => {
            match target {
                ProjectEntryRef::Asset { id } => {
                    let asset = after
                        .catalog
                        .assets
                        .get(id)
                        .cloned()
                        .ok_or_else(|| not_found(format!("asset {id}")))?;
                    let parent = parent_path(asset.path.as_str());
                    let path = join_optional(parent, name)?;
                    ensure_available_except(&after, &path, Some(*id), None)?;
                    let mut renamed = asset.clone();
                    renamed.path = path;
                    renamed.display_name = name.clone();
                    after.catalog.assets.insert(*id, renamed);
                    affected.insert(*id);
                    forward.push(ProjectChange::EntryRenamed {
                        target: target.clone(),
                        before: asset.display_name.clone(),
                        after: name.clone(),
                    });
                    reverse.push(ProjectChange::EntryRenamed {
                        target: target.clone(),
                        before: name.clone(),
                        after: asset.display_name,
                    });
                }
                ProjectEntryRef::Folder { path } => {
                    if !after.folder_exists(path) {
                        return Err(not_found(format!("folder {}", path.as_str())));
                    }
                    let parent = parent_path(path.as_str());
                    let renamed = join_optional(parent, name)?;
                    ensure_available_except(&after, &renamed, None, Some(path))?;
                    if renamed == *path {
                        return Ok(ProjectResourcePathCandidate {
                            state: after,
                            forward,
                            reverse,
                            affected,
                        });
                    }
                    rewrite_folder_prefix(&mut after, path, &renamed, &mut affected)?;
                    forward.push(ProjectChange::EntryRenamed {
                        target: target.clone(),
                        before: leaf_name(path.as_str()).to_owned(),
                        after: name.clone(),
                    });
                    reverse.push(ProjectChange::EntryRenamed {
                        target: ProjectEntryRef::Folder {
                            path: renamed.clone(),
                        },
                        before: name.clone(),
                        after: leaf_name(path.as_str()).to_owned(),
                    });
                }
                ProjectEntryRef::Project { .. } => {
                    return Err(invalid(
                        "project root cannot be renamed by a resource command",
                    ));
                }
            }
            "project.resource.rename"
        }
        ProjectCommand::MoveEntries {
            targets,
            destination,
        } => {
            validate_target_batch(targets)?;
            let destination_path = destination_folder(&after, destination)?;
            for target in targets {
                match target {
                    ProjectEntryRef::Asset { id } => {
                        let asset = after
                            .catalog
                            .assets
                            .get(id)
                            .cloned()
                            .ok_or_else(|| not_found(format!("asset {id}")))?;
                        let path = join_optional(
                            destination_path.as_deref(),
                            leaf_name(asset.path.as_str()),
                        )?;
                        ensure_available_except(&after, &path, Some(*id), None)?;
                        let before_parent =
                            entry_parent(after.catalog.project_id, asset.path.as_str());
                        let mut moved = asset;
                        moved.path = path;
                        after.catalog.assets.insert(*id, moved);
                        affected.insert(*id);
                        forward.push(ProjectChange::EntryMoved {
                            target: target.clone(),
                            before_parent: Some(before_parent.clone()),
                            after_parent: Some(destination.clone()),
                        });
                        reverse.push(ProjectChange::EntryMoved {
                            target: target.clone(),
                            before_parent: Some(destination.clone()),
                            after_parent: Some(before_parent),
                        });
                    }
                    ProjectEntryRef::Folder { path } => {
                        if !after.folder_exists(path) {
                            return Err(not_found(format!("folder {}", path.as_str())));
                        }
                        if destination_path.as_deref().is_some_and(|destination| {
                            destination == path.as_str()
                                || destination.starts_with(&format!("{}/", path.as_str()))
                        }) {
                            return Err(invalid("folder cannot be moved into itself"));
                        }
                        let moved =
                            join_optional(destination_path.as_deref(), leaf_name(path.as_str()))?;
                        ensure_available_except(&after, &moved, None, Some(path))?;
                        if moved == *path {
                            continue;
                        }
                        let before_parent = entry_parent(after.catalog.project_id, path.as_str());
                        rewrite_folder_prefix(&mut after, path, &moved, &mut affected)?;
                        forward.push(ProjectChange::EntryMoved {
                            target: target.clone(),
                            before_parent: Some(before_parent.clone()),
                            after_parent: Some(destination.clone()),
                        });
                        reverse.push(ProjectChange::EntryMoved {
                            target: ProjectEntryRef::Folder { path: moved },
                            before_parent: Some(destination.clone()),
                            after_parent: Some(before_parent),
                        });
                    }
                    ProjectEntryRef::Project { .. } => {
                        return Err(invalid("project root cannot be moved"));
                    }
                }
            }
            "project.resource.move"
        }
        _ => {
            return Err(invalid(
                "path candidate requires RenameEntry or MoveEntries",
            ));
        }
    };
    after.validate().map_err(operation_error)?;
    Ok(ProjectResourcePathCandidate {
        state: after,
        forward,
        reverse,
        affected,
    })
}

/// 原Delete/Restore唯一纯候选；Catalog与资产时钟仍由旧wrapper管理。
pub(crate) fn prepare_resource_lifecycle_candidate(
    state: &ProjectResourceState,
    command: &ProjectCommand,
) -> Result<ProjectResourcePathCandidate, ProjectCommandError> {
    let mut after = state.clone();
    let mut forward = Vec::new();
    let mut reverse = Vec::new();
    let mut affected = BTreeSet::new();
    let mut blockers = BTreeSet::new();
    match command {
        ProjectCommand::DeleteEntries { targets } => {
            validate_target_batch(targets)?;
            let mut tombstones = Vec::with_capacity(targets.len());
            for target in targets {
                if after.tombstone(target).is_some() {
                    return Err(invalid(format!("target {target:?} is already deleted")));
                }
                let tombstone = collect_tombstone(&after, target)?;
                tombstones.push(tombstone);
            }
            let mut selected_assets = BTreeSet::new();
            let mut selected_folders = BTreeSet::new();
            for tombstone in &tombstones {
                if tombstone
                    .assets
                    .iter()
                    .any(|asset| !selected_assets.insert(*asset))
                    || tombstone
                        .folders
                        .iter()
                        .any(|folder| !selected_folders.insert(folder.clone()))
                {
                    return Err(invalid(
                        "overlapping entries cannot be deleted in one command",
                    ));
                }
            }
            let deleted_ids = tombstones
                .iter()
                .flat_map(|tombstone| tombstone.assets.iter().copied())
                .collect::<BTreeSet<_>>();
            for dependency in &after.catalog.dependencies {
                if deleted_ids.contains(&dependency.target)
                    && !deleted_ids.contains(&dependency.source)
                    && after.catalog.assets.contains_key(&dependency.source)
                {
                    blockers.insert(dependency.source);
                }
            }
            if !blockers.is_empty() {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    format!(
                        "delete would break dependencies from {} active assets",
                        blockers.len()
                    ),
                ));
            }
            after
                .catalog
                .dependencies
                .retain(|edge| !deleted_ids.contains(&edge.source));
            affected.extend(deleted_ids);
            for tombstone in tombstones {
                for asset in &tombstone.assets {
                    let record = after
                        .catalog
                        .assets
                        .remove(asset)
                        .ok_or_else(|| not_found(format!("asset {asset}")))?;
                    after.catalog.retired_assets.insert(*asset, record);
                }
                for folder in &tombstone.folders {
                    after.folders.remove(folder);
                }
                for role in tombstone.entrypoints.keys() {
                    after.entrypoints.remove(role);
                }
                for asset in tombstone.working_copies.keys() {
                    after.working_copies.remove(asset);
                }
                after.tombstones.push(tombstone.clone());
                forward.push(ProjectChange::EntryRemoved {
                    target: tombstone.target.clone(),
                });
                for entry in tombstone_entries(&after.catalog, &tombstone)? {
                    reverse.push(ProjectChange::EntryCreated {
                        entry: Box::new(entry),
                    });
                }
            }
            after
                .tombstones
                .sort_by(|left, right| left.target.cmp(&right.target));
            "project.resource.delete"
        }
        ProjectCommand::RestoreEntries { targets } => {
            validate_target_batch(targets)?;
            for target in targets {
                let tombstone = after
                    .tombstone(target)
                    .cloned()
                    .ok_or_else(|| not_found(format!("tombstone for {target:?}")))?;
                for folder in &tombstone.folders {
                    if !after.path_is_available(folder) {
                        return Err(path_conflict(folder));
                    }
                }
                for id in &tombstone.assets {
                    let asset = after
                        .catalog
                        .retired_assets
                        .get(id)
                        .ok_or_else(|| not_found(format!("retired asset {id}")))?;
                    if !after.path_is_available(&asset.path)
                        || after.catalog.assets.contains_key(&asset.id)
                    {
                        return Err(path_conflict(&asset.path));
                    }
                }
                for (role, asset) in &tombstone.entrypoints {
                    if after.entrypoints.contains_key(role) {
                        return Err(invalid(format!(
                            "entrypoint role {role} is already assigned"
                        )));
                    }
                    after.entrypoints.insert(role.clone(), *asset);
                }
                for (asset, copy) in &tombstone.working_copies {
                    after.working_copies.insert(*asset, copy.clone());
                }
                for folder in &tombstone.folders {
                    after.folders.insert(folder.clone());
                }
                for id in &tombstone.assets {
                    let asset = after
                        .catalog
                        .retired_assets
                        .remove(id)
                        .ok_or_else(|| not_found(format!("retired asset {id}")))?;
                    after.catalog.assets.insert(*id, asset);
                    affected.insert(*id);
                }
                after
                    .catalog
                    .dependencies
                    .extend(tombstone.dependencies.iter().cloned());
                after
                    .tombstones
                    .retain(|candidate| &candidate.target != target);
                for entry in tombstone_entries(&after.catalog, &tombstone)? {
                    forward.push(ProjectChange::EntryCreated {
                        entry: Box::new(entry),
                    });
                }
                reverse.push(ProjectChange::EntryRemoved {
                    target: target.clone(),
                });
            }
            "project.resource.restore"
        }
        _ => {
            return Err(invalid(
                "lifecycle candidate requires DeleteEntries or RestoreEntries",
            ));
        }
    };
    after.validate().map_err(operation_error)?;
    Ok(ProjectResourcePathCandidate {
        state: after,
        forward,
        reverse,
        affected,
    })
}

pub(crate) fn prepare_resource_change_set<G: IdGenerator>(
    state: &ProjectResourceState,
    command: &ProjectCommand,
    label: &str,
    merge_key: Option<String>,
    principal: cell_permission::PrincipalId,
    ids: &mut G,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let mut after = state.clone();
    let mut forward = Vec::new();
    let mut reverse = Vec::new();
    let mut affected = BTreeSet::new();
    let blockers = BTreeSet::new();
    let capability = match command {
        ProjectCommand::ImportDocumentResources { .. } => {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "resolved document resource import requires a document session",
            ));
        }
        ProjectCommand::CreateFolder { parent, name } => {
            let candidate = prepare_create_folder_candidate(state, parent, name)?;
            after = candidate.state;
            forward = candidate.forward;
            reverse = candidate.reverse;
            "project.resource.create"
        }
        ProjectCommand::ExtractDomainArtifact { .. } => {
            return Err(invalid(
                "domain extraction must use the domain preparation path",
            ));
        }
        ProjectCommand::CreateAsset { parent, name, kind } => {
            let path = child_path(&after, parent, name)?;
            if !after.path_is_available(&path) {
                return Err(path_conflict(&path));
            }
            let id = ids.generate::<AssetId>();
            let now = Utc::now();
            let asset = AssetRecord {
                id,
                kind: kind.clone(),
                path,
                display_name: name.clone(),
                tags: BTreeSet::new(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            };
            let entry = asset_snapshot(after.catalog.project_id, &asset);
            after.catalog.assets.insert(id, asset);
            affected.insert(id);
            forward.push(ProjectChange::EntryCreated {
                entry: Box::new(entry.clone()),
            });
            reverse.push(ProjectChange::EntryRemoved { target: entry.key });
            "project.resource.create"
        }
        ProjectCommand::RenameEntry { .. } | ProjectCommand::MoveEntries { .. } => {
            let candidate = prepare_resource_path_candidate(state, command)?;
            after = candidate.state;
            forward = candidate.forward;
            reverse = candidate.reverse;
            affected = candidate.affected;
            // 保留旧wrapper的资产与Catalog时间策略；纯候选本身不读时钟。
            for id in &affected {
                after
                    .catalog
                    .assets
                    .get_mut(id)
                    .expect("validated path asset")
                    .updated_at = Utc::now();
            }
            if matches!(command, ProjectCommand::RenameEntry { .. }) {
                "project.resource.rename"
            } else {
                "project.resource.move"
            }
        }
        ProjectCommand::DuplicateAssets {
            assets,
            destination,
        } => {
            if assets.is_empty() {
                return Err(invalid("at least one asset is required"));
            }
            let destination_path = destination_folder(&after, destination)?;
            let mut unique = BTreeSet::new();
            for id in assets {
                if after.working_copies.get(id).is_some_and(|copy| copy.dirty) {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "copying unsaved content requires a registered document adapter",
                    ));
                }
                if !unique.insert(*id) {
                    return Err(invalid("duplicate asset selection"));
                }
                let source = after
                    .catalog
                    .assets
                    .get(id)
                    .cloned()
                    .ok_or_else(|| not_found(format!("asset {id}")))?;
                if after
                    .working_copies
                    .get(id)
                    .is_some_and(|copy| copy.domain != "cell.import")
                {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "domain copy requires persistent identity remapping",
                    ));
                }
                let path = next_copy_path(&after, destination_path.as_deref(), &source.path)?;
                let new_id = ids.generate::<AssetId>();
                let now = Utc::now();
                let mut duplicate = source;
                if let Some(revision_id) = duplicate.current_revision {
                    let mut revision = after
                        .catalog
                        .revisions
                        .get(&revision_id)
                        .cloned()
                        .ok_or_else(|| not_found(format!("revision {revision_id}")))?;
                    revision.id = ids.generate();
                    revision.asset_id = new_id;
                    revision.parent = None;
                    revision.author = principal;
                    revision.created_at = now;
                    revision.message = format!("Copy of asset {id}");
                    duplicate.current_revision = Some(revision.id);
                    after.catalog.revisions.insert(revision.id, revision);
                }
                if let Some(copy) = after.working_copies.get(id).cloned() {
                    after.working_copies.insert(new_id, copy);
                }
                duplicate.id = new_id;
                duplicate.path = path;
                duplicate.display_name = leaf_name(duplicate.path.as_str()).to_owned();
                duplicate.created_at = now;
                duplicate.updated_at = now;
                let entry = asset_snapshot(after.catalog.project_id, &duplicate);
                after.catalog.assets.insert(new_id, duplicate);
                affected.insert(new_id);
                forward.push(ProjectChange::EntryCreated {
                    entry: Box::new(entry.clone()),
                });
                reverse.push(ProjectChange::EntryRemoved { target: entry.key });
            }
            "project.resource.duplicate"
        }
        ProjectCommand::DeleteEntries { .. } | ProjectCommand::RestoreEntries { .. } => {
            let candidate = prepare_resource_lifecycle_candidate(state, command)?;
            after = candidate.state;
            forward = candidate.forward;
            reverse = candidate.reverse;
            affected = candidate.affected;
            if matches!(command, ProjectCommand::DeleteEntries { .. }) {
                "project.resource.delete"
            } else {
                "project.resource.restore"
            }
        }
        ProjectCommand::SetEntrypoint { role, asset } => {
            validate_entrypoint_role(role)?;
            if let Some(asset) = asset
                && !after.catalog.assets.contains_key(asset)
            {
                return Err(not_found(format!("asset {asset}")));
            }
            let before = after.entrypoints.get(role).copied();
            if before == *asset {
                return Err(invalid("entrypoint is already set to that asset"));
            }
            match asset {
                Some(asset) => {
                    after.entrypoints.insert(role.clone(), *asset);
                    affected.insert(*asset);
                }
                None => {
                    after.entrypoints.remove(role);
                }
            }
            forward.push(ProjectChange::EntrypointChanged {
                role: role.clone(),
                before,
                after: *asset,
            });
            reverse.push(ProjectChange::EntrypointChanged {
                role: role.clone(),
                before: *asset,
                after: before,
            });
            "project.resource.set_entrypoint"
        }
        ProjectCommand::ImportFiles { destination, files } => {
            if files.is_empty() {
                return Err(invalid("at least one import file is required"));
            }
            let destination_path = destination_folder(&after, destination)?;
            for file in files {
                validate_name(&file.name)?;
                validate_svg_source(&file.name, &file.bytes)?;
                let path = join_optional(destination_path.as_deref(), &file.name)?;
                if !after.path_is_available(&path) {
                    return Err(path_conflict(&path));
                }
                let id = ids.generate::<AssetId>();
                let revision_id = ids.generate::<AssetRevisionId>();
                let blob = BlobId::for_bytes(&file.bytes);
                let now = Utc::now();
                let asset = AssetRecord {
                    id,
                    kind: imported_kind(&file.name),
                    path,
                    display_name: file.name.clone(),
                    tags: BTreeSet::new(),
                    current_revision: Some(revision_id),
                    created_at: now,
                    updated_at: now,
                };
                let entry = asset_snapshot(after.catalog.project_id, &asset);
                after.catalog.assets.insert(id, asset);
                after.catalog.revisions.insert(
                    revision_id,
                    AssetRevision {
                        id: revision_id,
                        asset_id: id,
                        parent: None,
                        author: principal,
                        created_at: now,
                        message: "Import file".into(),
                        blobs: vec![BlobReference {
                            role: "content".into(),
                            blob,
                            len: file.bytes.len() as u64,
                        }],
                    },
                );
                after.working_copies.insert(
                    id,
                    ProjectWorkingCopy {
                        domain: "cell.import".into(),
                        revision: 0,
                        bytes: file.bytes.clone().into(),
                        dirty: false,
                    },
                );
                affected.insert(id);
                forward.push(ProjectChange::EntryCreated {
                    entry: Box::new(entry.clone()),
                });
                forward.push(ProjectChange::AssetRevisionChanged {
                    asset: id,
                    before: None,
                    after: Some(revision_id),
                });
                reverse.push(ProjectChange::AssetRevisionChanged {
                    asset: id,
                    before: Some(revision_id),
                    after: None,
                });
                reverse.push(ProjectChange::EntryRemoved { target: entry.key });
            }
            "project.resource.import"
        }
        _ => {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "command is not a reversible resource metadata operation",
            ));
        }
    };

    after.catalog.updated_at = Utc::now();
    after.validate().map_err(operation_error)?;
    let impact = ProjectDependencyImpact {
        affected_assets: affected.into_iter().collect(),
        blocking_dependents: blockers.into_iter().collect(),
    };
    Ok(ProjectChangeSet::from_states(
        ids.generate::<ChangeSetId>(),
        label,
        merge_key,
        state,
        &after,
        forward,
        reverse,
        capability,
        impact,
    ))
}

fn collect_tombstone(
    state: &ProjectResourceState,
    target: &ProjectEntryRef,
) -> Result<ProjectResourceTombstone, ProjectCommandError> {
    let (folders, assets) = match target {
        ProjectEntryRef::Asset { id } => (
            Vec::new(),
            vec![
                state
                    .catalog
                    .assets
                    .get(id)
                    .cloned()
                    .ok_or_else(|| not_found(format!("asset {id}")))?,
            ],
        ),
        ProjectEntryRef::Folder { path } => {
            if !state.folder_exists(path) {
                return Err(not_found(format!("folder {}", path.as_str())));
            }
            let prefix = format!("{}/", path.as_str());
            let folders = state
                .folders
                .iter()
                .filter(|candidate| {
                    candidate.as_str() == path.as_str() || candidate.as_str().starts_with(&prefix)
                })
                .cloned()
                .collect::<Vec<_>>();
            let assets = state
                .catalog
                .assets
                .values()
                .filter(|asset| asset.path.as_str().starts_with(&prefix))
                .cloned()
                .collect::<Vec<_>>();
            (folders, assets)
        }
        ProjectEntryRef::Project { .. } => {
            return Err(invalid("project root cannot be deleted"));
        }
    };
    let ids = assets.iter().map(|asset| asset.id).collect::<BTreeSet<_>>();
    let entrypoints = state
        .entrypoints
        .iter()
        .filter(|(_, asset)| ids.contains(asset))
        .map(|(role, asset)| (role.clone(), *asset))
        .collect();
    let working_copies = ids
        .iter()
        .filter_map(|asset| {
            state
                .working_copies
                .get(asset)
                .cloned()
                .map(|copy| (*asset, copy))
        })
        .collect();
    Ok(ProjectResourceTombstone {
        target: target.clone(),
        folders,
        dependencies: state
            .catalog
            .dependencies
            .iter()
            .filter(|edge| ids.contains(&edge.source))
            .cloned()
            .collect(),
        assets: assets.iter().map(|asset| asset.id).collect(),
        entrypoints,
        working_copies,
    })
}

fn rewrite_folder_prefix(
    state: &mut ProjectResourceState,
    before: &AssetPath,
    after: &AssetPath,
    affected: &mut BTreeSet<AssetId>,
) -> Result<(), ProjectCommandError> {
    let prefix = format!("{}/", before.as_str());
    let moving_folders = state
        .folders
        .iter()
        .filter(|path| path.as_str() == before.as_str() || path.as_str().starts_with(&prefix))
        .cloned()
        .collect::<BTreeSet<_>>();
    let is_outside_folder =
        |path: &AssetPath| state.folders.contains(path) && !moving_folders.contains(path);
    let mut rewritten_folders = Vec::with_capacity(moving_folders.len());
    for folder in &moving_folders {
        let suffix = folder
            .as_str()
            .strip_prefix(before.as_str())
            .ok_or_else(|| invalid("folder path missing expected prefix"))?;
        let rewritten =
            AssetPath::new(format!("{}{}", after.as_str(), suffix)).map_err(operation_error)?;
        if is_outside_folder(&rewritten) {
            return Err(path_conflict(&rewritten));
        }
        rewritten_folders.push(rewritten);
    }
    let mut outside_asset_paths = BTreeSet::new();
    let mut rewritten_assets = Vec::new();
    for asset in state.catalog.assets.values() {
        if let Some(suffix) = asset.path.as_str().strip_prefix(&prefix) {
            let rewritten = AssetPath::new(format!("{}/{}", after.as_str(), suffix))
                .map_err(operation_error)?;
            if is_outside_folder(&rewritten) {
                return Err(path_conflict(&rewritten));
            }
            rewritten_assets.push((asset.id, rewritten));
        } else {
            outside_asset_paths.insert(&asset.path);
        }
    }
    for (_, rewritten) in &rewritten_assets {
        if outside_asset_paths.contains(rewritten) {
            return Err(path_conflict(rewritten));
        }
    }
    for folder in &moving_folders {
        state.folders.remove(folder);
    }
    for folder in rewritten_folders {
        state.folders.insert(folder);
    }
    for (id, rewritten) in rewritten_assets {
        if let Some(asset) = state.catalog.assets.get_mut(&id) {
            asset.path = rewritten;
            affected.insert(id);
        }
    }
    Ok(())
}

pub(crate) fn child_path(
    state: &ProjectResourceState,
    parent: &ProjectEntryRef,
    name: &str,
) -> Result<AssetPath, ProjectCommandError> {
    validate_name(name)?;
    let parent = destination_folder(state, parent)?;
    join_optional(parent.as_deref(), name)
}

pub(crate) fn destination_folder(
    state: &ProjectResourceState,
    target: &ProjectEntryRef,
) -> Result<Option<String>, ProjectCommandError> {
    match target {
        ProjectEntryRef::Project { id } if *id == state.catalog.project_id => Ok(None),
        ProjectEntryRef::Folder { path } if state.folder_exists(path) => {
            Ok(Some(path.as_str().to_owned()))
        }
        ProjectEntryRef::Project { .. } => Err(not_found("project root")),
        ProjectEntryRef::Folder { path } => Err(not_found(format!("folder {}", path.as_str()))),
        ProjectEntryRef::Asset { .. } => Err(invalid("destination must be a folder or project")),
    }
}

pub(crate) fn validate_target_batch(
    targets: &[ProjectEntryRef],
) -> Result<(), ProjectCommandError> {
    if targets.is_empty() {
        return Err(invalid("at least one target is required"));
    }
    let unique = targets.iter().cloned().collect::<BTreeSet<_>>();
    if unique.len() != targets.len() {
        return Err(invalid("duplicate target selection"));
    }
    let folders = targets
        .iter()
        .filter_map(|target| match target {
            ProjectEntryRef::Folder { path } => Some(path.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    if folders.iter().enumerate().any(|(index, left)| {
        folders.iter().skip(index + 1).any(|right| {
            left.starts_with(&format!("{right}/")) || right.starts_with(&format!("{left}/"))
        })
    }) {
        return Err(invalid("nested folders cannot be selected in one command"));
    }
    Ok(())
}

fn ensure_available_except(
    state: &ProjectResourceState,
    path: &AssetPath,
    asset: Option<AssetId>,
    folder: Option<&AssetPath>,
) -> Result<(), ProjectCommandError> {
    if state
        .catalog
        .asset_by_path(path)
        .is_some_and(|existing| Some(existing.id) != asset)
        || (state.folder_exists(path) && folder != Some(path))
    {
        Err(path_conflict(path))
    } else {
        Ok(())
    }
}

pub(crate) fn next_copy_path(
    state: &ProjectResourceState,
    destination: Option<&str>,
    source: &AssetPath,
) -> Result<AssetPath, ProjectCommandError> {
    next_available_copy_path(destination, source, |candidate| {
        state.path_is_available(candidate)
    })
}

pub(crate) fn next_available_copy_path(
    destination: Option<&str>,
    source: &AssetPath,
    available: impl Fn(&AssetPath) -> bool,
) -> Result<AssetPath, ProjectCommandError> {
    let leaf = leaf_name(source.as_str());
    let (stem, extension) = leaf
        .rsplit_once('.')
        .map_or((leaf, ""), |(stem, extension)| (stem, extension));
    for index in 1..=10_000 {
        let suffix = if index == 1 {
            " Copy".to_owned()
        } else {
            format!(" Copy {index}")
        };
        let leaf = if extension.is_empty() {
            format!("{stem}{suffix}")
        } else {
            format!("{stem}{suffix}.{extension}")
        };
        let candidate = join_optional(destination, &leaf)?;
        if available(&candidate) {
            return Ok(candidate);
        }
    }
    Err(invalid("could not allocate a duplicate asset name"))
}

pub(crate) fn import_requires_adapter(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        matches!(
            extension.to_ascii_lowercase().as_str(),
            "cellmodel"
                | "cellmaterial"
                | "celltexture"
                | "cellimport"
                | "cellrenderrecipe"
                | "blueprint_library"
        )
    })
}

/// A generic image remains raw original content. SVG is qualified before a
/// Project Command can publish its candidate, including content replacement.
pub(crate) fn validate_svg_source(name: &str, bytes: &[u8]) -> Result<(), ProjectCommandError> {
    use cell_graphics::svg::{MAX_SOURCE_BYTES, SvgDocument, SvgError, has_svg_extension};
    if !has_svg_extension(name) {
        return Ok(());
    }
    SvgDocument::parse(bytes, SvgDocument::normalization_cost(MAX_SOURCE_BYTES))
        .map(|_| ())
        .map_err(|error| {
            let code = match &error {
                SvgError::Budget(_) => ProjectErrorCode::BudgetExceeded,
                SvgError::Unsupported(_) => ProjectErrorCode::Unsupported,
                SvgError::Invalid(_) => ProjectErrorCode::InvalidRequest,
            };
            ProjectCommandError::new(code, format!("{name}: {error}"))
        })
}

pub(crate) fn imported_kind(name: &str) -> db::AssetKind {
    match name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("bp") => db::AssetKind::Blueprint,
        Some("blueprint_library") => db::AssetKind::Custom("blueprint_library".into()),
        Some("scene") => db::AssetKind::Scene,
        Some("prefab") => db::AssetKind::Prefab,
        Some("fx" | "celleffect") => db::AssetKind::Effect,
        Some("eui") => db::AssetKind::Custom("ui".into()),
        Some("cellimport") => db::AssetKind::Custom("cell.import_record".into()),
        Some("cellrenderrecipe") => db::AssetKind::Custom("cell.render_recipe".into()),
        Some("material" | "cellmaterial") => db::AssetKind::Material,
        // Source image files stay generic Image assets. `Texture` is reserved for Cell's
        // authored texture format and its renderer-specific metadata.
        Some(
            "png" | "jpg" | "jpeg" | "bmp" | "tga" | "webp" | "gif" | "tif" | "tiff" | "hdr"
            | "exr" | "dds" | "ktx" | "ktx2" | "svg",
        ) => db::AssetKind::Image,
        Some("celltexture") => db::AssetKind::Texture,
        Some("gltf" | "glb" | "fbx" | "cellmodel") => db::AssetKind::Model,
        Some("ply" | "splat" | "ksplat") => db::AssetKind::Custom("gaussian-splat".into()),
        Some("anim" | "animation") => db::AssetKind::Animation,
        Some("wav" | "mp3" | "ogg") => db::AssetKind::Audio,
        _ => db::AssetKind::Binary,
    }
}

fn tombstone_entries(
    catalog: &db::ResourceCatalog,
    tombstone: &ProjectResourceTombstone,
) -> Result<Vec<ProjectEntrySnapshot>, ProjectCommandError> {
    let project_id = catalog.project_id;
    let mut entries = tombstone
        .folders
        .iter()
        .cloned()
        .map(|path| folder_snapshot(project_id, path))
        .collect::<Vec<_>>();
    for id in &tombstone.assets {
        let record = catalog
            .assets
            .get(id)
            .or_else(|| catalog.retired_assets.get(id))
            .ok_or_else(|| not_found(format!("asset identity {id}")))?;
        entries.push(asset_snapshot(project_id, record));
    }
    Ok(entries)
}

pub(crate) fn folder_snapshot(project_id: db::ProjectId, path: AssetPath) -> ProjectEntrySnapshot {
    ProjectEntrySnapshot {
        key: ProjectEntryRef::Folder { path: path.clone() },
        parent: Some(entry_parent(project_id, path.as_str())),
        display_name: leaf_name(path.as_str()).to_owned(),
        relative_path: Some(path),
        kind: ProjectEntryKind::Folder,
        state: ProjectEntryState::Clean,
    }
}

pub(crate) fn asset_snapshot(
    project_id: db::ProjectId,
    asset: &AssetRecord,
) -> ProjectEntrySnapshot {
    ProjectEntrySnapshot {
        key: ProjectEntryRef::Asset { id: asset.id },
        parent: Some(entry_parent(project_id, asset.path.as_str())),
        display_name: asset.display_name.clone(),
        relative_path: Some(asset.path.clone()),
        kind: ProjectEntryKind::Asset {
            asset_kind: asset.kind.clone(),
        },
        state: ProjectEntryState::Clean,
    }
}

fn entry_parent(project_id: db::ProjectId, path: &str) -> ProjectEntryRef {
    parent_path(path).map_or(ProjectEntryRef::Project { id: project_id }, |parent| {
        ProjectEntryRef::Folder {
            path: AssetPath::new(parent).expect("validated asset path has a valid parent"),
        }
    })
}

pub(crate) fn validate_name(name: &str) -> Result<(), ProjectCommandError> {
    if name.is_empty()
        || name.trim() != name
        || name.len() > 255
        || name.contains(['/', '\\', '\0'])
        || matches!(name, "." | "..")
    {
        Err(invalid(format!("invalid entry name {name:?}")))
    } else {
        Ok(())
    }
}

pub(crate) fn validate_entrypoint_role(role: &str) -> Result<(), ProjectCommandError> {
    if !role.is_empty()
        && role.len() <= 128
        && role
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || matches!(value, b'-' | b'_' | b'.'))
    {
        Ok(())
    } else {
        Err(invalid(format!("invalid entrypoint role {role:?}")))
    }
}

pub(crate) fn join_optional(
    parent: Option<&str>,
    leaf: &str,
) -> Result<AssetPath, ProjectCommandError> {
    let value = parent.map_or_else(|| leaf.to_owned(), |parent| format!("{parent}/{leaf}"));
    AssetPath::new(value).map_err(operation_error)
}

fn parent_path(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

fn leaf_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, leaf)| leaf)
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn not_found(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::TargetNotFound, message)
}

fn path_conflict(path: &AssetPath) -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::PathConflict,
        format!("path {} is already in use", path.as_str()),
    )
}

fn operation_error(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
}

pub(crate) fn validate_domain_references(
    state: &ProjectResourceState,
    principal: &cell_permission::PrincipalContext,
    adapter: &dyn ProjectDomainAdapter,
    bytes: &[u8],
) -> Result<BTreeSet<AssetId>, ProjectCommandError> {
    Ok(
        validate_domain_reference_details(state, principal, adapter, bytes)?
            .into_iter()
            .map(|reference| reference.asset)
            .collect(),
    )
}

pub(crate) fn validate_domain_reference_details(
    state: &ProjectResourceState,
    principal: &cell_permission::PrincipalContext,
    adapter: &dyn ProjectDomainAdapter,
    bytes: &[u8],
) -> Result<Vec<crate::ProjectDomainAssetReference>, ProjectCommandError> {
    let references = adapter.referenced_assets(bytes)?;
    validate_domain_reference_list(state, principal, &references)?;
    Ok(references)
}

pub(crate) fn validate_domain_reference_list(
    state: &ProjectResourceState,
    principal: &cell_permission::PrincipalContext,
    references: &[crate::ProjectDomainAssetReference],
) -> Result<(), ProjectCommandError> {
    for reference in references {
        crate::external_plan::authorize(state, principal, "asset.view", Some(reference.asset))?;
        let record = state.catalog.assets.get(&reference.asset).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "domain reference must identify an active asset",
            )
        })?;
        if reference
            .expected_kind
            .as_ref()
            .is_some_and(|kind| *kind != record.kind)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "asset kind does not match the domain reference slot",
            ));
        }
        if let Some(revision) = reference.pinned_revision
            && !state
                .catalog
                .revisions
                .get(&revision)
                .is_some_and(|record| record.asset_id == reference.asset)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "pinned domain reference has a missing revision or wrong owner",
            ));
        }
    }
    Ok(())
}

/// Existing single-document update paths must never silently drop auxiliary data roles.
/// Multi-blob replacement requires the complete candidate graph contract.
pub(crate) fn require_content_only_revision(
    revision: &db::AssetRevision,
) -> Result<(), ProjectCommandError> {
    if revision.blobs.iter().any(|blob| blob.role != "content") {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "multi-blob assets require a complete resource graph update; single-content replacement is unsupported",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod blueprint_extension_tests {
    use super::*;

    #[test]
    fn blueprint_file_extension_is_bp_and_does_not_change_library_kind() {
        assert_eq!(imported_kind("Logic.bp"), db::AssetKind::Blueprint);
        assert_eq!(imported_kind("Logic.BP"), db::AssetKind::Blueprint);
        assert_eq!(imported_kind("Logic.blueprint"), db::AssetKind::Binary);
        assert_eq!(
            imported_kind("Shared.blueprint_library"),
            db::AssetKind::Custom("blueprint_library".into())
        );
    }
}

#[cfg(test)]
mod gaussian_source_classification_tests {
    #[test]
    fn canonical_render_recipe_sources_require_a_registered_domain_adapter() {
        for name in ["Studio.cellrenderrecipe", "Studio.CELLRENDERRECIPE"] {
            assert_eq!(
                super::imported_kind(name),
                db::AssetKind::Custom("cell.render_recipe".into())
            );
            assert!(super::import_requires_adapter(name));
        }
        assert_eq!(super::imported_kind("Studio.recipe"), db::AssetKind::Binary);
        assert!(!super::import_requires_adapter("Studio.recipe"));
    }
    #[test]
    fn raw_gaussian_sources_use_extensible_kind_without_claiming_mesh_geometry() {
        for name in ["cloud.ply", "cloud.SPLAT", "cloud.ksplat", "cloud.KSPLAT"] {
            assert_eq!(
                super::imported_kind(name),
                db::AssetKind::Custom("gaussian-splat".into())
            );
        }
        assert_eq!(super::imported_kind("cloud.bin"), db::AssetKind::Binary);
        assert_eq!(super::imported_kind("model.glb"), db::AssetKind::Model);
    }
}
