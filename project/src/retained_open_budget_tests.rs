//! 显式retained-opening合同与原作业escrow；不把此数值fixture称为CAS/项目验收。
use super::*;
use crate::{
    ProjectDomainApplyResult, ProjectDomainAssetReference, ProjectDomainDeltaResult,
    ProjectDomainPersistenceDescriptor, ProjectDomainWorkingState,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::{SemanticActionRequest, SemanticName};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering},
};

const SCHEMA: &str = "qa.retained-opening.v1";
const BYTES: &[u8] = b"qa:canonical";
fn asset() -> db::AssetId {
    SequenceIdGenerator::new(0x7b3100).generate()
}
fn error(label: &str) -> ProjectCommandError {
    crate::reference_format::invalid(label)
}
struct Root {
    owner: db::AssetId,
    bytes: Vec<u8>,
}
impl ProjectDomainWorkingState for Root {
    fn preparation_metrics(&self) -> Option<ProjectDomainPreparationMetrics> {
        Some(ProjectDomainPreparationMetrics {
            canonical_bytes: self.bytes.len() as u64,
            snapshot_bytes: 16,
            snapshot_rows: 1,
            retained_bytes: 512,
            static_schema_bytes: 32,
            style_projection_bytes: 0,
            style_work_units: 0,
            style_staged_bytes: 0,
        })
    }
    fn schema(&self) -> &str {
        SCHEMA
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.bytes.len()
    }
    fn prepare_action(
        &self,
        _: db::AssetId,
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        Ok(None)
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        Err(error("no reducer in opening fixture"))
    }
    fn encode(&self) -> Vec<u8> {
        self.bytes.clone()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
}
struct Adapter {
    conservative: AtomicBool,
    conservative_retained: AtomicBool,
    opt_in: AtomicBool,
    mode: AtomicU8,
    max: AtomicU64,
    opens: AtomicUsize,
    hooks: AtomicUsize,
    uppers: AtomicUsize,
    usage: AtomicU8,
}
impl Adapter {
    fn new() -> Self {
        Self {
            conservative: AtomicBool::new(false),
            conservative_retained: AtomicBool::new(false),
            opt_in: AtomicBool::new(true),
            mode: AtomicU8::new(0),
            max: AtomicU64::new(1024),
            opens: AtomicUsize::new(0),
            hooks: AtomicUsize::new(0),
            uppers: AtomicUsize::new(0),
            usage: AtomicU8::new(0),
        }
    }
    fn current_admission(&self, bytes: &[u8]) -> Result<bool, ProjectCommandError> {
        if bytes.len() as u64 > self.max.load(Ordering::SeqCst) || !bytes.starts_with(b"qa:") {
            return Err(error("current opening input rejected"));
        }
        match self.mode.load(Ordering::SeqCst) {
            1 => Err(error("current opening rejected")),
            2 => Ok(false),
            _ => Ok(true),
        }
    }
}
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> SemanticName {
        "qa.retained-opening".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(BYTES.to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes.starts_with(b"qa:") && bytes.len() as u64 <= self.max.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(error("current document format/limit rejected"))
        }
    }
    fn apply_action(
        &self,
        _: db::AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(error("no author reducer in opening fixture"))
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: "qa.retained-opening",
            canonical_version: 1,
            working_schema: SCHEMA,
            delta_version: 1,
            operations: &[],
            max_body_bytes: self.max.load(Ordering::SeqCst),
            max_delta_bytes: 1024,
            max_paired_diff_bytes: 1024,
        })
    }
    fn conservative_working_state_open_budget(&self) -> bool {
        self.conservative.load(Ordering::SeqCst)
    }
    fn uses_conservative_retained_open_settlement(&self) -> bool {
        self.conservative_retained.load(Ordering::SeqCst)
    }
    fn supports_retained_working_state_open(&self) -> bool {
        self.opt_in.load(Ordering::SeqCst)
    }
    fn working_state_open_upper_bound(
        &self,
        _: db::AssetId,
        _: &[u8],
        sink: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<Option<crate::ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError> {
        self.uppers.fetch_add(1, Ordering::SeqCst);
        // 预检本身真实留存费用保留，不能因root复用抹掉它。
        sink.reserve(13, 17, 19)?;
        Ok(Some(crate::ProjectDomainWorkingStateOpenUpperBound {
            work_units: 16384,
            staged_bytes: 16384,
            resident_bytes: 16384,
        }))
    }
    fn open_working_state(
        &self,
        owner: db::AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        if !self.current_admission(bytes)? {
            return Ok(None);
        }
        Ok(Some(Arc::new(Root {
            owner,
            bytes: bytes.to_vec(),
        })))
    }
    fn validate_retained_working_state_open(
        &self,
        owner: db::AssetId,
        bytes: &[u8],
        root: &dyn ProjectDomainWorkingState,
    ) -> Result<Option<(db::BlobId, u64)>, ProjectCommandError> {
        self.hooks.fetch_add(1, Ordering::SeqCst);
        if !self.current_admission(bytes)? {
            return Ok(None);
        }
        let root = root.as_any().unwrap().downcast_ref::<Root>().unwrap();
        if owner != root.owner || root.bytes != bytes {
            return Err(error("retained complete owner/body differs"));
        }
        if self.mode.load(Ordering::SeqCst) == 3 {
            self.max.store(1, Ordering::SeqCst);
        }
        match self.mode.load(Ordering::SeqCst) {
            5 => self.opt_in.store(false, Ordering::SeqCst),
            6 => self.conservative.store(false, Ordering::SeqCst),
            7 => self.conservative_retained.store(false, Ordering::SeqCst),
            _ => {}
        }
        let len = bytes.len() as u64 + u64::from(self.mode.load(Ordering::SeqCst) == 4);
        Ok(Some((db::BlobId::for_bytes(bytes), len)))
    }
    fn validate_retained_working_state_open_with_usage(
        &self,
        owner: db::AssetId,
        bytes: &[u8],
        root: &dyn ProjectDomainWorkingState,
    ) -> Result<Option<crate::ProjectDomainRetainedOpenReport>, ProjectCommandError> {
        let Some((canonical_digest, canonical_bytes)) =
            self.validate_retained_working_state_open(owner, bytes, root)?
        else {
            return Ok(None);
        };
        let usage = match self.usage.load(Ordering::SeqCst) {
            0 => None,
            1 => Some(crate::ProjectDomainRetainedOpenUsage {
                work_units: 1,
                staged_bytes: 23,
            }),
            2 => Some(crate::ProjectDomainRetainedOpenUsage {
                work_units: 1,
                staged_bytes: 0,
            }),
            3 => Some(crate::ProjectDomainRetainedOpenUsage {
                work_units: 1,
                staged_bytes: 16385,
            }),
            _ => Some(crate::ProjectDomainRetainedOpenUsage {
                work_units: 16385,
                staged_bytes: 23,
            }),
        };
        Ok(Some(crate::ProjectDomainRetainedOpenReport {
            canonical_digest,
            canonical_bytes,
            usage,
        }))
    }
}
struct Legacy;
impl ProjectDomainAdapter for Legacy {
    fn domain(&self) -> SemanticName {
        "qa.legacy-opening".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(BYTES.to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes == BYTES {
            Ok(())
        } else {
            Err(error("legacy document format rejected"))
        }
    }
    fn apply_action(
        &self,
        _: db::AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(error("legacy author reducer unused"))
    }
    fn open_working_state(
        &self,
        _: db::AssetId,
        _: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        Err(error("legacy current opener error must remain"))
    }
}

#[test]
fn retained_open_is_default_off_and_does_not_replace_a_legacy_current_opener_error() {
    let root = Root {
        owner: asset(),
        bytes: BYTES.to_vec(),
    };
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    assert!(!Legacy.supports_retained_working_state_open());
    assert!(
        !validate_retained_open(
            &Legacy,
            asset(),
            BYTES,
            &root,
            db::BlobId::for_bytes(BYTES),
            &mut b
        )
        .unwrap()
    );
    assert_eq!(b.remaining_allowance(), before);
    assert!(Legacy.open_working_state(asset(), BYTES).is_err());
}

#[test]
fn retained_open_rechecks_every_hit_and_only_omits_the_unconstructed_root_retention() {
    let adapter = Adapter::new();
    let root = adapter.open_working_state(asset(), BYTES).unwrap().unwrap();
    let before_body = root.encode();
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    for _ in 0..3 {
        assert!(
            validate_retained_open(
                &adapter,
                asset(),
                BYTES,
                root.as_ref(),
                db::BlobId::for_bytes(BYTES),
                &mut b
            )
            .unwrap()
        );
    }
    let after = b.remaining_allowance();
    assert_eq!(adapter.opens.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.hooks.load(Ordering::SeqCst), 3);
    assert_eq!(adapter.uppers.load(Ordering::SeqCst), 3);
    assert_eq!(
        before.resident - after.resident,
        3 * 19,
        "source preflight original retention is not waived"
    );
    assert!(after.work < before.work && after.stage < before.stage);
    assert_eq!(root.encode(), before_body);
    assert_eq!(
        root.as_any().unwrap().downcast_ref::<Root>().unwrap().owner,
        asset()
    );
}

#[test]
fn retained_open_current_error_none_profile_and_canonical_changes_never_reuse_old_success() {
    for mode in 1..=4 {
        let adapter = Adapter::new();
        let root = adapter.open_working_state(asset(), BYTES).unwrap().unwrap();
        adapter.mode.store(mode, Ordering::SeqCst);
        let mut b = Budget::cold();
        let before = b.remaining_allowance();
        let result = validate_retained_open(
            &adapter,
            asset(),
            BYTES,
            root.as_ref(),
            db::BlobId::for_bytes(BYTES),
            &mut b,
        );
        if mode == 2 {
            assert!(!result.unwrap());
        } else {
            assert!(result.is_err());
        }
        assert_eq!(
            before.resident - b.remaining_allowance().resident,
            16384 + 19,
            "no unproved refund after a hook ran"
        );
        assert_eq!(adapter.hooks.load(Ordering::SeqCst), 1);
        assert_eq!(adapter.opens.load(Ordering::SeqCst), 1);
        assert_eq!(root.encode(), BYTES);
    }
}

#[test]
fn retained_open_rejects_foreign_owner_current_body_limit_and_false_digest_report() {
    for case in 0..3 {
        let adapter = Adapter::new();
        let root = adapter.open_working_state(asset(), BYTES).unwrap().unwrap();
        let owner = if case == 0 {
            SequenceIdGenerator::new(0x7b3199).generate()
        } else {
            asset()
        };
        if case == 1 {
            adapter.max.store(1, Ordering::SeqCst);
        }
        let digest = if case == 2 {
            db::BlobId::for_bytes(b"other canonical")
        } else {
            db::BlobId::for_bytes(BYTES)
        };
        assert!(
            validate_retained_open(
                &adapter,
                owner,
                BYTES,
                root.as_ref(),
                digest,
                &mut Budget::cold()
            )
            .is_err()
        );
        assert_eq!(root.encode(), BYTES);
        assert_eq!(adapter.opens.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn retained_open_keeps_original_upper_admission_before_calling_the_current_hook() {
    let adapter = Adapter::new();
    let root = adapter.open_working_state(asset(), BYTES).unwrap().unwrap();
    let mut b = Budget::cold()
        .take_allowance(0, 0, 1 << 20, 1 << 20, 1024)
        .unwrap();
    let result = validate_retained_open(
        &adapter,
        asset(),
        BYTES,
        root.as_ref(),
        db::BlobId::for_bytes(BYTES),
        &mut b,
    );
    assert!(
        result
            .unwrap_err()
            .message
            .contains("job phase escrow unavailable")
    );
    assert_eq!(adapter.hooks.load(Ordering::SeqCst), 0);
    assert_eq!(adapter.uppers.load(Ordering::SeqCst), 1);
    assert_eq!(b.remaining_allowance().resident, 1024 - 19);
    assert_eq!(root.encode(), BYTES);
}

#[test]
fn retained_usage_only_refunds_proved_stage_and_keeps_original_work_and_default_fees() {
    for usage in [0, 1] {
        let adapter = Adapter::new();
        adapter.usage.store(usage, Ordering::SeqCst);
        let root = adapter.open_working_state(asset(), BYTES).unwrap().unwrap();
        let mut b = Budget::cold();
        let before = b.remaining_allowance();
        assert!(
            validate_retained_open(
                &adapter,
                asset(),
                BYTES,
                root.as_ref(),
                db::BlobId::for_bytes(BYTES),
                &mut b
            )
            .unwrap()
        );
        let after = b.remaining_allowance();
        assert_eq!(
            before.work - after.work,
            13 + BYTES.len() as u64 * 8 + 16 * 8 + 32 * 4
        );
        assert_eq!(
            before.stage - after.stage,
            17 + if usage == 1 {
                23
            } else {
                BYTES.len() as u64 * 16 + 16 * 4 + 32 * 4
            }
        );
        assert_eq!(before.resident - after.resident, 19);
        assert_eq!(adapter.hooks.load(Ordering::SeqCst), 1);
        assert_eq!(adapter.opens.load(Ordering::SeqCst), 1);
        assert_eq!(root.encode(), BYTES);
    }
}

#[test]
fn retained_usage_zero_and_above_original_peak_burn_the_same_escrow_without_retry() {
    for usage in 2..=4 {
        let adapter = Adapter::new();
        adapter.usage.store(usage, Ordering::SeqCst);
        let root = adapter.open_working_state(asset(), BYTES).unwrap().unwrap();
        let mut b = Budget::cold();
        let before = b.remaining_allowance();
        assert!(
            validate_retained_open(
                &adapter,
                asset(),
                BYTES,
                root.as_ref(),
                db::BlobId::for_bytes(BYTES),
                &mut b
            )
            .is_err()
        );
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 13 + 16384);
        assert_eq!(before.stage - after.stage, 17 + 16384);
        assert_eq!(before.resident - after.resident, 19 + 16384);
        assert_eq!(adapter.hooks.load(Ordering::SeqCst), 1);
        assert_eq!(root.encode(), BYTES);
    }
}

#[test]
fn retained_usage_never_lowers_any_original_peak_admission_axis() {
    for axis in 0..3 {
        let adapter = Adapter::new();
        adapter.usage.store(1, Ordering::SeqCst);
        let root = adapter.open_working_state(asset(), BYTES).unwrap().unwrap();
        let mut limits = [1 << 20; 3];
        limits[axis] = 1024;
        let mut b = Budget::cold()
            .take_allowance(0, 0, limits[0], limits[1], limits[2])
            .unwrap();
        assert!(
            validate_retained_open(
                &adapter,
                asset(),
                BYTES,
                root.as_ref(),
                db::BlobId::for_bytes(BYTES),
                &mut b
            )
            .is_err()
        );
        assert_eq!(adapter.hooks.load(Ordering::SeqCst), 0);
        assert_eq!(adapter.uppers.load(Ordering::SeqCst), 1);
        assert_eq!(root.encode(), BYTES);
    }
}

#[test]
fn conservative_retained_settlement_requires_both_live_retained_and_conservative_contracts() {
    let adapter = Adapter::new();
    adapter.conservative_retained.store(true, Ordering::SeqCst);
    let root = adapter.open_working_state(asset(), BYTES).unwrap().unwrap();
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    assert!(
        validate_retained_open(
            &adapter,
            asset(),
            BYTES,
            root.as_ref(),
            db::BlobId::for_bytes(BYTES),
            &mut b
        )
        .is_err()
    );
    assert_eq!(before, b.remaining_allowance());
    assert_eq!(adapter.hooks.load(Ordering::SeqCst), 0);
    assert_eq!(adapter.uppers.load(Ordering::SeqCst), 0);
    adapter.opt_in.store(false, Ordering::SeqCst);
    adapter.conservative.store(true, Ordering::SeqCst);
    assert!(
        !validate_retained_open(
            &adapter,
            asset(),
            BYTES,
            root.as_ref(),
            db::BlobId::for_bytes(BYTES),
            &mut b
        )
        .unwrap()
    );
    assert_eq!(before, b.remaining_allowance());
}
#[test]
fn conservative_retained_success_keeps_complete_upper_work_and_only_proved_stage_can_settle() {
    for usage in [0, 1] {
        let adapter = Adapter::new();
        adapter.conservative.store(true, Ordering::SeqCst);
        adapter.conservative_retained.store(true, Ordering::SeqCst);
        adapter.usage.store(usage, Ordering::SeqCst);
        let root = adapter.open_working_state(asset(), BYTES).unwrap().unwrap();
        let mut b = Budget::cold();
        let before = b.remaining_allowance();
        assert!(
            validate_retained_open(
                &adapter,
                asset(),
                BYTES,
                root.as_ref(),
                db::BlobId::for_bytes(BYTES),
                &mut b
            )
            .unwrap()
        );
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 13 + 16384);
        assert_eq!(
            before.stage - after.stage,
            17 + if usage == 0 { 16384 } else { 23 }
        );
        assert_eq!(
            before.resident - after.resident,
            19,
            "only original scanner retention is new; the same root is reused"
        );
        assert_eq!(root.encode(), BYTES);
        assert_eq!(adapter.opens.load(Ordering::SeqCst), 1);
        assert_eq!(adapter.hooks.load(Ordering::SeqCst), 1);
    }
}
#[test]
fn conservative_retained_false_revocation_digest_and_oversized_usage_burn_the_whole_peak() {
    for (mode, usage, bad_digest) in [
        (1, 0, false),
        (2, 0, false),
        (3, 0, false),
        (4, 0, false),
        (5, 0, false),
        (6, 0, false),
        (7, 0, false),
        (0, 0, true),
        (0, 3, false),
        (0, 4, false),
    ] {
        let adapter = Adapter::new();
        adapter.conservative.store(true, Ordering::SeqCst);
        adapter.conservative_retained.store(true, Ordering::SeqCst);
        adapter.usage.store(usage, Ordering::SeqCst);
        let root = adapter.open_working_state(asset(), BYTES).unwrap().unwrap();
        adapter.mode.store(mode, Ordering::SeqCst);
        let mut b = Budget::cold();
        let before = b.remaining_allowance();
        let digest = db::BlobId::for_bytes(if bad_digest {
            b"wrong canonical"
        } else {
            BYTES
        });
        let result =
            validate_retained_open(&adapter, asset(), BYTES, root.as_ref(), digest, &mut b);
        if mode == 2 {
            assert!(!result.unwrap());
        } else {
            assert!(result.is_err());
        }
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 13 + 16384);
        assert_eq!(before.stage - after.stage, 17 + 16384);
        assert_eq!(before.resident - after.resident, 19 + 16384);
        assert_eq!(adapter.hooks.load(Ordering::SeqCst), 1);
        assert_eq!(adapter.opens.load(Ordering::SeqCst), 1);
        assert_eq!(root.encode(), BYTES);
    }
}
