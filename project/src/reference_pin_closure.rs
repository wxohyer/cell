//! 精确版本依赖的有界传递闭包；领域只解释正文，Project统一读取与保留所有role。
use super::*;
use crate::reference_format as refs;

pub(crate) struct PinnedClosure {
    pub blobs: Vec<db::BlobReference>,
    pub assets: BTreeSet<db::AssetId>,
    pub sources: crate::ProjectDomainDescriptors,
}

/// Same-Images immutable exact Saved descriptor roots. This is data reuse,
/// never authorization or an author Image/root registry.
#[derive(Default)]
pub(crate) struct DescriptorRoots {
    rows: BTreeMap<(db::AssetId, db::AssetRevisionId), DescriptorRoot>,
}
struct DescriptorRoot {
    raw: refs::ObjectRef,
    kind: db::AssetKind,
    codec: refs::CodecIdentity,
    adapter: Arc<dyn ProjectDomainAdapter>,
    body: crate::ProjectDocumentBytes,
}
impl DescriptorRoots {
    fn get(
        &self,
        owner: db::AssetId,
        revision: db::AssetRevisionId,
        raw: &refs::ObjectRef,
        kind: &db::AssetKind,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        fresh: &[u8],
        b: &mut refs::Budget,
    ) -> Result<Option<Arc<dyn crate::ProjectDomainWorkingState>>, ProjectCommandError> {
        b.work(
            ((self.rows.len().max(1).ilog2() + 1) as u64)
                .checked_mul(256)
                .ok_or_else(|| refs::budget("descriptor root lookup"))?,
        )?;
        let Some(found) = self.rows.get(&(owner, revision)) else {
            return Ok(None);
        };
        if found.raw != *raw
            || found.kind != *kind
            || !Arc::ptr_eq(&found.adapter, adapter)
            || !found.body.is_materialized()
        {
            return Ok(None);
        };
        let Some(root) = found.body.working_state() else {
            return Ok(None);
        };
        let Some(profile) = adapter.persistence_descriptor() else {
            return Ok(None);
        };
        let compare = (found.codec.canonical_codec.len()
            + profile.canonical_codec.len()
            + found.codec.working_schema.len()
            + profile.working_schema.len()) as u64;
        b.work(compare)?;
        if found.codec.canonical_codec != profile.canonical_codec
            || found.codec.canonical_version != profile.canonical_version
            || found.codec.working_schema != profile.working_schema
            || found.codec.delta_version != profile.delta_version
        {
            return Ok(None);
        };
        // The retained adapter registration has an immutable domain identity.
        // Pay its one temporary SemanticName before calling the owned API;
        // the other codec fields above were compared by borrowing the profile.
        let domain_native = (found.codec.domain.len() as u64)
            .checked_mul(2)
            .and_then(|n| n.checked_add(64))
            .ok_or_else(|| refs::budget("descriptor domain temporary"))?;
        crate::domain_preparation::charge(b, domain_native, domain_native, domain_native)?;
        if adapter.domain().as_str() != found.codec.domain {
            return Ok(None);
        };

        b.work(
            (fresh.len() as u64)
                .checked_mul(2)
                .ok_or_else(|| refs::budget("descriptor root complete comparison"))?,
        )?;
        refs::require(
            found.body.materialize(raw.length as usize)? == fresh,
            "descriptor root exact fresh bytes",
        )?;
        if !crate::domain_preparation::validate_retained_open(
            adapter.as_ref(),
            owner,
            fresh,
            root.as_ref(),
            raw.digest,
            b,
        )? {
            return Ok(None);
        };
        Ok(Some(root.clone()))
    }
    fn insert(
        &mut self,
        owner: db::AssetId,
        revision: db::AssetRevisionId,
        raw: &refs::ObjectRef,
        kind: &db::AssetKind,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        root: &Arc<dyn crate::ProjectDomainWorkingState>,
        canonical: Vec<u8>,
        b: &mut refs::Budget,
    ) -> Result<(), ProjectCommandError> {
        refs::require(
            self.rows.len() < crate::IMPORT_GRAPH_REFERENCES,
            "descriptor root cache bound",
        )?;
        let Some(profile) = adapter.persistence_descriptor() else {
            return Ok(());
        };
        let Some(metrics) = root.preparation_metrics() else {
            return Ok(());
        };
        // A complete static operation schema contains its registered domain.
        // Metrics are from this already validated immutable opener, not wire.
        if metrics.static_schema_bytes == 0 {
            return Ok(());
        }
        let kind_bytes = match kind {
            db::AssetKind::Custom(text) => text.len() as u64,
            _ => 0,
        };
        let strings = (profile.canonical_codec.len() + profile.working_schema.len()) as u64;
        let text = strings
            .checked_mul(2)
            .and_then(|n| n.checked_add(kind_bytes.checked_mul(2)?))
            .and_then(|n| n.checked_add(metrics.static_schema_bytes.checked_mul(4)?))
            .and_then(|n| n.checked_add(256))
            .ok_or_else(|| refs::budget("descriptor root retained text"))?;
        let metadata = (std::mem::size_of::<DescriptorRoot>() as u64)
            .checked_add(text)
            .and_then(|n| n.checked_add(256))
            .ok_or_else(|| refs::budget("descriptor root retained header"))?;
        crate::domain_preparation::charge(b, metadata, metadata, metadata)?;
        refs::reserve_reuse_tree_insert::<(db::AssetId, db::AssetRevisionId), DescriptorRoot>(
            self.rows.len(),
            b,
        )?;
        // All ownership transfers and String/Body/BTree allocations follow the
        // original job's layout/text admission above.
        let domain = adapter.domain();
        refs::require(
            domain.as_str().len() as u64 <= metrics.static_schema_bytes,
            "descriptor domain exceeds complete static schema metric",
        )?;
        let codec = refs::CodecIdentity {
            domain: domain.to_string(),
            canonical_codec: profile.canonical_codec.to_owned(),
            canonical_version: profile.canonical_version,
            working_schema: profile.working_schema.to_owned(),
            delta_version: profile.delta_version,
        };
        let body = crate::ProjectDocumentBytes::with_baseline(root.clone(), canonical);
        self.rows.insert(
            (owner, revision),
            DescriptorRoot {
                raw: raw.clone(),
                kind: kind.clone(),
                codec,
                adapter: adapter.clone(),
                body,
            },
        );
        Ok(())
    }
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
    resolve_with_roots(
        storage, pending, state, domains, references, principal, budget, None,
    )
    .await
}

