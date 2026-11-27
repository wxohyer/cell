//! True Project sources frozen by the established Recipe resolver.
use super::*;
use crate::render_recipe_input::freeze_recipe_input;
use cell_3d::asset::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::OperationContext;
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{AssetId, AssetKind, BlobId};
use db::{AssetPath, ProjectManifest, ProjectWorkspace};
use std::collections::BTreeMap;

struct Fixture {
    _dir: tempfile::TempDir,
    session: Arc<DesktopProjectSession>,
    model: AssetRef,
    recipe: AssetId,
}

fn options(f: &Fixture, name: &str) -> Options {
    Options {
        format: OutputFormat::Png,
        project: f._dir.path().join("Input.cell"),
        recipe_asset: f.recipe,
        out: f._dir.path().join(name),
        timeout: Duration::from_secs(30),
        abi: render::pathtrace::TraceAbi::Compact4,
        mode: Mode::Inspect,
        oidn_library: None,
    }
}
async fn saved_fixture() -> Fixture {
    let f = fixture([0.; 3]).await;
    assert_eq!(
        f.session
            .execute_command(ProjectCommand::SaveAll, "Save fixture")
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    f
}
fn project_image(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, path: &Path, result: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, result);
            } else {
                result.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    std::fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut result = BTreeMap::new();
    walk(root, root, &mut result);
    result
}
#[test]
fn cli_options_reject_unknown_duplicate_oversized_and_render_does_not_fake_output() {
    let asset: AssetId = SequenceIdGenerator::new(5671).generate();
    let base = vec![
        "--project".into(),
        "P.cell".into(),
        "--recipe-asset".into(),
        asset.to_string().into(),
        "--out".into(),
        "new".into(),
    ];
    assert_eq!(
        Options::parse_from(base.clone()).unwrap().mode,
        Mode::Inspect
    );
    for tail in [
        vec!["--x".into(), "value".into()],
        vec!["--out".into(), "other".into()],
        vec!["--timeout".into(), "0".into()],
        vec!["--abi".into(), "auto".into()],
        vec![OsString::from("x".repeat(65)), "value".into()],
    ] {
        let mut args = base.clone();
        args.extend(tail);
        assert!(Options::parse_from(args).is_err());
    }
    pollster::block_on(async {
        let mut args = base;
        args.extend(["--mode".into(), "render".into()]);
        let err = inspect_recipe(Options::parse_from(args).unwrap(), Default::default())
            .await
            .err()
            .unwrap();
        assert!(err.contains("not implemented"));
    });
}
#[test]
fn cli_inspect_real_saved_project_cpu_only_report_no_writes_and_nooverwrite() {
    pollster::block_on(async {
        let f = saved_fixture().await;
        let root = f._dir.path().join("Input.cell");
        let before = project_image(&root);
        let history = f.session.history_state();
        let options = options(&f, "Inspection");
        let result = inspect_recipe(options.clone(), Default::default())
            .await
            .unwrap();
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(result.report_path()).unwrap()).unwrap();
        assert_eq!(report["schema_id"], INSPECTION_SCHEMA);
        assert_eq!(report["mode"], "inspect");
        assert_eq!(report["execution"], "no_gpu_job");
        assert!(report.get("image").is_none());
        assert_eq!(report["definition"]["source"]["kind"], "model");
        assert_eq!(result.input().source().model().root.asset, f.model.asset);
        assert_eq!(
            result.session.access_mode().unwrap(),
            ProjectAccessMode::ReadOnly
        );
        assert_eq!(project_image(&root), before);
        assert_eq!(f.session.history_state(), history);
        assert!(
            inspect_recipe(options, Default::default())
                .await
                .err()
                .unwrap()
                .contains("already exists")
        );
        assert!(!result.options.out.join("preview.png").exists());
    });
}
#[test]
fn cli_public_report_rechecks_original_deadline_and_changed_project() {
    pollster::block_on(async {
        let f = saved_fixture().await;
        let mut result = inspect_recipe(options(&f, "FreshReport"), Default::default())
            .await
            .unwrap();
        let bytes = result.report_bytes(Default::default()).await.unwrap();
        assert!(bytes.len() <= MAX_REPORT_BYTES);
        let verified = verify_current(&result, &Default::default()).await.unwrap();
        assert!(
            encode_report(&result, 64, verified)
                .err()
                .unwrap()
                .contains("bounded output")
        );
        assert_eq!(
            f.session
                .execute_command(
                    ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project {
                            id: f.session.manifest().project_id
                        },
                        name: "External change".into()
                    },
                    "External real command"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(
            result
                .report_bytes(Default::default())
                .await
                .err()
                .unwrap()
                .contains("changed externally")
        );
        result.deadline = Instant::now();
        assert!(
            result
                .report_bytes(Default::default())
                .await
                .err()
                .unwrap()
                .contains("timed out")
        );
    });
}
#[test]
fn cli_cancel_wrong_kind_unbound_and_project_output_reject_before_publication() {
    pollster::block_on(async {
        let f = saved_fixture().await;
        let cancel = CancellationToken::default();
        cancel.cancel();
        assert!(
            inspect_recipe(options(&f, "Cancelled"), cancel)
                .await
                .err()
                .unwrap()
                .contains("cancelled")
        );
        assert!(!f._dir.path().join("Cancelled").exists());
        let mut wrong = options(&f, "WrongKind");
        wrong.recipe_asset = f.model.asset;
        assert!(
            inspect_recipe(wrong, Default::default())
                .await
                .err()
                .unwrap()
                .contains("not a RenderRecipe")
        );
        let mut internal = options(&f, "unused");
        internal.out = internal.project.join("Export");
        assert!(
            inspect_recipe(internal, Default::default())
                .await
                .err()
                .unwrap()
                .contains("inside")
        );
        let project = f.session.manifest().project_id;
        assert_eq!(
            f.session
                .execute_command(
                    ProjectCommand::CreateAsset {
                        parent: ProjectEntryRef::Project { id: project },
                        name: "Unbound.cellrenderrecipe".into(),
                        kind: scene_editor::render_recipe_asset_kind()
                    },
                    "Unbound"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let unbound = f
            .session
            .current_catalog()
            .asset_by_path(&db::AssetPath::new("Unbound.cellrenderrecipe").unwrap())
            .unwrap()
            .id;
        let mut option = options(&f, "UnboundOutput");
        option.recipe_asset = unbound;
        assert!(inspect_recipe(option, Default::default()).await.is_err());
        assert!(!f._dir.path().join("UnboundOutput").exists());
    });
}
async fn import(
    session: &DesktopProjectSession,
    name: &str,
    document: AssetDocument,
    blobs: Vec<(&str, Vec<u8>)>,
) -> AssetRef {
    let context = OperationContext::default();
    let revision = session.revision();
    let run = session
        .begin_import(ImportBudget::default(), revision, context.clone())
        .await
        .unwrap();
    let mut staged = Vec::new();
    for (role, bytes) in blobs {
        let blob = session
            .stage_import_blob(&run, &bytes, context.clone())
            .await
            .unwrap();
        staged.push(ImportCandidateBlob {
            role: role.into(),
            blob,
        });
    }
    let key = CandidateAssetKey::new(name).unwrap();
    let kind = document.kind();
    let extension = match kind {
        AssetKind::Model => "cellmodel",
        AssetKind::Texture => "celltexture",
        AssetKind::Material => "cellmaterial",
        _ => unreachable!(),
    };
    let seal = session.seal_import(&run, context.clone()).await.unwrap();
    let plan = session
        .prepare_import_graph(
            seal,
            ImportCandidateGraph {
                assets: vec![ImportCandidateAsset {
                    key: key.clone(),
                    kind,
                    path: AssetPath::new(format!("{name}.{extension}")).unwrap(),
                    display_name: name.into(),
                    tags: Default::default(),
                    document: document.encode().unwrap(),
                    blobs: staged,
                    bindings: Default::default(),
                }],
                ..Default::default()
            },
            ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            "Fixture source".into(),
            revision,
            context,
        )
        .await
        .unwrap();
    let identity = plan.preview().imported_assets[&key];
    assert_eq!(
        session.apply_prepared(plan).await.unwrap().status,
        ProjectCommandStatus::Applied
    );
    AssetRef {
        asset: identity.asset,
        revision: identity.revision,
    }
}
fn model_document(material: AssetRef, origin: [f64; 3]) -> (AssetDocument, Vec<u8>) {
    let mut geometry = vec![];
    for n in [0f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
        geometry.extend(n.to_le_bytes());
    }
    for i in [0u32, 1, 2] {
        geometry.extend(i.to_le_bytes());
    }
    let stream = |format: ElementFormat, count, offset, len| TypedStream {
        format,
        count,
        stride: u32::try_from(format.size()).unwrap(),
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset,
            len,
        }],
    };
    (
        AssetDocument::new(AssetData::Model(ModelAsset {
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: vec![DataBlock {
                role: "geometry".into(),
                blob: BlobId::for_bytes(&geometry),
                len: geometry.len() as u64,
            }],
            nodes: vec![ModelNode {
                id: LocalId::new("node").unwrap(),
                name: "Actual source".into(),
                parent: None,
                transform: Transform {
                    translation: origin,
                    ..Default::default()
                },
                mesh: Some(LocalId::new("mesh").unwrap()),
            }],
            meshes: vec![ModelMesh {
                id: LocalId::new("mesh").unwrap(),
                primitives: vec![MeshPrimitive {
                    id: LocalId::new("triangle").unwrap(),
                    positions: stream(ElementFormat::F32x3, 3, 0, 36),
                    indices: stream(ElementFormat::U32, 3, 36, 12),
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    joints: None,
                    weights: None,
                    material_slot: Some(LocalId::new("surface").unwrap()),
                    bounds: Bounds {
                        min: [0.; 3],
                        max: [1., 1., 0.],
                    },
                }],
            }],
            material_slots: vec![MaterialSlot {
                id: LocalId::new("surface").unwrap(),
                material: Some(material),
            }],
            lighting: None,
            skinning: None,
        })),
        geometry,
    )
}
async fn open(root: &std::path::Path) -> Arc<DesktopProjectSession> {
    let session = Arc::new(
        DesktopProjectSession::open(root, ProjectAccessMode::Writable)
            .await
            .unwrap(),
    );
    session
        .register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::RenderRecipeProjectAdapter::new()))
        .unwrap();
    session
}
async fn fixture(origin: [f64; 3]) -> Fixture {
    let artifacts = std::env::temp_dir();
    std::fs::create_dir_all(&artifacts).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("recipe-cli-")
        .tempdir_in(&artifacts)
        .unwrap();
    let root = dir.path().join("Input.cell");
    let project = SequenceIdGenerator::new(775013).generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "Frozen Recipe input"))
            .unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, &root)
        .build()
        .unwrap();
    let principal = cell_permission::PrincipalContext::new(
        cell_id::NamespacedIdGenerator::new(project.into_raw())
            .derive::<cell_permission::PrincipalId>("desktop-local-owner"),
    );
    let lease = cell_project::ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
    let settings = db::ProjectSettings {
        name: "Input".into(),
        author: String::new(),
        description: String::new(),
        version: String::new(),
        icon: "cube".into(),
        raytracing_enabled: false,
        main: None,
    };
    drop(
        ProjectResourceSession::create_with_domains(
            storage,
            ProjectResourceState::new(
                db::ResourceCatalog::new(project, "Input"),
                Default::default(),
            )
            .unwrap(),
            settings,
            cell_id::SystemIdGenerator,
            Default::default(),
            Vec::new(),
            principal,
            cell_project::ProjectReferenceWriterGuard::native(std::sync::Arc::new(
                std::sync::Mutex::new(lease),
            )),
        )
        .await
        .unwrap(),
    );
    let session = open(&root).await;
    let material = import(
        &session,
        "Material",
        AssetDocument::new(AssetData::Material(MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [0.8; 4],
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: PbrExtensions::NEUTRAL,
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        })),
        vec![],
    )
    .await;
    let (doc, geometry) = model_document(
        AssetRef {
            asset: material.asset,
            revision: None,
        },
        origin,
    );
    let model = import(&session, "Model", doc, vec![("geometry", geometry)]).await;
    assert_eq!(
        session
            .execute_command(
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: "View.cellrenderrecipe".into(),
                    kind: scene_editor::render_recipe_asset_kind()
                },
                "Recipe"
            )
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    let recipe = session
        .current_catalog()
        .asset_by_path(&AssetPath::new("View.cellrenderrecipe").unwrap())
        .unwrap()
        .id;
    let author = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset: recipe,
                expected_project_revision: session.revision(),
                max_bytes: MAX_RENDER_RECIPE_BYTES as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    let n = |s: &str| s.parse::<cell_semantics::SemanticName>().unwrap();
    assert_eq!(
        session
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: recipe,
                    request: cell_semantics::SemanticActionRequest {
                        request_id: SequenceIdGenerator::new(611177).generate(),
                        target: scene_editor::render_recipe_root_ref(recipe),
                        operation: n("render_recipe.source_set"),
                        expected_revision: Some(author.document.revision),
                        dry_run: false,
                        arguments: BTreeMap::from([(
                            n("render_recipe.source"),
                            cell_semantics::SemanticValue::Object(BTreeMap::from([
                                (
                                    n("render_recipe.kind"),
                                    cell_semantics::SemanticValue::Text("model".into())
                                ),
                                (
                                    n("render_recipe.model"),
                                    cell_semantics::SemanticValue::Object(BTreeMap::from([
                                        (
                                            n("render_recipe.asset"),
                                            cell_semantics::SemanticValue::Text(
                                                model.asset.to_string()
                                            )
                                        ),
                                        (
                                            n("render_recipe.revision"),
                                            cell_semantics::SemanticValue::Text(
                                                model.revision.unwrap().to_string()
                                            )
                                        ),
                                    ]))
                                ),
                            ]))
                        )]),
                    },
                },
                "Bind fixture"
            )
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    Fixture {
        _dir: dir,
        session,
        model,
        recipe,
    }
}

