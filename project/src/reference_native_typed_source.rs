//! Private provenance of an actual Session's born-unsaved memory author.
//! This is not a deserializable root claim or a cache of cold validation.
use super::*;
use crate::reference_format as refs;

pub(super) struct Capture {
    project: db::ProjectId,
    owner: db::AssetId,
    command: crate::ProjectCommandId,
    cursor: crate::ProjectEditCursor,
    author: refs::AuthorOwner,
    codec: refs::CodecIdentity,
    profile: crate::ProjectDomainPersistenceDescriptor,
    root_id: crate::ProjectDocumentRootId,
    root: Arc<dyn crate::ProjectDomainWorkingState>,
    adapter: Arc<dyn crate::ProjectDomainAdapter>,
    kind: db::AssetKind,
    created_at: chrono::DateTime<chrono::Utc>,
}

pub(in crate::history) struct Proposal {
    pub(super) output: ResourceProposalOutput,
    captured: Capture,
    source: refs::ObjectRef,
    header_digest: db::BlobId,
    image: refs::ObjectRef,
    physical: refs::PhysicalReadObservation,
    paid_typed: crate::ProjectDomainTypedActionUpperBound,
}
pub(super) struct Prepared {
    captured: Capture,
    source: refs::ObjectRef,
    header_digest: db::BlobId,
    image: refs::ObjectRef,
    physical: refs::PhysicalReadObservation,
    paid_typed: crate::ProjectDomainTypedActionUpperBound,
}
impl Prepared {
    pub(super) fn with_applied(
        self,
        applied: crate::ProjectDomainDeltaResult,
        witness: refs::FrozenResourceSource,
    ) -> Proposal {
        Proposal {
            captured: self.captured,
            source: self.source,
            header_digest: self.header_digest,
            image: self.image,
            physical: self.physical,
            paid_typed: self.paid_typed,
            output: ResourceProposalOutput {
                proposal: None,
                domain: Some(
                    super::super::reference_domain_full::PreparedDomainAction::Typed(applied),
                ),
                verified_sources: refs::ObjectBatch::default(),
                witness,
                allocation: None,
                copy: None,
                content_bytes: BTreeMap::new(),
                import: None,
                pinned_content: BTreeMap::new(),
                resource_output_bound: None,
                prepared_canonical: None,
            },
        }
    }
}

fn metadata(b: &mut refs::Budget, bytes: u64) -> Result<(), ProjectCommandError> {
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)
}
fn header_digest(
    header: &refs::StateRoot,
    b: &mut refs::Budget,
) -> Result<db::BlobId, ProjectCommandError> {
    let bytes = refs::encode(header, refs::CONTROL_BYTES, b)?;
    b.work(bytes.len() as u64)?;
    Ok(db::BlobId::for_bytes(&bytes))
}

