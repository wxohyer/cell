//! Numeric qualification/accounting fixture, not a private cause or CAS proof.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const PEAK: u64 = 1 << 20;
struct Root {
    required: bool,
    retained: Option<u64>,
}
struct SelectiveRoot(Root);
impl crate::ProjectDomainWorkingState for SelectiveRoot {
    fn schema(&self) -> &str {
        "qa.selective-native-cause"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        1
    }
    fn supports_native_typed_cause_settlement_for(
        &self,
        request: &cell_semantics::SemanticActionRequest,
    ) -> bool {
        request.operation.as_str() == "qa.cause"
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        self.0.retained
    }
    fn prepare_action(
        &self,
        _: db::AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, ProjectCommandError> {
        panic!("retained validation must not prepare candidates")
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, ProjectCommandError> {
        panic!("retained validation must not execute a reducer")
    }
    fn encode(&self) -> Vec<u8> {
        panic!("retained validation must not encode")
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
impl crate::ProjectDomainWorkingState for Root {
    fn schema(&self) -> &str {
        "qa.native-cause"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        1
    }
    fn requires_transition_budget(&self) -> bool {
        self.required
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        self.retained
    }
    fn prepare_action(
        &self,
        _: db::AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, ProjectCommandError> {
        panic!("retained validation must not prepare candidates")
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, ProjectCommandError> {
        panic!("retained validation must not execute reducer")
    }
    fn encode(&self) -> Vec<u8> {
        panic!("retained validation must not encode")
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
struct Adapter {
    supported: bool,
    ready: Option<Arc<()>>,
    peak: u64,
    reject: AtomicBool,
    validations: AtomicUsize,
}
impl Adapter {
    fn new() -> Self {
        Self {
            supported: true,
            ready: None,
            peak: PEAK,
            reject: AtomicBool::new(false),
            validations: AtomicUsize::new(0),
        }
    }
}
impl crate::ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "qa.native-cause".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        unreachable!()
    }
    fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
        unreachable!()
    }
    fn apply_action(
        &self,
        _: db::AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        unreachable!()
    }
    fn supports_retained_cause_validation(&self) -> bool {
        self.supported
    }
    fn supports_ready_cold_material_reuse(&self) -> bool {
        self.ready.is_some()
    }
    fn cold_ready_rules_epoch(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        self.ready
            .clone()
            .map(|epoch| epoch as Arc<dyn std::any::Any + Send + Sync>)
    }
    fn typed_action_upper_bound(
        &self,
        _: db::AssetId,
        _: &dyn crate::ProjectDomainWorkingState,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
        _: u64,
    ) -> Result<Option<crate::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        Ok(Some(crate::ProjectDomainTypedActionUpperBound {
            work_units: self.peak,
            staged_bytes: self.peak,
            resident_bytes: self.peak,
        }))
    }
    fn validate_persistent_action(
        &self,
        _: db::AssetId,
        _: &dyn crate::ProjectDomainWorkingState,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        self.validations.fetch_add(1, Ordering::SeqCst);
        if self.reject.load(Ordering::SeqCst) {
            return Err(ProjectCommandError::new(
                crate::ProjectErrorCode::PermissionDenied,
                "current validator revoked",
            ));
        }
        Ok(())
    }
}
fn request() -> (db::AssetId, cell_semantics::SemanticActionRequest) {
    let mut ids = SequenceIdGenerator::new(0x3dc904);
    let asset: db::AssetId = ids.generate();
    (
        asset,
        cell_semantics::SemanticActionRequest {
            request_id: ids.generate(),
            target: cell_semantics::SemanticRef::persistent(
                "qa.cause".parse().unwrap(),
                *asset.as_raw(),
            ),
            operation: "qa.cause".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(0),
            dry_run: false,
        },
    )
}

#[test]
fn native_qualification_excludes_unknown_full_and_missing_or_excessive_roots() {
    let (_, request) = request();
    let adapter = Adapter::new();
    let root = Root {
        required: true,
        retained: Some(1024),
    };
    assert_eq!(
        native_retained_cause_root_upper(&adapter, &root, &request, false),
        Some(1024)
    );
    assert_eq!(
        native_retained_cause_root_upper(&adapter, &root, &request, true),
        None
    );
    for retained in [
        None,
        Some(0),
        Some(crate::domain_preparation::transition_budget::TYPED_ROOT_RETAINED_MAX_BYTES + 1),
    ] {
        assert_eq!(
            native_retained_cause_root_upper(
                &adapter,
                &Root {
                    required: true,
                    retained
                },
                &request,
                false
            ),
            None
        );
    }
    assert_eq!(
        native_retained_cause_root_upper(
            &adapter,
            &Root {
                required: false,
                retained: Some(1024)
            },
            &request,
            false
        ),
        None
    );
    assert_eq!(
        native_retained_cause_root_upper(
            &Adapter {
                supported: false,
                ..Adapter::new()
            },
            &root,
            &request,
            false
        ),
        None
    );
}

#[test]
fn selective_native_cause_is_request_scoped_and_keeps_the_original_peak() {
    use crate::ProjectDomainWorkingState;
    let adapter = Adapter::new();
    let root = SelectiveRoot(Root {
        required: false,
        retained: Some(1024),
    });
    let (asset, mut action) = request();
    assert!(!root.requires_transition_budget());
    assert_eq!(
        native_retained_cause_root_upper(&adapter, &root, &action, false),
        Some(1024)
    );
    assert_eq!(
        native_retained_cause_root_upper(&adapter, &root, &action, true),
        None
    );
    let mut budget = refs::Budget::cold();
    let before = budget.remaining_allowance();
    assert!(
        validate_retained_cause(&adapter, asset, &root, 0, &action, 512, None, &mut budget)
            .unwrap()
    );
    assert_eq!(adapter.validations.load(Ordering::SeqCst), 1);
    assert_eq!(before.stage, budget.remaining_allowance().stage);
    assert_eq!(before.resident, budget.remaining_allowance().resident);
    assert!(before.work > budget.remaining_allowance().work);

    let mut exhausted = refs::Budget::cold();
    exhausted
        .resident(exhausted.remaining_allowance().resident - PEAK + 1)
        .unwrap();
    assert!(
        validate_retained_cause(
            &adapter,
            asset,
            &root,
            0,
            &action,
            512,
            None,
            &mut exhausted
        )
        .is_err()
    );
    assert_eq!(
        adapter.validations.load(Ordering::SeqCst),
        1,
        "the complete original peak is admitted before validation"
    );
    action.operation = "qa.other".parse().unwrap();
    assert_eq!(
        native_retained_cause_root_upper(&adapter, &root, &action, false),
        None
    );
}

#[test]
fn native_success_charges_borrowed_work_and_no_new_stage_or_resident() {
    let adapter = Adapter::new();
    let root = Root {
        required: true,
        retained: Some(1024),
    };
    let (asset, request) = request();
    let input = 512;
    let mut b = refs::Budget::cold();
    let before = b.remaining_allowance();
    assert!(
        validate_retained_cause(&adapter, asset, &root, 0, &request, input, None, &mut b).unwrap()
    );
    let after = b.remaining_allowance();
    let expected_work =
        input + input * 4 + result_allocation::action_validation_work(&request, 1024).unwrap() * 4;
    assert_eq!(before.work - after.work, expected_work);
    assert_eq!(before.stage, after.stage);
    assert_eq!(before.resident, after.resident);
    assert_eq!(adapter.validations.load(Ordering::SeqCst), 1);
}

#[test]
fn native_current_validator_revocation_burns_original_locked_peak() {
    let adapter = Adapter::new();
    adapter.reject.store(true, Ordering::SeqCst);
    let root = Root {
        required: true,
        retained: Some(1024),
    };
    let (asset, request) = request();
    let mut b = refs::Budget::cold();
    let before = b.remaining_allowance();
    let error = validate_retained_cause(&adapter, asset, &root, 0, &request, 512, None, &mut b)
        .unwrap_err();
    assert_eq!(error.code, crate::ProjectErrorCode::PermissionDenied);
    let after = b.remaining_allowance();
    assert_eq!(before.work - after.work, PEAK + 512);
    assert_eq!(before.stage - after.stage, PEAK);
    assert_eq!(before.resident - after.resident, PEAK);
}

#[test]
fn native_original_peak_must_fit_before_running_validator() {
    let adapter = Adapter::new();
    let root = Root {
        required: true,
        retained: Some(1024),
    };
    let (asset, request) = request();
    let mut b = refs::Budget::cold();
    b.resident(b.remaining_allowance().resident - (PEAK - 1))
        .unwrap();
    assert!(
        validate_retained_cause(&adapter, asset, &root, 0, &request, 512, None, &mut b).is_err()
    );
    assert_eq!(adapter.validations.load(Ordering::SeqCst), 0);
}

#[test]
fn ready_native_validator_uses_only_borrowed_work_and_keeps_hot_admission() {
    let mut adapter = Adapter {
        ready: Some(Arc::new(())),
        ..Adapter::new()
    };
    let root = Root {
        required: true,
        retained: Some(1024),
    };
    let (asset, request) = request();
    let expected_work =
        512 + 4 * 512 + 4 * result_allocation::action_validation_work(&request, 1024).unwrap();
    let mut owner = refs::Budget::cold();
    for reject in [false, true] {
        adapter.reject.store(reject, Ordering::SeqCst);
        let mut budget = owner.take_allowance(0, 0, expected_work, 0, 0).unwrap();
        let result =
            validate_retained_cause(&adapter, asset, &root, 0, &request, 512, None, &mut budget);
        if reject {
            assert_eq!(
                result.unwrap_err().code,
                crate::ProjectErrorCode::PermissionDenied
            );
        } else {
            assert!(result.unwrap());
        }
        assert_eq!(
            budget.remaining_allowance(),
            refs::BudgetAllowance::default()
        );
    }
    adapter.peak = refs::Budget::HOT_RESIDENT_BYTES + 1;
    let mut budget = refs::Budget::cold();
    let error =
        validate_retained_cause(&adapter, asset, &root, 0, &request, 512, None, &mut budget)
            .unwrap_err();
    assert!(error.message.contains("original Hot profile"));
    assert_eq!(adapter.validations.load(Ordering::SeqCst), 2);
}

#[test]
fn native_gate_failure_or_full_keeps_original_no_metrics_fallback() {
    let (asset, request) = request();
    let codec = refs::CodecIdentity {
        domain: "qa.native-cause".into(),
        canonical_codec: "qa.native-cause".into(),
        canonical_version: 1,
        working_schema: "qa.native-cause".into(),
        delta_version: 1,
    };
    for mode in 0..4 {
        let mut adapter = Adapter::new();
        let mut root = Root {
            required: true,
            retained: Some(1024),
        };
        let mut full = None;
        match mode {
            0 => adapter.supported = false,
            1 => root.required = false,
            2 => {
                root.retained = Some(
                    crate::domain_preparation::transition_budget::TYPED_ROOT_RETAINED_MAX_BYTES + 1,
                )
            }
            _ => {
                full = Some(RetainedFullBounds {
                    codec: &codec,
                    output_bytes: 1,
                    paired_diff_bytes: 1,
                })
            }
        }
        assert!(
            !validate_retained_cause(
                &adapter,
                asset,
                &root,
                0,
                &request,
                512,
                full,
                &mut refs::Budget::cold()
            )
            .unwrap()
        );
        assert_eq!(adapter.validations.load(Ordering::SeqCst), 0);
    }
}

#[path = "native_typed_replay_tests.rs"]
mod native_typed_replay_tests;
