//! 不支持的 Port 不能被 reader 转为可信 Saved/metadata 回退。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

struct UnsupportedPort;
impl ProjectSessionQueryPort for UnsupportedPort {
    fn manifest(&self) -> &db::ProjectManifest {
        panic!("reader must not inspect trusted manifest")
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<crate::ProjectExplorerSnapshot, ProjectSessionPortError> {
        panic!("reader must not fall back to Explorer")
    }
    fn history_state(&self) -> Result<crate::ProjectHistoryState, ProjectSessionPortError> {
        panic!("reader must not inspect history")
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        panic!("reader must not fall back to Catalog")
    }
}
fn request() -> ProjectFullAuthorReadRequest {
    let mut ids = SequenceIdGenerator::new(710_000);
    ProjectFullAuthorReadRequest {
        project: ids.generate(),
        asset: ids.generate(),
        expected_published: ProjectRevision::INITIAL,
        expected_cursor: ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    }
}
fn limits() -> ProjectDocumentReadLimits {
    ProjectDocumentReadLimits {
        max_full_bytes: 1024,
        max_logical_bytes: 2048,
        max_full_requests: 2,
        max_retained_bytes: 1024,
        max_temporary_bytes: 1024,
    }
}
#[test]
fn unsupported_query_port_has_no_trusted_fallback() {
    let error = ProjectFullAuthorReader::open_author(
        &UnsupportedPort,
        request(),
        limits(),
        OperationContext::default(),
    )
    .err()
    .expect("unsupported Port must reject");
    assert_eq!(error.code(), ProjectSessionErrorCode::Unsupported);
}
#[test]
fn cancellation_precedes_any_port_access() {
    let context = OperationContext::default();
    context.cancellation.cancel();
    let error =
        ProjectFullAuthorReader::open_author(&UnsupportedPort, request(), limits(), context)
            .err()
            .expect("cancelled job must reject");
    assert_eq!(error.code(), ProjectSessionErrorCode::Cancelled);
}

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

struct Encoder {
    calls: Arc<AtomicUsize>,
    context: OperationContext,
    cancel_during_encode: bool,
    violate_bound: bool,
}
impl crate::ProjectDomainWorkingState for Encoder {
    fn schema(&self) -> &str {
        "qa.reader.v1"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        4
    }
    fn prepare_action(
        &self,
        _: db::AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, crate::ProjectCommandError> {
        panic!("reader must never prepare author action")
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, crate::ProjectCommandError> {
        panic!("reader must never transition author state")
    }
    fn encode(&self) -> Vec<u8> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.cancel_during_encode {
            self.context.cancellation.cancel();
        }
        if self.violate_bound {
            b"oversized".to_vec()
        } else {
            b"body".to_vec()
        }
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
struct ControlledPort {
    lease: ProjectAuthorRootLease,
    allowed: AtomicBool,
    lifecycle_replaced: AtomicBool,
    validations: AtomicUsize,
    _lifecycle: Arc<()>,
}
impl ProjectSessionQueryPort for ControlledPort {
    fn manifest(&self) -> &db::ProjectManifest {
        panic!("metadata fallback")
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<crate::ProjectExplorerSnapshot, ProjectSessionPortError> {
        panic!("Explorer fallback")
    }
    fn history_state(&self) -> Result<crate::ProjectHistoryState, ProjectSessionPortError> {
        panic!("history mutation")
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        panic!("Catalog fallback")
    }
    fn session_author_root_lease(
        &self,
        _: db::ProjectId,
        _: db::AssetId,
        _: ProjectRevision,
        _: ProjectEditCursor,
        _: u64,
    ) -> Result<ProjectAuthorRootLease, ProjectSessionPortError> {
        Ok(self.lease.clone())
    }
    fn validate_author_root_lease(
        &self,
        _: &ProjectAuthorRootLease,
    ) -> Result<(), ProjectSessionPortError> {
        self.validations.fetch_add(1, Ordering::SeqCst);
        if self.lifecycle_replaced.load(Ordering::SeqCst) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "QA lifecycle",
                "original root lifecycle replaced",
            ));
        }
        if self.allowed.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::PermissionDenied,
                "QA authorize",
                "revoked",
            ))
        }
    }
}
fn controlled(cancel: bool, violate: bool) -> (ControlledPort, OperationContext, Arc<AtomicUsize>) {
    let request = request();
    let context = OperationContext::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let bytes = crate::ProjectDocumentBytes::from_working_state(Arc::new(Encoder {
        calls: calls.clone(),
        context: context.clone(),
        cancel_during_encode: cancel,
        violate_bound: violate,
    }));
    let image = crate::ProjectSessionAuthorImage {
        project: request.project,
        asset: request.asset,
        published_revision: request.expected_published,
        cursor: request.expected_cursor,
        document: crate::ProjectWorkingCopy {
            domain: "qa".into(),
            revision: 1,
            bytes,
            dirty: true,
        },
    };
    let mut ids = SequenceIdGenerator::new(720_000);
    let lifecycle = Arc::new(());
    let lease = ProjectAuthorRootLease::for_test(
        image,
        cell_permission::PrincipalContext::new(ids.generate()),
        Arc::downgrade(&lifecycle),
    );
    (
        ControlledPort {
            lease,
            allowed: AtomicBool::new(true),
            lifecycle_replaced: AtomicBool::new(false),
            validations: AtomicUsize::new(0),
            _lifecycle: lifecycle,
        },
        context,
        calls,
    )
}
fn controlled_request(port: &ControlledPort) -> ProjectFullAuthorReadRequest {
    ProjectFullAuthorReadRequest {
        project: port.lease.project(),
        asset: port.lease.asset(),
        expected_published: port.lease.published_revision(),
        expected_cursor: port.lease.cursor(),
    }
}
#[test]
fn cached_full_read_reauthorizes_and_denial_never_delivers_bytes() {
    let (port, context, calls) = controlled(false, false);
    let mut reader =
        ProjectFullAuthorReader::open_author(&port, controlled_request(&port), limits(), context)
            .unwrap();
    assert_eq!(reader.read_full().unwrap(), b"body");
    assert_eq!(reader.read_full().unwrap(), b"body");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "second successful read uses actual memoized bytes"
    );
    let before = reader.usage();
    let validations = port.validations.load(Ordering::SeqCst);
    port.allowed.store(false, Ordering::SeqCst);
    assert_eq!(
        reader.read_full().unwrap_err().code(),
        ProjectSessionErrorCode::PermissionDenied
    );
    assert!(port.validations.load(Ordering::SeqCst) > validations);
    assert_eq!(reader.usage().full_requests, before.full_requests + 1);
    assert_eq!(
        reader.usage().logical_bytes_charged,
        before.logical_bytes_charged
    );
    assert_eq!(
        reader.usage().materialize_requests,
        before.materialize_requests
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
#[test]
fn cancellation_during_encode_withholds_body_and_keeps_admitted_cost() {
    let (port, context, calls) = controlled(true, false);
    let mut reader =
        ProjectFullAuthorReader::open_author(&port, controlled_request(&port), limits(), context)
            .unwrap();
    assert_eq!(
        reader.read_full().unwrap_err().code(),
        ProjectSessionErrorCode::Cancelled
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(reader.usage().logical_bytes_charged, 4);
    assert_eq!(reader.usage().materialize_requests, 1);
    assert_eq!(
        reader.read_full().unwrap_err().code(),
        ProjectSessionErrorCode::Cancelled
    );
    assert_eq!(reader.usage().logical_bytes_charged, 4);
    assert_eq!(reader.usage().materialize_requests, 1);
}
#[test]
fn encoder_bound_violation_preserves_precharge_and_cannot_escape_via_cache() {
    let (port, context, calls) = controlled(false, true);
    let mut reader =
        ProjectFullAuthorReader::open_author(&port, controlled_request(&port), limits(), context)
            .unwrap();
    assert_eq!(
        reader.read_full().unwrap_err().code(),
        ProjectSessionErrorCode::BudgetExceeded
    );
    assert_eq!(reader.usage().logical_bytes_charged, 4);
    assert_eq!(reader.usage().materialize_requests, 1);
    assert_eq!(
        reader.read_full().unwrap_err().code(),
        ProjectSessionErrorCode::BudgetExceeded
    );
    assert_eq!(reader.usage().logical_bytes_charged, 4);
    assert_eq!(reader.usage().materialize_requests, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn cached_reader_propagates_original_port_lifecycle_conflict() {
    let (port, context, calls) = controlled(false, false);
    let mut reader =
        ProjectFullAuthorReader::open_author(&port, controlled_request(&port), limits(), context)
            .unwrap();
    assert_eq!(reader.read_full().unwrap(), b"body");
    let before = reader.usage();
    port.lifecycle_replaced.store(true, Ordering::SeqCst);
    assert_eq!(
        reader.read_full().unwrap_err().code(),
        ProjectSessionErrorCode::RevisionConflict
    );
    assert_eq!(
        reader.usage().materialize_requests,
        before.materialize_requests
    );
    assert_eq!(
        reader.usage().logical_bytes_charged,
        before.logical_bytes_charged
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
