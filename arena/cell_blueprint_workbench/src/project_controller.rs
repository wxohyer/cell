#[cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
#[cfg(not(target_arch = "wasm32"))]
use cell_project::{DesktopProjectSession, ProjectCommand};
#[cfg(not(target_arch = "wasm32"))]
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticRequestId,
    SemanticValue,
};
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
                vec![Arc::new(blueprint_editor::BlueprintProjectAdapter::new())],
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
    pub fn blueprint_status(&self) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some((session, asset)) = self.blueprint_asset() else {
                return "请选择或创建 Blueprint 资源".into();
            };
            let copy = match session.read_domain_document(asset) {
                Ok(copy) => copy,
                Err(error) => return error.to_string(),
            };
            blueprint_editor::BlueprintProjectAdapter::new()
                .decode(&copy.bytes)
                .map(|document| {
                    format!(
                        "Revision {} · {} 节点 · {} 连线 · {}",
                        copy.revision,
                        document.nodes.len(),
                        document.connections.len(),
                        if copy.dirty { "未保存" } else { "已保存" }
                    )
                })
                .unwrap_or_else(|error| error.to_string())
        }
        #[cfg(target_arch = "wasm32")]
        "Web Blueprint 写会话尚未打开".into()
    }

    pub fn execute_blueprint_demo(&mut self, _command: &str) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.execute_blueprint_demo_desktop(_command)
        }
        #[cfg(target_arch = "wasm32")]
        outcome("Web Blueprint 写会话尚未打开")
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn execute_blueprint_demo_desktop(&mut self, command: &str) -> ProjectControllerOutcome {
        let Some((session, asset)) = self.blueprint_asset() else {
            return outcome("项目中没有 Blueprint 资源");
        };
        let adapter = blueprint_editor::BlueprintProjectAdapter::new();
        let copy = match session.read_domain_document(asset) {
            Ok(copy) => Some(copy),
            Err(error) => return outcome(error.to_string()),
        };
        let revision = copy.as_ref().map_or(0, |copy| copy.revision);
        let document = copy
            .as_ref()
            .map(|copy| adapter.decode(&copy.bytes))
            .transpose();
        let document = match document {
            Ok(document) => document,
            Err(error) => return outcome(error.to_string()),
        };
        let semantic = |value: &str| {
            SemanticName::new(value).expect("built-in Blueprint semantic name is valid")
        };
        let reference = |kind: &str, path: String| {
            SemanticRef::document_path(
                semantic(kind),
                asset.into_raw(),
                SemanticPath::new(path).expect("built-in Blueprint semantic path is valid"),
            )
        };
        let project_command = match command {
            "blueprint-add-node" => {
                let template = if document.as_ref().is_none_or(|value| {
                    !value
                        .nodes
                        .iter()
                        .any(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
                }) {
                    "blueprint.event.begin_play"
                } else if document.as_ref().is_none_or(|value| {
                    !value
                        .nodes
                        .iter()
                        .any(|node| node.template == blueprint_editor::NodeTemplate::PrintString)
                }) {
                    "blueprint.output.print_string"
                } else {
                    "blueprint.flow.branch"
                };
                let index = document.as_ref().map_or(0, |value| value.nodes.len()) as f64;
                self.semantic_command(
                    asset,
                    revision,
                    reference("blueprint.graph", "graph/main".into()),
                    "blueprint.node_create",
                    BTreeMap::from([
                        (
                            semantic("blueprint.node_kind"),
                            SemanticValue::Text(template.into()),
                        ),
                        (
                            semantic("blueprint.position_x"),
                            SemanticValue::Number(80.0 + index * 220.0),
                        ),
                        (
                            semantic("blueprint.position_y"),
                            SemanticValue::Number(140.0 + index * 30.0),
                        ),
                    ]),
                )
            }
            "blueprint-move-node" => {
                let Some(node) = document.as_ref().and_then(|value| value.nodes.last()) else {
                    return outcome("没有可移动的 Blueprint 节点");
                };
                self.semantic_command(
                    asset,
                    revision,
                    reference("blueprint.node", format!("graph/main/node/{}", node.id)),
                    "blueprint.node_move",
                    BTreeMap::from([
                        (
                            semantic("blueprint.position_x"),
                            SemanticValue::Number(f64::from(node.position.x + 40.0)),
                        ),
                        (
                            semantic("blueprint.position_y"),
                            SemanticValue::Number(f64::from(node.position.y + 20.0)),
                        ),
                    ]),
                )
            }
            "blueprint-connect" => {
                let Some(document) = document.as_ref() else {
                    return outcome("请先添加 BeginPlay 和 Print String");
                };
                let begin = document
                    .nodes
                    .iter()
                    .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay);
                let print = document
                    .nodes
                    .iter()
                    .find(|node| node.template == blueprint_editor::NodeTemplate::PrintString);
                let (Some(begin), Some(print)) = (begin, print) else {
                    return outcome("请先添加 BeginPlay 和 Print String");
                };
                self.semantic_command(
                    asset,
                    revision,
                    reference(
                        "blueprint.pin",
                        format!(
                            "graph/main/node/{}/pin/{}",
                            begin.id,
                            begin.pin_id(0).expect("Begin Play output")
                        ),
                    ),
                    "blueprint.pin_connect",
                    BTreeMap::from([(
                        semantic("blueprint.target_pin"),
                        SemanticValue::Reference(Box::new(reference(
                            "blueprint.pin",
                            format!(
                                "graph/main/node/{}/pin/{}",
                                print.id,
                                print.pin_id(0).expect("Print execution input")
                            ),
                        ))),
                    )]),
                )
            }
            "blueprint-delete-node" => {
                let Some(node) = document.as_ref().and_then(|value| value.nodes.last()) else {
                    return outcome("没有可删除的 Blueprint 节点");
                };
                self.semantic_command(
                    asset,
                    revision,
                    reference("blueprint.node", format!("graph/main/node/{}", node.id)),
                    "blueprint.node_delete",
                    BTreeMap::new(),
                )
            }
            "blueprint-save" => ProjectCommand::CommitWorkingCopy {
                asset,
                message: "Save Blueprint".into(),
            },
            _ => return outcome(format!("未知 Blueprint 命令 {command}")),
        };
        self.explorer.execute(project_command, command, false)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn semantic_command(
        &mut self,
        asset: db::AssetId,
        revision: u64,
        target: SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: self.semantic_ids.generate::<SemanticRequestId>(),
                target,
                operation: SemanticName::new(operation)
                    .expect("built-in Blueprint operation is valid"),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn blueprint_asset(&self) -> Option<(Arc<DesktopProjectSession>, db::AssetId)> {
        let session = self.explorer.session.clone()?;
        let asset = session
            .current_catalog()
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Blueprint)?
            .id;
        Some((session, asset))
    }
}
impl Default for ProjectController {
    fn default() -> Self {
        Self::new()
    }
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
        AssetKind::Blueprint,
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
        .register_domain_adapter(Arc::new(blueprint_editor::BlueprintProjectAdapter::new()))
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
            .execute_blueprint_demo("blueprint-add-node")
            .model_changed
    );
    assert!(
        source
            .execute_blueprint_demo("blueprint-add-node")
            .model_changed
    );
    let bytes = {
        let (session, asset) = source.blueprint_asset().unwrap();
        session.working_copy(asset).unwrap().bytes
    };
    let (root, mut controller) = test_controller(Some(&bytes));
    let (session, asset) = controller.blueprint_asset().unwrap();
    assert!(session.working_copy(asset).is_none());
    let revision = session.revision();
    let status = controller.blueprint_status();
    assert!(status.contains("2 节点"), "{status}");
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
        .register_domain_adapter(Arc::new(blueprint_editor::BlueprintProjectAdapter::new()))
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
        .register_domain_adapter(Arc::new(blueprint_editor::BlueprintProjectAdapter::new()))
        .unwrap();
    controller = ProjectController {
        explorer: ProjectExplorerHarness::from_session(session.clone(), None),
        semantic_ids: SystemIdGenerator,
    };
    let result = controller.execute_blueprint_demo("blueprint-move-node");
    assert!(result.model_changed, "{}", result.status);
    let draft = session.read_domain_document(asset).unwrap();
    assert!(draft.dirty);
    assert_eq!(draft.revision, 1);
    assert_ne!(draft.bytes, bytes);
    assert!(controller.blueprint_status().contains("2 节点"));
    assert!(controller.blueprint_status().contains("未保存"));
    assert!(controller.handle(ProjectExplorerAction::Undo).model_changed);
    assert_eq!(session.read_domain_document(asset).unwrap().bytes, bytes);
    assert!(session.working_copy(asset).is_none());
    drop(session);
    drop(controller);
    drop(source);
    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(source_root).unwrap();
}
