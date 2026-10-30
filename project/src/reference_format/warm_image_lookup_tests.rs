//! 路径primitive的独立期望：真实Index投影/对象字节，不冒称领域Image正文或GUI验收。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{MemoryStorage, OperationContext, Storage};
use std::collections::BTreeMap;

fn project() -> db::ProjectId {
    SequenceIdGenerator::new(0x783a00).generate()
}
fn fixture(
    count: usize,
) -> (
    Index,
    ObjectBatch,
    ObjectRef,
    IndexRoot,
    BTreeMap<String, ObjectRef>,
) {
    let mut index = Index::default();
    let mut batch = ObjectBatch::default();
    let mut expected = BTreeMap::new();
    let mut b = Budget::cold();
    for n in 0..count {
        let key = format!("image-key-{n:04}");
        let value = batch
            .put(
                project(),
                Role::Image,
                &serde_json::json!({"ordinal":n}),
                &mut b,
            )
            .unwrap();
        expected.insert(key.clone(), value.clone());
        index = index.put(key, value, &mut b).unwrap();
    }
    let root = index.project(project(), &mut batch, &mut b).unwrap();
    // 只给helper的source/fullRef绑定提供实际typed Envelope；完整StateRoot资格
    // 由正式run_original/冷fixture门验证，不以此metadata测试替代。
    let source = batch
        .put(
            project(),
            Role::StateRoot,
            &serde_json::json!({"source":"path-only-fixture"}),
            &mut b,
        )
        .unwrap();
    (index, batch, source, root, expected)
}
fn object_path(reference: &ObjectRef) -> cell_storage::VirtualPath {
    crate::publication::resource_object_path(reference.digest).unwrap()
}

#[test]
fn warm_actual_paths_cover_367_plus_images_inside_original_hot_and_do_not_confirm_pending() {
    pollster::block_on(async {
        let (index, batch, source, root, expected) = fixture(400);
        let before = index.projection_bounds().node_visits;
        assert!(before > 1, "actual unconfirmed tree required");
        let storage = MemoryStorage::default();
        let mut hot = Budget::hot();
        let lookup = WarmImageLookup::new(project(), &source, &root, &mut hot).unwrap();
        for key in ["image-key-0000", "image-key-0200", "image-key-0399"] {
            let proof = lookup
                .proof_bounded(&storage, &batch, key, &mut hot)
                .unwrap()
                .await
                .unwrap();
            assert_eq!(proof.value, expected[key]);
            assert_eq!(proof.path.first(), root.tree.as_ref());
            assert!(proof.path.len() <= MAX_DEPTH);
        }
        assert!(hot.remaining_allowance().visits > 0);
        assert_eq!(
            index.projection_bounds().node_visits,
            before,
            "pending bytes do not confirm any RAM projection cache"
        );
        assert_eq!(root.tree.as_ref().unwrap().role, Role::IndexNode);
    });
}

#[test]
fn warm_source_full_ref_count_and_foreign_project_are_not_digest_only_hints() {
    pollster::block_on(async {
        let (_, batch, source, root, _) = fixture(40);
        let lookup = WarmImageLookup::new(project(), &source, &root, &mut Budget::cold()).unwrap();
        let storage = MemoryStorage::default();
        for field in 0..5 {
            let mut other_source = source.clone();
            let mut other_root = root.clone();
            match field {
                0 => other_source.length += 1,
                1 => other_root.count += 1,
                2 => other_root.tree.as_mut().unwrap().length += 1,
                3 => other_root.tree.as_mut().unwrap().version += 1,
                _ => {
                    other_root.tree.as_mut().unwrap().project =
                        SequenceIdGenerator::new(0x783a99).generate()
                }
            }
            assert!(
                lookup
                    .matches_source(project(), &other_source, &other_root)
                    .is_err()
            );
        }
        let mut wrong_count = root.clone();
        wrong_count.count += 1;
        let wrong =
            WarmImageLookup::new(project(), &source, &wrong_count, &mut Budget::cold()).unwrap();
        assert!(
            wrong
                .lookup_bounded(&storage, &batch, "image-key-0020", &mut Budget::cold())
                .unwrap()
                .await
                .is_err()
        );
        for field in 0..3 {
            let mut wrong = root.clone();
            match field {
                0 => wrong.tree.as_mut().unwrap().length += 1,
                1 => wrong.tree.as_mut().unwrap().version += 1,
                _ => {
                    wrong.tree.as_mut().unwrap().project =
                        SequenceIdGenerator::new(0x783a99).generate()
                }
            }
            let result = WarmImageLookup::new(project(), &source, &wrong, &mut Budget::cold());
            if let Ok(wrong) = result {
                assert!(
                    wrong
                        .lookup_bounded(&storage, &batch, "image-key-0020", &mut Budget::cold())
                        .unwrap()
                        .await
                        .is_err()
                );
            }
        }
    });
}

