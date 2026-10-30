//! 同一Cold Images/state内同一完整Full正文的显式当前opener重核。
//! 每Image及RawBody仍先鲜读/hash，原因/reducer/Diff/授权全部沿原路径。
use super::*;
use std::mem::size_of;

impl<S: AsyncStorage> Images<'_, S> {
    pub(super) fn retained_full_open(
        &self,
        owner: AssetId,
        codec: &CodecIdentity,
        raw: &ObjectRef,
        semantic_digest: BlobId,
        fresh: &[u8],
        adapter: &Arc<dyn ProjectDomainAdapter>,
        b: &mut Budget,
    ) -> Result<Option<(ProjectDocumentBytes, u64)>> {
        // Warm保原算法；新opener合同默认关闭，不能借action hook省opening。
        if self.warm_images.is_some()
            || self.index.is_none()
            || !adapter.supports_retained_working_state_open()
        {
            return Ok(None);
        }
        raw.check(self.project, Role::RawBody)?;
        // caller已完成原物理读/hash；此处额外防御性重hash也先计入同一work。
        b.work(raw.length)?;
        require(
            raw.length == fresh.len() as u64 && BlobId::for_bytes(fresh) == raw.digest,
            "retained Full requires freshly verified complete raw bytes",
        )?;
        let text = [&codec.domain, &codec.canonical_codec, &codec.working_schema]
            .into_iter()
            .try_fold(0usize, |n, s| n.checked_add(s.len()))
            .and_then(|n| n.checked_mul(2))
            .and_then(|n| n.checked_add(2 * size_of::<ObjectRef>() + 128))
            .ok_or_else(|| budget("retained Full scan identity width"))?;
        let scan = self
            .resolved
            .len()
            .checked_mul(text)
            .ok_or_else(|| budget("retained Full scan work"))?;
        b.work(u64::try_from(scan).map_err(|_| budget("retained Full scan width"))?)?;
        for found in self.resolved.values() {
            let Representation::Full {
                body,
                semantic_digest: known_digest,
            } = &found.record.representation
            else {
                continue;
            };
            if found.record.owner != owner
                || &found.record.codec != codec
                || body != raw
                || *known_digest != semantic_digest
                || found
                    .opened_by
                    .as_ref()
                    .is_none_or(|known| !Arc::ptr_eq(known, adapter))
            {
                continue;
            }
            let Some(root) = found.body.working_state() else {
                continue;
            };
            if !found.body.is_materialized() {
                continue;
            }
            let maximum = adapter
                .persistence_descriptor()
                .ok_or_else(|| invalid("retained Full current descriptor missing"))?
                .max_body_bytes;
            let compare = raw
                .length
                .checked_mul(2)
                .ok_or_else(|| budget("retained Full byte comparison"))?;
            b.work(compare)?;
            let expected = found.body.materialize(
                usize::try_from(maximum)
                    .map_err(|_| budget("retained Full materialization width"))?,
            )?;
            require(expected == fresh, "retained Full complete baseline differs")?;
            if !crate::domain_preparation::validate_retained_open(
                adapter.as_ref(),
                owner,
                fresh,
                root.as_ref(),
                semantic_digest,
                b,
            )? {
                return Ok(None);
            }
            // 当前hook可能观察到Host规则变化；完整codec/domain在消费之前再查。
            let identity = codec
                .domain
                .len()
                .checked_add(codec.canonical_codec.len())
                .and_then(|n| n.checked_add(codec.working_schema.len()))
                .and_then(|n| n.checked_mul(2))
                .and_then(|n| n.checked_add(size_of::<CodecIdentity>() + 64))
                .ok_or_else(|| budget("retained Full current codec allocation"))?;
            let identity = u64::try_from(identity)
                .map_err(|_| budget("retained Full codec allocation width"))?;
            b.work(identity)?;
            b.stage(identity)?;
            b.resident(identity)?;
            descriptor_matches(&runtime::descriptor(adapter.as_ref())?, codec)?;
            let canonical_len = found
                .canonical_len
                .ok_or_else(|| invalid("retained Full canonical length missing"))?;
            require(
                canonical_len > 0
                    && canonical_len <= maximum
                    && root
                        .preparation_metrics()
                        .is_some_and(|m| m.canonical_bytes == canonical_len),
                "retained Full canonical metadata differs from current root",
            )?;
            let metadata = (size_of::<ResolvedImage>()
                + 2 * size_of::<Arc<dyn ProjectDomainAdapter>>()
                + 64) as u64;
            b.work(metadata)?;
            b.stage(metadata)?;
            b.resident(metadata)?;
            crate::reference_format::history_ledger::reserve_reuse_tree_insert::<
                ImageId,
                ResolvedImage,
            >(self.resolved.len(), b)?;
            return Ok(Some((found.body.clone(), canonical_len)));
        }
        Ok(None)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "load_full_open_tests.rs"]
mod tests;
