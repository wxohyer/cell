//! HDR ImportRecord protocol and Project closure. Real codec/Host bridge, no renderer or GUI.
#![cfg(not(target_arch = "wasm32"))]
#[path = "support/current_project.rs"]
mod current_project;

use cell_3d::{
    asset::*,
    import_record::*,
    provenance::{SourceIdentity, SourceObjectIdentity},
};
use cell_3d_tools::{BlobSink, HdrTextureOptions, ImportControl, ImportFuture, import_hdr_texture};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{
    AssetId, AssetKind, AssetPath, AssetRevisionId, BlobId, ProjectManifest, ProjectWorkspace,
    ResourceRepository,
};
use scene_editor::{
    HdrImportTarget, ImportRecordAdapter, ProjectHdrTextureImport, ThreeDResourceAdapter,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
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
async fn fixture() -> (tempfile::TempDir, PathBuf, DesktopProjectSession) {
    static NEXT: AtomicU64 = AtomicU64::new(19_711_000);
    let seed = NEXT.fetch_add(1000, Ordering::Relaxed) as u128;
    let tmp = tempfile::Builder::new()
        .prefix("hdr-record-")
        .tempdir()
        .unwrap();
    let root = tmp.path().join("Record.cell");
    let project = SequenceIdGenerator::new(seed).generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "HDR Record")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let repo = ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "HDR Record")
        .await
        .unwrap();
    let catalog = repo.catalog().clone();
    drop(repo);
    current_project::initialize_current(&root, catalog).await;
    let session = open(&root, ProjectAccessMode::Writable).await;
    (tmp, root, session)
}
fn source() -> Vec<u8> {
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
    bytes.extend_from_slice(&[128, 64, 32, 130, 128, 16, 0, 133]);
    bytes
}
fn options() -> HdrTextureOptions {
    let mut options = HdrTextureOptions::new(
        SourceIdentity {
            project_namespace: "record-source".into(),
            object: SourceObjectIdentity::Persistent {
                id: "host-maintained-file".into(),
            },
        },
        "Sources/studio.hdr",
    );
    options.limits.block_bytes = 16;
    options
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
async fn publish(session: &DesktopProjectSession) -> (AssetId, AssetId) {
    let catalog = session.current_catalog();
    let history = session.history_state();
    let revision = session.revision();
    let job = ProjectHdrTextureImport::begin(
        session,
        options(),
        target(session),
        revision,
        OperationContext::default(),
    )
    .await
    .unwrap();
    let plan = job.prepare(session, &source()).await.unwrap();
    assert_eq!(plan.preview().imported_assets.len(), 2);
    assert_eq!(session.current_catalog(), catalog);
    assert_eq!(session.history_state(), history);
    assert_eq!(session.revision(), revision);
    let ids = plan.preview().imported_assets.clone();
    let result = session.apply_prepared(plan).await.unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    assert_eq!(session.history_state().undo_len, history.undo_len + 1);
    (
        ids[&CandidateAssetKey::new("hdr-texture").unwrap()].asset,
        ids[&CandidateAssetKey::new("hdr-source-record").unwrap()].asset,
    )
}
async fn role(
    session: &DesktopProjectSession,
    asset: AssetId,
    revision: AssetRevisionId,
    role: &str,
) -> Vec<u8> {
    let catalog = session.current_catalog();
    let blob = catalog.revisions[&revision]
        .blobs
        .iter()
        .find(|b| b.role == role)
        .unwrap();
    let read = session
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: catalog.project_id,
                asset,
                revision,
                role: role.into(),
                max_bytes: blob.len,
                expected_project_revision: Some(session.revision()),
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        (read.project, read.asset, read.revision),
        (catalog.project_id, asset, revision)
    );
    assert_eq!(read.blob, blob.blob);
    assert_eq!(BlobId::for_bytes(&read.bytes), blob.blob);
    assert_eq!(read.bytes.len() as u64, blob.len);
    read.bytes
}
#[derive(Clone, Debug, PartialEq)]
struct View {
    record: ImportRecord,
    source: Vec<u8>,
    pixels: Vec<u8>,
    texture: TextureAsset,
}
async fn view(session: &DesktopProjectSession, record_id: AssetId) -> View {
    let catalog = session.current_catalog();
    let rev = catalog.assets[&record_id].current_revision.unwrap();
    let record = ImportRecord::decode(&role(session, record_id, rev, "content").await).unwrap();
    record
        .validate_blob_manifest(
            &catalog.revisions[&rev]
                .blobs
                .iter()
                .filter(|b| b.role != "content")
                .cloned()
                .collect::<Vec<_>>(),
        )
        .unwrap();
    assert_eq!(record.recipe.format, HDR_TEXTURE_RECIPE);
    assert_eq!(record.recipe.selected_scene, None);
    assert_eq!(record.recipe.sidecar.len(), 1);
    assert_eq!(record.recipe.sidecar[0].locator, "file/Sources/studio.hdr");
    assert_eq!(record.sources.len(), 1);
    let mut blocks = BTreeMap::new();
    for block in &record.blocks {
        let bytes = role(session, record_id, rev, &block.role).await;
        record.validate_blob(&block.role, &bytes).unwrap();
        blocks.insert(block.role.clone(), bytes);
    }
    let original: Vec<_> = record.sources[0]
        .chunks
        .iter()
        .flat_map(|span| {
            blocks[&span.role][span.offset as usize..(span.offset + span.len) as usize]
                .iter()
                .copied()
        })
        .collect();
    assert_eq!(original, source());
    assert_eq!(BlobId::for_bytes(&original), record.sources[0].digest);
    assert_eq!(record.sources[0].len, original.len() as u64);
    assert_eq!(record.report.statistics.input_objects, 1);
    assert_eq!(record.report.statistics.output_assets, 1);
    let references = ImportRecordAdapter::new()
        .referenced_assets(&record.encode().unwrap())
        .unwrap();
    assert_eq!(references.len(), 1);
    assert_eq!(references[0].expected_kind, Some(AssetKind::Texture));
    let reference = record.references()[0];
    let texture_revision = reference.revision.unwrap();
    assert_eq!(catalog.assets[&reference.asset].kind, AssetKind::Texture);
    assert_eq!(
        catalog.revisions[&texture_revision].asset_id,
        reference.asset
    );
    let doc =
        AssetDocument::decode(&role(session, reference.asset, texture_revision, "content").await)
            .unwrap();
    let AssetData::Texture(texture) = doc.data else {
        panic!("Texture baseline")
    };
    let mut pixels = BTreeMap::new();
    for block in &texture.blocks {
        pixels.insert(
            block.role.clone(),
            role(session, reference.asset, texture_revision, &block.role).await,
        );
    }
    let proof = texture
        .decode_verified_mips(texture.mip_output_bytes().unwrap(), |b| {
            pixels.get(&b.role).map(Vec::as_slice)
        })
        .unwrap();
    assert_eq!(proof[0].format(), PixelFormat::Rgba16Float);
    View {
        record,
        source: original,
        pixels: proof[0].bytes().to_vec(),
        texture,
    }
}
fn same_retained_content(before: &View, after: &View) {
    assert_eq!(after.source, before.source);
    assert_eq!(after.pixels, before.pixels);
    assert_eq!(after.texture, before.texture);
    assert_eq!(after.record.recipe, before.record.recipe);
    assert_eq!(after.record.sources, before.record.sources);
    assert_eq!(after.record.blocks, before.record.blocks);
    assert_eq!(after.record.report.importer, before.record.report.importer);
    assert_eq!(
        after.record.report.statistics,
        before.record.report.statistics
    );
    assert_eq!(after.record.report.warnings, before.record.report.warnings);
    assert_eq!(
        after.record.source_map.mappings[0].source,
        before.record.source_map.mappings[0].source
    );
    assert_eq!(
        after.record.report.outcomes[0].losses,
        before.record.report.outcomes[0].losses
    );
}

