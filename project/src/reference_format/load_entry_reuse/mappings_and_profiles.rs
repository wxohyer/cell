//! 已验证索引的旧映射子集比较、冻结上下文与轮廓保留判定。

use super::*;

/// 两份已验证Index的完整旧映射子集比较。线性归并避免每个旧key都重新
/// 从当前树根查找；不是省略节点费用，实际entries遍历仍逐节点消费visit。
/// 只移动保留本state已付费的旧行载体，并绑定原两份不可变Index借用；
/// 不复制节点、跨state保留证明，或为物理材料读取提供信用。
pub(super) struct RetainedImageMappings<'a> {
    before: &'a Index,
    pub(super) current: &'a Index,
    rows: Vec<(&'a str, &'a ObjectRef)>,
    intersection: bool,
    pub(super) same_tree: bool,
}
impl RetainedImageMappings<'_> {
    pub(super) fn old_reference_copy(&self, key: &str, b: &mut Budget) -> Result<Option<ObjectRef>> {
        if self.same_tree {
            return self.before.get(key, b).map(|reference| reference.cloned());
        }
        let levels = u64::from(usize::BITS - self.rows.len().leading_zeros()) + 2;
        let work = (key.len() as u64)
            .checked_add(256 + size_of::<ObjectRef>() as u64 + 32)
            .and_then(|n| n.checked_mul(levels))
            .ok_or_else(|| budget("retained image reference lookup work"))?;
        b.work(work)?;
        let Ok(at) = self.rows.binary_search_by(|(old, _)| old.cmp(&key)) else {
            return Ok(None);
        };
        // 闭合ObjectRef无heap字段；读取与固定副本在复制前付费。
        b.work((2 * size_of::<ObjectRef>()) as u64)?;
        Ok(Some(self.rows[at].1.clone()))
    }
    pub(super) fn exact_reference(
        &self,
        before: &Index,
        current: &Index,
        key: &str,
        b: &mut Budget,
    ) -> Result<Option<ObjectRef>> {
        b.work((4 * size_of::<&Index>()) as u64)?;
        if std::ptr::eq(self.before, before) && std::ptr::eq(self.current, current) {
            // 旧行不存在时不具备可复用的prior表示，即便current刚新增了同名key。
            return self.old_reference_copy(key, b);
        }
        let Some(actual) = current.get(key, b)? else {
            return Ok(None);
        };
        let prior = before.get(key, b)?;
        b.work((3 * size_of::<ObjectRef>() + 32) as u64)?;
        if prior == Some(actual) {
            Ok(Some(actual.clone()))
        } else {
            Ok(None)
        }
    }
    pub(super) fn current_reference(
        &self,
        current: &Index,
        key: &str,
        b: &mut Budget,
    ) -> Result<Option<ObjectRef>> {
        b.work((2 * size_of::<&Index>()) as u64)?;
        if std::ptr::eq(self.current, current) {
            if let Some(reference) = self.old_reference_copy(key, b)? {
                return Ok(Some(reference));
            }
        }
        let actual = current.get(key, b)?;
        b.work((2 * size_of::<ObjectRef>()) as u64)?;
        Ok(actual.cloned())
    }
    pub(super) fn matches(&self, before: &Index, current: &Index, key: &str, b: &mut Budget) -> Result<bool> {
        b.work((4 * size_of::<&Index>()) as u64)?;
        if !std::ptr::eq(self.before, before) || !std::ptr::eq(self.current, current) {
            let actual = current.get(key, b)?;
            let old = before.get(key, b)?;
            return Ok((!self.intersection || actual.is_some()) && actual == old);
        }
        // 只复用刚刚完成的同一对不可变Index子集证明，不再重复访问两棵树。
        // 输入key按实际长度计费；已验证行的key仍受原256-byte上限约束。
        if self.same_tree {
            return Ok(true);
        }
        let levels = u64::from(usize::BITS - self.rows.len().leading_zeros()) + 2;
        let work = (key.len() as u64)
            .checked_add(256 + size_of::<ObjectRef>() as u64 + 32)
            .and_then(|n| n.checked_mul(levels))
            .ok_or_else(|| budget("retained image mapping lookup work"))?;
        b.work(work)?;
        if self.rows.binary_search_by(|(old, _)| old.cmp(&key)).is_ok() {
            return Ok(true);
        }
        if self.intersection {
            // An omitted row may exist on both sides with different full refs.
            // It is not the ordinary subset proof's None == None case.
            return Ok(false);
        }
        // 旧表无此键并不证明当前表也没有；保持原None==None的精确含义。
        Ok(current.get(key, b)?.is_none())
    }
}

