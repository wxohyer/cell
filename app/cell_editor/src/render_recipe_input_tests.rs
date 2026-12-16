//! Actual Project fixtures are added below; producer logic has no test authority.
use super::*;

#[test]
fn fixed_read_caps_never_borrow_trace_limits() {
    let context = OperationContext::default().with_budget(4096);
    let limits = ReadBudget::new(&context).limits();
    assert_eq!(limits.max_descriptor_bytes, 4096);
    assert_eq!(limits.max_resource_bytes, 4096);
}

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{AssetPath, ProjectManifest, ProjectWorkspace};
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    session: Arc<DesktopProjectSession>,
    model: AssetRef,
    material: AssetRef,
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
fn model_document(material: AssetRef) -> (AssetDocument, Vec<u8>) {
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
                transform: Transform::default(),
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
async fn fixture() -> Fixture {
    let dir = tempfile::Builder::new()
        .prefix("recipe-input-")
        .tempdir()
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
    let (doc, geometry) = model_document(AssetRef {
        asset: material.asset,
        revision: None,
    });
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
        root,
        session,
        model,
        material,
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
fn cache() -> Arc<ResourceCache> {
    Arc::new(ResourceCache::default())
}
fn baseline(
    f: &Fixture,
) -> (
    ProjectRevision,
    ProjectHistoryState,
    ResourceCatalog,
    Vec<u8>,
) {
    (
        f.session.revision(),
        f.session.history_state(),
        f.session.current_catalog(),
        std::fs::read(f.root.join(".cell/HEAD.json")).unwrap(),
    )
}

#[test]
fn actual_project_black_builtin_and_texture_inputs_keep_author_and_warm_prefilter() {
    pollster::block_on(async {
        let f = fixture().await;
        let handle: ProjectSessionHandle = f.session.clone();
        let cache = cache();
        let before = baseline(&f);
        let black = freeze_recipe_input(
            &handle,
            request(&f, &handle).await,
            OperationContext::default(),
            cache.clone(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            black.environment_provenance(),
            &RecipeEnvironmentProvenance::Black
        );
        assert_eq!(
            black.prepared_environment().digest(),
            PreparedEnvironment::prepare(1, 1, &[[0.; 3]], Default::default(), &|| false)
                .unwrap()
                .digest()
        );
        assert_eq!(black.model().root.revision, f.model.revision.unwrap());
        assert_eq!(black.model().demand, cell_3d::display::ResourceDemand::FULL);
        let mut r = request(&f, &handle).await;
        r.definition.environment = RecipeEnvironment::Builtin {
            profile: RecipeBuiltinEnvironment::NeutralStudio,
        };
        let builtin = freeze_recipe_input(
            &handle,
            r,
            OperationContext::default(),
            cache.clone(),
            Some(&black),
        )
        .await
        .unwrap();
        assert_ne!(
            black.prepared_environment().digest(),
            builtin.prepared_environment().digest()
        );
        assert_eq!(
            builtin.prepared_environment().digest(),
            PreparedEnvironment::prepare(1, 1, &[[0.04; 3]], Default::default(), &|| false)
                .unwrap()
                .digest()
        );
        let mut r = request(&f, &handle).await;
        r.definition.environment = RecipeEnvironment::Texture {
            texture: f.texture,
            mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
        };
        let hdr = freeze_recipe_input(
            &handle,
            r,
            OperationContext::default(),
            cache.clone(),
            Some(&builtin),
        )
        .await
        .unwrap();
        assert_eq!(
            hdr.environment_snapshot().unwrap().root.revision,
            f.texture.revision.unwrap()
        );
        assert_eq!(
            hdr.prepared_environment().digest(),
            PreparedEnvironment::prepare(2, 2, &[[2.; 3]; 4], Default::default(), &|| false)
                .unwrap()
                .digest()
        );
        let mut r = request(&f, &handle).await;
        r.definition.environment = RecipeEnvironment::Texture {
            texture: f.texture,
            mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
        };
        r.definition.settings.trace.environment_intensity = 3.;
        r.definition.settings.trace.environment_rotation_radians = 0.25;
        let warm = freeze_recipe_input(
            &handle,
            r,
            OperationContext::default(),
            cache.clone(),
            Some(&hdr),
        )
        .await
        .unwrap();
        assert!(Arc::ptr_eq(
            hdr.prepared_environment(),
            warm.prepared_environment()
        ));
        assert_eq!(warm.statistics().prefilter_runs, 0);
        assert_eq!(warm.statistics().payload_bytes_read, 0);
        assert!(warm.belongs_to_session(&handle));
        assert_eq!(baseline(&f), before);
    });
}
#[test]
fn actual_project_unbound_wrong_pin_stale_author_pr_cursor_cancel_budget_and_roles_reject() {
    pollster::block_on(async {
        let f = fixture().await;
        let handle: ProjectSessionHandle = f.session.clone();
        let cache = cache();
        let before = baseline(&f);
        let mut r = request(&f, &handle).await;
        r.definition.source = RecipeSource::None;
        assert_eq!(
            freeze_recipe_input(&handle, r, OperationContext::default(), cache.clone(), None)
                .await
                .err()
                .unwrap()
                .code(),
            Code::Unsupported
        );
        let mut r = request(&f, &handle).await;
        r.definition.source = RecipeSource::Model {
            model: AssetRef {
                asset: f.model.asset,
                revision: f.texture.revision,
            },
        };
        assert_eq!(
            freeze_recipe_input(&handle, r, OperationContext::default(), cache.clone(), None)
                .await
                .err()
                .unwrap()
                .code(),
            Code::InvalidTarget
        );
        let mut r = request(&f, &handle).await;
        r.author_revision += 1;
        assert_eq!(
            freeze_recipe_input(&handle, r, OperationContext::default(), cache.clone(), None)
                .await
                .err()
                .unwrap()
                .code(),
            Code::RevisionConflict
        );
        let mut r = request(&f, &handle).await;
        r.project_revision = ProjectRevision::new(r.project_revision.value() + 1);
        assert_eq!(
            freeze_recipe_input(&handle, r, OperationContext::default(), cache.clone(), None)
                .await
                .err()
                .unwrap()
                .code(),
            Code::RevisionConflict
        );
        let mut r = request(&f, &handle).await;
        r.author_cursor = Some(ProjectEditCursor {
            session: SequenceIdGenerator::new(712909).generate(),
            seq: 999,
        });
        assert_eq!(
            freeze_recipe_input(&handle, r, OperationContext::default(), cache.clone(), None)
                .await
                .err()
                .unwrap()
                .code(),
            Code::RevisionConflict
        );
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        assert_eq!(
            freeze_recipe_input(
                &handle,
                request(&f, &handle).await,
                cancelled,
                cache.clone(),
                None
            )
            .await
            .err()
            .unwrap()
            .code(),
            Code::Cancelled
        );
        assert_eq!(
            freeze_recipe_input(
                &handle,
                request(&f, &handle).await,
                OperationContext::default().with_budget(1),
                cache.clone(),
                None
            )
            .await
            .err()
            .unwrap()
            .code(),
            Code::BudgetExceeded
        );
        assert_eq!(baseline(&f), before);
        for (label, bits, format) in [
            ("Negative", 0xbc00, PixelFormat::Rgba16Float),
            ("RGBA8", 0, PixelFormat::Rgba8Unorm),
        ] {
            let t = texture(&f.session, label, bits, format).await;
            let before = baseline(&f);
            let mut r = request(&f, &handle).await;
            r.definition.environment = RecipeEnvironment::Texture {
                texture: t,
                mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
            };
            assert_eq!(
                freeze_recipe_input(&handle, r, OperationContext::default(), cache.clone(), None)
                    .await
                    .err()
                    .unwrap()
                    .code(),
                Code::Unsupported
            );
            assert_eq!(baseline(&f), before);
        }
    });
}
#[test]
fn actual_project_floating_dirty_dependency_unavailable_but_explicit_pin_is_preserved() {
    pollster::block_on(async {
        let f = fixture().await;
        let handle: ProjectSessionHandle = f.session.clone();
        let a = f
            .session
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: f.session.manifest().project_id,
                    asset: f.material.asset,
                    expected_project_revision: f.session.revision(),
                    max_bytes: 8192,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
        let n = |s: &str| s.parse::<SemanticName>().unwrap();
        let action = SemanticActionRequest {
            request_id: SequenceIdGenerator::new(988721).generate(),
            target: scene_editor::ThreeDResourceAdapter::material_root_ref(f.material.asset),
            operation: n("material.pbr_parameters_set"),
            expected_revision: Some(a.document.revision),
            dry_run: false,
            arguments: BTreeMap::from([(
                n("material.parameters"),
                SemanticValue::Object(BTreeMap::from([
                    (
                        n("material.base_color"),
                        SemanticValue::List(vec![SemanticValue::Number(0.7); 4]),
                    ),
                    (n("material.metallic"), SemanticValue::Number(0.)),
                    (n("material.roughness"), SemanticValue::Number(0.6)),
                    (
                        n("material.emissive"),
                        SemanticValue::List(vec![SemanticValue::Number(0.); 3]),
                    ),
                    (n("material.normal_scale"), SemanticValue::Number(1.)),
                    (n("material.occlusion_strength"), SemanticValue::Number(1.)),
                ])),
            )]),
        };
        assert_eq!(
            f.session
                .execute_command(
                    ProjectCommand::ApplySemanticAction {
                        asset: f.material.asset,
                        request: action
                    },
                    "Dirty material dependency"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let before = baseline(&f);
        assert_eq!(
            freeze_recipe_input(
                &handle,
                request(&f, &handle).await,
                OperationContext::default(),
                cache(),
                None
            )
            .await
            .err()
            .unwrap()
            .code(),
            Code::Unsupported
        );
        assert_eq!(baseline(&f), before);
        // The same actual dirty Material's published pin remains a valid explicit source.
        let (doc, geo) = model_document(f.material);
        let explicit = import(&f.session, "ExplicitModel", doc, vec![("geometry", geo)]).await;
        let mut r = request(&f, &handle).await;
        r.definition.source = RecipeSource::Model { model: explicit };
        let pinned = freeze_recipe_input(&handle, r, OperationContext::default(), cache(), None)
            .await
            .unwrap();
        assert!(
            pinned
                .published_sources()
                .keys()
                .any(|v| v.asset == f.material.asset && Some(v.revision) == f.material.revision)
        );
    });
}

/// Only transport hooks; all bytes/PR/author revisions and commands are real Project authority.
struct Hook {
    forbid_io: AtomicBool,
    inner: Arc<DesktopProjectSession>,
    after_author: Mutex<Option<ProjectCommand>>,
    cancel_payload: Mutex<Option<cell_storage::CancellationToken>>,
}
impl ProjectSessionAdapterPort for Hook {
    fn register_domain_adapter(&self, a: Arc<dyn ProjectDomainAdapter>) -> Result<(), Error> {
        ProjectSessionAdapterPort::register_domain_adapter(self.inner.as_ref(), a)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, Error> {
        ProjectSessionAdapterPort::registered_domain_adapter_count(self.inner.as_ref())
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, Error> {
        self.inner.registered_domain_names()
    }
}
impl ProjectSessionCommandPort for Hook {
    fn execute_command(
        &self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        ProjectSessionCommandPort::execute_command(self.inner.as_ref(), command, label)
    }
}
impl ProjectSessionExternalPort for Hook {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        ProjectSessionExternalPort::reload_external_changes(self.inner.as_ref())
    }
}
impl ProjectSessionQueryPort for Hook {
    fn manifest(&self) -> &ProjectManifest {
        self.inner.manifest()
    }
    fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, Error> {
        ProjectSessionQueryPort::current_explorer_snapshot(self.inner.as_ref())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, Error> {
        Ok(self.inner.history_state())
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, Error> {
        if self.forbid_io.load(Ordering::Relaxed) {
            return Err(error(Code::Internal, "fast path must not read catalog"));
        }
        Ok(self.inner.current_catalog())
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, Error> {
        self.inner.author_cursor()
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: ProjectRevision,
    ) -> Result<(), Error> {
        self.inner.authorize_asset_views(p, a, r)
    }
    fn read_author_document(
        &self,
        r: ProjectAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            if self.forbid_io.load(Ordering::Relaxed) {
                return Err(error(Code::Internal, "fast path must not read author JSON"));
            }
            let a = self.inner.read_author_document(r, c).await?;
            if let Some(command) = self.after_author.lock().unwrap().take() {
                assert_eq!(
                    self.inner
                        .execute_command(command, "Real concurrent command")
                        .unwrap()
                        .status,
                    ProjectCommandStatus::Applied
                );
            }
            Ok(a)
        })
    }
    fn read_resource_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            if self.forbid_io.load(Ordering::Relaxed) {
                return Err(error(Code::Internal, "fast path must not read payload"));
            }
            let payload = self.inner.read_resource_blob(r.clone(), c).await?;
            if r.role != "content"
                && let Some(token) = self.cancel_payload.lock().unwrap().take()
            {
                token.cancel();
            }
            Ok(payload)
        })
    }
}
#[test]
fn actual_project_mid_read_change_cancel_and_foreign_session_cache_never_reuse() {
    pollster::block_on(async {
        let f = fixture().await;
        let hook = Arc::new(Hook {
            forbid_io: AtomicBool::new(false),
            inner: f.session.clone(),
            after_author: Mutex::new(None),
            cancel_payload: Mutex::new(None),
        });
        let session: ProjectSessionHandle = hook.clone();
        let shared_cache = cache();
        let r = request(&f, &session).await;
        *hook.after_author.lock().unwrap() = Some(ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project { id: r.project },
            name: "Concurrent".into(),
        });
        assert_eq!(
            freeze_recipe_input(
                &session,
                r,
                OperationContext::default(),
                shared_cache.clone(),
                None
            )
            .await
            .err()
            .unwrap()
            .code(),
            Code::RevisionConflict
        );
        let r = request(&f, &session).await;
        let context = OperationContext::default();
        *hook.cancel_payload.lock().unwrap() = Some(context.cancellation.clone());
        assert_eq!(
            freeze_recipe_input(&session, r, context, shared_cache.clone(), None)
                .await
                .err()
                .unwrap()
                .code(),
            Code::Cancelled
        );
        let base = freeze_recipe_input(
            &session,
            request(&f, &session).await,
            OperationContext::default(),
            shared_cache.clone(),
            None,
        )
        .await
        .unwrap();
        let foreign: ProjectSessionHandle = Arc::new(Hook {
            forbid_io: AtomicBool::new(false),
            inner: f.session.clone(),
            after_author: Mutex::new(None),
            cancel_payload: Mutex::new(None),
        });
        let next = freeze_recipe_input(
            &foreign,
            request(&f, &foreign).await,
            OperationContext::default(),
            shared_cache.clone(),
            Some(&base),
        )
        .await
        .unwrap();
        assert!(!Arc::ptr_eq(
            base.prepared_environment(),
            next.prepared_environment()
        ));
        assert!(!base.belongs_to_session(&foreign));
        let next = freeze_recipe_input(
            &session,
            request(&f, &session).await,
            OperationContext::default(),
            cache(),
            Some(&base),
        )
        .await
        .unwrap();
        assert!(!Arc::ptr_eq(
            base.prepared_environment(),
            next.prepared_environment()
        ));
    });
}

#[test]
fn actual_project_cache_does_not_bypass_revoked_asset_view_permission() {
    pollster::block_on(async {
        let f = fixture().await;
        let old: ProjectSessionHandle = f.session.clone();
        let shared = cache();
        let frozen = freeze_recipe_input(
            &old,
            request(&f, &old).await,
            OperationContext::default(),
            shared.clone(),
            None,
        )
        .await
        .unwrap();
        let Fixture {
            _dir,
            root,
            session,
            model,
            material,
            texture,
            recipe,
        } = f;
        drop(old);
        drop(session); // Release the actual writer lease before trusted fixture policy update.
        let workspace = ProjectWorkspace::open(&root).unwrap();
        let lease = cell_project::ProjectWriteLease::acquire(
            workspace.layout(),
            workspace.manifest().project_id,
        )
        .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, &root)
            .build()
            .unwrap();
        let mut authority = ProjectResourceSession::open_with_domains(
            storage,
            ProjectAccessMode::Writable,
            cell_id::SystemIdGenerator,
            Default::default(),
            vec![
                Arc::new(scene_editor::ThreeDResourceAdapter::new()),
                Arc::new(scene_editor::RenderRecipeProjectAdapter::new()),
            ],
            Some(cell_project::ProjectReferenceWriterGuard::native(Arc::new(
                std::sync::Mutex::new(lease),
            ))),
        )
        .await
        .unwrap();
        let mut policies = authority.state().catalog.policies.clone();
        policies
            .insert(cell_permission::PolicyRule::new(
                SequenceIdGenerator::new(919113).generate(),
                cell_permission::SubjectSelector::Anyone,
                "asset.view".parse().unwrap(),
                db::asset_scope(&authority.state().catalog, model.asset).unwrap(),
                cell_permission::Effect::Deny,
            ))
            .unwrap();
        authority
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
        drop(authority);
        let f = Fixture {
            session: open(&root).await,
            _dir,
            root,
            model,
            material,
            texture,
            recipe,
        };
        let handle: ProjectSessionHandle = f.session.clone();
        let before = baseline(&f);
        // The real author read also authorizes references and is now denied. Build
        // the deliberately attempted request from the previously captured baseline;
        // the resolver must perform its own fresh author read and fail closed.
        let attempted = RecipeInputRequest {
            project: handle.manifest().project_id,
            asset: f.recipe,
            project_revision: ProjectRevision::new(
                handle.current_explorer_snapshot().unwrap().generation,
            ),
            author_revision: frozen.author_key().author_revision,
            author_cursor: handle.author_cursor().unwrap(),
            definition: frozen.definition().clone(),
        };
        assert_eq!(
            freeze_recipe_input(
                &handle,
                attempted,
                OperationContext::default(),
                shared,
                Some(&frozen)
            )
            .await
            .err()
            .unwrap()
            .code(),
            Code::PermissionDenied
        );
        assert_eq!(baseline(&f), before);
    });
}

#[test]
fn actual_project_legal_author_camera_and_intensity_capability_do_not_rewrite() {
    pollster::block_on(async {
        let f = fixture().await;
        let handle: ProjectSessionHandle = f.session.clone();
        let shared = cache();
        let before = baseline(&f);
        let mut r = request(&f, &handle).await;
        r.definition.settings.camera.near = 0.;
        let captured = r.definition.clone();
        let frozen = freeze_recipe_input(
            &handle,
            r,
            OperationContext::default(),
            shared.clone(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(frozen.definition(), &captured);
        assert!(frozen.raster_capability().is_err());
        let mut r = request(&f, &handle).await;
        r.definition.settings.trace.environment_intensity = 100.;
        let captured = r.definition.clone();
        let frozen = freeze_recipe_input(&handle, r, OperationContext::default(), shared, None)
            .await
            .unwrap();
        assert_eq!(frozen.definition(), &captured);
        assert!(frozen.raster_capability().is_err());
        assert_eq!(baseline(&f), before);
    });
}

#[test]
fn actual_project_small_candidate_fast_path_is_authorized_without_io_hash_decode_or_refilter() {
    pollster::block_on(async {
        let f = fixture().await;
        let hook = Arc::new(Hook {
            forbid_io: AtomicBool::new(false),
            inner: f.session.clone(),
            after_author: Mutex::new(None),
            cancel_payload: Mutex::new(None),
        });
        let handle: ProjectSessionHandle = hook.clone();
        let shared = cache();
        let mut r = request(&f, &handle).await;
        r.definition.environment = RecipeEnvironment::Texture {
            texture: f.texture,
            mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
        };
        let mut input = freeze_recipe_input(
            &handle,
            r,
            OperationContext::default(),
            shared.clone(),
            None,
        )
        .await
        .unwrap();
        let authority_before = baseline(&f);
        let key = input.author_key().clone();
        let cache_before = shared.stats();
        let prepared = input.prepared_environment().clone();
        let models = input.model().clone();
        let view_ids = input.view_asset_ids().as_ptr();
        let expected_views = std::iter::once(f.recipe)
            .chain(
                input
                    .published_sources()
                    .keys()
                    .map(|version| version.asset),
            )
            .collect::<BTreeSet<_>>();
        assert_eq!(
            input
                .view_asset_ids()
                .iter()
                .copied()
                .collect::<BTreeSet<_>>(),
            expected_views
        );
        assert_eq!(input.view_asset_ids().len(), expected_views.len());
        hook.forbid_io.store(true, Ordering::Relaxed);
        let mut max_peak = 0;
        for index in 0..32 {
            let mut definition = input.definition().clone();
            definition.settings.camera.position[0] = index as f32 * 0.001;
            definition.settings.output.exposure_ev = index as f32 * 0.001;
            definition.settings.trace.environment_rotation_radians = index as f32 * 0.01;
            let next = derive_recipe_input(
                &handle,
                &key,
                Arc::new(definition),
                &shared,
                &input,
                &OperationContext::default(),
            )
            .unwrap();
            assert!(Arc::ptr_eq(&prepared, next.prepared_environment()));
            assert!(Arc::ptr_eq(&models, next.model()));
            assert_eq!(
                next.view_asset_ids().as_ptr(),
                view_ids,
                "view reauthorization reuses the frozen set"
            );
            assert_eq!(next.statistics().descriptor_bytes, 0);
            assert_eq!(next.statistics().payload_bytes_read, 0);
            assert_eq!(next.statistics().prefilter_runs, 0);
            if index == 0 {
                max_peak = next.statistics().retained_layout_upper_bytes;
            } else {
                assert_eq!(
                    next.statistics().retained_layout_upper_bytes,
                    max_peak,
                    "scalar derive accounting must not drift"
                );
            }
            input = next;
        }
        assert_eq!(shared.stats(), cache_before);
        assert_eq!(baseline(&f), authority_before);
        let mut stale = key.clone();
        stale.content_hash = BlobId::for_bytes(b"stale author");
        assert_eq!(
            derive_recipe_input(
                &handle,
                &stale,
                input.definition_owner().clone(),
                &shared,
                &input,
                &OperationContext::default()
            )
            .err()
            .unwrap()
            .code(),
            Code::RevisionConflict
        );
        let mut changed = input.definition().clone();
        changed.environment = RecipeEnvironment::None;
        assert_eq!(
            derive_recipe_input(
                &handle,
                &key,
                Arc::new(changed),
                &shared,
                &input,
                &OperationContext::default()
            )
            .err()
            .unwrap()
            .code(),
            Code::Unsupported
        );
        let context = OperationContext::default();
        context.cancellation.cancel();
        assert_eq!(
            derive_recipe_input(
                &handle,
                &key,
                input.definition_owner().clone(),
                &shared,
                &input,
                &context
            )
            .err()
            .unwrap()
            .code(),
            Code::Cancelled
        );
    });
}

#[cfg(feature = "pathtrace")]
#[test]
fn model_view_candidate_uses_true_model_baseline_without_recipe_or_history_write() {
    pollster::block_on(async {
        let f = fixture().await;
        let handle: ProjectSessionHandle = f.session.clone();
        let before = baseline(&f);
        let project = handle.manifest().project_id;
        let revision = ProjectRevision::new(handle.current_explorer_snapshot().unwrap().generation);
        let a = handle
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project,
                    asset: f.model.asset,
                    expected_project_revision: revision,
                    max_bytes: DESCRIPTORS,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        let make_request = || RecipeInputRequest {
            project,
            asset: f.model.asset,
            project_revision: revision,
            author_revision: a.document.revision,
            author_cursor: handle.author_cursor().unwrap(),
            definition: AuthorRecipeDefinition {
                source: RecipeSource::Model {
                    model: AssetRef {
                        asset: f.model.asset,
                        revision: None,
                    },
                },
                environment: RecipeEnvironment::Builtin {
                    profile: RecipeBuiltinEnvironment::NeutralStudio,
                },
                settings: ProjectRecipeSettings::default(),
            },
        };
        let frozen = freeze_model_preview_input(
            &handle,
            make_request(),
            OperationContext::default(),
            cache(),
            0,
            None,
        )
        .await
        .unwrap();
        assert_eq!(frozen.author_key().asset, f.model.asset);
        assert_eq!(frozen.author_key().author_revision, a.document.revision);
        assert_eq!(
            frozen.author_key().content_hash,
            BlobId::for_bytes(&a.document.bytes)
        );
        assert_eq!(frozen.model().root.asset, f.model.asset);
        assert_eq!(
            frozen.environment_provenance(),
            &RecipeEnvironmentProvenance::BuiltinNeutral
        );
        let wrong_entry = freeze_recipe_input(
            &handle,
            make_request(),
            OperationContext::default(),
            cache(),
            None,
        )
        .await
        .err()
        .unwrap();
        assert_eq!(wrong_entry.code(), Code::InvalidTarget);
        let excess = freeze_model_preview_input(
            &handle,
            make_request(),
            OperationContext::default(),
            cache(),
            u64::MAX,
            None,
        )
        .await
        .err()
        .unwrap();
        assert!(matches!(
            excess.code(),
            Code::BudgetExceeded | Code::Unsupported
        ));
        let context = OperationContext::default();
        context.cancellation.cancel();
        let cancelled =
            freeze_model_preview_input(&handle, make_request(), context, cache(), 0, None)
                .await
                .err()
                .unwrap();
        assert_eq!(cancelled.code(), Code::Cancelled);
        assert_eq!(baseline(&f), before);
    });
}

#[cfg(feature = "pathtrace")]
#[test]
fn model_view_source_overlap_deduplicates_exact_arcs_but_not_equal_hash_allocations() {
    pollster::block_on(async {
        let f = fixture().await;
        let handle: ProjectSessionHandle = f.session.clone();
        let before = baseline(&f);
        let project = handle.manifest().project_id;
        let revision = ProjectRevision::new(handle.current_explorer_snapshot().unwrap().generation);
        let author = handle
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project,
                    asset: f.model.asset,
                    expected_project_revision: revision,
                    max_bytes: DESCRIPTORS,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        let request = || RecipeInputRequest {
            project,
            asset: f.model.asset,
            project_revision: revision,
            author_revision: author.document.revision,
            author_cursor: handle.author_cursor().unwrap(),
            definition: AuthorRecipeDefinition {
                source: RecipeSource::Model {
                    model: AssetRef {
                        asset: f.model.asset,
                        revision: None,
                    },
                },
                environment: RecipeEnvironment::Builtin {
                    profile: RecipeBuiltinEnvironment::NeutralStudio,
                },
                settings: ProjectRecipeSettings::default(),
            },
        };
        let cache = cache();
        let source = freeze_model_preview_input(
            &handle,
            request(),
            OperationContext::default(),
            cache.clone(),
            0,
            None,
        )
        .await
        .unwrap();
        let original_stats = source.statistics();
        let raster = source.model().clone();
        drop(source);
        let standalone = model_preview_source_upper_bytes(&raster).unwrap();
        let shared = freeze_model_preview_input(
            &handle,
            request(),
            OperationContext::default(),
            cache,
            0,
            Some(raster.clone()),
        )
        .await
        .unwrap();
        assert!(Arc::ptr_eq(
            shared.raster_keepalive.as_ref().unwrap(),
            &raster
        ));
        assert_eq!(
            shared.statistics().retained_payload_bytes,
            original_stats.retained_payload_bytes
        );
        assert_eq!(
            shared.statistics().retained_decoded_bytes,
            original_stats.retained_decoded_bytes
        );
        assert!(
            shared.statistics().retained_layout_upper_bytes
                < original_stats.retained_layout_upper_bytes + standalone
        );
        let mut distinct = raster.as_ref().clone();
        for bytes in distinct.blocks.values_mut() {
            *bytes = Arc::from(bytes.as_ref().to_vec());
        }
        let distinct = Arc::new(distinct);
        let mut layout = Layout::default();
        layout.snapshot(&raster).unwrap();
        let first_payload = layout.payload;
        assert!(first_payload > 0);
        layout.snapshot(&distinct).unwrap();
        assert_eq!(
            layout.payload,
            first_payload * 2,
            "equal hash/bytes without identical Arc owners must still count twice"
        );
        assert_eq!(baseline(&f), before);
    });
}
