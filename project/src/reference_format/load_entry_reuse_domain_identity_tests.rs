//! Identity and budget boundaries only. The real Blueprint accessor allocation
//! is observed separately with the existing Native allocator meter.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct Legacy {
    changed_field: AtomicUsize,
    descriptor_enabled: AtomicBool,
    trace: AtomicUsize,
    owned_calls: AtomicUsize,
}
impl Legacy {
    fn new() -> Self {
        Self {
            changed_field: AtomicUsize::new(0),
            descriptor_enabled: AtomicBool::new(true),
            trace: AtomicUsize::new(0),
            owned_calls: AtomicUsize::new(0),
        }
    }
    fn mark(&self, event: usize) {
        let previous = self.trace.load(Ordering::Relaxed);
        self.trace.store(previous * 10 + event, Ordering::Relaxed);
    }
    fn name(&self) -> &'static str {
        if self.changed_field.load(Ordering::Relaxed) == 1 {
            "qa.current_domain_changed"
        } else {
            "qa.current_domain"
        }
    }
}
impl ProjectDomainAdapter for Legacy {
    // Deliberately inherits the actual trait default borrowed_domain() = None.
    fn domain(&self) -> cell_semantics::SemanticName {
        self.mark(3);
        self.owned_calls.fetch_add(1, Ordering::Relaxed);
        self.name().parse().unwrap()
    }
    fn persistence_descriptor(&self) -> Option<crate::ProjectDomainPersistenceDescriptor> {
        self.mark(1);
        if !self.descriptor_enabled.load(Ordering::Relaxed) {
            return None;
        }
        let field = self.changed_field.load(Ordering::Relaxed);
        Some(crate::ProjectDomainPersistenceDescriptor {
            canonical_codec: if field == 2 {
                "qa.changed_codec"
            } else {
                "qa.codec"
            },
            canonical_version: if field == 3 { 2 } else { 1 },
            working_schema: if field == 4 {
                "qa.changed_working"
            } else {
                "qa.working"
            },
            delta_version: if field == 5 { 2 } else { 1 },
            operations: &["qa.edit"],
            max_body_bytes: 4096,
            max_delta_bytes: 2048,
            max_paired_diff_bytes: 4096,
        })
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        false
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>> {
        Err(invalid("identity probe is not an author fixture"))
    }
    fn validate_document(&self, _: &[u8]) -> Result<()> {
        Err(invalid("identity probe is not an author fixture"))
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult> {
        Err(invalid("identity probe is not an author fixture"))
    }
}

struct Borrowing<'a> {
    inner: &'a Legacy,
    offers_borrow: bool,
}
impl ProjectDomainAdapter for Borrowing<'_> {
    fn domain(&self) -> cell_semantics::SemanticName {
        self.inner.domain()
    }
    fn borrowed_domain(&self) -> Option<&str> {
        self.inner.mark(2);
        self.offers_borrow.then(|| self.inner.name())
    }
    fn persistence_descriptor(&self) -> Option<crate::ProjectDomainPersistenceDescriptor> {
        self.inner.persistence_descriptor()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        false
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>> {
        self.inner.create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<()> {
        self.inner.validate_document(bytes)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult> {
        self.inner.apply_action(asset, bytes, revision, request)
    }
}

fn expected() -> CodecIdentity {
    CodecIdentity {
        domain: "qa.current_domain".into(),
        canonical_codec: "qa.codec".into(),
        canonical_version: 1,
        working_schema: "qa.working".into(),
        delta_version: 1,
    }
}
fn original_fee(expected: &CodecIdentity) -> u64 {
    // Original current_codec identity bound plus the unchanged metadata header.
    (2 * expected.domain.len() + size_of::<cell_semantics::SemanticName>() + 128) as u64
}
fn axes(b: &Budget) -> [u64; 3] {
    let remaining = b.remaining_allowance();
    [remaining.work, remaining.stage, remaining.resident]
}

#[test]
fn borrowed_domain_identity_rechecks_current_name_and_all_codec_fields() {
    let inner = Legacy::new();
    let adapter = Borrowing {
        inner: &inner,
        offers_borrow: true,
    };
    let expected = expected();
    let fee = original_fee(&expected);
    let mut budget = Budget::cold();
    assert!(current_codec(&adapter, &expected, &mut budget).unwrap());
    assert_eq!(inner.trace.swap(0, Ordering::Relaxed), 12);
    // The same adapter and the same expected identity are reused. Each current
    // identity axis changes independently after a successful comparison.
    for field in 1..=5 {
        inner.changed_field.store(field, Ordering::Relaxed);
        let before = axes(&budget);
        assert!(
            !current_codec(&adapter, &expected, &mut budget).unwrap(),
            "field {field}"
        );
        let after = axes(&budget);
        assert_eq!(after, [before[0] - fee, before[1] - fee, before[2]]);
        assert_eq!(inner.trace.swap(0, Ordering::Relaxed), 12);
        assert_eq!(inner.owned_calls.load(Ordering::Relaxed), 0);
        inner.changed_field.store(0, Ordering::Relaxed);
        assert!(current_codec(&adapter, &expected, &mut budget).unwrap());
        assert_eq!(inner.trace.swap(0, Ordering::Relaxed), 12);
    }
    // A currently absent descriptor remains the first gate, before any fee or
    // either identity accessor, even after this adapter previously matched.
    inner.descriptor_enabled.store(false, Ordering::Relaxed);
    let before = budget.remaining_allowance();
    assert!(!current_codec(&adapter, &expected, &mut budget).unwrap());
    assert_eq!(inner.trace.load(Ordering::Relaxed), 1);
    assert_eq!(budget.remaining_allowance(), before);
    assert_eq!(inner.owned_calls.load(Ordering::Relaxed), 0);
}

#[test]
fn domain_identity_fallback_preserves_owned_allocation_and_original_fees() {
    let expected = expected();
    let fee = original_fee(&expected);
    let legacy = Legacy::new();
    assert_eq!(legacy.borrowed_domain(), None);
    let mut owner = Budget::cold();
    let mut budget = owner
        .take_allowance(7, 11, fee * 2, fee * 2, fee * 2)
        .unwrap();
    for calls in 1..=2 {
        assert!(current_codec(&legacy, &expected, &mut budget).unwrap());
        assert_eq!(legacy.trace.swap(0, Ordering::Relaxed), 13);
        assert_eq!(legacy.owned_calls.load(Ordering::Relaxed), calls);
        assert_eq!(axes(&budget), [fee * (2 - calls as u64); 3]);
        let remaining = budget.remaining_allowance();
        assert_eq!((remaining.visits, remaining.logical_io), (7, 11));
    }
    let inner = Legacy::new();
    let adapter = Borrowing {
        inner: &inner,
        offers_borrow: false,
    };
    let mut owner = Budget::cold();
    let mut budget = owner.take_allowance(7, 11, fee, fee, fee).unwrap();
    assert!(current_codec(&adapter, &expected, &mut budget).unwrap());
    assert_eq!(inner.trace.load(Ordering::Relaxed), 123);
    assert_eq!(inner.owned_calls.load(Ordering::Relaxed), 1);
    assert_eq!(axes(&budget), [0; 3]);

    let inner = Legacy::new();
    let adapter = Borrowing {
        inner: &inner,
        offers_borrow: true,
    };
    let mut owner = Budget::cold();
    let mut budget = owner.take_allowance(7, 11, fee * 2, fee * 2, 0).unwrap();
    for calls in 1..=2 {
        assert!(current_codec(&adapter, &expected, &mut budget).unwrap());
        assert_eq!(inner.trace.swap(0, Ordering::Relaxed), 12);
        assert_eq!(inner.owned_calls.load(Ordering::Relaxed), 0);
        let remaining = fee * (2 - calls);
        assert_eq!(axes(&budget), [remaining, remaining, 0]);
    }
}

#[test]
fn domain_identity_budget_rejection_precedes_owned_allocation() {
    let expected = expected();
    let fee = original_fee(&expected);
    for offers_borrow in [false, true] {
        let charged_axes = if offers_borrow { 2 } else { 3 };
        for axis in 0..charged_axes {
            let inner = Legacy::new();
            let adapter = Borrowing {
                inner: &inner,
                offers_borrow,
            };
            let mut allowed = [fee; 3];
            allowed[axis] -= 1;
            if offers_borrow {
                allowed[2] = 0;
            }
            let mut owner = Budget::cold();
            let mut budget = owner
                .take_allowance(7, 11, allowed[0], allowed[1], allowed[2])
                .unwrap();
            let error = current_codec(&adapter, &expected, &mut budget).unwrap_err();
            assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
            assert!(
                error
                    .message
                    .contains(["object pass work", "staging", "decoded resident"][axis]),
                "{error:?}"
            );
            // Descriptor first; both W/S must pass before the borrow accessor.
            // Resident must pass before any owned SemanticName is constructed.
            assert_eq!(
                inner.trace.load(Ordering::Relaxed),
                if axis < 2 { 1 } else { 12 }
            );
            assert_eq!(inner.owned_calls.load(Ordering::Relaxed), 0);
            let remaining = axes(&budget);
            for index in 0..3 {
                assert_eq!(
                    remaining[index],
                    if index < axis { 0 } else { allowed[index] }
                );
            }
        }
    }
    let inner = Legacy::new();
    inner.descriptor_enabled.store(false, Ordering::Relaxed);
    let adapter = Borrowing {
        inner: &inner,
        offers_borrow: true,
    };
    let mut owner = Budget::cold();
    let mut zero = owner.take_allowance(0, 0, 0, 0, 0).unwrap();
    let before = zero.remaining_allowance();
    assert!(!current_codec(&adapter, &expected, &mut zero).unwrap());
    assert_eq!(inner.trace.load(Ordering::Relaxed), 1);
    assert_eq!(zero.remaining_allowance(), before);
}
