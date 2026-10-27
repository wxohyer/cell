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
    let [content] = record.blobs.as_slice() else {
        return Err(invalid("Saved revision requires exactly one content blob"));
    };
    require(content.role == "content", "Saved revision content role")?;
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
