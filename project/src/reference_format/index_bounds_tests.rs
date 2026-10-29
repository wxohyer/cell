//! 独立以真实投影输出、真实持久化和实际容器容量核对 Index 预留。
//! 不复写生产闭合 JSON 公式，也不把内存 Storage 测试当作浏览器耐久验证。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::MemoryStorage;
use std::mem::size_of;

fn project_id() -> ProjectId {
    SequenceIdGenerator::new(0x721b2a).generate()
}

fn value(project: ProjectId, ordinal: u64) -> ObjectRef {
    ObjectRef {
        role: Role::RawBody,
        version: VERSION,
        project,
        digest: BlobId::for_bytes(&ordinal.to_le_bytes()),
        length: 1 + ordinal % 256,
    }
}

fn populated(project: ProjectId, keys: impl IntoIterator<Item = usize>) -> Index {
    let mut index = Index::default();
    let mut budget = Budget::cold();
    for key in keys {
        index = index
            .put(
                format!("key-{key:04}"),
                value(project, key as u64),
                &mut budget,
            )
            .unwrap();
    }
    index
}

// 只测量可直接观察的分配下界；不猜测分配器开销或复制生产 Arc 布局公式。
fn allocation_floor(index: &Index) -> u64 {
    fn walk(node: &Node) -> usize {
        size_of::<Node>()
            + node.min.capacity()
            + node.max.capacity()
            + match &node.body {
                Body::Leaf(entries) => {
                    entries.capacity() * size_of::<(String, ObjectRef)>()
                        + entries.iter().map(|(key, _)| key.capacity()).sum::<usize>()
                }
                Body::Branch(left, right) => walk(left) + walk(right),
            }
    }
    (size_of::<Index>() + index.0.as_ref().map_or(0, |node| walk(node))) as u64
}

