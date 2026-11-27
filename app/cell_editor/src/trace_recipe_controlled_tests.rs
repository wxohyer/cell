//! Controlled Recipe CPU regressions through real Import/Command/Save/reopen.
//! No pre-existing project, fixed UUID, GPU device, or window is required.
use crate::render_recipe_input::{
    FrozenRecipeInput, RecipeEnvironmentProvenance, RecipeInputRequest, derive_recipe_input,
    freeze_recipe_input,
};
use crate::trace_recipe_input::{
    TraceRecipeInput, build_trace_recipe_input, derive_trace_recipe_input,
};
use asset_preview::{
    render_recipe_data::{RecipePreviewBaseline, RecipePreviewEnvironmentKey, RecipePreviewKey},
    render_recipe_inspector::{
        RecipeApplyRequest, RecipeAuthorVersion, RecipeCandidateKind, RecipeViewLease,
    },
    trace_recipe_data::{TraceRecipeHostInput, TraceRecipePreviewData},
    trace_recipe_preview::{TraceRecipeChange, TraceRecipeInterest},
};
use cell_3d::{asset::*, render_recipe::*};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetKind, AssetPath, BlobId, ProjectManifest, ProjectWorkspace};
use scene_editor::resource_cache::ResourceCache;
use std::{collections::BTreeMap, path::Path, sync::Arc};

