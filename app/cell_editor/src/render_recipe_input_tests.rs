//! ReadBudget unit regression.
use super::*;

#[test]
fn fixed_read_caps_never_borrow_trace_limits() {
    let context = OperationContext::default().with_budget(4096);
    let limits = ReadBudget::new(&context).limits();
    assert_eq!(limits.max_descriptor_bytes, 4096);
    assert_eq!(limits.max_resource_bytes, 4096);
}
