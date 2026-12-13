//! Shared checked arithmetic and container-layout cost primitives for
//! `incremental_adapter` budget proofs. All functions are pure, allocation-free,
//! and independent of concrete Blueprint node or library types.

use super::invalid;
use cell_project::ProjectCommandError;
use cell_semantics::{SemanticIdentity, SemanticRef};
use std::mem::size_of;

#[inline]
pub(crate) fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("blueprint budget addition overflow"))
}

#[inline]
pub(crate) fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    mul_ctx(a, b, "blueprint budget multiplication overflow")
}

#[inline]
pub(crate) fn mul_ctx(a: u64, b: u64, context: &'static str) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b).ok_or_else(|| invalid(context))
}

#[inline]
pub(crate) fn sum(values: &[u64]) -> Result<u64, ProjectCommandError> {
    values.iter().try_fold(0u64, |acc, &v| add(acc, v))
}

#[inline]
pub(crate) fn levels(n: u64) -> u64 {
    u64::from(u64::BITS - n.max(1).leading_zeros())
}

#[inline]
pub(crate) fn text_bytes(n: usize) -> Result<u64, ProjectCommandError> {
    add(n as u64, 64)
}

// Rust 1.100.1 BTreeMap / BTreeSet (B=6). Charge every node as an internal
// node, including child links and the existing header/allocator allowance.
pub(super) const BTREE_MIN_ENTRIES: u64 = 5;
const BTREE_CAPACITY: usize = 11;
const BTREE_OVERHEAD: usize = 12 * size_of::<usize>() + 256;

/// One independent tree. Empty mutable maps with a retained leaf and forests
/// with multiple roots must account for those roots at the call site.
#[inline]
pub(super) const fn btree_nodes(entries: u64) -> u64 {
    entries.div_ceil(BTREE_MIN_ENTRIES)
}

/// Static layout widths only. A tuple layout may include alignment padding
/// that is absent when keys and values occupy separate arrays.
#[inline]
pub(super) const fn btree_node_bytes_for_width(width: usize) -> u64 {
    (BTREE_CAPACITY * width + BTREE_OVERHEAD) as u64
}

#[inline]
pub(super) const fn btree_node_bytes<K, V>() -> u64 {
    btree_node_bytes_for_width(size_of::<K>() + size_of::<V>())
}

/// Width measured by a visitor. Leave overflow diagnostics to that visitor.
#[inline]
pub(super) fn checked_btree_node_bytes(width: u64) -> Option<u64> {
    width
        .checked_mul(BTREE_CAPACITY as u64)?
        .checked_add(BTREE_OVERHEAD as u64)
}

#[inline]
pub(super) fn btree_bytes_ctx<K, V>(
    n: u64,
    context: &'static str,
) -> Result<u64, ProjectCommandError> {
    if n == 0 {
        return Ok(0);
    }
    mul_ctx(btree_nodes(n), btree_node_bytes::<K, V>(), context)
}

#[inline]
pub(crate) fn btree_bytes<K, V>(n: u64) -> Result<u64, ProjectCommandError> {
    btree_bytes_ctx::<K, V>(n, "blueprint budget multiplication overflow")
}

/// Owned native memory upper bound for one `SemanticRef`.
pub(crate) fn semantic_ref_native(reference: &SemanticRef) -> Result<u64, ProjectCommandError> {
    let identity_more = match &reference.identity {
        SemanticIdentity::Persistent { .. } => 0,
        SemanticIdentity::Runtime { local, .. } => text_bytes(local.len())?,
        SemanticIdentity::DocumentPath { path, .. } => text_bytes(path.as_str().len())?,
    };
    sum(&[
        size_of::<SemanticRef>() as u64,
        128,
        text_bytes(reference.kind.as_str().len())?,
        identity_more,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn btree_bytes_match_map_set_and_padded_entry_layouts() {
        let overhead = 12 * size_of::<usize>() as u64 + 256;
        let map = 11 * (size_of::<u8>() + size_of::<u64>()) as u64 + overhead;
        let set = 11 * size_of::<u64>() as u64 + overhead;
        let tuple = 11 * size_of::<(u8, u64)>() as u64 + overhead;
        assert_eq!(btree_node_bytes_for_width(size_of::<(u8, u64)>()), tuple);
        assert_eq!(checked_btree_node_bytes(9), Some(map));
        for (entries, nodes) in [(0, 0), (1, 1), (5, 1), (6, 2), (10, 2), (11, 3), (12, 3)] {
            assert_eq!(btree_bytes::<u8, u64>(entries), Ok(nodes * map));
            assert_eq!(btree_bytes::<u64, ()>(entries), Ok(nodes * set));
            assert_eq!(btree_bytes::<(u8, u64), ()>(entries), Ok(nodes * tuple));
        }
    }

    #[test]
    fn btree_costs_reject_width_and_count_overflow_with_the_original_context() {
        let overhead = 12 * size_of::<usize>() as u64 + 256;
        let width = (u64::MAX - overhead) / 11;
        assert_eq!(checked_btree_node_bytes(width), Some(width * 11 + overhead));
        assert_eq!(checked_btree_node_bytes(width + 1), None);
        assert_eq!(checked_btree_node_bytes(u64::MAX), None);

        let unit = 11 * 8 + overhead;
        let nodes = u64::MAX / unit;
        let entries = nodes * 5;
        assert_eq!(btree_bytes::<u64, ()>(entries), Ok(nodes * unit));
        assert_eq!(
            btree_bytes::<u64, ()>(entries + 1),
            Err(invalid("blueprint budget multiplication overflow"))
        );
        assert_eq!(btree_nodes(u64::MAX), 1 + (u64::MAX - 1) / 5);
        assert_eq!(
            btree_bytes_ctx::<u64, ()>(u64::MAX, "caller context"),
            Err(invalid("caller context"))
        );
    }
}
