//! 原结果/图像索引的完整 append 关系。只复用原 Index，不创建外部 proof/token。
use super::*;
use std::cmp::Ordering;
use std::mem::size_of;

fn add(a: u64, c: u64) -> Result<u64> {
    a.checked_add(c)
        .ok_or_else(|| budget("index append work overflow"))
}
fn mul(a: u64, c: u64) -> Result<u64> {
    a.checked_mul(c)
        .ok_or_else(|| budget("index append work overflow"))
}
fn compare_keys(left: &str, right: &str, b: &mut Budget) -> Result<Ordering> {
    // cmp 可能读取完整共同前缀；按两个输入的全部字节保守收费。
    b.work(add(left.len() as u64, right.len() as u64)?)?;
    Ok(left.cmp(right))
}
fn same_reference(left: &ObjectRef, right: &ObjectRef, b: &mut Budget) -> Result<bool> {
    b.work((2 * size_of::<ObjectRef>()) as u64)?;
    // 比较完整 role/version/project/digest/length，不把 digest 当成完整身份。
    Ok(left == right)
}

pub(super) fn verify_result_append(
    before: &Index,
    after: &Index,
    key: &str,
    terminal: &ObjectRef,
    b: &mut Budget,
) -> Result<()> {
    verify_single_append(before, after, key, terminal, Role::TerminalResult, b)
}

pub(super) fn verify_image_append(
    before: &Index,
    after: &Index,
    key: &str,
    image: &ObjectRef,
    b: &mut Budget,
) -> Result<()> {
    verify_single_append(before, after, key, image, Role::Image, b)
}

/// Prove the exact append using unchanged verified subtrees. A different
/// balanced representation retains the complete ordered comparison.
pub(super) fn verify_ready_append(
    before: &Index,
    after: &Index,
    key: &str,
    added: &ObjectRef,
    role: Role,
    b: &mut Budget,
) -> Result<()> {
    require(
        before.len().checked_add(1) == Some(after.len()),
        "WAL exact index append count",
    )?;
    added.check(added.project, role)?;
    if before.matches_insert(after, key, added, b)? {
        return Ok(());
    }
    let rows = add(before.len(), after.len())?;
    b.work(mul(
        rows,
        (2 * size_of::<super::super::index::Node>() + 6 * size_of::<(&str, &ObjectRef)>()) as u64,
    )?)?;
    let mut old = before.entry_walk();
    let mut new = after.entry_walk();
    let mut previous = old.next(b)?;
    let mut appended = false;
    let mut matched = 0u64;
    while let Some((new_key, new_reference)) = new.next(b)? {
        if let Some((old_key, old_reference)) = previous {
            require(
                compare_keys(old_key, key, b)? != Ordering::Equal,
                "WAL appended index key already exists",
            )?;
            match compare_keys(new_key, old_key, b)? {
                Ordering::Equal => {
                    require(
                        same_reference(old_reference, new_reference, b)?,
                        "WAL cannot overwrite an earlier index entry",
                    )?;
                    previous = old.next(b)?;
                    matched += 1;
                    continue;
                }
                Ordering::Greater => {
                    return Err(invalid("WAL cannot remove an earlier index entry"));
                }
                Ordering::Less => {}
            }
        }
        require(!appended, "WAL index append has extra entry")?;
        require(
            compare_keys(new_key, key, b)? == Ordering::Equal
                && same_reference(new_reference, added, b)?,
            "WAL exact appended index binding",
        )?;
        appended = true;
    }
    require(
        previous.is_none() && matched == before.len() && appended,
        "WAL index append must retain all old entries and add one exact key",
    )
}

fn verify_single_append(
    before: &Index,
    after: &Index,
    key: &str,
    added: &ObjectRef,
    role: Role,
    b: &mut Budget,
) -> Result<()> {
    b.work((2 * size_of::<Index>() + size_of::<ObjectRef>() + 4 * size_of::<u64>()) as u64)?;
    require(
        before.len().checked_add(1) == Some(after.len()),
        "WAL exact index append count",
    )?;
    added.check(added.project, role)?;
    // Index::load 已验证叶内严格有序、左右区间不重叠及完整 count；put/remove
    // 沿相同有序树规则更新。entries 是完整左到右枚举，不是分页或缓存摘要。
    // entries 自收每个真实树节点的 visit 和每条借用记录的 stage；这里补上
    // 树节点读取、借用记录读写/扩容和 Vec header 的 work/metadata，先收费再枚举。
    let records = add(before.len(), after.len())?;
    // 持久已确认的 projection_bounds 可以只计一次缓存命中，不能用于完整读取。
    // 每个叶至少一条record，每个分支恰有两个孩子；非空树总节点为2*叶数-1，
    // 因而两棵完整树的实际节点读取数严格不超过2*records，不依赖stored状态。
    let nodes = mul(records, 2)?;
    let headers = (2 * size_of::<Vec<(&str, &ObjectRef)>>() + 8 * size_of::<usize>()) as u64;
    b.work(add(
        add(
            mul(records, (6 * size_of::<(&str, &ObjectRef)>()) as u64)?,
            mul(nodes, size_of::<super::super::index::Node>() as u64)?,
        )?,
        headers,
    )?)?;
    // entries 既有每条32字节stage；补足Vec几何扩容最多两倍借用slot的余量。
    let extra_slots = (2 * size_of::<(&str, &ObjectRef)>()) as u64;
    b.stage(add(headers, mul(records, extra_slots.saturating_sub(32))?)?)?;
    let old = before.entries(b)?;
    let new = after.entries(b)?;
    require(
        old.len() as u64 == before.len() && new.len() as u64 == after.len(),
        "WAL index append exact enumeration count",
    )?;

    let mut at = 0;
    let mut appended = false;
    for (new_key, new_reference) in new {
        if let Some(&(old_key, old_reference)) = old.get(at) {
            require(
                compare_keys(old_key, key, b)? != Ordering::Equal,
                "WAL appended index key already exists",
            )?;
            match compare_keys(new_key, old_key, b)? {
                Ordering::Equal => {
                    require(
                        same_reference(old_reference, new_reference, b)?,
                        "WAL cannot overwrite an earlier index entry",
                    )?;
                    at += 1;
                    continue;
                }
                Ordering::Greater => {
                    return Err(invalid("WAL cannot remove an earlier index entry"));
                }
                Ordering::Less => {}
            }
        }
        require(!appended, "WAL index append has extra entry")?;
        require(
            compare_keys(new_key, key, b)? == Ordering::Equal
                && same_reference(new_reference, added, b)?,
            "WAL exact appended index binding",
        )?;
        appended = true;
    }
    require(
        at == old.len() && appended,
        "WAL index append must retain all old entries and add one exact key",
    )
}

#[cfg(test)]
mod tests;
