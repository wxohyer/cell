//! Reference 的通用精确引用校验；不识别领域节点、库名或函数名。
use super::*;
use crate::reference_format as refs;

pub(crate) fn validate_catalog(
    catalog: &db::ResourceCatalog,
    budget: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    refs::require(
        catalog.dependencies.len() <= crate::IMPORT_GRAPH_REFERENCES,
        "Reference dependency inventory limit",
    )?;
    budget.work(
        (catalog.dependencies.len() as u64)
            .checked_mul(512)
            .ok_or_else(|| refs::budget("dependency metadata work"))?,
    )?;
    db::validate_catalog(catalog).map_err(operation_error)
}

pub(crate) fn validate_known(
    catalog: &db::ResourceCatalog,
    references: &[crate::ProjectDomainAssetReference],
    budget: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    refs::require(
        references.len() <= crate::IMPORT_GRAPH_REFERENCES,
        "Reference domain reference limit",
    )?;
    for reference in references {
        budget.work(512)?;
        let target = catalog
            .assets
            .get(&reference.asset)
            .or_else(|| catalog.retired_assets.get(&reference.asset))
            .ok_or_else(|| refs::invalid("Reference dependency owner missing"))?;
        refs::require(
            target.id == reference.asset
                && reference
                    .expected_kind
                    .as_ref()
                    .is_none_or(|kind| &target.kind == kind),
            "Reference dependency complete identity/kind",
        )?;
        if let Some(revision) = reference.pinned_revision {
            refs::require(
                catalog.revisions.get(&revision).is_some_and(|record| {
                    record.id == revision && record.asset_id == reference.asset
                }),
                "Reference dependency exact revision owner",
            )?;
        }
    }
    Ok(())
}

/// 当前作者目录与同一typed root声明必须完整相等；历史镜像只校验完整身份，不当current。
pub(crate) fn validate_current_owner(
    catalog: &db::ResourceCatalog,
    owner: db::AssetId,
    domain: &str,
    references: &[crate::ProjectDomainAssetReference],
    budget: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    validate_known(catalog, references, budget)?;
    let upper = ((references.len() + catalog.dependencies.len()) as u64)
        .checked_mul(512)
        .ok_or_else(|| refs::budget("dependency set native bound"))?;
    budget.work(upper)?;
    budget.stage(upper)?;
    budget.resident(upper)?;
    let role = format!("domain:{domain}");
    let actual: BTreeSet<_> = references
        .iter()
        .map(|reference| (reference.asset, reference.pinned_revision))
        .collect();
    let declared: BTreeSet<_> = catalog
        .dependencies
        .iter()
        .filter(|edge| edge.source == owner && edge.role == role)
        .map(|edge| (edge.target, edge.pinned_revision))
        .collect();
    refs::require(
        actual == declared,
        "Reference complete author dependency set",
    )?;
    refs::require(
        references
            .iter()
            .all(|reference| catalog.assets.contains_key(&reference.asset)),
        "Reference current dependency owner must be active",
    )
}

pub(crate) fn auxiliary(
    blobs: &[db::BlobReference],
    budget: &mut refs::Budget,
) -> Result<Vec<db::BlobReference>, ProjectCommandError> {
    refs::require(
        blobs.len() <= crate::IMPORT_GRAPH_REFERENCES,
        "Reference blob role count",
    )?;
    let upper = blobs
        .iter()
        .try_fold(4096u64, |total, blob| {
            total.checked_add(
                (std::mem::size_of::<db::BlobReference>() + blob.role.len() + 64) as u64,
            )
        })
        .and_then(|n| n.checked_mul(16))
        .ok_or_else(|| refs::budget("Reference auxiliary metadata bound"))?;
    budget.work(upper)?;
    if let [blob] = blobs
        && blob.role == "content"
    {
        // An exact primary-only role set needs neither a uniqueness tree nor
        // an owned auxiliary row. The same positive bounded length applies.
        refs::require(
            blob.len > 0 && blob.len <= refs::Role::RawBody.cap(),
            "Reference exact unique blob role/hash/length",
        )?;
        return Ok(Vec::new());
    }
    budget.stage(upper)?;
    budget.resident(upper)?;
    let mut roles = BTreeSet::new();
    let mut content = 0;
    let mut result = Vec::new();
    for blob in blobs {
        refs::require(
            !blob.role.is_empty()
                && blob.role.len() <= 128
                && !blob.role.chars().any(char::is_control)
                && blob.len > 0
                && blob.len <= refs::Role::RawBody.cap()
                && roles.insert(&blob.role),
            "Reference exact unique blob role/hash/length",
        )?;
        if blob.role == "content" {
            content += 1;
        } else {
            result.push(blob.clone());
        }
    }
    refs::require(
        content == 1,
        "Reference immutable revision needs one primary content role",
    )?;
    result.sort_by(|a, b| a.role.cmp(&b.role));
    Ok(result)
}

pub(crate) fn clone_blobs(
    blobs: &[db::BlobReference],
    budget: &mut refs::Budget,
) -> Result<Vec<db::BlobReference>, ProjectCommandError> {
    let upper = blobs
        .iter()
        .try_fold(256u64, |total, blob| {
            total.checked_add(
                ((std::mem::size_of::<db::BlobReference>() + blob.role.len() + 64) as u64) * 16,
            )
        })
        .ok_or_else(|| refs::budget("blob metadata clone upper"))?;
    budget.work(upper)?;
    if blobs.is_empty() {
        return Ok(Vec::new());
    }
    budget.stage(upper)?;
    budget.resident(upper)?;
    Ok(blobs.to_vec())
}

pub(crate) fn reserve_owner_metadata(
    owners: &BTreeMap<db::AssetId, refs::AuthorOwner>,
    copies: u64,
    budget: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    refs::require(
        owners.len() <= refs::MAX_ACTIVE_AUTHORS,
        "owner metadata inventory bound",
    )?;
    let source = refs::encode(owners, refs::CONTROL_BYTES, budget)?;
    let upper = (source.len() as u64)
        .checked_mul(16)
        .and_then(|n| n.checked_add(4096))
        .and_then(|n| n.checked_mul(copies))
        .ok_or_else(|| refs::budget("owner metadata native clone bound"))?;
    budget.work(upper)?;
    budget.stage(upper)?;
    budget.resident(upper)
}