pub(super) fn retain_exact_image_mappings<'a>(
    before: &'a Index,
    current: &'a Index,
    b: &mut Budget,
) -> Result<Option<RetainedImageMappings<'a>>> {
    retain_image_mappings(before, current, false, b)
}

pub(super) fn retain_ready_image_mappings<'a>(
    before: &'a Index,
    current: &'a Index,
    b: &mut Budget,
) -> Result<Option<RetainedImageMappings<'a>>> {
    if before.shares_root_with(current) {
        return Ok(Some(RetainedImageMappings {
            before,
            current,
            rows: Vec::new(),
            intersection: false,
            same_tree: true,
        }));
    }
    let count = usize::try_from(before.len()).map_err(|_| budget("Ready old image count"))?;
    let bytes = (count as u64)
        .checked_mul(size_of::<(&str, &ObjectRef)>() as u64)
        .and_then(|bytes| bytes.checked_add(128))
        .ok_or_else(|| budget("Ready image rows allocation"))?;
    let work = before
        .len()
        .checked_add(current.len())
        .and_then(|rows| rows.checked_mul(512 + 2 * size_of::<ObjectRef>() as u64))
        .and_then(|work| work.checked_add(bytes))
        .ok_or_else(|| budget("Ready image index comparison work"))?;
    b.work(work)?;
    b.stage(bytes)?;
    b.resident(bytes)?;
    let mut rows = Vec::new();
    rows.try_reserve_exact(count)
        .map_err(|_| budget("Ready image row allocation failed"))?;
    require(rows.capacity() == count, "Ready image row capacity")?;
    let mut old = before.entry_walk();
    let mut new = current.entry_walk();
    let mut candidate = new.next(b)?;
    while let Some((key, reference)) = old.next(b)? {
        while candidate.is_some_and(|(actual, _)| actual < key) {
            candidate = new.next(b)?;
        }
        if candidate != Some((key, reference)) {
            return Ok(None);
        }
        rows.push((key, reference));
        candidate = new.next(b)?;
    }
    require(
        rows.len() == count,
        "Ready exact old image enumeration count",
    )?;
    Ok(Some(RetainedImageMappings {
        before,
        current,
        rows,
        intersection: false,
        same_tree: false,
    }))
}

pub(super) fn retain_image_mappings<'a>(
    before: &'a Index,
    current: &'a Index,
    intersection: bool,
    b: &mut Budget,
) -> Result<Option<RetainedImageMappings<'a>>> {
    if before.len() == 0 {
        return Ok(Some(RetainedImageMappings {
            before,
            current,
            rows: Vec::new(),
            intersection,
            same_tree: false,
        }));
    }
    let row = size_of::<(&str, &ObjectRef)>() as u64;
    let mut carriers = 0u64;
    for count in [before.len(), current.len()] {
        // 锁定std Vec增长：最终capacity≤2len+8，几何增长的所有buffer
        // 累计≤两倍最终容量。完整预收两Vec累计分配，保留entries原stage；
        // 不因函数结束丢弃buffer退resident，也不把旧carrier当已付款。
        let growths = u64::from(u64::BITS - count.max(1).leading_zeros()) + 2;
        let headers = growths
            .checked_mul(128)
            .and_then(|n| n.checked_add(size_of::<Vec<(&str, &ObjectRef)>>() as u64))
            .ok_or_else(|| budget("image subset carrier growth headers"))?;
        let bytes = count
            .checked_mul(4)
            .and_then(|n| n.checked_add(16))
            .and_then(|n| n.checked_mul(row))
            .and_then(|n| n.checked_add(headers))
            .ok_or_else(|| budget("image subset carrier allocation"))?;
        carriers = carriers
            .checked_add(bytes)
            .ok_or_else(|| budget("image subset paired carriers"))?;
    }
    b.work(carriers)?;
    b.stage(carriers)?;
    b.resident(carriers)?;
    // Index key最多256 UTF-8 bytes；每步至多两次key比较及完整固定Ref比较。
    let comparison = before
        .len()
        .checked_add(current.len())
        .and_then(|n| n.checked_mul(512 + 2 * size_of::<ObjectRef>() as u64 + 32))
        .ok_or_else(|| budget("image subset comparison work"))?;
    b.work(comparison)?;
    let mut old = before.entries(b)?;
    let new = current.entries(b)?;
    for (values, count) in [(&old, before.len()), (&new, current.len())] {
        let slots = count
            .checked_mul(2)
            .and_then(|n| n.checked_add(8))
            .ok_or_else(|| budget("image subset carrier capacity"))?;
        require(
            values.len() as u64 == count && values.capacity() as u64 <= slots,
            "image subset controlled enumeration",
        )?;
    }
    let mut at = 0;
    let mut exact = 0;
    for row in 0..old.len() {
        let (key, reference) = old[row];
        while at < new.len() && new[at].0 < key {
            at += 1;
        }
        if new
            .get(at)
            .is_none_or(|(actual_key, actual)| *actual_key != key || *actual != reference)
        {
            if intersection {
                continue;
            }
            return Ok(None);
        }
        old[exact] = (key, reference);
        exact += 1;
        at += 1;
    }
    old.truncate(exact);
    Ok(Some(RetainedImageMappings {
        before,
        current,
        rows: old,
        intersection,
        same_tree: false,
    }))
}

