//! 受控 Port 只证明 reader 协议；真实来源由 Blueprint Provider 测试覆盖。
use super::*;
use crate::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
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

fn limits() -> ProjectSavedDocumentReadLimits {
    ProjectSavedDocumentReadLimits {
        full: ProjectDocumentReadLimits {
            max_full_bytes: 1024,
            max_logical_bytes: 2048,
            max_full_requests: 8,
            max_retained_bytes: 4096,
            max_temporary_bytes: 4096,
        },
        max_storage_read_requests: 64,
        max_storage_metadata_requests: 64,
        max_storage_reserved_bytes: 64 << 20,
        max_reference_visits: 100_000,
        max_reference_logical_io_bytes: 64 << 20,
        max_reference_work_bytes: 256 << 20,
        max_reference_stage_bytes: 64 << 20,
        max_reference_resident_bytes: 64 << 20,
    }
}
fn request() -> ProjectFullSavedReadRequest {
    let mut ids = SequenceIdGenerator::new(930_000);
    ProjectFullSavedReadRequest {
        project: ids.generate(),
        asset: ids.generate(),
        revision: ids.generate(),
        expected_published: ProjectRevision::INITIAL,
    }
}
struct ControlledPort {
    allowed: AtomicBool,
    stale: AtomicBool,
    corrupt: AtomicBool,
    mismatch: AtomicUsize,
    pending: AtomicBool,
    fetches: AtomicUsize,
    life: Arc<()>,
}
impl ControlledPort {
    fn new() -> Self {
        Self {
            allowed: AtomicBool::new(true),
            stale: AtomicBool::new(false),
            corrupt: AtomicBool::new(false),
            mismatch: AtomicUsize::new(0),
            pending: AtomicBool::new(false),
            fetches: AtomicUsize::new(0),
            life: Arc::new(()),
        }
    }
}
impl ProjectSessionQueryPort for ControlledPort {
    fn manifest(&self) -> &db::ProjectManifest {
        panic!("no manifest fallback")
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        panic!("no Explorer fallback")
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        panic!("no history access")
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        panic!("no Catalog fallback")
    }
    fn session_saved_root_lease(
        &self,
        r: ProjectFullSavedReadRequest,
        _: u64,
    ) -> Result<ProjectSavedRootLease, ProjectSessionPortError> {
        let mut ids = SequenceIdGenerator::new(940_000);
        let author = ids.generate();
        Ok(ProjectSavedRootLease::for_test(
            r,
            db::AssetRevision {
                id: r.revision,
                asset_id: r.asset,
                parent: None,
                author,
                created_at: chrono::Utc::now(),
                message: "controlled".into(),
                blobs: vec![db::BlobReference {
                    role: "content".into(),
                    blob: db::BlobId::for_bytes(b"body"),
                    len: 4,
                }],
            },
            db::AssetKind::Blueprint,
            "qa".into(),
            ProjectDomainPersistenceDescriptor {
                canonical_codec: "qa",
                canonical_version: 1,
                working_schema: "qa",
                delta_version: 1,
                operations: &[],
                max_body_bytes: 1024,
                max_delta_bytes: 1024,
                max_paired_diff_bytes: 1024,
            },
            cell_permission::PrincipalContext::new(author),
            Arc::downgrade(&self.life),
        ))
    }
    fn validate_saved_root_lease<'a>(
        &'a self,
        _: &'a ProjectSavedRootLease,
        _: &'a OperationContext,
        m: &'a mut ProjectSavedDocumentReadMeter,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            if !self.allowed.load(Ordering::SeqCst) {
                return Err(error(ProjectSessionErrorCode::PermissionDenied, "revoked"));
            }
            if self.stale.load(Ordering::SeqCst) {
                return Err(error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "retired lifecycle",
                ));
            }
            m.source_phase()?;
            Ok(())
        })
    }
    fn read_saved_root_full<'a>(
        &'a self,
        l: &'a ProjectSavedRootLease,
        _: &'a OperationContext,
        _: &'a mut ProjectSavedDocumentReadMeter,
    ) -> ProjectSessionFuture<'a, ProjectResourceBlob> {
        Box::pin(async move {
            self.fetches.fetch_add(1, Ordering::SeqCst);
            if self.pending.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            let s = l.source();
            let mut response = ProjectResourceBlob {
                project: s.project,
                project_revision: s.observed_published_revision,
                asset: s.asset,
                revision: s.revision,
                role: "content".into(),
                blob: s.content_hash,
                bytes: if self.corrupt.load(Ordering::SeqCst) {
                    b"evil".to_vec()
                } else {
                    b"body".to_vec()
                },
            };
            let mut ids = SequenceIdGenerator::new(950_000);
            match self.mismatch.load(Ordering::SeqCst) {
                1 => response.project = ids.generate(),
                2 => response.asset = ids.generate(),
                3 => response.revision = ids.generate(),
                4 => response.role = "thumbnail".into(),
                5 => response.blob = db::BlobId::for_bytes(b"other"),
                6 => response.bytes.push(0),
                _ => {}
            }
            Ok(response)
        })
    }
}
#[test]
fn default_port_and_cancel_have_no_fallback() {
    assert_eq!(
        ProjectFullSavedReader::open(
            &UnsupportedPort,
            request(),
            limits(),
            OperationContext::default()
        )
        .err()
        .unwrap()
        .code(),
        ProjectSessionErrorCode::Unsupported
    );
    let c = OperationContext::default();
    c.cancellation.cancel();
    assert_eq!(
        ProjectFullSavedReader::open(&UnsupportedPort, request(), limits(), c)
            .err()
            .unwrap()
            .code(),
        ProjectSessionErrorCode::Cancelled
    );
}
#[test]
fn cache_reauthorizes_and_same_job_accumulates() {
    pollster::block_on(async {
        let p = ControlledPort::new();
        let mut r =
            ProjectFullSavedReader::open(&p, request(), limits(), OperationContext::default())
                .unwrap();
        assert_eq!(r.read_full().await.unwrap(), b"body");
        let a = r.usage();
        assert_eq!(r.read_full().await.unwrap(), b"body");
        let b = r.usage();
        assert_eq!(p.fetches.load(Ordering::SeqCst), 1);
        assert_eq!(b.cache_hits, 1);
        assert_eq!(b.logical_bytes_charged, 8);
        assert_eq!(b.source_check_attempts, 4);
        assert!(b.reference_work_bytes_charged > a.reference_work_bytes_charged);
        p.allowed.store(false, Ordering::SeqCst);
        assert_eq!(
            r.read_full().await.unwrap_err().code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        p.allowed.store(true, Ordering::SeqCst);
        p.stale.store(true, Ordering::SeqCst);
        assert_eq!(
            r.read_full().await.unwrap_err().code(),
            ProjectSessionErrorCode::RevisionConflict
        );
    });
}
#[test]
fn corrupt_response_never_installs_cache_and_failure_is_not_refunded() {
    pollster::block_on(async {
        let p = ControlledPort::new();
        p.corrupt.store(true, Ordering::SeqCst);
        let mut r =
            ProjectFullSavedReader::open(&p, request(), limits(), OperationContext::default())
                .unwrap();
        assert_eq!(
            r.read_full().await.unwrap_err().code(),
            ProjectSessionErrorCode::StorageUnavailable
        );
        let a = r.usage();
        assert_eq!(a.logical_bytes_charged, 4);
        assert_eq!(a.retained_bytes, 0);
        p.corrupt.store(false, Ordering::SeqCst);
        assert_eq!(r.read_full().await.unwrap(), b"body");
        assert_eq!(r.usage().payload_fetch_attempts, 2);
        assert_eq!(r.usage().logical_bytes_charged, 8);
    });
}
#[test]
fn polling_then_dropping_full_future_keeps_job_debits() {
    use std::{
        future::Future,
        task::{Context, Poll, Wake, Waker},
    };
    struct Noop;
    impl Wake for Noop {
        fn wake(self: Arc<Self>) {}
    }
    let p = ControlledPort::new();
    p.pending.store(true, Ordering::SeqCst);
    let mut r =
        ProjectFullSavedReader::open(&p, request(), limits(), OperationContext::default()).unwrap();
    let w = Waker::from(Arc::new(Noop));
    let mut cx = Context::from_waker(&w);
    let mut f = Box::pin(r.read_full());
    assert!(matches!(f.as_mut().poll(&mut cx), Poll::Pending));
    drop(f);
    let a = r.usage();
    assert_eq!(a.full_requests, 1);
    assert_eq!(a.payload_fetch_attempts, 1);
    assert_eq!(a.logical_bytes_charged, 4);
    assert_eq!(a.retained_bytes, 0);
    assert!(a.reference_work_bytes_charged > 0);
    p.pending.store(false, Ordering::SeqCst);
    assert_eq!(pollster::block_on(r.read_full()).unwrap(), b"body");
    assert_eq!(r.usage().logical_bytes_charged, 8);
}
#[test]
fn logical_limit_and_overflow_refuse_before_payload() {
    pollster::block_on(async {
        let p = ControlledPort::new();
        let mut l = limits();
        l.full.max_logical_bytes = 4;
        let mut r =
            ProjectFullSavedReader::open(&p, request(), l, OperationContext::default()).unwrap();
        r.read_full().await.unwrap();
        assert_eq!(
            r.read_full().await.unwrap_err().code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        assert_eq!(r.usage().payload_fetch_attempts, 1);
        assert!(crate::document_read_meter::buffer_bound(u64::MAX).is_err());
    });
}

#[test]
fn storage_ledger_accounts_success_failure_metadata_and_denies_all_writes() {
    use cell_storage::{
        AsyncStorage, ByteRange, MemoryStorage, Storage, StorageMutation, StorageScheme,
        VirtualPath,
    };
    pollster::block_on(async {
        let backend = MemoryStorage::default();
        let path = VirtualPath::new(StorageScheme::Project, "saved/body").unwrap();
        let dst = VirtualPath::new(StorageScheme::Project, "saved/dst").unwrap();
        backend
            .write_atomic(&path, b"body", &OperationContext::default())
            .unwrap();
        let mut l = limits();
        l.max_storage_read_requests = 2;
        l.max_storage_metadata_requests = 1;
        l.max_storage_reserved_bytes = 8;
        let meter = ProjectSavedDocumentReadMeter::new(&l).unwrap();
        let outer = OperationContext::default();
        let view = meter.storage(&backend, &outer);
        let nested = OperationContext::default().with_budget(4);
        assert_eq!(view.read_async(&path, &nested).await.unwrap(), b"body");
        assert!(view.metadata_async(&path).await.is_ok());
        assert!(view.metadata_async(&path).await.is_err());
        let missing = VirtualPath::new(StorageScheme::Project, "missing").unwrap();
        assert!(view.read_async(&missing, &nested).await.is_err());
        let a = meter.snapshot();
        assert_eq!(a.storage_read_attempts, 2);
        assert_eq!(a.storage_metadata_attempts, 2);
        assert_eq!(a.storage_reserved_bytes, 8);
        assert_eq!(a.backend_returned_bytes, 4);
        assert!(view.read_async(&path, &nested).await.is_err());
        assert_eq!(meter.snapshot().storage_read_attempts, 3);
        assert!(
            view.write_atomic_async(&path, b"evil", &nested)
                .await
                .is_err()
        );
        assert!(
            view.apply_batch_atomic_async(
                &[StorageMutation::Remove { path: path.clone() }],
                &nested
            )
            .await
            .is_err()
        );
        assert!(view.copy_async(&path, &dst, &nested).await.is_err());
        assert!(view.move_path_async(&path, &dst, &nested).await.is_err());
        assert!(view.remove_async(&path).await.is_err());
        assert!(view.flush_async(StorageScheme::Project).await.is_err());
        assert!(view.list_async(&path).await.is_err());
        assert!(
            view.read_range_async(&path, ByteRange::new(0, 1), &nested)
                .await
                .is_err()
        );
        assert_eq!(
            backend.read(&path, &OperationContext::default()).unwrap(),
            b"body"
        );
    });
}
#[test]
fn source_phase_charges_before_failure_and_never_resets() {
    let mut l = limits();
    l.max_reference_work_bytes = 1;
    let mut m = ProjectSavedDocumentReadMeter::new(&l).unwrap();
    assert!(m.source_phase().is_err());
    let a = m.snapshot();
    assert_eq!(a.source_check_attempts, 1);
    assert!(a.reference_logical_io_bytes_charged > 0);
    assert!(m.source_phase().is_err());
    let b = m.snapshot();
    assert_eq!(b.source_check_attempts, 2);
    assert!(b.reference_logical_io_bytes_charged > a.reference_logical_io_bytes_charged);
}

#[test]
fn every_exact_response_identity_and_length_is_checked_before_cache() {
    pollster::block_on(async {
        for mismatch in 1..=6 {
            let p = ControlledPort::new();
            p.mismatch.store(mismatch, Ordering::SeqCst);
            let mut r =
                ProjectFullSavedReader::open(&p, request(), limits(), OperationContext::default())
                    .unwrap();
            assert_eq!(
                r.read_full().await.unwrap_err().code(),
                ProjectSessionErrorCode::RevisionConflict,
                "response mismatch {mismatch}"
            );
            assert_eq!(r.usage().retained_bytes, 0);
            assert_eq!(r.usage().logical_bytes_charged, 4);
        }
    });
}

use cell_storage::{
    AsyncStorage, ByteRange, MemoryStorage, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageScheme, VirtualPath,
};
#[derive(Default)]
struct TokenStore {
    memory: MemoryStorage,
    reads: AtomicUsize,
    metadata: AtomicUsize,
}
impl Storage for TokenStore {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.memory.capabilities(s)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        c.cancellation.cancel();
        self.memory.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.memory.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.memory.write_atomic(p, b, c)
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.metadata.fetch_add(1, Ordering::Relaxed);
        self.memory.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.memory.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.memory.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.memory.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.memory.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.memory.flush(s)
    }
}

#[test]
fn original_job_token_reaches_backend_even_when_nested_context_is_default() {
    pollster::block_on(async {
        let backend = TokenStore::default();
        let path = VirtualPath::new(StorageScheme::Project, "token").unwrap();
        backend
            .memory
            .write_atomic(&path, b"body", &OperationContext::default())
            .unwrap();
        let meter = ProjectSavedDocumentReadMeter::new(&limits()).unwrap();
        let original = OperationContext::default();
        let view = meter.storage(&backend, &original);
        let nested = OperationContext::default().with_budget(4);
        assert!(view.read_async(&path, &nested).await.is_err());
        assert!(
            original.check(0).is_err(),
            "backend cancelled original job token"
        );
        assert!(nested.check(0).is_ok(), "nested token is independent");
        assert_eq!(meter.snapshot().storage_reserved_bytes, 4);
        assert_eq!(meter.snapshot().storage_read_attempts, 1);
    });
}
