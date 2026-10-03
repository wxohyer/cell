#![cfg(not(target_arch = "wasm32"))]

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use cell_3d::{asset::*, document::*, projection::ProjectedComponentId};
use cell_3d_tools::{DependencyRequest, ImportFuture, ImportOptions, SourceResolver};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticIdentity, SemanticName, SemanticValue};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{
    AssetId, AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceCatalog,
    ResourceRepository,
};
use scene_editor::*;

fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
struct Resolver(Vec<u8>);
impl SourceResolver for Resolver {
    fn resolve<'a>(&'a mut self, request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            assert_eq!(request.path, "triangle.bin");
            Ok(self.0.clone().into())
        })
    }
}
fn register(session: &DesktopProjectSession) {
    session
        .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ImportRecordAdapter::new()))
        .unwrap();
}
fn execute(session: &DesktopProjectSession, command: ProjectCommand) -> ProjectCommandResult {
    let result = session
        .execute_command(command, "Stable binding editing regression")
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    result
}
#[derive(Debug, PartialEq)]
struct State {
    revision: ProjectRevision,
    history: ProjectHistoryState,
    catalog: ResourceCatalog,
    scene: Option<ProjectWorkingCopy>,
    prefab: Option<ProjectWorkingCopy>,
    head: Vec<u8>,
}
struct Fixture {
    temporary: tempfile::TempDir,
    root: PathBuf,
    session: DesktopProjectSession,
    ids: SequenceIdGenerator,
    scene: AssetId,
    prefab: AssetId,
    model: AssetId,
    base: AssetId,
    replacement: AssetId,
    direct: SceneMaterialTarget,
    instances: [SceneMaterialTarget; 2],
}
impl Fixture {
    async fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("BindingEdits.cell");
        let project = SequenceIdGenerator::new(91_000_000).generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Binding edits"))
                .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository = ResourceRepository::create(
            storage,
            SequenceIdGenerator::new(91_000_000),
            "Binding edits",
        )
        .await
        .unwrap();
        assert_eq!(repository.catalog().project_id, project);
        drop(repository);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        register(&session);
        let positions: Vec<_> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let source = serde_json::to_vec(&serde_json::json!({
            "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
            "materials":[{"name":"Base","pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]}}],
            "buffers":[{"byteLength":36,"uri":"triangle.bin"}],"bufferViews":[{"buffer":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]
        })).unwrap();
        let mut ids = SequenceIdGenerator::new(92_000_000);
        let job = StaticGltfImport::begin(
            &session,
            ImportOptions::new("binding-edit", "triangle.gltf"),
            session.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let prepared = job
            .prepare(
                &session,
                &source,
                &mut Resolver(positions),
                &mut ids,
                ProjectEntryRef::Project { id: project },
            )
            .await
            .unwrap();
        assert_eq!(
            session.apply_prepared(prepared).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let catalog = session.current_catalog();
        let find = |kind| {
            catalog
                .assets
                .values()
                .find(|asset| asset.kind == kind)
                .unwrap()
                .id
        };
        let model = find(AssetKind::Model);
        let prefab = find(AssetKind::Prefab);
        let base = find(AssetKind::Material);
        let blue = AssetDocument::new(AssetData::Material(MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [0., 0., 1., 1.],
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        }));
        execute(
            &session,
            ProjectCommand::ImportFiles {
                destination: ProjectEntryRef::Project { id: project },
                files: vec![ProjectImportFile {
                    name: "Blue.cellmaterial".into(),
                    bytes: blue.encode().unwrap(),
                }],
            },
        );
        let replacement = session
            .current_catalog()
            .asset_by_path(&AssetPath::new("Blue.cellmaterial").unwrap())
            .unwrap()
            .id;
        execute(
            &session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Main.scene".into(),
                kind: AssetKind::Scene,
            },
        );
        let scene = session
            .current_catalog()
            .asset_by_path(&AssetPath::new("Main.scene").unwrap())
            .unwrap()
            .id;
        let target = SceneEditTarget {
            project,
            scene,
            expected_project_revision: session.revision(),
        };
        let prepared = prepare_scene_edit(
            &session,
            target,
            SceneEditRequest::CreateEntity {
                parent: None,
                name: "Direct".into(),
            },
            "Create direct renderer",
            &mut ids,
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        let result = session.apply_prepared(prepared).await.unwrap();
        let entity = created_scene_entity(&result, scene).unwrap();
        execute(
            &session,
            ProjectCommand::ApplySemanticAction {
                asset: scene,
                request: SemanticActionRequest {
                    request_id: ids.generate(),
                    target: entity_ref(scene, entity),
                    operation: name("scene.component_add"),
                    arguments: [
                        (
                            name("scene.component_kind"),
                            SemanticValue::Text("mesh_renderer".into()),
                        ),
                        (name("scene.model"), SemanticValue::Text(model.to_string())),
                        (name("scene.materials"), SemanticValue::List(vec![])),
                    ]
                    .into(),
                    expected_revision: Some(session.working_copy(scene).unwrap().revision),
                    dry_run: false,
                },
            },
        );
        for index in 0..2 {
            let prepared = prepare_scene_edit(
                &session,
                SceneEditTarget {
                    project,
                    scene,
                    expected_project_revision: session.revision(),
                },
                SceneEditRequest::InstantiatePrefab {
                    parent: None,
                    prefab,
                    name: format!("Placement {index}"),
                },
                "Instantiate",
                &mut ids,
                OperationContext::default(),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(
                session.apply_prepared(prepared).await.unwrap().status,
                ProjectCommandStatus::Applied
            );
        }
        execute(
            &session,
            ProjectCommand::CommitWorkingCopy {
                asset: scene,
                message: "v1 author seed".into(),
            },
        );
        let document = SceneProjectAdapter::new()
            .decode(&session.working_copy(scene).unwrap().bytes)
            .unwrap();
        let definition = PrefabProjectAdapter::new()
            .decode(&author(&session, prefab).await.document.bytes)
            .unwrap();
        let definition_renderer = definition
            .scene
            .components
            .values()
            .find(|component| matches!(component.kind, SceneComponentKind::MeshRenderer { .. }))
            .unwrap();
        let model_author = author(&session, model).await;
        let AssetData::Model(model_document) = AssetDocument::decode(&model_author.document.bytes)
            .unwrap()
            .data
        else {
            panic!()
        };
        let slot = model_document.material_slots[0].id.clone();
        let direct = document
            .components
            .values()
            .find(|component| {
                component.entity == entity
                    && matches!(component.kind, SceneComponentKind::MeshRenderer { .. })
            })
            .unwrap();
        let direct = SceneMaterialTarget::Renderer {
            entity,
            component: direct.id,
            model,
            slot: slot.clone(),
        };
        let instances: Vec<_> = document
            .components
            .values()
            .filter(|component| matches!(component.kind, SceneComponentKind::PrefabInstance { .. }))
            .map(|component| SceneMaterialTarget::Prefab {
                entity: component.entity,
                component: component.id,
                prefab,
                definition_entity: definition_renderer.entity,
                definition_component: definition_renderer.id,
                model,
                slot: slot.clone(),
            })
            .collect();
        Self {
            temporary,
            root,
            session,
            ids,
            scene,
            prefab,
            model,
            base,
            replacement,
            direct,
            instances: instances.try_into().unwrap(),
        }
    }
    fn state(&self) -> State {
        State {
            revision: self.session.revision(),
            history: self.session.history_state(),
            catalog: self.session.current_catalog(),
            scene: self.session.working_copy(self.scene),
            prefab: self.session.working_copy(self.prefab),
            head: std::fs::read(self.root.join(".cell/HEAD.json")).unwrap(),
        }
    }
    fn pin(&self) -> AssetRef {
        AssetRef {
            asset: self.replacement,
            revision: self.session.current_catalog().assets[&self.replacement].current_revision,
        }
    }
    async fn document(&self) -> SceneDocument {
        SceneProjectAdapter::new()
            .decode(&author(&self.session, self.scene).await.document.bytes)
            .unwrap()
    }
    fn migrate(&self) {
        execute(
            &self.session,
            ProjectCommand::MigrateDomains {
                assets: vec![self.scene, self.prefab],
            },
        );
        let head: serde_json::Value = serde_json::from_slice(&self.state().head).unwrap();
        assert_eq!(head["schema_version"], 5);
    }
    async fn prepare(
        &mut self,
        request: SceneEditRequest,
    ) -> Result<Option<ProjectPreparedCommand>, ProjectSessionPortError> {
        let before = self.state();
        let target = SceneEditTarget {
            project: self.session.manifest().project_id,
            scene: self.scene,
            expected_project_revision: self.session.revision(),
        };
        let result = prepare_scene_edit(
            &self.session,
            target,
            request,
            "Material edit",
            &mut self.ids,
            OperationContext::default(),
        )
        .await;
        assert_eq!(
            self.state(),
            before,
            "preparation and no-op must preserve durable and in-memory state"
        );
        result
    }
    async fn set(&mut self, target: SceneMaterialTarget, value: SceneMaterialValue) {
        let prepared = self
            .prepare(SceneEditRequest::SetMaterialBinding { target, value })
            .await
            .unwrap()
            .expect("changed binding");
        assert_eq!(
            self.session.apply_prepared(prepared).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
    }
    async fn snapshot(&self, previous: Option<&SceneResourceSnapshot>) -> SceneResourceSnapshot {
        SceneResourceSnapshot::load(
            &self.session,
            self.session.manifest().project_id,
            self.scene,
            self.session.revision(),
            SceneSnapshotLimits::default(),
            OperationContext::default(),
            previous,
        )
        .await
        .unwrap()
    }
    async fn reopen(self) -> Self {
        let Self {
            temporary,
            root,
            session,
            ids,
            scene,
            prefab,
            model,
            base,
            replacement,
            direct,
            instances,
        } = self;
        drop(session);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        register(&session);
        Self {
            temporary,
            root,
            session,
            ids,
            scene,
            prefab,
            model,
            base,
            replacement,
            direct,
            instances,
        }
    }
    async fn prefab_action(
        &mut self,
        mode: &str,
        material: Option<AssetRef>,
    ) -> ProjectCommandResult {
        let SceneMaterialTarget::Prefab {
            definition_component,
            model,
            slot,
            ..
        } = &self.instances[0]
        else {
            unreachable!()
        };
        let view = self
            .session
            .query_domain(ProjectDomainQuery::new(self.prefab))
            .await
            .unwrap();
        let target = view.snapshot.nodes.iter().find(|node| matches!(&node.reference.identity, SemanticIdentity::DocumentPath { path, .. } if path.as_str().ends_with(&format!("/component/{definition_component}")))).unwrap().reference.clone();
        let mut arguments: BTreeMap<_, _> = [
            (
                name("prefab.binding_mode"),
                SemanticValue::Text(mode.into()),
            ),
            (name("prefab.model"), SemanticValue::Text(model.to_string())),
            (
                name("prefab.slot"),
                SemanticValue::Text(slot.as_str().to_owned()),
            ),
        ]
        .into();
        if let Some(material) = material {
            arguments.insert(
                name("prefab.material"),
                SemanticValue::Text(material.asset.to_string()),
            );
            if let Some(revision) = material.revision {
                arguments.insert(
                    name("prefab.material_revision"),
                    SemanticValue::Text(revision.to_string()),
                );
            }
        }
        self.session
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: self.prefab,
                    request: SemanticActionRequest {
                        request_id: self.ids.generate(),
                        target,
                        operation: name("prefab.material_binding_set"),
                        arguments,
                        expected_revision: Some(
                            author(&self.session, self.prefab).await.document.revision,
                        ),
                        dry_run: false,
                    },
                },
                "Definition material edit",
            )
            .unwrap()
    }
}
async fn author(session: &DesktopProjectSession, asset: AssetId) -> ProjectAuthorDocument {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.revision(),
                max_bytes: 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
}
fn instance_overrides(
    document: &SceneDocument,
    target: &SceneMaterialTarget,
) -> Vec<PrefabMaterialBinding> {
    let SceneComponentKind::PrefabInstance {
        material_bindings, ..
    } = &document.components[&target.component()].kind
    else {
        panic!()
    };
    material_bindings.clone()
}

#[test]
fn v1_edits_are_unsupported_until_explicit_migration_then_scene_and_prefab_actions_work() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let error = f
            .prepare(SceneEditRequest::SetMaterialBinding {
                target: f.direct.clone(),
                value: SceneMaterialValue::Material(f.pin()),
            })
            .await
            .err()
            .unwrap();
        assert_eq!(error.code(), ProjectSessionErrorCode::Unsupported);
        let before = f.state();
        let result = f.prefab_action("none", None).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Unsupported,
            "{result:?}"
        );
        assert_eq!(f.state(), before);
        assert_eq!(f.document().await.schema_version, 1);
        f.migrate();
        f.set(f.direct.clone(), SceneMaterialValue::Material(f.pin()))
            .await;
        assert_eq!(
            f.prefab_action("material", Some(f.pin())).await.status,
            ProjectCommandStatus::Applied
        );
        let definition = PrefabProjectAdapter::new()
            .decode(&author(&f.session, f.prefab).await.document.bytes)
            .unwrap();
        let SceneMaterialTarget::Prefab {
            definition_component,
            ..
        } = f.instances[0]
        else {
            unreachable!()
        };
        let SceneComponentKind::MeshRenderer {
            material_bindings, ..
        } = &definition.scene.components[&definition_component].kind
        else {
            panic!()
        };
        assert_eq!(material_bindings[0].material, Some(f.pin()));
        assert_eq!(
            f.prefab_action("none", None).await.status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            f.prefab_action("inherit", None).await.status,
            ProjectCommandStatus::Applied
        );
    });
}

