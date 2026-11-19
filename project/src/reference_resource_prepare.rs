//! 原来源的一次异步资源准备；不持live Session锁、不创建第二作者/发布者。
use super::*;
use crate::reference_format as refs;
use db::AssetId;
#[path = "reference_native_typed_source.rs"]
mod native_typed_source;

pub(crate) struct ReferenceResourceTask {
    pub(super) input: Box<ResourcePreparationInput>,
}
pub(crate) struct ReferenceResourceCompletion {
    pub(super) input: Box<ResourcePreparationInput>,
    pub(super) result: Result<ResourcePreparationOutput, ProjectCommandError>,
}
/// 只在原作业创建时消耗一次的分配器；续接拿到的是两个 Budget，不保留可再充值的 token。
struct ResourcePreparationBudgets {
    semantic: refs::Budget,
    history: refs::Budget,
}
impl ResourcePreparationBudgets {
    fn new() -> Result<Self, ProjectCommandError> {
        let (semantic, history) = refs::Budget::reference_preparation()?;
        Ok(Self { semantic, history })
    }
    fn allocate(
        mut self,
        metadata_owners: Option<(usize, usize)>,
    ) -> Result<(refs::Budget, refs::Budget), ProjectCommandError> {
        if let Some((active_bound, saved)) = metadata_owners {
            if active_bound > refs::MAX_ACTIVE_AUTHORS || saved > refs::MAX_ACTIVE_AUTHORS {
                return Err(refs::budget("resource metadata owner profile"));
            }
            // 仅新多 owner 资源元数据转移同一原池的 visit 额度；不改变 Hot、字节轴或总额。
            if active_bound > 2 || saved > 2 {
                let rows = active_bound
                    .checked_add(saved)
                    .ok_or_else(|| refs::budget("resource metadata row count"))?;
                let visits = (rows as u64)
                    .checked_mul(128)
                    .and_then(|n| n.checked_add(256))
                    .ok_or_else(|| refs::budget("resource metadata visit bound"))?;
                refs::require(visits <= 4352, "resource metadata visit cap")?;
                self.semantic
                    .fund_from(&mut self.history, visits, 0, 0, 0, 0)?;
            }
        }
        Ok((self.semantic, self.history))
    }
}

pub(super) struct ResourcePreparationInput {
    pub(super) hot_typed_settled: bool,
    pub ticket: super::reference_maintenance::ReferenceMaintenanceTicket,
    pub request: ProjectSessionEditRequest,
    pub request_bytes: u64,
    pub source: ProjectResourceState,
    pub domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    pub at: chrono::DateTime<chrono::Utc>,
    pub change_id: db::ChangeSetId,
    pub pending: refs::ObjectBatch,
    rows: Vec<refs::WalReservation>,
    prefix: Option<refs::FrozenPrefixProjection>,
    pub author: refs::Index,
    pub saved: refs::Index,
    pub images: refs::Index,
    pub owners: BTreeMap<AssetId, refs::AuthorOwner>,
    pub selections: BTreeMap<AssetId, refs::SavedOwner>,
    pub roots: refs::ResourceMetadataRoots,
    pub roots_archive: Arc<refs::ResourceArchive>,
    pub budget: refs::Budget,
    pub history_budget: refs::Budget,
    pub physical_read: Option<refs::PhysicalReadCapture>,
    pub import: Option<super::reference_import::ReferenceImportInput>,
    pub(super) clean_saved_entrypoint: Option<Arc<refs::CleanSavedEntrypointSource>>,
    native_typed_source: Option<native_typed_source::Capture>,
}
pub(super) enum ResourcePreparationOutput {
    /// 无CAS/成员证明信用，仅原RAM typed语义；完整Saved身份在完成端再核。
    SavedPresentTyped(SavedPresentTypedProposal),
    /// Born-unsaved ordinary typed edit: actual memory author plus freshly
    /// verified complete source metadata. No archive/history reducer credit.
    BornUnsavedTyped(native_typed_source::Proposal),
    /// 其它所有路径沿原完整witness，不能用OptionNone绕过。
    WithWitness(ResourceProposalOutput),
}
pub(super) struct SavedPresentTypedProposal {
    pub owner: AssetId,
    pub author: refs::AuthorOwner,
    pub saved: refs::SavedOwner,
    pub root: crate::ProjectDocumentRootId,
    pub applied: Option<crate::ProjectDomainDeltaResult>,
    pub physical: refs::PhysicalReadObservation,
}
impl ResourcePreparationOutput {
    pub(super) fn is_resource_proposal(&self) -> bool {
        matches!(self, Self::WithWitness(output) if output.proposal.is_some())
    }