#[test]
fn cli_settled_cache_is_counted_before_trace_preparation_at_actual_source_boundary() {
    pollster::block_on(async {
        let f = saved_fixture().await;
        let result = inspect_recipe(options(&f, "BudgetBoundary"), Default::default())
            .await
            .unwrap();
        let source = result.input.source();
        let cache = result.settled_cache_upper;
        assert!(cache > 0);
        let overlap = REPORT_RESERVE;
        let minimum = source.statistics().retained_layout_upper_bytes + cache + overlap;
        let admitted = inspection_budget(source, cache, overlap, minimum).unwrap();
        assert_eq!(admitted.additional_old_trace_bytes, cache + overlap);
        assert_eq!(admitted.reserved_managed_owner_bytes, 0);
        let reserve = 1024;
        let reserved =
            inspection_budget_with_reserve(source, cache, overlap, minimum + reserve, reserve)
                .unwrap();
        assert_eq!(reserved.reserved_managed_owner_bytes, reserve);
        assert_eq!(reserved.additional_old_trace_bytes, cache + overlap);
        assert!(
            inspection_budget_with_reserve(source, cache, overlap, minimum + reserve - 1, reserve)
                .is_err()
        );
        assert!(inspection_budget_with_reserve(source, cache, overlap, minimum, u64::MAX).is_err());
        assert!(
            inspection_budget(source, cache, overlap, minimum - 1)
                .unwrap_err()
                .contains("before Trace preparation")
        );
        // No preparation call occurs on the refused path: the actual frozen source is retained unchanged.
        assert_eq!(source.model().root.asset, f.model.asset);
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(result.report_path()).unwrap()).unwrap();
        assert_eq!(report["settled_cache_upper_bytes"].as_u64(), Some(cache));
        assert!(
            report["loader_peak_contract"]
                .as_str()
                .unwrap()
                .contains("after_load")
        );
    });
}
#[test]
fn cli_published_cleanup_warning_does_not_report_failure_or_overwrite() {
    let dir = tempfile::Builder::new()
        .prefix("publish-")
        .tempdir_in(std::env::temp_dir())
        .unwrap();
    let temp = dir.path().join("report.partial.json");
    let target = dir.path().join("report.json");
    std::fs::write(&temp, b"complete report").unwrap();
    let warning = publish_report(&temp, &target, |_| {
        Err(std::io::Error::other("injected cleanup failure"))
    })
    .unwrap()
    .unwrap();
    assert!(warning.contains("published"));
    assert_eq!(std::fs::read(&target).unwrap(), b"complete report");
    std::fs::remove_file(&temp).unwrap();
    std::fs::write(&temp, b"replacement forbidden").unwrap();
    assert!(publish_report(&temp, &target, |_| Ok(())).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"complete report");
}
#[test]
fn cli_deadline_cancels_original_token_and_output_alias_change_is_rejected() {
    let token = CancellationToken::default();
    let guard = DeadlineGuard::new(Duration::from_millis(5), token.clone()).unwrap();
    let until = Instant::now() + Duration::from_secs(1);
    while !token.is_cancelled() && Instant::now() < until {
        std::thread::yield_now();
    }
    assert!(token.is_cancelled());
    drop(guard);
    let dir = tempfile::Builder::new()
        .prefix("paths-")
        .tempdir_in(std::env::temp_dir())
        .unwrap();
    let project = dir.path().join("P.cell");
    std::fs::create_dir(&project).unwrap();
    let out = checked_out(&project, &dir.path().join("Output")).unwrap();
    std::fs::create_dir(&out).unwrap();
    verify_output_location(&project, &out).unwrap();
    #[cfg(unix)]
    {
        std::fs::remove_dir(&out).unwrap();
        std::os::unix::fs::symlink(&project, &out).unwrap();
        assert!(verify_output_location(&project, &out).is_err());
    }
}