pub(crate) async fn resolve_with_roots<S: AsyncStorage>(
    storage: &S,
    pending: &refs::ObjectBatch,
    state: &ProjectResourceState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    references: &[crate::ProjectDomainAssetReference],
    principal: Option<&PrincipalContext>,
    budget: &mut refs::Budget,
    mut roots: Option<&mut DescriptorRoots>,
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
        let reused = if let Some(cache) = roots.as_deref_mut() {
            cache.get(
                owner,
                revision,
                &reference,
                &asset.kind,
                adapter,
                &source,
                budget,
            )?
        } else {
            None
        };
        let root = if let Some(root) = reused {
            root
        } else {
            let root = crate::domain_preparation::with_open_budget(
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
                        crate::domain_preparation::charge(job, native, native, native)?;
                    }
                    adapter.validate_document(bytes)?;
                    let root = adapter
                        .open_working_state(owner, bytes)?
                        .ok_or_else(|| refs::invalid("pin descriptor typed root missing"))?;
                    let metrics = root.preparation_metrics();
                    Ok((root, metrics))
                },
            )?;
            if adapter.supports_retained_working_state_open() && roots.is_some() {
                let bound = root.encoded_size_upper_bound() as u64;
                crate::domain_preparation::charge(
                    budget,
                    bound
                        .checked_mul(2)
                        .ok_or_else(|| refs::budget("descriptor cache canonical work"))?,
                    bound
                        .checked_mul(2)
                        .ok_or_else(|| refs::budget("descriptor cache canonical stage"))?,
                    bound,
                )?;
                let canonical = root.encode();
                if canonical.len() as u64 == reference.length
                    && db::BlobId::for_bytes(&canonical) == reference.digest
                {
                    roots.as_deref_mut().unwrap().insert(
                        owner,
                        revision,
                        &reference,
                        &asset.kind,
                        adapter,
                        &root,
                        canonical,
                        budget,
                    )?;
                }
            }
            root
        };
        let outgoing = root.referenced_assets();
        let outgoing_upper = ((outgoing.len() as u64) + 1)
            .checked_mul(2048)
            .ok_or_else(|| refs::budget("pin outgoing native upper"))?;
        crate::domain_preparation::charge(budget, outgoing_upper, outgoing_upper, outgoing_upper)?;
        let next = outgoing.to_vec();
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
        // A single adapter can own multiple kinds. Every pin above still
        // supplies verified data, but only declared relation roots run the hook.
        if !adapter.validates_relations() || !adapter.validates_relations_for_kind(&source.kind) {
            continue;
        }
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