#[test]
fn warm_missing_key_wrong_pending_and_corrupt_actual_path_never_fall_back_to_ram() {
    pollster::block_on(async {
        let (index, batch, source, root, expected) = fixture(64);
        let storage = MemoryStorage::default();
        let lookup = WarmImageLookup::new(project(), &source, &root, &mut Budget::cold()).unwrap();
        assert!(
            lookup
                .lookup_bounded(&storage, &batch, "missing-key", &mut Budget::cold())
                .unwrap()
                .await
                .is_err()
        );
        let mut wrong_pending = batch.clone();
        wrong_pending
            .objects
            .remove(&root.tree.as_ref().unwrap().digest);
        assert!(
            lookup
                .lookup_bounded(
                    &storage,
                    &wrong_pending,
                    "image-key-0020",
                    &mut Budget::cold()
                )
                .unwrap()
                .await
                .is_err()
        );
        let (_, alien, _, _, _) = fixture(2);
        assert!(
            lookup
                .lookup_bounded(&storage, &alien, "image-key-0020", &mut Budget::cold())
                .unwrap()
                .await
                .is_err()
        );
        // 真正持久化后从空pending读路径；两次调用之间不保留“CAS仍存在”信用。
        batch.persist(&storage, &mut Budget::cold()).await.unwrap();
        let proof = lookup
            .proof_bounded(
                &storage,
                &ObjectBatch::default(),
                "image-key-0020",
                &mut Budget::cold(),
            )
            .unwrap()
            .await
            .unwrap();
        assert_eq!(proof.value, expected["image-key-0020"]);
        for reference in &proof.path {
            let path = object_path(reference);
            let original = storage.read(&path, &OperationContext::default()).unwrap();
            storage.remove(&path).unwrap();
            assert!(
                lookup
                    .lookup_bounded(
                        &storage,
                        &ObjectBatch::default(),
                        "image-key-0020",
                        &mut Budget::cold()
                    )
                    .unwrap()
                    .await
                    .is_err()
            );
            storage
                .write_atomic(&path, &original, &OperationContext::default())
                .unwrap();
            let mut altered = original.clone();
            let last = altered.len() - 1;
            altered[last] ^= 1;
            storage
                .write_atomic(&path, &altered, &OperationContext::default())
                .unwrap();
            assert!(
                lookup
                    .lookup_bounded(
                        &storage,
                        &ObjectBatch::default(),
                        "image-key-0020",
                        &mut Budget::cold()
                    )
                    .unwrap()
                    .await
                    .is_err()
            );
            storage
                .write_atomic(&path, &original, &OperationContext::default())
                .unwrap();
        }
        assert_eq!(
            lookup
                .lookup_bounded(
                    &storage,
                    &ObjectBatch::default(),
                    "image-key-0020",
                    &mut Budget::cold()
                )
                .unwrap()
                .await
                .unwrap(),
            expected["image-key-0020"]
        );
        assert_eq!(index.len(), 64);
    });
}