#[test]
#[ignore = "Creates a real saved QA project for a separate CLI invocation"]
fn cli_generate_saved_fixture_for_binary_invocation() {
    pollster::block_on(async {
        let f = saved_fixture().await;
        let location = f._dir.keep();
        let args = format!("{}\n{}\n", location.join("Input.cell").display(), f.recipe);
        std::fs::write(
            "/Volumes/App/codex/Cell-raytrace-qa/rt8/formal-cli/binary-fixture.txt",
            args,
        )
        .unwrap();
    });
}

#[test]
fn cli_encoding_tail_cancel_or_expired_deadline_cannot_return_success() {
    pollster::block_on(async {
        let f = saved_fixture().await;
        let result = inspect_recipe(options(&f, "TailCheckpoint"), Default::default())
            .await
            .unwrap();
        let verified = verify_current(&result, &Default::default()).await.unwrap();
        let encoded = encode_report(&result, MAX_REPORT_BYTES, verified).unwrap();
        let cancelled = CancellationToken::default();
        cancelled.cancel();
        assert!(
            finish_encoded_report(Ok(encoded.clone()), &cancelled, result.deadline)
                .unwrap_err()
                .contains("cancelled")
        );
        assert!(
            finish_encoded_report(Ok(encoded), &Default::default(), Instant::now())
                .unwrap_err()
                .contains("timed out")
        );
    });
}