#[test]
fn one_instance_cycles_through_three_states_and_snapshots_reuse_geometry() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.migrate();
        let mut snapshot = f.snapshot(None).await;
        assert!(!snapshot.blocks.is_empty());
        let document = f.document().await;
        let instance = document.entities[&f.instances[0].entity()]
            .prefab_source
            .as_ref()
            .unwrap()
            .instance;
        let SceneMaterialTarget::Prefab {
            definition_component,
            ..
        } = f.instances[0]
        else {
            unreachable!()
        };
        let target_draw = ProjectedComponentId::Prefab {
            instance,
            component: definition_component,
        };
        let other_before = instance_overrides(&document, &f.instances[1]);
        let base_material = snapshot
            .projection
            .draws
            .iter()
            .find(|draw| draw.id.component == target_draw)
            .unwrap()
            .material;
        assert_eq!(base_material.unwrap().asset, f.base);
        for (value, expected) in [
            (SceneMaterialValue::Material(f.pin()), Some(f.pin())),
            (SceneMaterialValue::None, None),
            (SceneMaterialValue::Inherit, base_material),
        ] {
            f.set(f.instances[0].clone(), value).await;
            let next = f.snapshot(Some(&snapshot)).await;
            for draw in &next.projection.draws {
                assert_eq!(
                    draw.material,
                    if draw.id.component == target_draw {
                        expected
                    } else {
                        base_material
                    }
                );
            }
            assert_eq!(
                next.projection.unique_primitives,
                snapshot.projection.unique_primitives
            );
            for (blob, bytes) in &snapshot.blocks {
                assert!(Arc::ptr_eq(bytes, &next.blocks[blob]));
            }
            assert_eq!(next.stats.resource_bytes_read, 0);
            if value == SceneMaterialValue::Material(f.pin()) {
                assert!(
                    next.materials
                        .contains_key(&cell_3d::projection::ResourceVersion {
                            asset: f.replacement,
                            revision: f.pin().revision.unwrap()
                        })
                );
            }
            assert_eq!(
                instance_overrides(&f.document().await, &f.instances[1]),
                other_before
            );
            snapshot = next;
        }
        assert!(instance_overrides(&f.document().await, &f.instances[0]).is_empty());
    });
}

