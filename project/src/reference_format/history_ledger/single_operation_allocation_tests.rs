//! Observe the production container used by from_domain_delta with its real element type.
use super::allocation_tests::measured;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::{hint::black_box, mem::size_of};

#[test]
fn single_operation_container_reduces_real_allocation_with_identical_payload_and_charge() {
    let mut ids = SequenceIdGenerator::new(0x5c002);
    let id = ids.generate();
    let asset = ids.generate();
    let operation = crate::ProjectResourceOperation::ApplyDomainDelta {
        asset,
        schema: "test.working.v1".into(),
        before: crate::session_recovery::RecoveryCopyMeta {
            domain: "test.domain".into(),
            revision: 3,
            dirty: false,
        },
        after: crate::session_recovery::RecoveryCopyMeta {
            domain: "test.domain".into(),
            revision: 4,
            dirty: true,
        },
        delta: serde_json::json!({"number": -0.0, "text": "\n界"}),
        reversed: false,
    };
    let legacy_operation = operation.clone();
    let label = "single operation allocation".to_owned();
    let legacy_label = label.clone();

    // Inputs are owned before observation. Both real containers remain live;
    // only the removed empty-Vec growth pattern is reproduced as the control.
    let (compact, calls, bytes) = measured(|| {
        db::ChangeSet::from_operation(black_box(id), black_box(label), black_box(operation))
    });
    let (legacy, legacy_calls, legacy_bytes) = measured(|| {
        let mut change = db::ChangeSet::new(black_box(id), black_box(legacy_label));
        change.push(black_box(legacy_operation));
        change
    });
    black_box((&compact, &legacy));

    let operation_bytes = size_of::<crate::ProjectResourceOperation>();
    assert!(operation_bytes > 0 && operation_bytes <= 1024);
    assert_eq!(calls, 1);
    assert_eq!(legacy_calls, 1);
    assert_eq!(bytes, operation_bytes);
    assert_eq!(legacy_bytes, 4 * operation_bytes);
    assert_eq!(legacy_bytes - bytes, 3 * operation_bytes);
    assert_eq!(compact.id, legacy.id);
    assert_eq!(compact.label, legacy.label);
    assert_eq!(
        serde_json::to_vec(compact.operations()).unwrap(),
        serde_json::to_vec(legacy.operations()).unwrap()
    );
    type Operations = db::ChangeSet<crate::ProjectResourceOperation>;
    let charge = |change: &Operations| {
        <Operations as db::ReversibleOperation<crate::ProjectResourceState>>::estimated_bytes(
            change,
        )
    };
    assert_eq!(charge(&compact), charge(&legacy));
    println!(
        "COLD_SINGLE_OPERATION_ALLOCATION current_calls={calls} current_bytes={bytes} legacy_calls={legacy_calls} legacy_bytes={legacy_bytes} operation_bytes={operation_bytes}"
    );
}
