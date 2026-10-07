//! Real HDR codec -> existing Project graph publication. No renderer/pathtrace or author fixtures.
//! HDR ImportRecord is a separate format boundary: the Host retains source evidence in memory,
//! and only the Texture's declared blocks enter this graph (no fake glTF source record).
#![cfg(not(target_arch = "wasm32"))]
#[path = "support/current_project.rs"]
mod current_project;

use cell_3d::asset::*;
use cell_3d::provenance::{SourceIdentity, SourceObjectIdentity};
use cell_3d_tools::{
    BlobSink, HdrTextureImport, HdrTextureOptions, ImportControl, ImportError, ImportFuture,
    import_hdr_texture,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    CandidateAssetKey, DesktopProjectSession, ImportBudget, ImportCandidateAsset,
    ImportCandidateBlob, ImportCandidateGraph, ImportRun, ProjectAccessMode, ProjectCommand,
    ProjectCommandStatus, ProjectEntryRef, ProjectPreparedCommand, ProjectResourceBlobRequest,
    ProjectSessionCommandPort, ProjectSessionPortError, ProjectSessionQueryPort,
    export_resource_package, import_resource_package,
};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{
    AssetId, AssetKind, AssetPath, AssetRevisionId, BlobId, ProjectManifest, ProjectWorkspace,
    ResourceRepository,
};
use scene_editor::ThreeDResourceAdapter;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

