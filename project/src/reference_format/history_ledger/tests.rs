//! Counter algebra only: these synthetic weights are NOT CAS/domain/author
//! evidence. Actual hashes/bodies/authority are exercised by the formal BP loop
//! and cold-admission integration. The expected union below is independent of
//! the AVL implementation and never treats another account as free credit.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn reference(project: db::ProjectId, role: Role, label: &str, length: u64) -> ObjectRef {
    ObjectRef {
        project,
        role,
        version: VERSION,
        digest: db::BlobId::for_bytes(label.as_bytes()),
        length,
    }
}
fn object(
    ledger: &mut HistoryLedger,
    project: db::ProjectId,
    reference: &ObjectRef,
    edges: Vec<Edge>,
    b: &mut Budget,
) {
    let (key, fact) = Fact::object(reference.clone(), edges);
    ledger.define(project, key, fact, b).unwrap();
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn history_closure_deduplicates_shared_objects_and_preserves_old_account() {
    let mut ids = SequenceIdGenerator::new(0x616800);
    let project = ids.generate();
    let owner = ids.generate();
    let image = ids.generate();
    let raw = reference(project, Role::RawBody, "large-shared-body", 33 << 20);
    let second = reference(project, Role::RawBody, "other-body", 33 << 20);
    let image_ref = reference(project, Role::Image, "image", 200);
    let root = reference(project, Role::HistoryRoot, "root", 100);
    let mut account = HistoryLedger::default();
    let mut b = Budget::cold();
    object(&mut account, project, &raw, Vec::new(), &mut b);
    object(&mut account, project, &second, Vec::new(), &mut b);
    object(
        &mut account,
        project,
        &image_ref,
        vec![Edge::object(&raw)],
        &mut b,
    );
    let (key, fact) = Fact::image(owner, image, &image_ref);
    account.define(project, key, fact, &mut b).unwrap();
    object(
        &mut account,
        project,
        &root,
        vec![
            Edge::image(owner, image),
            Edge::image(owner, image),
            Edge::object(&second),
        ],
        &mut b,
    );
    let before = account.clone();
    let retained = account
        .transition(project, Vec::new(), root.clone(), &[raw.clone()], &mut b)
        .unwrap();
    // Same image reached twice still pays each object's bytes once.
    assert_eq!(
        retained.logical_bytes(),
        root.length as u128 + image_ref.length as u128 + second.length as u128
    );
    assert_eq!(before.logical_bytes(), 0);
    // Moving the baseline can expose both bodies; reject atomically without
    // quietly deleting an accepted root or using another retention account.
    assert!(
        retained
            .transition(project, Vec::new(), root.clone(), &[], &mut b)
            .is_err()
    );
    assert_eq!(
        retained.logical_bytes(),
        root.length as u128 + image_ref.length as u128 + second.length as u128
    );
    assert!(
        retained
            .transition(project, Vec::new(), root, &[image_ref], &mut b)
            .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn history_shallow_witness_does_not_attest_or_credit_descendant_closure() {
    let mut ids = SequenceIdGenerator::new(0x616900);
    let project = ids.generate();
    let raw = reference(project, Role::RawBody, "body", 1024);
    let member = reference(project, Role::Image, "member-envelope", 200);
    let shallow_root = reference(project, Role::HistoryRoot, "shallow", 100);
    let full_root = reference(project, Role::HistoryRoot, "full", 101);
    let mut b = Budget::cold();
    let mut account = HistoryLedger::default();
    object(
        &mut account,
        project,
        &member,
        vec![Edge::object(&raw)],
        &mut b,
    );
    object(
        &mut account,
        project,
        &shallow_root,
        vec![Edge::shallow(&member)],
        &mut b,
    );
    object(
        &mut account,
        project,
        &full_root,
        vec![Edge::object(&member)],
        &mut b,
    );
    let shallow = account
        .transition(project, Vec::new(), shallow_root, &[], &mut b)
        .unwrap();
    assert_eq!(shallow.logical_bytes(), 300);
    // A shallow witness is not a trusted full-body registry. The missing raw
    // source must be resolved/verified, not assumed to have zero charge.
    assert!(
        shallow
            .transition(project, Vec::new(), full_root.clone(), &[], &mut b)
            .is_err()
    );
    assert_eq!(shallow.logical_bytes(), 300);
    let facts = vec![Fact::object(raw.clone(), Vec::new())];
    let full = shallow
        .transition(project, facts, full_root, &[], &mut b)
        .unwrap();
    assert_eq!(full.logical_bytes(), 101 + 200 + 1024);
    assert_eq!(shallow.logical_bytes(), 300);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn history_changed_path_work_stops_before_install_and_virtual_image_rebinds_exactly() {
    let mut ids = SequenceIdGenerator::new(0x617000);
    let project = ids.generate();
    let owner = ids.generate();
    let raw = reference(project, Role::RawBody, "base", 1024);
    let root = reference(project, Role::HistoryRoot, "history-root", 100);
    let mut b = Budget::cold();
    let mut account = HistoryLedger::default();
    object(&mut account, project, &raw, Vec::new(), &mut b);
    let mut previous = Edge::object(&raw);
    let mut newest = None;
    for n in 0..300 {
        let id = ids.generate();
        let image_ref = reference(project, Role::Image, &format!("image-{n}"), 200);
        object(&mut account, project, &image_ref, vec![previous], &mut b);
        let (key, fact) = Fact::image(owner, id, &image_ref);
        account.define(project, key, fact, &mut b).unwrap();
        previous = Edge::image(owner, id);
        newest = Some(id);
    }
    object(&mut account, project, &root, vec![previous], &mut b);
    assert!(
        account
            .transition(project, Vec::new(), root.clone(), &[], &mut Budget::hot())
            .is_err()
    );
    assert_eq!(account.logical_bytes(), 0);
    let full = account
        .transition(project, Vec::new(), root.clone(), &[], &mut b)
        .unwrap();
    assert_eq!(full.logical_bytes(), 100 + 300 * 200 + 1024);
    let replacement = reference(project, Role::Image, "reanchored-current", 201);
    let facts = vec![
        Fact::object(replacement.clone(), vec![Edge::object(&raw)]),
        Fact::image(owner, newest.unwrap(), &replacement),
    ];
    let rebased = full
        .transition(project, facts, root, &[raw], &mut b)
        .unwrap();
    assert_eq!(rebased.logical_bytes(), 100 + 201);
    assert_eq!(full.logical_bytes(), 100 + 300 * 200 + 1024);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn import_proof_nonleaf_registration_preserves_union_and_rejects_leaf_replacement() {
    let mut ids = SequenceIdGenerator::new(0x1a9010);
    let project = ids.generate();
    let proof = reference(project, Role::ImportProof, "import-proof", 300);
    let first = reference(project, Role::RawBody, "source-descriptor", 17);
    let second = reference(project, Role::RawBody, "auxiliary-source", 29);
    let root = reference(project, Role::HistoryRoot, "import-history", 11);
    for strong_first in [false, true] {
        let mut batch = ObjectBatch::default();
        let mut edges = Vec::new();
        if strong_first {
            batch.ledger_strong_ref(&proof, &mut edges);
        }
        batch.ledger_leaf(&first);
        batch.ledger_leaf(&second);
        batch.ledger_facts.push(Fact::object(
            proof.clone(),
            vec![Edge::object(&first), Edge::object(&second)],
        ));
        if !strong_first {
            batch.ledger_strong_ref(&proof, &mut edges);
        }
        batch.ledger_facts.push(Fact::object(root.clone(), edges));
        let mut budget = Budget::cold();
        let mut account = HistoryLedger::default()
            .transition(project, batch.ledger_facts, root.clone(), &[], &mut budget)
            .unwrap();
        assert_eq!(
            account.logical_bytes(),
            357,
            "manifest and both children remain charged regardless of source registration order"
        );
        let (key, invalid_leaf) = Fact::object(proof.clone(), Vec::new());
        let error = account
            .define(project, key, invalid_leaf, &mut budget)
            .unwrap_err();
        assert!(error.message.contains("ledger immutable fact changed"));
        assert!(error.message.contains("ImportProof"));
        assert_eq!(
            account.logical_bytes(),
            357,
            "conflicting adjacency never mutates the accepted account"
        );
    }
}