#[test]
fn hdr_source_record_and_texture_share_one_transaction_and_retain_exact_source_through_copy_package_reopen()
 {
    pollster::block_on(async {
        let (_tmp, root, session) = fixture().await;
        let (texture, record) = publish(&session).await;
        let original = view(&session, record).await;
        assert_eq!(session.current_catalog().assets.len(), 2);
        assert_eq!(original.record.references()[0].asset, texture);
        assert_eq!(
            session
                .execute_command(ProjectCommand::Undo, "Undo complete HDR import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(session.current_catalog().assets.is_empty());
        assert_eq!(
            session
                .execute_command(ProjectCommand::Redo, "Redo complete HDR import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(view(&session, record).await, original);
        let before = session.current_catalog();
        let history = session.history_state();
        let deleted = session
            .execute_command(
                ProjectCommand::DeleteEntries {
                    targets: vec![ProjectEntryRef::Asset { id: texture }],
                },
                "Texture is retained baseline",
            )
            .unwrap();
        assert_eq!(deleted.status, ProjectCommandStatus::Rejected);
        assert_eq!(session.current_catalog(), before);
        assert_eq!(session.history_state(), history);
        let ids: BTreeSet<_> = before.assets.keys().copied().collect();
        let duplicate = session
            .execute_command(
                ProjectCommand::DuplicateAssets {
                    assets: vec![texture, record],
                    destination: ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                },
                "Copy HDR source and baseline",
            )
            .unwrap();
        assert_eq!(
            duplicate.status,
            ProjectCommandStatus::Applied,
            "{duplicate:?}"
        );
        let after = session.current_catalog();
        let new: Vec<_> = after
            .assets
            .values()
            .filter(|a| !ids.contains(&a.id))
            .collect();
        assert_eq!(new.len(), 2);
        let copied_texture = new
            .iter()
            .find(|a| a.kind == AssetKind::Texture)
            .unwrap()
            .id;
        let copied_record = new
            .iter()
            .find(|a| a.kind == AssetKind::Custom(IMPORT_RECORD_KIND.into()))
            .unwrap()
            .id;
        let copied = view(&session, copied_record).await;
        same_retained_content(&original, &copied);
        assert_eq!(copied.record.references()[0].asset, copied_texture);
        assert_ne!(copied.record.references(), original.record.references());
        let texture_only = export_resource_package(
            &session,
            &[ProjectEntryRef::Asset { id: texture }],
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            texture_only.asset_count, 1,
            "Texture selection must not gain glTF/HDR reverse companions"
        );
        let package = export_resource_package(
            &session,
            &[ProjectEntryRef::Asset { id: record }],
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(package.asset_count, 2);
        let (_target_tmp, target_root, target) = fixture().await;
        let imported = import_resource_package(
            &target,
            &package.bytes,
            ProjectEntryRef::Project {
                id: target.manifest().project_id,
            },
            target.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            imported.status,
            ProjectCommandStatus::Applied,
            "{imported:?}"
        );
        let catalog = target.current_catalog();
        assert_eq!(catalog.assets.len(), 2);
        let target_record = catalog
            .assets
            .values()
            .find(|a| a.kind == AssetKind::Custom(IMPORT_RECORD_KIND.into()))
            .unwrap()
            .id;
        let packaged = view(&target, target_record).await;
        same_retained_content(&original, &packaged);
        assert_ne!(packaged.record.references(), original.record.references());
        assert_eq!(
            target
                .execute_command(ProjectCommand::SaveAll, "Save imported HDR source")
                .unwrap()
                .status,
            ProjectCommandStatus::Validated
        );
        drop(target);
        let target = open(&target_root, ProjectAccessMode::ReadOnly).await;
        assert_eq!(view(&target, target_record).await, packaged);
        assert!(
            ProjectHdrTextureImport::begin(
                &target,
                options(),
                self::target(&target),
                target.revision(),
                OperationContext::default()
            )
            .await
            .is_err()
        );
        drop(target);
        assert_eq!(
            session
                .execute_command(ProjectCommand::SaveAll, "Save HDR source baselines")
                .unwrap()
                .status,
            ProjectCommandStatus::Validated
        );
        drop(session);
        let readonly = open(&root, ProjectAccessMode::ReadOnly).await;
        assert_eq!(view(&readonly, record).await, original);
        assert_eq!(view(&readonly, copied_record).await, copied);
        drop(readonly);
        let writable = open(&root, ProjectAccessMode::Writable).await;
        assert_eq!(view(&writable, record).await, original);
        assert_eq!(view(&writable, copied_record).await, copied);
    });
}

#[derive(Default)]
struct Sink(BTreeMap<BlobId, Vec<u8>>);
impl BlobSink for Sink {
    fn emit<'a>(&'a mut self, bytes: &'a [u8]) -> ImportFuture<'a, BlobId> {
        Box::pin(async move {
            let blob = BlobId::for_bytes(bytes);
            self.0.insert(blob, bytes.to_vec());
            Ok(blob)
        })
    }
}
#[test]
fn project_rejects_hdr_record_wrong_target_kind_foreign_pin_profile_and_source_identity_atomically()
{
    pollster::block_on(async {
        let (_tmp, _root, session) = fixture().await;
        let (texture, record) = publish(&session).await;
        let binary = session
            .execute_command(
                ProjectCommand::ImportFiles {
                    destination: ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                    files: vec![ProjectImportFile {
                        name: "Other.bin".into(),
                        bytes: vec![1, 2, 3],
                    }],
                },
                "Wrong-kind source target",
            )
            .unwrap();
        assert_eq!(binary.status, ProjectCommandStatus::Applied);
        let catalog = session.current_catalog();
        let other = catalog
            .asset_by_path(&AssetPath::new("Other.bin").unwrap())
            .unwrap();
        let texture_revision = catalog.assets[&texture].current_revision.unwrap();
        let baseline = view(&session, record).await;
        let history = session.history_state();
        let revision = session.revision();
        let mut sink = Sink::default();
        let converted =
            import_hdr_texture(&source(), &options(), &mut sink, &ImportControl::default())
                .await
                .unwrap();
        for case in ["kind", "pin", "unpinned", "profile", "source", "extra"] {
            let mut draft = converted.source_record_draft().unwrap();
            if case == "profile" {
                draft.importer.profile = "cell.static-gltf-v2".into();
            }
            if case == "source" {
                draft.objects[0].source.project_namespace = "foreign".into();
            }
            if case == "extra" {
                draft.objects.push(draft.objects[0].clone());
            }
            let target = match case {
                "kind" => ImportAssetIdentity {
                    asset: other.id,
                    revision: other.current_revision,
                },
                "pin" => ImportAssetIdentity {
                    asset: texture,
                    revision: other.current_revision,
                },
                "unpinned" => ImportAssetIdentity {
                    asset: texture,
                    revision: None,
                },
                _ => ImportAssetIdentity {
                    asset: texture,
                    revision: Some(texture_revision),
                },
            };
            let run = session
                .begin_import(
                    ImportBudget::default(),
                    session.revision(),
                    OperationContext::default(),
                )
                .await
                .unwrap();
            let mut blobs = Vec::new();
            for block in &draft.blocks {
                let staged = session
                    .stage_import_blob(&run, &sink.0[&block.blob], OperationContext::default())
                    .await
                    .unwrap();
                blobs.push(ImportCandidateBlob {
                    role: block.role.clone(),
                    blob: staged,
                });
            }
            let seal = session
                .seal_import(&run, OperationContext::default())
                .await
                .unwrap();
            let graph = ImportCandidateGraph {
                assets: vec![ImportCandidateAsset {
                    key: CandidateAssetKey::new("bad-record").unwrap(),
                    kind: AssetKind::Custom(IMPORT_RECORD_KIND.into()),
                    path: AssetPath::new(format!("Bad-{case}.cellimport")).unwrap(),
                    display_name: "Rejected HDR record".into(),
                    tags: Default::default(),
                    document: draft.encode().unwrap(),
                    blobs,
                    bindings: BTreeMap::from([(
                        converted.asset.key.clone(),
                        ImportAssetTarget::Existing(target),
                    )]),
                }],
                ..Default::default()
            };
            let result = session
                .prepare_import_graph(
                    seal,
                    graph,
                    ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                    "Reject malformed HDR baseline".into(),
                    session.revision(),
                    OperationContext::default(),
                )
                .await;
            assert!(result.is_err(), "{case}");
            session
                .cancel_import(&run, OperationContext::default())
                .await
                .unwrap();
            assert_eq!(session.current_catalog(), catalog, "{case}");
            assert_eq!(session.history_state(), history);
            assert_eq!(session.revision(), revision);
            assert_eq!(view(&session, record).await, baseline);
        }
    });
}