    pub(super) fn into_witness(self) -> Result<ResourceProposalOutput, ProjectCommandError> {
        match self {
            Self::WithWitness(output) => Ok(output),
            Self::BornUnsavedTyped(output) => Ok(output.output),
            Self::SavedPresentTyped(_) => Err(refs::invalid(
                "typed RAM proposal cannot replace mandatory resource witness",
            )),
        }
    }
    pub(super) fn witness(&self) -> Result<&ResourceProposalOutput, ProjectCommandError> {
        match self {
            Self::WithWitness(output) => Ok(output),
            Self::BornUnsavedTyped(output) => Ok(&output.output),
            Self::SavedPresentTyped(_) => Err(refs::invalid(
                "SavedAbsent requires original complete witness",
            )),
        }
    }
    pub(super) fn take_domain(
        &mut self,
    ) -> Result<Option<super::reference_domain_full::PreparedDomainAction>, ProjectCommandError>
    {
        match self {
            Self::WithWitness(output) => Ok(output.domain.take()),
            Self::BornUnsavedTyped(output) => Ok(output.output.domain.take()),
            Self::SavedPresentTyped(output) => Ok(Some(
                super::reference_domain_full::PreparedDomainAction::Typed(
                    output
                        .applied
                        .take()
                        .ok_or_else(|| refs::invalid("typed RAM proposal already consumed"))?,
                ),
            )),
        }
    }
}
pub(super) struct ResourceProposalOutput {
    pub proposal: Option<ProjectChangeSet>,
    pub domain: Option<super::reference_domain_full::PreparedDomainAction>,
    pub verified_sources: refs::ObjectBatch,
    pub witness: refs::FrozenResourceSource,
    pub allocation: Option<refs::ResourceAllocation>,
    pub copy: Option<crate::copy::PreparedReferenceCopy>,
    pub content_bytes: BTreeMap<db::BlobId, Arc<[u8]>>,
    pub import: Option<super::reference_import::ImportPreparedProof>,
    pub pinned_content: BTreeMap<AssetId, Vec<db::BlobReference>>,
    pub resource_output_bound: Option<u64>,
    pub prepared_canonical: Option<super::reference_domain_resource::PreparedCanonical>,
}
impl ReferenceResourceTask {
    #[cfg(test)]
    pub(crate) fn preparation_allowance_for_test(
        &self,
    ) -> (refs::BudgetAllowance, refs::BudgetAllowance) {
        (
            self.input.budget.remaining_allowance(),
            self.input.history_budget.remaining_allowance(),
        )
    }
    pub(crate) async fn run<S: AsyncStorage>(mut self, storage: &S) -> ReferenceResourceCompletion {
        let result = match bounded_resource_future(self.input.as_mut(), |input| {
            run_original(storage, input)
        }) {
            Ok(future) => future.await,
            Err(error) => Err(error),
        };
        ReferenceResourceCompletion {
            input: self.input,
            result,
        }
    }
}
fn bounded_resource_future<'a, F: std::future::Future>(
    input: &'a mut ResourcePreparationInput,
    create: impl FnOnce(&'a mut ResourcePreparationInput) -> F,
) -> Result<std::pin::Pin<Box<F>>, ProjectCommandError> {
    let bytes = std::mem::size_of::<F>()
        .checked_add(std::mem::size_of::<std::pin::Pin<Box<F>>>())
        .and_then(|n| n.checked_add(2 * std::mem::size_of::<usize>()))
        .ok_or_else(|| refs::budget("resource future container overflow"))?;
    if bytes > 32 * 1024 {
        return Err(refs::budget(
            "resource future exceeds original 32KiB container limit",
        ));
    }
    input.budget.work(bytes as u64)?;
    input.budget.stage(bytes as u64)?;
    input.budget.resident(bytes as u64)?;
    Ok(Box::pin(create(input)))
}

use super::reference_domain_full::phase_error;

