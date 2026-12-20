//! Existing-owner body/dependency changes in the original resource transaction.
//! No domain-specific identities, persistence channel, or author authority lives here.
use super::*;
use crate::{
    ProjectDomainFullActionUpperBound, reference_format as refs,
};


pub(crate) struct Prepared {
    pub proposal: ProjectChangeSet,
}



/// Equality of complete exact root sets, including expected kind. Duplicates
/// and declaration order do not change a pinned closure; a strict subset does.
/// This only compares metadata from this same frozen state and principal.
fn same_exact_roots(
    before: &[crate::ProjectDomainAssetReference],
    after: &[crate::ProjectDomainAssetReference],
    b: &mut refs::Budget,
) -> Result<bool, ProjectCommandError> {
    let width = std::mem::size_of::<crate::ProjectDomainAssetReference>() as u64;
    let items = (before.len() as u64)
        .checked_add(after.len() as u64)
        .ok_or_else(|| refs::budget("exact roots count"))?;
    b.work(
        items
            .checked_mul(width)
            .ok_or_else(|| refs::budget("exact roots metadata scan"))?,
    )?;
    let max_kind = before
        .iter()
        .chain(after)
        .map(|reference| match &reference.expected_kind {
            Some(db::AssetKind::Custom(kind)) => kind.len() as u64,
            _ => 0,
        })
        .max()
        .unwrap_or(0);
    let comparison = width
        .checked_mul(2)
        .and_then(|n| n.checked_add(max_kind.checked_mul(2)?))
        .ok_or_else(|| refs::budget("exact root comparison width"))?;
    let comparisons = (before.len() as u64)
        .checked_mul(after.len() as u64)
        .and_then(|n| n.checked_mul(2))
        .ok_or_else(|| refs::budget("exact root comparisons"))?;
    b.work(
        comparisons
            .checked_mul(comparison)
            .ok_or_else(|| refs::budget("exact root comparison work"))?,
    )?;
    Ok(before.iter().all(|r| after.contains(r)) && after.iter().all(|r| before.contains(r)))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn prepare<S: AsyncStorage>(
    storage: &S,
    pending: &refs::ObjectBatch,
    state: &ProjectResourceState,
    original: &ProjectSessionEditRequest,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    source_owners: &BTreeMap<db::AssetId, refs::AuthorOwner>,
    witness: Option<&refs::FrozenResourceSource>,
    change_id: db::ChangeSetId,
    b: &mut refs::Budget,
) -> Result<Prepared, ProjectCommandError> {
    let ProjectCommand::ApplySemanticAction {
        asset,
        request: action,
    } = &original.command.command
    else {
        return Err(refs::invalid("resource domain action missing"));
    };
    let adapter = refs::adapter(state, *asset, domains)?.clone();
    refs::require(
        adapter.supports_resource_action(action),
        "explicit resource action producer",
    )?;
    let profile = adapter
        .persistence_descriptor()
        .ok_or_else(|| refs::invalid("resource domain codec"))?;
    refs::require(
        profile.operations.contains(&action.operation.as_str()),
        "registered resource action",
    )?;
    let copy = state
        .working_copies
        .get(asset)
        .ok_or_else(|| refs::invalid("resource action source root"))?;
    refs::require(
        !action.dry_run && action.expected_revision == Some(copy.revision),
        "resource action exact document revision/non-dry request",
    )?;
    if let cell_semantics::SemanticIdentity::DocumentPath { document, .. } = &action.target.identity
    {
        refs::require(
            document == asset.as_raw(),
            "resource action target document identity",
        )?;
    }
    let source_owner = source_owners
        .get(asset)
        .ok_or_else(|| refs::invalid("resource action original owner metadata"))?;
    let root = copy
        .bytes
        .working_state()
        .filter(|r| r.schema() == profile.working_schema)
        .ok_or_else(|| refs::invalid("resource action source schema"))?;
    crate::external_plan::authorize(
        state,
        &original.command.principal,
        "project.domain.edit",
        Some(*asset),
    )?;
    let request_bytes = refs::encode(original, refs::DATA_BYTES, b)?.len() as u64;
    b.work(request_bytes)?;
    let upper: ProjectDomainFullActionUpperBound = adapter
        .resource_action_upper_bound(root.as_ref(), action, request_bytes)?
        .ok_or_else(|| refs::invalid("resource action requires bounded original plan"))?;
    refs::require(
        upper.output_bytes > 0
            && upper.output_bytes <= profile.max_body_bytes
            && upper.paired_diff_bytes > 0
            && upper.paired_diff_bytes <= profile.max_paired_diff_bytes,
        "resource action output/Diff profile",
    )?;
    crate::domain_preparation::charge(
        b,
        upper.admission_work_units,
        upper.admission_staged_bytes,
        upper.admission_resident_bytes,
    )?;
    super::reference_domain_full::reserve(upper, b)?;
    crate::domain_preparation::prepare_environment(adapter.as_ref(), b)?;
    adapter.validate_persistent_action(*asset, root.as_ref(), copy.revision, action)?;
    super::reference_dependencies::validate_current_owner(
        &state.catalog,
        *asset,
        adapter.domain().as_str(),
        root.referenced_assets(),
        b,
    )?;
    let mut required = adapter.resource_action_sources(root.as_ref(), action)?;
    refs::require(
        required.len() <= crate::IMPORT_GRAPH_REFERENCES,
        "resource action source count",
    )?;
    let source_upper = root
        .referenced_assets()
        .iter()
        .try_fold(4096u64, |total, reference| {
            let kind = match &reference.expected_kind {
                Some(db::AssetKind::Custom(kind)) => kind.len() as u64,
                _ => 0,
            };
            total.checked_add(kind.checked_add(512)?)
        })
        .ok_or_else(|| refs::budget("resource action before source metadata"))?;
    crate::domain_preparation::charge(b, source_upper, source_upper, source_upper)?;
    required.extend_from_slice(root.referenced_assets());
    refs::require(
        required.len() <= crate::IMPORT_GRAPH_REFERENCES
            && required.iter().all(|r| r.pinned_revision.is_some()),
        "resource action supports exact saved sources only",
    )?;
    let _ = witness;
    let before_sources = super::reference_pin_closure::resolve(
        storage,
        pending,
        state,
        domains,
        &required,
        Some(&original.command.principal),
        b,
    )
    .await
    .map_err(|e| {
        super::reference_domain_full::phase_error("resource before source closure", e)
    })?;
    let bytes = copy.bytes.materialize(profile.max_body_bytes as usize)?;
    refs::require(
        adapter.validate_relations(*asset, bytes, &before_sources.sources)?
            == crate::ProjectDomainRelationCheck::Complete,
        "resource action complete before relations",
    )?;
    let kind = &state
        .catalog
        .assets
        .get(asset)
        .ok_or_else(|| refs::invalid("resource action owner"))?
        .kind;
    let context = crate::ProjectDomainActionContext::new(
        state.catalog.project_id,
        *asset,
        kind,
        original.command.expected_revision,
    )?;
    let prepare_context = crate::ProjectDomainPrepareContext::new(
        state.catalog.project_id,
        *asset,
        original.command.command_id,
        original.expected,
    );
    let applied = adapter.prepare_resource_action(
        *asset,
        bytes,
        copy.revision,
        action,
        &before_sources.sources,
        &context,
        &prepare_context,
    )?;
    let capacity = upper
        .output_bytes
        .checked_mul(2)
        .and_then(|n| n.checked_add(128))
        .ok_or_else(|| refs::budget("resource action output capacity"))?;
    refs::require(
        applied.bytes.len() as u64 <= upper.output_bytes
            && applied.bytes.capacity() as u64 <= capacity,
        "resource action actual output bound",
    )?;
    let paired = refs::encode(
        &(&applied.diff, &applied.reverse_diff),
        upper.paired_diff_bytes,
        b,
    )?;
    refs::require(
        paired.len() as u64 <= upper.paired_diff_bytes,
        "resource action paired Diff bound",
    )?;
    let (after_root, canonical) = crate::domain_preparation::with_open_budget(
        adapter.as_ref(),
        *asset,
        applied.bytes.as_slice(),
        b,
        |_b, bytes, _bounded| {
            let result = crate::domain_preparation::open_canonical_root(
                adapter.as_ref(),
                *asset,
                bytes,
                upper.output_bytes,
            )?;
            let metrics = result.0.preparation_metrics();
            Ok((result, metrics))
        },
    )
    .map_err(|e| {
        super::reference_domain_full::phase_error("resource action canonical owner open", e)
    })?;
    refs::require(
        after_root.schema() == profile.working_schema
            && after_root
                .referenced_assets()
                .iter()
                .all(|r| r.pinned_revision.is_some()),
        "resource action exact after root",
    )?;
    refs::require(
        !applied.diff.changes.is_empty() && !applied.reverse_diff.changes.is_empty(),
        "resource action requires paired semantic Diff",
    )?;
    let (after_sources, before_assets) =
        if same_exact_roots(&required, after_root.referenced_assets(), b)? {
            // The resolver already validated this exact complete transitive source
            // closure in this task against the same immutable catalog/principal.
            // Move its descriptors/roles/assets, never retain a superset as exact.
            (before_sources, None)
        } else {
            let before_assets = before_sources.assets;
            let after_sources = super::reference_pin_closure::resolve(
                storage,
                pending,
                state,
                domains,
                after_root.referenced_assets(),
                Some(&original.command.principal),
                b,
            )
            .await
            .map_err(|e| {
                super::reference_domain_full::phase_error("resource after source closure", e)
            })?;
            (after_sources, Some(before_assets))
        };
    refs::require(
        adapter.validate_relations(*asset, &canonical, &after_sources.sources)?
            == crate::ProjectDomainRelationCheck::Complete,
        "resource action complete after relations",
    )?;
    let role = format!("domain:{}", adapter.domain());
    refs::verify_auxiliary(
        storage,
        pending,
        state.catalog.project_id,
        *asset,
        None,
        kind,
        &canonical,
        &source_owner.auxiliary,
        adapter.as_ref(),
        b,
    )
    .await?;
    let metadata = refs::encode(&state.catalog.dependencies, refs::DATA_BYTES, b)?.len() as u64;
    let reference_upper = (after_root.referenced_assets().len() as u64)
        .checked_mul(
            (role.len() as u64)
                .checked_add(512)
                .ok_or_else(|| refs::budget("resource dependency role size"))?,
        )
        .and_then(|n| n.checked_mul(128))
        .ok_or_else(|| refs::budget("resource new dependency metadata"))?;
    let metadata_upper = metadata
        .checked_mul(128)
        .and_then(|n| n.checked_add(reference_upper))
        .and_then(|n| n.checked_add(8192))
        .ok_or_else(|| refs::budget("resource action dependency payload copies"))?;
    crate::domain_preparation::charge(b, metadata_upper, metadata_upper, metadata_upper)?;
    let before_deps = state.catalog.dependencies.clone();
    let mut after_deps = before_deps.clone();
    after_deps.retain(|edge| !(edge.source == *asset && edge.role == role));
    let exact: BTreeSet<_> = after_root
        .referenced_assets()
        .iter()
        .map(|r| (r.asset, r.pinned_revision))
        .collect();
    after_deps.extend(
        exact
            .into_iter()
            .map(|(target, pinned_revision)| db::DependencyEdge {
                source: *asset,
                target,
                pinned_revision,
                role: role.clone(),
            }),
    );
    let revision = copy
        .revision
        .checked_add(1)
        .ok_or_else(|| refs::invalid("resource action revision overflow"))?;
    let after_copy = crate::ProjectWorkingCopy {
        domain: copy.domain.clone(),
        revision,
        bytes: crate::ProjectDocumentBytes::with_baseline(after_root, canonical),
        dirty: true,
    };
    let mut forward = vec![
        ProjectChange::Semantic {
            asset: *asset,
            diff: applied.diff,
            before_author_revision: Some(copy.revision),
            after_author_revision: Some(revision),
        },
        ProjectChange::WorkingCopyChanged {
            asset: *asset,
            dirty: true,
        },
    ];
    let mut reverse = vec![
        ProjectChange::Semantic {
            asset: *asset,
            diff: applied.reverse_diff,
            before_author_revision: Some(revision),
            after_author_revision: Some(copy.revision),
        },
        ProjectChange::WorkingCopyChanged {
            asset: *asset,
            dirty: copy.dirty,
        },
    ];
    if before_deps != after_deps {
        forward.push(ProjectChange::AssetDependenciesChanged {
            asset: *asset,
            before: before_deps.clone(),
            after: after_deps.clone(),
        });
        reverse.push(ProjectChange::AssetDependenciesChanged {
            asset: *asset,
            before: after_deps.clone(),
            after: before_deps.clone(),
        });
    }
    let reads = if let Some(before_assets) = before_assets {
        before_assets
            .union(&after_sources.assets)
            .copied()
            .collect::<Vec<_>>()
    } else {
        after_sources.assets.iter().copied().collect::<Vec<_>>()
    };
    let proposal = ProjectChangeSet::from_domain_edit(
        change_id,
        &original.command.label,
        None,
        &state.catalog,
        *asset,
        Some(copy.clone()),
        copy.clone(),
        after_copy,
        Some((before_deps, after_deps)),
        forward,
        reverse,
        "project.domain.edit",
        crate::ProjectDependencyImpact {
            affected_assets: vec![*asset],
            blocking_dependents: Vec::new(),
        },
    )
    .with_project_view_requirement(&state.catalog)
    .with_bidirectional_source_reads(&state.catalog, reads);
    Ok(Prepared { proposal })
}
