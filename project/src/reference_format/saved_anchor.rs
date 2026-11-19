//! Saved的字节地址来自不可变revision.content；Image只证明作者语义端点。
//! 不新增wire、ID或保存权威。调用方拥有输入来源及原作业的预算预留。
use super::*;

/// 纯领域规范编码。创建工厂使用既有有限输入/输出门；发布调用方必须先
/// 按原输入与descriptor输出上界预留原作业费用，不在这里创建第二份预算。
pub(crate) fn canonical_author_content(
    domain: &dyn crate::ProjectDomainAdapter,
    owner: db::AssetId,
    original: &[u8],
) -> Result<Vec<u8>> {
    let limits = domain
        .persistence_descriptor()
        .ok_or_else(|| invalid("canonical author domain profile missing"))?;
    require(
        limits.max_body_bytes > 0 && limits.max_body_bytes <= Role::RawBody.cap(),
        "canonical author output bound",
    )?;
    // 支持的可信encoder须遵守成功返回Vec的容量合同；这不是对任意
    // native Adapter内部临时分配或失败路径提供allocator沙箱。
    let capacity_upper = limits
        .max_body_bytes
        .checked_mul(2)
        .and_then(|bytes| bytes.checked_add(128))
        .ok_or_else(|| budget("canonical author capacity bound overflow"))?;
    require(
        !original.is_empty() && original.len() as u64 <= limits.max_body_bytes,
        "canonical author input budget",
    )?;
    domain.validate_document(original)?;
    let canonical = domain.canonical_image_bytes(owner, original)?;
    require(
        !canonical.is_empty() && canonical.len() as u64 <= limits.max_body_bytes,
        "canonical author output budget",
    )?;
    // 在输出校验、RawBody Arc、Saved baseline及任何发布之前拒绝超额返回值。
    if canonical.capacity() as u64 > capacity_upper {
        return Err(budget(
            "canonical author returned capacity exceeds supported adapter bound",
        ));
    }
    domain.validate_document(&canonical)?;
    Ok(canonical)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod auxiliary_budget_tests;
#[cfg(test)]
mod capacity_tests;

/// record必须由调用方从当前受授权Catalog按selection.revision取得。
/// 这里只验证该精确内部事实；不自行选择latest、不查询ImageIndex、不授权。
pub(crate) fn saved_content_reference(
    project: db::ProjectId,
    selection: &SavedOwner,
    record: &db::AssetRevision,
    b: &mut Budget,
) -> Result<ObjectRef> {
    b.work(
        (std::mem::size_of::<SavedOwner>()
            + std::mem::size_of::<db::AssetRevision>()
            + std::mem::size_of::<db::BlobReference>()
            + std::mem::size_of::<ObjectRef>()) as u64,
    )?;
    require(
        record.id == selection.revision && record.asset_id == selection.owner,
        "Saved exact revision identity",
    )?;
    crate::history::reference_dependencies::auxiliary(&record.blobs, b)?;
    let content = record
        .blobs
        .iter()
        .find(|blob| blob.role == "content")
        .ok_or_else(|| invalid("Saved revision primary content missing"))?;
    let reference = ObjectRef {
        role: Role::RawBody,
        version: VERSION,
        project,
        digest: content.blob,
        length: content.len,
    };
    reference.check(project, Role::RawBody)?;
    Ok(reference)
}

/// 同一原作业核对每个辅助块及领域跨块协议；支持任意已注册领域，不认识包格式。
pub(crate) async fn verify_auxiliary<S: cell_storage::AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    project: db::ProjectId,
    owner: db::AssetId,
    revision: Option<db::AssetRevisionId>,
    kind: &db::AssetKind,
    document: &[u8],
    auxiliary: &[db::BlobReference],
    domain: &dyn crate::ProjectDomainAdapter,
    b: &mut Budget,
) -> Result<()> {
    require(
        auxiliary.len() <= crate::IMPORT_GRAPH_REFERENCES
            && auxiliary.windows(2).all(|pair| pair[0].role < pair[1].role),
        "canonical auxiliary role inventory",
    )?;
    let mut total = 0u64;
    for blob in auxiliary {
        require(
            blob.role != "content"
                && !blob.role.is_empty()
                && blob.role.len() <= 128
                && !blob.role.chars().any(char::is_control)
                && blob.len > 0
                && blob.len <= crate::publication::MAX_IMPORTED_OBJECT_BYTES,
            "auxiliary role/chunk bounds",
        )?;
        total = total
            .checked_add(blob.len)
            .ok_or_else(|| budget("auxiliary byte total"))?;
    }
    let document_upper = (document.len() as u64)
        .checked_mul(32)
        .and_then(|n| n.checked_add(65536))
        .ok_or_else(|| budget("auxiliary descriptor validator native upper"))?;
    b.work(document_upper)?;
    let remaining = b.remaining_allowance();
    let Some(callback_stage) = remaining.stage.checked_sub(document_upper) else {
        return b.stage(document_upper);
    };
    if auxiliary.is_empty() && domain.supports_allocation_free_empty_import_blob_validation() {
        let Some(callback_resident) = remaining.resident.checked_sub(document_upper) else {
            // Preserve the original Stage charge on Resident admission failure.
            b.stage(document_upper)?;
            return b.resident(document_upper);
        };
        // The parent holds both full document reservations outside the scope.
        // Environment preparation and begin receive the original allowances
        // after reserving the document and before charging fixed overhead.
        let result = b.with_escrow(
            BudgetAllowance {
                stage: callback_stage,
                resident: callback_resident,
                ..remaining
            },
            |scope| {
                // Empty auxiliary data still pays the original fixed overhead.
                scope.work(4096)?;
                scope.stage(4096)?;
                scope.resident(4096)?;
                crate::domain_preparation::prepare_environment(domain, scope)?;
                // BTreeMap::new and this borrowed context allocate no heap storage.
                let bindings = std::collections::BTreeMap::new();
                let context = crate::ImportDocumentContext {
                    destination_project: Some(project),
                    identity: crate::ImportAssetIdentity {
                        asset: owner,
                        revision,
                    },
                    kind,
                    blobs: auxiliary,
                    bindings: &bindings,
                };
                domain.begin_import_blob_validation(kind, document, &context)
            },
        );
        if matches!(&result, Ok(None))
            && domain.supports_allocation_free_empty_import_blob_validation()
        {
            // Only the never-consumed reservations remain; prior and callback
            // charges were already consumed and cannot be refunded here.
            return Ok(());
        }
        // Settle both held document reservations before returning any error.
        b.stage(document_upper)?;
        b.resident(document_upper)?;
        return match result {
            Err(error) => Err(error),
            Ok(Some(validator)) => {
                validator.finish()?;
                Err(invalid(
                    "allocation-free empty auxiliary begin returned a validator",
                ))
            }
            Ok(None) => Err(invalid("allocation-free empty auxiliary opt-in changed")),
        };
    }
    b.stage(document_upper)?;
    b.resident(document_upper)?;
    let upper = total
        .checked_mul(2)
        .and_then(|n| n.checked_add(4096))
        .ok_or_else(|| budget("auxiliary validation allocation"))?;
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)?;
    crate::domain_preparation::prepare_environment(domain, b)?;
    let bindings = std::collections::BTreeMap::new();
    let context = crate::ImportDocumentContext {
        destination_project: Some(project),
        identity: crate::ImportAssetIdentity {
            asset: owner,
            revision,
        },
        kind,
        blobs: auxiliary,
        bindings: &bindings,
    };
    let mut validator = domain.begin_import_blob_validation(kind, document, &context)?;
    for blob in auxiliary {
        let reference = ObjectRef {
            role: Role::RawBody,
            version: VERSION,
            project,
            digest: blob.blob,
            length: blob.len,
        };
        let bytes = read_mixed_raw(storage, pending, &reference, project, b).await?;
        domain.validate_import_blob(kind, document, &blob.role, &bytes)?;
        if let Some(validator) = &mut validator {
            validator.push(blob, &bytes)?;
        }
    }
    if let Some(validator) = validator {
        validator.finish()?;
    }
    Ok(())
}

