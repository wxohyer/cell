use cell_project::*;
use cell_semantics::SemanticActionRequest;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
struct Root {
    encodes: Arc<AtomicUsize>,
    value: usize,
}
impl ProjectDomainWorkingState for Root {
    fn schema(&self) -> &str {
        "qa.root.v1"
    }
    fn component(&self, schema: &str) -> Option<&dyn std::any::Any> {
        (schema == "qa.value.v1").then_some(&self.value as &dyn std::any::Any)
    }
    fn encoded_size_upper_bound(&self) -> usize {
        3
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
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "test root",
        ))
    }
    fn encode(&self) -> Vec<u8> {
        self.encodes.fetch_add(1, Ordering::SeqCst);
        b"one".to_vec()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
}
#[test]
fn opaque_root_identity_component_weak_lifetime_and_materialize_requests_are_independent() {
    use diagnostics::{ProjectPerformanceCapture, ProjectPerformanceStage};
    let count = Arc::new(AtomicUsize::new(0));
    let body = ProjectDocumentBytes::from_working_state(Arc::new(Root {
        encodes: count.clone(),
        value: 7,
    }));
    let identity = body.root_identity();
    let clone = body.clone();
    let weak = body.downgrade();
    assert_eq!(clone.root_identity(), identity);
    assert!(body.ptr_eq(&clone));
    assert_eq!(
        body.component("qa.value.v1")
            .unwrap()
            .downcast_ref::<usize>(),
        Some(&7)
    );
    assert!(body.component("wrong").is_none());
    assert!(!body.is_materialized());
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert!(body.materialize(2).is_err());
    assert!(!body.is_materialized());
    let capture = ProjectPerformanceCapture::start(20);
    assert_eq!(body.materialize(3).unwrap(), b"one");
    assert_eq!(clone.materialize(3).unwrap(), b"one");
    let totals = capture.snapshot().totals;
    capture.stop();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(
        totals
            .iter()
            .find(|t| t.stage == ProjectPerformanceStage::DocumentMaterialize)
            .unwrap()
            .records,
        1
    );
    assert_eq!(
        totals
            .iter()
            .find(|t| t.stage == ProjectPerformanceStage::DocumentMaterializeRequest)
            .unwrap()
            .records,
        2,
        "memoized full-byte requests must remain observable"
    );
    let equal_bytes: ProjectDocumentBytes = b"one".to_vec().into();
    assert_ne!(
        equal_bytes.root_identity(),
        identity,
        "byte equality does not reuse persistent root identity"
    );
    drop(body);
    assert!(weak.upgrade().is_some());
    drop(clone);
    assert!(weak.upgrade().is_none());
}
