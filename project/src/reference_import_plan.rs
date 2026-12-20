//! Import writer 与 cold 共用的候选归一、关系验证及完整精确 pin 闭包。
use super::*;
use crate::reference_format as refs;

#[allow(dead_code)]
pub(crate) struct ValidatedImportProposal {
    pub proposal: ProjectChangeSet,
    pub pinned_content: BTreeMap<db::AssetId, Vec<db::BlobReference>>,
    pub author_auxiliary: BTreeMap<db::AssetId, Vec<db::BlobReference>>,
}

pub(crate) async fn finish<S: AsyncStorage>(
    storage: &S,
    source: &ProjectResourceState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    request: &ProjectCommandRequest,
    planned: super::import_prepare::import_graph_plan::ImportGraphPlan,
    pending: &refs::ObjectBatch,
    budget: &mut refs::Budget,
) -> Result<ValidatedImportProposal, ProjectCommandError> {
    let mut objects = refs::ObjectBatch::default();
    objects.merge_charged(pending, budget)?;
    for bytes in planned.change.new_objects().values() {
        budget.stage(bytes.len() as u64)?;
        budget.resident(bytes.len() as u64)?;
        objects.raw(
            source.catalog.project_id,
            Arc::from(bytes.as_slice()),
            budget,
        )?;
    }
    let mut author_auxiliary = BTreeMap::new();
    for identity in planned.assets.values() {
        let revision = identity
            .revision
            .ok_or_else(|| refs::invalid("import allocated exact author revision missing"))?;
        let record = planned
            .change
            .operations()
            .iter()
            .find_map(|operation| match operation {
                crate::ProjectResourceOperation::SetRevisionRecord {
                    id,
                    after: Some(record),
                    ..
                } if *id == revision => Some(record.as_ref()),
                _ => None,
            })
            .ok_or_else(|| refs::invalid("import actual new author revision record missing"))?;
        refs::require(
            record.id == revision && record.asset_id == identity.asset,
            "import actual author complete revision owner",
        )?;
        author_auxiliary.insert(
            identity.asset,
            super::reference_dependencies::auxiliary(&record.blobs, budget)?,
        );
    }
    let mut proposal =
        super::reference_resources::normalize_copy_proposal(source, planned.change, budget)?;
    super::reference_folders::reserve_state(source, 1, budget)?;
    super::reference_settings::reserve_catalog_copy(&source.catalog, 1, budget)?;
    let mut candidate = source.clone();
    db::ReversibleOperation::apply(&mut proposal.clone(), &mut candidate)
        .map_err(operation_error)?;
    let evidence = crate::domain_relations::validate_candidate_with_budget(
        storage,
        &candidate,
        &request.principal,
        domains,
        &proposal.new_objects(),
        &cell_storage::OperationContext::default(),
        budget,
    )
    .await?;
    proposal = proposal.with_source_reads(&candidate.catalog, evidence.assets.iter().copied());
    proposal.relation_evidence = evidence;
    let mut pinned_content = BTreeMap::new();
    let mut extra_reads = BTreeSet::new();
    for identity in planned.assets.values() {
        let copy = candidate
            .working_copies
            .get(&identity.asset)
            .ok_or_else(|| refs::invalid("import canonical candidate body missing"))?;
        let adapter = refs::adapter(&candidate, identity.asset, domains)?;
        let bytes = copy.bytes.materialize(crate::IMPORT_DESCRIPTOR_BYTES)?;
        let upper = (bytes.len() as u64)
            .checked_mul(32)
            .and_then(|n| n.checked_add(65536))
            .ok_or_else(|| refs::budget("import reference decode native bound"))?;
        budget.work(upper)?;
        budget.stage(upper)?;
        budget.resident(upper)?;
        crate::domain_preparation::prepare_environment(adapter.as_ref(), budget)?;
        let references = adapter.referenced_assets(bytes)?;
        let closure = super::reference_pin_closure::resolve(
            storage,
            &objects,
            &candidate,
            domains,
            &references,
            Some(&request.principal),
            budget,
        )
        .await?;
        extra_reads.extend(closure.assets);
        pinned_content.insert(identity.asset, closure.blobs);
    }
    proposal = proposal.with_source_reads(&candidate.catalog, extra_reads);
    Ok(ValidatedImportProposal {
        proposal,
        pinned_content,
        author_auxiliary,
    })
}
