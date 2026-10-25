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
