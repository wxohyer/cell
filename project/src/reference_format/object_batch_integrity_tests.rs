//! 独立库存 oracle：直接构造 refs/bytes，不复用生产 collector 推导期望。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::sync::Arc;

fn project() -> db::ProjectId {
    SequenceIdGenerator::new(0x5232b001).generate()
}
fn raw_batch() -> (ObjectBatch, ObjectRef) {
    let mut batch = ObjectBatch::default();
    let reference = batch
        .raw(
            project(),
            Arc::from(&b"independent batch oracle"[..]),
            &mut Budget::cold(),
        )
        .unwrap();
    (batch, reference)
}
fn assert_unchanged(actual: &ObjectBatch, before: &ObjectBatch) {
    assert_eq!(actual.refs, before.refs);
    assert_eq!(actual.objects, before.objects);
    assert_eq!(actual.ledger_facts.len(), before.ledger_facts.len());
    assert_eq!(actual.index_nodes.len(), before.index_nodes.len());
    assert_eq!(actual.history_nodes.len(), before.history_nodes.len());
}
fn reject_without_mutation(mut target: ObjectBatch, incoming: ObjectBatch) {
    let before = target.clone();
    assert!(
        target
            .check_compatible(&incoming, &mut Budget::cold())
            .is_err()
    );
    assert_unchanged(&target, &before);
    assert!(target.merge(incoming.clone(), &mut Budget::cold()).is_err());
    assert_unchanged(&target, &before);
    assert!(
        target
            .merge_charged(&incoming, &mut Budget::cold())
            .is_err()
    );
    assert_unchanged(&target, &before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn batch_rejects_full_reference_conflicts_without_partial_merge() {
    let (target, reference) = raw_batch();
    for field in 0..3 {
        let mut altered = reference.clone();
        match field {
            0 => altered.length += 1,
            1 => altered.project = SequenceIdGenerator::new(0x5232b002).generate(),
            _ => altered.version += 1,
        }
        let mut incoming = ObjectBatch::default();
        incoming
            .raw(
                project(),
                Arc::from(&b"valid sibling before conflict"[..]),
                &mut Budget::cold(),
            )
            .unwrap();
        incoming
            .refs
            .insert((altered.role, altered.digest), altered);
        reject_without_mutation(target.clone(), incoming);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn batch_allows_preexisting_reference_without_owning_payload() {
    let (_, reference) = raw_batch();
    let mut old = ObjectBatch::default();
    old.refs
        .insert((reference.role, reference.digest), reference.clone());
    old.check_inventory(project(), &mut Budget::cold()).unwrap();
    let mut target = ObjectBatch::default();
    target.merge(old, &mut Budget::cold()).unwrap();
    assert_eq!(target.refs.len(), 1);
    assert_eq!(target.refs.values().next(), Some(&reference));
    assert!(target.objects.is_empty());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn batch_rejects_owning_payload_without_typed_reference() {
    let (target, _) = raw_batch();
    let mut incoming = ObjectBatch::default();
    let bytes: Arc<[u8]> = Arc::from(&b"untyped payload"[..]);
    incoming
        .objects
        .insert(db::BlobId::for_bytes(&bytes), bytes);
    assert!(
        incoming
            .check_inventory(project(), &mut Budget::cold())
            .is_err()
    );
    reject_without_mutation(target, incoming);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn batch_rejects_payload_hash_conflict_before_extend_can_overwrite() {
    let (target, reference) = raw_batch();
    let mut incoming = target.clone();
    incoming.objects.insert(
        reference.digest,
        Arc::from(vec![b'x'; reference.length as usize]),
    );
    assert!(
        incoming
            .check_inventory(project(), &mut Budget::cold())
            .is_err()
    );
    reject_without_mutation(target, incoming);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn batch_rejects_corrupt_existing_payload_instead_of_replacing_it() {
    let (incoming, reference) = raw_batch();
    let mut target = incoming.clone();
    target.objects.insert(
        reference.digest,
        Arc::from(vec![b'z'; reference.length as usize]),
    );
    reject_without_mutation(target, incoming);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn batch_cross_role_alias_keeps_one_payload_and_two_logical_charges() {
    let (mut target, reference) = raw_batch();
    // 库存兼容性不声称typed envelope/领域语义；相同bytes的role别名逐项收费。
    let mut alias = reference.clone();
    alias.role = Role::Delta;
    let mut incoming = ObjectBatch::default();
    incoming
        .refs
        .insert((alias.role, alias.digest), alias.clone());
    target.merge(incoming, &mut Budget::cold()).unwrap();
    target
        .check_inventory(project(), &mut Budget::cold())
        .unwrap();
    assert_eq!(target.objects.len(), 1);
    assert_eq!(target.refs.len(), 2);
    let quota = QuotaSet::default()
        .admit(
            project(),
            [reference.clone(), alias.clone()],
            &mut Budget::cold(),
        )
        .unwrap();
    assert_eq!(quota.logical_bytes(), 2 * reference.length as u128);
    let repeated = quota
        .admit(project(), [reference, alias], &mut Budget::cold())
        .unwrap();
    assert_eq!(repeated.logical_bytes(), quota.logical_bytes());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn batch_rejects_cross_role_reference_length_conflict_with_existing_payload() {
    let (target, mut alias) = raw_batch();
    alias.role = Role::Delta;
    alias.length += 1;
    let mut incoming = ObjectBatch::default();
    incoming.refs.insert((alias.role, alias.digest), alias);
    // incoming引用旧CAS本身不需own payload；必须核与target已有bytes的交叉长度。
    assert!(incoming.objects.is_empty());
    reject_without_mutation(target, incoming);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn batch_rejects_incoming_payload_against_cross_role_ref_only_length_conflict() {
    let (incoming, mut alias) = raw_batch();
    alias.role = Role::Delta;
    alias.length += 1;
    let mut target = ObjectBatch::default();
    target.refs.insert((alias.role, alias.digest), alias);
    assert!(target.objects.is_empty());
    reject_without_mutation(target, incoming);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn batch_raw_rejects_existing_cross_role_ref_only_length_conflict() {
    let (incoming, mut alias) = raw_batch();
    let bytes = incoming.objects[&alias.digest].clone();
    alias.role = Role::Delta;
    alias.length += 1;
    let mut target = ObjectBatch::default();
    target.refs.insert((alias.role, alias.digest), alias);
    let before = target.clone();
    assert!(target.raw(project(), bytes, &mut Budget::cold()).is_err());
    assert_unchanged(&target, &before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn batch_put_rejects_existing_cross_role_ref_only_length_conflict() {
    // 先生成真实Diff envelope字节，避免用任意raw猜测typed put的hash/length。
    let mut oracle = ObjectBatch::default();
    let payload = Vec::<crate::ProjectChange>::new();
    let mut alias = oracle
        .put(project(), Role::Diff, &payload, &mut Budget::cold())
        .unwrap();
    alias.role = Role::RawBody;
    alias.length += 1;
    let mut target = ObjectBatch::default();
    target.refs.insert((alias.role, alias.digest), alias);
    let before = target.clone();
    assert!(
        target
            .put(project(), Role::Diff, &payload, &mut Budget::cold())
            .is_err()
    );
    assert_unchanged(&target, &before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn immutable_batch_receipt_rejects_equal_clone_and_make_mut_source_change() {
    let (batch, _) = raw_batch();
    let mut source = Arc::new(batch);
    let proof = ObjectBatch::verify_immutable(&source, project(), &mut Budget::cold()).unwrap();
    let target = ObjectBatch::default();
    target
        .check_compatible_verified(&source, &proof, &mut Budget::cold())
        .unwrap();
    let equal_other_arc = Arc::new(source.as_ref().clone());
    assert!(
        target
            .check_compatible_verified(&equal_other_arc, &proof, &mut Budget::cold())
            .is_err()
    );
    // receipt的Weak仍存在；make_mut必须脱离原allocation，即使对象内容没有改变。
    let _ = Arc::make_mut(&mut source);
    assert!(
        target
            .check_compatible_verified(&source, &proof, &mut Budget::cold())
            .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn immutable_batch_receipt_cannot_bypass_current_target_identity_or_alias_length() {
    let (batch, reference) = raw_batch();
    let source = Arc::new(batch);
    let proof = ObjectBatch::verify_immutable(&source, project(), &mut Budget::cold()).unwrap();
    let other_project = SequenceIdGenerator::new(0x5232b003).generate();
    assert!(ObjectBatch::verify_immutable(&source, other_project, &mut Budget::cold()).is_err());
    for mutation in 0..4 {
        let mut conflict = reference.clone();
        match mutation {
            0 => conflict.length += 1,
            1 => conflict.project = other_project,
            2 => conflict.version += 1,
            _ => {
                conflict.role = Role::Delta;
                conflict.length += 1;
            }
        }
        let mut target = ObjectBatch::default();
        target
            .refs
            .insert((conflict.role, conflict.digest), conflict);
        let before = target.clone();
        assert!(
            target
                .check_compatible_verified(&source, &proof, &mut Budget::cold())
                .is_err()
        );
        assert_unchanged(&target, &before);
    }
    // 同receipt每次仍须核当前target：合法alias先通过，长度后改后必须拒绝。
    let mut alias = reference;
    alias.role = Role::Delta;
    let mut target = ObjectBatch::default();
    target
        .refs
        .insert((alias.role, alias.digest), alias.clone());
    target
        .check_compatible_verified(&source, &proof, &mut Budget::cold())
        .unwrap();
    target
        .refs
        .get_mut(&(alias.role, alias.digest))
        .unwrap()
        .length += 1;
    let before = target.clone();
    assert!(
        target
            .check_compatible_verified(&source, &proof, &mut Budget::cold())
            .is_err()
    );
    assert_unchanged(&target, &before);
}