#[test]
fn repeated_material_and_none_are_noops_but_absent_inherit_is_invalid() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.migrate();
        for target in [f.direct.clone(), f.instances[0].clone()] {
            for value in [
                SceneMaterialValue::Material(f.pin()),
                SceneMaterialValue::None,
            ] {
                f.set(target.clone(), value).await;
                let before = f.state();
                assert!(
                    f.prepare(SceneEditRequest::SetMaterialBinding {
                        target: target.clone(),
                        value
                    })
                    .await
                    .unwrap()
                    .is_none()
                );
                assert_eq!(f.state(), before);
            }
            f.set(target.clone(), SceneMaterialValue::Inherit).await;
            let error = f
                .prepare(SceneEditRequest::SetMaterialBinding {
                    target: target.clone(),
                    value: SceneMaterialValue::Inherit,
                })
                .await
                .err()
                .unwrap();
            assert_eq!(error.code(), ProjectSessionErrorCode::InvalidTarget);
            let mut missing = target;
            match &mut missing {
                SceneMaterialTarget::Renderer { slot, .. }
                | SceneMaterialTarget::Prefab { slot, .. } => {
                    *slot = LocalId::new("slot:missing").unwrap()
                }
                SceneMaterialTarget::Generated { .. } => {
                    unreachable!("fixture uses imported Model slots")
                }
            }
            assert_eq!(
                f.prepare(SceneEditRequest::SetMaterialBinding {
                    target: missing,
                    value: SceneMaterialValue::Inherit
                })
                .await
                .err()
                .unwrap()
                .code(),
                ProjectSessionErrorCode::InvalidTarget
            );
        }
    });
}