fn assert_actual_projection(index: &Index, project: ProjectId) -> (IndexRoot, ObjectBatch) {
    let bounds = index.projection_bounds();
    let mut objects = ObjectBatch::default();
    // 恰好提供声明的 walk 访问数；低估 stored 子树入口也会真实失败。
    let mut budget = Budget::cold()
        .take_allowance(bounds.node_visits, 0, 16 << 30, 2 << 30, 0)
        .unwrap();
    let root = index.project(project, &mut objects, &mut budget).unwrap();
    assert_eq!(root.count, index.len());
    assert!(
        objects.refs.len() as u64 <= bounds.object_refs,
        "{bounds:?}"
    );
    assert!(
        objects.index_nodes.len() as u64 <= bounds.object_refs,
        "{bounds:?}"
    );
    let owning_bytes: u64 = objects
        .objects
        .values()
        .map(|bytes| bytes.len() as u64)
        .sum();
    // 编码登记保留每次真实生成的节点；不以 CAS 去重后字节掩盖重复编码。
    let encoded_bytes: u64 = objects
        .index_nodes
        .iter()
        .map(|(_, reference)| reference.length)
        .sum();
    assert!(owning_bytes <= bounds.encoded_bytes, "{bounds:?}");
    assert!(encoded_bytes <= bounds.encoded_bytes, "{bounds:?}");
    assert!(index.retained_root_bytes() >= allocation_floor(index));
    for reference in objects.refs.values() {
        let bytes = &objects.objects[&reference.digest];
        assert_eq!(reference.length, bytes.len() as u64);
        assert_eq!(reference.digest, BlobId::for_bytes(bytes));
    }
    (root, objects)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn empty_leaf_and_first_split_fit_real_projection_bounds() {
    let project = project_id();
    let empty = Index::default();
    let bounds = empty.projection_bounds();
    assert_eq!(
        (bounds.object_refs, bounds.encoded_bytes, bounds.node_visits),
        (0, 0, 0)
    );
    let (root, objects) = assert_actual_projection(&empty, project);
    assert!(root.tree.is_none());
    assert!(objects.refs.is_empty());
    for (entries, actual_nodes) in [(1, 1), (16, 1), (17, 3)] {
        let index = populated(project, 0..entries);
        let (_, objects) = assert_actual_projection(&index, project);
        assert_eq!(objects.index_nodes.len(), actual_nodes);
        assert_eq!(objects.refs.len(), actual_nodes);
        assert!(index.projection_bounds().encoded_bytes > 0);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn rotations_and_removals_preserve_bounds_and_old_root_bytes() {
    let project = project_id();
    let ascending = (0..97).collect::<Vec<_>>();
    let descending = (0..97).rev().collect::<Vec<_>>();
    let alternating = (0..49).flat_map(|i| [i, 96 - i]).collect::<Vec<_>>();
    for order in [ascending, descending, alternating] {
        let mut index = populated(project, order);
        let old = index.clone();
        let old_bounds = old.projection_bounds();
        let old_retained = old.retained_root_bytes();
        let (old_root, old_objects) = assert_actual_projection(&old, project);
        assert_eq!(old.len(), 97);
        assert!(old.0.as_ref().unwrap().height >= 3);
        let mut budget = Budget::cold();
        for key in (0..97).step_by(2).chain((1..97).step_by(2)) {
            index = index.remove(&format!("key-{key:04}"), &mut budget).unwrap();
            assert_actual_projection(&index, project);
        }
        assert_eq!(index.len(), 0);
        assert_eq!(index.projection_bounds().object_refs, 0);
        assert_eq!(old.projection_bounds(), old_bounds);
        assert_eq!(old.retained_root_bytes(), old_retained);
        let (again_root, again_objects) = assert_actual_projection(&old, project);
        assert_eq!(again_root.tree, old_root.tree);
        assert_eq!(again_objects.refs, old_objects.refs);
        assert_eq!(again_objects.objects, old_objects.objects);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn maximum_byte_keys_and_object_ref_widths_fit_actual_wire() {
    let project = project_id();
    let mut index = Index::default();
    let mut budget = Budget::cold();
    let roles = [
        Role::RawBody,
        Role::PublishedCommit,
        Role::TerminalResult,
        Role::PublicationPlan,
    ];
    for ordinal in 0..48 {
        let prefix = format!("{ordinal:04}");
        let tail = match ordinal % 4 {
            0 => "\0".repeat(252),
            1 => "\"\\\n\t".repeat(63),
            2 => "界".repeat(84),
            _ => "🦀".repeat(63),
        };
        let key = prefix + &tail;
        assert_eq!(key.len(), 256);
        let role = roles[ordinal % roles.len()];
        let mut reference = value(project, ordinal as u64);
        reference.role = role;
        reference.length = role.cap();
        reference.check(project, role).unwrap();
        index = index.put(key, reference, &mut budget).unwrap();
    }
    let (_, objects) = assert_actual_projection(&index, project);
    assert!(objects.index_nodes.len() > 3);
    let bytes = objects
        .objects
        .values()
        .flat_map(|bytes| bytes.iter().copied())
        .collect::<Vec<_>>();
    let text = std::str::from_utf8(&bytes).unwrap();
    assert!(text.contains("\\u0000"));
    assert!(text.contains("界"));
    assert!(text.contains("🦀"));

    // Index 保存 ObjectRef 的数值形状，不负责其领域闭包准入；极值只用于编码宽度回归。
    let mut wide = value(project, 99);
    wide.version = u32::MAX;
    wide.length = u64::MAX;
    let wide_index = Index::default()
        .put("wide".into(), wide, &mut budget)
        .unwrap();
    let (_, objects) = assert_actual_projection(&wide_index, project);
    let bytes = objects.objects.values().next().unwrap();
    let text = std::str::from_utf8(bytes).unwrap();
    assert!(text.contains("4294967295"));
    assert!(text.contains("18446744073709551615"));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn retained_root_accounts_for_short_key_with_large_capacity() {
    let project = project_id();
    let mut key = String::with_capacity(128 * 1024);
    key.push('k');
    let capacity = key.capacity() as u64;
    let index = Index::default()
        .put(key, value(project, 0), &mut Budget::cold())
        .unwrap();
    let (_, objects) = assert_actual_projection(&index, project);
    let wire_bytes: u64 = objects
        .objects
        .values()
        .map(|bytes| bytes.len() as u64)
        .sum();
    assert!(wire_bytes < 4096);
    assert!(index.retained_root_bytes() >= capacity + size_of::<Node>() as u64);
    assert!(index.retained_root_bytes() > index.projection_bounds().encoded_bytes);
    let clone = index.clone();
    assert!(Arc::ptr_eq(
        index.0.as_ref().unwrap(),
        clone.0.as_ref().unwrap()
    ));
    assert_eq!(clone.retained_root_bytes(), index.retained_root_bytes());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn closed_shape_arithmetic_and_composition_reject_overflow() {
    assert_eq!(bound_add(u64::MAX, 0).unwrap(), u64::MAX);
    assert_eq!(bound_mul(u64::MAX, 1).unwrap(), u64::MAX);
    assert_eq!(bound_mul(u64::MAX, 0).unwrap(), 0);
    for result in [bound_add(u64::MAX, 1), bound_mul(u64::MAX, 2)] {
        assert_eq!(
            result.unwrap_err().code,
            crate::ProjectErrorCode::BudgetExceeded
        );
    }
    let project = project_id();
    for axis in 0..4 {
        let mut budget = Budget::cold();
        let mut left = leaf(vec![("a".into(), value(project, 1))], &mut budget).unwrap();
        let right = leaf(vec![("z".into(), value(project, 2))], &mut budget).unwrap();
        // 定向注入不能在真实内存中分配的极端摘要，验证构造器实际使用 checked 合成。
        let node = Arc::get_mut(&mut left).unwrap();
        match axis {
            0 => node.projection.object_refs = u64::MAX,
            1 => node.projection.encoded_bytes = u64::MAX,
            2 => node.projection.node_visits = u64::MAX,
            3 => node.retained_bytes = u64::MAX,
            _ => unreachable!(),
        }
        let old = Index(Some(right.clone()));
        let before = old.projection_bounds();
        let error = branch(left, right, &mut budget)
            .err()
            .expect("overflow must reject branch");
        assert_eq!(
            error.code,
            crate::ProjectErrorCode::BudgetExceeded,
            "axis {axis}"
        );
        assert_eq!(old.projection_bounds(), before);
        assert_eq!(old.len(), 1);
        assert_actual_projection(&old, project);
    }
}

async fn persist_and_reload_case() {
    let project = project_id();
    let storage = MemoryStorage::default();
    let index = populated(project, 0..65);
    let before = index.projection_bounds();
    let retained = index.retained_root_bytes();
    let (root, objects) = assert_actual_projection(&index, project);
    // 编码尚未持久，重复投影仍须申报完整未来费用。
    assert_eq!(index.projection_bounds(), before);
    assert!(index.0.as_ref().unwrap().stored.get().is_none());
    let (_, repeated) = assert_actual_projection(&index, project);
    assert_eq!(repeated.objects, objects.objects);
    objects
        .persist(&storage, &mut Budget::cold())
        .await
        .unwrap();
    let after = index.projection_bounds();
    assert_eq!(
        (after.object_refs, after.encoded_bytes, after.node_visits),
        (0, 0, 1)
    );
    assert_eq!(index.retained_root_bytes(), retained);
    assert!(retained > 0);
    let (stored_root, none) = assert_actual_projection(&index, project);
    assert_eq!(stored_root.tree, root.tree);
    assert!(none.objects.is_empty());
    let loaded = Index::load(&storage, &root, project, &mut Budget::cold())
        .await
        .unwrap();
    assert_eq!(loaded.projection_bounds(), after);
    assert!(loaded.retained_root_bytes() >= allocation_floor(&loaded));
    assert!(loaded.retained_root_bytes() > 0);
    let expected = index.entries(&mut Budget::cold()).unwrap();
    let actual = loaded.entries(&mut Budget::cold()).unwrap();
    assert_eq!(actual, expected);
    assert_actual_projection(&loaded, project);
}

async fn stale_shared_summary_case() {
    let project = project_id();
    let storage = MemoryStorage::default();
    let old = populated(project, 0..65);
    let mut next = old
        .put("key-0000".into(), value(project, 1000), &mut Budget::cold())
        .unwrap();
    let before = next.projection_bounds();
    let retained = next.retained_root_bytes();
    let (old_root, old_objects) = assert_actual_projection(&old, project);
    let (new_root, before_objects) = assert_actual_projection(&next, project);
    assert_ne!(old_root.tree, new_root.tree);
    old_objects
        .persist(&storage, &mut Budget::cold())
        .await
        .unwrap();
    // 旧根 ACK 确认共享子树，保守摘要不必递归改写；当前新根仍未持久。
    assert!(next.0.as_ref().unwrap().stored.get().is_none());
    let (after_root, after_objects) = assert_actual_projection(&next, project);
    assert_eq!(after_root.tree, new_root.tree);
    assert!(after_objects.index_nodes.len() < before_objects.index_nodes.len());
    assert!(next.projection_bounds().object_refs <= before.object_refs);
    assert!(next.projection_bounds().encoded_bytes <= before.encoded_bytes);
    assert_eq!(next.retained_root_bytes(), retained);
    let (again_old, none) = assert_actual_projection(&old, project);
    assert_eq!(again_old.tree, old_root.tree);
    assert!(none.refs.is_empty());
    assert_eq!(
        old.get("key-0000", &mut Budget::cold()).unwrap(),
        Some(&value(project, 0))
    );
    assert_eq!(
        next.get("key-0000", &mut Budget::cold()).unwrap(),
        Some(&value(project, 1000))
    );
    after_objects
        .persist(&storage, &mut Budget::cold())
        .await
        .unwrap();
    assert_eq!(next.projection_bounds().object_refs, 0);
    next = next.remove("key-0000", &mut Budget::cold()).unwrap();
    assert_actual_projection(&next, project);
    assert_eq!(old.len(), 65);
    assert_eq!(next.len(), 64);
}

async fn stored_children_visit_case() {
    let project = project_id();
    let storage = MemoryStorage::default();
    let index = populated(project, 0..17);
    let Body::Branch(left, right) = &index.0.as_ref().unwrap().body else {
        panic!("17 entries must split the first leaf")
    };
    for child in [left, right] {
        let (_, objects) = assert_actual_projection(&Index(Some(child.clone())), project);
        objects
            .persist(&storage, &mut Budget::cold())
            .await
            .unwrap();
    }
    let (_, objects) = assert_actual_projection(&index, project);
    assert_eq!(objects.index_nodes.len(), 1);
    assert!(index.projection_bounds().node_visits >= 3);
    let mut too_few = Budget::cold()
        .take_allowance(2, 0, 16 << 30, 2 << 30, 0)
        .unwrap();
    let error = index
        .project(project, &mut ObjectBatch::default(), &mut too_few)
        .unwrap_err();
    assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
}

// 两个平台运行同一异步 fixture；MemoryStorage 无文件生成物，也不宣称实际 Web I/O。
macro_rules! async_case {
    ($name:ident, $body:ident) => {
        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        fn $name() {
            pollster::block_on($body());
        }
        #[cfg(target_arch = "wasm32")]
        #[wasm_bindgen_test::wasm_bindgen_test]
        async fn $name() {
            $body().await;
        }
    };
}

async_case!(
    persisted_and_loaded_roots_keep_resident_bytes_with_zero_future_objects,
    persist_and_reload_case
);
async_case!(
    acknowledged_shared_children_can_only_reduce_actual_projection,
    stale_shared_summary_case
);
async_case!(
    stored_child_entries_still_need_real_project_visits,
    stored_children_visit_case
);

#[test]
fn complete_owner_leaf_memberships_match_individual_wire_and_keep_original_visit_budget() {
    let project = project_id();
    let index = populated(project, (0..MAX_ACTIVE_AUTHORS).rev());
    let mut b = Budget::cold();
    let mut objects = ObjectBatch::default();
    let actual = index
        .complete_leaf_memberships(project, &mut objects, &mut b)
        .unwrap();
    assert_eq!(actual.len(), MAX_ACTIVE_AUTHORS);
    assert!(actual.windows(2).all(|pair| pair[0].key < pair[1].key));
    let mut oracle_objects = ObjectBatch::default();
    let mut individual_budget = Budget::cold();
    for (n, proof) in actual.iter().enumerate() {
        let expected = index
            .membership(
                &format!("key-{n:04}"),
                project,
                &mut oracle_objects,
                &mut individual_budget,
            )
            .unwrap();
        assert_eq!(
            serde_json::to_vec(proof).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
    }
    assert_eq!(objects.refs, oracle_objects.refs);
    assert!(index.get("missing-key", &mut b).unwrap().is_none());
    assert!(!actual.iter().any(|proof| proof.key == "missing-key"));
    let mut hot = Budget::hot();
    let original_visits = hot.remaining_allowance().visits;
    assert_eq!(original_visits, 256);
    index
        .complete_leaf_memberships(project, &mut ObjectBatch::default(), &mut hot)
        .unwrap();
    assert!(hot.remaining_allowance().visits < original_visits);
    assert!(hot.remaining_allowance().visits > original_visits - MAX_ACTIVE_AUTHORS as u64);
    let branch = populated(project, 0..MAX_ACTIVE_AUTHORS + 1);
    assert!(
        branch
            .complete_leaf_memberships(project, &mut ObjectBatch::default(), &mut b)
            .is_err()
    );
}
