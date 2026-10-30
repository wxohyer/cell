//! 同一Cold作业内已独立验证M的immutable双Diff数据候选。这里不验证N原因，
//! 不授旧权限/规则/EntryReuse信用；N先完成原完整构造和鲜Diff/expected Ref。
use super::*;
use std::mem::size_of;

pub(super) fn candidate<'m>(
    source: Option<&'m ValidatedState>,
    project: db::ProjectId,
    reference: &ObjectRef,
    entry: &Entry,
    effect: &Effect,
    optional: &mut Budget,
) -> Option<&'m crate::ProjectChangeSet> {
    let source = source?;
    // source=None是零成本旧路。Some的project/两判别与三借用指针也先付work。
    let source_gate = (2 * size_of::<db::ProjectId>() + 5 * size_of::<usize>()) as u64;
    pay_optional(optional, source_gate)?;
    if source.reference.project != project {
        return None;
    }
    let Origin::Single { request } = &entry.origin else {
        return None;
    };
    let Effect::DomainFull {
        forward_diff,
        reverse_diff,
        ..
    } = effect
    else {
        return None;
    };
    find(
        &source.history,
        project,
        reference,
        entry.logical_id,
        request,
        forward_diff,
        reverse_diff,
        optional,
    )
}

/// 只借已有StoredEntry完整Ref，绝不encode M来制造相等的引用。work-only可选
/// scope由Core在原successWork之外划出；不足整个扫描上界时连遍历也不开始。
#[allow(clippy::too_many_arguments)]
fn find<'m>(
    history: &'m db::OperationHistory<crate::ProjectChangeSet>,
    project: db::ProjectId,
    reference: &ObjectRef,
    logical_id: db::ChangeSetId,
    request: &ObjectRef,
    forward: &ObjectRef,
    reverse: &ObjectRef,
    optional: &mut Budget,
) -> Option<&'m crate::ProjectChangeSet> {
    pay_optional(optional, reference_gate_work())?;
    for (r, role) in [
        (reference, Role::HistoryEntry),
        (request, Role::Request),
        (forward, Role::Diff),
        (reverse, Role::Diff),
    ] {
        // 不调用会格式化错误String的check；这些只是可选数据身份gate。
        if r.project != project || r.role != role || r.version != VERSION {
            return None;
        }
    }
    let work = scan_work(history)?;
    pay_optional(optional, work)?;
    let (undo, redo) = history.entries_for_backup();
    // HistoryIter的front/back Vec会分配，所以不能用iter_undo/iter_redo/iter/collect。
    // HistoryEntries只是借用，get(i)在Sequence内部用固定局部变量沿树行走。
    for entries in [undo, redo] {
        for index in 0..entries.len() {
            let change = entries.get(index)?;
            let Some(stored) = change.reference_entry() else {
                continue;
            };
            if stored.reference != *reference
                || stored.request != *request
                || change.id != logical_id
            {
                continue;
            }
            let Effect::DomainFull {
                forward_diff,
                reverse_diff,
                ..
            } = &stored.effect
            else {
                continue;
            };
            if forward_diff == forward && reverse_diff == reverse {
                return Some(change);
            }
        }
    }
    None
}
fn pay_optional(b: &mut Budget, work: u64) -> Option<()> {
    if b.remaining_allowance().work < work {
        return None;
    }
    // 余额检查与实际扣费之间没有其它消费者；不会构造预算错误String。
    b.work(work).ok()
}
fn reference_gate_work() -> u64 {
    // 四Ref各比较project/role/version的两操作数；长度/digest随后逐行完整比较。
    (4 * (2 * size_of::<db::ProjectId>() + 2 * size_of::<Role>() + 2 * size_of::<u32>())) as u64
}
fn scan_work(history: &db::OperationHistory<crate::ProjectChangeSet>) -> Option<u64> {
    let (undo, redo) = history.entries_for_backup();
    let count = undo.len().checked_add(redo.len())?;
    if count as u128 > HISTORY_COUNT as u128 {
        return None;
    }
    let (undo_root, redo_root) = history.root_views();
    let height = undo_root
        .map_or(0, |r| r.height())
        .max(redo_root.map_or(0, |r| r.height()));
    if height > 32 {
        return None;
    }
    // 每get层最多两cached count/两指针及判别；每行完整比较Entry/Request/
    // 双Diff共4个ObjectRef与一个logical ID。真实树高度/行数已缓存在原history。
    let path_step = 2usize
        .checked_mul(size_of::<u128>())?
        .checked_add(2 * size_of::<usize>() + size_of::<u32>())?;
    let per_row = (height as usize)
        .checked_add(1)?
        .checked_mul(path_step)?
        .checked_add(4 * size_of::<ObjectRef>() + size_of::<db::ChangeSetId>())?;
    u64::try_from(count.checked_mul(per_row)?).ok()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "load_diff_loan_tests.rs"]
mod tests;
