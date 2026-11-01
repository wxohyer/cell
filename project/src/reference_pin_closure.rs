//! 精确版本依赖的有界传递闭包；领域只解释正文，Project统一读取与保留所有role。
use super::*;
use crate::reference_format as refs;

pub(crate) struct PinnedClosure {
    pub blobs: Vec<db::BlobReference>,
    pub assets: BTreeSet<db::AssetId>,
    pub sources: crate::ProjectDomainDescriptors,
}

pub(crate) async fn resolve<S: AsyncStorage>(
    storage: &S,
    pending: &refs::ObjectBatch,
    state: &ProjectResourceState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    references: &[crate::ProjectDomainAssetReference],
    principal: Option<&PrincipalContext>,
    budget: &mut refs::Budget,
) -> Result<PinnedClosure, ProjectCommandError> {
    super::reference_dependencies::validate_known(&state.catalog, references, budget)?;
    let upper = ((references.len() as u64) + 1)
        .checked_mul(2048)
        .ok_or_else(|| refs::budget("pin queue allocation upper"))?;
    budget.work(upper)?;
    budget.stage(upper)?;
    budget.resident(upper)?;
    let mut queue: std::collections::VecDeque<_> = references
        .iter()
        .filter_map(|reference| {
            reference
                .pinned_revision
                .map(|revision| (reference.asset, revision))
        })
        .collect();
    let mut seen = BTreeSet::new();
    let mut assets = BTreeSet::new();
    let mut blobs = Vec::new();
    let mut descriptor_bytes = 0u64;
    let mut descriptors = Vec::new();
    let mut descriptor_adapters = Vec::new();
    let mut reference_count = references.len();
    while let Some((owner, revision)) = queue.pop_front() {
        budget.work(512)?;
        if !seen.insert((owner, revision)) {
            continue;
        }
        refs::require(
            seen.len() <= crate::IMPORT_GRAPH_REFERENCES,
            "pin transitive exact version bound",
        )?;
        let record = state
            .catalog
            .revisions
            .get(&revision)
            .filter(|record| record.id == revision && record.asset_id == owner)
            .ok_or_else(|| refs::invalid("pin transitive exact revision owner"))?;
        let asset = state
            .catalog
            .assets
            .get(&owner)
            .or_else(|| state.catalog.retired_assets.get(&owner))
            .ok_or_else(|| refs::invalid("pin transitive known resource"))?;
        if let Some(principal) = principal {
            crate::external_plan::authorize(state, principal, "asset.view", Some(owner))?;
        }
        assets.insert(owner);
        let auxiliary = super::reference_dependencies::auxiliary(&record.blobs, budget)?;
        let content = record
            .blobs
            .iter()
            .find(|blob| blob.role == "content")
            .ok_or_else(|| refs::invalid("pin transitive primary role"))?;
        descriptor_bytes = descriptor_bytes
            .checked_add(content.len)
            .ok_or_else(|| refs::budget("pin descriptor byte total"))?;
        refs::require(
            content.len <= crate::IMPORT_DESCRIPTOR_BYTES as u64 && descriptor_bytes <= 64 << 20,
            "pin descriptor cumulative byte bound",
        )?;
        let reference = refs::ObjectRef {
            role: refs::Role::RawBody,
            version: refs::VERSION,
            project: state.catalog.project_id,
            digest: content.blob,
            length: content.len,
        };
        let source = refs::read_mixed_raw(
            storage,
            pending,
            &reference,
            state.catalog.project_id,
            budget,
        )
        .await?;
        let mut adapters = domains
            .iter()
            .filter(|adapter| adapter.supports(&asset.kind));
        let adapter = adapters
            .next()
            .ok_or_else(|| refs::invalid("pin descriptor registered domain missing"))?;
        refs::require(adapters.next().is_none(), "pin descriptor ambiguous domain")?;
        crate::domain_preparation::prepare_environment(adapter.as_ref(), budget)?;
        let next = crate::domain_preparation::with_open_budget(
            adapter.as_ref(),
            owner,
            source.as_slice(),
            budget,
            |job, bytes, bounded| {
                if !bounded {
                    let native = (bytes.len() as u64)
                        .checked_mul(32)
                        .and_then(|n| n.checked_add(65536))
                        .ok_or_else(|| refs::budget("pin descriptor decode native upper"))?;
                    job.work(native)?;
                    job.stage(native)?;
                    job.resident(native)?;
                }
                adapter.validate_document(bytes)?;
                let root = adapter
                    .open_working_state(owner, bytes)?
                    .ok_or_else(|| refs::invalid("pin descriptor typed root missing"))?;
                let refs = root.referenced_assets();
                let upper = ((refs.len() as u64) + 1).checked_mul(2048).ok_or_else(|| {
                    crate::reference_format::budget("pin descriptor outgoing native upper")
                })?;
                job.work(upper)?;
                job.stage(upper)?;
                job.resident(upper)?;
                Ok((refs.to_vec(), root.preparation_metrics()))
            },
        )?;
        super::reference_dependencies::validate_known(&state.catalog, &next, budget)?;
        reference_count = reference_count
            .checked_add(next.len())
            .ok_or_else(|| refs::budget("pin outgoing count"))?;
        refs::require(
            reference_count <= crate::IMPORT_GRAPH_REFERENCES,
            "pin transitive total edge bound",
        )?;
        for target in next {
            if let Some(revision) = target.pinned_revision {
                queue.push_back((target.asset, revision));
            }
        }
        budget.work(content.len)?;
        budget.stage(content.len)?;
        budget.resident(content.len)?;
        descriptors.push(crate::domain_relations::ProjectDomainDescriptor {
            asset: owner,
            revision,
            kind: asset.kind.clone(),
            hash: content.blob,
            bytes: Arc::from(source.as_slice()),
        });
        descriptor_adapters.push((owner, revision, adapter.clone()));
        refs::verify_auxiliary(
            storage,
            pending,
            state.catalog.project_id,
            owner,
            Some(revision),
            &asset.kind,
            &source,
            &auxiliary,
            adapter.as_ref(),
            budget,
        )
        .await?;
        let upper = record
            .blobs
            .iter()
            .try_fold(0u64, |total, blob| {
                total.checked_add(
                    ((std::mem::size_of::<db::BlobReference>() + blob.role.len() + 64) as u64) * 16,
                )
            })
            .ok_or_else(|| refs::budget("pin result native upper"))?;
        budget.work(upper)?;
        budget.stage(upper)?;
        budget.resident(upper)?;
        blobs.extend(record.blobs.iter().cloned());
        refs::require(
            blobs.len() <= crate::IMPORT_GRAPH_REFERENCES,
            "pin result complete role count",
        )?;
    }
    budget.work(descriptor_bytes)?;
    let sources = crate::ProjectDomainDescriptors::from_verified_package(
        state.catalog.project_id,
        Vec::new(),
        descriptors,
    )?;
    for (owner, revision, adapter) in &descriptor_adapters {
        let source = sources
            .get(*owner, Some(*revision))
            .ok_or_else(|| refs::invalid("pin complete descriptor source missing"))?;
        crate::domain_preparation::prepare_environment(adapter.as_ref(), budget)?;
        match adapter.validate_relations(*owner, &source.bytes, &sources)? {
            crate::ProjectDomainRelationCheck::Complete => {}
            crate::ProjectDomainRelationCheck::RequireAuthor(references)
                if references
                    .iter()
                    .any(|reference| reference.pinned_revision.is_none()) =>
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "historical pinned relation requires a floating author source outside the exact descriptor profile",
                ));
            }
            crate::ProjectDomainRelationCheck::Require(references)
                if references
                    .iter()
                    .any(|reference| reference.pinned_revision.is_none()) =>
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "historical pinned relation requires an explicit exact dependency source",
                ));
            }
            _ => {
                return Err(refs::invalid(
                    "historical pinned relation did not consume its declared complete exact descriptor closure",
                ));
            }
        }
    }
    blobs.sort_by(|a, b| (&a.role, a.blob, a.len).cmp(&(&b.role, b.blob, b.len)));
    blobs.dedup();
    refs::require(
        blobs.len() <= 512,
        "pin complete closure existing ledger/frame fanout",
    )?;
    Ok(PinnedClosure {
        blobs,
        assets,
        sources,
    })
}