struct Fixture {
    session: ProjectSessionHandle,
    source: Arc<FrozenRecipeInput>,
    cache: Arc<ResourceCache>,
    // Drop all session/cache owners before removing the temporary project.
    _dir: tempfile::TempDir,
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
        staged.push(ImportCandidateBlob {
            role: role.into(),
            blob: session
                .stage_import_blob(&run, &bytes, context.clone())
                .await
                .unwrap(),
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
            "Controlled Recipe fixture import".into(),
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

fn plane(material: AssetRef, rotation: [f64; 4]) -> (AssetDocument, Vec<u8>) {
    let mut geometry = Vec::new();
    for value in [-1f32, -1., 0., 1., -1., 0., 1., 1., 0., -1., 1., 0.] {
        geometry.extend(value.to_le_bytes());
    }
    for value in [0f32, 0., 1.].repeat(4) {
        geometry.extend(value.to_le_bytes());
    }
    for value in [0u32, 1, 2, 0, 2, 3] {
        geometry.extend(value.to_le_bytes());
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
    let document = AssetDocument::new(AssetData::Model(ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: BlobId::for_bytes(&geometry),
            len: geometry.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: LocalId::new("node").unwrap(),
            name: "Controlled plane".into(),
            parent: None,
            transform: Transform {
                rotation,
                ..Default::default()
            },
            mesh: Some(LocalId::new("mesh").unwrap()),
        }],
        meshes: vec![ModelMesh {
            id: LocalId::new("mesh").unwrap(),
            primitives: vec![MeshPrimitive {
                id: LocalId::new("plane").unwrap(),
                positions: stream(ElementFormat::F32x3, 4, 0, 48),
                indices: stream(ElementFormat::U32, 6, 96, 24),
                normals: Some(stream(ElementFormat::F32x3, 4, 48, 48)),
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                material_slot: Some(LocalId::new("surface").unwrap()),
                bounds: Bounds {
                    min: [-1., -1., 0.],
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
    }));
    (document, geometry)
}

fn controlled_settings(definition: &mut AuthorRecipeDefinition) {
    definition.settings.camera = RecipeCamera {
        origin: [0.; 3],
        position: [0., 0., 2.],
        target: [0.; 3],
        up: [0., 1., 0.],
        projection: RecipeProjection::Orthographic { half_height: 0.5 },
        fov_y_degrees: 45.,
        aspect_ratio: None,
        near: 0.01,
        far: None,
    };
    definition.settings.stage = RecipeStage::None;
    definition.settings.lighting = RecipeLighting::Source;
    definition.settings.trace = RecipeTrace {
        mask_filter: Default::default(),
        normal_filter: Default::default(),
        sampling: RecipeSampling::CounterHash,
        shadow_catcher: None,
        grounded_background: None,
        seed: 0,
        max_bounces: 2,
        diffuse_bounces: 0,
        glossy_bounces: 2,
        roulette_start: 3,
        environment_rotation_radians: 0.,
        environment_intensity: 1.,
        diagnostic: RecipeDiagnostic::Beauty,
        background: RecipeBackground::Environment,
    };
    definition.settings.output = RecipeOutput {
        display_profile: RecipeDisplayProfile::NarkowiczFit,
        size: [64, 64],
        samples_per_pixel: 1,
        batch_pixels: 4096,
        exposure_ev: 0.,
        denoise: RecipeDenoise::Off,
    };
}

async fn fixture() -> Fixture {
    fixture_with_axis([0., 0., 0., 1.], [0., 0., 2.], [0., 1., 0.]).await
}

async fn fixture_with_axis(rotation: [f64; 4], position: [f64; 3], up: [f64; 3]) -> Fixture {
    // CELL_QA_DIR supplies the unified artifact root on another machine/CI.
    let base = std::env::var_os("CELL_QA_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/Volumes/App/codex/Cell-raytrace-qa".into())
        .join("rt6/controlled-recipe-app-tests");
    assert!(
        base.is_absolute(),
        "CELL_QA_DIR must be an absolute artifact root"
    );
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("controlled-recipe-")
        .tempdir_in(base)
        .unwrap();
    let root = dir.path().join("Controlled.cell");
    let mut ids = SystemIdGenerator;
    let project = ids.generate();
    let workspace = ProjectWorkspace::create(
        &root,
        ProjectManifest::new(project, "Controlled Recipe CPU"),
    )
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
        name: "Controlled Recipe CPU".into(),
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
                db::ResourceCatalog::new(project, "Controlled Recipe CPU"),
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
    let writer = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
        .await
        .unwrap();
    writer
        .register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))
        .unwrap();
    writer
        .register_domain_adapter(Arc::new(scene_editor::RenderRecipeProjectAdapter::new()))
        .unwrap();
    let material = import(
        &writer,
        "RoughCoat",
        AssetDocument::new(AssetData::Material(MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: PbrExtensions {
                    clearcoat: PbrClearcoat {
                        weight: 1.,
                        roughness: 1.,
                        ior: 1.5,
                        tint: [0.; 3],
                    },
                    ..Default::default()
                },
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        })),
        vec![],
    )
    .await;
    let (document, geometry) = plane(material, rotation);
    let model = import(&writer, "Plane", document, vec![("geometry", geometry)]).await;
    let pixels: Vec<u8> = [0x3c00u16; 4]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    let environment = import(
        &writer,
        "WhiteEnvironment",
        AssetDocument::new(AssetData::Texture(TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba16Float,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: BlobId::for_bytes(&pixels),
                len: 8,
            }],
            mips: vec![TextureMip {
                width: 1,
                height: 1,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset: 0,
                    len: 8,
                }],
            }],
        })),
        vec![("pixels", pixels)],
    )
    .await;
    assert_eq!(
        writer
            .execute_command(
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: "Controlled.cellrenderrecipe".into(),
                    kind: scene_editor::render_recipe_asset_kind(),
                },
                "Create controlled Recipe",
            )
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    let recipe = writer
        .current_catalog()
        .asset_by_path(&AssetPath::new("Controlled.cellrenderrecipe").unwrap())
        .unwrap()
        .id;
    let author = writer
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset: recipe,
                expected_project_revision: writer.revision(),
                max_bytes: MAX_RENDER_RECIPE_BYTES as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    let mut definition = RenderRecipeAsset::decode(&author.document.bytes)
        .unwrap()
        .definition();
    definition.source = RecipeSource::Model { model };
    definition.environment = RecipeEnvironment::Texture {
        texture: environment,
        mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
    };
    controlled_settings(&mut definition);
    definition.settings.camera.position = position.map(|v| v as f32);
    definition.settings.camera.up = up.map(|v| v as f32);
    definition.validate().unwrap();
    let apply = RecipeApplyRequest {
        options_generation: 0,
        version: RecipeAuthorVersion {
            project,
            asset: recipe,
            project_revision: writer.revision(),
            author_revision: author.document.revision,
        },
        lease: RecipeViewLease {
            session_generation: 0,
            view_generation: 0,
        },
        target: scene_editor::render_recipe_root_ref(recipe),
        definition: definition.clone(),
    };
    assert_eq!(
        writer
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: recipe,
                    request: apply.semantic_request(ids.generate()).unwrap(),
                },
                "Apply controlled Recipe",
            )
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(
        writer
            .execute_command(ProjectCommand::SaveAll, "Save controlled fixture")
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    drop(writer);
    let session: ProjectSessionHandle = Arc::new(
        DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap(),
    );
    session
        .register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::RenderRecipeProjectAdapter::new()))
        .unwrap();
    let revision = ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let reopened = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset: recipe,
                expected_project_revision: revision,
                max_bytes: MAX_RENDER_RECIPE_BYTES as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        RenderRecipeAsset::decode(&reopened.document.bytes)
            .unwrap()
            .definition(),
        definition
    );
    let cache = Arc::new(ResourceCache::default());
    let source = Arc::new(
        freeze_recipe_input(
            &session,
            RecipeInputRequest {
                project,
                asset: recipe,
                project_revision: revision,
                author_revision: reopened.document.revision,
                author_cursor: session.author_cursor().unwrap(),
                definition,
            },
            OperationContext::default(),
            cache.clone(),
            None,
        )
        .await
        .unwrap(),
    );
    Fixture {
        _dir: dir,
        session,
        cache,
        source,
    }
}

