use super::*;
use crate::reference_format::{Budget, ObjectRef, Role};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::{
    collections::HashMap,
    sync::{Mutex, Weak},
};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
fn reference(seed: u64) -> ObjectRef {
    ObjectRef {
        role: Role::RawBody,
        version: 1,
        project: SequenceIdGenerator::new(991_000).generate(),
        digest: db::BlobId::for_bytes(&seed.to_le_bytes()),
        length: 1,
    }
}
fn history_key() -> db::operation_history::WeakHistoryNode<crate::ProjectChangeSet> {
    let change = crate::ProjectChangeSet::from_reference_selection(
        SequenceIdGenerator::new(992_000).generate(),
        "reservation.fixture",
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    let tree = db::operation_history::HistoryTree::leaf::<crate::ProjectResourceState>(change);
    let history = db::OperationHistory::from_trees::<crate::ProjectResourceState>(
        Some(tree),
        None,
        db::HistoryLimits::default(),
    )
    .unwrap();
    let key = history.root_views().0.unwrap().weak_key();
    drop(history);
    assert!(!key.is_alive());
    key
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn zero_payload_still_charges_typed_refs_ledger_edges_and_weak_registrations() {
    let empty = batch_retained_weight(&ObjectBatch::default()).unwrap();
    let mut batch = ObjectBatch::default();
    let cache = Arc::new(Mutex::new(HashMap::new()));
    let key = history_key();
    let edges: Arc<[Edge]> = vec![Edge::object(&reference(0)); 8].into();
    for n in 0..128 {
        let r = reference(n);
        batch.refs.insert((r.role, r.digest), r);
    }
    let refs_only = batch_retained_weight(&batch).unwrap();
    assert_eq!(refs_only.payload_bytes, 0);
    assert!(refs_only.metadata_bytes > empty.metadata_bytes);
    for n in 0..128 {
        let r = reference(n);
        batch.ledger_facts.push((
            Key::Object(r.role, r.digest),
            Fact {
                reference: Some(r),
                edges: edges.clone(),
                complete: true,
            },
        ));
    }
    let facts = batch_retained_weight(&batch).unwrap();
    assert!(
        facts.metadata_bytes >= refs_only.metadata_bytes + (128 * 8 * size_of::<Edge>()) as u64
    );
    for n in 0..128 {
        batch.index_nodes.push((Weak::new(), reference(n)));
    }
    let index = batch_retained_weight(&batch).unwrap();
    let index_slots =
        (batch.index_nodes.capacity() * std::mem::size_of_val(&batch.index_nodes[0])) as u64;
    let controls = (128 * 2 * size_of::<AtomicUsize>()) as u64;
    assert!(index.metadata_bytes >= facts.metadata_bytes + index_slots + controls);
    for n in 0..128 {
        batch
            .history_nodes
            .push((cache.clone(), key.clone(), reference(n)));
    }
    let weight = batch_retained_weight(&batch).unwrap();
    let history_slots =
        (batch.history_nodes.capacity() * std::mem::size_of_val(&batch.history_nodes[0])) as u64;
    assert_eq!(weight.payload_bytes, 0);
    assert!(weight.metadata_bytes >= index.metadata_bytes + history_slots + 2 * controls);
    assert!(
        !key.is_alive(),
        "measurement never upgrades the author/history graph"
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn shared_payload_and_edge_storage_is_conservatively_charged_per_batch_and_record() {
    let data: Arc<[u8]> = Arc::from(vec![7u8; 1024]);
    let mut batch = ObjectBatch::default();
    batch
        .objects
        .insert(db::BlobId::for_bytes(&data), data.clone());
    let first = batch_retained_weight(&batch).unwrap();
    // A caller reserves before clone; the helper itself does not choose caps.
    // This example uses the unchanged hot budget for this batch component only.
    let mut admission = Budget::hot();
    admission.stage(first.metadata_bytes).unwrap();
    admission
        .resident(add(first.payload_bytes, first.metadata_bytes).unwrap())
        .unwrap();
    let other = batch.clone();
    assert!(Arc::ptr_eq(
        batch.objects.values().next().unwrap(),
        other.objects.values().next().unwrap()
    ));
    assert_eq!(first.payload_bytes, 1024);
    assert_eq!(batch_retained_weight(&other).unwrap(), first);
    let edge: Arc<[Edge]> = vec![Edge::object(&reference(1)); 32].into();
    let (key, fact) = (
        Key::Object(Role::RawBody, reference(1).digest),
        Fact {
            reference: None,
            edges: edge.clone(),
            complete: true,
        },
    );
    batch.ledger_facts.push((key, fact.clone()));
    let one = batch_retained_weight(&batch).unwrap();
    batch.ledger_facts.push((key, fact));
    let two = batch_retained_weight(&batch).unwrap();
    assert_eq!(two.payload_bytes, first.payload_bytes);
    assert!(
        two.metadata_bytes >= add(one.metadata_bytes, slots::<Edge>(edge.len()).unwrap()).unwrap()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn vector_capacity_and_actual_type_layout_drive_metadata_without_expanding_shared_cache() {
    let mut batch = ObjectBatch::default();
    let before = batch_retained_weight(&batch).unwrap();
    batch.ledger_facts.reserve(64);
    let after = batch_retained_weight(&batch).unwrap();
    assert!(
        after.metadata_bytes
            >= add(
                before.metadata_bytes,
                slots::<(Key, Fact)>(batch.ledger_facts.capacity()).unwrap()
            )
            .unwrap()
    );
    assert!(
        btree_slots_for::<[u8; 128], ObjectRef>(64).unwrap()
            > btree_slots_for::<u8, u8>(64).unwrap()
    );
    assert!(
        btree_slots_for::<db::BlobId, ObjectRef>(128).unwrap()
            > btree_slots_for::<db::BlobId, ObjectRef>(8).unwrap()
    );
    let key = history_key();
    let r = reference(3);
    let small = Arc::new(Mutex::new(HashMap::new()));
    let large = Arc::new(Mutex::new(HashMap::with_capacity(16_384)));
    let mut a = ObjectBatch::default();
    a.history_nodes.push((small, key.clone(), r.clone()));
    let mut b = ObjectBatch::default();
    b.history_nodes.push((large, key, r));
    assert_eq!(
        batch_retained_weight(&a).unwrap(),
        batch_retained_weight(&b).unwrap(),
        "external cache table ownership is explicitly excluded"
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn checked_weight_arithmetic_rejects_overflow_without_saturation_or_large_allocations() {
    assert_eq!(
        add(u64::MAX, 1).err().unwrap().code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    assert_eq!(
        mul(u64::MAX, 2).err().unwrap().code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    assert_eq!(
        btree_slots_for::<db::BlobId, ObjectRef>(u64::MAX)
            .err()
            .unwrap()
            .code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    assert_eq!(add(u64::MAX - 1, 1).unwrap(), u64::MAX);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn measurement_does_not_change_batch_or_the_existing_hot_64mib_axes() {
    let bytes: Arc<[u8]> = Arc::from(vec![1u8; 17]);
    let mut batch = ObjectBatch::default();
    batch
        .objects
        .insert(db::BlobId::for_bytes(&bytes), bytes.clone());
    let strong = Arc::strong_count(&bytes);
    let count = batch.objects.len();
    assert_eq!(batch_retained_weight(&batch).unwrap().payload_bytes, 17);
    assert_eq!(Arc::strong_count(&bytes), strong);
    assert_eq!(batch.objects.len(), count);
    let mut budget = Budget::hot();
    assert!(budget.resident(64 << 20).is_ok());
    assert!(budget.resident(1).is_err());
    let mut budget = Budget::hot();
    assert!(budget.stage(64 << 20).is_ok());
    assert!(budget.stage(1).is_err());
}