pub(crate) async fn saved_job_fixture() -> (tempfile::TempDir, Options, Arc<DesktopProjectSession>)
{
    let f = saved_fixture().await;
    let mut options = options(&f, "RenderOnly");
    options.mode = Mode::Render;
    (f._dir, options, f.session)
}

#[test]
fn cli_cancel_after_output_location_check_prevents_real_success_marker() {
    pollster::block_on(async {
        let f = saved_fixture().await;
        let options = options(&f, "CancelledAtPublication");
        let out = options.out.clone();
        let cancel = CancellationToken::default();
        let injected = cancel.clone();
        test_hooks::AFTER_OUTPUT_LOCATION
            .with(|hook| *hook.borrow_mut() = Some(Box::new(move || injected.cancel())));
        let result = inspect_recipe(options, cancel).await;
        assert!(result.err().unwrap().contains("cancelled"));
        assert!(out.join("report.partial.json").is_file());
        assert!(!out.join("report.json").exists());
    });
}

#[test]
fn cli_recipe_document_budget_is_not_reused_for_real_large_geometry() {
    use asset_preview::render_recipe_inspector::{
        RecipeApplyRequest, RecipeAuthorVersion, RecipeViewLease,
    };
    pollster::block_on(async {
        let f = saved_fixture().await;
        let catalog = f.session.current_catalog();
        let material = catalog
            .assets
            .values()
            .find(|a| a.kind == AssetKind::Material)
            .unwrap();
        let material_ref = AssetRef {
            asset: material.id,
            revision: Some(material.current_revision.unwrap()),
        };
        // A real connected two-row indexed grid. Both streams actively used;
        // no padding blob/private Frozen fabrication to inflate the budget.
        let columns = 12_000u32;
        let mut geometry = Vec::new();
        for y in [0f32, 1.] {
            for x in 0..columns {
                for n in [x as f32 / (columns - 1) as f32, y, 0.] {
                    geometry.extend(n.to_le_bytes());
                }
            }
        }
        let position_bytes = geometry.len() as u64;
        for x in 0..columns - 1 {
            for index in [x, x + 1, x + columns, x + 1, x + columns + 1, x + columns] {
                geometry.extend(index.to_le_bytes());
            }
        }
        assert_eq!(geometry.len(), 575_976);
        assert!(geometry.len() > cell_3d::render_recipe::MAX_RENDER_RECIPE_BYTES);
        let (mut document, _) = model_document(material_ref, [0.; 3]);
        let AssetData::Model(model) = &mut document.data else {
            unreachable!()
        };
        model.blocks[0].blob = BlobId::for_bytes(&geometry);
        model.blocks[0].len = geometry.len() as u64;
        let primitive = &mut model.meshes[0].primitives[0];
        primitive.positions.count = u64::from(columns) * 2;
        primitive.positions.chunks[0].len = position_bytes;
        primitive.indices.count = u64::from(columns - 1) * 6;
        primitive.indices.chunks[0].offset = position_bytes;
        primitive.indices.chunks[0].len = geometry.len() as u64 - position_bytes;
        let dense = import(
            &f.session,
            "DenseSource",
            document,
            vec![("geometry", geometry)],
        )
        .await;
        let author = f
            .session
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: f.session.manifest().project_id,
                    asset: f.recipe,
                    expected_project_revision: f.session.revision(),
                    max_bytes: MAX_RENDER_RECIPE_BYTES as u64,
                },
                Default::default(),
            )
            .await
            .unwrap();
        let mut definition = RenderRecipeAsset::decode(&author.document.bytes)
            .unwrap()
            .definition();
        definition.source = cell_3d::render_recipe::RecipeSource::Model { model: dense };
        let request = RecipeApplyRequest {
            options_generation: 0,
            version: RecipeAuthorVersion {
                project: author.project,
                asset: f.recipe,
                project_revision: f.session.revision(),
                author_revision: author.document.revision,
            },
            lease: RecipeViewLease {
                session_generation: 0,
                view_generation: 0,
            },
            target: scene_editor::render_recipe_root_ref(f.recipe),
            definition,
        };
        assert_eq!(
            f.session
                .execute_command(
                    ProjectCommand::ApplySemanticAction {
                        asset: f.recipe,
                        request: request
                            .semantic_request(SequenceIdGenerator::new(891412).generate())
                            .unwrap()
                    },
                    "Bind true dense source"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            f.session
                .execute_command(ProjectCommand::SaveAll, "Save dense source")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let history = f.session.history_state();
        let revision = f.session.revision();
        let inspection = inspect_recipe(options(&f, "DenseInspection"), Default::default())
            .await
            .unwrap();
        assert_eq!(inspection.input.source().model().root.asset, dense.asset);
        assert_eq!(
            inspection
                .input
                .source()
                .model()
                .stats
                .unique_resource_bytes,
            575_976
        );
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.revision(), revision);
        // Explicit caller restriction remains meaningful; the fix removes only
        // an accidental Recipe-only cap from CLI, not SceneSnapshot budget checks.
        let author = f
            .session
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: author.project,
                    asset: f.recipe,
                    expected_project_revision: revision,
                    max_bytes: MAX_RENDER_RECIPE_BYTES as u64,
                },
                Default::default(),
            )
            .await
            .unwrap();
        let handle: ProjectSessionHandle = f.session.clone();
        let error = freeze_recipe_input(
            &handle,
            RecipeInputRequest {
                project: author.project,
                asset: f.recipe,
                project_revision: revision,
                author_revision: author.document.revision,
                author_cursor: f.session.author_cursor().unwrap(),
                definition: RenderRecipeAsset::decode(&author.document.bytes)
                    .unwrap()
                    .definition(),
            },
            OperationContext::default().with_budget(MAX_RENDER_RECIPE_BYTES as u64),
            Arc::new(scene_editor::resource_cache::ResourceCache::default()),
            None,
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.code(), ProjectSessionErrorCode::BudgetExceeded);
    });
}

