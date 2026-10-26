//! Borrow-only reservation for the bytes directly retained by one ObjectBatch.
//!
//! Payload is the exact sum of encoded Arc slice lengths PER map entry. Shared
//! storage is conservatively charged again, not treated as globally free.
//! Metadata is a policy model, NOT allocator usable size, peak, RSS or a complete
//! reachable-graph census. It includes the batch header, container slots, Arc
//! controls and owned ledger edge arrays; successful measurement neither clones
//! nor allocates (overflow uses the existing bounded error diagnostic).
//!
//! The BTree bound uses pinned Rust1.99 alloc::collections::btree:11 key/value
//! slots,12 child edges, non-root minimum5 keys. At most1+(n-1)/5 nodes; reserve
//! one possible retained root even when empty. Every modeled node includes all
//! slots, all child links, four header words, four allocation-slack words and
//! eight maximum-alignment units. This deliberately over-reserves leaf/layout
//! padding and must be reviewed when the toolchain/map implementation changes.
//!
//! EXCLUDED: external author/history/index roots and weak referent allocations;
//! the shared history projection cache's existing table/capacity/graph; caller
//! ticket/ref-slice/queue-node/outer Arc<ObjectBatch> allocations. Cache entries
//! here charge registration slots and controls only, never lock/upgrade/expand
//! the external cache or weak graph. history::walk checks durable+local<16384,
//! but confirm_verified_graph and codec::persist insert separately: this helper
//! makes NO all-path capacity-bound claim for that external cache.
//! ObjectRef/Key/Edge currently contain no owned heap strings/Vecs; compile-time
//! needs_drop checks and exhaustive batch/fact patterns force a layout review.
//! Callers must reserve these axes (plus their excluded own types) BEFORE clone;
//! this measurement has no policy cap and cannot raise any existing64MiB limit.
use super::{
    ObjectBatch, Result, budget,
    history_ledger::{Edge, Fact, Key},
};
use std::{
    collections::BTreeMap,
    mem::{align_of, needs_drop, size_of},
    sync::{Arc, atomic::AtomicUsize},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct RetainedWeight {
    pub payload_bytes: u64,
    pub metadata_bytes: u64,
}
const _: () = assert!(!needs_drop::<super::ObjectRef>());
const _: () = assert!(!needs_drop::<Key>());
const _: () = assert!(!needs_drop::<Edge>());

fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b)
        .ok_or_else(|| budget("retained weight addition overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64> {
    a.checked_mul(b)
        .ok_or_else(|| budget("retained weight multiplication overflow"))
}
fn count(n: usize) -> Result<u64> {
    u64::try_from(n).map_err(|_| budget("retained weight usize overflow"))
}
fn bytes<T>() -> Result<u64> {
    count(size_of::<T>())
}
fn slots<T>(n: usize) -> Result<u64> {
    mul(count(n)?, bytes::<T>()?)
}
fn allocation_slack() -> Result<u64> {
    mul(4, bytes::<usize>()?)
}
fn arc_control<T>() -> Result<u64> {
    add(
        add(
            mul(2, bytes::<AtomicUsize>()?)?,
            count(align_of::<T>() - 1)?,
        )?,
        allocation_slack()?,
    )
}
fn cache_arc_control<T>(_: &Arc<T>) -> Result<u64> {
    arc_control::<T>()
}
fn vector_slots<T>(values: &Vec<T>) -> Result<u64> {
    let slots = slots::<T>(values.capacity())?;
    if values.capacity() == 0 {
        Ok(slots)
    } else {
        add(slots, allocation_slack()?)
    }
}
fn btree_slots_for<K, V>(entries: u64) -> Result<u64> {
    let nodes = if entries == 0 {
        1
    } else {
        add(1, (entries - 1) / 5)?
    };
    let kv = add(bytes::<K>()?, bytes::<V>()?)?;
    let alignment = align_of::<K>()
        .max(align_of::<V>())
        .max(align_of::<usize>());
    let node = add(
        add(mul(11, kv)?, mul(20, bytes::<usize>()?)?)?,
        mul(8, count(alignment)?)?,
    )?;
    mul(nodes, node)
}
fn btree_slots<K, V>(values: &BTreeMap<K, V>) -> Result<u64> {
    btree_slots_for::<K, V>(count(values.len())?)
}

pub(crate) fn batch_retained_weight(batch: &ObjectBatch) -> Result<RetainedWeight> {
    let ObjectBatch {
        objects,
        refs,
        ledger_facts,
        index_nodes,
        history_nodes,
    } = batch;
    let mut payload = 0;
    let mut metadata = bytes::<ObjectBatch>()?;
    metadata = add(metadata, btree_slots(objects)?)?;
    metadata = add(metadata, btree_slots(refs)?)?;
    for value in objects.values() {
        payload = add(payload, count(value.len())?)?;
        metadata = add(metadata, arc_control::<u8>()?)?;
    }
    metadata = add(metadata, vector_slots(ledger_facts)?)?;
    for (_, fact) in ledger_facts {
        let Fact {
            reference: _,
            edges,
            complete: _,
        } = fact;
        metadata = add(metadata, arc_control::<Edge>()?)?;
        metadata = add(metadata, slots::<Edge>(edges.len())?)?;
    }
    metadata = add(metadata, vector_slots(index_nodes)?)?;
    metadata = add(metadata, vector_slots(history_nodes)?)?;
    // Current index/db history nodes contain at most u128-aligned inline data.
    // Only potential Arc control/alignment is charged, not the weak referent.
    let weak_control = arc_control::<u128>()?;
    metadata = add(metadata, mul(count(index_nodes.len())?, weak_control)?)?;
    metadata = add(metadata, mul(count(history_nodes.len())?, weak_control)?)?;
    if let Some((cache, _, _)) = history_nodes.first() {
        metadata = add(
            metadata,
            mul(count(history_nodes.len())?, cache_arc_control(cache)?)?,
        )?;
    }
    Ok(RetainedWeight {
        payload_bytes: payload,
        metadata_bytes: metadata,
    })
}

/// 单个普通事件的已持有facts与新投影缓冲峰值政策，不是Session/RSS计量。
/// 外部历史/共享cache/已有quota根仍由原生命周期保护，不在此重复展开。
/// 返回值包括facts和output同时存在；未知共享按重复持有保守收费。
pub(crate) fn regular_projection_peak(
    facts: &ObjectBatch,
    roots: u64,
    index_nodes: u64,
    generated_bytes: u64,
    largest_object: u64,
    all_refs: u64,
) -> Result<u64> {
    use super::{IndexNode, ObjectRef, StateRoot, WalFrame};
    let original = batch_retained_weight(facts)?;
    let generated = add(index_nodes, 2)?; // StateRoot与WalFrame。
    let output_objects = add(count(facts.objects.len())?, generated)?;
    let mut output_metadata = original.metadata_bytes;
    // original含克隆facts的原容器；再加完整新容器形状，保守覆盖搬迁时重叠。
    output_metadata = add(
        output_metadata,
        btree_slots_for::<db::BlobId, Arc<[u8]>>(output_objects)?,
    )?;
    output_metadata = add(
        output_metadata,
        btree_slots_for::<(super::Role, db::BlobId), ObjectRef>(all_refs)?,
    )?;
    output_metadata = add(output_metadata, mul(generated, arc_control::<u8>()?)?)?;
    let index_capacity = growth_capacity(count(facts.index_nodes.capacity())?, index_nodes)?;
    output_metadata = add(
        output_metadata,
        vector_capacity::<(std::sync::Weak<super::index::Node>, ObjectRef)>(index_capacity)?,
    )?;
    output_metadata = add(output_metadata, mul(index_nodes, arc_control::<u128>()?)?)?;

    // 原refs Vec、最终Arc slice及Frame.new_objects Vec可以同时存活。
    // Vec collect/push沿固定Rust1.99 RawVec策略；以2*(原cap+新增+4)覆盖增长。
    // 此处是受控capacity政策，不承诺allocator实际分配页/usable-size。
    let ref_vectors = mul(
        2,
        vector_capacity::<ObjectRef>(growth_capacity(0, all_refs)?)?,
    )?;
    let ref_slice = add(
        mul(all_refs, bytes::<ObjectRef>()?)?,
        arc_control::<ObjectRef>()?,
    )?;
    let ref_handles = add(
        mul(2, bytes::<Vec<ObjectRef>>()?)?,
        bytes::<Arc<[ObjectRef]>>()?,
    )?;
    let leaf_clone = add(
        vector_capacity::<(String, ObjectRef)>(16)?,
        mul(16, add(256, allocation_slack()?)?)?,
    )?;
    let branch_clone = mul(3, add(256, allocation_slack()?)?)?;
    let temporary = add(bytes::<IndexNode>()?, leaf_clone.max(branch_clone))?;
    let inline_values = add(bytes::<StateRoot>()?, bytes::<WalFrame>()?)?;
    // Audit默认collect_str会构造格式化String；BlobId::Display还同时持有
    // hex()的64字节String。最长固定ID为blob:64hex共69字节，逐项计scratch，
    // 不借其它容器的保守余量掩盖这两个临时分配。
    let formatter_scratch = add(
        mul(2, bytes::<String>()?)?,
        add(
            vector_capacity::<u8>(growth_capacity(0, 69)?)?,
            vector_capacity::<u8>(growth_capacity(0, 64)?)?,
        )?,
    )?;
    let facts_held = add(
        add(original.payload_bytes, original.metadata_bytes)?,
        arc_control::<ObjectBatch>()?,
    )?;
    let output_held = add(
        add(original.payload_bytes, generated_bytes)?,
        add(output_metadata, arc_control::<ObjectBatch>()?)?,
    )?;
    let conversion_buffer = add(
        add(largest_object, allocation_slack()?)?,
        bytes::<(Vec<u8>, usize)>()?,
    )?;
    // output_held已含最终Arc payload；当前编码Vec转Arc时另保一个最大对象buffer。
    [
        facts_held,
        roots,
        output_held,
        conversion_buffer,
        ref_vectors,
        ref_slice,
        ref_handles,
        temporary,
        inline_values,
        formatter_scratch,
    ]
    .into_iter()
    .try_fold(0, add)
}

fn growth_capacity(current: u64, additional: u64) -> Result<u64> {
    if current == 0 && additional == 0 {
        Ok(0)
    } else {
        mul(2, add(add(current, additional)?, 4)?)
    }
}
fn vector_capacity<T>(capacity: u64) -> Result<u64> {
    if capacity == 0 {
        Ok(0)
    } else {
        add(mul(capacity, bytes::<T>()?)?, allocation_slack()?)
    }
}

#[cfg(test)]
mod tests;