#[test]
fn foreign_targets_missing_members_and_wrong_material_pins_are_rejected_without_mutation() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.migrate();
        let mut invalid = Vec::new();
        for field in 0..4 {
            let mut target = f.direct.clone();
            let SceneMaterialTarget::Renderer {
                entity,
                component,
                model,
                slot,
            } = &mut target
            else {
                unreachable!()
            };
            match field {
                0 => *entity = f.instances[0].entity(),
                1 => *component = f.ids.generate(),
                2 => *model = f.ids.generate(),
                _ => *slot = LocalId::new("slot:missing").unwrap(),
            }
            invalid.push(target);
        }
        for field in 0..7 {
            let mut target = f.instances[0].clone();
            let SceneMaterialTarget::Prefab {
                entity,
                component,
                prefab,
                definition_entity,
                definition_component,
                model,
                slot,
            } = &mut target
            else {
                unreachable!()
            };
            match field {
                0 => *entity = f.instances[1].entity(),
                1 => *component = f.direct.component(),
                2 => *prefab = f.model,
                3 => *definition_entity = f.ids.generate(),
                4 => *definition_component = f.ids.generate(),
                5 => *model = f.ids.generate(),
                _ => *slot = LocalId::new("slot:missing").unwrap(),
            }
            invalid.push(target);
        }
        for target in invalid {
            let error = f
                .prepare(SceneEditRequest::SetMaterialBinding {
                    target,
                    value: SceneMaterialValue::None,
                })
                .await
                .err()
                .expect("full target must be validated");
            assert_eq!(
                error.code(),
                ProjectSessionErrorCode::InvalidTarget,
                "{error:?}"
            );
        }
        let catalog = f.session.current_catalog();
        for material in [
            AssetRef {
                asset: f.replacement,
                revision: catalog.assets[&f.model].current_revision,
            },
            AssetRef {
                asset: f.model,
                revision: None,
            },
            AssetRef {
                asset: f.ids.generate(),
                revision: None,
            },
        ] {
            let error = f
                .prepare(SceneEditRequest::SetMaterialBinding {
                    target: f.direct.clone(),
                    value: SceneMaterialValue::Material(material),
                })
                .await
                .err()
                .unwrap();
            assert_eq!(
                error.code(),
                ProjectSessionErrorCode::InvalidTarget,
                "{error:?}"
            );
        }
    });
}