#[test]
fn oidn_selector_is_explicit_absolute_render_host_configuration() {
    let asset: AssetId = SequenceIdGenerator::new(785921).generate();
    let base: Vec<OsString> = vec![
        "--project".into(),
        "P.cell".into(),
        "--recipe-asset".into(),
        asset.to_string().into(),
        "--out".into(),
        "new".into(),
    ];
    for (mode, library, ok) in [
        ("inspect", "/library.dylib", false),
        ("render", "relative.dylib", false),
        ("render", "/library.dylib", true),
    ] {
        let mut args = base.clone();
        args.extend([
            "--mode".into(),
            mode.into(),
            "--oidn-library".into(),
            library.into(),
        ]);
        assert_eq!(Options::parse_from(args).is_ok(), ok);
    }
    assert!(Options::parse_from(base).unwrap().oidn_library.is_none());
}

#[test]
fn output_container_is_explicit_host_selection_with_png_default() {
    let asset: AssetId = SequenceIdGenerator::new(786001).generate();
    let base: Vec<OsString> = vec![
        "--project".into(),
        "P.cell".into(),
        "--recipe-asset".into(),
        asset.to_string().into(),
        "--out".into(),
        "new".into(),
    ];
    assert_eq!(
        Options::parse_from(base.clone()).unwrap().format,
        OutputFormat::Png
    );
    for (mode, format, ok) in [
        ("render", "png", true),
        ("render", "exr", true),
        ("inspect", "exr", false),
        ("render", "jpg", false),
    ] {
        let mut args = base.clone();
        args.extend([
            "--mode".into(),
            mode.into(),
            "--format".into(),
            format.into(),
        ]);
        assert_eq!(Options::parse_from(args).is_ok(), ok);
    }
    let mut duplicate = base;
    duplicate.extend([
        "--mode".into(),
        "render".into(),
        "--format".into(),
        "png".into(),
        "--format".into(),
        "exr".into(),
    ]);
    assert!(Options::parse_from(duplicate).is_err());
}

