#![cfg(not(target_arch = "wasm32"))]

#[path = "support/current_project.rs"]
mod current_project;
use cell_3d::{
    asset::{AssetData, AssetDocument},
    document::{PrefabDocument, SceneComponentKind, SceneDocument, SceneTransform},
    import_record::{ImportRecord, SourceFileKind},
    projection::{
        ProjectionLimits, ResourceVersion, SceneProjectionResources, Versioned, WorldBounds,
        project_static_scene,
    },
    provenance::{ImportFidelity, SourceIdentity},
};
use cell_3d_tools::{
    DependencyRequest, ImportFuture, ImportOptions, SourceResolver, SourceSidecar,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectCommand, ProjectCommandStatus,
    ProjectEntryRef, ProjectResourceBlobRequest, ProjectSessionCommandPort,
    ProjectSessionQueryPort,
};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{BlobId, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::{
    ImportRecordAdapter, PrefabProjectAdapter, StaticGltfImport, ThreeDResourceAdapter,
};
use std::{collections::BTreeMap, sync::Arc};

struct Resolver {
    bytes: Arc<[u8]>,
    calls: usize,
}
impl SourceResolver for Resolver {
    fn resolve<'a>(&'a mut self, request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            assert_eq!(request.path, "triangle.bin");
            assert!(self.bytes.len() as u64 <= request.max_bytes);
            self.calls += 1;
            Ok(self.bytes.clone())
        })
    }
}
fn triangle() -> (Vec<u8>, Resolver) {
    let mut bytes = Vec::new();
    for value in [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
        bytes.extend(value.to_le_bytes());
    }
    let json = serde_json::json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1]}],"nodes":[{"mesh":0},{"mesh":0,"translation":[2,0,0]}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],"materials":[{"name":"Copper","pbrMetallicRoughness":{"baseColorFactor":[0.8,0.4,0.2,1],"metallicFactor":0.2,"roughnessFactor":0.7}}],"buffers":[{"byteLength":36,"uri":"triangle.bin"}],"bufferViews":[{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]});
    (
        serde_json::to_vec(&json).unwrap(),
        Resolver {
            bytes: bytes.into(),
            calls: 0,
        },
    )
}

