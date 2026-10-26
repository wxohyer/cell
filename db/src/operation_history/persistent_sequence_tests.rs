use super::*;

fn entry(value: usize, charge: usize) -> Arc<Entry<usize>> {
    Arc::new(Entry {
        operation: value,
        charge,
    })
}
fn verify(root: &Node<usize>) -> (u32, u128, u128) {
    match root {
        Node::Leaf(entry) => (1, 1, entry.charge as u128),
        Node::Branch {
            left,
            right,
            height,
            count,
            charge,
        } => {
            let (lh, lc, lb) = verify(left);
            let (rh, rc, rb) = verify(right);
            assert!(lh.abs_diff(rh) <= 1, "AVL imbalance {lh}/{rh}");
            assert_eq!(*height, 1 + lh.max(rh));
            assert_eq!(*count, lc + rc);
            assert_eq!(*charge, lb + rb);
            (*height, *count, *charge)
        }
    }
}
#[test]
fn persistent_endpoints_copy_only_logarithmic_paths_and_preserve_old_roots() {
    let mut sequence = Sequence::default();
    for value in 0..2048 {
        let height = sequence.root.as_ref().map_or(0, |root| root.height());
        ALLOCATIONS.with(|count| count.set(0));
        sequence = sequence.push_back(entry(value, 7));
        ALLOCATIONS.with(|count| assert!(count.get() <= 16 * (height as usize + 1)));
        verify(sequence.root.as_deref().unwrap());
    }
    ALLOCATIONS.with(|count| count.set(0));
    let retained = sequence.clone();
    ALLOCATIONS.with(|count| assert_eq!(count.get(), 0));
    let (mut front, mut back) = (0, 2048);
    while front < back {
        let height = sequence.root.as_ref().unwrap().height();
        ALLOCATIONS.with(|count| count.set(0));
        let (next, removed) = if (front + back) % 2 == 0 {
            let result = sequence.pop_front().unwrap();
            assert_eq!(result.1.operation, front);
            front += 1;
            result
        } else {
            back -= 1;
            let result = sequence.pop_back().unwrap();
            assert_eq!(result.1.operation, back);
            result
        };
        assert_eq!(removed.charge, 7);
        ALLOCATIONS.with(|count| assert!(count.get() <= 16 * (height as usize + 1)));
        sequence = next;
        if let Some(root) = &sequence.root {
            verify(root);
        }
    }
    assert!(sequence.is_empty());
    assert_eq!(
        retained.iter().copied().collect::<Vec<_>>(),
        (0..2048).collect::<Vec<_>>()
    );
}
#[test]
fn exact_size_mixed_double_ended_iteration_and_bulk_legacy_order() {
    let sequence = Sequence::from_entries((0..37).map(|value| entry(value, value)).collect());
    verify(sequence.root.as_deref().unwrap());
    let mut expected: std::collections::VecDeque<_> = (0..37).collect();
    let mut actual = sequence.iter();
    for step in 0..37 {
        assert_eq!(actual.len(), expected.len());
        assert_eq!(actual.size_hint(), (expected.len(), Some(expected.len())));
        if step % 3 == 0 {
            assert_eq!(actual.next_back().copied(), expected.pop_back());
        } else {
            assert_eq!(actual.next().copied(), expected.pop_front());
        }
    }
    assert_eq!(actual.next(), None);
    assert_eq!(actual.next_back(), None);
    assert_eq!(actual.next(), None);
    assert_eq!(actual.len(), 0);
    for index in 0..37 {
        assert_eq!(sequence.get(index), Some(&index));
    }
    assert_eq!(sequence.get(37), None);
}
#[test]
fn cached_charge_is_wide_before_admission_or_trim() {
    let sequence = Sequence::from_entries(vec![entry(0, usize::MAX), entry(1, usize::MAX)]);
    assert_eq!(sequence.count(), 2);
    assert_eq!(sequence.charge(), 2 * usize::MAX as u128);
    verify(sequence.root.as_deref().unwrap());
}