#[test]
fn undo_redo_save_and_read_only_reopen_preserve_pinned_saved_and_distinct_dirty_binding() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.migrate();
        f.set(
            f.instances[0].clone(),
            SceneMaterialValue::Material(f.pin()),
        )
        .await;
        let prepared = f
            .prepare(SceneEditRequest::Save {
                message: "Save pinned override".into(),
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            f.session.apply_prepared(prepared).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&f.session, f.scene).await;
        let saved_scene = f.document().await;
        let before = f.state();
        let deletion = f
            .session
            .execute_command(
                ProjectCommand::DeleteEntries {
                    targets: vec![ProjectEntryRef::Asset { id: f.replacement }],
                },
                "Delete bound Material",
            )
            .unwrap();
        assert_eq!(
            deletion.status,
            ProjectCommandStatus::Rejected,
            "{deletion:?}"
        );
        assert_eq!(f.state(), before);
        f.set(f.instances[0].clone(), SceneMaterialValue::None)
            .await;
        let dirty = f.document().await;
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, saved_scene);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, dirty);
        let expected = author(&f.session, f.scene).await;
        assert!(expected.document.dirty);
        let mut f = f.reopen().await;
        assert_eq!(author(&f.session, f.scene).await, expected);
        let saved_bytes = f
            .session
            .read_resource_blob(
                ProjectResourceBlobRequest {
                    project: f.session.manifest().project_id,
                    asset: f.scene,
                    revision: saved.saved_revision.unwrap(),
                    role: "content".into(),
                    max_bytes: 1024 * 1024,
                    expected_project_revision: Some(f.session.revision()),
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(
            SceneProjectAdapter::new()
                .decode(&saved_bytes.bytes)
                .unwrap(),
            saved_scene
        );
        let error = f
            .prepare(SceneEditRequest::SetMaterialBinding {
                target: f.instances[0].clone(),
                value: SceneMaterialValue::Inherit,
            })
            .await
            .err()
            .unwrap();
        assert_eq!(error.code(), ProjectSessionErrorCode::ReadOnly);
    });
}