fn animated_textured_triangle() -> (Vec<u8>, Resolver) {
    let (root, resolver) = triangle();
    let mut document: serde_json::Value = serde_json::from_slice(&root).unwrap();
    let mut bytes = resolver.bytes.to_vec();
    for value in [0_f32, 0., 1., 0., 0., 1., 0., 1., 0., 0., 0., 1., 0., 0.] {
        bytes.extend(value.to_le_bytes());
    }
    let png = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 248, 15, 4, 0, 9,
        251, 3, 253, 251, 94, 107, 43, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    bytes.extend(png);
    document["buffers"][0]["byteLength"] = bytes.len().into();
    for view in [
        serde_json::json!({"buffer":0,"byteOffset":36,"byteLength":24}),
        serde_json::json!({"buffer":0,"byteOffset":60,"byteLength":8}),
        serde_json::json!({"buffer":0,"byteOffset":68,"byteLength":24}),
        serde_json::json!({"buffer":0,"byteOffset":92,"byteLength":png.len()}),
    ] {
        document["bufferViews"].as_array_mut().unwrap().push(view);
    }
    for accessor in [
        serde_json::json!({"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}),
        serde_json::json!({"bufferView":2,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]}),
        serde_json::json!({"bufferView":3,"componentType":5126,"count":2,"type":"VEC3"}),
    ] {
        document["accessors"].as_array_mut().unwrap().push(accessor);
    }
    document["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = 1.into();
    document["images"] = serde_json::json!([{"bufferView":4,"mimeType":"image/png"}]);
    document["textures"] = serde_json::json!([{"source":0}]);
    document["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] =
        serde_json::json!({"index":0});
    document["animations"] = serde_json::json!([{"name":"Slide","samplers":[{"input":2,"output":3,"interpolation":"LINEAR"}],"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}]);
    (
        serde_json::to_vec(&document).unwrap(),
        Resolver {
            bytes: bytes.into(),
            calls: 0,
        },
    )
}

#[test]
fn package_roundtrip_animated_pbr_dependencies_preview_undo_save_reopen() {
    use cell_project::{ProjectDomainAdapter, export_resource_package, import_resource_package};
    use db::AssetKind;
    pollster::block_on(async {
        let (_source_temp, source) = fixture().await;
        let (root, mut resolver) = animated_textured_triangle();
        let job = StaticGltfImport::begin_animated(
            &source,
            ImportOptions::new("package-regression", "triangle.gltf"),
            source.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let prepared = job
            .prepare(
                &source,
                &root,
                &mut resolver,
                &mut SequenceIdGenerator::new(99500),
                ProjectEntryRef::Project {
                    id: source.manifest().project_id,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            source.apply_prepared(prepared).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let before = source.current_catalog();
        for kind in [
            AssetKind::Model,
            AssetKind::Material,
            AssetKind::Texture,
            AssetKind::Animation,
            AssetKind::Prefab,
        ] {
            assert!(
                before.assets.values().any(|asset| asset.kind == kind),
                "missing {kind:?}"
            );
        }
        let source_model = before
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Model)
            .unwrap()
            .id;
        let source_prefab = before
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Prefab)
            .unwrap()
            .id;
        let source_animation = before
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Animation)
            .unwrap()
            .id;
        let imported_contents = read_all(&source).await;
        let imported_prefab: PrefabDocument =
            serde_json::from_slice(&imported_contents[&source_prefab]).unwrap();
        let imported_animators: Vec<_> = imported_prefab
            .scene
            .components
            .values()
            .filter_map(|component| match &component.kind {
                SceneComponentKind::Animator {
                    controller,
                    clips,
                    autoplay,
                    speed,
                } => Some((controller, clips, autoplay, speed)),
                _ => None,
            })
            .collect();
        assert_eq!(imported_animators.len(), 1);
        assert_eq!(imported_animators[0].0, &None);
        assert_eq!(imported_animators[0].1, &vec![source_animation]);
        assert!(*imported_animators[0].2);
        assert_eq!(*imported_animators[0].3, 1.0);
        // A consuming Scene is not a package companion: only the retained import
        // record opts in to reverse ownership. Merely using the model/prefab does not.
        source
            .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
            .unwrap();
        assert_eq!(
            source
                .execute_command(
                    ProjectCommand::CreateAsset {
                        parent: ProjectEntryRef::Project {
                            id: source.manifest().project_id
                        },
                        name: "Unrelated.scene".into(),
                        kind: AssetKind::Scene,
                    },
                    "Create unrelated scene"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let unrelated_scene = source
            .current_catalog()
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Scene)
            .unwrap()
            .id;
        let placement = scene_editor::prepare_scene_edit(
            &source,
            scene_editor::SceneEditTarget {
                project: source.manifest().project_id,
                scene: unrelated_scene,
                expected_project_revision: source.revision(),
            },
            scene_editor::SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab: source_prefab,
                name: "Unrelated placement".into(),
            },
            "Place unrelated model",
            &mut SequenceIdGenerator::new(99800),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            source.apply_prepared(placement).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let package = export_resource_package(
            &source,
            &[ProjectEntryRef::Asset { id: source_model }],
            OperationContext::default(),
        )
        .await
        .unwrap();
        if let Some(path) = std::env::var_os("CELL_PACKAGE_TEST_OUTPUT") {
            std::fs::write(path, &package.bytes).unwrap();
        }
        let texture = source
            .current_catalog()
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Texture)
            .unwrap()
            .id;
        let texture_only = export_resource_package(
            &source,
            &[ProjectEntryRef::Asset { id: texture }],
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            texture_only.asset_count, 1,
            "a texture must not pull in its importing model"
        );
        let (_target_temp, target) = fixture().await;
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
        let catalog = target.current_catalog();
        assert_eq!(catalog.assets.len(), before.assets.len());
        assert!(
            !catalog
                .assets
                .values()
                .any(|asset| asset.kind == AssetKind::Scene)
        );
        assert_eq!(
            catalog
                .assets
                .values()
                .filter(|asset| asset.kind == AssetKind::Animation)
                .count(),
            1
        );
        assert_eq!(
            catalog
                .assets
                .values()
                .filter(|asset| asset.kind
                    == AssetKind::Custom(cell_3d::import_record::IMPORT_RECORD_KIND.into()))
                .count(),
            1
        );
        assert!(
            catalog
                .assets
                .keys()
                .all(|id| !before.assets.contains_key(id))
        );
        let contents = read_all(&target).await;
        for asset in catalog.assets.values() {
            let adapter: Box<dyn ProjectDomainAdapter> = match asset.kind {
                AssetKind::Prefab => Box::new(PrefabProjectAdapter::new()),
                AssetKind::Custom(_) => Box::new(ImportRecordAdapter::new()),
                _ => Box::new(ThreeDResourceAdapter::new()),
            };
            for reference in adapter.referenced_assets(&contents[&asset.id]).unwrap() {
                assert!(catalog.assets.contains_key(&reference.asset));
                assert!(!before.assets.contains_key(&reference.asset));
                if let Some(revision) = reference.pinned_revision {
                    let exact = catalog
                        .revisions
                        .get(&revision)
                        .expect("mapped exact revision exists");
                    assert_eq!(
                        exact.asset_id, reference.asset,
                        "an exact pin stays owned by its mapped asset"
                    );
                    let current = &catalog.revisions
                        [&catalog.assets[&reference.asset].current_revision.unwrap()];
                    assert_eq!(
                        exact.id, current.id,
                        "this clean generated source has one proven saved/current image and must retain its exact active baseline"
                    );
                    let roles = |record: &db::AssetRevision| {
                        record
                            .blobs
                            .iter()
                            .map(|b| (b.role.clone(), (b.blob, b.len)))
                            .collect::<BTreeMap<_, _>>()
                    };
                    // This fixture packages unchanged generated resources. The current resource package may
                    // reuse an identity only after proving all canonical content/aux roles match.
                    assert_eq!(
                        roles(exact),
                        roles(current),
                        "clean source pin retains the exact canonical image, not an arbitrary history entry"
                    );
                    for block in &exact.blobs {
                        let read = target
                            .read_resource_blob(
                                ProjectResourceBlobRequest {
                                    project: catalog.project_id,
                                    asset: reference.asset,
                                    revision,
                                    role: block.role.clone(),
                                    max_bytes: block.len,
                                    expected_project_revision: Some(target.revision()),
                                },
                                OperationContext::default(),
                            )
                            .await
                            .unwrap();
                        assert_eq!(read.bytes.len() as u64, block.len);
                        assert_eq!(BlobId::for_bytes(&read.bytes), block.blob);
                        if block.role == "content" {
                            assert_eq!(read.bytes, contents[&reference.asset]);
                        }
                    }
                }
            }
        }
        let model = catalog
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Model)
            .unwrap();
        let version = ResourceVersion {
            asset: model.id,
            revision: model.current_revision.unwrap(),
        };
        // Match the application preview reader's exact-baseline association, then
        // decode its clip. Keeping a clip with a stale source baseline is insufficient.
        let record_asset = catalog
            .assets
            .values()
            .find(|asset| {
                asset.kind == AssetKind::Custom(cell_3d::import_record::IMPORT_RECORD_KIND.into())
            })
            .unwrap();
        let record = ImportRecord::decode(&contents[&record_asset.id]).unwrap();
        assert!(
            record
                .source_map
                .mappings
                .iter()
                .any(|mapping| mapping.target.asset == version.asset
                    && mapping.target.baseline_revision == Some(version.revision))
        );
        let associated_clips: Vec<_> = record
            .source_map
            .mappings
            .iter()
            .filter(|mapping| catalog.assets[&mapping.target.asset].kind == AssetKind::Animation)
            .collect();
        assert_eq!(associated_clips.len(), 1);
        let clip_target = &associated_clips[0].target;
        assert_eq!(
            catalog.assets[&clip_target.asset].current_revision,
            clip_target.baseline_revision
        );
        let AssetData::Animation(clip) = AssetDocument::decode(&contents[&clip_target.asset])
            .unwrap()
            .data
        else {
            panic!("associated output is not an Animation");
        };
        assert_eq!(clip.clip.name, "Slide");
        assert_eq!(
            catalog.assets[&clip_target.asset].display_name,
            clip.clip.name
        );
        let preview = scene_editor::AssetResourceSnapshot::load(
            &target,
            version,
            AssetKind::Model,
            scene_editor::SceneSnapshotRequest {
                project: catalog.project_id,
                revision: target.revision(),
                limits: Default::default(),
                context: OperationContext::default(),
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(preview.models.len(), 1);
        assert_eq!(preview.materials.len(), 1);
        assert_eq!(preview.textures.len(), 1);
        assert!(!preview.blocks.is_empty());
        assert_eq!(
            target
                .execute_command(ProjectCommand::Undo, "Undo package")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(target.current_catalog().assets.is_empty());
        assert_eq!(
            target
                .execute_command(ProjectCommand::Redo, "Redo package")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(read_all(&target).await, contents);
        let save = ProjectSessionCommandPort::execute_command(
            &target,
            ProjectCommand::CreateCheckpoint {
                message: "Save package".into(),
            },
            "Save package".into(),
        )
        .await
        .unwrap();
        assert!(
            matches!(
                save.status,
                ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
            ),
            "{save:?}"
        );
        let path = target.root().to_owned();
        drop(target);
        let reopened = DesktopProjectSession::open(&path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(ImportRecordAdapter::new()))
            .unwrap();
        assert_eq!(read_all(&reopened).await, contents);
        assert_eq!(
            reopened.current_catalog().assets[&clip_target.asset].display_name,
            "Slide"
        );
        let preview = scene_editor::AssetResourceSnapshot::load(
            &reopened,
            version,
            AssetKind::Model,
            scene_editor::SceneSnapshotRequest {
                project: catalog.project_id,
                revision: reopened.revision(),
                limits: Default::default(),
                context: OperationContext::default(),
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(preview.textures.len(), 1);
    });
}
async fn fixture() -> (tempfile::TempDir, DesktopProjectSession) {
    fixture_with_prefab(true).await
}
async fn fixture_with_prefab(register_prefab: bool) -> (tempfile::TempDir, DesktopProjectSession) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Import.cell");
    let mut ids = SequenceIdGenerator::default();
    let project = ids.generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "Import")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let repository = ResourceRepository::create(storage, SequenceIdGenerator::default(), "Import")
        .await
        .unwrap();
    assert_eq!(repository.catalog().project_id, project);
    let catalog = repository.catalog().clone();
    drop(repository);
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
    if register_prefab {
        session
            .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
            .unwrap();
    }
    (temp, session)
}
async fn read_all(session: &DesktopProjectSession) -> BTreeMap<db::AssetId, Vec<u8>> {
    let catalog = session.current_catalog();
    let mut content = BTreeMap::new();
    for asset in catalog.assets.values() {
        let revision = asset.current_revision.unwrap();
        for block in &catalog.revisions[&revision].blobs {
            let result = session
                .read_resource_blob(
                    ProjectResourceBlobRequest {
                        project: catalog.project_id,
                        asset: asset.id,
                        revision,
                        role: block.role.clone(),
                        max_bytes: block.len,
                        expected_project_revision: Some(session.revision()),
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap();
            assert_eq!(BlobId::for_bytes(&result.bytes), block.blob);
            if block.role == "content" {
                content.insert(asset.id, result.bytes);
            }
        }
    }
    content
}

async fn retained_sidecar(
    session: &DesktopProjectSession,
    record_id: db::AssetId,
    record: &ImportRecord,
) -> SourceSidecar {
    let catalog = session.current_catalog();
    let source = record
        .sources
        .iter()
        .find(|source| source.kind == SourceFileKind::Sidecar)
        .unwrap();
    let mut bytes = Vec::new();
    for span in &source.chunks {
        let block = record
            .blocks
            .iter()
            .find(|block| block.role == span.role)
            .unwrap();
        let result = session
            .read_resource_blob(
                ProjectResourceBlobRequest {
                    project: catalog.project_id,
                    asset: record_id,
                    revision: catalog.assets[&record_id].current_revision.unwrap(),
                    role: span.role.clone(),
                    max_bytes: block.len,
                    expected_project_revision: Some(session.revision()),
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        record.validate_blob(&span.role, &result.bytes).unwrap();
        bytes.extend_from_slice(
            &result.bytes[span.offset as usize..(span.offset + span.len) as usize],
        );
    }
    assert_eq!(bytes.len() as u64, source.len);
    assert_eq!(BlobId::for_bytes(&bytes), source.digest);
    let sidecar: SourceSidecar = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(sidecar.schema_id, "cell.gltf_sidecar");
    assert_eq!(sidecar.schema_version, 1);
    assert_eq!(sidecar.snapshot_digest, record.recipe.snapshot_digest);
    assert!(
        record
            .recipe
            .sidecar
            .iter()
            .all(|entry| entry.source.project_namespace == sidecar.project_namespace)
    );
    assert_eq!(
        sidecar.entries,
        record
            .recipe
            .sidecar
            .iter()
            .map(|entry| (entry.locator.clone(), entry.source.object.clone()))
            .collect()
    );
    sidecar
}

fn assert_two_instances_project_published_resources(
    catalog: &db::ResourceCatalog,
    contents: &BTreeMap<db::AssetId, Vec<u8>>,
    model_id: db::AssetId,
    prefab_id: db::AssetId,
) {
    let prefab: PrefabDocument = serde_json::from_slice(&contents[&prefab_id]).unwrap();
    prefab.validate().unwrap();
    assert_eq!(prefab.scene.entities.len(), 1);
    let renderers: Vec<_> = prefab
        .scene
        .components
        .values()
        .filter_map(|component| {
            if let SceneComponentKind::MeshRenderer {
                model,
                material_bindings,
                cast_shadows,
                receive_shadows,
                ..
            } = &component.kind
            {
                Some((model, material_bindings, cast_shadows, receive_shadows))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(renderers.len(), 1);
    assert_eq!(*renderers[0].0, model_id);
    assert!(renderers[0].1.is_empty());
    assert!(*renderers[0].2 && *renderers[0].3);
    let AssetData::Model(model) = AssetDocument::decode(&contents[&model_id]).unwrap().data else {
        panic!("selected scene target must be a Model")
    };
    let material = model.material_slots[0].material.unwrap();
    assert!(matches!(
        AssetDocument::decode(&contents[&material.asset])
            .unwrap()
            .data,
        AssetData::Material(_)
    ));
    let resources = SceneProjectionResources {
        generated: Default::default(),
        prefabs: BTreeMap::from([(
            prefab_id,
            Arc::new(Versioned {
                version: ResourceVersion {
                    asset: prefab_id,
                    revision: catalog.assets[&prefab_id].current_revision.unwrap(),
                },
                document: prefab,
            }),
        )]),
        models: BTreeMap::from([(
            model_id,
            Arc::new(Versioned {
                version: ResourceVersion {
                    asset: model_id,
                    revision: catalog.assets[&model_id].current_revision.unwrap(),
                },
                document: model,
            }),
        )]),
        gaussians: BTreeMap::new(),
    };
    let mut scene = SceneDocument::new("Two imported instances");
    let mut ids = SequenceIdGenerator::new(90_000_000);
    scene
        .instantiate_prefab(&mut ids, None, prefab_id, "Left")
        .unwrap();
    let right = scene
        .instantiate_prefab(&mut ids, None, prefab_id, "Right")
        .unwrap();
    scene
        .set_transform(
            right,
            SceneTransform {
                translation: [10.0, 0.0, 0.0],
                ..SceneTransform::default()
            },
        )
        .unwrap();
    let author_before = serde_json::to_vec(&scene).unwrap();
    let projection =
        project_static_scene(&scene, &resources, ProjectionLimits::default(), &|| false).unwrap();
    assert_eq!(scene.entities.len(), 2);
    assert_eq!(projection.entities.len(), 4);
    assert_eq!(projection.draws.len(), 4);
    assert_eq!(projection.model_nodes, 4);
    assert_eq!(projection.unique_primitives, 1);
    assert!(
        projection
            .draws
            .iter()
            .all(|draw| draw.material == Some(material))
    );
    assert_eq!(
        projection.bounds,
        Some(WorldBounds {
            min: [0.0, 0.0, 0.0],
            max: [13.0, 1.0, 0.0]
        })
    );
    assert_eq!(serde_json::to_vec(&scene).unwrap(), author_before);
}
#[test]
fn conversion_publishes_atomic_resources_and_pinned_sources_undo_redo_reopen() {
    pollster::block_on(async {
        let (_temp, session) = fixture().await;
        let (root, mut resolver) = triangle();
        let mut ids = SequenceIdGenerator::new(9_000_000);
        let revision = session.revision();
        let job = StaticGltfImport::begin(
            &session,
            ImportOptions::new("fixture", "triangle.gltf"),
            revision,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let plan = job
            .prepare(
                &session,
                &root,
                &mut resolver,
                &mut ids,
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
            )
            .await
            .unwrap();
        assert_eq!(resolver.calls, 1);
        assert_eq!(session.revision(), revision);
        assert!(session.current_catalog().assets.is_empty());
        let imported = plan.preview().imported_assets.clone();
        assert_eq!(imported.len(), 4);
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let contents = read_all(&session).await;
        let catalog = session.current_catalog();
        let record_id = imported
            .iter()
            .find(|(key, _)| key.as_str() == "import-record")
            .unwrap()
            .1
            .asset;
        let record = ImportRecord::decode(&contents[&record_id]).unwrap();
        // Portable packages retain the source blocks but move every baseline pin to
        // its newly allocated asset/revision pair in both provenance projections.
        {
            use cell_project::{ImportAssetIdentity, ImportDocumentContext, ProjectDomainAdapter};
            let mut ids = SequenceIdGenerator::new(99100);
            let identities: BTreeMap<_, _> = record
                .references()
                .iter()
                .map(|reference| {
                    (
                        reference.asset,
                        ImportAssetIdentity {
                            asset: ids.generate(),
                            revision: Some(ids.generate()),
                        },
                    )
                })
                .collect();
            let exact = cell_project::ProjectDocumentIdentityMap {
                assets: identities
                    .iter()
                    .map(|(old, new)| (*old, new.asset))
                    .collect(),
                revisions: record
                    .references()
                    .iter()
                    .filter_map(|reference| {
                        reference.revision.map(|pin| {
                            (
                                (reference.asset, pin),
                                identities[&reference.asset].revision.unwrap(),
                            )
                        })
                    })
                    .collect(),
                ..Default::default()
            };
            let blocks: Vec<_> = record
                .blocks
                .iter()
                .map(|block| db::BlobReference {
                    role: block.role.clone(),
                    blob: block.blob,
                    len: block.len,
                })
                .collect();
            let kind = db::AssetKind::Custom(cell_3d::import_record::IMPORT_RECORD_KIND.into());
            let bindings = BTreeMap::new();
            let context = ImportDocumentContext {
                destination_project: None,
                identity: ImportAssetIdentity {
                    asset: ids.generate(),
                    revision: Some(ids.generate()),
                },
                kind: &kind,
                blobs: &blocks,
                bindings: &bindings,
            };
            let copied = ImportRecordAdapter::new()
                .prepare_package_document_with_identities(
                    record_id,
                    &contents[&record_id],
                    &context,
                    &exact,
                )
                .unwrap();
            let copied = ImportRecord::decode(&copied).unwrap();
            assert_eq!(copied.sources, record.sources);
            assert_eq!(copied.blocks, record.blocks);
            for (before, after) in record
                .source_map
                .mappings
                .iter()
                .zip(&copied.source_map.mappings)
            {
                assert_eq!(after.target.asset, identities[&before.target.asset].asset);
                assert_eq!(
                    after.target.baseline_revision,
                    identities[&before.target.asset].revision
                );
                assert_eq!(after.target.local_id, before.target.local_id);
            }
        }
        assert_eq!(record.recipe.format, "gltf.static.v2");
        assert_eq!(record.report.importer.profile, "cell.static-gltf-v2");
        assert_eq!(record.report.statistics.output_assets, 3);
        assert_eq!(record.recipe.selected_scene, Some(0));
        assert_eq!(record.sources.len(), 3);
        assert!(
            record
                .sources
                .iter()
                .any(|source| source.kind == SourceFileKind::Dependency
                    && source.digest == BlobId::for_bytes(&resolver.bytes))
        );
        for target in &record.source_map.mappings {
            assert_eq!(
                target.target.baseline_revision,
                catalog.assets[&target.target.asset].current_revision
            );
        }
        let sidecar = retained_sidecar(&session, record_id, &record).await;
        let mapped_root = |locator: &str| {
            let identity = SourceIdentity {
                project_namespace: sidecar.project_namespace.clone(),
                object: sidecar.entries[locator].clone(),
            };
            let mapping = record
                .source_map
                .mappings
                .iter()
                .find(|mapping| mapping.source == identity)
                .unwrap();
            assert_eq!(mapping.target.local_id, None);
            mapping.target.asset
        };
        let model_id = mapped_root("scene/0");
        let prefab_id = mapped_root("generated/prefab/scene/0");
        assert_ne!(model_id, prefab_id);
        let prefab_outcome = record
            .report
            .outcomes
            .iter()
            .find(|outcome| {
                outcome
                    .target
                    .as_ref()
                    .is_some_and(|target| target.asset == prefab_id)
            })
            .unwrap();
        assert_eq!(prefab_outcome.fidelity, ImportFidelity::Exact);
        assert!(prefab_outcome.losses.is_empty());
        for (asset, bytes) in &contents {
            if *asset == prefab_id {
                let prefab: PrefabDocument = serde_json::from_slice(bytes).unwrap();
                prefab.validate().unwrap();
            } else if *asset != record_id {
                AssetDocument::decode(bytes).unwrap();
            }
        }
        assert_two_instances_project_published_resources(&catalog, &contents, model_id, prefab_id);
        assert_eq!(
            session
                .execute_command(ProjectCommand::Undo, "Undo import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(session.current_catalog().assets.is_empty());
        assert_eq!(
            session
                .execute_command(ProjectCommand::Redo, "Redo import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(read_all(&session).await, contents);
        assert_eq!(
            retained_sidecar(&session, record_id, &record).await,
            sidecar
        );
        let path = session.root().to_owned();
        drop(session);
        let reopened = DesktopProjectSession::open(&path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(read_all(&reopened).await, contents);
        assert_eq!(
            retained_sidecar(&reopened, record_id, &record).await,
            sidecar
        );
        assert_two_instances_project_published_resources(
            &reopened.current_catalog(),
            &contents,
            model_id,
            prefab_id,
        );
    });
}

#[test]
fn missing_prefab_adapter_rejects_import_before_publishing_any_resource() {
    pollster::block_on(async {
        let (_temp, session) = fixture_with_prefab(false).await;
        let revision = session.revision();
        let history = session.history_state();
        let catalog = serde_json::to_vec(&session.current_catalog()).unwrap();
        let (root, mut resolver) = triangle();
        let job = StaticGltfImport::begin(
            &session,
            ImportOptions::new("fixture", "triangle.gltf"),
            revision,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let result = job
            .prepare(
                &session,
                &root,
                &mut resolver,
                &mut SequenceIdGenerator::new(18_000_000),
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
            )
            .await;
        assert!(result.is_err());
        assert_eq!(resolver.calls, 1);
        assert_eq!(session.revision(), revision);
        assert_eq!(session.history_state(), history);
        assert_eq!(
            serde_json::to_vec(&session.current_catalog()).unwrap(),
            catalog
        );
        assert!(session.current_catalog().assets.is_empty());
        let path = session.root().to_owned();
        drop(session);
        let reopened = DesktopProjectSession::open(&path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(reopened.revision(), revision);
        assert!(reopened.current_catalog().assets.is_empty());
    });
}

#[test]
fn prefab_adapter_resolves_a_formal_document_and_rejects_invalid_context() {
    use cell_3d::document::{PREFAB_MODEL_BINDING, PrefabImportDraft};
    use cell_project::{ImportAssetIdentity, ImportDocumentContext, ProjectDomainAdapter};
    use db::{AssetKind, BlobReference};

    let mut ids = SequenceIdGenerator::new(19_000_000);
    let prefab = ids.generate();
    let model = ids.generate();
    let bindings = BTreeMap::from([(
        PREFAB_MODEL_BINDING.into(),
        ImportAssetIdentity {
            asset: model,
            revision: None,
        },
    )]);
    let kind = AssetKind::Prefab;
    let context = ImportDocumentContext {
        destination_project: None,
        identity: ImportAssetIdentity {
            asset: prefab,
            revision: Some(ids.generate()),
        },
        kind: &kind,
        blobs: &[],
        bindings: &bindings,
    };
    let adapter = PrefabProjectAdapter::new();
    let bytes = PrefabImportDraft::new("Imported Prefab").encode().unwrap();
    let published = adapter.prepare_import_document(&bytes, &context).unwrap();
    adapter.validate_document(&published).unwrap();
    let document: PrefabDocument = serde_json::from_slice(&published).unwrap();
    assert_eq!(document.scene.name, "Imported Prefab");
    assert!(document.scene.components.values().any(|component| matches!(
        &component.kind,
        SceneComponentKind::MeshRenderer { model: actual, material_bindings, .. }
            if *actual == model && material_bindings.is_empty()
    )));

    let wrong_kind = ImportDocumentContext {
        kind: &AssetKind::Model,
        ..context
    };
    assert!(
        adapter
            .prepare_import_document(&bytes, &wrong_kind)
            .is_err()
    );
    let blobs = [BlobReference {
        role: "geometry/0".into(),
        blob: BlobId::for_bytes(b"unexpected payload"),
        len: 18,
    }];
    let extra_blobs = ImportDocumentContext {
        kind: &kind,
        blobs: &blobs,
        ..wrong_kind
    };
    assert!(
        adapter
            .prepare_import_document(&bytes, &extra_blobs)
            .is_err()
    );

    let mut pinned = bindings.clone();
    pinned.get_mut(PREFAB_MODEL_BINDING).unwrap().revision = Some(ids.generate());
    let mut extra_binding = bindings.clone();
    extra_binding.insert("extra".into(), bindings[PREFAB_MODEL_BINDING]);
    for invalid_bindings in [BTreeMap::new(), pinned, extra_binding] {
        let invalid_context = ImportDocumentContext {
            destination_project: None,
            identity: context.identity,
            kind: &kind,
            blobs: &[],
            bindings: &invalid_bindings,
        };
        assert!(
            adapter
                .prepare_import_document(&bytes, &invalid_context)
                .is_err()
        );
    }
}
#[test]
fn failed_conversion_and_cancelled_work_leave_project_and_run_capacity_unchanged() {
    pollster::block_on(async {
        let (_temp, session) = fixture().await;
        let initial = session.revision();
        let (root, mut resolver) = triangle();
        for index in 0..10 {
            let context = OperationContext::default();
            let job = StaticGltfImport::begin(
                &session,
                ImportOptions::new("fixture", "triangle.gltf"),
                initial,
                context.clone(),
            )
            .await
            .unwrap();
            if index % 2 == 0 {
                context.cancellation.cancel();
            }
            let source = if index % 2 == 0 {
                root.as_slice()
            } else {
                b"invalid"
            };
            let result = job
                .prepare(
                    &session,
                    source,
                    &mut resolver,
                    &mut SequenceIdGenerator::new(1_000_000 + index),
                    ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                )
                .await;
            assert!(result.is_err());
            assert_eq!(session.revision(), initial);
            assert!(session.current_catalog().assets.is_empty());
        }
    });
}

#[test]
fn maximum_source_path_prepares_with_bounded_display_labels_and_full_recipe() {
    pollster::block_on(async {
        let (_temp, session) = fixture().await;
        let (root, mut resolver) = triangle();
        let name = format!("{}.gltf", "a".repeat(1019));
        let job = StaticGltfImport::begin(
            &session,
            ImportOptions::new("fixture", &name),
            session.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let prepared = job
            .prepare(
                &session,
                &root,
                &mut resolver,
                &mut SequenceIdGenerator::new(15_000_000),
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
            )
            .await
            .unwrap();
        let record = prepared
            .preview()
            .imported_assets
            .iter()
            .find(|(key, _)| key.as_str() == "import-record")
            .unwrap()
            .1
            .asset;
        assert_eq!(
            session.apply_prepared(prepared).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let content = read_all(&session).await;
        assert_eq!(
            ImportRecord::decode(&content[&record])
                .unwrap()
                .recipe
                .root_name,
            name
        );
        assert!(session.current_catalog().assets[&record].display_name.len() <= 263);
    });
}

#[test]
fn dropped_prepare_after_a_staged_block_can_be_cancelled_without_exhausting_runs() {
    use cell_project::{
        ImportBudget, ImportRun, ProjectRevision, ProjectSessionFuture, StagedBlob,
    };
    use std::{
        future::Future,
        task::{Context, Poll, Waker},
    };
    struct PendingAfterStage<'a>(&'a DesktopProjectSession);
    impl ProjectSessionCommandPort for PendingAfterStage<'_> {
        fn begin_import(
            &self,
            budget: ImportBudget,
            revision: ProjectRevision,
            context: OperationContext,
        ) -> ProjectSessionFuture<'_, ImportRun> {
            self.0.begin_import(budget, revision, context)
        }
        fn stage_import_blob<'a>(
            &'a self,
            run: &'a ImportRun,
            bytes: &'a [u8],
            context: OperationContext,
        ) -> ProjectSessionFuture<'a, StagedBlob> {
            Box::pin(async move {
                let blob = self.0.stage_import_blob(run, bytes, context).await?;
                std::future::pending::<()>().await;
                Ok(blob)
            })
        }
        fn cancel_import<'a>(
            &'a self,
            run: &'a ImportRun,
            context: OperationContext,
        ) -> ProjectSessionFuture<'a, ()> {
            self.0.cancel_import(run, context)
        }
        fn execute_command<'a>(
            &'a self,
            command: ProjectCommand,
            label: String,
        ) -> ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
            ProjectSessionCommandPort::execute_command(self.0, command, label)
        }
    }
    pollster::block_on(async {
        let (_temp, session) = fixture().await;
        let port = PendingAfterStage(&session);
        let revision = session.revision();
        let (root, mut resolver) = triangle();
        let mut ids = SequenceIdGenerator::new(16_000_000);
        let waker = Waker::noop();
        for _ in 0..10 {
            let job = StaticGltfImport::begin(
                &port,
                ImportOptions::new("fixture", "triangle.gltf"),
                revision,
                OperationContext::default(),
            )
            .await
            .unwrap();
            let mut future = Box::pin(job.prepare(
                &port,
                &root,
                &mut resolver,
                &mut ids,
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
            ));
            assert!(matches!(
                future.as_mut().poll(&mut Context::from_waker(waker)),
                Poll::Pending
            ));
            drop(future);
            job.cancel(&port).await.unwrap();
            assert_eq!(session.revision(), revision);
            assert!(session.current_catalog().assets.is_empty());
        }
    });
}

#[test]
fn required_ior_specular_project_import_preserves_source_bindings_baseline_pins_and_readonly_reopen()
 {
    use cell_3d::asset::{ColorSpace, MaterialModel, PbrExtensions, TextureChannels, TextureUsage};
    pollster::block_on(async {
        let (_temp, session) = fixture().await;
        let (root, mut resolver) = animated_textured_triangle();
        let mut raw: serde_json::Value = serde_json::from_slice(&root).unwrap();
        raw.as_object_mut().unwrap().remove("animations");
        raw["extensionsUsed"] = serde_json::json!([
            "KHR_materials_ior",
            "KHR_materials_specular",
            "KHR_texture_transform"
        ]);
        raw["extensionsRequired"] =
            serde_json::json!(["KHR_materials_ior", "KHR_materials_specular"]);
        raw["materials"][0]["extensions"] = serde_json::json!({
            "KHR_materials_ior":{"ior":0.},
            "KHR_materials_specular":{"specularFactor":0.375,"specularColorFactor":[2.5,0.3,1.],
                "specularTexture":{"index":0,"texCoord":0,"extensions":{"KHR_texture_transform":{"offset":[0.25,-0.5],"scale":[2.,3.],"rotation":0.125,"texCoord":0}}},
                "specularColorTexture":{"index":0,"texCoord":0}}});
        let root = serde_json::to_vec(&raw).unwrap();
        let revision = session.revision();
        let history = session.history_state();
        let job = StaticGltfImport::begin(
            &session,
            ImportOptions::new("pbr-extension-project", "triangle.gltf"),
            revision,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let plan = job
            .prepare(
                &session,
                &root,
                &mut resolver,
                &mut SequenceIdGenerator::new(9_810_000),
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
            )
            .await
            .unwrap();
        assert_eq!(session.revision(), revision);
        assert_eq!(session.history_state(), history);
        assert!(session.current_catalog().assets.is_empty());
        assert_eq!(plan.preview().imported_assets.len(), 5);
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(session.history_state().undo_len, history.undo_len + 1);
        let contents = read_all(&session).await;
        let catalog = session.current_catalog();
        let material_id = catalog
            .assets
            .values()
            .find(|asset| asset.kind == db::AssetKind::Material)
            .unwrap()
            .id;
        let texture_id = catalog
            .assets
            .values()
            .find(|asset| asset.kind == db::AssetKind::Texture)
            .unwrap()
            .id;
        let record_id = catalog
            .assets
            .values()
            .find(|asset| {
                asset.kind
                    == db::AssetKind::Custom(cell_3d::import_record::IMPORT_RECORD_KIND.into())
            })
            .unwrap()
            .id;
        let document = AssetDocument::decode(&contents[&material_id]).unwrap();
        let AssetData::Material(material) = document.data else {
            panic!()
        };
        assert!(
            matches!(material.model, MaterialModel::Pbr { extensions, .. } if extensions == PbrExtensions { ior: 0., specular_weight: 0.375, specular_color: [2.5, 0.3, 1.], ..Default::default() })
        );
        assert!(material.requires_pbr_extensions());
        assert_eq!(material.textures.len(), 3);
        for binding in &material.textures {
            assert_eq!(binding.texture.asset, texture_id);
            // Existing glTF candidate references float; the source record pins the import baseline.
            assert_eq!(
                binding.texture.revision,
                material.textures[0].texture.revision
            );
            assert_eq!(binding.texture.revision, None);
        }
        let record = ImportRecord::decode(&contents[&record_id]).unwrap();
        assert!(
            record
                .references()
                .iter()
                .any(|reference| reference.asset == texture_id
                    && reference.revision == catalog.assets[&texture_id].current_revision
                    && reference.revision.is_some())
        );
        let sidecar = retained_sidecar(&session, record_id, &record).await;
        for (role, usage, space, channels) in [
            (
                "specular_weight",
                TextureUsage::SpecularWeight,
                ColorSpace::Linear,
                TextureChannels::Alpha,
            ),
            (
                "specular_color",
                TextureUsage::SpecularColor,
                ColorSpace::Srgb,
                TextureChannels::Rgb,
            ),
        ] {
            let binding = material
                .textures
                .iter()
                .find(|binding| binding.usage == usage)
                .unwrap();
            assert_eq!((binding.color_space, binding.channels), (space, channels));
            let source = SourceIdentity {
                project_namespace: sidecar.project_namespace.clone(),
                object: sidecar.entries[&format!("binding/0/{role}")].clone(),
            };
            let mapping = record
                .source_map
                .mappings
                .iter()
                .find(|mapping| mapping.source == source)
                .unwrap();
            assert_eq!(mapping.target.asset, material_id);
            assert_eq!(
                mapping.target.local_id.as_deref(),
                Some(binding.id.as_str())
            );
            assert_eq!(
                mapping.target.baseline_revision,
                catalog.assets[&material_id].current_revision
            );
            let outcome = record
                .report
                .outcomes
                .iter()
                .find(|outcome| outcome.source == source)
                .unwrap();
            assert_eq!(outcome.fidelity, ImportFidelity::Exact);
            assert!(outcome.losses.is_empty());
        }
        let weight = material
            .textures
            .iter()
            .find(|binding| binding.usage == TextureUsage::SpecularWeight)
            .unwrap();
        assert_eq!(weight.transform.offset, [0.25, -0.5]);
        assert_eq!(weight.transform.scale, [2., 3.]);
        assert_eq!(weight.transform.rotation, 0.125);
        assert_eq!(
            session
                .execute_command(ProjectCommand::Undo, "Undo extension import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(session.current_catalog().assets.is_empty());
        assert_eq!(
            session
                .execute_command(ProjectCommand::Redo, "Redo extension import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(read_all(&session).await, contents);
        let path = session.root().to_owned();
        drop(session);
        let reopened = DesktopProjectSession::open(&path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(read_all(&reopened).await, contents);
        assert_eq!(
            retained_sidecar(&reopened, record_id, &record).await,
            sidecar
        );
    });
}
