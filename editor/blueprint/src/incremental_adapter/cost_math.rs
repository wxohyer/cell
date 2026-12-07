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

/// Rust `BTreeMap` / `BTreeSet` (B=6) structural node overhead upper bound.
#[inline]
pub(crate) fn btree_bytes<K, V>(n: u64) -> Result<u64, ProjectCommandError> {
    if n == 0 {
        return Ok(0);
    }
    mul(
        1 + (n - 1) / 5,
        (11 * (size_of::<K>() + size_of::<V>()) + 12 * size_of::<usize>() + 256) as u64,
    )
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