#[test]
fn inspector_rows_preserve_three_states_and_pins_and_match_the_same_snapshot_draws() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.migrate();
        assert_eq!(
            f.prefab_action("material", Some(f.pin())).await.status,
            ProjectCommandStatus::Applied
        );
        execute(
            &f.session,
            ProjectCommand::CommitWorkingCopy {
                asset: f.prefab,
                message: "saved Definition material".into(),
            },
        );
        f.set(f.direct.clone(), SceneMaterialValue::Material(f.pin()))
            .await;
        for value in [
            SceneMaterialValue::None,
            SceneMaterialValue::Material(f.pin()),
            SceneMaterialValue::Inherit,
        ] {
            f.set(f.instances[0].clone(), value).await;
            let snapshot = f.snapshot(None).await;
            for (target, expected_value) in [
                (&f.direct, SceneMaterialValue::Material(f.pin())),
                (&f.instances[0], value),
                (&f.instances[1], SceneMaterialValue::Inherit),
            ] {
                let rows = snapshot.material_slots(target.entity(), 16).unwrap();
                assert_eq!(rows.len(), 1);
                let row = &rows[0];
                assert_eq!(&row.target, target);
                assert_eq!(row.value, expected_value);
                let projected = match target {
                    SceneMaterialTarget::Renderer { component, .. }
                    | SceneMaterialTarget::Generated { component, .. } => {
                        ProjectedComponentId::Author(*component)
                    }
                    SceneMaterialTarget::Prefab {
                        entity,
                        definition_component,
                        ..
                    } => ProjectedComponentId::Prefab {
                        instance: snapshot.scene.entities[entity]
                            .prefab_source
                            .as_ref()
                            .unwrap()
                            .instance,
                        component: *definition_component,
                    },
                };
                let draws: Vec<_> = snapshot
                    .projection
                    .draws
                    .iter()
                    .filter(|draw| draw.id.component == projected)
                    .collect();
                assert_eq!(draws.len(), 1);
                assert_eq!(row.binding.effective, draws[0].material);
                assert_eq!(
                    row.binding.effective,
                    if expected_value == SceneMaterialValue::None {
                        None
                    } else {
                        Some(f.pin())
                    }
                );
                if matches!(target, SceneMaterialTarget::Prefab { .. }) {
                    assert_eq!(row.binding.renderer_override, Some(Some(f.pin())));
                    assert_eq!(
                        row.binding.instance_override,
                        match expected_value {
                            SceneMaterialValue::Inherit => None,
                            SceneMaterialValue::None => Some(None),
                            SceneMaterialValue::Material(value) => Some(Some(value)),
                        }
                    );
                }
            }
        }
    });
}

