//! True Project sources frozen by the established Recipe resolver.
use super::*;
use crate::render_recipe_input::{RecipeInputRequest, derive_recipe_input, freeze_recipe_input};
use cell_3d::render_recipe::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::OperationContext;
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{AssetId, AssetKind, BlobId};
use db::{AssetPath, ProjectManifest, ProjectWorkspace};
use scene_editor::resource_cache::ResourceCache;
use std::cell::Cell;
use std::collections::BTreeMap;

#[test]
fn managed_owner_reserve_is_retained_once_across_cold_and_derived_phases() {
    pollster::block_on(async {
        let (_fixture, _session, _cache, source) = sealed([0.; 3], RecipeEnvironment::None).await;
        let plain =
            build_trace_recipe_input(source.clone(), Default::default(), &|| false).unwrap();
        let reserve = 1024 * 1024;
        let budget = TraceRecipeBudget {
            reserved_managed_owner_bytes: reserve,
            ..Default::default()
        };
        let cold = build_trace_recipe_input(source.clone(), budget, &|| false).unwrap();
        assert_eq!(cold.statistics().reserved_managed_owner_bytes, reserve);
        assert_eq!(cold.statistics().additional_old_trace_bytes, 0);
        assert_eq!(
            cold.statistics().managed_peak_bytes,
            plain.statistics().managed_peak_bytes + reserve
        );
        assert_eq!(
            cold.prepared().content_digest(),
            plain.prepared().content_digest()
        );
        let exact = cold.statistics().managed_peak_bytes;
        assert!(
            build_trace_recipe_input(
                source.clone(),
                TraceRecipeBudget {
                    max_managed_cpu_bytes: exact,
                    ..budget
                },
                &|| false
            )
            .is_ok()
        );
        assert!(
            build_trace_recipe_input(
                source.clone(),
                TraceRecipeBudget {
                    max_managed_cpu_bytes: exact - 1,
                    ..budget
                },
                &|| false
            )
            .is_err()
        );
        let hot_plain =
            derive_trace_recipe_input(source.clone(), &plain, Default::default(), &|| false)
                .unwrap();
        let hot = derive_trace_recipe_input(source.clone(), &cold, budget, &|| false).unwrap();
        assert_eq!(hot.statistics().reserved_managed_owner_bytes, reserve);
        assert_eq!(
            hot.statistics().managed_peak_bytes,
            hot_plain.statistics().managed_peak_bytes + reserve
        );
        assert!(Arc::ptr_eq(hot.prepared(), cold.prepared()));
        assert!(
            derive_trace_recipe_input(
                source,
                &cold,
                TraceRecipeBudget {
                    max_managed_cpu_bytes: hot.statistics().managed_peak_bytes - 1,
                    ..budget
                },
                &|| false
            )
            .is_err()
        );
    });
}

struct Fixture {
    _dir: tempfile::TempDir,
    session: Arc<DesktopProjectSession>,
    model: AssetRef,
    texture: AssetRef,
    recipe: AssetId,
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
async fn texture(
    session: &DesktopProjectSession,
    name: &str,
    red: u16,
    format: PixelFormat,
) -> AssetRef {
    let bytes = if format == PixelFormat::Rgba16Float {
        [red, 0x4000, 0x4000, 0x3c00]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
            .repeat(4)
    } else {
        vec![255; 16]
    };
    import(
        session,
        name,
        AssetDocument::new(AssetData::Texture(TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: BlobId::for_bytes(&bytes),
                len: bytes.len() as u64,
            }],
            mips: vec![TextureMip {
                width: 2,
                height: 2,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset: 0,
                    len: bytes.len() as u64,
                }],
            }],
        })),
        vec![("pixels", bytes)],
    )
    .await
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
            thumbnail_view: Default::default(),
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
        .prefix("trace-recipe-input-")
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
    let texture = texture(&session, "Environment", 0x4000, PixelFormat::Rgba16Float).await;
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
        texture,
        recipe,
    }
}
async fn request(f: &Fixture, session: &ProjectSessionHandle) -> RecipeInputRequest {
    let project = session.manifest().project_id;
    let revision = ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let a = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset: f.recipe,
                expected_project_revision: revision,
                max_bytes: MAX_RENDER_RECIPE_BYTES as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    RecipeInputRequest {
        project,
        asset: f.recipe,
        project_revision: revision,
        author_revision: a.document.revision,
        author_cursor: session.author_cursor().unwrap(),
        definition: RenderRecipeAsset::decode(&a.document.bytes)
            .unwrap()
            .definition(),
    }
}

