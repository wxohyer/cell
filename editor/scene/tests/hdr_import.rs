//! Formal HDR Host bridge: real codec/staging/Project authority. No renderer or GUI fixtures.
#![cfg(not(target_arch = "wasm32"))]
#[path = "support/current_project.rs"]
mod current_project;
use cell_3d::{
    asset::*,
    import_record::{IMPORT_RECORD_KIND, ImportRecord},
    provenance::{SourceIdentity, SourceObjectIdentity},
};
use cell_3d_tools::HdrTextureOptions;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{
    AssetKind, AssetPath, BlobId, ProjectManifest, ProjectWorkspace, ResourceCatalog,
    ResourceRepository,
};
use scene_editor::{
    HdrImportError, HdrImportTarget, ImportRecordAdapter, ProjectHdrTextureImport,
    ThreeDResourceAdapter,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::Path,
    sync::Arc,
};

async fn open(root: &Path, mode: ProjectAccessMode) -> DesktopProjectSession {
    let session = DesktopProjectSession::open(root, mode).await.unwrap();
    session
        .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ImportRecordAdapter::new()))
        .unwrap();
    session
}
async fn fixture() -> (tempfile::TempDir, DesktopProjectSession) {
    let tmp = tempfile::Builder::new()
        .prefix("hdr-bridge-")
        .tempdir()
        .unwrap();
    let root = tmp.path().join("HDR.cell");
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(81_918_010);
    let seed = NEXT.fetch_add(1000, std::sync::atomic::Ordering::Relaxed) as u128;
    let project = SequenceIdGenerator::new(seed).generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "HDR bridge")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let repo = ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "HDR bridge")
        .await
        .unwrap();
    let catalog = repo.catalog().clone();
    drop(repo);
    current_project::initialize_current(&root, catalog).await;
    let session = open(&root, ProjectAccessMode::Writable).await;
    (tmp, session)
}
fn source() -> Vec<u8> {
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
    bytes.extend([128, 64, 32, 130, 128, 16, 0, 133]);
    bytes
}
fn options() -> HdrTextureOptions {
    let mut o = HdrTextureOptions::new(
        SourceIdentity {
            project_namespace: "hdr-bridge-source".into(),
            object: SourceObjectIdentity::Persistent {
                id: "source-retained-hdr".into(),
            },
        },
        "Sources/studio.hdr",
    );
    o.limits.block_bytes = 16;
    o
}
fn target(session: &DesktopProjectSession) -> HdrImportTarget {
    HdrImportTarget {
        destination: ProjectEntryRef::Project {
            id: session.manifest().project_id,
        },
        texture_path: AssetPath::new("Studio.celltexture").unwrap(),
        record_path: AssetPath::new("Studio.cellimport").unwrap(),
    }
}
async fn content(
    session: &DesktopProjectSession,
    asset: db::AssetId,
    rev: db::AssetRevisionId,
    role: &str,
) -> Vec<u8> {
    session
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: session.manifest().project_id,
                asset,
                revision: rev,
                role: role.into(),
                max_bytes: 4 * 1024 * 1024,
                expected_project_revision: Some(session.revision()),
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
        .bytes
}
async fn verify(session: &DesktopProjectSession, original: &[u8]) {
    let catalog = session.current_catalog();
    assert_eq!(catalog.assets.len(), 2);
    let texture = catalog
        .assets
        .values()
        .find(|a| a.kind == AssetKind::Texture)
        .unwrap();
    let record = catalog
        .assets
        .values()
        .find(|a| a.kind == AssetKind::Custom(IMPORT_RECORD_KIND.into()))
        .unwrap();
    let texture_rev = texture.current_revision.unwrap();
    let record_rev = record.current_revision.unwrap();
    let texture_bytes = content(session, texture.id, texture_rev, "content").await;
    let texture_doc = AssetDocument::decode(&texture_bytes).unwrap();
    let AssetData::Texture(body) = &texture_doc.data else {
        panic!()
    };
    assert_eq!(body.format, PixelFormat::Rgba16Float);
    let mut pixel_blocks = BTreeMap::new();
    for b in &body.blocks {
        pixel_blocks.insert(
            b.role.clone(),
            content(session, texture.id, texture_rev, &b.role).await,
        );
    }
    let mip = body
        .decode_mip(0, 64, |block| {
            pixel_blocks.get(&block.role).map(Vec::as_slice)
        })
        .unwrap();
    assert_eq!(
        mip.bytes()[..8],
        [0x00, 0x40, 0x00, 0x3c, 0x00, 0x38, 0x00, 0x3c]
    );
    let record_bytes = content(session, record.id, record_rev, "content").await;
    let record_doc = ImportRecord::decode(&record_bytes).unwrap();
    assert_eq!(record_doc.recipe.format, "hdr.texture.v1");
    assert_eq!(record_doc.recipe.selected_scene, None);
    assert_eq!(record_doc.sources.len(), 1);
    assert_eq!(record_doc.source_map.mappings.len(), 1);
    assert_eq!(
        record_doc.references(),
        vec![AssetRef {
            asset: texture.id,
            revision: Some(texture_rev)
        }]
    );
    assert_eq!(record_doc.sources[0].digest, BlobId::for_bytes(original));
    let mut blocks = BTreeMap::new();
    for b in &record_doc.blocks {
        let bytes = content(session, record.id, record_rev, &b.role).await;
        record_doc.validate_blob(&b.role, &bytes).unwrap();
        blocks.insert(b.role.clone(), bytes);
    }
    let retained: Vec<u8> = record_doc.sources[0]
        .chunks
        .iter()
        .flat_map(|span| {
            blocks[&span.role][span.offset as usize..(span.offset + span.len) as usize]
                .iter()
                .copied()
        })
        .collect();
    assert_eq!(retained, original);
    assert_eq!(record_doc.report.statistics.output_assets, 1);
    assert_eq!(record_doc.recipe.sidecar.len(), 1);
    assert_eq!(
        record_doc.recipe.sidecar[0].locator,
        "file/Sources/studio.hdr"
    );
}
#[test]
fn hdr_texture_and_source_record_publish_once_with_complete_closure_undo_redo_save_reopen() {
    pollster::block_on(async {
        let (tmp, session) = fixture().await;
        let bytes = source();
        let before = session.history_state();
        let revision = session.revision();
        let job = ProjectHdrTextureImport::begin(
            &session,
            options(),
            target(&session),
            revision,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let plan = job.prepare(&session, &bytes).await.unwrap();
        assert_eq!(session.history_state(), before);
        assert!(session.current_catalog().assets.is_empty());
        assert_eq!(session.revision(), revision);
        assert_eq!(plan.preview().imported_assets.len(), 2);
        let applied = session.apply_prepared(plan).await.unwrap();
        assert_eq!(applied.status, ProjectCommandStatus::Applied);
        assert_eq!(session.history_state().undo_len, before.undo_len + 1);
        verify(&session, &bytes).await;
        assert_eq!(
            ProjectSessionCommandPort::execute_command(
                &session,
                ProjectCommand::Undo,
                "撤销HDR".into()
            )
            .await
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        assert!(session.current_catalog().assets.is_empty());
        assert_eq!(
            ProjectSessionCommandPort::execute_command(
                &session,
                ProjectCommand::Redo,
                "重做HDR".into()
            )
            .await
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        verify(&session, &bytes).await;
        ProjectSessionCommandPort::execute_command(
            &session,
            ProjectCommand::SaveAll,
            "保存HDR".into(),
        )
        .await
        .unwrap();
        drop(job);
        drop(session);
        let reopened = open(&tmp.path().join("HDR.cell"), ProjectAccessMode::Writable).await;
        verify(&reopened, &bytes).await;
        drop(reopened);
        let readonly = open(&tmp.path().join("HDR.cell"), ProjectAccessMode::ReadOnly).await;
        verify(&readonly, &bytes).await;
        let error = match ProjectHdrTextureImport::begin(
            &readonly,
            options(),
            target(&readonly),
            readonly.revision(),
            OperationContext::default(),
        )
        .await
        {
            Ok(_) => panic!("HDR operation must fail"),
            Err(error) => error,
        };
        assert!(
            matches!(error,HdrImportError::Session(ref error) if error.code()==ProjectSessionErrorCode::ReadOnly)
        );
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    CancelStage,
    FailStage,
    FailPrepare,
    FailCleanup,
    LostAppliedReply,
    CancelAfterApplied,
}
struct Probe<'a> {
    inner: &'a DesktopProjectSession,
    fault: Fault,
    stages: Cell<usize>,
    cancels: Cell<usize>,
    applies: Cell<usize>,
    run: RefCell<Option<ImportRun>>,
    context: RefCell<Option<OperationContext>>,
}
impl<'a> Probe<'a> {
    fn new(inner: &'a DesktopProjectSession, fault: Fault) -> Self {
        Self {
            inner,
            fault,
            stages: Cell::new(0),
            cancels: Cell::new(0),
            applies: Cell::new(0),
            run: RefCell::new(None),
            context: RefCell::new(None),
        }
    }
}
impl ProjectSessionQueryPort for Probe<'_> {
    fn manifest(&self) -> &ProjectManifest {
        self.inner.manifest()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        ProjectSessionQueryPort::current_explorer_snapshot(self.inner)
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        Ok(self.inner.current_catalog())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.inner.history_state())
    }
}
impl ProjectSessionAdapterPort for Probe<'_> {
    fn register_domain_adapter(
        &self,
        a: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        ProjectSessionAdapterPort::register_domain_adapter(self.inner, a)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        ProjectSessionAdapterPort::registered_domain_adapter_count(self.inner)
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        ProjectSessionAdapterPort::registered_domain_names(self.inner)
    }
}
impl ProjectSessionExternalPort for Probe<'_> {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        ProjectSessionExternalPort::reload_external_changes(self.inner)
    }
}
impl ProjectSessionCommandPort for Probe<'_> {
    fn execute_command<'a>(
        &'a self,
        _: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        panic!("bridge must never execute or apply by itself")
    }
    fn begin_import(
        &self,
        b: ImportBudget,
        r: ProjectRevision,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ImportRun> {
        Box::pin(async move {
            let run = self.inner.begin_import(b, r, c.clone()).await?;
            *self.context.borrow_mut() = Some(c);
            *self.run.borrow_mut() = Some(run.clone());
            Ok(run)
        })
    }
    fn stage_import_blob<'a>(
        &'a self,
        r: &'a ImportRun,
        b: &'a [u8],
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, StagedBlob> {
        Box::pin(async move {
            self.stages.set(self.stages.get() + 1);
            if self.fault == Fault::FailStage && self.stages.get() == 2 {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::StorageUnavailable,
                    "stage HDR",
                    "injected stage failure",
                ));
            }
            let out = self.inner.stage_import_blob(r, b, c.clone()).await?;
            if self.fault == Fault::CancelStage && self.stages.get() == 1 {
                c.cancellation.cancel();
            }
            Ok(out)
        })
    }
    fn seal_import<'a>(
        &'a self,
        r: &'a ImportRun,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SealedImport> {
        self.inner.seal_import(r, c)
    }
    fn cancel_import<'a>(
        &'a self,
        r: &'a ImportRun,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            self.cancels.set(self.cancels.get() + 1);
            assert!(!c.cancellation.is_cancelled());
            if self.fault == Fault::FailCleanup {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::StorageUnavailable,
                    "cancel HDR",
                    "injected cleanup failure",
                ));
            }
            self.inner.cancel_import(r, c).await
        })
    }
    fn prepare_import_graph(
        &self,
        s: SealedImport,
        g: ImportCandidateGraph,
        d: ProjectEntryRef,
        l: String,
        r: ProjectRevision,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
        Box::pin(async move {
            if self.fault == Fault::FailPrepare || self.fault == Fault::FailCleanup {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::InvalidRequest,
                    "prepare HDR",
                    "injected prepare failure",
                ));
            }
            assert_eq!(g.assets.len(), 2);
            assert!(
                !g.assets
                    .iter()
                    .any(|a| a.kind == AssetKind::Model || a.kind == AssetKind::Prefab)
            );
            self.inner.prepare_import_graph(s, g, d, l, r, c).await
        })
    }
    fn apply_prepared(
        &self,
        p: ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            self.applies.set(self.applies.get() + 1);
            let result = self.inner.apply_prepared(p).await?;
            if self.fault == Fault::LostAppliedReply {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Transport,
                    "apply HDR",
                    "lost applied reply",
                ));
            }
            if self.fault == Fault::CancelAfterApplied {
                self.context
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .cancellation
                    .cancel();
            }
            Ok(result)
        })
    }
}
#[test]
fn cancellation_codec_sink_and_prepare_failures_cancel_fresh_context_and_never_publish() {
    pollster::block_on(async {
        for fault in [
            Fault::CancelStage,
            Fault::FailStage,
            Fault::FailPrepare,
            Fault::FailCleanup,
        ] {
            let (_tmp, s) = fixture().await;
            let p = Probe::new(&s, fault);
            let before = s.history_state();
            let job = ProjectHdrTextureImport::begin(
                &p,
                options(),
                target(&s),
                s.revision(),
                OperationContext::default(),
            )
            .await
            .unwrap();
            let error = job
                .prepare(&p, &source())
                .await
                .err()
                .expect("HDR operation must fail");
            assert_eq!(p.cancels.get(), 1);
            assert_eq!(p.applies.get(), 0);
            assert_eq!(s.history_state(), before);
            assert!(s.current_catalog().assets.is_empty());
            if fault == Fault::FailCleanup {
                assert!(matches!(error, HdrImportError::Cleanup { .. }));
                job.cancel(&s).await.unwrap();
            }
        }
        let (_tmp, s) = fixture().await;
        let p = Probe::new(&s, Fault::None);
        let job = ProjectHdrTextureImport::begin(
            &p,
            options(),
            target(&s),
            s.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert!(job.prepare(&p, b"not HDR").await.is_err());
        assert_eq!(p.stages.get(), 0);
        assert_eq!(p.cancels.get(), 1);
    })
}
#[test]
fn unknown_applied_reply_and_late_cancel_never_implicitly_cancel_or_replay() {
    pollster::block_on(async {
        for fault in [Fault::LostAppliedReply, Fault::CancelAfterApplied] {
            let (_tmp, s) = fixture().await;
            let p = Probe::new(&s, fault);
            let job = ProjectHdrTextureImport::begin(
                &p,
                options(),
                target(&s),
                s.revision(),
                OperationContext::default(),
            )
            .await
            .unwrap();
            let plan = job.prepare(&p, &source()).await.unwrap();
            let result = p.apply_prepared(plan).await;
            if fault == Fault::LostAppliedReply {
                assert!(result.is_err());
            } else {
                assert_eq!(result.unwrap().status, ProjectCommandStatus::Applied);
            }
            assert_eq!(p.applies.get(), 1);
            assert_eq!(p.cancels.get(), 0);
            drop(job);
            assert_eq!(p.cancels.get(), 0);
            verify(&s, &source()).await;
        }
    })
}
#[test]
fn frozen_revision_and_output_path_conflict_fail_without_rebase_or_partial_publication() {
    pollster::block_on(async {
        let (_tmp, s) = fixture().await;
        let old = s.revision();
        let job = ProjectHdrTextureImport::begin(
            &s,
            options(),
            target(&s),
            old,
            OperationContext::default(),
        )
        .await
        .unwrap();
        ProjectSessionCommandPort::execute_command(
            &s,
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: s.manifest().project_id,
                },
                name: "Other".into(),
            },
            "目录变化".into(),
        )
        .await
        .unwrap();
        let err = job
            .prepare(&s, &source())
            .await
            .err()
            .expect("HDR operation must fail");
        assert!(
            matches!(err,HdrImportError::Session(ref e) if e.code()==ProjectSessionErrorCode::RevisionConflict)
        );
        assert!(s.current_catalog().assets.is_empty());
        let job = ProjectHdrTextureImport::begin(
            &s,
            options(),
            target(&s),
            s.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let plan = job.prepare(&s, &source()).await.unwrap();
        s.apply_prepared(plan).await.unwrap();
        let before = s.history_state();
        let again = ProjectHdrTextureImport::begin(
            &s,
            options(),
            target(&s),
            s.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert!(again.prepare(&s, &source()).await.is_err());
        assert_eq!(s.history_state(), before);
        verify(&s, &source()).await;
    })
}
