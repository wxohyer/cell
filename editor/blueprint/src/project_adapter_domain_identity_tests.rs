//! Use the existing real Native allocator observer. The production adapter and
//! owned SemanticName are measured directly, with no mock identity provider.
use super::*;
use crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_allocated_bytes;
use std::hint::black_box;

#[test]
fn blueprint_borrowed_domain_matches_owned_identity_without_allocating() {
    let adapter = BlueprintProjectAdapter::new();
    let adapter: &dyn ProjectDomainAdapter = &adapter;
    let (first, first_allocations, first_bytes) =
        measured_allocated_bytes(|| black_box(adapter).borrowed_domain());
    assert_eq!((first_allocations, first_bytes), (0, 0));
    let owned = adapter.domain();
    assert_eq!(first, Some(owned.as_str()));
    let calls = 128;
    let (last, allocations, bytes) = measured_allocated_bytes(|| {
        let mut last = None;
        for _ in 0..calls {
            last = black_box(adapter).borrowed_domain();
            black_box(last);
        }
        last
    });
    assert_eq!(last, Some(owned.as_str()));
    assert_eq!((allocations, bytes), (0, 0));
    println!(
        "BORROWED_DOMAIN_ALLOC first_calls=1 first_allocations={first_allocations} first_bytes={first_bytes} repeated_calls={calls} repeated_allocations={allocations} repeated_bytes={bytes}"
    );
}

#[test]
fn blueprint_owned_domain_control_observes_real_string_allocation() {
    let adapter = BlueprintProjectAdapter::new();
    let adapter: &dyn ProjectDomainAdapter = &adapter;
    // Retain the actual returned String after the measured window. No Vec or
    // fixture setup runs inside the window and can masquerade as this allocation.
    let (owned, allocations, bytes) = measured_allocated_bytes(|| black_box(adapter).domain());
    assert!(allocations > 0);
    assert!(bytes >= owned.as_str().len());
    assert_eq!(adapter.borrowed_domain(), Some(owned.as_str()));
    println!(
        "OWNED_DOMAIN_ALLOC calls=1 allocations={allocations} bytes={bytes} identity_bytes={}",
        owned.as_str().len()
    );
}
