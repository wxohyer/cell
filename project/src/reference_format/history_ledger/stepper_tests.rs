//! 独立闭包计数 oracle；合成 digest/length 不代表真实 CAS 或领域准入证据。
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
fn expected_bytes(objects: &[&ObjectRef]) -> u128 {
    let mut unique = BTreeSet::new();
    objects
        .iter()
        .filter(|r| unique.insert((r.role, r.digest)))
        .map(|r| r.length as u128)
        .sum()
}
fn monotonic(before: BudgetAllowance, after: BudgetAllowance) {
    assert!(after.visits <= before.visits);
    assert!(after.logical_io <= before.logical_io);
    assert!(after.work <= before.work);
    assert!(after.stage <= before.stage);
    assert!(after.resident <= before.resident);
}
fn finish(
    mut stepper: HistoryLedgerStepper,
    b: &mut Budget,
    original: &HistoryLedger,
    original_bytes: u128,
) -> HistoryLedger {
    assert!(stepper.result().is_err());
    let mut more = 0;
    loop {
        let before = b.remaining_allowance();
        let step = stepper.step(b).unwrap();
        monotonic(before, b.remaining_allowance());
        assert_eq!(original.logical_bytes(), original_bytes);
        if step == ProjectionStep::Ready {
            break;
        }
        more += 1;
        assert!(more < 1000);
        assert!(stepper.result().is_err());
    }
    assert!(more > 1, "fixture must exercise actual continuation");
    stepper.result().unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn stepper_diamond_full_shallow_duplicates_and_baseline_changes_have_exact_union() {
    let project = SequenceIdGenerator::new(0x721100).generate();
    let raw_a = reference(project, Role::RawBody, "raw-a", 19);
    let raw_b = reference(project, Role::RawBody, "raw-b", 23);
    let shared = reference(project, Role::Image, "shared", 17);
    let left = reference(project, Role::HistoryNode, "left", 11);
    let right = reference(project, Role::HistoryNode, "right", 13);
    let root = reference(project, Role::HistoryRoot, "root", 100);
    let facts = vec![
        Fact::object(raw_a.clone(), vec![]),
        Fact::object(raw_b.clone(), vec![]),
        Fact::object(
            shared.clone(),
            vec![Edge::object(&raw_a), Edge::object(&raw_b)],
        ),
        Fact::object(
            left.clone(),
            vec![
                Edge::shallow(&shared),
                Edge::object(&shared),
                Edge::object(&shared),
            ],
        ),
        Fact::object(
            right.clone(),
            vec![Edge::object(&shared), Edge::shallow(&shared)],
        ),
        Fact::object(
            root.clone(),
            vec![
                Edge::object(&left),
                Edge::object(&right),
                Edge::object(&left),
            ],
        ),
    ];
    let source = HistoryLedger::default();
    let mut b = Budget::cold();
    let first = HistoryLedgerStepper::new(
        &source,
        project,
        facts,
        root.clone(),
        &[raw_a.clone()],
        &mut b,
    )
    .unwrap();
    let a = finish(first, &mut b, &source, 0);
    assert_eq!(
        a.logical_bytes(),
        expected_bytes(&[&root, &left, &right, &shared, &raw_b])
    );
    let next =
        HistoryLedgerStepper::new(&a, project, vec![], root.clone(), &[raw_b.clone()], &mut b)
            .unwrap();
    let changed = finish(next, &mut b, &a, a.logical_bytes());
    assert_eq!(
        changed.logical_bytes(),
        expected_bytes(&[&root, &left, &right, &shared, &raw_a])
    );
    let next = HistoryLedgerStepper::new(&changed, project, vec![], root, &[], &mut b).unwrap();
    let all = finish(next, &mut b, &changed, changed.logical_bytes());
    assert_eq!(all.logical_bytes(), 100 + 11 + 13 + 17 + 19 + 23);
    assert_eq!(source.logical_bytes(), 0);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn stepper_image_rebind_with_two_parents_keeps_only_new_representation_closure() {
    let mut ids = SequenceIdGenerator::new(0x721200);
    let project = ids.generate();
    let owner = ids.generate();
    let image = ids.generate();
    let raw = reference(project, Role::RawBody, "shared-raw", 19);
    let old_delta = reference(project, Role::Delta, "old-delta", 23);
    let new_delta = reference(project, Role::Delta, "new-delta", 31);
    let old = reference(project, Role::Image, "old-representation", 17);
    let new = reference(project, Role::Image, "new-representation", 29);
    let left = reference(project, Role::HistoryNode, "left-parent", 11);
    let right = reference(project, Role::HistoryNode, "right-parent", 13);
    let root = reference(project, Role::HistoryRoot, "rebind-root", 100);
    let facts = vec![
        Fact::object(raw.clone(), vec![]),
        Fact::object(old_delta.clone(), vec![]),
        Fact::object(
            old.clone(),
            vec![Edge::object(&raw), Edge::object(&old_delta)],
        ),
        Fact::image(owner, image, &old),
        Fact::object(left.clone(), vec![Edge::image(owner, image)]),
        Fact::object(right.clone(), vec![Edge::image(owner, image)]),
        Fact::object(
            root.clone(),
            vec![Edge::object(&left), Edge::object(&right)],
        ),
    ];
    let source = HistoryLedger::default();
    let mut b = Budget::cold();
    let first =
        HistoryLedgerStepper::new(&source, project, facts, root.clone(), &[], &mut b).unwrap();
    let original = finish(first, &mut b, &source, 0);
    let before = expected_bytes(&[&root, &left, &right, &old, &raw, &old_delta]);
    assert_eq!(original.logical_bytes(), before);
    let facts = vec![
        Fact::object(new_delta.clone(), vec![]),
        Fact::object(
            new.clone(),
            vec![Edge::object(&raw), Edge::object(&new_delta)],
        ),
        Fact::image(owner, image, &new),
    ];
    let update =
        HistoryLedgerStepper::new(&original, project, facts, root.clone(), &[], &mut b).unwrap();
    let updated = finish(update, &mut b, &original, before);
    assert_eq!(
        updated.logical_bytes(),
        expected_bytes(&[&root, &left, &right, &new, &raw, &new_delta])
    );
    assert_eq!(original.logical_bytes(), before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn stepper_missing_descendant_and_exhaustion_latch_without_budget_refresh_or_result() {
    for exhaust in [false, true] {
        let project = SequenceIdGenerator::new(0x721300).generate();
        let raw = reference(project, Role::RawBody, "missing-or-budget-raw", 37);
        let child = reference(project, Role::Image, "child", 41);
        let root = reference(project, Role::HistoryRoot, "failure-root", 43);
        let mut facts = vec![
            Fact::object(child.clone(), vec![Edge::object(&raw)]),
            Fact::object(root.clone(), vec![Edge::object(&child)]),
        ];
        if exhaust {
            facts.push(Fact::object(raw, vec![]));
        }
        let source = HistoryLedger::default();
        let mut b = Budget::cold();
        let mut task =
            HistoryLedgerStepper::new(&source, project, facts, root, &[], &mut b).unwrap();
        assert_eq!(task.step(&mut b).unwrap(), ProjectionStep::More);
        if exhaust {
            let remaining = b.remaining_allowance();
            b.take_allowance(remaining.visits, 0, 0, 0, 0).unwrap();
        }
        let failure = loop {
            let before = b.remaining_allowance();
            let result = task.step(&mut b);
            monotonic(before, b.remaining_allowance());
            match result {
                Err(error) => break error,
                Ok(ProjectionStep::More) => {}
                Ok(ProjectionStep::Ready) => panic!("invalid closure became ready"),
            }
        };
        assert_eq!(failure.code, ProjectErrorCode::BudgetExceeded);
        let failed_budget = b.remaining_allowance();
        for _ in 0..3 {
            let again = task.step(&mut b).unwrap_err();
            assert_eq!(again.code, failure.code);
            assert_eq!(again.message, failure.message);
            assert_eq!(b.remaining_allowance(), failed_budget);
            assert!(task.result().is_err());
            assert_eq!(source.logical_bytes(), 0);
        }
    }
}
