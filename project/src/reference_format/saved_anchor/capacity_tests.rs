//! Pure helper boundary only. This does not claim to sandbox allocations inside
//! an arbitrary native Adapter or exercise storage/publication failure handling.
use super::canonical_author_content;
use crate::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult,
    ProjectDomainPersistenceDescriptor, ProjectErrorCode,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::{SemanticActionRequest, SemanticName};
use db::{AssetId, AssetKind};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

struct BoundedMock {
    capacity: usize,
    validations: AtomicUsize,
    calls: Mutex<Vec<(AssetId, Vec<u8>)>>,
}
impl BoundedMock {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            validations: AtomicUsize::new(0),
            calls: Mutex::new(Vec::new()),
        }
    }
}
impl ProjectDomainAdapter for BoundedMock {
    fn domain(&self) -> SemanticName {
        "qa.capacity".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        panic!("pure helper must not create or allocate an asset")
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        panic!("pure helper must not dispatch an author command")
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: "qa.capacity",
            canonical_version: 1,
            working_schema: "qa.capacity.working",
            delta_version: 1,
            operations: &[],
            max_body_bytes: 64,
            max_delta_bytes: 64,
            max_paired_diff_bytes: 64,
        })
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.validations.fetch_add(1, Ordering::SeqCst);
        if bytes == b"{}" {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "fixture expects {}",
            ))
        }
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        original: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.calls.lock().unwrap().push((owner, original.to_vec()));
        let mut output = Vec::with_capacity(self.capacity);
        output.extend_from_slice(b"{}");
        assert_eq!(output.len(), 2);
        assert_eq!(
            output.capacity(),
            self.capacity,
            "test requires actual returned capacity, not only request"
        );
        Ok(output)
    }
}

fn run_case(capacity: usize, accepted: bool) {
    let owner: AssetId = SequenceIdGenerator::new(0x52ca91).generate();
    let source = b"{}".to_vec();
    let source_pointer = source.as_ptr();
    let source_capacity = source.capacity();
    let original_hash = db::BlobId::for_bytes(&source);
    let adapter = BoundedMock::new(capacity);
    let result = canonical_author_content(&adapter, owner, &source);
    if accepted {
        let output = result.expect("at or below the 256-byte returned-capacity bound");
        assert_eq!(output, b"{}");
        assert_eq!(output.capacity(), capacity);
        assert_eq!(
            adapter.validations.load(Ordering::SeqCst),
            2,
            "input and output validation"
        );
    } else {
        let error =
            result.expect_err("actual 257-byte returned capacity exceeds the 256-byte bound");
        assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
        assert_eq!(
            adapter.validations.load(Ordering::SeqCst),
            1,
            "input validated; oversized output must not be validated"
        );
    }
    assert_eq!(
        *adapter.calls.lock().unwrap(),
        vec![(owner, b"{}".to_vec())]
    );
    assert_eq!(source, b"{}");
    assert_eq!(source.as_ptr(), source_pointer);
    assert_eq!(source.capacity(), source_capacity);
    assert_eq!(db::BlobId::for_bytes(&source), original_hash);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn returned_capacity_above_bound_rejects_before_output_validation() {
    run_case(257, false);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn exact_capacity_bound_and_smaller_valid_output_succeed() {
    run_case(256, true);
    run_case(128, true);
}
