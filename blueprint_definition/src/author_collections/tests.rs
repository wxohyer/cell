use super::*;
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering},
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

fn validate<K: Ord, V>(root: &PersistentAuthorMap<K, V>) -> usize {
    let Some(n) = root.0.as_deref() else {
        return 0;
    };
    let l = validate(&n.left);
    let r = validate(&n.right);
    assert!(l.abs_diff(r) <= 1);
    assert_eq!(n.height, 1 + l.max(r));
    assert_eq!(n.len, 1 + n.left.len() + n.right.len());
    if let Some((key, _)) = n.left.iter().last() {
        assert!(key < &n.key);
    }
    if let Some((key, _)) = n.right.iter().next() {
        assert!(key > &n.key);
    }
    n.height
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn avl_edits_match_flat_oracle_and_preserve_old_roots() {
    let mut root = PersistentAuthorMap::default();
    let mut oracle = BTreeMap::new();
    let mut state = 0x97531u64;
    for step in 0..2500 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let key = (state >> 32) % 257;
        let old = root.clone();
        let old_values = old.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>();
        if state & 3 == 0 {
            root = root.removed(&key).0;
            oracle.remove(&key);
        } else {
            root = root.inserted(key, step).0;
            oracle.insert(key, step);
        }
        assert_eq!(
            root.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>(),
            oracle.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>()
        );
        assert_eq!(
            old.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>(),
            old_values
        );
        assert_eq!(root.iter().len(), oracle.len());
        validate(&root);
    }
    for key in 0..257 {
        root = root.removed(&key).0;
        validate(&root);
    }
    assert!(root.is_empty());
}
struct Counted(usize, Arc<AtomicUsize>);
impl Clone for Counted {
    fn clone(&self) -> Self {
        self.1.fetch_add(1, Ordering::SeqCst);
        Self(self.0, self.1.clone())
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn path_work_is_bounded_and_untouched_payloads_are_shared() {
    for count in [32, 256, 1024, 4096] {
        let clones = Arc::new(AtomicUsize::new(0));
        let mut root = PersistentAuthorMap::default();
        for key in 0..count {
            root = root.inserted(key, Counted(key, clones.clone())).0;
        }
        let retained = root.clone();
        assert!(retained.shares_root(&root));
        let unchanged = root.get_arc(&0).unwrap().clone();
        let (next, stats) = root.inserted(count / 2, Counted(usize::MAX, clones.clone()));
        assert_eq!(clones.load(Ordering::SeqCst), 0);
        assert!(Arc::ptr_eq(next.get_arc(&0).unwrap(), &unchanged));
        assert_eq!(retained.get(&(count / 2)).unwrap().0, count / 2);
        assert_eq!(next.get(&(count / 2)).unwrap().0, usize::MAX);
        assert_eq!(stats.payload_entries_replaced, 1);
        assert!(stats.branch_nodes_created <= root.height() + 1);
        assert!(stats.max_path <= root.height() + 1);
        assert!(
            root.inserted_arc_checked(count + 1, Arc::new(Counted(0, clones)), 0)
                .is_err()
        );
        assert!(root.shares_root(&retained));
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn ordered_retirement_restore_and_work_budgets_are_exact_and_atomic() {
    let mut root = OrderedAuthorMembers::default();
    for id in [30, 10, 20] {
        root = root
            .append_new(id, Arc::new(id * 2), MemberBudget::UNRESTRICTED)
            .unwrap()
            .0;
    }
    let original = root.clone();
    let (retired, _) = root
        .retire_exact(&10, &20, MemberBudget::UNRESTRICTED)
        .unwrap();
    assert_eq!(retired.status(&10), MemberStatus::Retired { ordinal: 1 });
    assert_eq!(
        retired.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>(),
        [(30, 60), (20, 40)]
    );
    assert!(
        retired
            .append_new(10, Arc::new(20), MemberBudget::UNRESTRICTED)
            .is_err()
    );
    assert!(
        retired
            .restore_exact(&10, 2, Arc::new(20), MemberBudget::UNRESTRICTED)
            .is_err()
    );
    assert!(
        retired
            .restore_exact(&10, 1, Arc::new(21), MemberBudget::UNRESTRICTED)
            .is_err()
    );
    let restored = retired
        .restore_exact(&10, 1, Arc::new(20), MemberBudget::UNRESTRICTED)
        .unwrap()
        .0;
    assert_eq!(
        restored.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>(),
        [(30, 60), (10, 20), (20, 40)]
    );
    assert_eq!(original.get(&10), Some(&20));
    assert_eq!(retired.retired_len(), 1);
    assert_eq!(restored.retired_len(), 0);
    for budget in [
        MemberBudget {
            max_live: 3,
            ..MemberBudget::UNRESTRICTED
        },
        MemberBudget {
            max_ordinal: 3,
            ..MemberBudget::UNRESTRICTED
        },
        MemberBudget {
            max_branch_nodes: 0,
            ..MemberBudget::UNRESTRICTED
        },
    ] {
        assert!(root.append_new(40, Arc::new(80), budget).is_err());
        assert!(root.shares_root(&original));
    }
    assert!(
        root.retire_exact(
            &10,
            &20,
            MemberBudget {
                max_retired: 0,
                ..MemberBudget::UNRESTRICTED
            }
        )
        .is_err()
    );
    assert!(
        root.retire_exact(&10, &21, MemberBudget::UNRESTRICTED)
            .is_err()
    );
    let mut exhausted = root.clone();
    exhausted.next_ordinal = u64::MAX;
    assert!(matches!(
        exhausted.append_new(40, Arc::new(80), MemberBudget::UNRESTRICTED),
        Err(CollectionError::Ordinal)
    ));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn ordered_deterministic_trajectory_matches_live_order_oracle() {
    let mut root = OrderedAuthorMembers::default();
    let mut flat = Vec::<(u32, u32, bool)>::new();
    for id in 0..96 {
        root = root
            .append_new(id, Arc::new(id + 7), MemberBudget::UNRESTRICTED)
            .unwrap()
            .0;
        flat.push((id, id + 7, true));
    }
    let retained = root.clone();
    for step in 0..512 {
        let at = (step * 37 + 11) % flat.len();
        let (id, value, live) = flat[at];
        root = if live {
            root.retire_exact(&id, &value, MemberBudget::UNRESTRICTED)
                .unwrap()
                .0
        } else {
            root.restore_exact(&id, at as u64, Arc::new(value), MemberBudget::UNRESTRICTED)
                .unwrap()
                .0
        };
        flat[at].2 = !live;
        assert_eq!(
            root.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>(),
            flat.iter()
                .filter(|x| x.2)
                .map(|x| (x.0, x.1))
                .collect::<Vec<_>>()
        );
        assert_eq!(root.len() + root.retired_len(), 96);
    }
    assert_eq!(retained.len(), 96);
    assert_eq!(retained.retired_len(), 0);
}

#[test]
fn shallow_allocation_owner_bounds_cover_rotations_and_known_replacements() {
    for (prefix, last, expected) in [
        ([3u16, 2], 1u16, 6usize),
        ([1, 2], 3, 6),
        ([3, 1], 2, 8),
        ([1, 3], 2, 8),
    ] {
        let mut map = PersistentAuthorMap::<u16, u64>::default();
        for key in prefix {
            map = map.inserted(key, key as u64).0;
        }
        let upper = map.insert_value_upper().unwrap();
        let (next, stats) = map.inserted(last, last as u64);
        assert_eq!(stats.branch_nodes_created, expected);
        assert!(upper.branch_allocations >= stats.branch_nodes_created);
        assert_eq!(upper.staged_shallow_bytes, upper.retained_shallow_bytes);
        let allocated = stats.branch_nodes_created as u64
            * arc_shallow_upper::<Node<u16, u64>>().unwrap()
            + arc_shallow_upper::<u64>().unwrap();
        assert!(upper.staged_shallow_bytes >= allocated);
        for key in [1, 2, 3] {
            let replace = next.replace_value_upper(&key).unwrap();
            let (updated, s) = next.inserted(key, 99);
            assert!(replace.branch_allocations >= s.branch_nodes_created);
            assert_eq!(updated.height(), next.height());
        }
        assert_eq!(next.replace_value_upper(&9), Err(CollectionError::Missing));
        let (_, s) = next.inserted(9, 9);
        assert!(next.insert_value_upper().unwrap().branch_allocations >= s.branch_nodes_created);
    }
    let empty = PersistentAuthorMap::<u16, u64>::default();
    assert_eq!(empty.insert_value_upper().unwrap().branch_allocations, 1);
    let one = empty.inserted(1, 1).0;
    assert_eq!(one.insert_value_upper().unwrap().branch_allocations, 2);
    assert_eq!(
        one.remove_upper(&1).unwrap(),
        CollectionAllocationUpper::default()
    );
    assert_eq!(
        empty.insert_values_upper(usize::MAX),
        Err(CollectionError::Budget)
    );
}

#[test]
fn shallow_bounds_dominate_small_permutations_removal_and_same_tree_batches() {
    fn permutations(values: &mut [u16], start: usize, out: &mut Vec<Vec<u16>>) {
        if start == values.len() {
            out.push(values.to_vec());
            return;
        }
        for i in start..values.len() {
            values.swap(i, start);
            permutations(values, start + 1, out);
            values.swap(i, start);
        }
    }
    let mut cases = Vec::new();
    permutations(&mut [1, 2, 3, 4, 5], 0, &mut cases);
    for keys in cases {
        let mut map = PersistentAuthorMap::<u16, u64>::default();
        for key in &keys {
            let upper = map.insert_value_upper().unwrap();
            let (next, s) = map.inserted(*key, *key as u64);
            assert!(upper.branch_allocations >= s.branch_nodes_created);
            map = next;
        }
        for key in &keys {
            let upper = map.remove_upper(key).unwrap();
            let (next, s) = map.removed(key);
            assert!(
                upper.branch_allocations >= s.branch_nodes_created,
                "remove key={key} upper={upper:?} stats={s:?}"
            );
            map = next;
        }
        assert!(map.is_empty());
    }
    for keys in [
        vec![],
        vec![4],
        (0..8).collect::<Vec<u16>>(),
        (0..8).rev().collect(),
        vec![5, 1, 7, 3, 5, 2, 8, 1],
    ] {
        let mut map = PersistentAuthorMap::<u16, u64>::default();
        let upper = map.insert_values_upper(keys.len()).unwrap();
        let mut branches = 0;
        for key in keys {
            let (next, s) = map.inserted(key, key as u64);
            branches += s.branch_nodes_created;
            map = next;
        }
        assert!(upper.branch_allocations >= branches);
    }
}

#[test]
fn ordered_member_shallow_bounds_cover_append_retire_restore_and_replace() {
    let mut members = OrderedAuthorMembers::<u16, u64>::default();
    for key in [4, 2, 7, 1, 6, 3, 8, 5] {
        let upper = members.append_upper().unwrap();
        let (next, s) = members
            .append_new(key, Arc::new(key as u64), MemberBudget::UNRESTRICTED)
            .unwrap();
        assert!(upper.branch_allocations >= s.branch_nodes_created);
        assert_eq!(upper.owned_value_allocations, 2);
        members = next;
    }
    for key in [4, 1, 8, 3] {
        let upper = members.replace_upper(&key).unwrap();
        let old = *members.get(&key).unwrap();
        let (next, s) = members
            .replace_exact(&key, &old, Arc::new(old + 1), MemberBudget::UNRESTRICTED)
            .unwrap();
        assert!(upper.branch_allocations >= s.branch_nodes_created);
        members = next;
        let MemberStatus::Live { ordinal } = members.status(&key) else {
            panic!("live")
        };
        let old = *members.get(&key).unwrap();
        let upper = members.retire_upper(&key).unwrap();
        let (next, s) = members
            .retire_exact(&key, &old, MemberBudget::UNRESTRICTED)
            .unwrap();
        assert!(upper.branch_allocations >= s.branch_nodes_created);
        members = next;
        assert_eq!(members.replace_upper(&key), Err(CollectionError::Retired));
        let upper = members.restore_upper(&key).unwrap();
        let (next, s) = members
            .restore_exact(&key, ordinal, Arc::new(old), MemberBudget::UNRESTRICTED)
            .unwrap();
        assert!(upper.branch_allocations >= s.branch_nodes_created);
        members = next;
    }
    assert_eq!(members.replace_upper(&99), Err(CollectionError::Missing));
}

#[test]
fn removal_upper_covers_deep_successor_and_cascading_rebalances() {
    for insertion in [
        vec![20u16, 10, 40, 5, 15, 30, 50, 25, 35, 23, 27, 24],
        (0..96).collect(),
        (0..96).rev().collect(),
    ] {
        let mut map = PersistentAuthorMap::<u16, u64>::default();
        for key in insertion {
            map = map.inserted(key, key as u64).0;
        }
        let mut keys: Vec<_> = map.iter().map(|(k, _)| *k).collect();
        keys.sort_by_key(|k| (*k % 3, *k));
        for key in keys {
            let upper = map.remove_upper(&key).unwrap();
            let (next, stats) = map.removed(&key);
            assert!(upper.branch_allocations >= stats.branch_nodes_created);
            let allocated =
                stats.branch_nodes_created as u64 * arc_shallow_upper::<Node<u16, u64>>().unwrap();
            assert!(upper.staged_shallow_bytes >= allocated);
            map = next;
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn changed_keys_skip_shared_subtrees_across_rotations() {
    static COMPARISONS: AtomicUsize = AtomicUsize::new(0);
    #[derive(Clone, Eq, PartialEq)]
    struct Key(u32);
    impl Ord for Key {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            COMPARISONS.fetch_add(1, Ordering::Relaxed);
            self.0.cmp(&other.0)
        }
    }
    impl PartialOrd for Key {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }
    let mut before = PersistentAuthorMap::default();
    for i in 0..4096 {
        before = before.inserted(Key(i), i).0;
    }
    let mut after = before.removed(&Key(2047)).0;
    // Equal payload in a fresh allocation is still a candidate for the caller.
    after = after.inserted(Key(50), 50).0;
    after = after.inserted(Key(4096), 4096).0;
    after = after.inserted(Key(4097), 4097).0;
    COMPARISONS.store(0, Ordering::Relaxed);
    before.visit_changed_keys(&before, |_| panic!("shared root"));
    assert_eq!(COMPARISONS.load(Ordering::Relaxed), 0);
    for (a, b) in [(&before, &after), (&after, &before)] {
        let mut seen = Vec::new();
        a.visit_changed_keys(b, |key| seen.push(key.0));
        seen.sort_unstable();
        assert_eq!(seen, [50, 2047, 4096, 4097]);
        assert!(COMPARISONS.swap(0, Ordering::Relaxed) < 2048);
    }
}