#[test]
fn managed_cli_initial_reservation_refuses_before_project_or_output_io() {
    pollster::block_on(async {
        let asset: AssetId = SequenceIdGenerator::new(5961).generate();
        let options = Options {
            project: PathBuf::from("/Volumes/App/codex/nonexistent-v06a1-source.cell"),
            recipe_asset: asset,
            out: PathBuf::from("/Volumes/App/codex/nonexistent-v06a1-inspection"),
            timeout: Duration::from_secs(30),
            abi: render::pathtrace::TraceAbi::Compact4,
            mode: Mode::Inspect,
            format: OutputFormat::Png,
            oidn_library: None,
        };
        let error =
            prepare_recipe_with_reserve(options.clone(), Default::default(), 512 * 1024 * 1024)
                .await
                .err()
                .unwrap();
        assert!(error.contains("managed source admission exceeds"));
        assert!(!options.project.exists());
        assert!(!options.out.exists());
    });
}

#[test]
fn managed_cli_real_source_shares_one_domain_and_survives_inspection_drop() {
    pollster::block_on(async {
        let f = saved_fixture().await;
        let root = f._dir.path().join("Input.cell");
        let before = project_image(&root);
        let history = f.session.history_state();
        let mut owner = ManagedCliAdmission::new(1024 * 1024).unwrap();
        let domain = owner.domain.clone();
        let initial = domain.snapshot().unwrap();
        assert_eq!(initial.limit_bytes, 512 * 1024 * 1024);
        assert!(initial.live_reserved_bytes > REPORT_RESERVE + 1024 * 1024);
        let result = prepare_recipe_with_admission(
            options(&f, "ManagedSameDomain"),
            Default::default(),
            &mut owner,
        )
        .await
        .unwrap();
        assert!(!owner.entry.is_active()); // Atomic cover consumed the original H/report witness.
        let scope = result.managed_scope.as_ref().unwrap();
        assert!(scope.same_domain(&domain));
        assert!(
            result
                .input
                .source()
                .managed_scope()
                .unwrap()
                .same_domain(&domain)
        );
        let current = domain.snapshot().unwrap();
        assert_eq!(current.active_receipts, 1);
        assert!(result.input.statistics().managed_peak_bytes >= current.peak_reserved_bytes);
        let trace = result.input.clone();
        drop(result);
        drop(owner);
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            current.live_reserved_bytes
        );
        assert_eq!(project_image(&root), before);
        assert_eq!(f.session.history_state(), history);
        drop(trace);
        let retired = domain.snapshot().unwrap();
        assert_eq!(retired.live_reserved_bytes, retired.control_reserve_bytes);
        assert_eq!(retired.active_receipts, 0);
        assert_eq!(retired.peak_reserved_bytes, current.peak_reserved_bytes);
    });
}

