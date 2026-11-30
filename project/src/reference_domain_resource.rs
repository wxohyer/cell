//! Existing-owner body/dependency changes in the original resource transaction.
//! No domain-specific identities, persistence channel, or author authority lives here.
use super::*;
use crate::{
    ProjectCommandId, ProjectDocumentBytes, ProjectDocumentRootId,
    ProjectDomainFullActionUpperBound, ProjectWorkingCopy, reference_format as refs,
};

pub(crate) fn supports(
    state: &ProjectResourceState,
    command: &ProjectCommand,
    domains: &[Arc<dyn ProjectDomainAdapter>],
) -> Result<bool, ProjectCommandError> {
    let ProjectCommand::ApplySemanticAction { asset, request } = command else {
        return Ok(false);
    };
    Ok(refs::adapter(state, *asset, domains)?.supports_resource_action(request))
}

pub(crate) struct Prepared {
    pub proposal: ProjectChangeSet,
    pub pins: Vec<db::BlobReference>,
    pub output_bound: u64,
    pub(super) canonical: PreparedCanonical,
}

/// Capture request from the original owned resource task, not domain input.
#[derive(Clone, Copy)]
pub(crate) struct ResourcePinsRequest {
    pub command_id: ProjectCommandId,
    pub source_cursor: ProjectEditCursor,
    pub change_id: db::ChangeSetId,
    pub owner: db::AssetId,
    pub image: refs::ImageId,
    pub revision: u64,
    pub before_root: ProjectDocumentRootId,
}
/// Source validation only. The witness resolver deliberately has no caller
/// principal; consuming this same-task data must authorize every exact source.
pub(crate) struct VerifiedResourcePins {
    request: ResourcePinsRequest,
    source: refs::ObjectRef,
    catalog: refs::ObjectRef,
    image: refs::Image,
    roots: Vec<crate::ProjectDomainAssetReference>,
    closure: super::reference_pin_closure::PinnedClosure,
}
impl VerifiedResourcePins {
    pub(crate) fn new(
        request: ResourcePinsRequest,
        source: refs::ObjectRef,
        catalog: refs::ObjectRef,
        image: refs::Image,
        roots: Vec<crate::ProjectDomainAssetReference>,
        closure: super::reference_pin_closure::PinnedClosure,
    ) -> Self {
        Self {
            request,
            source,
            catalog,
            image,
            roots,
            closure,
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn reuse(
        self,
        state: &ProjectResourceState,
        original: &ProjectSessionEditRequest,
        change_id: db::ChangeSetId,
        witness: &refs::FrozenResourceSource,
        owner: &refs::AuthorOwner,
        copy: &crate::ProjectWorkingCopy,
        codec: &refs::CodecIdentity,
        required: &[crate::ProjectDomainAssetReference],
        b: &mut refs::Budget,
    ) -> Result<Option<super::reference_pin_closure::PinnedClosure>, ProjectCommandError> {
        refs::require(
            self.source == witness.source
                && self.catalog == witness.header.catalog
                && self.source.project == state.catalog.project_id
                && self.request.command_id == original.command.command_id
                && self.request.source_cursor == original.expected
                && self.request.change_id == change_id
                && self.request.owner == owner.owner
                && self.request.image == owner.image
                && self.request.revision == owner.revision
                && self.request.before_root == copy.bytes.root_identity()
                && copy.revision == owner.revision
                && self.image.id == owner.image
                && self.image.owner == owner.owner
                && self.image.author_revision == owner.revision
                && self.image.codec == *codec
                && self.image.pinned_content == owner.pinned_content
                && self.image.auxiliary == owner.auxiliary
                && self.closure.blobs == self.image.pinned_content
                && self.closure.sources.project() == Some(state.catalog.project_id),
            "resource pins original task/source/owner/image/codec/closure binding",
        )?;
        let root = copy
            .bytes
            .working_state()
            .ok_or_else(|| refs::invalid("resource pins owning root"))?;
        refs::require(
            same_exact_roots(&self.roots, root.referenced_assets(), b)?,
            "resource pins current owning exact roots",
        )?;
        if !same_exact_roots(&self.roots, required, b)? {
            return Ok(None);
        }
        super::reference_dependencies::validate_known(&state.catalog, required, b)?;
        b.work(
            (self.closure.assets.len() as u64)
                .checked_mul(512)
                .ok_or_else(|| refs::budget("resource pins authorization visits"))?,
        )?;
        for asset in &self.closure.assets {
            crate::external_plan::authorize(
                state,
                &original.command.principal,
                "asset.view",
                Some(*asset),
            )?;
        }
        Ok(Some(self.closure))
    }
}

/// Same-task canonical result, never serialized or accepted from a domain.
/// It grants only reuse of this exact prepared RAM body; CAS publication and
/// cold verification retain their independent original obligations.
pub(super) struct PreparedCanonical {
    project: db::ProjectId,
    command_id: ProjectCommandId,
    source_cursor: ProjectEditCursor,
    change_id: db::ChangeSetId,
    owner: db::AssetId,
    before_root: ProjectDocumentRootId,
    before_revision: u64,
    after_revision: u64,
    codec: refs::CodecIdentity,
    digest: db::BlobId,
    length: u64,
    bytes: ProjectDocumentBytes,
}
impl PreparedCanonical {
    pub(super) fn owner(&self) -> db::AssetId {
        self.owner
    }
    #[cfg(feature = "memory-first-authoring")]
    pub(super) fn validate<'a>(
        &'a self,
        input: &super::reference_resource_prepare::ResourcePreparationInput,
        owner: db::AssetId,
        copy: &ProjectWorkingCopy,
        codec: &refs::CodecIdentity,
    ) -> Result<&'a ProjectDocumentBytes, ProjectCommandError> {
        let ProjectCommand::ApplySemanticAction { asset, .. } = &input.request.command.command
        else {
            return Err(refs::invalid(
                "prepared canonical requires its original resource action",
            ));
        };
        let before = input
            .source
            .working_copies
            .get(&owner)
            .ok_or_else(|| refs::invalid("prepared canonical source owner"))?;
        refs::require(
            self.project == input.source.catalog.project_id
                && self.command_id == input.request.command.command_id
                && self.source_cursor == input.request.expected
                && self.change_id == input.change_id
                && self.owner == owner
                && *asset == owner
                && before.bytes.root_identity() == self.before_root
                && before.revision == self.before_revision
                && self.before_revision.checked_add(1) == Some(self.after_revision)
                && copy.revision == self.after_revision
                && copy.domain.as_str() == self.codec.domain
                && codec == &self.codec
                && copy.bytes.root_identity() == self.bytes.root_identity()
                && copy.bytes.ptr_eq(&self.bytes)
                && self.bytes.is_materialized()
                && self.bytes.size_upper_bound() as u64 == self.length
                && self
                    .bytes
                    .working_state()
                    .is_some_and(|root| root.schema() == self.codec.working_schema),
            "prepared canonical original project/CID/source/change/owner/root/revision/codec/body binding",
        )?;
        Ok(&self.bytes)
    }
    #[cfg(test)]
    pub(super) fn corrupt_for_test(&mut self, field: &str) {
        match field {
            "project" => self.project = SystemIdGenerator.generate(),
            "cid" => self.command_id = SystemIdGenerator.generate(),
            "cursor" => self.source_cursor.seq += 1,
            "change" => self.change_id = SystemIdGenerator.generate(),
            "owner" => self.owner = SystemIdGenerator.generate(),
            "before_root" => self.before_root = SystemIdGenerator.generate(),
            "before_revision" => self.before_revision += 1,
            "after_revision" => self.after_revision += 1,
            "codec" => self.codec.delta_version += 1,
            "digest" => self.digest = db::BlobId::for_bytes(b"forged canonical digest"),
            "length" => self.length += 1,
            "body" => {
                self.bytes = ProjectDocumentBytes::from(
                    self.bytes
                        .materialize(refs::DATA_BYTES as usize)
                        .unwrap()
                        .to_vec(),
                )
            }
            _ => panic!("unknown canonical receipt test field"),
        }
    }
    pub(super) fn validate_raw(&self, body: &refs::ObjectRef) -> Result<(), ProjectCommandError> {
        refs::require(
            body.role == refs::Role::RawBody
                && body.project == self.project
                && body.digest == self.digest
                && body.length == self.length,
            "prepared canonical actual CAS body hash/length",
        )
    }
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
    verified_pins: Option<VerifiedResourcePins>,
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
    let reused_pins = if let Some(pins) = verified_pins {
        Some(pins.reuse(
            state,
            original,
            change_id,
            witness.ok_or_else(|| refs::invalid("resource pins require original witness"))?,
            source_owner,
            copy,
            &refs::descriptor(adapter.as_ref())?,
            &required,
            b,
        )?)
        .flatten()
    } else {
        None
    };
    let before_sources = if let Some(sources) = reused_pins {
        sources
    } else {
        let sources = super::reference_pin_closure::resolve(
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
        sources
    };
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
    let receipt_header = (std::mem::size_of::<PreparedCanonical>() as u64)
        .checked_add(
            (profile.canonical_codec.len()
                + profile.working_schema.len()
                + adapter.domain().as_str().len()) as u64
                * 2,
        )
        .and_then(|n| n.checked_add(256))
        .ok_or_else(|| refs::budget("prepared canonical header"))?;
    crate::domain_preparation::charge(b, receipt_header, receipt_header, receipt_header)?;
    let canonical_bytes = after_copy
        .bytes
        .materialize(profile.max_body_bytes as usize)?;
    b.work(canonical_bytes.len() as u64)?;
    let canonical = PreparedCanonical {
        project: state.catalog.project_id,
        command_id: original.command.command_id,
        source_cursor: original.expected,
        change_id,
        owner: *asset,
        before_root: copy.bytes.root_identity(),
        before_revision: copy.revision,
        after_revision: revision,
        codec: refs::descriptor(adapter.as_ref())?,
        digest: db::BlobId::for_bytes(canonical_bytes),
        length: canonical_bytes.len() as u64,
        bytes: after_copy.bytes.clone(),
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
    Ok(Prepared {
        proposal,
        pins: after_sources.blobs,
        output_bound: upper.output_bytes,
        canonical,
    })
}

#[cfg(test)]
mod exact_source_tests {
    use super::*;
    #[test]
    fn source_closure_reuse_requires_equal_complete_root_sets() {
        let a = crate::ProjectDomainAssetReference {
            asset: SystemIdGenerator.generate(),
            pinned_revision: Some(SystemIdGenerator.generate()),
            expected_kind: Some(db::AssetKind::Custom("source kind".into())),
        };
        let b = crate::ProjectDomainAssetReference {
            asset: SystemIdGenerator.generate(),
            ..a.clone()
        };
        assert!(
            same_exact_roots(
                &[a.clone(), b.clone(), a.clone()],
                &[b.clone(), a.clone()],
                &mut refs::Budget::hot()
            )
            .unwrap()
        );
        assert!(
            !same_exact_roots(&[a.clone(), b.clone()], &[b], &mut refs::Budget::hot()).unwrap()
        );
        for changed in [
            crate::ProjectDomainAssetReference {
                pinned_revision: Some(SystemIdGenerator.generate()),
                ..a.clone()
            },
            crate::ProjectDomainAssetReference {
                expected_kind: None,
                ..a.clone()
            },
            crate::ProjectDomainAssetReference {
                expected_kind: Some(db::AssetKind::Custom("other".into())),
                ..a.clone()
            },
        ] {
            assert!(!same_exact_roots(&[a.clone()], &[changed], &mut refs::Budget::hot()).unwrap());
        }
    }
}