#[test]
fn inspector_lists_unused_and_hidden_slots_with_cumulative_budget_and_stable_sorted_targets() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.migrate();
        let mut snapshot = f.snapshot(None).await;
        // Extend only this isolated, derived snapshot to exercise rows with no matching draw.
        let model =
            &mut Arc::make_mut(snapshot.resources.models.get_mut(&f.model).unwrap()).document;
        model.material_slots.push(MaterialSlot {
            id: LocalId::new("zz:unused-slot").unwrap(),
            material: None,
        });
        model.validate().unwrap();
        let entity = f.direct.entity();
        let mut second = snapshot.scene.components[&f.direct.component()].clone();
        second.id = f.ids.generate();
        snapshot
            .scene
            .entities
            .get_mut(&entity)
            .unwrap()
            .components
            .push(second.id);
        snapshot.scene.components.insert(second.id, second);
        snapshot.scene.entities.get_mut(&entity).unwrap().active = false;
        let SceneMaterialTarget::Prefab {
            definition_entity, ..
        } = f.instances[0]
        else {
            unreachable!()
        };
        Arc::make_mut(snapshot.resources.prefabs.get_mut(&f.prefab).unwrap())
            .document
            .scene
            .entities
            .get_mut(&definition_entity)
            .unwrap()
            .active = false;
        snapshot.projection = cell_3d::projection::project_static_scene(
            &snapshot.scene,
            &snapshot.resources,
            Default::default(),
            &|| false,
        )
        .unwrap();
        assert!(snapshot.projection.draws.is_empty());
        let rows = snapshot.material_slots(entity, 4).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows.iter().filter(|row| matches!(&row.target, SceneMaterialTarget::Renderer { slot, .. } if slot.as_str() == "zz:unused-slot")).count(), 2);
        assert_eq!(
            rows.iter()
                .map(|row| row.target.selection_key())
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            4
        );
        for max in [0, 1, 2, 3] {
            assert_eq!(
                snapshot.material_slots(entity, max).unwrap_err().code(),
                ProjectSessionErrorCode::BudgetExceeded
            );
        }
        // Definitions use the same cumulative row limit and include inactive members.
        assert_eq!(
            snapshot
                .material_slots(f.instances[0].entity(), 2)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            snapshot
                .material_slots(f.instances[0].entity(), 1)
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        Arc::make_mut(snapshot.resources.models.get_mut(&f.model).unwrap())
            .document
            .material_slots
            .reverse();
        assert_eq!(snapshot.material_slots(entity, 4).unwrap(), rows);
        assert_eq!(
            snapshot
                .material_slots(f.ids.generate(), 4)
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::InvalidTarget
        );
        // A failed smaller-budget read never truncates or changes a subsequent complete result.
        assert_eq!(snapshot.material_slots(entity, 4).unwrap(), rows);
    });
}