/// R2a仍只接受正式producer产生的canonical Full Saved端点；不提前开放
/// 尚未闭合强根/计费的其它表示。地址已经由revision确定，这里独立证明
/// 作者Image身份和canonical字节语义，不用Image.body替代版本地址。
pub(crate) fn verify_saved_image(
    project: db::ProjectId,
    selection: &SavedOwner,
    content: &ObjectRef,
    image: &Image,
    domain: &dyn crate::ProjectDomainAdapter,
    b: &mut Budget,
) -> Result<()> {
    b.work(
        (std::mem::size_of::<SavedOwner>()
            + std::mem::size_of::<Image>()
            + std::mem::size_of::<ObjectRef>()) as u64,
    )?;
    content.check(project, Role::RawBody)?;
    require(
        image.owner == selection.owner
            && image.id == selection.image
            && image.author_revision == selection.author_revision,
        "Saved semantic image identity/revision",
    )?;
    descriptor_matches(&runtime::descriptor(domain)?, &image.codec)?;
    let limits = domain
        .persistence_descriptor()
        .ok_or_else(|| invalid("Saved domain profile"))?;
    require(
        content.length <= limits.max_body_bytes,
        "Saved content domain byte bound",
    )?;
    let Representation::Full {
        body,
        semantic_digest,
    } = &image.representation
    else {
        return Err(invalid(
            "Saved semantic endpoint requires canonical Full profile",
        ));
    };
    body.check(project, Role::RawBody)?;
    require(
        body.digest == *semantic_digest,
        "Saved Full representation must be canonical",
    )?;
    require(
        content.digest == *semantic_digest && content.length == body.length,
        "Saved revision content/canonical semantic image mismatch",
    )
}
