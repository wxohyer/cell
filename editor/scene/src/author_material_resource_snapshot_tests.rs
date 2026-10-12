use super::*;

#[test]
fn descriptor_admission_preserves_remaining_limit_and_context_cap() {
    let mut budget = HeaderBudget(12, 8);
    budget.charge(8).unwrap();
    assert_eq!(budget.limit(&OperationContext::default()).unwrap(), 4);
    assert_eq!(
        budget
            .limit(&OperationContext::default().with_budget(2))
            .unwrap(),
        2
    );
    assert_eq!(budget.charge(5).unwrap_err().code(), Code::BudgetExceeded);
    assert_eq!(budget.0, 4);
    budget.charge(4).unwrap();
    assert_eq!(
        budget
            .limit(&OperationContext::default())
            .unwrap_err()
            .code(),
        Code::BudgetExceeded
    );
}

#[test]
fn metadata_counting_is_bounded_and_allocates_no_serialized_body() {
    let mut size = MetadataSize { bytes: 0, limit: 4 };
    assert!(serde_json::to_writer(&mut size, &"metadata larger than four bytes").is_err());
    assert!(size.bytes <= 4);
    let mut size = MetadataSize {
        bytes: 0,
        limit: 1024,
    };
    serde_json::to_writer(&mut size, &"abc").unwrap();
    assert_eq!(size.bytes, 5);
}