#[test]
fn managed_project_adapter_adds_to_existing_keeper_and_failure_is_atomic() {
    let owner = ManagedCliAdmission::new(1024).unwrap();
    let scope = owner.scope.as_ref().unwrap();
    assert!(!owner.entry.is_active()); // Already transferred before provider/IO.
    assert!(
        owner
            .cache
            .managed_scope()
            .unwrap()
            .same_domain(&owner.domain)
    );
    assert!(
        owner
            .read_admission
            .same_handle(&owner.read_admission.clone())
    );
    let before = scope.snapshot().unwrap();
    owner
        .read_admission
        .reserve_known_layout(ProjectReadAdmissionPhase::WorkspaceManifestBytes, 23)
        .unwrap();
    owner
        .read_admission
        .reserve_known_layout(ProjectReadAdmissionPhase::HeadBytes, 31)
        .unwrap();
    let after = scope.snapshot().unwrap();
    assert_eq!(after.live_reserved_bytes, before.live_reserved_bytes + 54);
    assert_eq!(after.active_receipts, 1);
    assert_eq!(
        owner
            .read_admission
            .reserve_known_layout(ProjectReadAdmissionPhase::ProviderControl, u64::MAX),
        Err(ProjectReadAdmissionError::Overflow)
    );
    assert_eq!(scope.snapshot().unwrap(), after);
    assert_eq!(
        owner
            .read_admission
            .reserve_known_layout(ProjectReadAdmissionPhase::HeadBytes, after.limit_bytes),
        Err(ProjectReadAdmissionError::BudgetExceeded)
    );
    assert_eq!(scope.snapshot().unwrap(), after);
}