#[test]
fn warm_valid_hash_bad_leaf_and_branch_are_rejected_by_original_member() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        let (_, mut batch, source, _, expected) = fixture(2);
        let first = expected["image-key-0000"].clone();
        let second = expected["image-key-0001"].clone();
        for entries in [
            vec![
                ("image-key-0000".into(), first.clone()),
                ("image-key-0000".into(), second.clone()),
            ],
            vec![
                ("image-key-0001".into(), second.clone()),
                ("image-key-0000".into(), first.clone()),
            ],
        ] {
            let leaf = batch
                .put(
                    project(),
                    Role::IndexNode,
                    &IndexNode::Leaf { entries },
                    &mut Budget::cold(),
                )
                .unwrap();
            let root = IndexRoot {
                tree: Some(leaf),
                count: 2,
            };
            let lookup =
                WarmImageLookup::new(project(), &source, &root, &mut Budget::cold()).unwrap();
            assert!(
                lookup
                    .lookup_bounded(&storage, &batch, "image-key-0000", &mut Budget::cold())
                    .unwrap()
                    .await
                    .is_err()
            );
        }
        let leaf = batch
            .put(
                project(),
                Role::IndexNode,
                &IndexNode::Leaf {
                    entries: vec![("image-key-0000".into(), first)],
                },
                &mut Budget::cold(),
            )
            .unwrap();
        let branch = batch
            .put(
                project(),
                Role::IndexNode,
                &IndexNode::Branch {
                    left: leaf.clone(),
                    right: leaf,
                    split_key: "image-key-0001".into(),
                    min_key: "image-key-0000".into(),
                    max_key: "image-key-0001".into(),
                    count: 2,
                    height: 2,
                },
                &mut Budget::cold(),
            )
            .unwrap();
        let root = IndexRoot {
            tree: Some(branch),
            count: 2,
        };
        let lookup = WarmImageLookup::new(project(), &source, &root, &mut Budget::cold()).unwrap();
        assert!(
            lookup
                .lookup_bounded(&storage, &batch, "image-key-0000", &mut Budget::cold())
                .unwrap()
                .await
                .is_err()
        );
    });
}

#[test]
fn warm_future_factory_waits_for_each_original_byte_axis() {
    use std::cell::Cell;
    let calls = Cell::new(0);
    for axis in 0..3 {
        let mut amounts = [4096; 3];
        amounts[axis] = 0;
        let mut b = Budget::cold()
            .take_allowance(0, 0, amounts[0], amounts[1], amounts[2])
            .unwrap();
        let result = bounded(&mut b, |_| {
            calls.set(calls.get() + 1);
            async { Ok::<_, ProjectCommandError>(()) }
        });
        assert!(result.is_err());
        assert_eq!(calls.get(), 0);
    }
}

#[test]
fn warm_image_key_and_path_metadata_reject_before_unfunded_allocation_or_cas_visit() {
    let id: ImageId = SequenceIdGenerator::new(0x783a77).generate();
    for axis in 0..3 {
        let mut amounts = [4096; 3];
        amounts[axis] = 0;
        let mut b = Budget::cold()
            .take_allowance(0, 0, amounts[0], amounts[1], amounts[2])
            .unwrap();
        let error = image_key(id, &mut b).unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
    }
    assert_eq!(image_key(id, &mut Budget::cold()).unwrap(), id.to_string());
    pollster::block_on(async {
        let (_, batch, _, root, _) = fixture(40);
        let storage = MemoryStorage::default();
        let mut b = Budget::cold()
            .take_allowance(0, 0, 1 << 20, 1 << 20, 0)
            .unwrap();
        let error = lookup_member(&storage, &batch, project(), &root, "image-key-0020", &mut b)
            .await
            .unwrap_err();
        assert!(
            error.message.contains("decoded resident"),
            "path metadata must reject before any zero-budget CAS visit: {error:?}"
        );
        assert_eq!(b.remaining_allowance().visits, 0);
    });
}