#[cfg(test)]
pub(super) fn retains_exact_image_mappings(before: &Index, current: &Index, b: &mut Budget) -> Result<bool> {
    Ok(retain_exact_image_mappings(before, current, b)?.is_some())
}

pub(super) fn stable_roots(a: &StateRoot, c: &StateRoot) -> bool {
    a.catalog == c.catalog
        && a.selected_resource_catalog == c.selected_resource_catalog
        && a.settings == c.settings
        && a.selected_settings == c.selected_settings
        && a.folders == c.folders
        && a.selected_folders == c.selected_folders
        && a.archive == c.archive
        && a.selected_archive == c.selected_archive
        && same_index(&a.saved, &c.saved)
        && a.saved_through == c.saved_through
        && a.cursor.session == c.cursor.session
        && a.expired_result_snapshots_through == c.expired_result_snapshots_through
}

/// Save may add exactly its published revisions and advance publication
/// pointers/timestamps. All author metadata, policies and dependency inputs
/// remain exact. Exhaustive patterns make new fields require an explicit gate.
pub(super) fn frozen_catalog_matches(
    frozen: &db::ResourceCatalog,
    after: &db::ResourceCatalog,
    records: &[db::AssetRevision],
) -> bool {
    let db::ResourceCatalog {
        schema_version,
        project_id,
        project_name,
        project_metadata,
        project_manifest_hash,
        created_at,
        updated_at: _,
        assets,
        retired_assets,
        revisions,
        dependencies,
        checkpoints,
        policies,
    } = frozen;
    let db::ResourceCatalog {
        schema_version: a_schema,
        project_id: a_project,
        project_name: a_name,
        project_metadata: a_metadata,
        project_manifest_hash: a_manifest,
        created_at: a_created,
        updated_at: _,
        assets: a_assets,
        retired_assets: a_retired,
        revisions: a_revisions,
        dependencies: a_dependencies,
        checkpoints: a_checkpoints,
        policies: a_policies,
    } = after;
    if schema_version != a_schema
        || project_id != a_project
        || project_name != a_name
        || project_metadata != a_metadata
        || project_manifest_hash != a_manifest
        || created_at != a_created
        || retired_assets != a_retired
        || dependencies != a_dependencies
        || checkpoints != a_checkpoints
        || policies != a_policies
        || assets.len() != a_assets.len()
    {
        return false;
    }
    for (key, asset) in assets {
        let Some(current) = a_assets.get(key) else {
            return false;
        };
        let db::AssetRecord {
            id,
            kind,
            path,
            display_name,
            tags,
            current_revision: _,
            created_at,
            updated_at: _,
        } = asset;
        let db::AssetRecord {
            id: a_id,
            kind: a_kind,
            path: a_path,
            display_name: a_display,
            tags: a_tags,
            current_revision: _,
            created_at: a_created,
            updated_at: _,
        } = current;
        if id != a_id
            || kind != a_kind
            || path != a_path
            || display_name != a_display
            || tags != a_tags
            || created_at != a_created
        {
            return false;
        }
    }
    revisions
        .iter()
        .all(|(id, revision)| a_revisions.get(id) == Some(revision))
        && a_revisions.iter().all(|(id, revision)| {
            revisions.contains_key(id) || records.iter().any(|record| record == revision)
        })
}

