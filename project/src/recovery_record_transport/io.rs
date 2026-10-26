use super::*;
use crate::publication::ProjectPublisher;
use cell_storage::{AsyncStorage, StorageScheme};

fn persist_cost(len: u64) -> Result<u64> {
    add(mul(32, add(len, 64)?)?, 65536)
}
fn read_cost(len: u64) -> Result<u64> {
    add(mul(16, add(len, 64)?)?, 65536)
}
fn json_cost(len: u64, items: u64) -> Result<u64> {
    add(mul(8, add(len, 64)?)?, items)
}
fn locked(p: &PreparedRecoveryTransportV1) -> Result<std::sync::MutexGuard<'_, Budget>> {
    p.budget
        .lock()
        .map_err(|_| TransportError::Invalid("budget lock"))
}
// Each attempt has its own ticket. Unused failed-attempt escrow remains in the
// plan ledger and cannot be borrowed/refunded by a later attempt.
struct Ticket {
    left: u64,
}
impl Ticket {
    fn charge(&mut self, b: &mut Budget, n: u64) -> Result<()> {
        ensure(n <= self.left, "attempt escrow")?;
        b.charge_escrow(n)?;
        self.left -= n;
        Ok(())
    }
}
pub(super) async fn persist<S: AsyncStorage>(
    publisher: &ProjectPublisher<S>,
    prepared: &PreparedRecoveryTransportV1,
    options: PersistOptions,
    context: &OperationContext,
) -> Result<RecoveryTransportReceiptV1> {
    let cost = prepared
        .objects
        .values()
        .try_fold(0, |sum, o| add(sum, persist_cost(o.len)?))?;
    {
        locked(prepared)?.escrow(cost)?;
    }
    let mut ticket = Ticket { left: cost };
    let caps = publisher
        .storage()
        .capabilities_async(StorageScheme::Project)
        .await?;
    ensure(
        !caps.read_only && caps.atomic_replace,
        "backend immutable put capability",
    )?;
    // Manifest is last even when its SHA sorts before children.
    for object in prepared
        .objects
        .values()
        .filter(|o| o.hash != prepared.root.blob)
        .chain(prepared.objects.get(&prepared.root.blob))
    {
        let bytes = object.bytes()?;
        context.check(object.len)?;
        {
            let mut ledger = locked(prepared)?;
            ticket.charge(&mut *ledger, persist_cost(object.len)?)?;
        }
        let actual = publisher
            .store_object_bounded(bytes, &context.clone().with_budget(object.len))
            .await?;
        ensure(actual == object.hash, "put identity")?;
        if options.parent_barrier {
            let path = crate::publication::object_path(object.hash)?;
            publisher.storage().flush_parent_async(&path).await?;
        }
        // New-store helper does not read back. Verify on BOTH store branches.
        let observed = publisher
            .object_bounded(
                object.hash,
                object.len,
                &context.clone().with_budget(object.len),
            )
            .await?;
        ensure(observed.as_slice() == bytes, "post-put exact readback")?;
    }
    ensure(ticket.left == 0, "persist plan completion")?;
    Ok(RecoveryTransportReceiptV1 {
        root: prepared.root.clone(),
        parent_barrier_completed: options.parent_barrier,
        durable_flush: caps.durable_flush,
        usage: locked(prepared)?.usage,
    })
}
async fn load<S: AsyncStorage>(
    publisher: &ProjectPublisher<S>,
    hash: BlobId,
    len: u64,
    cache: &mut BTreeMap<BlobId, ProjectDocumentBytes>,
    b: &mut Budget,
    ticket: Option<&mut Ticket>,
    context: &OperationContext,
) -> Result<ProjectDocumentBytes> {
    if let Some(body) = cache.get(&hash) {
        ensure(
            body.size_upper_bound() as u64 == len,
            "cache length binding",
        )?;
        return Ok(body.clone());
    }
    context.check(len)?;
    let cost = read_cost(len)?;
    if let Some(t) = ticket {
        t.charge(b, cost)?;
    } else {
        b.work(cost)?;
    }
    let bytes = publisher
        .object_bounded(hash, len, &context.clone().with_budget(len))
        .await?;
    // ONE raw Vec moved into ONE immutable handle, including data/body aliases.
    let body = ProjectDocumentBytes::from(bytes);
    cache.insert(hash, body.clone());
    Ok(body)
}
fn raw(body: &ProjectDocumentBytes, len: u64) -> Result<&[u8]> {
    body.materialize(usize::try_from(len).map_err(|_| TransportError::Overflow)?)
        .map_err(|_| TransportError::Budget("cached bytes"))
}
fn check_data<'a>(
    d: RecoveryRecordDataObjectV1<'a>,
    r: &TransportDataRefV1,
) -> Result<RecoveryRecordDataV1<'a>> {
    ensure(
        d.schema_version == DATA_VERSION && d.project == r.project && d.data.kind() == r.kind,
        "data role/project/kind",
    )?;
    Ok(d.data)
}
pub(super) async fn read<S: AsyncStorage>(
    publisher: &ProjectPublisher<S>,
    expected_project: db::ProjectId,
    root: &RecoveryTransportManifestRefV1,
    limits: TransportLimits,
    context: &OperationContext,
) -> Result<ResolvedRecoveryTransportV1> {
    let mut b = Budget::new(limits)?;
    ensure(root.project == expected_project, "root project")?;
    bounded(
        root.logical_length > 0 && root.logical_length <= MIB,
        "manifest bytes",
    )?;
    b.staging(
        root.logical_length,
        root.logical_length,
        root.logical_length,
    )?;
    let mut cache = BTreeMap::new();
    let bytes = load(
        publisher,
        root.blob,
        root.logical_length,
        &mut cache,
        &mut b,
        None,
        context,
    )
    .await?;
    b.work(json_cost(root.logical_length, 100000)?)?;
    let manifest: RecoveryRecordTransportManifestV1 = codec::decode(
        raw(&bytes, root.logical_length)?,
        MIB,
        true,
        &mut b,
        0,
        &mut [],
    )?;
    // All full refs, cardinalities, U/L/J, staging and future work BEFORE ANY child IO.
    let inv = manifest.inventory(root, limits)?;
    b.staging(inv.u, inv.l, inv.j)?;
    b.usage.unique_bytes = inv.u;
    b.usage.unique_objects = inv.objects.len() as u64;
    let mut future = 0;
    for (hash, len) in &inv.objects {
        if !cache.contains_key(hash) {
            future = add(future, read_cost(*len)?)?;
        }
    }
    for r in manifest.data_refs() {
        future = add(future, json_cost(r.logical_length, limits.items)?)?;
    }
    future = add(future, add(limits.operations, limits.copies)?)?;
    b.escrow(future)?;
    let mut ticket = Ticket { left: future };
    let mut used = vec![false; manifest.bodies.len()];
    let mut decoded = Vec::new();
    for r in manifest.data_refs() {
        let body = load(
            publisher,
            r.blob,
            r.logical_length,
            &mut cache,
            &mut b,
            Some(&mut ticket),
            context,
        )
        .await?;
        ticket.charge(&mut b, json_cost(r.logical_length, limits.items)?)?;
        let d: RecoveryRecordDataObjectV1<'static> = codec::decode(
            raw(&body, r.logical_length)?,
            limits.data_bytes(r.kind),
            false,
            &mut b,
            manifest.bodies.len(),
            &mut used,
        )?;
        let data = check_data(d, r)?;
        if let RecoveryRecordDataV1::Metadata {
            label,
            merge_key,
            capability,
            ..
        } = &data
        {
            ensure(
                label.len() <= 4096
                    && capability.len() <= 128
                    && merge_key.as_ref().is_none_or(|s| s.len() <= 4096),
                "archive field bounds",
            )?;
        }
        decoded.push(data);
    }
    ensure(used.iter().all(|x| *x), "unused body table")?;
    // Discovery consumes occurrence units from the same ticket's total escrow.
    // Reflect those units in ticket bookkeeping without charging them a second time.
    let occurrences = add(b.usage.operations, b.usage.copies)?;
    ticket.left = ticket
        .left
        .checked_sub(occurrences)
        .ok_or(TransportError::Invalid("occurrence ticket"))?;
    let mut bodies = Vec::new();
    for r in &manifest.bodies {
        bodies.push(
            load(
                publisher,
                r.blob,
                r.logical_length,
                &mut cache,
                &mut b,
                Some(&mut ticket),
                context,
            )
            .await?,
        );
    }
    let mut data = decoded.into_iter();
    let RecoveryRecordDataV1::Metadata {
        id,
        label,
        merge_key,
        affected_assets,
        capability,
        forward_requirements,
        reverse_requirements,
        objects,
    } = data.next().ok_or(TransportError::Codec)?
    else {
        return Err(TransportError::Codec);
    };
    ensure(
        label.len() <= 4096
            && capability.len() <= 128
            && merge_key.as_ref().is_none_or(|s| s.len() <= 4096),
        "archive field bounds",
    )?;
    let RecoveryRecordDataV1::Operations { operations } =
        data.next().ok_or(TransportError::Codec)?
    else {
        return Err(TransportError::Codec);
    };
    let RecoveryRecordDataV1::ForwardChanges { changes: forward } =
        data.next().ok_or(TransportError::Codec)?
    else {
        return Err(TransportError::Codec);
    };
    let RecoveryRecordDataV1::ReverseChanges { changes: reverse } =
        data.next().ok_or(TransportError::Codec)?
    else {
        return Err(TransportError::Codec);
    };
    let mut labels = Vec::new();
    let mut hydrated = Vec::new();
    for operation in operations {
        hydrated.push(operation.hydrate(&bodies, &mut labels)?);
    }
    let record = RecoveryHistoryRecord {
        id,
        label: label.into_owned(),
        merge_key: merge_key.map(Cow::into_owned),
        affected_assets: affected_assets.into_owned(),
        operations: hydrated,
        forward_changes: forward.into_owned(),
        reverse_changes: reverse.into_owned(),
        capability: capability.into_owned(),
        forward_requirements: forward_requirements.into_owned(),
        reverse_requirements: reverse_requirements.into_owned(),
        objects: objects.into_owned(),
    };
    // Unused conservative occurrence escrow stays reserved, not refunded for reuse.
    Ok(ResolvedRecoveryTransportV1 {
        record,
        observed_working_schemas: labels,
        usage: b.usage,
    })
}