fn changed(
    fixture: &Fixture,
    update: impl FnOnce(&mut AuthorRecipeDefinition),
) -> Arc<FrozenRecipeInput> {
    let mut definition = fixture.source.definition().clone();
    update(&mut definition);
    Arc::new(
        derive_recipe_input(
            &fixture.session,
            fixture.source.author_key(),
            Arc::new(definition),
            &fixture.cache,
            &fixture.source,
            &OperationContext::default(),
        )
        .unwrap(),
    )
}

fn preview_key(source: &FrozenRecipeInput, generation: u64) -> RecipePreviewKey {
    let author = source.author_key();
    let RecipeEnvironmentProvenance::Texture {
        version,
        content_hash,
        mip_fingerprint,
    } = source.environment_provenance()
    else {
        panic!("fixture must retain its real texture source");
    };
    RecipePreviewKey {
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
        candidate_generation: generation,
        kind: RecipeCandidateKind::Draft,
        model: source.model().root,
        environment: RecipePreviewEnvironmentKey::Texture {
            version: *version,
            content_hash: *content_hash,
            mip_fingerprint: *mip_fingerprint,
        },
    }
}

fn dto(input: &Arc<TraceRecipeInput>) -> TraceRecipeHostInput {
    let admitted = input.preview_data(preview_key(input.source(), 1)).unwrap();
    TraceRecipeHostInput {
        key: preview_key(input.source(), 1),
        definition: input.source().definition_owner().clone(),
        configured: input.configured().clone(),
        prepared: input.prepared().clone(),
        render_plan: Some(input.render_plan().clone()),
        source_origin: input.source_origin(),
        prepared_origin: input.prepared_origin(),
        camera: input.camera(),
        settings: input.settings(),
        output: input.output().clone(),
        retained_cpu_upper_bytes: admitted.retained_cpu_upper_bytes(),
        additional_old_trace_cpu_bytes: 0,
    }
}

