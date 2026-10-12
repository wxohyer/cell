//! Independent Texture roots use real Project imports and the shared authorized loader.
#![cfg(not(target_arch = "wasm32"))]
#[path = "support/current_project.rs"]
mod current_project;

use cell_3d::{asset::*, display::ResourceDemand, projection::ResourceVersion};
use cell_3d_tools::HdrTextureOptions;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::resource_cache::ResourceCache;
use scene_editor::{
    AssetResourceSnapshot, HdrImportTarget, ImportRecordAdapter, ProjectHdrTextureImport,
    SceneSnapshotLimits, SceneSnapshotRequest, TextureSnapshotDemand, ThreeDResourceAdapter,
};
use std::sync::Arc;

async fn fixture() -> (tempfile::TempDir, DesktopProjectSession, ResourceVersion) {
    let tmp = tempfile::Builder::new()
        .prefix("texture-root-")
        .tempdir()
        .unwrap();
    let root = tmp.path().join("Texture.cell");
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(81_929_010);
    let seed = NEXT.fetch_add(1000, std::sync::atomic::Ordering::Relaxed) as u128;
    let project = SequenceIdGenerator::new(seed).generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "Texture root")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let repo = ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "Texture root")
        .await
        .unwrap();
    let catalog = repo.catalog().clone();
    drop(repo);
    current_project::initialize_current(&root, catalog).await;
    let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
        .await
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ImportRecordAdapter::new()))
        .unwrap();
    let options = HdrTextureOptions::new(
        cell_3d::provenance::SourceIdentity {
            project_namespace: "texture-root-test".into(),
            object: cell_3d::provenance::SourceObjectIdentity::Persistent {
                id: "source-hdr".into(),
            },
        },
        "Studio.hdr",
    );
    let revision = ProjectRevision::new(session.current_explorer_snapshot().generation);
    let job = ProjectHdrTextureImport::begin(
        &session,
        options,
        HdrImportTarget {
            destination: ProjectEntryRef::Project { id: project },
            texture_path: AssetPath::new("Studio.celltexture").unwrap(),
            record_path: AssetPath::new("Studio.cellimport").unwrap(),
        },
        revision,
        OperationContext::default(),
    )
    .await
    .unwrap();
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
    bytes.extend([128, 64, 32, 130, 128, 16, 0, 133]);
    let plan = job.prepare(&session, &bytes).await.unwrap();
    assert_eq!(
        session.apply_prepared(plan).await.unwrap().status,
        ProjectCommandStatus::Applied
    );
    let catalog = session.current_catalog();
    let asset = catalog
        .assets
        .values()
        .find(|a| a.kind == AssetKind::Texture)
        .unwrap();
    let version = ResourceVersion {
        asset: asset.id,
        revision: asset.current_revision.unwrap(),
    };
    (tmp, session, version)
}
fn request(session: &DesktopProjectSession) -> SceneSnapshotRequest {
    SceneSnapshotRequest {
        project: session.manifest().project_id,
        revision: ProjectRevision::new(session.current_explorer_snapshot().generation),
        limits: SceneSnapshotLimits::default(),
        context: OperationContext::default(),
    }
}

