//! 精确状态复用的原因轮廓匹配、资格判定与异步状态刷新。

use super::*;

/// 当前typed/Full producer资格只借用数字/Ref；不合格走原完整state，
/// 不为量长度物化正文，也不让同registry指针替代当前descriptor。
pub(super) fn current_cause_profile(
    adapter: &dyn ProjectDomainAdapter,
    codec: &CodecIdentity,
    cause: &RetainedCause,
    effect: &Effect,
    b: &mut Budget,
) -> Result<bool> {
    if !current_codec(adapter, codec, b)? {
        return Ok(false);
    }
    let Some(profile) = adapter.persistence_descriptor() else {
        return Ok(false);
    };
    let Some(body) = cause.before_root.working_state() else {
        return Ok(false);
    };
    if !profile
        .operations
        .contains(&cause.action.operation.as_str())
        || body.schema() != profile.working_schema
        || cause.before_root.size_upper_bound() as u64 > profile.max_body_bytes
        || (cause.full && !adapter.supports_full_action(&cause.action))
        || (!cause.full && !adapter.supports_incremental_action(&cause.action))
    {
        return Ok(false);
    }
    if let Effect::Domain {
        delta,
        forward_diff,
        reverse_diff,
        ..
    } = effect
    {
        let limit = profile
            .max_delta_bytes
            .checked_add(1024)
            .ok_or_else(|| budget("exact state typed Delta bound"))?;
        if delta.length > limit
            || forward_diff
                .length
                .checked_add(reverse_diff.length)
                .is_none_or(|n| n > profile.max_paired_diff_bytes)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// 消费已验证map，只移动Ref/record及固定数值，独立body在此释放。
/// 先收受控Vec容量；不能拿metadata保留尚未证明驻留费用的typed root。
pub(in super::super) fn retain_exact_profiles(
    exact: BTreeMap<BlobId, (ObjectRef, ResolvedImage)>,
    b: &mut Budget,
) -> Result<Vec<ExactImageProfile>> {
    let count = exact.len();
    let mut profiles = Vec::new();
    if count == 0 {
        return Ok(profiles);
    }
    let slots = count
        .checked_mul(2)
        .ok_or_else(|| budget("exact profile capacity"))?;
    let bytes = slots
        .checked_mul(size_of::<ExactImageProfile>())
        .and_then(|n| n.checked_add(64))
        .ok_or_else(|| budget("exact profile allocation"))?;
    metadata(bytes, b)?;
    profiles
        .try_reserve_exact(count)
        .map_err(|_| budget("exact profile allocation failed"))?;
    require(
        profiles.capacity() <= slots,
        "exact profile controlled capacity",
    )?;
    for (digest, (reference, image)) in exact {
        reference.check(reference.project, Role::Image)?;
        require(
            digest == reference.digest,
            "exact profile original key identity",
        )?;
        let typed = image
            .body
            .working_state()
            .ok_or_else(|| invalid("verified exact profile typed root missing"))?;
        require(
            typed.schema() == image.record.codec.working_schema,
            "verified exact profile schema identity",
        )?;
        let upper = image
            .body
            .size_upper_bound()
            .max(typed.encoded_size_upper_bound());
        let body_upper = u64::try_from(upper).map_err(|_| budget("exact profile body upper"))?;
        profiles.push(ExactImageProfile {
            reference,
            record: image.record,
            body_upper,
            canonical_len: image.canonical_len,
        });
        // image.body和typed在本轮尾部drop；不移入ValidatedState。
    }
    Ok(profiles)
}

pub(super) fn current_exact_profile(
    project: db::ProjectId,
    exact: &ExactImageProfile,
    current: &ResolvedImage,
    adapter: &dyn ProjectDomainAdapter,
    b: &mut Budget,
) -> Result<bool> {
    exact.reference.check(project, Role::Image)?;
    let compare = [
        &exact.record.codec.domain,
        &exact.record.codec.canonical_codec,
        &exact.record.codec.working_schema,
    ]
    .into_iter()
    .try_fold(0usize, |n, s| n.checked_add(s.len()))
    .and_then(|n| n.checked_mul(2))
    .ok_or_else(|| budget("exact profile codec comparison"))?;
    b.work(u64::try_from(compare).map_err(|_| budget("exact profile codec work"))?)?;
    if exact.record.id != current.record.id
        || exact.record.owner != current.record.owner
        || exact.record.author_revision != current.record.author_revision
        || exact.record.codec != current.record.codec
        || !current_codec(adapter, &exact.record.codec, b)?
    {
        return Ok(false);
    }
    let Some(profile) = adapter.persistence_descriptor() else {
        return Ok(false);
    };
    if exact.body_upper > profile.max_body_bytes
        || exact
            .canonical_len
            .is_none_or(|n| n > profile.max_body_bytes)
    {
        return Ok(false);
    }
    match &exact.record.representation {
        Representation::Full { body, .. } => {
            body.check(project, Role::RawBody)?;
            Ok(body.length <= profile.max_body_bytes)
        }
        Representation::Delta { delta, .. } => {
            delta.check(project, Role::Delta)?;
            Ok(delta.length
                <= profile
                    .max_delta_bytes
                    .checked_add(1024)
                    .ok_or_else(|| budget("exact profile current Delta bound"))?)
        }
    }
}

pub(super) fn current_resolved_profiles(
    current: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    // 所有已解owning根都重核当前opening资格，包含typed after和没有Domain
    // 历史的初始根；不能只检查before再借旧profile绕过收窄后的最大正文。
    for (id, image) in current.resolved_images.iter() {
        if image.record.id != *id {
            return Ok(false);
        }
        let adapter = runtime::adapter(&current.state, image.record.owner, domains)?;
        if !current_codec(adapter.as_ref(), &image.record.codec, b)? {
            return Ok(false);
        }
        let Some(profile) = adapter.persistence_descriptor() else {
            return Ok(false);
        };
        let Some(body) = image.body.working_state() else {
            return Ok(false);
        };
        if body.schema() != profile.working_schema
            || image.body.size_upper_bound() as u64 > profile.max_body_bytes
        {
            return Ok(false);
        }
        match &image.record.representation {
            Representation::Full { body, .. } if body.length > profile.max_body_bytes => {
                return Ok(false);
            }
            Representation::Delta { delta, .. }
                if delta.length
                    > profile
                        .max_delta_bytes
                        .checked_add(1024)
                        .ok_or_else(|| budget("exact state current image Delta bound"))? =>
            {
                return Ok(false);
            }
            _ => {}
        }
    }
    for exact in &current.exact_profiles {
        if !current
            .required
            .observed()
            .contains_exact(&exact.reference, b)?
        {
            return Ok(false);
        }
        let Some(image) = current.resolved_images.get(&exact.record.id) else {
            return Ok(false);
        };
        let adapter = runtime::adapter(&current.state, exact.record.owner, domains)?;
        if !current_exact_profile(current.reference.project, exact, image, adapter.as_ref(), b)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// 只有完整同StateRef和同publisher/registry的二次用途可以借用已完成的state。
/// 初筛不运行validator/reducer；任何Domain材料不可保留时直接走原完整state。
pub(in super::super) fn exact_state_reuse_qualified(
    current: &ValidatedState,
    target: &ObjectRef,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    if !current.required.has_complete_inventory()
        || current.reference != *target
        || current.publication != *publication
        || current.generation != generation
        || current.domain_registry.len() != domains.len()
        || !current
            .domain_registry
            .iter()
            .zip(domains)
            .all(|(a, c)| Arc::ptr_eq(a, c))
    {
        return Ok(false);
    }
    if !current_resolved_profiles(current, domains, b)? {
        return Ok(false);
    }
    for change in current
        .history
        .iter_undo()
        .chain(current.history.iter_redo())
    {
        let Some(stored) = change.reference_entry() else {
            return Ok(false);
        };
        if !matches!(
            stored.effect,
            Effect::Domain { .. } | Effect::DomainFull { .. }
        ) {
            continue;
        }
        let Some(cause) = current.causes.get(&stored.reference.digest) else {
            return Ok(false);
        };
        if cause.reference != stored.reference {
            return Ok(false);
        }
        let (after_id, after_revision, codec) = match &stored.effect {
            Effect::Domain {
                after,
                after_revision,
                codec,
                ..
            }
            | Effect::DomainFull {
                after,
                after_revision,
                codec,
                ..
            } => (*after, *after_revision, codec),
            _ => return Ok(false),
        };
        let Some(after) = current.resolved_images.get(&after_id) else {
            return Ok(false);
        };
        if after.record.owner != cause.owner
            || after.record.author_revision != after_revision
            || &after.record.codec != codec
        {
            return Ok(false);
        }
        let Some(body) = cause.before_root.working_state() else {
            return Ok(false);
        };
        let adapter = runtime::adapter(&current.state, cause.owner, domains)?;
        let codec = match &stored.effect {
            Effect::Domain { codec, .. } | Effect::DomainFull { codec, .. } => codec,
            _ => return Ok(false),
        };
        if !current_cause_profile(adapter.as_ref(), codec, cause, &stored.effect, b)? {
            return Ok(false);
        }
        metadata(256, b)?;
        let upper = match crate::history::reference_domain_full::scoped_typed_quote(
            body.as_ref(),
            &cause.action,
            stored.request.length,
            b,
            || {
                adapter.typed_action_upper_bound(
                    cause.owner,
                    body.as_ref(),
                    cause.revision,
                    &cause.action,
                    stored.request.length,
                )
            },
        )? {
            Ok(upper) => upper,
            Err(_) => return Ok(false),
        };
        if upper.is_some() {
            if crate::history::reference_domain_full::native_retained_cause_root_upper(
                adapter.as_ref(),
                body.as_ref(),
                &cause.action,
                cause.full,
            )
            .is_none()
            {
                if !adapter.supports_retained_cause_validation()
                    || body.preparation_metrics().is_none()
                {
                    return Ok(false);
                }
            }
        } else if cause.full {
            return Ok(false);
        }
    }
    Ok(true)
}

/// 先对完整已验证材料重新核物理存在/hash，再逐原因重核当前权限及Domain hook。
/// 不复制state/history/Doc/Diff，不接受不同Saved或不同根的近似相等。
pub(in super::super) async fn refresh_exact_state<S: AsyncStorage>(
    storage: &S,
    current: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    let materials = current.required.observed().collect_exact_refs(b)?;
    require(
        materials.iter().any(|r| r == &current.reference),
        "exact state inventory lacks its own root",
    )?;
    #[cfg(test)]
    probe_attempt();
    for reference in &materials {
        codec::read_raw(
            storage,
            reference,
            current.reference.project,
            reference.role,
            b,
        )
        .await?;
    }
    #[cfg(debug_assertions)]
    if std::env::var("CELL_REFERENCE_BUDGET_TRACE").as_deref() == Ok("1") {
        eprintln!("COLD_EXACT_STATE_MATERIALS_VERIFIED");
    }
    // 物理读取可能让Host观察到配置变化；再次核当前全根profile，
    // 不能只依赖鲜读前的资格，更不能只核较小before漏掉较大typed after。
    if !current_resolved_profiles(current, domains, b)? {
        return Ok(false);
    }
    for change in current
        .history
        .iter_undo()
        .chain(current.history.iter_redo())
    {
        let stored = change
            .reference_entry()
            .ok_or_else(|| invalid("exact state cause missing stored entry"))?;
        let codec = match &stored.effect {
            Effect::Domain { codec, .. } | Effect::DomainFull { codec, .. } => Some(codec),
            _ => None,
        };
        if let Some(codec) = codec {
            let cause = current
                .causes
                .get(&stored.reference.digest)
                .ok_or_else(|| invalid("exact state cause unavailable"))?;
            require(
                cause.reference == stored.reference,
                "exact state retained cause identity",
            )?;
            let principal = PrincipalContext::new(cause.principal);
            authorize_entry(&current.state, &principal, change, false)?;
            let adapter = runtime::adapter(&current.state, cause.owner, domains)?;
            if !current_cause_profile(adapter.as_ref(), codec, cause, &stored.effect, b)? {
                return Ok(false);
            }
            let Some(body) = cause.before_root.working_state() else {
                return Ok(false);
            };
            if !crate::history::reference_domain_full::validate_retained_cause(
                adapter.as_ref(),
                cause.owner,
                body.as_ref(),
                cause.revision,
                &cause.action,
                stored.request.length,
                cause
                    .full
                    .then_some(crate::history::reference_domain_full::RetainedFullBounds {
                        codec,
                        output_bytes: cause.output_bytes,
                        paired_diff_bytes: cause.paired_diff_bytes,
                    }),
                b,
            )? {
                return Ok(false);
            }
        } else {
            // 少量非Domain原请求照原codec重解以取得完整principal；不以历史ID猜授权。
            let data: RequestData = codec::read(
                storage,
                &stored.request,
                current.reference.project,
                Role::Request,
                b,
            )
            .await?;
            match data {
                RequestData::Author { value } => {
                    authorize_entry(&current.state, &value.command.principal, change, false)?;
                }
                RequestData::Save { value, .. } => {
                    authorize_entry(&current.state, &value.principal, change, false)?;
                }
            }
        }
    }
    #[cfg(debug_assertions)]
    if std::env::var("CELL_REFERENCE_BUDGET_TRACE").as_deref() == Ok("1") {
        eprintln!("COLD_EXACT_STATE_CURRENT_RULES_VERIFIED");
    }
    Ok(true)
}
