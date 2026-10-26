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

#[cfg(test)]
mod tests;
