//! Reuse the immutable bytes already owned by this resolver's exact Full image.
//! The caller still reads and hashes the Saved RawBody before calling finish.
use super::*;

pub(super) fn can_borrow(
    image: &ResolvedImage,
    content: &ObjectRef,
    b: &mut Budget,
) -> Result<bool> {
    b.work((2 * std::mem::size_of::<ObjectRef>()) as u64)?;
    let Representation::Full { body, .. } = &image.record.representation else {
        return Ok(false);
    };
    // is_materialized only observes OnceLock. Never encode to discover whether
    // this attempt may omit a new retained baseline allocation.
    Ok(body == content && image.body.is_materialized())
}

pub(super) fn finish(
    image: &ResolvedImage,
    content: &ObjectRef,
    fresh: Vec<u8>,
    borrowed: bool,
    b: &mut Budget,
) -> Result<ProjectDocumentBytes> {
    let root = image
        .body
        .working_state()
        .ok_or_else(|| invalid("Saved typed semantic root absent"))?;
    if !borrowed {
        return Ok(ProjectDocumentBytes::with_baseline(root.clone(), fresh));
    }
    // A paid borrow may not fall back to retaining fresh bytes: its resident
    // charge excluded that allocation. Failed qualification/comparison rejects.
    require(
        can_borrow(image, content, b)?,
        "Saved baseline reuse identity changed",
    )?;
    let work = content
        .length
        .checked_mul(2)
        .ok_or_else(|| budget("Saved baseline comparison work"))?;
    b.work(work)?;
    require(
        fresh.len() as u64 == content.length,
        "Saved baseline fresh length differs",
    )?;
    let maximum = usize::try_from(content.length)
        .map_err(|_| budget("Saved baseline comparison width"))?;
    // The immutable OnceLock was populated before the fresh read; this access
    // cannot call the encoder or acquire another document's byte identity.
    let existing = image.body.materialize(maximum)?;
    require(
        existing == fresh.as_slice(),
        "Saved baseline complete bytes differ",
    )?;
    // Fresh IO/staging remains charged. Only the redundant owning baseline is
    // avoided; the existing Body stays alive through this prepaid Arc carrier.
    Ok(image.body.clone())
}