#[test]
fn independent_hdr_texture_metadata_pixels_and_warm_cache_keep_exact_identity() {
    pollster::block_on(async {
        let (tmp, session, root) = fixture().await;
        let before = session.current_explorer_snapshot().generation;
        let cache = Arc::new(ResourceCache::default());
        let mut metadata_request = request(&session);
        metadata_request.limits.max_resource_bytes = 0;
        let metadata = AssetResourceSnapshot::load_texture(
            &session,
            root,
            metadata_request,
            None,
            TextureSnapshotDemand::Metadata,
            Some(cache.clone()),
        )
        .await
        .unwrap();
        assert_eq!(metadata.root, root);
        assert_eq!(metadata.kind, AssetKind::Texture);
        assert_eq!(metadata.textures[&root].format, PixelFormat::Rgba16Float);
        assert!(
            metadata.models.is_empty()
                && metadata.materials.is_empty()
                && metadata.effects.is_empty()
        );
        assert!(metadata.blocks.is_empty());
        assert_eq!(metadata.stats.resource_bytes_read, 0);
        assert!(
            metadata
                .prepared
                .mips(root, &metadata.textures[&root])
                .is_none()
        );
        let pixels = AssetResourceSnapshot::load_texture(
            &session,
            root,
            request(&session),
            Some(&metadata),
            TextureSnapshotDemand::Pixels,
            Some(cache.clone()),
        )
        .await
        .unwrap();
        assert_eq!(pixels.stats.unique_resource_bytes, 16);
        let proof = pixels.prepared.mips(root, &pixels.textures[&root]).unwrap();
        assert_eq!(proof[0].format(), PixelFormat::Rgba16Float);
        assert_eq!(
            proof[0].bytes()[..8],
            [0x00, 0x40, 0x00, 0x3c, 0x00, 0x38, 0x00, 0x3c]
        );
        let warm = AssetResourceSnapshot::load_texture(
            &session,
            root,
            request(&session),
            Some(&pixels),
            TextureSnapshotDemand::Pixels,
            Some(cache),
        )
        .await
        .unwrap();
        assert_eq!(warm.root, root);
        assert!(warm.stats.descriptor_bytes_read > 0);
        assert_eq!(warm.stats.resource_bytes_read, 0);
        assert_eq!(warm.stats.reused_resource_bytes, 16);
        assert!(Arc::ptr_eq(
            &proof,
            &warm.prepared.mips(root, &warm.textures[&root]).unwrap()
        ));
        assert_eq!(session.current_explorer_snapshot().generation, before);
        drop(session);
        let readonly = DesktopProjectSession::open(
            &tmp.path().join("Texture.cell"),
            ProjectAccessMode::ReadOnly,
        )
        .await
        .unwrap();
        readonly
            .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
            .unwrap();
        readonly
            .register_domain_adapter(Arc::new(ImportRecordAdapter::new()))
            .unwrap();
        let reopened = AssetResourceSnapshot::load_texture(
            &readonly,
            root,
            request(&readonly),
            None,
            TextureSnapshotDemand::Pixels,
            Some(Arc::new(ResourceCache::default())),
        )
        .await
        .unwrap();
        assert_eq!(reopened.root, root);
        assert_eq!(
            reopened
                .prepared
                .mips(root, &reopened.textures[&root])
                .unwrap()[0]
                .bytes(),
            proof[0].bytes()
        );
    });
}

#[test]
fn independent_texture_rejects_ambiguous_demand_missing_pin_budget_and_cancel() {
    pollster::block_on(async {
        let (_tmp, session, root) = fixture().await;
        let error = AssetResourceSnapshot::load_with_demand(
            &session,
            root,
            AssetKind::Texture,
            request(&session),
            None,
            ResourceDemand::UNLIT,
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::InvalidRequest);
        let wrong_kind = AssetResourceSnapshot::load(
            &session,
            root,
            AssetKind::Material,
            request(&session),
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(wrong_kind.code(), ProjectSessionErrorCode::InvalidRequest);
        let mut ids = SequenceIdGenerator::new(91_929_010);
        let missing = ResourceVersion {
            revision: ids.generate(),
            ..root
        };
        assert!(
            AssetResourceSnapshot::load_texture(
                &session,
                missing,
                request(&session),
                None,
                TextureSnapshotDemand::Metadata,
                None
            )
            .await
            .is_err()
        );
        let mut limited = request(&session);
        limited.limits.max_resource_bytes = 0;
        let error = AssetResourceSnapshot::load_texture(
            &session,
            root,
            limited,
            None,
            TextureSnapshotDemand::Pixels,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::BudgetExceeded);
        let cancelled = request(&session);
        cancelled.context.cancellation.cancel();
        let error = AssetResourceSnapshot::load_texture(
            &session,
            root,
            cancelled,
            None,
            TextureSnapshotDemand::Metadata,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::Cancelled);
    });
}