pub(super) fn frozen_context_matches(
    source: &FrozenSaveSource<'_>,
    reference: &ObjectRef,
    root: &StateRoot,
    catalog: &db::ResourceCatalog,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    let Some(proof) = &source.frame.save else {
        return Ok(false);
    };
    let after = source.after;
    b.work(2048)?;
    if *reference != proof.frozen_state
        || *publication != *source.publication
        || generation != source.generation
        || root.cursor != proof.frozen_cursor
        || !same_index(&root.author, &after.root.author)
        || root.selected_resource_catalog != after.root.selected_resource_catalog
        || root.settings != after.root.settings
        || root.selected_settings != after.root.selected_settings
        || root.folders != after.root.folders
        || root.selected_folders != after.root.selected_folders
        || root.archive != after.root.archive
        || root.selected_archive != after.root.selected_archive
        || after.domain_registry.len() != domains.len()
        || !after
            .domain_registry
            .iter()
            .zip(domains)
            .all(|(old, current)| Arc::ptr_eq(old, current))
    {
        return Ok(false);
    }
    // Borrowed structural comparison only. Wire sizes bound strings, fields
    // and tree-lookup work; no clone/normalization of either catalog occurs.
    let levels =
        u64::from(usize::BITS - after.catalog_value.revisions.len().max(1).leading_zeros()) + 2;
    let work = root
        .catalog
        .length
        .checked_add(after.root.catalog.length)
        .and_then(|n| n.checked_mul(8))
        .and_then(|n| n.checked_mul(levels + MAX_ACTIVE_AUTHORS as u64))
        .and_then(|n| n.checked_add(4096))
        .ok_or_else(|| budget("frozen Save catalog comparison"))?;
    b.work(work)?;
    Ok(frozen_catalog_matches(
        catalog,
        after.catalog_value.as_ref(),
        &proof.records,
    ))
}

pub(super) fn closed_frozen_image(image: &ResolvedImage) -> bool {
    image.record.pinned_content.is_empty()
        && image.record.auxiliary.is_empty()
        && image
            .body
            .working_state()
            .is_some_and(|body| body.referenced_assets().is_empty())
}

