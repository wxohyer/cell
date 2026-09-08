#[cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
#[cfg(not(target_arch = "wasm32"))]
use cell_project::ProjectCommandStatus;
#[cfg(not(target_arch = "wasm32"))]
use cell_project::{DesktopProjectSession, ProjectCommand};
#[cfg(not(target_arch = "wasm32"))]
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRequestId, SemanticValue};
#[cfg(not(target_arch = "wasm32"))]
use db::AssetKind;
use eui::TreeViewState;
use eui_components::{ProjectExplorerAction, ProjectExplorerModel};
pub use eui_project::ProjectExplorerOutcome as ProjectControllerOutcome;
use eui_project::{ProjectExplorerHarness, outcome};
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;
use std::sync::Arc;
pub struct ProjectController {
    explorer: ProjectExplorerHarness,
    #[cfg(not(target_arch = "wasm32"))]
    semantic_ids: SystemIdGenerator,
}
impl ProjectController {
    pub fn new() -> Self {
        Self {
            explorer: ProjectExplorerHarness::new(
                env!("CARGO_PKG_NAME"),
                vec![
                    Arc::new(scene_editor::SceneProjectAdapter::new()),
                    Arc::new(scene_editor::PrefabProjectAdapter::new()),
                    Arc::new(scene_editor::ThreeDResourceAdapter::new()),
                    Arc::new(scene_editor::ImportRecordAdapter::new()),
                ],
            ),
            #[cfg(not(target_arch = "wasm32"))]
            semantic_ids: SystemIdGenerator,
        }
    }
    pub fn model(&self) -> &ProjectExplorerModel {
        self.explorer.model()
    }
    pub fn restored_tree_state(&self) -> Option<TreeViewState> {
        self.explorer.restored_tree_state()
    }
    pub fn save_tree_state(&self, state: &TreeViewState) -> Result<(), String> {
        self.explorer.save_tree_state(state)
    }
    pub fn handle(&mut self, action: ProjectExplorerAction) -> ProjectControllerOutcome {
        self.explorer.handle(action)
    }
    pub fn scene_status(&self) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some((session, asset)) = self.scene_asset() else {
                return "项目中没有 Scene 资源".into();
            };
            let copy = match session.read_domain_document(asset) {
                Ok(copy) => copy,
                Err(error) => return error.to_string(),
            };
            scene_editor::SceneProjectAdapter::new()
                .decode(&copy.bytes)
                .map(|scene| {
                    let prefabs = scene
                        .entities
                        .values()
                        .filter(|entity| entity.prefab_source.is_some())
                        .count();
                    format!(
                        "Revision {} · {} 实体 · {} 组件 · {} Prefab 实例 · {}",
                        copy.revision,
                        scene.entities.len(),
                        scene.components.len(),
                        prefabs,
                        if copy.dirty { "未保存" } else { "已保存" }
                    )
                })
                .unwrap_or_else(|error| error.to_string())
        }
        #[cfg(target_arch = "wasm32")]
        "Web Scene 写会话尚未打开".into()
    }

    pub fn execute_scene_demo(&mut self, _command: &str) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.execute_scene_demo_desktop(_command)
        }
        #[cfg(target_arch = "wasm32")]
        outcome("Web Scene 写会话尚未打开")
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn execute_scene_demo_desktop(&mut self, command: &str) -> ProjectControllerOutcome {
        let Some((session, asset)) = self.scene_asset() else {
            return outcome("项目中没有 Scene 资源");
        };
        let adapter = scene_editor::SceneProjectAdapter::new();
        let copy = match session.read_domain_document(asset) {
            Ok(copy) => Some(copy),
            Err(error) => return outcome(error.to_string()),
        };
        let revision = copy.as_ref().map_or(0, |copy| copy.revision);
        let scene = match copy
            .as_ref()
            .map(|copy| adapter.decode(&copy.bytes))
            .transpose()
        {
            Ok(scene) => scene,
            Err(error) => return outcome(error.to_string()),
        };
        let (project_command, merge_key) = match command {
            "scene-create-entity" => (
                self.scene_semantic_command(
                    asset,
                    revision,
                    scene_editor::scene_root_ref(asset),
                    "scene.entity_create",
                    BTreeMap::from([(
                        semantic_name("scene.name"),
                        SemanticValue::Text("GameObject".into()),
                    )]),
                ),
                None,
            ),
            "scene-transform" => {
                let Some(entity) = scene.as_ref().and_then(|scene| scene.roots.last()).copied()
                else {
                    return outcome("请先创建 Scene 实体");
                };
                let x = scene
                    .as_ref()
                    .and_then(|scene| scene.transform(entity))
                    .map_or(1.0, |transform| transform.translation[0] + 1.0);
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::entity_ref(asset, entity),
                        "scene.transform_set",
                        scene_transform_arguments(x),
                    ),
                    Some(format!("scene.transform:{entity}")),
                )
            }
            "scene-instantiate-prefab" => {
                let Some(prefab) = session
                    .current_catalog()
                    .assets
                    .values()
                    .find(|asset| asset.kind == AssetKind::Prefab)
                    .map(|asset| asset.id)
                else {
                    return outcome("项目中没有 Prefab 资源");
                };
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::scene_root_ref(asset),
                        "scene.prefab_instantiate",
                        BTreeMap::from([
                            (
                                semantic_name("scene.prefab"),
                                SemanticValue::Text(prefab.to_string()),
                            ),
                            (
                                semantic_name("scene.name"),
                                SemanticValue::Text("Prefab Instance".into()),
                            ),
                        ]),
                    ),
                    None,
                )
            }
            "scene-add-renderer" => {
                let Some(entity) = scene.as_ref().and_then(|scene| scene.roots.last()).copied()
                else {
                    return outcome("请先创建 Scene 实体");
                };
                let catalog = session.current_catalog();
                let model = catalog
                    .assets
                    .values()
                    .find(|asset| asset.kind == AssetKind::Model)
                    .map(|asset| asset.id);
                let material = catalog
                    .assets
                    .values()
                    .find(|asset| asset.kind == AssetKind::Material)
                    .map(|asset| asset.id);
                let (Some(model), Some(material)) = (model, material) else {
                    return outcome("项目中需要 Model 与 Material 资源");
                };
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::entity_ref(asset, entity),
                        "scene.component_add",
                        BTreeMap::from([
                            (
                                semantic_name("scene.component_kind"),
                                SemanticValue::Text("skinned_mesh_renderer".into()),
                            ),
                            (
                                semantic_name("scene.model"),
                                SemanticValue::Text(model.to_string()),
                            ),
                            (
                                semantic_name("scene.materials"),
                                SemanticValue::List(vec![SemanticValue::Text(
                                    material.to_string(),
                                )]),
                            ),
                        ]),
                    ),
                    None,
                )
            }
            "scene-delete-entity" => {
                let Some(entity) = scene.as_ref().and_then(|scene| scene.roots.last()).copied()
                else {
                    return outcome("没有可删除的 Scene 实体");
                };
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::entity_ref(asset, entity),
                        "scene.entity_delete",
                        BTreeMap::new(),
                    ),
                    None,
                )
            }
            "scene-save" => (
                ProjectCommand::CommitWorkingCopy {
                    asset,
                    message: "Save Scene".into(),
                },
                None,
            ),
            _ => return outcome(format!("未知 Scene 命令 {command}")),
        };
        self.execute_scene_project(project_command, command, merge_key)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn scene_semantic_command(
        &mut self,
        asset: db::AssetId,
        revision: u64,
        target: cell_semantics::SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: self.semantic_ids.generate::<SemanticRequestId>(),
                target,
                operation: semantic_name(operation),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn execute_scene_project(
        &mut self,
        command: ProjectCommand,
        label: &str,
        merge_key: Option<String>,
    ) -> ProjectControllerOutcome {
        let Some(session) = self.explorer.session.clone() else {
            return outcome("未打开可写项目");
        };
        let result = match session.execute_command_with_merge(command, label, merge_key) {
            Ok(result) => result,
            Err(error) => return outcome(error.to_string()),
        };
        if result.status == ProjectCommandStatus::Applied {
            self.explorer.refresh();
            ProjectControllerOutcome {
                status: format!("{label} · Revision {}", result.revision.value()),
                model_changed: true,
                ..ProjectControllerOutcome::default()
            }
        } else {
            outcome(
                result
                    .diagnostics
                    .first()
                    .map_or_else(|| format!("{label}失败"), |value| value.message.clone()),
            )
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn scene_asset(&self) -> Option<(Arc<DesktopProjectSession>, db::AssetId)> {
        let session = self.explorer.session.clone()?;
        let asset = session
            .current_catalog()
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Scene)?
            .id;
        Some((session, asset))
    }
}
impl Default for ProjectController {
    fn default() -> Self {
        Self::new()
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn semantic_name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Scene semantic name is valid")
}

#[cfg(not(target_arch = "wasm32"))]
fn scene_transform_arguments(x: f64) -> BTreeMap<SemanticName, SemanticValue> {
    BTreeMap::from([
        (
            semantic_name("scene.translation_x"),
            SemanticValue::Number(x),
        ),
        (
            semantic_name("scene.translation_y"),
            SemanticValue::Number(0.0),
        ),
        (
            semantic_name("scene.translation_z"),
            SemanticValue::Number(0.0),
        ),
        (
            semantic_name("scene.rotation_x"),
            SemanticValue::Number(0.0),
        ),
        (
            semantic_name("scene.rotation_y"),
            SemanticValue::Number(0.0),
        ),
        (
            semantic_name("scene.rotation_z"),
            SemanticValue::Number(0.0),
        ),
        (
            semantic_name("scene.rotation_w"),
            SemanticValue::Number(1.0),
        ),
        (semantic_name("scene.scale_x"), SemanticValue::Number(1.0)),
        (semantic_name("scene.scale_y"), SemanticValue::Number(1.0)),
        (semantic_name("scene.scale_z"), SemanticValue::Number(1.0)),
    ])
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn test_controller(saved: Option<&[u8]>) -> (std::path::PathBuf, ProjectController) {
    use cell_id::SequenceIdGenerator;
    use cell_project::ProjectAccessMode;
    use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
    use db::{AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
    let root = std::env::temp_dir().join(format!(
        "cell-arena-test-{}.cell",
        SystemIdGenerator.generate::<db::ProjectId>()
    ));
    let mut ids = SequenceIdGenerator::default();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(ids.generate(), "Arena Test"))
            .unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let mut repository = pollster::block_on(ResourceRepository::create(
        storage,
        SequenceIdGenerator::default(),
        "Arena Test",
    ))
    .unwrap();
    let asset = pollster::block_on(repository.create_asset(
        AssetKind::Scene,
        AssetPath::new("Main.document").unwrap(),
        "Main",
    ))
    .unwrap();
    if let Some(bytes) = saved {
        pollster::block_on(repository.commit_revision(
            asset,
            bytes,
            ids.generate(),
            "Saved fixture",
            &OperationContext::default(),
        ))
        .unwrap();
    }
    let session = Arc::new(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable,
        ))
        .unwrap(),
    );
    session
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    (
        root,
        ProjectController {
            explorer: ProjectExplorerHarness::from_session(session, None),
            semantic_ids: SystemIdGenerator,
        },
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn saved_only_document_reopens_and_supports_follow_up_edits() {
    let (source_root, mut source) = test_controller(None);
    assert!(
        source
            .execute_scene_demo("scene-create-entity")
            .model_changed
    );
    assert!(
        source
            .execute_scene_demo("scene-create-entity")
            .model_changed
    );
    let bytes = {
        let (session, asset) = source.scene_asset().unwrap();
        session.working_copy(asset).unwrap().bytes
    };
    let (root, mut controller) = test_controller(Some(&bytes));
    let (session, asset) = controller.scene_asset().unwrap();
    assert!(session.working_copy(asset).is_none());
    let revision = session.revision();
    let status = controller.scene_status();
    assert!(status.contains("2 实体"), "{status}");
    assert!(status.contains("已保存"), "{status}");
    assert_eq!(session.revision(), revision);
    assert!(
        session.working_copy(asset).is_none(),
        "summary must not create a draft"
    );
    drop(session);
    drop(controller);

    // A managed reader can inspect saved bytes without obtaining a writer lease or making a draft.
    let reader = DesktopProjectSession::open(&root, cell_project::ProjectAccessMode::ReadOnly);
    let reader = pollster::block_on(reader).unwrap();
    reader
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    assert_eq!(reader.read_domain_document(asset).unwrap().bytes, bytes);
    assert!(reader.working_copy(asset).is_none());
    assert_eq!(reader.revision(), revision);
    drop(reader);

    let session = Arc::new(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            cell_project::ProjectAccessMode::Writable,
        ))
        .unwrap(),
    );
    session
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    controller = ProjectController {
        explorer: ProjectExplorerHarness::from_session(session.clone(), None),
        semantic_ids: SystemIdGenerator,
    };
    let result = controller.execute_scene_demo("scene-transform");
    assert!(result.model_changed, "{}", result.status);
    let draft = session.read_domain_document(asset).unwrap();
    assert!(draft.dirty);
    assert_eq!(draft.revision, 1);
    assert_ne!(draft.bytes, bytes);
    assert!(controller.scene_status().contains("2 实体"));
    assert!(controller.scene_status().contains("未保存"));
    assert!(controller.handle(ProjectExplorerAction::Undo).model_changed);
    assert_eq!(session.read_domain_document(asset).unwrap().bytes, bytes);
    assert!(session.working_copy(asset).is_none());
    drop(session);
    drop(controller);
    drop(source);
    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(source_root).unwrap();
}