#[test]
fn malformed_semantic_material_actions_and_forged_component_references_have_no_write_path() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.migrate();
        let SceneMaterialTarget::Renderer {
            entity,
            component,
            model,
            slot,
        } = f.direct.clone()
        else {
            unreachable!()
        };
        for scenario in [
            "missing-mode",
            "mode",
            "slot-type",
            "slot-empty",
            "model-id",
            "extra-definition",
            "none-material",
            "inherit-pin",
            "missing-material",
            "invalid-pin",
            "owner",
            "document",
            "unknown-parameter",
        ] {
            let mut target = component_ref(f.scene, entity, component);
            let mut arguments: BTreeMap<_, _> = [
                (
                    name("scene.binding_mode"),
                    SemanticValue::Text("none".into()),
                ),
                (name("scene.model"), SemanticValue::Text(model.to_string())),
                (
                    name("scene.slot"),
                    SemanticValue::Text(slot.as_str().to_owned()),
                ),
            ]
            .into();
            match scenario {
                "missing-mode" => {
                    arguments.remove(&name("scene.binding_mode"));
                }
                "mode" => {
                    arguments.insert(
                        name("scene.binding_mode"),
                        SemanticValue::Text("guess".into()),
                    );
                }
                "slot-type" => {
                    arguments.insert(name("scene.slot"), SemanticValue::Integer(0));
                }
                "slot-empty" => {
                    arguments.insert(name("scene.slot"), SemanticValue::Text(String::new()));
                }
                "model-id" => {
                    arguments.insert(
                        name("scene.model"),
                        SemanticValue::Text("not-an-asset".into()),
                    );
                }
                "extra-definition" => {
                    arguments.insert(
                        name("scene.prefab"),
                        SemanticValue::Text(f.prefab.to_string()),
                    );
                }
                "none-material" => {
                    arguments.insert(
                        name("scene.material"),
                        SemanticValue::Text(f.replacement.to_string()),
                    );
                }
                "inherit-pin" => {
                    arguments.insert(
                        name("scene.binding_mode"),
                        SemanticValue::Text("inherit".into()),
                    );
                    arguments.insert(
                        name("scene.material_revision"),
                        SemanticValue::Text(f.pin().revision.unwrap().to_string()),
                    );
                }
                "missing-material" => {
                    arguments.insert(
                        name("scene.binding_mode"),
                        SemanticValue::Text("material".into()),
                    );
                }
                "invalid-pin" => {
                    arguments.insert(
                        name("scene.binding_mode"),
                        SemanticValue::Text("material".into()),
                    );
                    arguments.insert(
                        name("scene.material"),
                        SemanticValue::Text(f.replacement.to_string()),
                    );
                    arguments.insert(
                        name("scene.material_revision"),
                        SemanticValue::Text("not-a-revision".into()),
                    );
                }
                "owner" => target = component_ref(f.scene, f.instances[0].entity(), component),
                "document" => target = component_ref(f.prefab, entity, component),
                _ => {
                    arguments.insert(name("scene.guess_slot_index"), SemanticValue::Integer(0));
                }
            }
            let before = f.state();
            let result = f
                .session
                .execute_command(
                    ProjectCommand::ApplySemanticAction {
                        asset: f.scene,
                        request: SemanticActionRequest {
                            request_id: f.ids.generate(),
                            target,
                            operation: name("scene.material_binding_set"),
                            arguments,
                            expected_revision: Some(
                                author(&f.session, f.scene).await.document.revision,
                            ),
                            dry_run: false,
                        },
                    },
                    "Malformed binding action",
                )
                .unwrap();
            assert_eq!(
                result.status,
                ProjectCommandStatus::Rejected,
                "{scenario}: {result:?}"
            );
            assert_eq!(f.state(), before, "{scenario}");
        }
    });
}
