//! Native 分配回归：不变的巨大 Host 树不应成为 Diff 的拥有值。
#![cfg(not(target_arch = "wasm32"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;

use cell_id::CellId;
use cell_semantics::{
    SemanticChange, SemanticDiff, SemanticName, SemanticNode, SemanticPath, SemanticProperty,
    SemanticRef, SemanticSnapshot, SemanticState, SemanticValue, diff_complete_snapshots,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Allocations {
    calls: usize,
    bytes: usize,
}
thread_local! {
    // 只记录当前测试线程的测量窗口；其它 harness 线程不计入结果。
    static ALLOCATIONS: Cell<Option<Allocations>> = const { Cell::new(None) };
}
struct MeasuredAllocator;
fn allocated(bytes: usize) {
    let _ = ALLOCATIONS.try_with(|slot| {
        if let Some(mut counts) = slot.get() {
            counts.calls += 1;
            counts.bytes += bytes;
            slot.set(Some(counts));
        }
    });
}
unsafe impl GlobalAlloc for MeasuredAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        allocated(layout.size());
        pointer
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        allocated(layout.size());
        pointer
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let pointer = unsafe { System.realloc(pointer, layout, size) };
        allocated(size);
        pointer
    }
}
#[global_allocator]
static ALLOCATOR: MeasuredAllocator = MeasuredAllocator;

fn measure(run: impl FnOnce() -> SemanticDiff) -> (SemanticDiff, Allocations) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            ALLOCATIONS.with(|slot| slot.set(None));
        }
    }
    ALLOCATIONS.with(|slot| assert!(slot.replace(Some(Allocations::default())).is_none()));
    let reset = Reset;
    let diff = run();
    let counts = ALLOCATIONS.with(|slot| slot.get().unwrap());
    drop(reset);
    (diff, counts)
}
fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn fixture(description_bytes: usize) -> SemanticSnapshot {
    let reference = SemanticRef::document_path(
        name("test.node"),
        CellId::from_bytes([7; 16]).unwrap(),
        SemanticPath::new("graph/main/node/1").unwrap(),
    );
    let host = SemanticValue::List(
        (0..16)
            .map(|_| {
                SemanticValue::Object(BTreeMap::from([(
                    name("host.description"),
                    SemanticValue::Text("x".repeat(description_bytes)),
                )]))
            })
            .collect(),
    );
    let property = |value| SemanticProperty {
        value,
        mutable: true,
        sensitive: false,
    };
    let mut snapshot = SemanticSnapshot::new(name("test.domain"), 0);
    snapshot.nodes.push(SemanticNode {
        reference,
        kind: name("test.kind"),
        label: "unchanged host inventory".into(),
        description: None,
        state: SemanticState::default(),
        properties: BTreeMap::from([
            (name("behavior.host_operations"), property(host)),
            (name("test.counter"), property(SemanticValue::Integer(1))),
        ]),
        relations: vec![],
        affordances: vec![],
        origin: None,
    });
    snapshot
}
fn set_counter(snapshot: &mut SemanticSnapshot, value: i64) {
    snapshot.nodes[0]
        .properties
        .get_mut(&name("test.counter"))
        .unwrap()
        .value = SemanticValue::Integer(value);
}

#[test]
fn unchanged_large_host_values_do_not_increase_diff_allocations() {
    // 所有 fixture、输入快照 clone 和独立预期均在测量窗口外完成。
    let small = fixture(1);
    let large = fixture(64 * 1024); // 1 MiB 的不变嵌套 Text 正文。
    let mut small_after = small.clone();
    let mut large_after = large.clone();
    set_counter(&mut small_after, 2);
    set_counter(&mut large_after, 2);
    let expected = SemanticDiff {
        changes: vec![SemanticChange::PropertyChanged {
            target: small.nodes[0].reference.clone(),
            property: name("test.counter"),
            before: Some(SemanticValue::Integer(1)),
            after: Some(SemanticValue::Integer(2)),
        }],
    };
    for (small_after, large_after, expected) in [
        (&small, &large, SemanticDiff::default()),
        (&small_after, &large_after, expected),
    ] {
        let (small_diff, small_allocations) =
            measure(|| diff_complete_snapshots(&small, small_after).unwrap());
        let (large_diff, large_allocations) =
            measure(|| diff_complete_snapshots(&large, large_after).unwrap());
        assert_eq!(small_diff, expected);
        assert_eq!(large_diff, expected);
        assert_eq!(
            large_allocations, small_allocations,
            "不变 Host 树的体积不能增加 Diff 分配：{small_allocations:?} -> {large_allocations:?}"
        );
    }

    // 正控：确实改变巨大值时，Diff 必须拥有完整前后值，不能借优化漏字段。
    let key = name("behavior.host_operations");
    let mut changed = large.clone();
    let SemanticValue::List(operations) =
        &mut changed.nodes[0].properties.get_mut(&key).unwrap().value
    else {
        unreachable!()
    };
    let SemanticValue::Object(operation) = &mut operations[0] else {
        unreachable!()
    };
    let SemanticValue::Text(description) = operation.get_mut(&name("host.description")).unwrap()
    else {
        unreachable!()
    };
    description.push('!');
    let expected = SemanticDiff {
        changes: vec![SemanticChange::PropertyChanged {
            target: large.nodes[0].reference.clone(),
            property: key.clone(),
            before: Some(large.nodes[0].properties[&key].value.clone()),
            after: Some(changed.nodes[0].properties[&key].value.clone()),
        }],
    };
    let (actual, allocations) = measure(|| diff_complete_snapshots(&large, &changed).unwrap());
    assert_eq!(actual, expected);
    assert!(allocations.bytes >= 2 * 1024 * 1024);
    let reverse = diff_complete_snapshots(&changed, &large).unwrap();
    for (mut projected, diff, expected) in [
        (large.clone(), actual, &changed),
        (changed.clone(), reverse, &large),
    ] {
        for change in diff.changes {
            let SemanticChange::PropertyChanged {
                target,
                property,
                before,
                after,
            } = change
            else {
                panic!("改变一个属性不得扩大成整行替换")
            };
            let node = projected
                .nodes
                .iter_mut()
                .find(|n| n.reference == target)
                .unwrap();
            let current = node.properties.get_mut(&property).unwrap();
            assert_eq!(Some(&current.value), before.as_ref());
            current.value = after.unwrap();
        }
        assert_eq!(&projected, expected);
    }
}

#[test]
fn borrowed_comparison_preserves_semantic_value_partial_eq() {
    let mut before = fixture(1);
    let key = name("test.counter");
    before.nodes[0].properties.get_mut(&key).unwrap().value = SemanticValue::Number(0.0);
    let mut after = before.clone();
    after.nodes[0].properties.get_mut(&key).unwrap().value = SemanticValue::Number(-0.0);
    assert!(
        diff_complete_snapshots(&before, &after)
            .unwrap()
            .changes
            .is_empty()
    );

    before.nodes[0].properties.get_mut(&key).unwrap().value = SemanticValue::Number(f64::NAN);
    let after = before.clone();
    let diff = diff_complete_snapshots(&before, &after).unwrap();
    assert!(
        matches!(diff.changes.as_slice(), [SemanticChange::PropertyChanged {
        property, before: Some(SemanticValue::Number(a)), after: Some(SemanticValue::Number(b)), ..
    }] if property == &key && a.is_nan() && b.is_nan())
    );
}