/// Only this module can construct Capture, and only from an actual Session.
/// A caller cannot mint it by passing a ProjectResourceState or a root DTO.
pub(super) fn capture<S: AsyncStorage, G: IdGenerator + Clone>(
    session: &ProjectResourceSession<S, G>,
    request: &ProjectSessionEditRequest,
    b: &mut refs::Budget,
) -> Result<Option<(Capture, refs::PhysicalReadCapture)>, ProjectCommandError> {
    let ProjectCommand::ApplySemanticAction {
        asset,
        request: action,
    } = &request.command.command
    else {
        return Ok(None);
    };
    let Some(runtime) = session.reference.as_ref() else {
        return Ok(None);
    };
    refs::require(
        runtime.project == session.state.catalog.project_id
            && request.expected == session.edit_cursor()
            && request.command.expected_revision == session.revision()
            && !request.command.dry_run
            && request.command.merge_key.is_none(),
        "native typed actual Session source differs",
    )?;
    if !session.state.tombstones.is_empty()
        || !runtime.archive_value.entries.is_empty()
        || !runtime.selected_archive_value.entries.is_empty()
    {
        return Ok(None);
    }
    if runtime.selections.contains_key(asset) {
        return Ok(None);
    }
    let adapter = session.adapter_for(*asset)?;
    if !adapter.supports_incremental_action(action) || adapter.supports_resource_action(action) {
        return Ok(None);
    }
    let Some(copy) = session.state.working_copies.get(asset) else {
        return Ok(None);
    };
    let Some(root) = copy.bytes.working_state() else {
        return Ok(None);
    };
    if !root.supports_native_typed_source_validation_for(action) {
        return Ok(None);
    }
    if !root
        .retained_root_upper_bound()
        .is_some_and(|bytes| bytes > 0 && bytes <= refs::Budget::COLD_RESIDENT_BYTES)
    {
        return Ok(None);
    }
    let Some(author) = runtime.owners.get(asset) else {
        return Ok(None);
    };
    if !root.referenced_assets().is_empty()
        || !author.pinned_content.is_empty()
        || !author.auxiliary.is_empty()
    {
        return Ok(None);
    }
    let Some(profile) = adapter.persistence_descriptor() else {
        return Ok(None);
    };
    if !profile.operations.contains(&action.operation.as_str())
        || root.schema() != profile.working_schema
    {
        return Ok(None);
    }
    let record = session
        .state
        .catalog
        .assets
        .get(asset)
        .ok_or_else(|| refs::invalid("native typed actual asset absent"))?;
    let kind_bytes = if let db::AssetKind::Custom(name) = &record.kind {
        name.len()
    } else {
        0
    };
    let names = (copy.domain.as_str().len()
        + profile.canonical_codec.len()
        + profile.working_schema.len()
        + kind_bytes) as u64;
    let bytes = names
        .checked_mul(4)
        .and_then(|n| n.checked_add(std::mem::size_of::<Capture>() as u64 + 512))
        .ok_or_else(|| refs::budget("native typed source capture metadata"))?;
    let Some(physical) = runtime.try_capture_physical_read(b)? else {
        return Ok(None);
    };
    metadata(b, bytes)?;
    let codec = refs::descriptor(adapter.as_ref())?;
    refs::require(
        author.owner == *asset
            && author.revision == copy.revision
            && codec.domain == copy.domain.as_str(),
        "native typed actual source owner/domain/revision",
    )?;
    Ok(Some((
        Capture {
            project: session.state.catalog.project_id,
            owner: *asset,
            command: request.command.command_id,
            cursor: request.expected,
            author: author.clone(),
            codec,
            profile,
            root_id: copy.bytes.root_identity(),
            root: root.clone(),
            adapter,
            kind: record.kind.clone(),
            created_at: record.created_at,
        },
        physical,
    )))
}

pub(super) async fn prepare<S: AsyncStorage>(
    storage: &S,
    input: &mut ResourcePreparationInput,
    witness: &refs::FrozenResourceSource,
    verified: &refs::VerifiedResourceSource,
    paid_typed: Option<crate::ProjectDomainTypedActionUpperBound>,
    resource_action: bool,
) -> Result<Option<Prepared>, ProjectCommandError> {
    if resource_action {
        return Ok(None);
    }
    let Some(paid_typed) = paid_typed else {
        return Ok(None);
    };
    if !verified.archive.entries.is_empty() || !verified.selected_archive.entries.is_empty() {
        return Ok(None);
    }
    let Some(c) = input.native_typed_source.as_ref() else {
        return Ok(None);
    };
    let ProjectCommand::ApplySemanticAction {
        request: action, ..
    } = &input.request.command.command
    else {
        return Ok(None);
    };
    if !c.root.supports_native_typed_source_validation_for(action) {
        return Ok(None);
    }
    let owner = verified
        .owners
        .get(&c.owner)
        .ok_or_else(|| refs::invalid("native typed verified author absent"))?;
    let record = verified
        .catalog
        .assets
        .get(&c.owner)
        .ok_or_else(|| refs::invalid("native typed verified asset absent"))?;
    refs::require(
        !verified.saved.contains_key(&c.owner)
            && !input.selections.contains_key(&c.owner)
            && record.id == c.owner
            && record.kind == c.kind
            && record.created_at == c.created_at
            && owner == &c.author
            && witness.header.cursor == c.cursor,
        "native typed verified complete source/absence changed",
    )?;
    let (reference, image) = verified
        .related
        .get(&c.author.image)
        .ok_or_else(|| refs::invalid("native typed verified Image absent"))?;
    refs::require(
        image.owner == c.owner
            && image.id == c.author.image
            && image.author_revision == c.author.revision
            && image.codec == c.codec
            && image.pinned_content == c.author.pinned_content
            && image.auxiliary == c.author.auxiliary,
        "native typed verified current Image identity",
    )?;
    let image_ref = reference.clone();
    let digest = header_digest(&witness.header, &mut input.budget)?;
    let physical = input
        .physical_read
        .as_ref()
        .ok_or_else(|| refs::invalid("native typed physical capture absent"))?
        .observe(storage, &mut input.budget)
        .await?;
    metadata(
        &mut input.budget,
        std::mem::size_of::<Prepared>() as u64 + 256,
    )?;
    Ok(Some(Prepared {
        captured: input.native_typed_source.take().expect("checked capture"),
        source: witness.source.clone(),
        header_digest: digest,
        image: image_ref,
        physical,
        paid_typed,
    }))
}

