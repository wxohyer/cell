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
                vec![Arc::new(editor::BlueprintProjectAdapter::new())],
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
            let Some(copy) = session.working_copy(asset) else {
                return "Blueprint 工作副本尚未创建".into();
            };
            editor::BlueprintProjectAdapter::new()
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
        let adapter = editor::BlueprintProjectAdapter::new();
        let copy = session.working_copy(asset);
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
                        .any(|node| node.template == editor::NodeTemplate::BeginPlay)
                }) {
                    "blueprint.event.begin_play"
                } else if document.as_ref().is_none_or(|value| {
                    !value
                        .nodes
                        .iter()
                        .any(|node| node.template == editor::NodeTemplate::PrintString)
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
                    .find(|node| node.template == editor::NodeTemplate::BeginPlay);
                let print = document
                    .nodes
                    .iter()
                    .find(|node| node.template == editor::NodeTemplate::PrintString);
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