async fn run_original<S: AsyncStorage>(
    storage: &S,
    input: &mut ResourcePreparationInput,
) -> Result<ResourcePreparationOutput, ProjectCommandError> {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    let _trace_scope = refs::Budget::visit_scope_for_test("resource.prepare");
    let project = input.source.catalog.project_id;
    let resource_action = super::reference_domain_resource::supports(
        &input.source,
        &input.request.command.command,
        &input.domains,
    )?;
    let attempt = super::reference_domain_full::try_typed_before_witness(input)?;
    let attempt = match attempt {
        super::reference_domain_full::DomainTypedAttempt::Typed {
            applied,
            paid_typed,
        } => {
            let ProjectCommand::ApplySemanticAction { asset, .. } = &input.request.command.command
            else {
                return Err(refs::invalid("typed attempt action"));
            };
            let owner = *asset;
            if let Some(saved) = input.selections.get(&owner).cloned() {
                let author = input
                    .owners
                    .get(&owner)
                    .cloned()
                    .ok_or_else(|| refs::invalid("typed RAM author owner"))?;
                let root = input
                    .source
                    .working_copies
                    .get(&owner)
                    .ok_or_else(|| refs::invalid("typed RAM source root"))?
                    .bytes
                    .root_identity();
                let capture = input
                    .physical_read
                    .clone()
                    .ok_or_else(|| refs::invalid("typed RAM physical capture missing"))?;
                let physical = capture.observe(storage, &mut input.budget).await?;
                return Ok(ResourcePreparationOutput::SavedPresentTyped(
                    SavedPresentTypedProposal {
                        owner,
                        author,
                        saved,
                        root,
                        applied: Some(applied),
                        physical,
                    },
                ));
            }
            // Absent仍须完整来源证明，但保留同一次prepare结果/A，不二次调用。
            super::reference_domain_full::DomainTypedAttempt::Typed {
                applied,
                paid_typed,
            }
        }
        other => other,
    };
    let completion = input
        .prefix
        .take()
        .ok_or_else(|| refs::invalid("resource source projection already consumed"))?
        .drive()
        .await
        .map_err(|e| phase_error("resource original prefix", e))?;
    refs::require(
        completion.source() == *input.ticket.live_source(),
        "resource projection original LiveSource",
    )?;
    let source = completion.projection_source()?.state;
    // 真正原prefix的派生对象；只供immutable读取，不能把整批当新effect的CAS信用。
    for row in &input.rows {
        let projected = row
            .projected()
            .ok_or_else(|| refs::invalid("resource original prefix incomplete"))?;
        input
            .pending
            .merge_charged(&projected.objects, &mut input.budget)?;
    }
    let header: refs::StateRoot = refs::read_mixed(
        storage,
        &input.pending,
        &source,
        project,
        refs::Role::StateRoot,
        &mut input.budget,
    )
    .await?;
    refs::require(
        header.folders.as_ref() == Some(&input.roots.folders)
            && header.cursor == input.request.expected
            && header.catalog == input.roots.catalog
            && header.archive == input.roots.archive
            && header.settings == input.roots.settings,
        "resource original exact StateRoot context",
    )?;
    let mut proof_objects = refs::ObjectBatch::default();
    let author =
        input
            .author
            .complete_leaf_memberships(project, &mut proof_objects, &mut input.budget)?;
    let saved =
        input
            .saved
            .complete_leaf_memberships(project, &mut proof_objects, &mut input.budget)?;
    refs::require(
        author.len() == input.owners.len() && saved.len() == input.selections.len(),
        "resource complete owner membership source count",
    )?;
    input.budget.work(
        ((author.len() + saved.len()) as u64)
            .checked_mul(64)
            .ok_or_else(|| refs::budget("resource membership key work"))?,
    )?;
    refs::require(
        author
            .iter()
            .zip(input.owners.keys())
            .all(|(proof, owner)| proof.key.parse::<AssetId>().ok() == Some(*owner))
            && saved
                .iter()
                .zip(input.selections.keys())
                .all(|(proof, owner)| proof.key.parse::<AssetId>().ok() == Some(*owner)),
        "resource complete owner membership source keys",
    )?;
    input
        .pending
        .merge_charged(&proof_objects, &mut input.budget)?;
    let mut related = BTreeSet::new();
    match &input.request.command.command {
        ProjectCommand::ApplySemanticAction { asset, .. } => {
            if let Some(owner) = input.owners.get(asset) {
                related.insert(owner.image);
            }
        }
        ProjectCommand::ImportResourceGraph { .. } => {
            related.extend(input.owners.values().map(|owner| owner.image));
        }
        ProjectCommand::DuplicateAssets { assets, .. } => {
            for asset in assets {
                if let Some(owner) = input.owners.get(asset) {
                    related.insert(owner.image);
                }
            }
        }
        ProjectCommand::DeleteEntries { targets } => {
            let has_asset = input.source.catalog.assets.values().any(|asset| {
                targets.iter().any(|target| match target {
                    crate::ProjectEntryRef::Asset { id } => *id == asset.id,
                    crate::ProjectEntryRef::Folder { path } => asset
                        .path
                        .as_str()
                        .strip_prefix(path.as_str())
                        .is_some_and(|s| s.starts_with('/')),
                    _ => false,
                })
            });
            if has_asset {
                related.extend(input.owners.values().map(|owner| owner.image));
            }
        }
        ProjectCommand::RestoreEntries { targets } => {
            for tomb in &input.source.tombstones {
                if targets.contains(&tomb.target) {
                    for id in &tomb.assets {
                        for row in input.roots_archive.entries.iter().flat_map(|e| &e.owners) {
                            if row.author.owner == *id {
                                related.insert(row.author.image);
                            }
                        }
                    }
                }
            }
        }
        ProjectCommand::SetEntrypoint {
            asset: Some(asset), ..
        } => {
            if let Some(owner) = input.owners.get(asset) {
                related.insert(owner.image);
            }
        }
        _ => {}
    }
    refs::require(
        related.len() <= refs::MAX_OWNER_SET_DIFFERENCES,
        "resource related source image bound",
    )?;
    // source已由原prefix完成端和实际StateRoot绑定；Images只查真实需要的CAS路径，
    // 不把RAM索引投影的字节混入原pending，也不加载无关历史Images sibling。
    let warm_images = refs::warm_image_lookup::WarmImageLookup::new(
        project,
        &source,
        &header.images,
        &mut input.budget,
    )?;
    let proof_slots = related
        .len()
        .checked_mul(2)
        .and_then(|n| n.checked_add(8))
        .ok_or_else(|| refs::budget("resource related proof capacity"))?;
    let mut proof_native = refs::native_allocation::Native(0);
    proof_native
        .vector::<refs::IndexMembership>(proof_slots)
        .ok_or_else(|| refs::budget("resource related proof allocation"))?;
    input.budget.work(proof_native.0)?;
    input.budget.stage(proof_native.0)?;
    input.budget.resident(proof_native.0)?;
    let mut related_images = Vec::new();
    related_images
        .try_reserve_exact(related.len())
        .map_err(|_| refs::budget("resource related proof allocation failed"))?;
    refs::require(
        related_images.capacity() <= proof_slots,
        "resource related proof controlled capacity",
    )?;
    for image in related {
        let key = refs::warm_image_lookup::image_key(image, &mut input.budget)?;
        related_images.push(
            warm_images
                .proof_bounded(storage, &input.pending, &key, &mut input.budget)?
                .await?,
        );
    }
    let witness = refs::FrozenResourceSource {
        source,
        header,
        author,
        saved,
        related_images,
    };
    let verified = {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let _scope = refs::Budget::visit_scope_for_test("resource.verify_source");
        refs::verify_resource_source(
            storage,
            &input.pending,
            project,
            &witness,
            &mut input.budget,
        )
        .await
        .map_err(|e| phase_error("resource frozen source verification", e))?
    };
    // The current author root was captured by this actual Session, not supplied
    // by a resource state DTO. Source tables/absence/image metadata were freshly
    // authenticated above. Ordinary local typed edits need no reconstruction of
    // the already accepted author history merely because Saved is absent.
    let attempt = if let super::reference_domain_full::DomainTypedAttempt::Typed {
        applied,
        paid_typed,
    } = attempt
    {
        if let Some(output) = native_typed_source::prepare(
            storage,
            input,
            &witness,
            &verified,
            paid_typed,
            resource_action,
        )
        .await?
        {
            return Ok(ResourcePreparationOutput::BornUnsavedTyped(
                output.with_applied(applied, witness),
            ));
        }
        super::reference_domain_full::DomainTypedAttempt::Typed {
            applied,
            paid_typed,
        }
    } else {
        attempt
    };
    let pin_capture = if resource_action {
        let ProjectCommand::ApplySemanticAction { asset, .. } = &input.request.command.command
        else {
            unreachable!()
        };
        let owner = input
            .owners
            .get(asset)
            .ok_or_else(|| refs::invalid("resource pin capture original owner"))?;
        let copy = input
            .source
            .working_copies
            .get(asset)
            .ok_or_else(|| refs::invalid("resource pin capture original body"))?;
        Some(super::reference_domain_resource::ResourcePinsRequest {
            command_id: input.request.command.command_id,
            source_cursor: input.request.expected,
            change_id: input.change_id,
            owner: *asset,
            image: owner.image,
            revision: owner.revision,
            before_root: copy.bytes.root_identity(),
        })
    } else {
        None
    };
    let (mut verified_sources, verified_pins, reused_saved_entrypoint) = {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let _scope = refs::Budget::visit_scope_for_test("resource.archive_context");
        let clean_saved = input.clean_saved_entrypoint.as_deref().and_then(|proof| {
            let copy = input.source.working_copies.get(&proof.owner())?;
            Some((proof, copy, &verified))
        });
        refs::verify_resource_archive_context(
            storage,
            &input.pending,
            project,
            &witness.source,
            &witness.header,
            verified.catalog.as_ref(),
            &input.domains,
            &witness.related_images,
            warm_images,
            pin_capture,
            clean_saved,
            &mut input.budget,
        )
        .await
        .map_err(|e| phase_error("resource archive context verification", e))?
    };
    if !reused_saved_entrypoint {
        input.clean_saved_entrypoint = None;
    }
    if matches!(
        input.request.command.command,
        ProjectCommand::ImportResourceGraph { .. }
    ) {
        return super::reference_import::prepare_import_proposal(
            storage,
            input,
            verified_sources,
            witness,
        )
        .await
        .map(ResourcePreparationOutput::WithWitness);
    }
    if resource_action
        && !matches!(
            attempt,
            super::reference_domain_full::DomainTypedAttempt::Typed { .. }
        )
    {
        let prepared = super::reference_domain_resource::prepare(
            storage,
            &input.pending,
            &input.source,
            &input.request,
            &input.domains,
            &input.owners,
            Some(&witness),
            verified_pins,
            input.change_id,
            &mut input.budget,
        )
        .await
        .map_err(|e| phase_error("resource action proposal prepare", e))?;
        let ProjectCommand::ApplySemanticAction { asset, .. } = input.request.command.command
        else {
            unreachable!()
        };
        return Ok(ResourcePreparationOutput::WithWitness(
            ResourceProposalOutput {
                proposal: Some(prepared.proposal),
                domain: None,
                verified_sources,
                witness,
                allocation: None,
                copy: None,
                content_bytes: BTreeMap::new(),
                import: None,
                pinned_content: [(asset, prepared.pins)].into_iter().collect(),
                resource_output_bound: Some(prepared.output_bound),
                prepared_canonical: Some(prepared.canonical),
            },
        ));
    }
    if matches!(
        input.request.command.command,
        ProjectCommand::ApplySemanticAction { .. }
    ) {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let _scope = refs::Budget::visit_scope_for_test("resource.domain_prepare");
        let domain = super::reference_domain_full::prepare_after_witness(
            storage,
            input,
            &witness,
            &mut verified_sources,
            attempt,
        )
        .await?;
        return Ok(ResourcePreparationOutput::WithWitness(
            ResourceProposalOutput {
                proposal: None,
                domain,
                verified_sources,
                witness,
                allocation: None,
                copy: None,
                content_bytes: BTreeMap::new(),
                import: None,
                pinned_content: BTreeMap::new(),
                resource_output_bound: None,
                prepared_canonical: None,
            },
        ));
    }
    let (mut proposal, allocation, copy) = match &input.request.command.command {
        ProjectCommand::CreateAsset { .. } => {
            let allocation = Some(refs::ResourceAllocation::Create {
                asset: super::reference_resources::reference_create_asset_id(
                    input.request.command.command_id,
                ),
            });
            (
                super::reference_asset_creation::prepare_reference_create(
                    &input.source,
                    &input.request.command,
                    &input.domains,
                    input.at,
                    input.change_id,
                    &mut input.budget,
                )?,
                allocation,
                None,
            )
        }
        ProjectCommand::DuplicateAssets { .. } => {
            let package = super::reference_asset_copy::prepare_reference_copy(
                storage,
                &input.source,
                &input.request.command,
                &input.domains,
                &input.pending,
                &input.owners,
                input.at,
                &mut input.budget,
            )
            .await?;
            let allocation = Some(super::reference_resources::copy_allocation(
                &package.identity_map,
            ));
            let proposal = super::reference_resources::normalize_copy_proposal(
                &input.source,
                package.proposal.clone(),
                &mut input.budget,
            )?;
            (proposal, allocation, Some(package))
        }
        _ => (
            super::reference_asset_lifecycle::prepare_reference_lifecycle(
                &input.source,
                &input.request.command,
                input.at,
                input.change_id,
                &mut input.budget,
            )?,
            None,
            None,
        ),
    };
    // 删除的剩余正文是真实关系source，不能借metadata表把dirty引用藏到旧saved基线。
    let mut candidate = input.source.clone();
    use db::ReversibleOperation;
    proposal
        .clone()
        .apply(&mut candidate)
        .map_err(operation_error)?;
    let mut footprint: BTreeSet<_> = proposal.affected_assets.iter().copied().collect();
    if matches!(
        input.request.command.command,
        ProjectCommand::DeleteEntries { .. }
    ) && input
        .source
        .catalog
        .assets
        .keys()
        .any(|id| !candidate.catalog.assets.contains_key(id))
    {
        footprint.extend(input.source.catalog.assets.keys().copied());
    }
    let mut pinned_content = BTreeMap::new();
    let mut closure_reads = BTreeSet::new();
    let mut closure_objects = refs::ObjectBatch::default();
    closure_objects.merge_charged(&input.pending, &mut input.budget)?;
    for bytes in proposal.new_objects().values() {
        closure_objects.raw(project, Arc::from(bytes.as_slice()), &mut input.budget)?;
    }
    for id in footprint {
        let state = if candidate.catalog.assets.contains_key(&id) {
            &candidate
        } else {
            &input.source
        };
        let Some(copy) = state.working_copies.get(&id) else {
            continue;
        };
        let adapter = refs::adapter(state, id, &input.domains)?;
        if let Some(proof) = input
            .clean_saved_entrypoint
            .as_deref()
            .filter(|proof| proof.owner() == id)
        {
            refs::require(
                candidate.catalog.assets.contains_key(&id)
                    && proof.matches_copy(copy)
                    && proof.matches_adapter(adapter),
                "Saved entrypoint unchanged resource footprint",
            )?;
            let root = copy
                .bytes
                .working_state()
                .ok_or_else(|| refs::invalid("Saved entrypoint footprint root missing"))?;
            super::reference_dependencies::validate_current_owner(
                &state.catalog,
                id,
                adapter.domain().as_str(),
                root.referenced_assets(),
                &mut input.budget,
            )?;
            continue;
        }
        let descriptor = adapter
            .persistence_descriptor()
            .ok_or_else(|| refs::invalid("resource source codec unavailable"))?;
        let upper = copy.bytes.size_upper_bound() as u64;
        refs::require(
            upper <= descriptor.max_body_bytes,
            "resource source body bound",
        )?;
        input.budget.work(
            upper
                .checked_mul(4)
                .ok_or_else(|| refs::budget("resource validation work"))?,
        )?;
        input.budget.stage(
            upper
                .checked_mul(2)
                .ok_or_else(|| refs::budget("resource validation stage"))?,
        )?;
        input.budget.resident(upper)?;
        let bytes = copy.bytes.materialize(descriptor.max_body_bytes as usize)?;
        adapter.validate_document(&bytes)?;
        crate::domain_preparation::prepare_environment(adapter.as_ref(), &mut input.budget)?;
        let references = adapter.referenced_assets(&bytes)?;
        super::reference_dependencies::validate_current_owner(
            &state.catalog,
            id,
            adapter.domain().as_str(),
            &references,
            &mut input.budget,
        )?;
        if !input.source.catalog.assets.contains_key(&id)
            && candidate.catalog.assets.contains_key(&id)
        {
            let closure = super::reference_pin_closure::resolve(
                storage,
                &closure_objects,
                &candidate,
                &input.domains,
                &references,
                Some(&input.request.command.principal),
                &mut input.budget,
            )
            .await?;
            closure_reads.extend(closure.assets);
            pinned_content.insert(id, closure.blobs);
        }
    }
    proposal = proposal.with_source_reads(&candidate.catalog, closure_reads);
    let mut content_bytes = BTreeMap::new();
    if let Some(package) = &copy {
        let new_objects = package.proposal.new_objects();
        for (state, row) in package
            .source_contents
            .iter()
            .map(|row| (&input.source, row))
            .chain(package.output_contents.iter().map(|row| (&candidate, row)))
        {
            if content_bytes.contains_key(&row.content.blob) {
                continue;
            }
            input.budget.stage(row.content.len)?;
            input.budget.resident(row.content.len)?;
            if let Some(bytes) = package.verified_bytes.get(&row.content.blob) {
                input.budget.work(bytes.len() as u64)?;
                refs::require(
                    bytes.len() as u64 == row.content.len
                        && db::BlobId::for_bytes(bytes) == row.content.blob,
                    "copy same-job validated bytes exact identity",
                )?;
                content_bytes.insert(row.content.blob, bytes.clone());
                continue;
            }
            let bytes = if row.revision.is_none() {
                let copy = state
                    .working_copies
                    .get(&row.owner)
                    .ok_or_else(|| refs::invalid("copy actual author source unavailable"))?;
                copy.bytes.materialize(row.content.len as usize)?.to_vec()
            } else if let Some(bytes) = new_objects.get(&row.content.blob) {
                bytes.clone()
            } else {
                let reference = refs::ObjectRef {
                    role: refs::Role::RawBody,
                    version: refs::VERSION,
                    project,
                    digest: row.content.blob,
                    length: row.content.len,
                };
                refs::read_mixed_raw(
                    storage,
                    &input.pending,
                    &reference,
                    project,
                    &mut input.budget,
                )
                .await?
            };
            input.budget.work(bytes.len() as u64)?;
            refs::require(
                bytes.len() as u64 == row.content.len
                    && db::BlobId::for_bytes(&bytes) == row.content.blob,
                "copy original raw body bytes",
            )?;
            content_bytes.insert(row.content.blob, Arc::from(bytes));
        }
    }
    Ok(ResourcePreparationOutput::WithWitness(
        ResourceProposalOutput {
            domain: None,
            proposal: Some(proposal),
            verified_sources,
            witness,
            allocation,
            copy,
            content_bytes,
            import: None,
            pinned_content,
            resource_output_bound: None,
            prepared_canonical: None,
        },
    ))
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(crate) fn validate_born_unsaved_typed(
        &self,
        input: &mut ResourcePreparationInput,
        output: &ResourcePreparationOutput,
    ) -> Result<(), ProjectCommandError> {
        native_typed_source::validate(self, input, output)
    }
    pub(crate) fn capture_reference_resource_task(
        &self,
        request: &ProjectSessionEditRequest,
    ) -> Result<ReferenceResourceTask, ProjectCommandError> {
        if let Some(expired) = self.reference_author_duplicate_status(request)? {
            return Err(ProjectCommandError::new(
                if expired {
                    ProjectErrorCode::ResultDetailsExpired
                } else {
                    ProjectErrorCode::InvalidRequest
                },
                "original resource CID already settled; query original result",
            ));
        }
        if self.accepted_edit_ids.contains(&request.command.command_id) {
            return Err(refs::invalid("original resource CID already accepted"));
        }
        refs::require(
            !request.command.dry_run && request.command.merge_key.is_none(),
            "resource prepare flags",
        )?;
        let ticket = self.capture_reference_maintenance(request)?;
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("resource authority missing"))?;
        let metadata_owners =
            if super::reference_resources::is_topology_command(&request.command.command)
                || super::reference_domain_resource::supports(
                    &self.state,
                    &request.command.command,
                    &self.domain_adapters,
                )?
            {
                let active = runtime.owners.len();
                let additional = match &request.command.command {
                    ProjectCommand::CreateAsset { .. } => 1,
                    ProjectCommand::DuplicateAssets { assets, .. } => assets.len(),
                    ProjectCommand::RestoreEntries { targets } => {
                        let mut count = 0usize;
                        for tomb in &self.state.tombstones {
                            if targets.contains(&tomb.target) {
                                count = count
                                    .checked_add(tomb.assets.len())
                                    .ok_or_else(|| refs::budget("resource restore owner count"))?;
                            }
                        }
                        count
                    }
                    _ => 0,
                };
                Some((
                    active
                        .checked_add(additional)
                        .ok_or_else(|| refs::budget("resource target owner count"))?,
                    runtime.selections.len(),
                ))
            } else {
                None
            };
        let (mut budget, history_budget) =
            ResourcePreparationBudgets::new()?.allocate(metadata_owners)?;
        super::reference_folders::reserve_state(&self.state, 2, &mut budget)?;
        super::reference_settings::reserve_catalog_copy(&self.state.catalog, 2, &mut budget)?;
        let request_bytes = refs::encode(request, refs::DATA_BYTES, &mut budget)?;
        let overhead = (request_bytes.len() as u64)
            .checked_mul(4)
            .and_then(|n| {
                n.checked_add(std::mem::size_of::<ResourcePreparationInput>() as u64 + 4096)
            })
            .ok_or_else(|| refs::budget("resource task metadata"))?;
        budget.work(overhead)?;
        budget.stage(overhead)?;
        budget.resident(overhead)?;
        let (native_typed_source, physical_read) = match native_typed_source::capture(
            self,
            request,
            &mut budget,
        )? {
            Some((source, physical)) => (Some(source), Some(physical)),
            None => (
                None,
                if matches!(&request.command.command,
                ProjectCommand::ApplySemanticAction {asset,..} if runtime.selections.contains_key(asset))
                {
                    Some(runtime.capture_physical_read(&mut budget)?)
                } else {
                    None
                },
            ),
        };
        super::reference_dependencies::reserve_owner_metadata(&runtime.owners, 1, &mut budget)?;
        let mut pending = refs::ObjectBatch::default();
        pending.merge_charged(&runtime.pending, &mut budget)?;
        let rows = runtime.pending_reservations.ordered(&mut budget)?;
        let change_id = super::reference_resources::resource_change_id(
            runtime.project,
            request,
            &runtime.catalog,
            &mut budget,
        )?;
        let clean_saved_entrypoint = match &request.command.command {
            ProjectCommand::SetEntrypoint {
                role,
                asset: Some(asset),
            } if role == "main" => runtime
                .clean_saved_entrypoint
                .as_ref()
                .filter(|proof| *asset == proof.owner() && proof.matches_runtime(runtime))
                .cloned(),
            _ => None,
        };
        Ok(ReferenceResourceTask {
            input: Box::new(ResourcePreparationInput {
                hot_typed_settled: false,
                ticket,
                request: request.clone(),
                request_bytes: request_bytes.len() as u64,
                source: self.state.clone(),
                domains: self.domain_adapters.clone(),
                at: if super::reference_resources::is_topology_command(&request.command.command) {
                    chrono::Utc::now()
                } else {
                    self.state.catalog.updated_at
                },
                change_id,
                pending,
                rows,
                prefix: Some(runtime.freeze_prefix_projection()?),
                author: runtime.author.clone(),
                saved: runtime.saved.clone(),
                images: runtime.images.clone(),
                owners: runtime.owners.clone(),
                selections: runtime.selections.clone(),
                roots_archive: runtime.archive_value.clone(),
                roots: refs::ResourceMetadataRoots {
                    catalog: runtime.catalog.clone(),
                    folders: runtime.folders_ref.clone(),
                    archive: runtime.archive.clone(),
                    settings: runtime.settings.clone(),
                },
                budget,
                history_budget,
                physical_read,
                import: None,
                clean_saved_entrypoint,
                native_typed_source,
            }),
        })
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    #[test]
    fn multi_owner_metadata_visit_allocation_conserves_original_job_and_byte_axes() {
        let expected = refs::Budget::cold().remaining_allowance();
        let hot = refs::Budget::hot().remaining_allowance();
        for counts in [None, Some((2, 2)), Some((5, 3)), Some((16, 16))] {
            let original = ResourcePreparationBudgets::new().unwrap();
            let history_before = original.history.remaining_allowance();
            let (semantic, history) = original.allocate(counts).unwrap();
            let a = semantic.remaining_allowance();
            let b = history.remaining_allowance();
            assert_eq!(a.checked_add(b).unwrap(), expected);
            assert_eq!(
                (a.logical_io, a.work, a.stage, a.resident),
                (hot.logical_io, hot.work, hot.stage, hot.resident)
            );
            assert_eq!(
                (b.logical_io, b.work, b.stage, b.resident),
                (
                    history_before.logical_io,
                    history_before.work,
                    history_before.stage,
                    history_before.resident
                )
            );
            assert!(a.visits <= 4352);
            if matches!(counts, None | Some((2, 2))) {
                assert_eq!(a, hot);
            }
        }
        // 不足时拒绝，不能创建额外 cold 池或在耗尽后重置。
        let mut original = refs::Budget::hot();
        let tiny = original.take_allowance(1, 0, 0, 0, 0).unwrap();
        let result = ResourcePreparationBudgets {
            semantic: refs::Budget::hot(),
            history: tiny,
        }
        .allocate(Some((16, 16)));
        assert_eq!(result.err().unwrap().code, ProjectErrorCode::BudgetExceeded);
        assert!(
            ResourcePreparationBudgets::new()
                .unwrap()
                .allocate(Some((17, 0)))
                .is_err()
        );
    }
}
