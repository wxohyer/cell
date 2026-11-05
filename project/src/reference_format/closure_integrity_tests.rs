//! 手工三节点图oracle：S0→old，S1→old+leaf。此单元层信任reader已验证记录；
//! 实际typed/语义读由真实cold-open回归覆盖，绝不从D或collector输出推导expected A。
use super::closure::{RequiredCollector, VerifiedCoverage, VerifiedRequired};
use super::declared::{ByteVerifiedCache, verify_declared};
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::MemoryStorage;
use std::sync::Arc;
fn project() -> db::ProjectId {
    SequenceIdGenerator::new(0x5232b201).generate()
}
fn reference(role: Role, bytes: &[u8]) -> ObjectRef {
    ObjectRef {
        role,
        version: VERSION,
        project: project(),
        digest: db::BlobId::for_bytes(bytes),
        length: bytes.len() as u64,
    }
}
fn required(
    source: Option<&super::closure::VerifiedRefs>,
    values: &[ObjectRef],
) -> VerifiedRequired {
    let mut c = RequiredCollector::new(project(), source, &mut Budget::cold()).unwrap();
    for value in values {
        c.record_verified(value, &mut Budget::cold()).unwrap();
    }
    c.finish(&mut Budget::cold()).unwrap()
}
fn frame(source: ObjectRef, state: ObjectRef) -> WalFrame {
    let mut ids = SequenceIdGenerator::new(0x5232b202);
    let epoch = ids.generate();
    let cursor = crate::ProjectEditCursor {
        session: epoch,
        seq: 0,
    };
    WalFrame {
        save: None,
        source,
        entry: None,
        new_objects: vec![],
        epoch,
        sequence: 1,
        previous: None,
        command_id: ids.generate(),
        binding: db::BlobId::for_bytes(b"binding"),
        kind: WalKind::ResultOnly,
        from: cursor,
        to: cursor,
        state,
        terminal: reference(Role::TerminalResult, b"terminal"),
    }
}
async fn graph_case() {
    let storage = MemoryStorage::default();
    let s0 = reference(Role::StateRoot, b"state zero");
    let s1 = reference(Role::StateRoot, b"state one");
    let old = reference(Role::RawBody, b"old leaf");
    let leaf = reference(Role::RawBody, b"new leaf");
    let extra = reference(Role::RawBody, b"extra real intermediate");
    let mut objects = ObjectBatch::default();
    objects
        .raw(project(), Arc::from(&b"new leaf"[..]), &mut Budget::cold())
        .unwrap();
    objects
        .raw(
            project(),
            Arc::from(&b"extra real intermediate"[..]),
            &mut Budget::cold(),
        )
        .unwrap();
    objects
        .persist(&storage, &mut Budget::cold())
        .await
        .unwrap();
    let f = frame(s0.clone(), s1.clone());
    let base_required = required(None, &[s0.clone(), old.clone()]);
    let base = VerifiedCoverage::baseline(
        project(),
        s0.clone(),
        f.epoch,
        0,
        &base_required,
        &mut Budget::cold(),
    )
    .unwrap();
    let actual = required(Some(base.refs()), &[s1.clone(), old.clone(), leaf.clone()]);
    let frame_ref = reference(Role::WalFrame, b"frame one");
    // S1已由真实reader观察，可免重复字节验证；仍不能因此获得原S0库存信用。
    let omitted = verify_declared(
        &storage,
        project(),
        &[s1.clone(), extra.clone()],
        actual.observed(),
        &mut ByteVerifiedCache::default(),
        &mut Budget::cold(),
    )
    .await
    .unwrap();
    assert!(
        base.audit_frame(&frame_ref, &f, &actual, &omitted, &mut Budget::cold())
            .is_err()
    );
    let mut declaration_cache = ByteVerifiedCache::default();
    let declared = verify_declared(
        &storage,
        project(),
        &[s1.clone(), leaf.clone(), extra.clone()],
        actual.observed(),
        &mut declaration_cache,
        &mut Budget::cold(),
    )
    .await
    .unwrap();
    let next = base
        .audit_frame(&frame_ref, &f, &actual, &declared, &mut Budget::cold())
        .unwrap();
    let expected_logical =
        s1.length as u128 + leaf.length as u128 + extra.length as u128 + frame_ref.length as u128;
    assert_eq!(next.declared_logical_bytes(), expected_logical);
    // 相同D再次验证：extra从byte cache命中，S1/leaf从真实observed命中；逻辑账仍完整。
    let cached_declared = verify_declared(
        &storage,
        project(),
        &[s1.clone(), leaf.clone(), extra.clone()],
        actual.observed(),
        &mut declaration_cache,
        &mut Budget::cold(),
    )
    .await
    .unwrap();
    let cached_next = base
        .audit_frame(
            &frame_ref,
            &f,
            &actual,
            &cached_declared,
            &mut Budget::cold(),
        )
        .unwrap();
    assert_eq!(cached_next.declared_logical_bytes(), expected_logical);
    for expected in [&s0, &s1, &old, &leaf, &extra, &frame_ref] {
        assert!(
            next.refs()
                .contains_exact(expected, &mut Budget::cold())
                .unwrap()
        );
    }
    // source原库存不被观察A或成功派生next倒灌。
    assert!(
        !base
            .refs()
            .contains_exact(&leaf, &mut Budget::cold())
            .unwrap()
    );
    assert!(
        !base
            .refs()
            .contains_exact(&extra, &mut Budget::cold())
            .unwrap()
    );
    for mutation in 0..3 {
        let mut wrong = f.clone();
        match mutation {
            0 => wrong.source = s1.clone(),
            1 => wrong.epoch = SequenceIdGenerator::new(0x5232b203).generate(),
            _ => wrong.sequence += 1,
        }
        assert!(
            base.audit_frame(&frame_ref, &wrong, &actual, &declared, &mut Budget::cold())
                .is_err()
        );
    }
    let foreign_source = required(None, &[s0.clone(), old]);
    let foreign_actual = required(Some(foreign_source.observed()), &[s1, leaf]);
    assert!(
        base.audit_frame(
            &frame_ref,
            &f,
            &foreign_actual,
            &declared,
            &mut Budget::cold()
        )
        .is_err()
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn closure_manual_graph_requires_new_leaf_despite_observed_cache_and_real_extra() {
    pollster::block_on(graph_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn closure_manual_graph_requires_new_leaf_despite_observed_cache_and_real_extra() {
    graph_case().await;
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn closure_collector_rejects_same_role_digest_full_identity_conflict() {
    let value = reference(Role::RawBody, b"exact identity");
    let mut altered = value.clone();
    altered.length += 1;
    let mut c = RequiredCollector::new(project(), None, &mut Budget::cold()).unwrap();
    c.record_verified(&value, &mut Budget::cold()).unwrap();
    c.record_verified(&altered, &mut Budget::cold()).unwrap();
    assert!(c.finish(&mut Budget::cold()).is_err());
    let source = required(None, &[value]);
    let mut c =
        RequiredCollector::new(project(), Some(source.observed()), &mut Budget::cold()).unwrap();
    assert!(c.record_verified(&altered, &mut Budget::cold()).is_err());
}
// 批量union只验证独立输入定义的metadata集合性质。
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn closure_batch_union_preserves_independent_fullref_map_across_key_extremes_and_overlap() {
    use std::collections::BTreeMap;
    // 只检primitive metadata集合性质，不声称这些占位typed refs通过领域或CAS验证。
    for variant in 0..3 {
        let (base_role, new_role) = match variant {
            0 => (Role::Image, Role::RawBody),
            1 => (Role::RawBody, Role::Image),
            _ => (Role::RawBody, Role::RawBody),
        };
        let base_values: Vec<_> = (0..128)
            .map(|n| reference(base_role, format!("base-{variant}-{n:04}").as_bytes()))
            .collect();
        let new_values: Vec<_> = (0..128)
            .map(|n| {
                if variant == 2 && n < 32 {
                    base_values[n].clone()
                } else if variant == 2 && n < 64 {
                    let mut alias = base_values[n].clone();
                    alias.role = Role::Image;
                    alias
                } else {
                    reference(new_role, format!("introduced-{variant}-{n:04}").as_bytes())
                }
            })
            .collect();
        // expected完全由输入独立构造，不读取collector/tree输出、不模拟join。
        let mut expected = BTreeMap::new();
        for value in base_values.iter().chain(&new_values) {
            if let Some(previous) = expected.insert((value.role, value.digest), value.clone()) {
                assert_eq!(previous, *value);
            }
        }
        let source = required(None, &base_values);
        let mut budget = Budget::cold();
        let before = budget.remaining_allowance();
        let mut collector =
            RequiredCollector::new(project(), Some(source.observed()), &mut budget).unwrap();
        // 故意倒序输入，排序/批量join仍必须保留输入定义的精确集合。
        for value in new_values.iter().rev() {
            collector.record_verified(value, &mut budget).unwrap();
        }
        let union = collector.finish(&mut budget).unwrap();
        let after = budget.remaining_allowance();
        assert!(
            after.work < before.work && after.resident < before.resident,
            "batch metadata must still be charged"
        );
        for value in expected.values() {
            assert!(
                union
                    .observed()
                    .contains_exact(value, &mut Budget::cold())
                    .unwrap()
            );
        }
        for value in &new_values {
            let existed_before = base_values.iter().any(|old| old == value);
            assert_eq!(
                source
                    .observed()
                    .contains_exact(value, &mut Budget::cold())
                    .unwrap(),
                existed_before
            );
        }
        for n in 0..4 {
            let missing = reference(new_role, format!("absent-{variant}-{n}").as_bytes());
            assert!(
                !union
                    .observed()
                    .contains_exact(&missing, &mut Budget::cold())
                    .unwrap()
            );
        }
        let mut conflicting = base_values[0].clone();
        conflicting.length += 1;
        let mut collector =
            RequiredCollector::new(project(), Some(source.observed()), &mut Budget::cold())
                .unwrap();
        assert!(
            collector
                .record_verified(&conflicting, &mut Budget::cold())
                .is_err()
        );
        for value in &base_values {
            assert!(
                source
                    .observed()
                    .contains_exact(value, &mut Budget::cold())
                    .unwrap()
            );
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn collect_exact_inventory_preserves_complete_refs_and_charges_before_vec_allocation() {
    use super::closure::VerifiedRefs;
    let values: Vec<_> = (0..257)
        .map(|n| {
            reference(
                if n % 2 == 0 {
                    Role::Image
                } else {
                    Role::RawBody
                },
                format!("inventory-{n}").as_bytes(),
            )
        })
        .collect();
    let mut expected = values.clone();
    expected.sort_unstable_by_key(|value| (value.role, value.digest));
    let mut refs = VerifiedRefs::new(project());
    for value in values.iter().rev() {
        refs.record_verified(value, &mut Budget::cold()).unwrap();
    }
    let mut budget = Budget::cold();
    let before = budget.remaining_allowance();
    assert_eq!(refs.collect_exact_refs(&mut budget).unwrap(), expected);
    let after = budget.remaining_allowance();
    assert_eq!(
        (before.visits, before.logical_io),
        (after.visits, after.logical_io)
    );
    assert!(
        after.work < before.work && after.stage < before.stage && after.resident < before.resident
    );
    let mut borrowed_budget = Budget::cold();
    let borrowed_before = borrowed_budget.remaining_allowance();
    let borrowed = refs.borrow_exact_refs(&mut borrowed_budget).unwrap();
    assert!(borrowed.into_iter().eq(expected.iter()));
    let borrowed_after = borrowed_budget.remaining_allowance();
    assert!(borrowed_before.stage - borrowed_after.stage < before.stage - after.stage);
    assert!(borrowed_before.resident - borrowed_after.resident < before.resident - after.resident);
    let mut borrowed_starved = Budget::cold()
        .take_allowance(0, 0, 1 << 20, 1 << 20, 0)
        .unwrap();
    assert_eq!(
        refs.borrow_exact_refs(&mut borrowed_starved)
            .unwrap_err()
            .code,
        crate::ProjectErrorCode::BudgetExceeded,
    );
    let mut starved = Budget::cold()
        .take_allowance(0, 0, 1 << 20, 1 << 20, 0)
        .unwrap();
    let error = refs.collect_exact_refs(&mut starved).unwrap_err();
    assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
    assert!(error.message.contains("complete Ref Vec"));
    assert_eq!(
        refs.collect_exact_refs(&mut Budget::cold()).unwrap(),
        expected
    );
    let mut wrong_project = expected[0].clone();
    wrong_project.project = SequenceIdGenerator::new(0x5232b299).generate();
    assert!(
        refs.record_verified(&wrong_project, &mut Budget::cold())
            .is_err()
    );
    assert_eq!(
        refs.collect_exact_refs(&mut Budget::cold()).unwrap(),
        expected
    );
    assert!(
        VerifiedRefs::new(project())
            .collect_exact_refs(&mut Budget::cold())
            .unwrap()
            .is_empty()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn complete_inventory_guard_rejects_borrowed_sources_even_when_the_source_is_empty() {
    let first = reference(Role::StateRoot, b"complete inventory original state");
    let second = reference(Role::Image, b"complete inventory image");
    let complete = required(None, std::slice::from_ref(&first));
    assert!(complete.has_complete_inventory());
    let empty = super::closure::VerifiedRefs::new(project());
    let borrowed_empty = required(Some(&empty), std::slice::from_ref(&first));
    assert!(!borrowed_empty.has_complete_inventory());
    assert!(
        borrowed_empty
            .observed()
            .contains_exact(&first, &mut Budget::cold())
            .unwrap()
    );
    let borrowed = required(Some(complete.observed()), std::slice::from_ref(&second));
    assert!(!borrowed.has_complete_inventory());
    for value in [&first, &second] {
        assert!(
            borrowed
                .observed()
                .contains_exact(value, &mut Budget::cold())
                .unwrap()
        );
    }
    assert!(complete.has_complete_inventory());
}
