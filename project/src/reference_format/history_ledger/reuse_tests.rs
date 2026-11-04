//! 只验证材料目录的强/浅与完整Ref边界；不把合成Fact当作者/CAS语义证明。
//! Fresh read/hash和真实samejob故障由独立Session integration_tests观察。
use super::*;
use cell_id::{CellId, TypedCellId};
use db::BlobId;
fn project() -> db::ProjectId {
    db::ProjectId::from_raw(CellId::from_bytes([21; 16]).unwrap())
}
fn r(role: Role, bytes: &[u8]) -> ObjectRef {
    ObjectRef {
        role,
        version: VERSION,
        project: project(),
        digest: db::BlobId::for_bytes(bytes),
        length: bytes.len() as u64,
    }
}
fn define(ledger: &mut HistoryLedger, reference: &ObjectRef, edges: Vec<Edge>, complete: bool) {
    ledger
        .define(
            project(),
            Key::Object(reference.role, reference.digest),
            Fact {
                reference: Some(reference.clone()),
                edges: edges.into(),
                complete,
            },
            &mut Budget::cold(),
        )
        .unwrap();
}
#[test]
fn full_old_exact_representation_requires_separate_materials_without_promoting_shallow_edges() {
    let owner = db::AssetId::from_raw(CellId::from_bytes([22; 16]).unwrap());
    let image = ImageId::from_raw(CellId::from_bytes([23; 16]).unwrap());
    let entry = r(Role::HistoryEntry, b"entry");
    let current = r(Role::Image, b"current-image");
    let old = r(Role::Image, b"old-image");
    let current_body = r(Role::RawBody, b"current-body");
    let old_body = r(Role::RawBody, b"old-body");
    let mut ledger = HistoryLedger::default();
    define(&mut ledger, &current_body, vec![], true);
    define(&mut ledger, &old_body, vec![], true);
    define(
        &mut ledger,
        &current,
        vec![Edge::object(&current_body)],
        true,
    );
    define(&mut ledger, &old, vec![Edge::object(&old_body)], true);
    let (key, fact) = Fact::image(owner, image, &current);
    ledger
        .define(project(), key, fact, &mut Budget::cold())
        .unwrap();
    define(
        &mut ledger,
        &entry,
        vec![Edge::image(owner, image), Edge::shallow(&old)],
        true,
    );
    let mut scratch = ReuseCauseScratch::default();
    let verified = BTreeMap::new();
    assert!(
        ledger
            .reuse_cause_plan(
                Key::Object(Role::HistoryEntry, entry.digest),
                &entry,
                &verified,
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    assert!(
        scratch
            .facts
            .iter()
            .any(|(_, f)| f.reference.as_ref() == Some(&current_body))
    );
    assert!(
        !scratch
            .facts
            .iter()
            .any(|(_, f)| f.reference.as_ref() == Some(&old_body)),
        "shallow membership cannot accidentally expand an unrelated body"
    );
    let old_fact = scratch
        .facts
        .iter()
        .find(|(_, f)| f.reference.as_ref() == Some(&old))
        .unwrap();
    assert!(!old_fact.1.complete && old_fact.1.edges.is_empty());
    let modes = scratch
        .visited_now()
        .map(|(k, strong)| (*k, strong))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        modes.get(&Key::Object(Role::Image, old.digest)),
        Some(&false)
    );
    // 原Full get_exact确实使用旧表示正文，因此caller要单独请求该完整材料计划。
    assert!(
        ledger
            .reuse_cause_plan(
                Key::Object(Role::Image, old.digest),
                &old,
                &modes,
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    assert!(
        scratch
            .facts
            .iter()
            .any(|(_, f)| f.reference.as_ref() == Some(&old_body)),
        "strong-after-shallow must include the previously unread child for fresh hash"
    );
    assert!(
        scratch
            .visited_now()
            .any(|(k, strong)| *k == Key::Object(Role::RawBody, old_body.digest) && strong)
    );
}
#[test]
fn incomplete_strong_material_falls_back_and_failed_epoch_never_grants_credit() {
    let entry = r(Role::HistoryEntry, b"entry");
    let image = r(Role::Image, b"image");
    let raw = r(Role::RawBody, b"raw");
    let mut ledger = HistoryLedger::default();
    define(&mut ledger, &entry, vec![Edge::object(&image)], true);
    define(&mut ledger, &image, vec![], false);
    let verified = BTreeMap::<Key, bool>::new();
    let before = verified.clone();
    let mut scratch = ReuseCauseScratch::default();
    assert!(
        !ledger
            .reuse_cause_plan(
                Key::Object(Role::HistoryEntry, entry.digest),
                &entry,
                &verified,
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    assert_eq!(
        verified, before,
        "an incomplete candidate cannot upgrade shared current-state facts"
    );
    define(&mut ledger, &raw, vec![], true);
    define(&mut ledger, &image, vec![Edge::object(&raw)], true);
    assert!(
        ledger
            .reuse_cause_plan(
                Key::Object(Role::HistoryEntry, entry.digest),
                &entry,
                &verified,
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    assert!(
        scratch
            .facts
            .iter()
            .any(|(_, f)| f.reference.as_ref() == Some(&entry)),
        "prior failed candidate's root must not be treated as verified"
    );
    assert!(
        scratch
            .facts
            .iter()
            .any(|(_, f)| f.reference.as_ref() == Some(&raw))
    );
}
#[test]
fn cause_material_root_requires_all_reference_fields_not_digest_only() {
    let entry = r(Role::HistoryEntry, b"entry");
    let mut ledger = HistoryLedger::default();
    define(&mut ledger, &entry, vec![], true);
    let mut scratch = ReuseCauseScratch::default();
    let verified = BTreeMap::new();
    for field in 0..4 {
        let mut changed = entry.clone();
        match field {
            0 => changed.length += 1,
            1 => changed.version += 1,
            2 => changed.project = db::ProjectId::from_raw(CellId::from_bytes([24; 16]).unwrap()),
            3 => changed.role = Role::RawBody,
            _ => unreachable!(),
        }
        assert!(
            !ledger
                .reuse_cause_plan(
                    Key::Object(Role::HistoryEntry, entry.digest),
                    &changed,
                    &verified,
                    &mut scratch,
                    &mut Budget::cold()
                )
                .unwrap_or(false),
            "same digest is not complete identity: field={field}"
        );
    }
}

fn tree_bound<K, V>(count: usize) -> u64 {
    let mut n = Native(0);
    n.tree::<K, V>(count).unwrap();
    n.0
}
#[test]
fn append_only_first_node_is_prepaid_and_work_matches_original_path() {
    let mut original = Budget::cold();
    let original_before = original.remaining_allowance();
    reserve_reuse_tree_insert::<u64, u64>(0, &mut original).unwrap();
    let original_work = original_before.work - original.remaining_allowance().work;
    let node = tree_bound::<u64, u64>(1);
    let mut owner = Budget::cold();
    let mut b = owner
        .take_allowance(0, 0, original_work, node, node)
        .unwrap();
    let mut map = AppendOnlyReuseMap::default();
    map.insert_new(17u64, 41u64, &mut b).unwrap();
    assert_eq!(map.get(&17), Some(&41));
    assert_eq!(map.len(), 1);
    let left = b.remaining_allowance();
    assert_eq!((left.work, left.stage, left.resident), (0, 0, 0));
}
#[test]
fn append_only_split_prefix_uses_earlier_node_credit_without_recharging_a_path() {
    // 固定1.99 leaf容量11；第12项必真正split并新增root。有限总额度是三node，
    // 前11项已提前付款，不能因第12项当轮delta=0而重收整path或拒绝合法split。
    let bound = tree_bound::<u64, u64>(12);
    let mut owner = Budget::cold();
    let mut b = owner.take_allowance(0, 0, 1 << 20, bound, bound).unwrap();
    let mut map = AppendOnlyReuseMap::default();
    for key in 0..11u64 {
        map.insert_new(key, key * 7, &mut b).unwrap();
    }
    assert_eq!(
        (
            b.remaining_allowance().stage,
            b.remaining_allowance().resident
        ),
        (0, 0)
    );
    map.insert_new(11, 77, &mut b).unwrap();
    for key in 0..12u64 {
        assert_eq!(map.get(&key), Some(&(key * 7)));
    }
    assert_eq!(map.len(), 12);
    assert_eq!(
        (
            b.remaining_allowance().stage,
            b.remaining_allowance().resident
        ),
        (0, 0)
    );
}
#[test]
fn append_only_deep_insert_orders_preserve_values_inside_one_cumulative_prefix_budget() {
    // 实际std BTree多层split，两种插入次序；不是只算一个系数或断言fixture通过。
    for descending in [false, true] {
        let count = 513usize;
        let bound = tree_bound::<u64, (u64, bool)>(count);
        let mut owner = Budget::cold();
        let mut b = owner.take_allowance(0, 0, 64 << 20, bound, bound).unwrap();
        let mut old = Budget::cold();
        let old_before = old.remaining_allowance().work;
        let mut map = AppendOnlyReuseMap::default();
        for i in 0..count {
            let key = if descending { count - 1 - i } else { i } as u64;
            reserve_reuse_tree_insert::<u64, (u64, bool)>(i, &mut old).unwrap();
            map.insert_new(key, (key * 11, key % 2 == 0), &mut b)
                .unwrap();
        }
        assert_eq!(map.len(), count);
        for key in 0..count as u64 {
            assert_eq!(map.get(&key), Some(&(key * 11, key % 2 == 0)));
        }
        let left = b.remaining_allowance();
        assert_eq!((left.stage, left.resident), (0, 0));
        assert_eq!(
            (64u64 << 20) - left.work,
            old_before - old.remaining_allowance().work,
            "new-key work must equal the unchanged original worst-path fee"
        );
    }
}
#[test]
fn append_only_existing_epoch_update_keeps_allocation_but_not_validation_credit() {
    let key = Key::Object(Role::Request, BlobId::for_bytes(b"epoch"));
    // 保留通用append-only容器的epoch/付款回归；生产scratch已改为同源dense标记。
    let mut visited = AppendOnlyReuseMap::default();
    let mut b = Budget::cold();
    let mut epoch = 1;
    visited.insert_new(key, (1, true), &mut b).unwrap();
    let current = |epoch| {
        visited
            .iter()
            .filter_map(move |(key, (at, strong))| (*at == epoch).then_some((key, *strong)))
            .collect::<Vec<_>>()
    };
    assert_eq!(current(epoch), vec![(&key, true)]);
    let before = b.remaining_allowance();
    epoch = 2;
    assert_eq!(
        current(epoch).len(),
        0,
        "old epoch must not grant current validation credit"
    );
    assert_eq!(visited.replace_existing(&key, (2, false)), Some((1, true)));
    assert_eq!(
        visited
            .iter()
            .filter_map(|(key, (at, strong))| (*at == epoch).then_some((key, *strong)))
            .collect::<Vec<_>>(),
        vec![(&key, false)]
    );
    assert_eq!(visited.len(), 1);
    let after = b.remaining_allowance();
    assert_eq!(
        (before.work, before.stage, before.resident),
        (after.work, after.stage, after.resident),
        "updating an existing slot does not allocate another node or reset its prefix account"
    );
    assert!(
        visited
            .replace_existing(
                &Key::Object(Role::Request, BlobId::for_bytes(b"absent")),
                (2, true)
            )
            .is_none()
    );
    assert_eq!(
        visited.len(),
        1,
        "an update cannot mint a new uncharged slot"
    );
}
#[test]
fn append_only_budget_failure_and_duplicate_never_insert_or_refund() {
    let node = tree_bound::<u64, u64>(1);
    for axis in 0..3 {
        let mut allowance = [1 << 20, node, node];
        allowance[axis] = 0;
        let mut owner = Budget::cold();
        let mut b = owner
            .take_allowance(0, 0, allowance[0], allowance[1], allowance[2])
            .unwrap();
        let mut map = AppendOnlyReuseMap::default();
        let error = map.insert_new(1u64, 2u64, &mut b).unwrap_err();
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        assert_eq!(map.len(), 0, "axis {axis} must reject before Vacant.insert");
        assert!(map.get(&1).is_none());
        if axis == 2 {
            assert_eq!(
                b.remaining_allowance().stage,
                0,
                "a later-axis failure never refunds already spent earlier allowance"
            );
        }
    }
    let mut map = AppendOnlyReuseMap::default();
    let mut b = Budget::cold();
    map.insert_new(1u64, 2u64, &mut b).unwrap();
    let before = b.remaining_allowance();
    assert!(map.insert_new(1, 99, &mut b).is_err());
    assert_eq!((map.len(), map.get(&1)), (1, Some(&2)));
    assert_eq!(
        (
            b.remaining_allowance().stage,
            b.remaining_allowance().resident
        ),
        (before.stage, before.resident)
    );
}
#[test]
fn append_only_new_state_starts_from_zero_and_cannot_inherit_another_tables_credit() {
    let node = tree_bound::<Key, bool>(1);
    let key = Key::Object(Role::Diff, BlobId::for_bytes(b"same-key"));
    let mut previous = AppendOnlyReuseMap::default();
    let mut original = Budget::cold();
    previous.insert_new(key, true, &mut original).unwrap();
    let mut next = AppendOnlyReuseMap::default();
    assert!(
        next.get(&key).is_none(),
        "new state has no old fresh-read or strong fact"
    );
    let mut owner = Budget::cold();
    let mut insufficient = owner.take_allowance(0, 0, 1 << 20, 0, node).unwrap();
    assert!(next.insert_new(key, false, &mut insufficient).is_err());
    assert_eq!(next.len(), 0);
    let mut owner = Budget::cold();
    let mut exact = owner.take_allowance(0, 0, 1 << 20, node, node).unwrap();
    next.insert_new(key, false, &mut exact).unwrap();
    assert_eq!(previous.get(&key), Some(&true));
    assert_eq!(next.get(&key), Some(&false));
    assert_eq!(
        (
            exact.remaining_allowance().stage,
            exact.remaining_allowance().resident
        ),
        (0, 0)
    );
}

fn reuse_vec_original_upper<T>(capacity: usize) -> u64 {
    let target = (capacity * 2).max(8);
    ((target * 2 + 8) * std::mem::size_of::<T>()) as u64 + 128
}

#[test]
fn reuse_vec_budget_rejects_each_axis_before_allocation() {
    let full = reuse_vec_original_upper::<u64>(0);
    for axis in 0..3 {
        let mut available = [full; 3];
        available[axis] -= 1;
        let mut owner = Budget::cold();
        let mut b = owner
            .take_allowance(7, 11, available[0], available[1], available[2])
            .unwrap();
        let mut values = Vec::<u64>::new();
        let calls = std::cell::Cell::new(0);
        let error = reserve_reuse_vec_push_with(&mut values, &mut b, |v, additional| {
            calls.set(calls.get() + 1);
            v.try_reserve_exact(additional)
                .map_err(|_| budget("test vector allocation"))
        })
        .unwrap_err();
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        assert_eq!(calls.get(), 0, "axis {axis} must reject before allocation");
        assert_eq!((values.len(), values.capacity()), (0, 0));
        let left = b.remaining_allowance();
        let actual = [left.work, left.stage, left.resident];
        for index in 0..3 {
            assert_eq!(
                actual[index],
                if index < axis { 0 } else { available[index] },
                "earlier axes keep their original charges"
            );
        }
        assert_eq!((left.visits, left.logical_io), (7, 11));
    }
}

#[test]
fn reuse_vec_budget_success_charges_every_full_new_buffer() {
    // Match the failing cold carrier's width without depending on any domain type.
    let mut values = Vec::<[u8; 128]>::new();
    let mut b = Budget::cold();
    let initial = b.remaining_allowance();
    let mut cumulative_full = 0;
    let mut cumulative_resident = 0;
    for _ in 0..3 {
        let old_capacity = values.capacity();
        let full = reuse_vec_original_upper::<[u8; 128]>(old_capacity);
        let before = b.remaining_allowance();
        reserve_reuse_vec_push(&mut values, &mut b).unwrap();
        let actual = values.capacity();
        assert!(actual >= (old_capacity * 2).max(8));
        assert_eq!(values.len(), old_capacity);
        assert!(values.iter().all(|v| *v == [73; 128]));
        let allocated = actual as u64 * 128 + 128;
        let left = b.remaining_allowance();
        assert_eq!(before.work - left.work, full);
        assert_eq!(before.stage - left.stage, full);
        assert_eq!(before.resident - left.resident, allocated);
        cumulative_full += full;
        cumulative_resident += allocated;
        assert_eq!(initial.work - left.work, cumulative_full);
        assert_eq!(initial.stage - left.stage, cumulative_full);
        assert_eq!(initial.resident - left.resident, cumulative_resident);
        assert_eq!(
            (left.visits, left.logical_io),
            (initial.visits, initial.logical_io)
        );
        values.resize(actual, [73; 128]);
    }
    assert!(
        cumulative_resident > values.capacity() as u64 * 128 + 128,
        "all earlier full buffers and headers remain cumulatively charged"
    );
}

#[test]
fn reuse_vec_budget_existing_and_cloned_buffers_receive_no_old_capacity_credit() {
    let imported = vec![41u64; 8];
    for mut values in [imported.clone(), imported] {
        let old_capacity = values.capacity();
        assert_eq!(values.len(), old_capacity);
        // No allocation proof or budget from the original owner is imported.
        let mut b = Budget::cold();
        let before = b.remaining_allowance();
        reserve_reuse_vec_push(&mut values, &mut b).unwrap();
        let actual = values.capacity();
        let charged = before.resident - b.remaining_allowance().resident;
        assert_eq!(charged, actual as u64 * 8 + 128);
        assert!(charged > (actual - old_capacity) as u64 * 8 + 128);
        assert_eq!(values, vec![41u64; 8]);
    }
}

#[test]
fn reuse_vec_budget_requires_full_peak_even_if_complete_new_buffer_fits() {
    let mut values = vec![19u64; 8];
    let old_capacity = values.capacity();
    let target = (old_capacity * 2).max(8);
    let full = reuse_vec_original_upper::<u64>(old_capacity);
    let complete_new = target as u64 * 8 + 128;
    assert!(complete_new < full);
    let mut owner = Budget::cold();
    let mut b = owner
        .take_allowance(0, 0, full, full, complete_new)
        .unwrap();
    let calls = std::cell::Cell::new(0);
    let error = reserve_reuse_vec_push_with(&mut values, &mut b, |_, _| {
        calls.set(calls.get() + 1);
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
    assert_eq!(calls.get(), 0);
    assert_eq!(values.capacity(), old_capacity);
    assert_eq!(values, vec![19u64; 8]);
    let left = b.remaining_allowance();
    assert_eq!((left.work, left.stage, left.resident), (0, 0, complete_new));
}

#[test]
fn reuse_vec_budget_reserve_and_capacity_failures_burn_full_peak() {
    let full = reuse_vec_original_upper::<u64>(0);
    let slots = 8 * 2 + 8;
    for mode in 0..4 {
        let mut owner = Budget::cold();
        let mut b = owner
            .take_allowance(7, 11, full + 17, full + 19, full + 23)
            .unwrap();
        let mut values = Vec::<u64>::new();
        let calls = std::cell::Cell::new(0);
        let error = reserve_reuse_vec_push_with(&mut values, &mut b, |v, additional| {
            calls.set(calls.get() + 1);
            match mode {
                0 => Err(budget("injected allocation failure")),
                1 => Ok(()), // Reported success without a new buffer is rejected.
                2 => {
                    v.try_reserve_exact(additional)
                        .map_err(|_| budget("test vector allocation"))?;
                    Err(budget("injected failure after allocation"))
                }
                _ => v
                    .try_reserve_exact(slots + 1)
                    .map_err(|_| budget("test excessive vector allocation")),
            }
        })
        .unwrap_err();
        assert!(matches!(
            error.code,
            crate::ProjectErrorCode::BudgetExceeded | crate::ProjectErrorCode::InvalidRequest
        ));
        assert_eq!(calls.get(), 1);
        assert!(values.is_empty(), "failure never pushes a carrier");
        let left = b.remaining_allowance();
        assert_eq!((left.work, left.stage, left.resident), (17, 19, 23));
        assert_eq!((left.visits, left.logical_io), (7, 11));
    }
}

#[test]
fn reuse_vec_budget_accounts_for_successful_capacity_slack() {
    let full = reuse_vec_original_upper::<u64>(0);
    let mut owner = Budget::cold();
    let mut b = owner.take_allowance(0, 0, full, full, full).unwrap();
    let mut values = Vec::<u64>::new();
    reserve_reuse_vec_push_with(&mut values, &mut b, |v, additional| {
        v.try_reserve_exact(additional + 1)
            .map_err(|_| budget("test vector capacity slack"))
    })
    .unwrap();
    let actual = values.capacity();
    assert!(actual > 8 && actual <= 24);
    let left = b.remaining_allowance();
    assert_eq!((left.work, left.stage), (0, 0));
    assert_eq!(full - left.resident, actual as u64 * 8 + 128);
}

#[test]
fn reuse_vec_budget_spare_capacity_and_zst_require_no_growth() {
    let mut owner = Budget::cold();
    let mut zero = owner.take_allowance(0, 0, 0, 0, 0).unwrap();
    let mut values = Vec::<u64>::with_capacity(8);
    values.push(97);
    let capacity = values.capacity();
    reserve_reuse_vec_push_with(&mut values, &mut zero, |_, _| {
        panic!("spare capacity must not invoke the allocator")
    })
    .unwrap();
    assert_eq!(values.capacity(), capacity);
    assert_eq!(values, vec![97]);
    let mut zst = Vec::<()>::new();
    reserve_reuse_vec_push_with(&mut zst, &mut zero, |_, _| {
        panic!("ZST must not invoke the allocator")
    })
    .unwrap();
    assert_eq!(zero.remaining_allowance(), BudgetAllowance::default());
}

fn scratch_old_growth<T>(v: &mut Vec<T>) -> u64 {
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    reserve_reuse_vec_push(v, &mut b).unwrap();
    let after = b.remaining_allowance();
    assert_eq!(before.work - after.work, before.stage - after.stage);
    // 原FULL上界仍由Work/Stage给出；generic成功另收整个实际新buffer，
    // 与ScratchVec的有来源净增付款不同，不借旧Vec容量抵扣。
    assert_eq!(
        before.resident - after.resident,
        (v.capacity() * std::mem::size_of::<T>()) as u64 + 128
    );
    before.stage - after.stage
}
#[test]
fn scratch_success_keeps_old_work_stage_and_only_new_retained_capacity() {
    let mut old = Vec::<u64>::new();
    let first = scratch_old_growth(&mut old);
    let mut s = ScratchVec::<u64>::default();
    let mut job = Budget::cold();
    let before = job.remaining_allowance();
    s.prepare_push(&mut job).unwrap();
    let cap = s.values.capacity();
    assert_eq!(cap, old.capacity());
    let after = job.remaining_allowance();
    assert_eq!(
        (before.work - after.work, before.stage - after.stage),
        (first, first)
    );
    assert_eq!(before.resident - after.resident, cap as u64 * 8 + 128);
    for i in 0..cap {
        s.push_reserved(i as u64).unwrap();
        old.push(i as u64);
    }
    let full = scratch_old_growth(&mut old);
    let before = job.remaining_allowance();
    s.prepare_push(&mut job).unwrap();
    let after = job.remaining_allowance();
    assert_eq!(
        (before.work - after.work, before.stage - after.stage),
        (full, full)
    );
    assert_eq!(
        before.resident - after.resident,
        (s.values.capacity() - cap) as u64 * 8,
        "the original retained prefix/header remains paid; no old resident is refunded"
    );
    s.clear();
    assert!(s.is_empty());
    let mut zero = job.take_allowance(0, 0, 0, 0, 0).unwrap();
    s.prepare_push(&mut zero).unwrap();
    s.push_reserved(99).unwrap();
    assert_eq!(s.pop(), Some(99));
    let mut fresh = ScratchVec::<u64>::default();
    assert!(
        fresh.prepare_push(&mut zero).is_err(),
        "new state cannot inherit another buffer's payment"
    );
}
#[test]
fn scratch_original_full_resident_peak_is_required_even_when_only_delta_would_fit() {
    let mut s = ScratchVec::<u64>::default();
    let mut job = Budget::cold();
    s.prepare_push(&mut job).unwrap();
    let cap = s.values.capacity();
    for i in 0..cap {
        s.push_reserved(i as u64).unwrap();
    }
    let mut old = Vec::<u64>::new();
    scratch_old_growth(&mut old);
    for i in 0..cap {
        old.push(i as u64);
    }
    let full = scratch_old_growth(&mut old);
    let delta = (old.capacity() - cap) as u64 * 8;
    assert!(delta < full);
    let called = std::cell::Cell::new(false);
    let mut only_delta = job.take_allowance(0, 0, full, full, delta).unwrap();
    let error = s
        .prepare_push_with(&mut only_delta, |_, _| {
            called.set(true);
            Ok(())
        })
        .unwrap_err();
    assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
    assert!(
        !called.get(),
        "old FULLnew resident peak must lock before synchronous grow"
    );
    assert_eq!((s.len(), s.values.capacity()), (cap, cap));
    assert_eq!(
        (
            only_delta.remaining_allowance().work,
            only_delta.remaining_allowance().stage
        ),
        (0, 0)
    );
    assert_eq!(only_delta.remaining_allowance().resident, delta);
}
#[test]
fn scratch_reserve_and_capacity_errors_burn_full_peak_without_pushing() {
    let mut reference = Vec::<u64>::new();
    let full = scratch_old_growth(&mut reference);
    for mode in 0..3 {
        let mut s = ScratchVec::<u64>::default();
        let mut job = Budget::cold();
        let mut b = job.take_allowance(0, 0, full, full, full).unwrap();
        let error = s
            .prepare_push_with(&mut b, |v, add| match mode {
                0 => Err(budget("injected allocation failure")),
                1 => Ok(()), // success report with no actual allocation must fail the pinned cap guard.
                _ => v
                    .try_reserve_exact(add + 1)
                    .map_err(|_| budget("test allocation")),
            })
            .unwrap_err();
        assert!(matches!(
            error.code,
            crate::ProjectErrorCode::BudgetExceeded | crate::ProjectErrorCode::InvalidRequest
        ));
        assert_eq!(s.len(), 0, "failure never publishes a scratch item");
        let left = b.remaining_allowance();
        assert_eq!(
            (left.work, left.stage, left.resident),
            (0, 0, 0),
            "reserve/capacity failure consumes the old FULLnew fee; no Err refund"
        );
    }
}
#[test]
fn scratch_unprepared_push_is_rejected_and_zst_has_no_heap_fee() {
    let mut ordinary = ScratchVec::<u64>::default();
    assert!(ordinary.push_reserved(1).is_err());
    assert_eq!(ordinary.len(), 0);
    let mut job = Budget::cold();
    let mut zero = job.take_allowance(0, 0, 0, 0, 0).unwrap();
    let mut zst = ScratchVec::<()>::default();
    zst.prepare_push_with(&mut zero, |_, _| panic!("ZST must not call heap grow"))
        .unwrap();
    zst.push_reserved(()).unwrap();
    assert_eq!(zst.pop(), Some(()));
    zst.clear();
    let left = zero.remaining_allowance();
    assert_eq!((left.work, left.stage, left.resident), (0, 0, 0));
}

#[test]
fn inherited_object_noop_requires_complete_identity_and_ordered_edges_without_allocation() {
    let reference = r(Role::HistoryEntry, b"inherited-entry");
    let left = r(Role::Request, b"left-material");
    let right = r(Role::Effect, b"right-material");
    let (key, fact) = Fact::object(
        reference.clone(),
        vec![Edge::object(&left), Edge::shallow(&right)],
    );
    let mut ledger = HistoryLedger::default();
    ledger
        .define(project(), key, fact.clone(), &mut Budget::cold())
        .unwrap();
    let mut job = Budget::cold();
    let mut only_work = job.take_allowance(0, 0, 1 << 20, 0, 0).unwrap();
    assert!(
        ledger
            .inherited_object_fact_is_noop(key, &fact, &mut only_work)
            .unwrap()
    );
    let left_budget = only_work.remaining_allowance();
    assert_eq!(
        (
            left_budget.visits,
            left_budget.logical_io,
            left_budget.stage,
            left_budget.resident
        ),
        (0, 0, 0, 0),
        "the read-only predicate cannot allocate or grant a physical read"
    );
    assert!(left_budget.work < 1 << 20);
    for field in 0..5 {
        let mut changed = fact.clone();
        let changed_ref = changed.reference.as_mut().unwrap();
        match field {
            0 => {
                changed_ref.project = db::ProjectId::from_raw(CellId::from_bytes([24; 16]).unwrap())
            }
            1 => changed_ref.role = Role::RawBody,
            2 => changed_ref.version += 1,
            3 => changed_ref.digest = BlobId::for_bytes(b"other-inherited-entry"),
            4 => changed_ref.length += 1,
            _ => unreachable!(),
        }
        assert!(
            !ledger
                .inherited_object_fact_is_noop(key, &changed, &mut Budget::cold())
                .unwrap(),
            "every complete ObjectRef field participates: {field}"
        );
    }
    for mode in 0..4 {
        let mut changed = fact.clone();
        match mode {
            0 => changed.edges = vec![Edge::shallow(&right), Edge::object(&left)].into(),
            1 => changed.edges = vec![Edge::object(&left), Edge::object(&right)].into(),
            2 => changed.edges = vec![Edge::object(&left)].into(),
            3 => changed.complete = false,
            _ => unreachable!(),
        }
        assert!(
            !ledger
                .inherited_object_fact_is_noop(key, &changed, &mut Budget::cold())
                .unwrap(),
            "ordered adjacency and strong/shallow completeness cannot be erased: {mode}"
        );
    }
    let owner = db::AssetId::from_raw(CellId::from_bytes([22; 16]).unwrap());
    let image = ImageId::from_raw(CellId::from_bytes([23; 16]).unwrap());
    for virtual_key in [
        Key::Image(owner, image),
        Key::ArchivePart(reference.digest, 0),
        Key::FullSourcePublication(reference.digest),
    ] {
        assert!(
            !ledger
                .inherited_object_fact_is_noop(virtual_key, &fact, &mut Budget::cold())
                .unwrap(),
            "virtual facts retain their original definition order"
        );
    }
    let mut incomplete = HistoryLedger::default();
    define(&mut incomplete, &reference, vec![], false);
    assert!(
        !incomplete
            .inherited_object_fact_is_noop(key, &fact, &mut Budget::cold())
            .unwrap(),
        "an incomplete prior cannot provide a complete no-op"
    );
}

#[test]
fn inherited_object_noop_pays_lookup_and_comparison_before_reading_without_mutation() {
    let reference = r(Role::HistoryEntry, b"lookup-budget");
    let (key, fact) = Fact::object(reference, Vec::new());
    let mut ledger = HistoryLedger::default();
    ledger
        .define(project(), key, fact.clone(), &mut Budget::cold())
        .unwrap();
    let lookup_work = ledger.map.allocation_bound();
    for work in [0, lookup_work] {
        let mut job = Budget::cold();
        let mut b = job.take_allowance(0, 0, work, 0, 0).unwrap();
        let error = ledger
            .inherited_object_fact_is_noop(key, &fact, &mut b)
            .unwrap_err();
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        let left = b.remaining_allowance();
        assert_eq!(
            (left.visits, left.logical_io, left.stage, left.resident),
            (0, 0, 0, 0)
        );
        assert_eq!(ledger.map.len(), 1);
        assert_eq!(ledger.map.get(&key).unwrap().fact.as_ref(), &fact);
        assert_eq!(ledger.logical_bytes(), 0);
    }
}

#[test]
fn inherited_object_noop_filter_preserves_virtual_image_rebind_and_exact_closure() {
    let owner = db::AssetId::from_raw(CellId::from_bytes([22; 16]).unwrap());
    let image = ImageId::from_raw(CellId::from_bytes([23; 16]).unwrap());
    let old_body = r(Role::RawBody, b"old-body");
    let new_body = r(Role::RawBody, b"replacement-body");
    let old_image = r(Role::Image, b"old-image");
    let new_image = r(Role::Image, b"replacement-image");
    let root = r(Role::HistoryRoot, b"retained-history-root");
    let initial = vec![
        Fact::object(old_body.clone(), Vec::new()),
        Fact::object(old_image.clone(), vec![Edge::object(&old_body)]),
        Fact::image(owner, image, &old_image),
        Fact::object(root.clone(), vec![Edge::image(owner, image)]),
    ];
    let source = HistoryLedger::default()
        .transition(project(), initial, root.clone(), &[], &mut Budget::cold())
        .unwrap();
    let facts = vec![
        Fact::object(old_body.clone(), Vec::new()),
        Fact::object(old_image.clone(), vec![Edge::object(&old_body)]),
        Fact::object(new_body.clone(), Vec::new()),
        Fact::object(new_image.clone(), vec![Edge::object(&new_body)]),
        Fact::image(owner, image, &new_image),
        Fact::image(owner, image, &old_image),
    ];
    let mut filtered = Vec::new();
    let mut skipped = 0;
    for (key, fact) in &facts {
        if source
            .inherited_object_fact_is_noop(*key, fact, &mut Budget::cold())
            .unwrap()
        {
            skipped += 1;
        } else {
            filtered.push((*key, fact.clone()));
        }
    }
    assert_eq!(
        skipped, 2,
        "only the two inherited Object definitions are no-ops"
    );
    let original = source
        .propose(project(), facts, root.clone(), &[], &mut Budget::cold())
        .unwrap();
    let optimized = source
        .propose(project(), filtered, root.clone(), &[], &mut Budget::cold())
        .unwrap();
    assert_eq!(original.logical_bytes(), optimized.logical_bytes());
    assert_eq!(
        optimized.logical_bytes(),
        (root.length + old_image.length + old_body.length) as u128
    );
    assert_eq!(original.map.len(), optimized.map.len());
    for key in [
        Key::Object(old_body.role, old_body.digest),
        Key::Object(new_body.role, new_body.digest),
        Key::Object(old_image.role, old_image.digest),
        Key::Object(new_image.role, new_image.digest),
        Key::Object(root.role, root.digest),
        Key::Image(owner, image),
    ] {
        let a = original.map.get(&key).unwrap();
        let b = optimized.map.get(&key).unwrap();
        assert_eq!(a.fact, b.fact);
        assert_eq!(
            (a.full, a.shallow, a.baseline),
            (b.full, b.shallow, b.baseline)
        );
    }
}

#[test]
fn inherited_object_noop_filter_never_hides_conflicting_immutable_definition() {
    let body = r(Role::RawBody, b"immutable-body");
    let entry = r(Role::HistoryEntry, b"immutable-entry");
    let root = r(Role::HistoryRoot, b"immutable-root");
    let exact = Fact::object(entry.clone(), vec![Edge::object(&body)]);
    let source = HistoryLedger::default()
        .transition(
            project(),
            vec![
                Fact::object(body.clone(), Vec::new()),
                exact.clone(),
                Fact::object(root.clone(), vec![Edge::object(&entry)]),
            ],
            root.clone(),
            &[],
            &mut Budget::cold(),
        )
        .unwrap();
    let conflict = Fact::object(entry, vec![Edge::shallow(&body)]);
    let original = vec![conflict.clone(), exact];
    let mut filtered = Vec::new();
    for (key, fact) in &original {
        if !source
            .inherited_object_fact_is_noop(*key, fact, &mut Budget::cold())
            .unwrap()
        {
            filtered.push((*key, fact.clone()));
        }
    }
    assert_eq!(filtered, vec![conflict]);
    for facts in [original, filtered] {
        let error = source
            .propose(project(), facts, root.clone(), &[], &mut Budget::cold())
            .err()
            .unwrap();
        assert!(error.message.contains("ledger immutable fact changed"));
    }
}

// 仅模拟材料目录的字节完成回执；真实IO/hash故障仍由Session integration门验证。
fn mark_plan_bytes(source: &HistoryLedger, scratch: &mut ReuseCauseScratch) {
    for at in 0..scratch.facts.len() {
        if let Some(reference) = scratch.facts[at].1.reference.clone() {
            assert!(
                scratch
                    .markers
                    .record_fresh_bytes(source, &reference, &mut Budget::cold())
                    .unwrap()
            );
        }
    }
}

#[test]
fn dense_marker_rank_is_inorder_across_rotations_and_distinguishes_equal_size_roots() {
    let mut ordered = BTreeMap::new();
    for value in 0..65 {
        let reference = r(Role::RawBody, format!("rank-{value}").as_bytes());
        ordered.insert(Key::Object(reference.role, reference.digest), reference);
    }
    let mut ascending = HistoryLedger::default();
    let mut descending = HistoryLedger::default();
    for reference in ordered.values() {
        define(&mut ascending, reference, Vec::new(), true);
    }
    for reference in ordered.values().rev() {
        define(&mut descending, reference, Vec::new(), true);
    }
    assert_eq!(ascending.map.len(), descending.map.len());
    assert!(!ascending.map.shares_root(&descending.map));
    assert!(ascending.map.shares_root(&ascending.clone().map));
    let mut b = Budget::cold();
    for (expected, (key, reference)) in ordered.iter().enumerate() {
        for source in [&ascending, &descending] {
            b.work(source.map.rank_lookup_work_upper()).unwrap();
            let (rank, value) = source.map.get_ranked(key).unwrap();
            assert_eq!(rank, expected);
            assert!(rank < source.map.len());
            assert_eq!(value.fact.reference.as_ref(), Some(reference));
        }
    }
    assert!(
        ascending
            .map
            .get_ranked(&Key::Object(Role::Request, BlobId::for_bytes(b"unknown")))
            .is_none()
    );
}

#[test]
fn dense_marker_equal_size_different_source_and_new_state_start_with_no_credit() {
    let reference = r(Role::Request, b"source-bound-request");
    let key = Key::Object(reference.role, reference.digest);
    let mut first = HistoryLedger::default();
    let mut second = HistoryLedger::default();
    define(&mut first, &reference, Vec::new(), true);
    define(&mut second, &reference, Vec::new(), true);
    let mut scratch = ReuseCauseScratch::default();
    assert!(
        first
            .reuse_cause_plan(
                key,
                &reference,
                &BTreeMap::new(),
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    mark_plan_bytes(&first, &mut scratch);
    assert!(
        scratch
            .commit_fresh_plan(&first, &mut Budget::cold())
            .unwrap()
    );
    assert_eq!(scratch.markers.rows[0].fact, FreshFact::Strong);
    assert!(
        scratch
            .markers
            .bytes_were_read(&first, &reference, &mut Budget::cold())
            .unwrap()
    );
    assert!(
        !scratch
            .markers
            .bytes_were_read(&second, &reference, &mut Budget::cold())
            .unwrap()
    );
    let old_array = scratch.markers.rows.as_ptr();
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    assert!(scratch.markers.begin_plan(&second, &mut b).unwrap());
    assert_ne!(
        old_array,
        scratch.markers.rows.as_ptr(),
        "the new zero array allocates while the paid old array is still alive"
    );
    assert_eq!(scratch.markers.rows.len(), 1);
    let row = &scratch.markers.rows[0];
    assert_eq!(
        (row.epoch, row.plan_strong, row.bytes_fresh, row.fact),
        (0, false, false, FreshFact::Unseen)
    );
    let allocation =
        size_of::<CurrentMarker>() as u64 + size_of::<Vec<CurrentMarker>>() as u64 + 128;
    let after = b.remaining_allowance();
    assert_eq!(
        (
            before.work - after.work,
            before.stage - after.stage,
            before.resident - after.resident
        ),
        (allocation, allocation, allocation)
    );
    let mut fresh_state = ReuseCauseScratch::default();
    assert!(
        first
            .reuse_cause_plan(
                key,
                &reference,
                &BTreeMap::new(),
                &mut fresh_state,
                &mut Budget::cold()
            )
            .unwrap()
    );
    assert!(
        !fresh_state
            .markers
            .bytes_were_read(&first, &reference, &mut Budget::cold())
            .unwrap()
    );
    assert_eq!(fresh_state.markers.rows[0].fact, FreshFact::Unseen);
}

#[test]
fn dense_marker_initialization_budget_refusal_consumes_nothing_and_publishes_no_array() {
    let reference = r(Role::RawBody, b"marker-prepayment");
    let mut source = HistoryLedger::default();
    define(&mut source, &reference, Vec::new(), true);
    for axis in 0..3 {
        let mut allowance = [1 << 20; 3];
        allowance[axis] = 0;
        let mut owner = Budget::cold();
        let mut b = owner
            .take_allowance(0, 0, allowance[0], allowance[1], allowance[2])
            .unwrap();
        let before = b.remaining_allowance();
        let mut markers = CurrentReuseMarkers::default();
        assert!(!markers.begin_plan(&source, &mut b).unwrap());
        let after = b.remaining_allowance();
        assert_eq!(
            (before.work, before.stage, before.resident),
            (after.work, after.stage, after.resident)
        );
        assert!(!markers.bound);
        assert_eq!(
            (markers.rows.len(), markers.rows.capacity(), markers.epoch),
            (0, 0, 0)
        );
        assert_eq!(source.map.len(), 1);
    }
}

#[test]
fn dense_marker_fresh_bytes_require_full_reference_source_and_paid_work() {
    let reference = r(Role::Request, b"complete-byte-identity");
    let mut source = HistoryLedger::default();
    define(&mut source, &reference, Vec::new(), true);
    let mut markers = CurrentReuseMarkers::default();
    assert!(markers.begin_plan(&source, &mut Budget::cold()).unwrap());
    let mut owner = Budget::cold();
    let mut zero = owner.take_allowance(0, 0, 0, 0, 0).unwrap();
    assert_eq!(
        markers
            .record_fresh_bytes(&source, &reference, &mut zero)
            .unwrap_err()
            .code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    assert!(
        !markers
            .bytes_were_read(&source, &reference, &mut Budget::cold())
            .unwrap()
    );
    assert!(
        markers
            .record_fresh_bytes(&source, &reference, &mut Budget::cold())
            .unwrap()
    );
    assert!(
        markers
            .bytes_were_read(&source, &reference, &mut Budget::cold())
            .unwrap()
    );
    for field in 0..5 {
        let mut changed = reference.clone();
        match field {
            0 => changed.project = db::ProjectId::from_raw(CellId::from_bytes([24; 16]).unwrap()),
            1 => changed.role = Role::RawBody,
            2 => changed.version += 1,
            3 => changed.digest = BlobId::for_bytes(b"unknown-byte-object"),
            4 => changed.length += 1,
            _ => unreachable!(),
        }
        assert!(
            !markers
                .bytes_were_read(&source, &changed, &mut Budget::cold())
                .unwrap(),
            "full identity field={field}"
        );
        assert!(
            !markers
                .record_fresh_bytes(&source, &changed, &mut Budget::cold())
                .unwrap()
        );
    }
    assert!(
        markers
            .bytes_were_read(&source, &reference, &mut Budget::cold())
            .unwrap()
    );
    // 即使内部rank表意外不再匹配source.len，也只回退，不能索引越界或授信。
    markers.rows.clear();
    assert!(
        !markers
            .bytes_were_read(&source, &reference, &mut Budget::cold())
            .unwrap()
    );
}

#[test]
fn dense_marker_failed_epoch_never_promotes_partial_reads_and_shallow_needs_strong_materials() {
    let entry = r(Role::HistoryEntry, b"weak-entry");
    let image = r(Role::Image, b"weak-image");
    let body = r(Role::RawBody, b"strong-body");
    let mut source = HistoryLedger::default();
    define(&mut source, &body, Vec::new(), true);
    define(&mut source, &image, vec![Edge::object(&body)], true);
    define(&mut source, &entry, vec![Edge::shallow(&image)], true);
    let mut scratch = ReuseCauseScratch::default();
    let root = Key::Object(entry.role, entry.digest);
    assert!(
        source
            .reuse_cause_plan(
                root,
                &entry,
                &BTreeMap::new(),
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    let first_epoch = scratch.markers.epoch;
    assert!(
        scratch
            .markers
            .record_fresh_bytes(&source, &entry, &mut Budget::cold())
            .unwrap()
    );
    assert!(
        !scratch
            .commit_fresh_plan(&source, &mut Budget::cold())
            .unwrap()
    );
    assert!(
        scratch
            .markers
            .rows
            .iter()
            .all(|row| row.fact == FreshFact::Unseen)
    );
    assert!(
        source
            .reuse_cause_plan(
                root,
                &entry,
                &BTreeMap::new(),
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    assert!(scratch.markers.epoch > first_epoch);
    assert_eq!(
        scratch.facts.len(),
        2,
        "failed epoch cannot skip either planned material"
    );
    mark_plan_bytes(&source, &mut scratch);
    assert!(
        scratch
            .commit_fresh_plan(&source, &mut Budget::cold())
            .unwrap()
    );
    let image_key = Key::Object(image.role, image.digest);
    let (image_rank, _) = source.map.get_ranked(&image_key).unwrap();
    assert_eq!(scratch.markers.rows[image_rank].fact, FreshFact::Shallow);
    assert!(
        !scratch
            .markers
            .bytes_were_read(&source, &body, &mut Budget::cold())
            .unwrap()
    );
    assert!(
        source
            .reuse_cause_plan(
                image_key,
                &image,
                &BTreeMap::new(),
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    assert!(
        scratch
            .facts
            .iter()
            .any(|(_, fact)| fact.reference.as_ref() == Some(&body))
    );
    assert!(
        !scratch
            .commit_fresh_plan(&source, &mut Budget::cold())
            .unwrap()
    );
    mark_plan_bytes(&source, &mut scratch);
    assert!(
        scratch
            .commit_fresh_plan(&source, &mut Budget::cold())
            .unwrap()
    );
    assert_eq!(scratch.markers.rows[image_rank].fact, FreshFact::Strong);
}

#[test]
fn dense_marker_same_epoch_weak_to_strong_and_commit_work_failure_preserve_atomic_facts() {
    let entry = r(Role::HistoryEntry, b"dual-mode-entry");
    let image = r(Role::Image, b"dual-mode-image");
    let body = r(Role::RawBody, b"dual-mode-body");
    let mut source = HistoryLedger::default();
    define(&mut source, &body, Vec::new(), true);
    define(&mut source, &image, vec![Edge::object(&body)], true);
    define(
        &mut source,
        &entry,
        vec![Edge::shallow(&image), Edge::object(&image)],
        true,
    );
    let mut scratch = ReuseCauseScratch::default();
    assert!(
        source
            .reuse_cause_plan(
                Key::Object(entry.role, entry.digest),
                &entry,
                &BTreeMap::new(),
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    let image_modes = scratch
        .facts
        .iter()
        .filter(|(key, _)| *key == Key::Object(image.role, image.digest))
        .map(|(_, fact)| fact.complete)
        .collect::<Vec<_>>();
    assert_eq!(image_modes, vec![false, true]);
    mark_plan_bytes(&source, &mut scratch);
    let mut owner = Budget::cold();
    let mut zero = owner.take_allowance(0, 0, 0, 0, 0).unwrap();
    assert_eq!(
        scratch
            .commit_fresh_plan(&source, &mut zero)
            .unwrap_err()
            .code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    assert!(
        scratch
            .markers
            .rows
            .iter()
            .all(|row| row.fact == FreshFact::Unseen)
    );
    assert!(
        scratch
            .commit_fresh_plan(&source, &mut Budget::cold())
            .unwrap()
    );
    assert!(
        scratch
            .markers
            .rows
            .iter()
            .all(|row| row.fact == FreshFact::Strong)
    );
    assert!(
        source
            .reuse_cause_plan(
                Key::Object(entry.role, entry.digest),
                &entry,
                &BTreeMap::new(),
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    assert!(
        scratch.facts.is_empty(),
        "only this state's fully fresh complete facts may skip another plan"
    );
}

#[test]
fn committed_plan_only_certifies_frozen_complete_objects_for_the_same_source_root() {
    let owner = db::AssetId::from_raw(CellId::from_bytes([22; 16]).unwrap());
    let image_id = ImageId::from_raw(CellId::from_bytes([23; 16]).unwrap());
    let entry = r(Role::HistoryEntry, b"receipt-entry");
    let image = r(Role::Image, b"receipt-image");
    let body = r(Role::RawBody, b"receipt-body");
    let facts = vec![
        Fact::object(body.clone(), Vec::new()),
        Fact::object(image.clone(), vec![Edge::object(&body)]),
        Fact::image(owner, image_id, &image),
        Fact::object(
            entry.clone(),
            vec![Edge::shallow(&image), Edge::image(owner, image_id)],
        ),
    ];
    let mut source = HistoryLedger::default();
    let mut different_root = HistoryLedger::default();
    for (key, fact) in &facts {
        source
            .define(project(), *key, fact.clone(), &mut Budget::cold())
            .unwrap();
    }
    for (key, fact) in facts.iter().rev() {
        different_root
            .define(project(), *key, fact.clone(), &mut Budget::cold())
            .unwrap();
    }
    assert_eq!(source.map.len(), different_root.map.len());
    assert!(!source.map.shares_root(&different_root.map));
    let mut scratch = ReuseCauseScratch::default();
    assert!(
        source
            .reuse_cause_plan(
                Key::Object(entry.role, entry.digest),
                &entry,
                &BTreeMap::new(),
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    mark_plan_bytes(&source, &mut scratch);
    let committed = scratch
        .commit_verified_plan(&source, &mut Budget::cold())
        .unwrap()
        .unwrap();
    let mut complete_objects = 0;
    let mut shallow_objects = 0;
    let mut virtual_facts = 0;
    for certified in committed.iter() {
        let (key, fact) = certified.pair();
        assert!(
            certified
                .complete_object_reference_for(&different_root, &mut Budget::cold())
                .unwrap()
                .is_none(),
            "same key/value/count in another immutable root cannot borrow the receipt"
        );
        let mut budget_owner = Budget::cold();
        let mut only_work = budget_owner.take_allowance(0, 0, 1 << 20, 0, 0).unwrap();
        let proof = certified
            .complete_object_reference_for(&source, &mut only_work)
            .unwrap();
        match key {
            Key::Object(_, _) if fact.complete => {
                complete_objects += 1;
                assert_eq!(proof, fact.reference.as_ref());
                // 读取者只能clone普通数据；改clone不改变被receipt冻结的原Fact。
                let mut ordinary_copy = fact.clone();
                ordinary_copy.complete = false;
                assert!(fact.complete && !ordinary_copy.complete);
            }
            Key::Object(_, _) => {
                shallow_objects += 1;
                assert!(proof.is_none());
            }
            _ => {
                virtual_facts += 1;
                assert!(proof.is_none());
            }
        }
        let left = only_work.remaining_allowance();
        assert_eq!(
            (left.visits, left.logical_io, left.stage, left.resident),
            (0, 0, 0, 0)
        );
        assert!(
            left.work < 1 << 20,
            "receipt classification still pays fixed work"
        );
    }
    assert_eq!(
        (complete_objects, shallow_objects, virtual_facts),
        (3, 1, 1)
    );
}

#[test]
fn committed_plan_is_not_issued_for_partial_fresh_reads_changed_facts_or_failed_work() {
    let entry = r(Role::HistoryEntry, b"uncommitted-entry");
    let body = r(Role::RawBody, b"uncommitted-body");
    let mut source = HistoryLedger::default();
    define(&mut source, &body, Vec::new(), true);
    define(&mut source, &entry, vec![Edge::object(&body)], true);
    let mut scratch = ReuseCauseScratch::default();
    assert!(
        source
            .reuse_cause_plan(
                Key::Object(entry.role, entry.digest),
                &entry,
                &BTreeMap::new(),
                &mut scratch,
                &mut Budget::cold()
            )
            .unwrap()
    );
    assert!(
        scratch
            .markers
            .record_fresh_bytes(&source, &entry, &mut Budget::cold())
            .unwrap()
    );
    assert!(
        scratch
            .commit_verified_plan(&source, &mut Budget::cold())
            .unwrap()
            .is_none()
    );
    assert!(
        scratch
            .markers
            .rows
            .iter()
            .all(|row| row.fact == FreshFact::Unseen)
    );
    mark_plan_bytes(&source, &mut scratch);
    let original = scratch.facts.values[0].1.clone();
    // cfg破坏尚未提交的candidate，完整Eq必须拒绝；没有外部receipt构造入口。
    scratch.facts.values[0].1.edges = vec![Edge::shallow(&body)].into();
    assert!(
        scratch
            .commit_verified_plan(&source, &mut Budget::cold())
            .unwrap()
            .is_none()
    );
    assert!(
        scratch
            .markers
            .rows
            .iter()
            .all(|row| row.fact == FreshFact::Unseen)
    );
    scratch.facts.values[0].1 = original;
    let mut owner = Budget::cold();
    let mut no_work = owner.take_allowance(0, 0, 0, 0, 0).unwrap();
    assert_eq!(
        scratch
            .commit_verified_plan(&source, &mut no_work)
            .err()
            .unwrap()
            .code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    assert!(
        scratch
            .markers
            .rows
            .iter()
            .all(|row| row.fact == FreshFact::Unseen)
    );
    let committed = scratch
        .commit_verified_plan(&source, &mut Budget::cold())
        .unwrap()
        .unwrap();
    assert_eq!(committed.iter().count(), 2);
    assert!(committed.iter().all(|fact| {
        fact.complete_object_reference_for(&source, &mut Budget::cold())
            .unwrap()
            .is_some()
    }));
}

fn original_tree_work<K, V>(len: usize) -> u64 {
    let mut b = Budget::cold();
    let before = b.remaining_allowance().work;
    reserve_reuse_tree_insert::<K, V>(len, &mut b).unwrap();
    before - b.remaining_allowance().work
}

#[test]
fn append_only_replacement_keeps_original_worst_work_without_allocating_or_mutating_on_failure() {
    let mut map = AppendOnlyReuseMap::default();
    for key in 0..5u64 {
        map.insert_new(key, key + 10, &mut Budget::cold()).unwrap();
    }
    let work = original_tree_work::<u64, u64>(map.len());
    let mut owner = Budget::cold();
    let mut only_work = owner.take_allowance(0, 0, work, 0, 0).unwrap();
    assert_eq!(
        map.insert_or_replace(2, 42, &mut only_work).unwrap(),
        Some(12)
    );
    let left = only_work.remaining_allowance();
    assert_eq!((left.work, left.stage, left.resident), (0, 0, 0));
    assert_eq!((map.len(), map.get(&2)), (5, Some(&42)));
    let mut owner = Budget::cold();
    let mut no_work = owner.take_allowance(0, 0, work - 1, 0, 0).unwrap();
    assert_eq!(
        map.insert_or_replace(2, 99, &mut no_work).unwrap_err().code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    assert_eq!(
        (map.len(), map.get(&2)),
        (5, Some(&42)),
        "work must be paid before occupied replacement"
    );
    for axis in 0..2 {
        let bound = tree_bound::<u64, u64>(6) - tree_bound::<u64, u64>(5);
        assert!(bound > 0);
        let mut owner = Budget::cold();
        let mut b = owner
            .take_allowance(
                0,
                0,
                work,
                if axis == 0 { 0 } else { bound },
                if axis == 1 { 0 } else { bound },
            )
            .unwrap();
        assert_eq!(
            map.insert_or_replace(5, 55, &mut b).unwrap_err().code,
            crate::ProjectErrorCode::BudgetExceeded
        );
        assert_eq!(map.len(), 5);
        assert!(map.get(&5).is_none());
        assert_eq!(map.get(&2), Some(&42));
    }
}

#[test]
fn append_only_replacement_preserves_one_paid_split_prefix_but_new_state_pays_from_zero() {
    let bound = tree_bound::<u64, u64>(12);
    let mut owner = Budget::cold();
    let mut b = owner.take_allowance(0, 0, 1 << 20, bound, bound).unwrap();
    let mut map = AppendOnlyReuseMap::default();
    let mut expected = (0..11u64).collect::<Vec<_>>();
    for key in 0..11u64 {
        assert_eq!(map.insert_or_replace(key, key, &mut b).unwrap(), None);
    }
    assert_eq!(
        (
            b.remaining_allowance().stage,
            b.remaining_allowance().resident
        ),
        (0, 0)
    );
    for turn in 0..33u64 {
        let key = turn % 11;
        let value = 100 + turn;
        assert_eq!(
            map.insert_or_replace(key, value, &mut b).unwrap(),
            Some(expected[key as usize])
        );
        expected[key as usize] = value;
        assert_eq!(
            (
                b.remaining_allowance().stage,
                b.remaining_allowance().resident
            ),
            (0, 0)
        );
    }
    // 第12项真实split使用同一张表早先已付的node上界，不因替换丢失或重复收取。
    assert_eq!(map.insert_or_replace(11, 77, &mut b).unwrap(), None);
    for (key, value) in expected.into_iter().enumerate() {
        assert_eq!(map.get(&(key as u64)), Some(&value));
    }
    assert_eq!((map.len(), map.get(&11)), (12, Some(&77)));
    let previous = map; // move保留同一张表的node付款，不复制它给新表。
    let mut new_state = AppendOnlyReuseMap::default();
    let work = original_tree_work::<u64, u64>(0);
    let mut owner = Budget::cold();
    let mut no_nodes = owner.take_allowance(0, 0, work, 0, 0).unwrap();
    assert_eq!(
        new_state
            .insert_or_replace(0u64, 1u64, &mut no_nodes)
            .unwrap_err()
            .code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    assert!(new_state.is_empty());
    assert_eq!(previous.len(), 12);
}
