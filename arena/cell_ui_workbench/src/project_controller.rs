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
                vec![Arc::new(ui_editor::UiProjectAdapter::new())],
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
    pub fn ui_document_status(&self) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some((session, asset)) = self.ui_asset() else {
                return "项目中没有 UI 资源".into();
            };
            let copy = match session.read_domain_document(asset) {
                Ok(copy) => copy,
                Err(error) => return error.to_string(),
            };
            ui_editor::UiProjectAdapter::new()
                .decode(&copy.bytes)
                .map(|document| {
                    format!(
                        "Revision {} · {} 控件 · {}",
                        copy.revision,
                        document.nodes.len(),
                        if copy.dirty { "未保存" } else { "已保存" }
                    )
                })
                .unwrap_or_else(|error| error.to_string())
        }
        #[cfg(target_arch = "wasm32")]
        "Web UI 写会话尚未打开".into()
    }

    pub fn execute_ui_demo(&mut self, _command: &str) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.execute_ui_demo_desktop(_command)
        }
        #[cfg(target_arch = "wasm32")]
        outcome("Web UI 写会话尚未打开")
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn execute_ui_demo_desktop(&mut self, command: &str) -> ProjectControllerOutcome {
        let Some((session, asset)) = self.ui_asset() else {
            return outcome("项目中没有 UI 资源");
        };
        let adapter = ui_editor::UiProjectAdapter::new();
        let copy = match session.read_domain_document(asset) {
            Ok(copy) => Some(copy),
            Err(error) => return outcome(error.to_string()),
        };
        let revision = copy.as_ref().map_or(0, |copy| copy.revision);
        let document = match copy
            .as_ref()
            .map(|copy| adapter.decode(&copy.bytes))
            .transpose()
        {
            Ok(document) => document,
            Err(error) => return outcome(error.to_string()),
        };
        let project_command = match command {
            "ui-add-widget" => {
                let (parent, kind, name_value) = if let Some(document) = &document {
                    if let Some(container) = document
                        .nodes
                        .values()
                        .find(|node| node.kind == ui_editor::WidgetKind::VBox)
                    {
                        (container.id, "button", "action")
                    } else {
                        (document.root, "vbox", "content")
                    }
                } else {
                    (
                        ui_editor::UiProjectAdapter::initial_root(asset),
                        "vbox",
                        "content",
                    )
                };
                self.ui_semantic_command(
                    asset,
                    revision,
                    parent,
                    "ui.widget_create",
                    BTreeMap::from([
                        (
                            semantic_name("ui.widget_kind"),
                            SemanticValue::Text(kind.into()),
                        ),
                        (
                            semantic_name("ui.name"),
                            SemanticValue::Text(name_value.into()),
                        ),
                    ]),
                )
            }
            "ui-set-property" => {
                let Some(node) = document.as_ref().and_then(|value| {
                    value
                        .nodes
                        .values()
                        .filter(|node| node.id != value.root)
                        .next_back()
                }) else {
                    return outcome("请先添加 UI 控件");
                };
                self.ui_semantic_command(
                    asset,
                    revision,
                    node.id,
                    "ui.property_set",
                    BTreeMap::from([
                        (
                            semantic_name("ui.property_name"),
                            SemanticValue::Text("text".into()),
                        ),
                        (
                            semantic_name("ui.property_value"),
                            SemanticValue::Text("由 ProjectSession 更新".into()),
                        ),
                    ]),
                )
            }
            "ui-reparent" => {
                let Some(document) = document.as_ref() else {
                    return outcome("请先添加 UI 控件");
                };
                let Some(node) = document
                    .nodes
                    .values()
                    .filter(|node| node.id != document.root)
                    .next_back()
                else {
                    return outcome("请先添加 UI 控件");
                };
                self.ui_semantic_command(
                    asset,
                    revision,
                    node.id,
                    "ui.widget_reparent",
                    BTreeMap::from([
                        (
                            semantic_name("ui.parent"),
                            SemanticValue::Reference(Box::new(ui_reference(asset, document.root))),
                        ),
                        (semantic_name("ui.index"), SemanticValue::Integer(0)),
                    ]),
                )
            }
            "ui-delete-widget" => {
                let Some(document) = document.as_ref() else {
                    return outcome("请先添加 UI 控件");
                };
                let Some(node) = document
                    .nodes
                    .values()
                    .filter(|node| node.id != document.root)
                    .next_back()
                else {
                    return outcome("没有可删除的 UI 控件");
                };
                self.ui_semantic_command(
                    asset,
                    revision,
                    node.id,
                    "ui.widget_delete",
                    BTreeMap::new(),
                )
            }
            "ui-save" => ProjectCommand::CommitWorkingCopy {
                asset,
                message: "Save UI Document".into(),
            },
            _ => return outcome(format!("未知 UI 命令 {command}")),
        };
        self.explorer.execute(project_command, command, false)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ui_semantic_command(
        &mut self,
        asset: db::AssetId,
        revision: u64,
        target: ui_editor::NodeId,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: self.semantic_ids.generate::<SemanticRequestId>(),
                target: ui_reference(asset, target),
                operation: semantic_name(operation),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ui_asset(&self) -> Option<(Arc<DesktopProjectSession>, db::AssetId)> {
        let session = self.explorer.session.clone()?;
        let asset = session
            .current_catalog()
            .assets
            .values()
            .find(|asset| matches!(&asset.kind, AssetKind::Custom(value) if value == "ui"))?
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
    SemanticName::new(value).expect("built-in UI semantic name is valid")
}

#[cfg(not(target_arch = "wasm32"))]
fn ui_reference(asset: db::AssetId, node: ui_editor::NodeId) -> SemanticRef {
    SemanticRef::document_path(
        semantic_name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{node}")).expect("built-in UI semantic path is valid"),
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::{DesktopFsStorage, StorageScheme};
    use db::{AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};

    use super::*;
    use cell_project::{ProjectAccessMode, ProjectEntryRef};
    use eui_project::entry_key;

    #[test]
    fn explorer_actions_commit_through_session_and_refresh_from_new_snapshot() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Controller.cell");
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Controller")).unwrap();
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
            "Controller",
        ))
        .unwrap();
        pollster::block_on(repository.create_asset(
            AssetKind::Custom("ui".into()),
            AssetPath::new("UI/Main.eui").unwrap(),
            "Main",
        ))
        .unwrap();
        let session = Arc::new(
            pollster::block_on(DesktopProjectSession::open(
                &root,
                ProjectAccessMode::Writable,
            ))
            .unwrap(),
        );
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let root_key = entry_key(&ProjectEntryRef::Project { id: project });
        let mut controller = ProjectController {
            explorer: ProjectExplorerHarness::from_session(session, None),
            semantic_ids: SystemIdGenerator,
        };

        let initial_generation = controller.explorer.model.generation;
        let created = controller.handle(ProjectExplorerAction::CreateFolder {
            parent_key: root_key,
        });
        assert!(created.model_changed);
        assert_eq!(controller.explorer.model.generation, initial_generation + 1);
        let folder = controller
            .explorer
            .model
            .items
            .iter()
            .find(|item| item.label == "New Folder")
            .unwrap()
            .key
            .clone();
        controller.handle(ProjectExplorerAction::CreateAsset { parent_key: folder });
        let asset = controller
            .explorer
            .model
            .items
            .iter()
            .find(|item| item.label == "New Document.document")
            .unwrap()
            .key
            .clone();
        let renamed = controller.handle(ProjectExplorerAction::CommitRename {
            key: asset.clone(),
            name: "Renamed.document".into(),
        });
        assert!(renamed.finish_rename);
        assert!(
            controller
                .explorer
                .model
                .items
                .iter()
                .any(|item| item.label == "Renamed.document")
        );
        let impact =
            controller.handle(ProjectExplorerAction::DeleteImpactRequested { key: asset.clone() });
        assert!(!impact.model_changed);
        controller.handle(ProjectExplorerAction::DeleteConfirmed { key: asset.clone() });
        assert!(
            !controller
                .explorer
                .model
                .items
                .iter()
                .any(|item| item.key == asset)
        );
        controller.handle(ProjectExplorerAction::Undo);
        assert!(
            controller
                .explorer
                .model
                .items
                .iter()
                .any(|item| item.key == asset)
        );
        controller.handle(ProjectExplorerAction::Redo);
        assert!(
            !controller
                .explorer
                .model
                .items
                .iter()
                .any(|item| item.key == asset)
        );

        assert!(controller.execute_ui_demo("ui-add-widget").model_changed);
        assert!(controller.execute_ui_demo("ui-add-widget").model_changed);
        assert!(controller.execute_ui_demo("ui-set-property").model_changed);
        assert!(controller.execute_ui_demo("ui-reparent").model_changed);
        assert!(controller.execute_ui_demo("ui-save").model_changed);
        assert!(controller.ui_document_status().contains("已保存"));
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
        AssetKind::Custom("ui".into()),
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
        .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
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
    assert!(source.execute_ui_demo("ui-add-widget").model_changed);
    assert!(source.execute_ui_demo("ui-add-widget").model_changed);
    let bytes = {
        let (session, asset) = source.ui_asset().unwrap();
        session.working_copy(asset).unwrap().bytes
    };
    let (root, mut controller) = test_controller(Some(&bytes));
    let (session, asset) = controller.ui_asset().unwrap();
    assert!(session.working_copy(asset).is_none());
    let revision = session.revision();
    let status = controller.ui_document_status();
    assert!(status.contains("3 控件"), "{status}");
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
        .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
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
        .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
        .unwrap();
    controller = ProjectController {
        explorer: ProjectExplorerHarness::from_session(session.clone(), None),
        semantic_ids: SystemIdGenerator,
    };
    let result = controller.execute_ui_demo("ui-set-property");
    assert!(result.model_changed, "{}", result.status);
    let draft = session.read_domain_document(asset).unwrap();
    assert!(draft.dirty);
    assert_eq!(draft.revision, 1);
    assert_ne!(draft.bytes, bytes);
    assert!(controller.ui_document_status().contains("3 控件"));
    assert!(controller.ui_document_status().contains("未保存"));
    assert!(controller.handle(ProjectExplorerAction::Undo).model_changed);
    assert_eq!(session.read_domain_document(asset).unwrap().bytes, bytes);
    assert!(session.working_copy(asset).is_none());
    drop(session);
    drop(controller);
    drop(source);
    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(source_root).unwrap();
}
