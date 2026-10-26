//! Cumulative uncovered payload account. Ordinary ACK does not cover frames;
//! only a verified checkpoint/Save boundary retires this derived lookup.
use super::*;
pub(crate) fn admit(
    current: &QuotaSet,
    project: db::ProjectId,
    refs: impl IntoIterator<Item = ObjectRef>,
    b: &mut Budget,
) -> Result<QuotaSet> {
    let next = current.admit(project, refs, b)?;
    require(
        next.logical_bytes() <= 64 << 20,
        "uncovered unique logical payload cap",
    )?;
    Ok(next)
}