static NEXT_PROJECT: AtomicU64 = AtomicU64::new(19_420_000);
async fn open(root: &Path, mode: ProjectAccessMode) -> DesktopProjectSession {
    let session = DesktopProjectSession::open(root, mode).await.unwrap();
    session
        .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
        .unwrap();
    session
}
async fn fixture() -> (tempfile::TempDir, PathBuf, DesktopProjectSession) {
    let temp = tempfile::Builder::new()
        .prefix("cell-hdr-project-")
        .tempdir()
        .unwrap();
    let root = temp.path().join("HDR.cell");
    let seed = NEXT_PROJECT.fetch_add(1000, Ordering::Relaxed) as u128;
    let project = SequenceIdGenerator::new(seed).generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "HDR Project")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let repository =
        ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "HDR Project")
            .await
            .unwrap();
    assert_eq!(repository.catalog().project_id, project);
    let catalog = repository.catalog().clone();
    drop(repository);
    current_project::initialize_current(&root, catalog).await;
    let session = open(&root, ProjectAccessMode::Writable).await;
    (temp, root, session)
}
fn options() -> HdrTextureOptions {
    let mut options = HdrTextureOptions::new(
        SourceIdentity {
            project_namespace: "hdr-project-source".into(),
            object: SourceObjectIdentity::Persistent {
                id: "host-source-identity".into(),
            },
        },
        "Sources/environment.exr",
    );
    options.limits.block_bytes = 16;
    options
}
struct HostSink {
    blocks: BTreeMap<BlobId, Vec<u8>>,
    bytes: u64,
    calls: usize,
    max_bytes: u64,
    max_block: usize,
    fail_on: Option<usize>,
}
impl HostSink {
    fn new(options: &HdrTextureOptions) -> Self {
        Self {
            blocks: BTreeMap::new(),
            bytes: 0,
            calls: 0,
            max_bytes: options.limits.max_output_bytes,
            max_block: options.limits.block_bytes,
            fail_on: None,
        }
    }
}
impl BlobSink for HostSink {
    fn emit<'a>(&'a mut self, bytes: &'a [u8]) -> ImportFuture<'a, BlobId> {
        Box::pin(async move {
            self.calls += 1;
            if self.fail_on == Some(self.calls) {
                return Err(ImportError::Sink("injected Host sink failure".into()));
            }
            if bytes.len() > self.max_block {
                return Err(ImportError::Budget("Host block"));
            }
            self.bytes = self
                .bytes
                .checked_add(bytes.len() as u64)
                .filter(|n| *n <= self.max_bytes)
                .ok_or(ImportError::Budget("Host retained bytes"))?;
            let hash = BlobId::for_bytes(bytes);
            self.blocks.insert(hash, bytes.to_vec());
            Ok(hash)
        })
    }
}
async fn convert(source: &[u8], options: &HdrTextureOptions) -> (HdrTextureImport, HostSink) {
    let mut sink = HostSink::new(options);
    let draft = import_hdr_texture(source, options, &mut sink, &ImportControl::default())
        .await
        .unwrap();
    assert_eq!(draft.file.digest, BlobId::for_bytes(source));
    let retained: Vec<_> = draft
        .file
        .chunks
        .iter()
        .flat_map(|chunk| sink.blocks[&chunk.blob].iter().copied())
        .collect();
    assert_eq!(
        retained, source,
        "the Host retains the exact original source without publishing a false ImportRecord"
    );
    (draft, sink)
}
async fn prepare(
    session: &DesktopProjectSession,
    draft: &HdrTextureImport,
    sink: &HostSink,
    name: &str,
    budget: ImportBudget,
    context: OperationContext,
    cancel_after_staged: Option<usize>,
) -> Result<(ImportRun, ProjectPreparedCommand), ProjectSessionPortError> {
    let run = session
        .begin_import(budget, session.revision(), context.clone())
        .await?;
    let result = async {
        let ResourceDraftData::Texture(texture) = &draft.asset.document.data else {
            panic!("codec must return Texture")
        };
        let mut blobs = Vec::new();
        for (index, block) in texture.blocks.iter().enumerate() {
            let bytes = &sink.blocks[&block.blob];
            assert_eq!(bytes.len() as u64, block.len);
            let staged = session
                .stage_import_blob(&run, bytes, context.clone())
                .await?;
            assert_eq!(staged.blob_id(), block.blob);
            assert_eq!(staged.len(), block.len);
            blobs.push(ImportCandidateBlob {
                role: block.role.clone(),
                blob: staged,
            });
            if cancel_after_staged == Some(index + 1) {
                context.cancellation.cancel();
            }
        }
        let seal = session.seal_import(&run, context.clone()).await?;
        assert_eq!(
            seal.stats().submitted_bytes,
            texture.blocks.iter().map(|b| b.len).sum::<u64>()
        );
        assert_eq!(seal.stats().submitted_chunks as usize, texture.blocks.len());
        let graph = ImportCandidateGraph {
            assets: vec![ImportCandidateAsset {
                key: CandidateAssetKey::new(&draft.asset.key).unwrap(),
                kind: AssetKind::Texture,
                path: AssetPath::new(name).unwrap(),
                display_name: draft.asset.name.clone(),
                tags: Default::default(),
                document: draft.asset.document.encode().unwrap(),
                blobs,
                bindings: BTreeMap::new(),
            }],
            ..Default::default()
        };
        session
            .prepare_import_graph(
                seal,
                graph,
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                "Import canonical HDR Texture".into(),
                session.revision(),
                context,
            )
            .await
    }
    .await;
    match result {
        Ok(plan) => Ok((run, plan)),
        Err(error) => {
            // Cleanup uses a fresh context even if conversion/staging was cancelled.
            session
                .cancel_import(&run, OperationContext::default())
                .await
                .unwrap();
            assert!(
                session
                    .seal_import(&run, OperationContext::default())
                    .await
                    .is_err()
            );
            Err(error)
        }
    }
}
async fn publish(
    session: &DesktopProjectSession,
    source: &[u8],
    name: &str,
) -> (AssetId, AssetRevisionId) {
    let catalog = session.current_catalog();
    let history = session.history_state();
    let revision = session.revision();
    let (draft, sink) = convert(source, &options()).await;
    let (_, plan) = prepare(
        session,
        &draft,
        &sink,
        name,
        ImportBudget::default(),
        OperationContext::default(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(session.current_catalog(), catalog);
    assert_eq!(session.history_state(), history);
    assert_eq!(session.revision(), revision);
    let id = plan.preview().imported_assets[&CandidateAssetKey::new(&draft.asset.key).unwrap()];
    assert!(!catalog.assets.contains_key(&id.asset));
    let result = session.apply_prepared(plan).await.unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    assert_eq!(session.history_state().undo_len, history.undo_len + 1);
    assert_eq!(
        session.current_catalog().assets.len(),
        catalog.assets.len() + 1
    );
    (id.asset, id.revision.unwrap())
}
#[derive(Clone, Debug, PartialEq)]
struct ReadTexture {
    document: AssetDocument,
    pixels: Vec<u8>,
    roles: BTreeMap<String, (BlobId, u64)>,
}
async fn read_texture(
    session: &DesktopProjectSession,
    asset: AssetId,
    revision: AssetRevisionId,
) -> ReadTexture {
    let catalog = session.current_catalog();
    assert_eq!(catalog.assets[&asset].kind, AssetKind::Texture);
    let record = &catalog.revisions[&revision];
    assert_eq!(record.asset_id, asset);
    let before_history = session.history_state();
    let before_revision = session.revision();
    let mut contents = BTreeMap::new();
    for blob in &record.blobs {
        let read = session
            .read_resource_blob(
                ProjectResourceBlobRequest {
                    project: catalog.project_id,
                    asset,
                    revision,
                    role: blob.role.clone(),
                    max_bytes: blob.len,
                    expected_project_revision: Some(before_revision),
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(
            (read.project, read.asset, read.revision),
            (catalog.project_id, asset, revision)
        );
        assert_eq!(read.project_revision, before_revision);
        assert_eq!(read.role, blob.role);
        assert_eq!(read.blob, blob.blob);
        assert_eq!(BlobId::for_bytes(&read.bytes), blob.blob);
        assert_eq!(read.bytes.len() as u64, blob.len);
        contents.insert(blob.role.clone(), read.bytes);
    }
    let document = AssetDocument::decode(&contents["content"]).unwrap();
    document
        .validate_blob_manifest(
            &record
                .blobs
                .iter()
                .filter(|blob| blob.role != "content")
                .cloned()
                .collect::<Vec<_>>(),
        )
        .unwrap();
    let AssetData::Texture(texture) = &document.data else {
        panic!("saved Texture")
    };
    assert_eq!(texture.format, PixelFormat::Rgba16Float);
    assert_eq!(texture.mips.len(), 1);
    for block in &texture.blocks {
        document
            .validate_blob(&block.role, &contents[&block.role])
            .unwrap();
    }
    let output_bytes = texture.mip_output_bytes().unwrap();
    assert!(
        texture
            .decode_verified_mips(output_bytes - 1, |_| panic!(
                "output budget must precede payload access"
            ))
            .is_err()
    );
    let proof = texture
        .decode_verified_mips(output_bytes, |block| {
            contents.get(&block.role).map(Vec::as_slice)
        })
        .unwrap();
    assert_eq!(proof[0].format(), PixelFormat::Rgba16Float);
    assert!(matches!(&proof[0].pixels, TexturePixels::Rgba16Float(_)));
    assert_eq!(session.current_catalog(), catalog);
    assert_eq!(session.history_state(), before_history);
    assert_eq!(session.revision(), before_revision);
    ReadTexture {
        document,
        pixels: proof[0].bytes().to_vec(),
        roles: record
            .blobs
            .iter()
            .map(|b| (b.role.clone(), (b.blob, b.len)))
            .collect(),
    }
}
fn half_words(bytes: &[u8]) -> Vec<u16> {
    bytes
        .chunks_exact(2)
        .map(|v| u16::from_le_bytes(v.try_into().unwrap()))
        .collect()
}
fn hdr_source() -> Vec<u8> {
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
    bytes.extend_from_slice(&[128, 64, 32, 130, 128, 16, 0, 133]);
    bytes
}
fn attr(out: &mut Vec<u8>, name: &str, kind: &str, value: &[u8]) {
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out.extend_from_slice(kind.as_bytes());
    out.push(0);
    out.extend_from_slice(&(value.len() as u32).to_le_bytes());
    out.extend_from_slice(value);
}
/// Valid encoded source EXR; these bytes are never an author resource fixture.
fn exr_source(values: &[[u32; 3]], half: bool) -> Vec<u8> {
    let mut out = vec![0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0];
    let mut channels = Vec::new();
    for name in [b'B', b'G', b'R'] {
        channels.extend_from_slice(&[name, 0]);
        channels.extend_from_slice(&(if half { 1u32 } else { 2 }).to_le_bytes());
        channels.extend_from_slice(&[0; 4]);
        channels.extend_from_slice(&1u32.to_le_bytes());
        channels.extend_from_slice(&1u32.to_le_bytes());
    }
    channels.push(0);
    attr(&mut out, "channels", "chlist", &channels);
    attr(&mut out, "compression", "compression", &[0]);
    let window: Vec<_> = [0i32, 0, values.len() as i32 - 1, 0]
        .into_iter()
        .flat_map(i32::to_le_bytes)
        .collect();
    attr(&mut out, "dataWindow", "box2i", &window);
    attr(&mut out, "displayWindow", "box2i", &window);
    attr(&mut out, "lineOrder", "lineOrder", &[0]);
    attr(&mut out, "pixelAspectRatio", "float", &1f32.to_le_bytes());
    attr(&mut out, "screenWindowCenter", "v2f", &[0; 8]);
    attr(&mut out, "screenWindowWidth", "float", &1f32.to_le_bytes());
    out.push(0);
    let offset = out.len() as u64 + 8;
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&(values.len() as u32 * if half { 6 } else { 12 }).to_le_bytes());
    for channel in [2, 1, 0] {
        for pixel in values {
            if half {
                out.extend_from_slice(&(pixel[channel] as u16).to_le_bytes());
            } else {
                out.extend_from_slice(&pixel[channel].to_le_bytes());
            }
        }
    }
    out
}
fn half_source() -> Vec<u8> {
    exr_source(
        &[
            [0, 0x8000, 1],
            [0x3c00, 0x4c00, 0x7bff],
            [0x4000, 0x4400, 0x3400],
        ],
        true,
    )
}

#[test]
fn hdr_codec_staged_texture_publishes_reads_copies_packages_and_reopens_without_renderer() {
    pollster::block_on(async {
        let (_temp, root, session) = fixture().await;
        let cases = [
            (
                "Half.celltexture",
                half_source(),
                vec![
                    0, 0x8000, 1, 0x3c00, 0x3c00, 0x4c00, 0x7bff, 0x3c00, 0x4000, 0x4400, 0x3400,
                    0x3c00,
                ],
            ),
            (
                "Float.celltexture",
                exr_source(
                    &[
                        [0.25f32.to_bits(), 4f32.to_bits(), 16f32.to_bits()],
                        [
                            65504f32.to_bits(),
                            (-0.0f32).to_bits(),
                            2f32.powi(-24).to_bits(),
                        ],
                    ],
                    false,
                ),
                vec![0x3400, 0x4400, 0x4c00, 0x3c00, 0x7bff, 0x8000, 1, 0x3c00],
            ),
            (
                "RGBE.celltexture",
                hdr_source(),
                vec![0x4000, 0x3c00, 0x3800, 0x3c00, 0x4c00, 0x4000, 0, 0x3c00],
            ),
        ];
        let mut saved = Vec::new();
        for (name, source, expected) in cases {
            let (asset, revision) = publish(&session, &source, name).await;
            let read = read_texture(&session, asset, revision).await;
            assert_eq!(half_words(&read.pixels), expected);
            saved.push((asset, revision, read));
        }
        assert_eq!(
            session.current_catalog().assets.len(),
            3,
            "only actual Texture assets are published; HDR source ImportRecord is not invented"
        );
        let last = saved.last().unwrap();
        assert_eq!(
            session
                .execute_command(ProjectCommand::Undo, "Undo HDR import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(!session.current_catalog().assets.contains_key(&last.0));
        assert_eq!(
            session
                .execute_command(ProjectCommand::Redo, "Redo HDR import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(read_texture(&session, last.0, last.1).await, last.2);

        let source_id = saved[0].0;
        let source_revision = saved[0].1;
        let expected = saved[0].2.clone();
        let before_ids: BTreeSet<_> = session.current_catalog().assets.keys().copied().collect();
        let copied = session
            .execute_command(
                ProjectCommand::DuplicateAssets {
                    assets: vec![source_id],
                    destination: ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                },
                "Copy HDR texture",
            )
            .unwrap();
        assert_eq!(copied.status, ProjectCommandStatus::Applied, "{copied:?}");
        let catalog = session.current_catalog();
        let ids: Vec<_> = catalog
            .assets
            .keys()
            .filter(|id| !before_ids.contains(id))
            .copied()
            .collect();
        assert_eq!(ids.len(), 1);
        let copy = ids[0];
        let copy_revision = catalog.assets[&copy].current_revision.unwrap();
        assert_ne!(copy, source_id);
        assert_ne!(copy_revision, source_revision);
        assert_eq!(read_texture(&session, copy, copy_revision).await, expected);
        saved.push((copy, copy_revision, expected.clone()));

        let package = export_resource_package(
            &session,
            &[ProjectEntryRef::Asset { id: source_id }],
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(package.asset_count, 1);
        let (_target_temp, target_root, target) = fixture().await;
        assert_ne!(target.manifest().project_id, session.manifest().project_id);
        let result = import_resource_package(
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
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let target_catalog = target.current_catalog();
        assert_eq!(target_catalog.assets.len(), 1);
        let imported = target_catalog.assets.values().next().unwrap();
        let target_id = imported.id;
        let target_revision = imported.current_revision.unwrap();
        assert_ne!(target_id, source_id);
        assert_eq!(
            read_texture(&target, target_id, target_revision).await,
            expected
        );
        assert_eq!(
            target
                .execute_command(ProjectCommand::SaveAll, "Save imported HDR package")
                .unwrap()
                .status,
            ProjectCommandStatus::Validated,
            "imported resources are already saved; clean SaveAll must not invent a write"
        );
        drop(target);
        let target = open(&target_root, ProjectAccessMode::ReadOnly).await;
        assert_eq!(
            read_texture(&target, target_id, target_revision).await,
            expected
        );
        drop(target);

        let history = session.history_state();
        let revision = session.revision();
        assert_eq!(
            session
                .execute_command(ProjectCommand::SaveAll, "Save canonical HDR textures")
                .unwrap()
                .status,
            ProjectCommandStatus::Validated
        );
        assert_eq!(session.history_state(), history);
        assert_eq!(session.revision(), revision);
        drop(session);
        let readonly = open(&root, ProjectAccessMode::ReadOnly).await;
        for (asset, revision, expected) in &saved {
            assert_eq!(read_texture(&readonly, *asset, *revision).await, *expected);
        }
        let readonly_catalog = readonly.current_catalog();
        let readonly_history = readonly.history_state();
        let readonly_revision = readonly.revision();
        let (draft, sink) = convert(&half_source(), &options()).await;
        assert!(
            prepare(
                &readonly,
                &draft,
                &sink,
                "Denied.celltexture",
                ImportBudget::default(),
                OperationContext::default(),
                None
            )
            .await
            .is_err()
        );
        assert!(
            readonly
                .prepare_command(
                    ProjectCommand::DuplicateAssets {
                        assets: vec![source_id],
                        destination: ProjectEntryRef::Project {
                            id: readonly.manifest().project_id
                        }
                    },
                    "Readonly HDR copy".into(),
                    readonly.revision()
                )
                .await
                .is_err()
        );
        assert_eq!(readonly.current_catalog(), readonly_catalog);
        assert_eq!(readonly.history_state(), readonly_history);
        assert_eq!(readonly.revision(), readonly_revision);
        drop(readonly);
        let writable = open(&root, ProjectAccessMode::Writable).await;
        for (asset, revision, expected) in &saved {
            assert_eq!(read_texture(&writable, *asset, *revision).await, *expected);
        }
        let block = writable.current_catalog().revisions[&source_revision]
            .blobs
            .iter()
            .find(|b| b.role != "content")
            .unwrap()
            .clone();
        assert!(
            writable
                .read_resource_blob(
                    ProjectResourceBlobRequest {
                        project: writable.manifest().project_id,
                        asset: source_id,
                        revision: source_revision,
                        role: block.role,
                        max_bytes: block.len - 1,
                        expected_project_revision: Some(writable.revision())
                    },
                    OperationContext::default()
                )
                .await
                .is_err()
        );
    });
}

#[test]
fn invalid_hdr_budget_cancel_and_sink_errors_never_publish_partial_resources_or_discard_previous_success()
 {
    pollster::block_on(async {
        let (_temp, _root, session) = fixture().await;
        let (asset, revision) =
            publish(&session, &half_source(), "PreviousSuccess.celltexture").await;
        let previous = read_texture(&session, asset, revision).await;
        let catalog = session.current_catalog();
        let history = session.history_state();
        let project_revision = session.revision();
        let normal = half_source();
        for case in [
            "budget", "nan", "infinity", "negative", "range", "cancel", "sink",
        ] {
            let mut options = options();
            let source = match case {
                "nan" => exr_source(&[[f32::NAN.to_bits(), 0, 0]], false),
                "infinity" => exr_source(&[[f32::INFINITY.to_bits(), 0, 0]], false),
                "negative" => exr_source(&[[(-1f32).to_bits(), 0, 0]], false),
                "range" => exr_source(&[[65505f32.to_bits(), 0, 0]], false),
                _ => normal.clone(),
            };
            if case == "budget" {
                options.limits.max_decoded_bytes = 0;
            }
            let mut sink = HostSink::new(&options);
            if case == "sink" {
                sink.fail_on = Some(2);
            }
            let cancelled = || case == "cancel";
            let result = import_hdr_texture(
                &source,
                &options,
                &mut sink,
                &ImportControl::new(&cancelled),
            )
            .await;
            assert!(result.is_err(), "{case}");
            if case == "sink" {
                assert_eq!(sink.calls, 2);
            } else {
                assert_eq!(sink.calls, 0, "{case}");
            }
            assert_eq!(session.current_catalog(), catalog);
            assert_eq!(session.history_state(), history);
            assert_eq!(session.revision(), project_revision);
        }
        let (draft, sink) = convert(&normal, &options()).await;
        // More than the eight active-run limit: each failed staging run must really be cancelled.
        for _ in 0..9 {
            assert!(
                prepare(
                    &session,
                    &draft,
                    &sink,
                    "Budget.celltexture",
                    ImportBudget {
                        chunk_bytes: 16,
                        total_bytes: 16,
                        chunks: 1
                    },
                    OperationContext::default(),
                    None
                )
                .await
                .is_err()
            );
            assert!(
                prepare(
                    &session,
                    &draft,
                    &sink,
                    "Cancelled.celltexture",
                    ImportBudget::default(),
                    OperationContext::default(),
                    Some(1)
                )
                .await
                .is_err()
            );
            assert_eq!(session.current_catalog(), catalog);
            assert_eq!(session.history_state(), history);
            assert_eq!(session.revision(), project_revision);
        }
        let (run, plan) = prepare(
            &session,
            &draft,
            &sink,
            "Abandoned.celltexture",
            ImportBudget::default(),
            OperationContext::default(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(plan.preview().imported_assets.len(), 1);
        assert_eq!(session.current_catalog(), catalog);
        assert_eq!(session.history_state(), history);
        assert_eq!(session.revision(), project_revision);
        drop(plan);
        session
            .cancel_import(&run, OperationContext::default())
            .await
            .unwrap();
        assert!(
            session
                .seal_import(&run, OperationContext::default())
                .await
                .is_err()
        );
        assert_eq!(read_texture(&session, asset, revision).await, previous);
        assert_eq!(session.current_catalog(), catalog);
        assert_eq!(session.history_state(), history);
        assert_eq!(session.revision(), project_revision);
    });
}
