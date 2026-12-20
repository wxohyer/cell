//! Share only immutable Image metadata, never a resolver's validation credit.
use super::*;
use crate::reference_format::native_allocation::Native;
use std::mem::size_of;

fn reserve(bytes: u64, b: &mut Budget) -> Result<()> {
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)
}

pub(super) fn retain(record: Image, b: &mut Budget) -> Result<Arc<Image>> {
    // The decoded Strings and Vecs move into this allocation. Their original
    // decode charge stays paid; this new Arc needs its own fixed carrier and
    // control block before allocation, using the existing 64-byte Arc guard.
    let bytes = (size_of::<Image>() as u64)
        .checked_add((2 * size_of::<usize>()) as u64)
        .and_then(|n| n.checked_add(64))
        .ok_or_else(|| budget("shared Image record carrier overflow"))?;
    reserve(bytes, b)?;
    Ok(Arc::new(record))
}

pub(super) fn copy_domain(record: &Image, b: &mut Budget) -> Result<String> {
    // WorkingCopy owns its domain String; it cannot move that field out of the
    // shared record or inherit the old owning-record clone's allocation charge.
    let mut native = Native(0);
    native
        .text(&record.codec.domain)
        .ok_or_else(|| budget("Image domain copy overflow"))?;
    reserve(native.0, b)?;
    Ok(record.codec.domain.clone())
}