async fn sealed(
    origin: [f64; 3],
    environment: RecipeEnvironment,
) -> (
    Fixture,
    ProjectSessionHandle,
    Arc<ResourceCache>,
    Arc<FrozenRecipeInput>,
) {
    let fixture = fixture(origin).await;
    let session: ProjectSessionHandle = fixture.session.clone();
    let cache = Arc::new(ResourceCache::default());
    let mut request = request(&fixture, &session).await;
    request.definition.environment = environment;
    request.definition.settings.stage = RecipeStage::None;
    request.definition.settings.lighting = RecipeLighting::None;
    request.definition.settings.camera.origin = origin;
    let source = Arc::new(
        freeze_recipe_input(
            &session,
            request,
            OperationContext::default(),
            cache.clone(),
            None,
        )
        .await
        .unwrap(),
    );
    (fixture, session, cache, source)
}
#[test]
fn trace_recipe_cpu_black_builtin_hdr_keep_exact_sources_and_single_intensity_rotation() {
    pollster::block_on(async {
        let (f, session, cache, black) = sealed([0.; 3], RecipeEnvironment::None).await;
        let history = f.session.history_state();
        let black_trace =
            build_trace_recipe_input(black.clone(), Default::default(), &|| false).unwrap();
        assert_eq!(
            black_trace.configured().scene().environment.pixels,
            vec![[0.; 3]]
        );
        let mut r = request(&f, &session).await;
        r.definition.settings = black.definition().settings.clone();
        r.definition.environment = RecipeEnvironment::Builtin {
            profile: RecipeBuiltinEnvironment::NeutralStudio,
        };
        let builtin = Arc::new(
            freeze_recipe_input(
                &session,
                r,
                OperationContext::default(),
                cache.clone(),
                Some(&black),
            )
            .await
            .unwrap(),
        );
        let result = build_trace_recipe_input(builtin, Default::default(), &|| false).unwrap();
        assert_eq!(
            result.configured().scene().environment.pixels,
            vec![[0.04; 3]]
        );
        let mut r = request(&f, &session).await;
        r.definition.settings = black.definition().settings.clone();
        r.definition.settings.trace.environment_intensity = 2.5;
        r.definition.settings.trace.environment_rotation_radians = 0.3;
        r.definition.environment = RecipeEnvironment::Texture {
            texture: f.texture,
            mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
        };
        let hdr = Arc::new(
            freeze_recipe_input(
                &session,
                r,
                OperationContext::default(),
                cache,
                Some(&black),
            )
            .await
            .unwrap(),
        );
        let source_ptr = hdr.model().clone();
        let env_ptr = hdr.environment_snapshot().unwrap().clone();
        let result = build_trace_recipe_input(hdr.clone(), Default::default(), &|| false).unwrap();
        assert_eq!(
            result.configured().scene().environment.pixels,
            vec![[2.; 3]; 4]
        );
        assert_eq!(result.configured().scene().environment.intensity, 1.);
        assert_eq!(result.configured().scene().environment.rotation, 0.);
        assert_eq!(result.settings().environment_intensity, 2.5);
        assert_eq!(result.settings().environment_rotation, 0.3);
        assert_eq!(
            result.configured().model(),
            f.model
                .revision
                .map(|revision| ResourceVersion {
                    asset: f.model.asset,
                    revision
                })
                .unwrap()
        );
        assert!(Arc::ptr_eq(hdr.model(), &source_ptr));
        assert!(Arc::ptr_eq(hdr.environment_snapshot().unwrap(), &env_ptr));
        assert_eq!(f.session.history_state(), history);
    });
}
#[test]
fn trace_recipe_cpu_hot32_preserves_phase_and_b_p_frame_without_copy_or_prepare() {
    pollster::block_on(async {
        let (f, session, cache, source) = sealed([1e12, 0., 0.], RecipeEnvironment::None).await;
        let first =
            build_trace_recipe_input(source.clone(), Default::default(), &|| false).unwrap();
        assert_eq!(first.source_origin(), [1e12, 0., 0.]);
        assert_ne!(first.prepared_origin(), [0.; 3]);
        let original_camera = source.definition().settings.parameters();
        assert_eq!(
            first.camera(),
            camera_at(
                &original_camera,
                first.source_origin(),
                first.prepared_origin()
            )
            .unwrap()
        );
        let scene = first.configured().scene();
        let meshes = scene.meshes.as_ptr();
        let positions = scene.meshes[0].geometry.positions.as_ptr();
        let env = scene.environment.pixels.as_ptr();
        let cache_before = cache.stats();
        let history = f.session.history_state();
        for n in 0..32 {
            let mut definition = source.definition().clone();
            definition.settings.output.exposure_ev = n as f32 / 10.;
            definition.settings.trace.environment_intensity = 1. + n as f32 / 100.;
            definition.settings.camera.origin[0] += 0.125;
            let next = Arc::new(
                derive_recipe_input(
                    &session,
                    source.author_key(),
                    Arc::new(definition),
                    &cache,
                    &source,
                    &OperationContext::default(),
                )
                .unwrap(),
            );
            let derived =
                derive_trace_recipe_input(next.clone(), &first, Default::default(), &|| false)
                    .unwrap();
            assert!(Arc::ptr_eq(first.configured(), derived.configured()));
            assert!(Arc::ptr_eq(first.prepared(), derived.prepared()));
            assert_eq!(derived.configured().scene().meshes.as_ptr(), meshes);
            assert_eq!(
                derived.configured().scene().meshes[0]
                    .geometry
                    .positions
                    .as_ptr(),
                positions
            );
            assert_eq!(
                derived.configured().scene().environment.pixels.as_ptr(),
                env
            );
            assert_eq!(derived.statistics().model_copy_peak_bytes, 0);
            assert_eq!(derived.statistics().environment_decode_peak_bytes, 0);
            assert_eq!(derived.statistics().preparation_peak_bytes, 0);
            assert_eq!(derived.statistics().preparation_preflight_peak_bytes, 0);
            assert!(derived.statistics().reused_phase_base);
            assert_eq!(
                derived.statistics().additional_original_source_upper_bytes,
                source.statistics().retained_layout_upper_bytes
            );
            assert_eq!(
                derived.camera(),
                camera_at(
                    &next.definition().settings.parameters(),
                    first.source_origin(),
                    first.prepared_origin()
                )
                .unwrap()
            );
            assert_eq!(
                derived.settings(),
                trace_settings_at(
                    &next.definition().settings.parameters(),
                    first.source_origin(),
                    first.prepared_origin()
                )
                .unwrap()
            );
        }
        assert_eq!(cache.stats(), cache_before);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn trace_recipe_cpu_prepare_preflight_actual_scene_boundary_precedes_estimator() {
    pollster::block_on(async {
        let (f, _session, _cache, source) = sealed([0.; 3], RecipeEnvironment::None).await;
        let history = f.session.history_state();
        let input =
            build_trace_recipe_input(source.clone(), Default::default(), &|| false).unwrap();
        let scene = input.configured().scene();
        let base = source.statistics().retained_layout_upper_bytes
            + wrapper_bytes().unwrap()
            + input.statistics().configured_input_retained_bytes;
        let actual =
            bytes(estimate_preparation_preflight_bytes(scene, &|| false).unwrap()).unwrap();
        assert!(actual > 0);
        let mut stats = TraceRecipeStatistics::default();
        assert!(
            admit_preparation_preflight(
                scene,
                base,
                TraceRecipeBudget {
                    max_managed_cpu_bytes: base + actual - 1,
                    additional_old_trace_bytes: 0,
                    reserved_managed_owner_bytes: 0,
                },
                &mut stats,
                &|| false,
                None,
            )
            .err()
            .unwrap()
            .contains("budget")
        );
        assert_eq!(stats.preparation_preflight_peak_bytes, 0);
        admit_preparation_preflight(
            scene,
            base,
            TraceRecipeBudget {
                max_managed_cpu_bytes: base + actual,
                additional_old_trace_bytes: 0,
                reserved_managed_owner_bytes: 0,
            },
            &mut stats,
            &|| false,
            None,
        )
        .unwrap();
        assert_eq!(stats.preparation_preflight_peak_bytes, base + actual);
        assert!(
            admit_preparation_preflight(
                scene,
                base,
                Default::default(),
                &mut stats,
                &|| true,
                None
            )
            .err()
            .unwrap()
            .contains("cancelled")
        );
        assert!(Arc::ptr_eq(input.source(), &source));
        assert_eq!(f.session.history_state(), history);
    });
}
#[test]
fn trace_recipe_cpu_budget_overflow_extra_original_and_cancel_do_not_mutate_sources() {
    pollster::block_on(async {
        let (_f, session, cache, source) = sealed([0.; 3], RecipeEnvironment::None).await;
        let before = source.model().clone();
        assert!(
            build_trace_recipe_input(
                source.clone(),
                TraceRecipeBudget {
                    max_managed_cpu_bytes: 512 * 1024 * 1024,
                    additional_old_trace_bytes: u64::MAX,
                    reserved_managed_owner_bytes: 0,
                },
                &|| false
            )
            .is_err()
        );
        assert!(
            build_trace_recipe_input(
                source.clone(),
                TraceRecipeBudget {
                    max_managed_cpu_bytes: source.statistics().retained_layout_upper_bytes,
                    additional_old_trace_bytes: 0,
                    reserved_managed_owner_bytes: 0,
                },
                &|| false
            )
            .is_err()
        );
        assert!(build_trace_recipe_input(source.clone(), Default::default(), &|| true).is_err());
        let prepared =
            build_trace_recipe_input(source.clone(), Default::default(), &|| false).unwrap();
        // The successful cold path's final cancellation checkpoint is after
        // prepare. Repeating the identical input cancels there, rather than only
        // proving cancellation before any work was done.
        let calls = Cell::new(0usize);
        let probe = build_trace_recipe_input(source.clone(), Default::default(), &|| {
            calls.set(calls.get() + 1);
            false
        })
        .unwrap();
        let after_prepare_checkpoint = calls.get();
        assert!(after_prepare_checkpoint > 1);
        calls.set(0);
        let failed = build_trace_recipe_input(source.clone(), Default::default(), &|| {
            calls.set(calls.get() + 1);
            calls.get() == after_prepare_checkpoint
        });
        assert_eq!(calls.get(), after_prepare_checkpoint);
        assert!(failed.err().unwrap().contains("cancelled"));
        assert!(Arc::ptr_eq(prepared.source(), &source));
        assert_eq!(prepared.prepared_origin(), probe.prepared_origin());
        let mut d = source.definition().clone();
        d.settings.output.exposure_ev = 1.;
        let next = Arc::new(
            derive_recipe_input(
                &session,
                source.author_key(),
                Arc::new(d),
                &cache,
                &source,
                &OperationContext::default(),
            )
            .unwrap(),
        );
        let probe =
            derive_trace_recipe_input(next.clone(), &prepared, Default::default(), &|| false)
                .unwrap();
        assert!(probe.statistics().additional_original_source_upper_bytes > 0);
        let exact = probe.statistics().managed_peak_bytes;
        assert!(
            derive_trace_recipe_input(
                next,
                &prepared,
                TraceRecipeBudget {
                    max_managed_cpu_bytes: exact - 1,
                    additional_old_trace_bytes: 0,
                    reserved_managed_owner_bytes: 0,
                },
                &|| false
            )
            .is_err()
        );
        assert!(Arc::ptr_eq(source.model(), &before));
        assert_eq!(prepared.source_origin(), [0.; 3]);
    });
}
#[test]
fn trace_recipe_cpu_source_owner_environment_lighting_and_baseline_changes_are_cold() {
    pollster::block_on(async {
        let (f, session, cache, source) = sealed([0.; 3], RecipeEnvironment::None).await;
        let prepared =
            build_trace_recipe_input(source.clone(), Default::default(), &|| false).unwrap();
        let mut d = source.definition().clone();
        d.settings.lighting = RecipeLighting::Source;
        let changed = Arc::new(
            derive_recipe_input(
                &session,
                source.author_key(),
                Arc::new(d),
                &cache,
                &source,
                &OperationContext::default(),
            )
            .unwrap(),
        );
        assert!(
            derive_trace_recipe_input(changed, &prepared, Default::default(), &|| false)
                .err()
                .unwrap()
                .contains("cold")
        );
        let mut r = request(&f, &session).await;
        r.definition.settings = source.definition().settings.clone();
        r.definition.environment = RecipeEnvironment::Builtin {
            profile: RecipeBuiltinEnvironment::NeutralStudio,
        };
        let changed = Arc::new(
            freeze_recipe_input(
                &session,
                r,
                OperationContext::default(),
                cache.clone(),
                None,
            )
            .await
            .unwrap(),
        );
        assert!(
            derive_trace_recipe_input(changed, &prepared, Default::default(), &|| false).is_err()
        );
        // A separately sealed same-content Model snapshot owner is not a reusable phase.
        let mut r = request(&f, &session).await;
        r.definition = source.definition().clone();
        let detached = Arc::new(
            freeze_recipe_input(
                &session,
                r,
                OperationContext::default(),
                cache.clone(),
                None,
            )
            .await
            .unwrap(),
        );
        assert!(!Arc::ptr_eq(detached.model(), source.model()));
        assert!(
            derive_trace_recipe_input(detached, &prepared, Default::default(), &|| false).is_err()
        );
        assert_eq!(
            f.session
                .execute_command(
                    ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project {
                            id: source.author_key().project,
                        },
                        name: "Changed baseline".into(),
                    },
                    "Change real Project revision",
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let mut r = request(&f, &session).await;
        r.definition = source.definition().clone();
        let changed = Arc::new(
            freeze_recipe_input(&session, r, OperationContext::default(), cache, None)
                .await
                .unwrap(),
        );
        assert_ne!(changed.author_key(), source.author_key());
        assert!(
            derive_trace_recipe_input(changed, &prepared, Default::default(), &|| false)
                .err()
                .unwrap()
                .contains("cold")
        );
    });
}

#[test]
fn trace_recipe_cpu_source_expression_floating_root_and_absent_references() {
    pollster::block_on(async {
        let (f, session, cache, source) = sealed([0.; 3], RecipeEnvironment::None).await;
        let mut r = request(&f, &session).await;
        r.definition = source.definition().clone();
        r.definition.source = RecipeSource::Model {
            model: AssetRef {
                asset: f.model.asset,
                revision: None,
            },
        };
        let floating = Arc::new(
            freeze_recipe_input(
                &session,
                r,
                OperationContext::default(),
                cache.clone(),
                None,
            )
            .await
            .unwrap(),
        );
        let result =
            build_trace_recipe_input(floating.clone(), Default::default(), &|| false).unwrap();
        assert_eq!(result.configured().model(), floating.model().root);
        assert_eq!(floating.model().root.asset, f.model.asset);
        assert!(matches!(
            floating.definition().source,
            RecipeSource::Model {
                model: AssetRef { revision: None, .. }
            }
        ));
        let adapter = SnapshotSource(floating.model());
        let missing = AssetRef {
            asset: SequenceIdGenerator::new(918123).generate(),
            revision: f.model.revision,
        };
        assert!(adapter.resolve(&missing).is_none());
        assert!(
            adapter
                .block(&floating.model().models[&floating.model().root].blocks[0])
                .is_none()
        );
        // An arbitrary saved Texture cannot masquerade as the Recipe's Model.
        // The real resolver rejects it before a Frozen input can be created.
        let mut r = request(&f, &session).await;
        r.definition = floating.definition().clone();
        r.definition.source = RecipeSource::Model { model: f.texture };
        assert!(
            freeze_recipe_input(&session, r, OperationContext::default(), cache, None)
                .await
                .is_err()
        );
    });
}

#[test]
fn trace_recipe_cpu_preview_handoff_exact_key_and_whole_result_keepalive() {
    use asset_preview::{
        render_recipe_data::{
            RecipePreviewBaseline, RecipePreviewEnvironmentKey, RecipePreviewKey,
        },
        render_recipe_inspector::{RecipeAuthorVersion, RecipeCandidateKind, RecipeViewLease},
    };
    pollster::block_on(async {
        let (f, session, cache, black) = sealed([0.; 3], RecipeEnvironment::None).await;
        let mut request = request(&f, &session).await;
        request.definition = black.definition().clone();
        request.definition.environment = RecipeEnvironment::Texture {
            texture: f.texture,
            mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
        };
        let source = Arc::new(
            freeze_recipe_input(
                &session,
                request,
                OperationContext::default(),
                cache,
                Some(&black),
            )
            .await
            .unwrap(),
        );
        let author = source.author_key();
        let RecipeEnvironmentProvenance::Texture {
            version,
            content_hash,
            mip_fingerprint,
        } = source.environment_provenance()
        else {
            panic!("real fixture must retain HDR provenance");
        };
        let key = RecipePreviewKey {
            baseline: RecipePreviewBaseline {
                author_cursor: author.author_cursor,
                saved_revision: author.saved_revision,
                dirty: author.dirty,
                content_hash: author.content_hash,
            },
            version: RecipeAuthorVersion {
                project: author.project,
                asset: author.asset,
                project_revision: author.project_revision,
                author_revision: author.author_revision,
            },
            // These are caller-owned installation stamps, not factory authority.
            lease: RecipeViewLease {
                session_generation: 1,
                view_generation: 3,
            },
            options_generation: 2,
            candidate_generation: 7,
            kind: RecipeCandidateKind::Draft,
            model: source.model().root,
            environment: RecipePreviewEnvironmentKey::Texture {
                version: *version,
                content_hash: *content_hash,
                mip_fingerprint: *mip_fingerprint,
            },
        };
        let caller_overlap = vec![0u8; 1024];
        let borrowed = caller_overlap.capacity() as u64;
        let input = Arc::new(
            build_trace_recipe_input(
                source.clone(),
                TraceRecipeBudget {
                    additional_old_trace_bytes: borrowed,
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap(),
        );
        let history = f.session.history_state();
        let mut bad = key.clone();
        bad.version.project = SequenceIdGenerator::new(712311).generate();
        assert!(input.preview_data(bad).is_err());
        let mut bad = key.clone();
        bad.version.asset = f.model.asset;
        assert!(input.preview_data(bad).is_err());
        let mut bad = key.clone();
        bad.version.project_revision = author.project_revision.next().unwrap();
        assert!(input.preview_data(bad).is_err());
        let mut bad = key.clone();
        bad.version.author_revision += 1;
        assert!(input.preview_data(bad).is_err());
        let mut bad = key.clone();
        bad.baseline.author_cursor = Some(ProjectEditCursor {
            session: SequenceIdGenerator::new(712313).generate(),
            seq: 333,
        });
        assert!(input.preview_data(bad).is_err());
        let mut bad = key.clone();
        bad.baseline.saved_revision = Some(SequenceIdGenerator::new(712314).generate());
        assert!(input.preview_data(bad).is_err());
        let mut bad = key.clone();
        bad.baseline.dirty = !bad.baseline.dirty;
        assert!(input.preview_data(bad).is_err());
        let mut bad = key.clone();
        bad.baseline.content_hash = BlobId::for_bytes(b"wrong author");
        assert!(input.preview_data(bad).is_err());
        let mut bad = key.clone();
        bad.model.asset = f.texture.asset;
        assert!(input.preview_data(bad).is_err());
        let mut bad = key.clone();
        bad.model.revision = SequenceIdGenerator::new(712315).generate();
        assert!(input.preview_data(bad).is_err());
        for mismatch in [
            RecipePreviewEnvironmentKey::Black,
            RecipePreviewEnvironmentKey::BuiltinNeutral,
        ] {
            let mut bad = key.clone();
            bad.environment = mismatch;
            assert!(input.preview_data(bad).is_err());
        }
        let RecipePreviewEnvironmentKey::Texture {
            version,
            content_hash,
            mip_fingerprint,
        } = key.environment.clone()
        else {
            unreachable!()
        };
        for mismatch in [
            RecipePreviewEnvironmentKey::Texture {
                version: source.model().root,
                content_hash,
                mip_fingerprint,
            },
            RecipePreviewEnvironmentKey::Texture {
                version,
                content_hash: BlobId::for_bytes(b"wrong HDR content"),
                mip_fingerprint,
            },
            RecipePreviewEnvironmentKey::Texture {
                version,
                content_hash,
                mip_fingerprint: BlobId::for_bytes(b"wrong mip fingerprint"),
            },
        ] {
            let mut bad = key.clone();
            bad.environment = mismatch;
            assert!(input.preview_data(bad).is_err());
        }
        let hot = derive_trace_recipe_input(source.clone(), &input, Default::default(), &|| false)
            .unwrap();
        let tight = Arc::new(
            derive_trace_recipe_input(
                source.clone(),
                &input,
                TraceRecipeBudget {
                    max_managed_cpu_bytes: hot.statistics().managed_peak_bytes,
                    additional_old_trace_bytes: 0,
                    reserved_managed_owner_bytes: 0,
                },
                &|| false,
            )
            .unwrap(),
        );
        assert!(
            tight
                .preview_data(key.clone())
                .err()
                .unwrap()
                .contains("budget")
        );
        drop(tight);
        drop(hot);
        let weak_input = Arc::downgrade(&input);
        let weak_source = Arc::downgrade(&source);
        let weak_configured = Arc::downgrade(input.configured());
        let weak_prepared = Arc::downgrade(input.prepared());
        let data = input.preview_data(key.clone()).unwrap();
        assert_eq!(
            data.retained_owned_cpu_upper_bytes(),
            data.retained_cpu_upper_bytes()
                .checked_sub(borrowed)
                .unwrap()
        );
        assert!(data.retained_owned_cpu_upper_bytes() > 0);
        assert_eq!(data.key(), &key);
        assert!(Arc::ptr_eq(data.definition(), source.definition_owner()));
        assert!(Arc::ptr_eq(data.configured(), input.configured()));
        assert!(Arc::ptr_eq(data.prepared(), input.prepared()));
        assert_eq!(data.camera(), input.camera());
        assert_eq!(data.settings(), input.settings());
        assert_eq!(data.output(), input.output());
        assert!(data.retained_cpu_upper_bytes() >= input.statistics().managed_peak_bytes);
        assert!(
            data.retained_cpu_upper_bytes() <= TraceRecipeBudget::default().max_managed_cpu_bytes
        );
        assert_eq!(f.session.history_state(), history);
        drop(input);
        drop(source);
        assert!(weak_input.upgrade().is_some());
        assert!(weak_source.upgrade().is_some());
        assert!(weak_configured.upgrade().is_some());
        assert!(weak_prepared.upgrade().is_some());
        drop(data);
        assert!(weak_input.upgrade().is_none());
        assert!(weak_source.upgrade().is_none());
        assert!(weak_configured.upgrade().is_none());
        assert!(weak_prepared.upgrade().is_none());
    });
}

#[test]
fn trace_recipe_explicit_lights_use_source_relative_frame_and_keep_hot_phase_and_author() {
    pollster::block_on(async {
        let (f, session, cache, source) = sealed([1e12, 0., 0.], RecipeEnvironment::None).await;
        let history = f.session.history_state();
        let mut d = source.definition().clone();
        d.settings.lighting = RecipeLighting::Lights {
            recipe: StudioRecipe {
                preset: None,
                enabled: true,
                include_source_lights: false,
                intensity: 2.,
                lights: vec![StudioLight::Rectangle {
                    position: [-0.5, 0.5, 1.],
                    target: [-0.5, 0.5, 0.],
                    size: [1., 2.],
                    radiance: [1., 2., 3.],
                }],
            },
        };
        let frozen = Arc::new(
            derive_recipe_input(
                &session,
                source.author_key(),
                Arc::new(d),
                &cache,
                &source,
                &OperationContext::default(),
            )
            .unwrap(),
        );
        let before = frozen.definition().clone();
        let cold = Arc::new(
            build_trace_recipe_input(frozen.clone(), Default::default(), &|| false).unwrap(),
        );
        use asset_preview::{
            render_recipe_data::{
                RecipePreviewBaseline, RecipePreviewEnvironmentKey, RecipePreviewKey,
            },
            render_recipe_inspector::{RecipeAuthorVersion, RecipeCandidateKind, RecipeViewLease},
        };
        let author = frozen.author_key();
        let key = RecipePreviewKey {
            baseline: RecipePreviewBaseline {
                author_cursor: author.author_cursor,
                saved_revision: author.saved_revision,
                dirty: author.dirty,
                content_hash: author.content_hash,
            },
            version: RecipeAuthorVersion {
                project: author.project,
                asset: author.asset,
                project_revision: author.project_revision,
                author_revision: author.author_revision,
            },
            lease: RecipeViewLease {
                session_generation: 1,
                view_generation: 1,
            },
            options_generation: 1,
            candidate_generation: 1,
            kind: RecipeCandidateKind::Draft,
            model: frozen.model().root,
            environment: RecipePreviewEnvironmentKey::Black,
        };
        let dto = cold.preview_data(key).unwrap();
        assert!(Arc::ptr_eq(dto.configured(), cold.configured()));
        assert_eq!(dto.definition().settings.lighting, before.settings.lighting);
        assert_eq!(cold.source_origin(), [1e12, 0., 0.]);
        assert_eq!(cold.configured().scene().lights.len(), 1);
        let render::pathtrace::input::TraceLight::Rectangle {
            corner,
            u,
            v,
            radiance,
        } = cold.configured().scene().lights[0]
        else {
            panic!()
        };
        assert_eq!(corner, [0.5, 0., 1.]);
        assert_eq!(u, [-1., 0., 0.]);
        assert_eq!(v, [0., 2., 0.]);
        assert_eq!(radiance, [2., 4., 6.]);
        assert!(cold.statistics().recipe_parameters_upper_bytes > 0);
        assert!(cold.statistics().lighting_composition_peak_bytes > 0);
        let budget = TraceRecipeBudget {
            max_managed_cpu_bytes: cold.statistics().managed_peak_bytes - 1,
            ..Default::default()
        };
        assert!(build_trace_recipe_input(frozen.clone(), budget, &|| false).is_err());
        let mut hot = before.clone();
        hot.settings.output.exposure_ev = 1.;
        let hot = Arc::new(
            derive_recipe_input(
                &session,
                frozen.author_key(),
                Arc::new(hot),
                &cache,
                &frozen,
                &OperationContext::default(),
            )
            .unwrap(),
        );
        let derived = derive_trace_recipe_input(hot, &cold, Default::default(), &|| false).unwrap();
        assert!(Arc::ptr_eq(derived.configured(), cold.configured()));
        assert_eq!(derived.statistics().lighting_composition_peak_bytes, 0);
        let mut changed = before.clone();
        let RecipeLighting::Lights { recipe } = &mut changed.settings.lighting else {
            panic!()
        };
        recipe.intensity = 3.;
        let changed = Arc::new(
            derive_recipe_input(
                &session,
                frozen.author_key(),
                Arc::new(changed),
                &cache,
                &frozen,
                &OperationContext::default(),
            )
            .unwrap(),
        );
        assert!(derive_trace_recipe_input(changed, &cold, Default::default(), &|| false).is_err());
        assert_eq!(frozen.definition(), &before);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn managed_cli_trace_refuses_existing_scope_above_smaller_caller_cap_before_mutation() {
    use editor_resources::managed_source_admission::ManagedSourceAdmission;
    use scene_editor::resource_cache::ResourceCacheLimits;
    let domain = ManagedSourceAdmission::new(MAX_MANAGED_CPU).unwrap();
    let cache =
        ResourceCache::new_with_managed_admission(ResourceCacheLimits::default(), domain.clone())
            .unwrap();
    let scope = cache.managed_scope().unwrap();
    let before = domain.snapshot().unwrap();
    let budget = TraceRecipeBudget {
        max_managed_cpu_bytes: before.peak_reserved_bytes - 1,
        ..Default::default()
    };
    let mut stats = TraceRecipeStatistics::default();
    let error = admit(
        before.control_reserve_bytes + 1,
        0,
        budget,
        &mut stats,
        Some(&scope),
    )
    .unwrap_err();
    assert!(error.contains("existing managed scope exceeds caller CPU budget"));
    assert_eq!(stats, TraceRecipeStatistics::default());
    assert_eq!(domain.snapshot().unwrap(), before);
}

#[test]
fn managed_cli_phasebase_last_scope_survives_trace_wrapper_and_retires_last_owner() {
    pollster::block_on(async {
        let (_dir, options, _writer) = crate::recipe_render_cli::tests::saved_job_fixture().await;
        let mut owner = crate::recipe_render_cli::ManagedCliAdmission::new(1024).unwrap();
        let domain = owner.domain.clone();
        let inspection = crate::recipe_render_cli::prepare_recipe_with_admission(
            options,
            Default::default(),
            &mut owner,
        )
        .await
        .unwrap();
        let trace = inspection.input.clone();
        let phase = trace.base.clone();
        let before = domain.snapshot().unwrap();
        drop(inspection);
        drop(owner);
        drop(trace);
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            before.live_reserved_bytes
        );
        // Struct field declarations define Rust destruction order. There is no
        // synthetic GPU completion or destructor hook in this CPU-only check.
        let source = include_str!("trace_recipe_input.rs");
        for declaration in ["struct PhaseBase {", "pub struct TraceRecipeInput {"] {
            let fields = source
                .split_once(declaration)
                .unwrap()
                .1
                .split_once("\n}")
                .unwrap()
                .0;
            assert!(
                fields
                    .trim_end()
                    .ends_with("_managed_scope: Option<ManagedCacheScope>,")
            );
        }
        drop(phase);
        let after = domain.snapshot().unwrap();
        assert_eq!(after.live_reserved_bytes, after.control_reserve_bytes);
        assert_eq!(after.active_receipts, 0);
        assert_eq!(after.peak_reserved_bytes, before.peak_reserved_bytes);
    });
}