fn project_bytes(root: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
    fn walk(root: &Path, at: &Path, result: &mut BTreeMap<std::path::PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, result);
            } else {
                result.insert(
                    path.strip_prefix(root).unwrap().into(),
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
fn controlled_recipe_saved_source_cold_factory_preserves_real_rough_author() {
    pollster::block_on(async {
        let fixture = fixture().await;
        let root = fixture._dir.path().join("Controlled.cell");
        let before = project_bytes(&root);
        let history = fixture.session.history_state().unwrap();
        let input = build_trace_recipe_input(fixture.source.clone(), Default::default(), &|| false)
            .unwrap();
        assert!(input.render_plan().is_controlled());
        assert!(input.prepared().requires_controlled_recipe_plan());
        assert!(!input.statistics().reused_phase_base);
        assert!(input.statistics().model_copy_peak_bytes > 0);
        assert!(input.statistics().preparation_peak_bytes > 0);
        for material in fixture.source.model().materials.values() {
            let MaterialModel::Pbr { extensions, .. } = &material.model else {
                panic!("controlled author must remain PBR");
            };
            assert_eq!(extensions.clearcoat.roughness, 1.);
            assert_eq!(extensions.clearcoat.weight, 1.);
        }
        assert_eq!(fixture.source.model().materials.len(), 1);
        let scene = input.configured().scene();
        let actual = &scene.materials[scene.instances[0].material];
        assert_eq!(actual.extensions.clearcoat.roughness, 1.);
        assert_eq!(actual.extensions.clearcoat.ior, 1.5);
        assert_eq!(actual.extensions.clearcoat.tint, [0.; 3]);
        // The same intrinsic author source is now legal in ordinary PBR preparation,
        // while this exact Recipe still retains its distinct controlled owner.
        let ordinary = render::pathtrace::prepare::prepare(scene).unwrap();
        assert!(!ordinary.requires_controlled_recipe_plan());
        assert_eq!(
            ordinary.input_profile(),
            render::pathtrace::prepare::ROUGH_PBR_PREPARED_INPUT_PROFILE
        );
        assert_eq!(project_bytes(&root), before);
        assert_eq!(fixture.session.history_state().unwrap(), history);
    });
}

#[test]
fn controlled_recipe_exposure_derive_shares_phase_and_seed_change_requires_cold() {
    pollster::block_on(async {
        let fixture = fixture().await;
        let first = Arc::new(
            build_trace_recipe_input(fixture.source.clone(), Default::default(), &|| false)
                .unwrap(),
        );
        let history = fixture.session.history_state().unwrap();
        let exposed = changed(&fixture, |d| d.settings.output.exposure_ev = 1.);
        assert!(first.can_derive_runtime_config(&exposed).unwrap());
        let hot = Arc::new(
            derive_trace_recipe_input(exposed.clone(), &first, Default::default(), &|| false)
                .unwrap(),
        );
        assert!(Arc::ptr_eq(first.configured(), hot.configured()));
        assert!(Arc::ptr_eq(first.prepared(), hot.prepared()));
        let stats = hot.statistics();
        assert!(stats.reused_phase_base);
        assert_eq!(stats.model_copy_peak_bytes, 0);
        assert_eq!(stats.environment_decode_peak_bytes, 0);
        assert_eq!(stats.preparation_preflight_peak_bytes, 0);
        assert_eq!(stats.preparation_peak_bytes, 0);
        let mut interest = TraceRecipeInterest::default();
        let old = first.preview_data(preview_key(&fixture.source, 1)).unwrap();
        assert_eq!(
            interest.set_data(Some(old)).unwrap(),
            TraceRecipeChange::NewSource
        );
        let display = hot.preview_data(preview_key(&exposed, 2)).unwrap();
        assert_eq!(
            interest.set_data(Some(display)).unwrap(),
            TraceRecipeChange::DisplayOnly
        );
        let seeded = changed(&fixture, |d| d.settings.trace.seed = 1);
        assert!(!first.can_derive_runtime_config(&seeded).unwrap());
        assert!(
            derive_trace_recipe_input(seeded.clone(), &first, Default::default(), &|| false)
                .is_err()
        );
        let cold = Arc::new(
            build_trace_recipe_input(seeded.clone(), Default::default(), &|| false).unwrap(),
        );
        assert_eq!(cold.settings().seed, 1);
        assert!(!Arc::ptr_eq(first.prepared(), cold.prepared()));
        assert!(!Arc::ptr_eq(first.configured(), cold.configured()));
        assert!(!cold.statistics().reused_phase_base);
        let next = cold.preview_data(preview_key(&seeded, 3)).unwrap();
        assert_eq!(
            interest.set_data(Some(next)).unwrap(),
            TraceRecipeChange::NewSource
        );
        assert_eq!(fixture.session.history_state().unwrap(), history);
    });
}

#[test]
fn controlled_recipe_rejects_out_of_profile_candidate_parameters() {
    pollster::block_on(async {
        let fixture = fixture().await;
        let history = fixture.session.history_state().unwrap();
        for mode in 0..5 {
            let source = changed(&fixture, |d| match mode {
                0 => d.settings.trace.seed = 8,
                1 => d.settings.trace.max_bounces = 3,
                2 => d.settings.output.samples_per_pixel = 3,
                3 => d.settings.output.batch_pixels = 4095,
                _ => d.settings.output.size = [65, 64],
            });
            assert!(
                build_trace_recipe_input(source, Default::default(), &|| false).is_err(),
                "mode {mode} must remain unsupported before GPU work"
            );
        }
        assert_eq!(fixture.session.history_state().unwrap(), history);
    });
}

#[test]
fn controlled_recipe_multispp_requires_cold_plan_and_keeps_author_history() {
    pollster::block_on(async {
        let fixture = fixture().await;
        let history = fixture.session.history_state().unwrap();
        let root = fixture._dir.path().join("Controlled.cell");
        let before = project_bytes(&root);
        let first = Arc::new(
            build_trace_recipe_input(fixture.source.clone(), Default::default(), &|| false)
                .unwrap(),
        );
        for spp in [2, 16, 64] {
            let source = changed(&fixture, |d| d.settings.output.samples_per_pixel = spp);
            assert!(!first.can_derive_runtime_config(&source).unwrap());
            assert!(
                derive_trace_recipe_input(source.clone(), &first, Default::default(), &|| false)
                    .is_err()
            );
            let cold = Arc::new(
                build_trace_recipe_input(source.clone(), Default::default(), &|| false).unwrap(),
            );
            assert_eq!(cold.output().samples_per_pixel, spp);
            assert!(cold.render_plan().is_controlled());
            assert!(!Arc::ptr_eq(first.prepared(), cold.prepared()));
            assert!(!cold.statistics().reused_phase_base);
            let admitted = cold
                .preview_data(preview_key(&source, u64::from(spp)))
                .unwrap();
            assert_eq!(admitted.output().samples_per_pixel, spp);
        }
        for mode in 0..3 {
            let source = changed(&fixture, |d| {
                d.settings.output.samples_per_pixel = 64;
                match mode {
                    0 => d.settings.trace.seed = 2,
                    1 => d.settings.trace.max_bounces = 1,
                    _ => d.settings.output.samples_per_pixel = 32,
                }
            });
            assert!(build_trace_recipe_input(source, Default::default(), &|| false).is_err());
        }
        assert_eq!(project_bytes(&root), before);
        assert_eq!(fixture.session.history_state().unwrap(), history);
    });
}

#[test]
fn controlled_recipe_six_world_axes_keep_formal_model_trs_and_saved_source() {
    pollster::block_on(async {
        let rotations = [
            [0., 0., 0., 1.],
            [1., 0., 0., 0.],
            [0.5, 0.5, 0.5, 0.5],
            [-0.5, -0.5, -0.5, 0.5],
            [0.5, -0.5, -0.5, 0.5],
            [0.5, 0.5, -0.5, 0.5],
        ];
        let normals = [
            [0., 0., 1.],
            [0., 0., -1.],
            [1., 0., 0.],
            [0., 1., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
        ];
        let ups = [
            [0., 1., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
            [1., 0., 0.],
            [0., 0., 1.],
            [1., 0., 0.],
        ];
        for i in 0..6 {
            let position = normals[i].map(|v| 2. * v);
            let fixture = fixture_with_axis(rotations[i], position, ups[i]).await;
            let root = fixture._dir.path().join("Controlled.cell");
            let before = project_bytes(&root);
            let history = fixture.session.history_state().unwrap();
            let input =
                build_trace_recipe_input(fixture.source.clone(), Default::default(), &|| false)
                    .unwrap();
            assert!(input.render_plan().is_controlled());
            let scene = input.configured().scene();
            assert_eq!(input.camera().position, position.map(|v| v as f32));
            assert_eq!(input.camera().up, ups[i].map(|v| v as f32));
            assert_eq!(&scene.instances[0].world[2][..3], &normals[i]);
            let expected = math::core::Affine3d::from_scale_rotation_translation(
                [1.; 3],
                rotations[i],
                [0.; 3],
            )
            .columns();
            for col in 0..4 {
                for row in 0..3 {
                    assert_eq!(scene.instances[0].world[col][row], expected[col][row]);
                }
            }
            let data = Arc::new(input)
                .preview_data(preview_key(&fixture.source, 1))
                .unwrap();
            assert_eq!(data.output().samples_per_pixel, 1);
            if i != 0 {
                let changed = changed(&fixture, |d| d.settings.output.samples_per_pixel = 2);
                assert!(build_trace_recipe_input(changed, Default::default(), &|| false).is_err());
            }
            assert_eq!(project_bytes(&root), before);
            assert_eq!(fixture.session.history_state().unwrap(), history);
        }
    });
}

#[test]
fn controlled_recipe_dto_requires_original_plan_prepared_owner_and_batch() {
    pollster::block_on(async {
        let fixture = fixture().await;
        let first = Arc::new(
            build_trace_recipe_input(fixture.source.clone(), Default::default(), &|| false)
                .unwrap(),
        );
        let data = first.preview_data(preview_key(&fixture.source, 1)).unwrap();
        assert!(data.controlled_plan().is_some());
        let mut missing = dto(&first);
        missing.render_plan = None;
        assert!(TraceRecipePreviewData::new_from_host(missing, first.clone()).is_err());
        let foreign =
            build_trace_recipe_input(fixture.source.clone(), Default::default(), &|| false)
                .unwrap();
        assert!(!Arc::ptr_eq(first.prepared(), foreign.prepared()));
        let mut wrong_owner = dto(&first);
        wrong_owner.prepared = foreign.prepared().clone();
        assert!(TraceRecipePreviewData::new_from_host(wrong_owner, first.clone()).is_err());
        let mut wrong_batch = dto(&first);
        let mut definition = wrong_batch.definition.as_ref().clone();
        definition.settings.output.batch_pixels = 4095;
        wrong_batch.definition = Arc::new(definition);
        wrong_batch.output.batch_pixels = 4095;
        assert!(TraceRecipePreviewData::new_from_host(wrong_batch, first.clone()).is_err());
    });
}