pub(super) fn validate<S: AsyncStorage, G: IdGenerator + Clone>(
    session: &ProjectResourceSession<S, G>,
    input: &mut ResourcePreparationInput,
    output: &ResourcePreparationOutput,
) -> Result<(), ProjectCommandError> {
    let ResourcePreparationOutput::BornUnsavedTyped(proposal) = output else {
        return Ok(());
    };
    let c = &proposal.captured;
    let ProjectCommand::ApplySemanticAction {
        asset,
        request: action,
    } = &input.request.command.command
    else {
        return Err(refs::invalid("native typed proposal command changed"));
    };
    let runtime = session
        .reference
        .as_ref()
        .ok_or_else(|| refs::invalid("native typed actual Runtime absent"))?;
    let copy = session
        .state
        .working_copies
        .get(asset)
        .ok_or_else(|| refs::invalid("native typed current body absent"))?;
    let captured = input
        .source
        .working_copies
        .get(asset)
        .ok_or_else(|| refs::invalid("native typed captured body absent"))?;
    let root = copy
        .bytes
        .working_state()
        .ok_or_else(|| refs::invalid("native typed current native root absent"))?;
    let before = captured
        .bytes
        .working_state()
        .ok_or_else(|| refs::invalid("native typed source native root absent"))?;
    let adapter = session.adapter_for(*asset)?;
    let record = session
        .state
        .catalog
        .assets
        .get(asset)
        .ok_or_else(|| refs::invalid("native typed current asset absent"))?;
    let old_record = input
        .source
        .catalog
        .assets
        .get(asset)
        .ok_or_else(|| refs::invalid("native typed captured asset absent"))?;
    let witness = &proposal.output.witness;
    refs::require(
        c.project == session.state.catalog.project_id
            && c.project == input.source.catalog.project_id
            && c.owner == *asset
            && c.command == input.request.command.command_id
            && c.cursor == input.request.expected
            && runtime.owners.get(asset) == Some(&c.author)
            && input.owners.get(asset) == Some(&c.author)
            && !runtime.selections.contains_key(asset)
            && !input.selections.contains_key(asset)
            && session.state.tombstones.is_empty()
            && input.source.tombstones.is_empty()
            && runtime.archive_value.entries.is_empty()
            && runtime.selected_archive_value.entries.is_empty()
            && copy.revision == c.author.revision
            && captured.revision == c.author.revision
            && copy.domain == captured.domain
            && copy.domain.as_str() == c.codec.domain
            && record.id == c.owner
            && old_record.id == c.owner
            && record.kind == c.kind
            && old_record.kind == c.kind
            && record.created_at == c.created_at
            && old_record.created_at == c.created_at
            && copy.bytes.root_identity() == c.root_id
            && captured.bytes.root_identity() == c.root_id
            && Arc::ptr_eq(root, &c.root)
            && Arc::ptr_eq(before, &c.root)
            && Arc::ptr_eq(&adapter, &c.adapter)
            && adapter.supports_incremental_action(action)
            && !adapter.supports_resource_action(action)
            && root.supports_native_typed_source_validation_for(action)
            && root.referenced_assets().is_empty()
            && proposal.source == witness.source
            && proposal.output.proposal.is_none()
            && proposal.output.allocation.is_none()
            && proposal.output.copy.is_none()
            && proposal.output.import.is_none()
            && proposal.output.content_bytes.is_empty()
            && proposal.output.pinned_content.is_empty()
            && proposal.output.resource_output_bound.is_none()
            && proposal.output.prepared_canonical.is_none()
            && proposal.output.verified_sources.refs.is_empty()
            && proposal.output.verified_sources.objects.is_empty()
            && proposal.output.verified_sources.ledger_facts.is_empty()
            && witness.header.cursor == c.cursor
            && witness
                .related_images
                .iter()
                .any(|p| p.key == c.author.image.to_string() && p.value == proposal.image),
        "native typed actual source/proof/absence changed",
    )?;
    metadata(&mut input.budget, 512)?;
    refs::require(
        refs::descriptor(adapter.as_ref())? == c.codec
            && header_digest(&witness.header, &mut input.budget)? == proposal.header_digest,
        "native typed domain profile/header changed",
    )?;
    let profile = adapter
        .persistence_descriptor()
        .ok_or_else(|| refs::invalid("native typed current profile absent"))?;
    refs::require(
        profile == c.profile
            && profile.operations.contains(&action.operation.as_str())
            && root.schema() == profile.working_schema,
        "native typed current operation unavailable",
    )?;
    let Some(super::super::reference_domain_full::PreparedDomainAction::Typed(_)) =
        &proposal.output.domain
    else {
        return Err(refs::invalid(
            "native typed result already consumed or not typed",
        ));
    };
    let upper = super::super::reference_domain_full::scoped_typed_quote(
        root.as_ref(),
        action,
        input.request_bytes,
        &mut input.budget,
        || {
            adapter
                .typed_action_upper_bound(
                    *asset,
                    root.as_ref(),
                    copy.revision,
                    action,
                    input.request_bytes,
                )?
                .ok_or_else(|| refs::invalid("native typed current producer bound absent"))
        },
    )??;
    refs::require(
        upper == proposal.paid_typed
            && upper.work_units <= refs::Budget::HOT_WORK_UNITS
            && upper.staged_bytes <= refs::Budget::HOT_STAGED_BYTES
            && upper.resident_bytes <= refs::Budget::HOT_RESIDENT_BYTES,
        "native typed current upper changed or exceeds original Hot",
    )?;
    let retained = root
        .retained_root_upper_bound()
        .ok_or_else(|| refs::invalid("native typed retained bound absent"))?;
    refs::require(
        retained > 0 && retained <= refs::Budget::COLD_RESIDENT_BYTES,
        "native typed current retained bound invalid",
    )?;
    // This new protocol also measures the original borrowed validator itself.
    // Pay its input scan before the measurement, independently of the upper
    // hook's existing opt-in input-work contract above.
    input.budget.work(input.request_bytes)?;
    let work = super::super::reference_domain_full::measure_borrowed_action_validation_work(
        action, retained,
    )?
    .checked_mul(4)
    .and_then(|n| n.checked_add(input.request_bytes.checked_mul(4)?))
    .ok_or_else(|| refs::budget("native typed current validator work"))?;
    crate::domain_preparation::escrow(
        &mut input.budget,
        refs::BudgetAllowance {
            visits: 0,
            logical_io: 0,
            work: upper.work_units,
            stage: upper.staged_bytes,
            resident: upper.resident_bytes,
        },
        |scope| {
            scope.work(work)?;
            adapter.validate_persistent_action(*asset, root.as_ref(), copy.revision, action)
        },
    )?;
    session.authorize_requirement(
        &input.request.command.principal,
        &crate::AuthorizationRequirement::asset(
            &session.state.catalog,
            "project.domain.edit",
            *asset,
        ),
    )?;
    proposal.physical.validate(runtime)
}
