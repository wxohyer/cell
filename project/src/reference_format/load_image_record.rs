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

pub(super) fn clone_owned(record: &Image, b: &mut Budget) -> Result<Image> {
    let Image {
        pinned_content,
        auxiliary,
        author_revision: _,
        id: _,
        owner: _,
        codec,
        representation,
    } = record;
    let count = pinned_content
        .len()
        .checked_add(auxiliary.len())
        .ok_or_else(|| budget("Image owning copy item count"))?;
    let walk = (count as u64)
        .checked_mul((size_of::<db::BlobReference>() + size_of::<usize>()) as u64)
        .and_then(|n| n.checked_add(size_of::<Image>() as u64))
        .ok_or_else(|| budget("Image owning copy metadata walk"))?;
    // Only borrowed lengths are inspected, and their complete bounded walk is
    // prepaid before counting any deep clone. No payload is serialized here.
    b.work(walk)?;
    let CodecIdentity {
        domain,
        canonical_codec,
        canonical_version: _,
        working_schema,
        delta_version: _,
    } = codec;
    let mut native = Native(size_of::<Image>() as u64);
    for text in [domain, canonical_codec, working_schema] {
        native
            .text(text)
            .ok_or_else(|| budget("Image owning codec copy overflow"))?;
    }
    for references in [pinned_content, auxiliary] {
        native
            .vector::<db::BlobReference>(references.len())
            .ok_or_else(|| budget("Image owning blob vector overflow"))?;
        for db::BlobReference {
            role,
            blob: _,
            len: _,
        } in references
        {
            native
                .text(role)
                .ok_or_else(|| budget("Image owning blob role overflow"))?;
        }
    }
    // These closed variants contain only fixed IDs/Refs. An added schema field
    // must be considered explicitly instead of silently gaining free clones.
    let ObjectRef {
        role: _,
        version: _,
        project: _,
        digest: _,
        length: _,
    } = match representation {
        Representation::Full {
            body,
            semantic_digest: _,
        } => body,
        Representation::Delta {
            base: _,
            delta,
            reverse: _,
        } => delta,
    };
    reserve(native.0, b)?;
    Ok(record.clone())
}