#[test]
fn managed_project_quota_refuses_provider_constructor_without_refund_or_io() {
    let owner = ManagedCliAdmission::new(0).unwrap();
    let scope = owner.scope.as_ref().unwrap();
    let initial = scope.snapshot().unwrap();
    scope
        .atomic_add_known(initial.limit_bytes - initial.live_reserved_bytes)
        .unwrap();
    let full = scope.snapshot().unwrap();
    assert!(
        DesktopProjectStoreProvider::new_with_read_admission(owner.read_admission.clone()).is_err()
    );
    assert_eq!(scope.snapshot().unwrap(), full);
    assert_eq!(full.live_reserved_bytes, 512 * 1024 * 1024);
    assert_eq!(full.active_receipts, 1);
}

#[test]
fn managed_project_saved_readonly_session_keeps_same_scope_after_inspection_and_source_drop() {
    pollster::block_on(async {
        let f = saved_fixture().await;
        let root = f._dir.path().join("Input.cell");
        let before = project_image(&root);
        let mut owner = ManagedCliAdmission::new(1024).unwrap();
        let domain = owner.domain.clone();
        let initial = domain.snapshot().unwrap();
        let inspection = prepare_recipe_with_admission(
            options(&f, "ProjectSameKeeper"),
            Default::default(),
            &mut owner,
        )
        .await
        .unwrap();
        assert_eq!(
            inspection.session.access_mode().unwrap(),
            ProjectAccessMode::ReadOnly
        );
        assert!(
            inspection
                .managed_scope
                .as_ref()
                .unwrap()
                .same_domain(&domain)
        );
        assert!(
            inspection
                .input
                .source()
                .managed_scope()
                .unwrap()
                .same_domain(&domain)
        );
        let open = domain.snapshot().unwrap();
        assert!(open.live_reserved_bytes > initial.live_reserved_bytes);
        let session = inspection.session.clone();
        drop(inspection);
        drop(owner);
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            open.live_reserved_bytes
        );
        assert_eq!(project_image(&root), before);
        drop(session);
        let retired = domain.snapshot().unwrap();
        assert_eq!(retired.live_reserved_bytes, retired.control_reserve_bytes);
        assert_eq!(retired.active_receipts, 0);
    });
}
