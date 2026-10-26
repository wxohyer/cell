//! Derived quota over exact fact objects. This private persistent lookup is
//! never serialized and cannot certify a payload/auth/body closure.
use super::*;
pub(crate) fn admit(
    current: &QuotaSet,
    project: db::ProjectId,
    objects: &[ObjectRef],
    b: &mut Budget,
) -> Result<QuotaSet> {
    // Role admission is scalar work, not an extra graph-node visit. QuotaSet
    // independently charges its bounded sort/merge/route-copy work and nodes.
    b.work(
        (objects.len() as u64)
            .checked_mul(std::mem::size_of::<Role>() as u64)
            .ok_or_else(|| budget("result role admission work"))?,
    )?;
    for reference in objects {
        require(
            matches!(
                reference.role,
                Role::Request | Role::Diff | Role::TerminalResult
            ),
            "result detail role",
        )?;
    }
    let next = current.admit(project, objects.iter().cloned(), b)?;
    require(
        next.logical_bytes() <= 16 * 1024 * 1024,
        "result detail unique logical bytes; compaction/backpressure required",
    )?;
    Ok(next)
}
