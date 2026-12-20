//! 领域增量壳体分配上界估算辅助函数（供编辑器增量适配器预算校验使用）。

use std::collections::BTreeMap;

use db::AssetId;

use crate::ProjectChange;

/// Pure numeric upper bound for a single-asset domain delta shell allocation.
/// Excludes delta input ownership, paired semantic Diff payloads, document roots,
/// source reads, and later wrappers.
pub fn project_domain_delta_shell_upper_bound(
    domain: &str,
    working_schema: &str,
    label_bytes_upper: usize,
) -> Result<u64, crate::ProjectCommandError> {
    use crate::budget::Native;
    use std::mem::{align_of, size_of};

    const CHANGE_SET_SHELL_BYTES: u64 = 512;
    const RESOURCE_OPERATION_SHELL_BYTES: u64 = 1024;
    const ALLOCATION_GUARD_BYTES: u64 = 64;
    const EXISTING_ROOT_PROJECTION_GUARD_BYTES: u64 = 256;
    const CAPABILITY: &str = "project.domain.edit";
    const UUID_HYPHENATED_BYTES: usize = 36;
    const SCOPE_DEPTH: usize = 4;
    let calculate = || -> Option<u64> {
        let mut n = Native(
            CHANGE_SET_SHELL_BYTES
                .checked_add(2 * size_of::<usize>() as u64)?
                .checked_add(EXISTING_ROOT_PROJECTION_GUARD_BYTES)?,
        );
        let text = |n: &mut Native, length: usize| -> Option<()> {
            n.add(
                u64::try_from(length)
                    .ok()?
                    .checked_add(ALLOCATION_GUARD_BYTES)?,
            )
        };
        let formatted_id = |n: &mut Native, prefix: &str| -> Option<()> {
            let length = prefix
                .len()
                .checked_add(1)?
                .checked_add(UUID_HYPHENATED_BYTES)?;
            n.add(
                u64::try_from(length)
                    .ok()?
                    .checked_mul(2)?
                    .checked_add(ALLOCATION_GUARD_BYTES)?,
            )
        };
        n.add(RESOURCE_OPERATION_SHELL_BYTES.checked_mul(4)?.checked_add(256)?)?;
        text(&mut n, label_bytes_upper)?;
        text(&mut n, label_bytes_upper)?;
        text(&mut n, CAPABILITY.len())?;
        n.vector::<AssetId>(1)?;
        n.vector::<AssetId>(1)?;
        n.vector::<AssetId>(0)?;
        for _ in 0..2 {
            n.vector::<ProjectChange>(2)?;
            n.add(
                (2 * size_of::<usize>() as u64)
                    .checked_add(align_of::<Vec<ProjectChange>>() as u64)?
                    .checked_add(ALLOCATION_GUARD_BYTES)?,
            )?;
        }
        for _ in 0..2 {
            n.vector::<crate::AuthorizationRequirement>(4)?;
            text(&mut n, CAPABILITY.len())?;
            n.vector::<String>(SCOPE_DEPTH.checked_mul(2)?)?;
            text(&mut n, "project".len())?;
            formatted_id(&mut n, db::ProjectId::PREFIX)?;
            text(&mut n, "asset".len())?;
            formatted_id(&mut n, AssetId::PREFIX)?;
        }
        for bytes in [
            size_of::<BTreeMap<db::BlobId, Vec<u8>>>(),
            size_of::<BTreeMap<db::BlobId, u64>>(),
        ] {
            n.add(
                (bytes as u64)
                    .checked_add(2 * size_of::<usize>() as u64)?
                    .checked_add(ALLOCATION_GUARD_BYTES)?,
            )?;
        }
        text(&mut n, working_schema.len())?;
        text(&mut n, domain.len())?;
        text(&mut n, domain.len())?;
        Some(n.0)
    };
    calculate().ok_or_else(|| {
        crate::ProjectCommandError::new(
            crate::ProjectErrorCode::BudgetExceeded,
            "domain delta shell upper overflow",
        )
    })
}