pub(in super::super) fn has_frozen_forward_cause(
    prior: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    for cause in prior.causes.values() {
        b.work((size_of::<RetainedCause>() + 64) as u64)?;
        if !cause.full
            && runtime::adapter(&prior.state, cause.owner, domains).is_ok_and(|adapter| {
                adapter.supports_same_job_frozen_save_reuse()
                    && adapter.supports_verified_forward_cause_for(&cause.action)
            })
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn frozen_absent_delta_candidate(
    prior: &ValidatedState,
    audit: Option<&super::super::ready_audit::ReadyAudit>,
    adapter: &Arc<dyn ProjectDomainAdapter>,
    cause: &RetainedCause,
    effect: &Effect,
    b: &mut Budget,
) -> Result<Option<(ImageId, ImageId)>> {
    let Effect::Domain {
        owner,
        before,
        after,
        before_revision,
        saved_image_at_creation: None,
        source: Some(_),
        ..
    } = effect
    else {
        return Ok(None);
    };
    if cause.full
        || cause.owner != *owner
        || cause.before != *before
        || cause.revision != *before_revision
        || !adapter.supports_verified_forward_cause_for(&cause.action)
    {
        return Ok(None);
    }
    let Some(audit) = audit else {
        return Ok(None);
    };
    if !audit.permits(adapter, b)? {
        return Ok(None);
    }
    let levels = u64::from(usize::BITS - prior.resolved_images.len().max(1).leading_zeros()) + 2;
    b.work(2 * levels * (size_of::<ImageId>() + size_of::<ResolvedImage>()) as u64)?;
    let candidate = prior
        .resolved_images
        .get(before)
        .is_some_and(closed_frozen_image)
        && prior
            .resolved_images
            .get(after)
            .is_some_and(|image| closed_frozen_image(image) && image.transition_proof.is_some());
    Ok(candidate.then_some((*before, *after)))
}

pub(super) fn current_frozen_profiles(
    profiles: &[FrozenImageProfile<'_>],
    kind: ReuseKind,
    state: &ProjectResourceState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    for found in profiles {
        let Ok(adapter) = runtime::adapter(state, found.owner, domains) else {
            return Ok(false);
        };
        if !kind.supports(adapter.as_ref()) || !current_codec(adapter.as_ref(), found.codec, b)? {
            return Ok(false);
        }
        let Some(profile) = adapter.persistence_descriptor() else {
            return Ok(false);
        };
        // Keep the original descriptor admission even when its codec strings
        // are unchanged. An invalid current profile is a miss, never credit.
        if profile.max_body_bytes == 0
            || profile.max_body_bytes > 512 << 20
            || profile.max_delta_bytes == 0
            || profile.max_delta_bytes > DATA_BYTES
            || profile.max_paired_diff_bytes == 0
            || profile.max_paired_diff_bytes > DATA_BYTES
        {
            return Ok(false);
        }
        let Some(max_delta) = profile.max_delta_bytes.checked_add(1024) else {
            return Ok(false);
        };
        if found.body_bytes > profile.max_body_bytes
            || found.full_bytes > profile.max_body_bytes
            || found.delta_bytes > max_delta
        {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn retain_closed_profiles<'a>(
    before: &'a ValidatedState,
    image_mappings: &RetainedImageMappings<'a>,
    state: &ProjectResourceState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    kind: ReuseKind,
    b: &mut Budget,
) -> Result<Option<Vec<FrozenImageProfile<'a>>>> {
    let mut profiles: Vec<FrozenImageProfile<'a>> = Vec::new();
    for (id, image) in before.resolved_images.iter() {
        // The smaller map value still leads to one complete immutable record.
        b.work((size_of::<ResolvedImage>() + size_of::<Image>()) as u64)?;
        if !closed_frozen_image(image) {
            continue;
        }
        let Ok(adapter) = runtime::adapter(state, image.record.owner, domains) else {
            continue;
        };
        if !kind.supports(adapter.as_ref()) {
            continue;
        }
        let key = super::super::super::warm_image_lookup::image_key(*id, b)?;
        if image_mappings.old_reference_copy(&key, b)?.is_none() {
            continue;
        }
        let Some(body) = image.body.working_state() else {
            continue;
        };
        let codec_work = image
            .record
            .codec
            .domain
            .len()
            .checked_add(image.record.codec.canonical_codec.len())
            .and_then(|n| n.checked_add(image.record.codec.working_schema.len()))
            .and_then(|n| n.checked_add(size_of::<FrozenImageProfile<'_>>() * (profiles.len() + 1)))
            .ok_or_else(|| budget("frozen Save profile comparison"))?;
        b.work(codec_work as u64)?;
        if image.record.id != *id || body.schema() != image.record.codec.working_schema {
            return Ok(None);
        }
        let body_bytes = (image.body.size_upper_bound() as u64)
            .max(body.encoded_size_upper_bound() as u64)
            .max(image.canonical_len.unwrap_or(0));
        let (full_bytes, delta_bytes) = match &image.record.representation {
            Representation::Full { body, .. } => (body.length, 0),
            Representation::Delta { delta, .. } => (0, delta.length),
        };
        if let Some(found) = profiles.iter_mut().find(|p| p.owner == image.record.owner) {
            if found.codec != &image.record.codec {
                return Ok(None);
            }
            found.body_bytes = found.body_bytes.max(body_bytes);
            found.full_bytes = found.full_bytes.max(full_bytes);
            found.delta_bytes = found.delta_bytes.max(delta_bytes);
        } else {
            reserve_reuse_vec_push(&mut profiles, b)?;
            profiles.push(FrozenImageProfile {
                owner: image.record.owner,
                codec: &image.record.codec,
                body_bytes,
                full_bytes,
                delta_bytes,
            });
        }
    }
    if profiles.is_empty() || !current_frozen_profiles(&profiles, kind, state, domains, b)? {
        return Ok(None);
    }
    Ok(Some(profiles))
}

/// 当前collector从同一prior.coverage继承库存；完整Object在账本和该库存中
/// 都已精确存在，才省去重复carrier。该判断不提供本state物理读取/hash信用。
#[cfg(test)]
pub(super) fn inherited_object_fact_is_redundant(
    prior: &ValidatedState,
    key: Key,
    fact: &crate::reference_format::history_ledger::Fact,
    b: &mut Budget,
) -> Result<bool> {
    let Some(coverage) = &prior.coverage else {
        return Ok(false);
    };
    if !prior
        .history_ledger
        .inherited_object_fact_is_noop(key, fact, b)?
    {
        return Ok(false);
    }
    let Some(reference) = &fact.reference else {
        return Ok(false);
    };
    // 对应原末尾record_verified的固定work；contains_exact另收实际lookup工作。
    b.work(size_of::<ObjectRef>() as u64)?;
    if !coverage.refs().contains_exact(reference, b)? {
        return Ok(false);
    }
    // 原define对相同fact也会先消费一次visit，不因省去carrier而获得该信用。
    b.visit()?;
    Ok(true)
}

