#[path = "ui/basic_edit.rs"]
mod basic_edit;
#[path = "ui/blueprint.rs"]
mod blueprint;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/blueprint_pan_perf.rs"]
mod blueprint_pan_perf;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_pan_visual;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/blueprint_tests.rs"]
mod blueprint_tests;
#[path = "ui/hierarchy.rs"]
mod hierarchy;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/hierarchy_tests.rs"]
mod hierarchy_tests;
#[path = "ui/scene_run.rs"]
mod scene_run;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/visual_regression.rs"]
mod visual_regression;
use std::collections::BTreeMap;

use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, FontAtlas, ThemeDefinition, UiActionKind,
    UiActionValue, UiFrame, UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
#[cfg(target_arch = "wasm32")]
use eui::{ListItem, ListItemId, ListView, Modal, TextInput};
use eui_components::{
    ActivityBar, ProjectBrowser, ProjectBrowserAction, ProjectBrowserEntryRef,
    ProjectExplorerAction, Workbench, WorkbenchRegion, WorkbenchStylePatch,
    register_declarative_factories,
};
use eui_winit::{
    EuiApplication, FrameOutput, NativeMenuGroup, NativeMenuItem, PlatformCapabilities,
    WindowChromeHitTest,
};
use input::{InputConfig, InputFrame};
use math::Vec2;

#[cfg(target_arch = "wasm32")]
use crate::command::ProjectSelection;
use crate::command::{
    CellEditorCommand, CellEditorCommandContext, CellEditorCommandExecution,
    CellEditorCommandRegistry, ProjectSelectionPurpose,
};
use crate::editor_registry::EditorKind;
use crate::project_controller::{ProjectController, ProjectControllerOutcome};
#[cfg(not(target_arch = "wasm32"))]
use crate::project_picker::{PlatformProjectPicker, ProjectPicker, ProjectSelectionResult};

pub const APPLICATION_NAME: &str = "Cell Editor";
const LAYOUT_XML: &str = include_str!("../ui/cell_editor.eui.xml");
const LAYOUT_CSS: &str = include_str!("../ui/cell_editor.eui.css");

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct CellEditorIds {
    application_layers: WidgetId,
    effect_binding_modal: WidgetId,
    workbench: WidgetId,
    activity_bar: WidgetId,
    primary_side_bar: WidgetId,
    secondary_side_bar: WidgetId,
    panel: WidgetId,
    project_browser: WidgetId,
    editor_focus_target: WidgetId,
    title_menu: WidgetId,
    project_modal: WidgetId,
    project_name_input: WidgetId,
    project_list: WidgetId,
    project_dialog_cancel: WidgetId,
    project_dialog_confirm: WidgetId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum InspectorOwner {
    Editor,
    ProjectBrowser,
    Project(ProjectBrowserEntryRef),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProjectBrowserShortcut {
    Rename,
    Duplicate,
    Delete,
}

#[derive(Clone, Copy, Debug, Default)]
struct EditorInputState {
    delete: bool,
    rename: bool,
    duplicate: bool,
}

pub struct CellEditor {
    declarative: DeclarativeUi,
    author_views: crate::ui_author_view::UiAuthorViews,
    ui_inspector_rows: ui_editor_frontend::inspector_rows::UiInspectorRows,
    blueprint_views: crate::blueprint_surface::BlueprintViews,
    blueprint_inspector_rows: blueprint_editor_frontend::inspector_rows::BlueprintInspectorRows,
    hierarchy_views: crate::hierarchy_views::HierarchyViews,
    hierarchy_sources: [Option<(db::ProjectId, db::AssetId)>; 3],
    blueprint_palette: crate::blueprint_palette::BlueprintPalette,
    blueprint_run: crate::blueprint_runtime::BlueprintRunState,
    blueprint_view_key: Option<(db::ProjectId, db::AssetId)>,
    author_view_key: Option<(db::ProjectId, db::AssetId, u64)>,
    ids: CellEditorIds,
    platform: PlatformCapabilities,
    project_controller: ProjectController,
    scene_ui: crate::scene_ui::SceneUi,
    scene_run: scene_run::SceneRunUi,
    editor_documents: crate::editor_documents::EditorDocuments,
    structure_editor: Option<crate::editor_registry::EditorKind>,
    presented_document: Option<(
        db::ProjectId,
        db::AssetId,
        crate::editor_registry::EditorKind,
    )>,
    preview_error: Option<String>,
    pending_preview_status: Option<String>,
    scene_gltf_picker: crate::scene_file_picker::GltfPicker,
    package_picker: crate::resource_package_picker::ResourcePackagePicker,
    effect_picker: crate::effect_file_picker::EffectPicker,
    scene_import_feedback_pending: bool,
    image_picker: crate::image_file_picker::ImagePicker,
    #[cfg(target_arch = "wasm32")]
    project_import_picker: crate::project_import_picker::ProjectImportPicker,
    #[cfg(target_arch = "wasm32")]
    project_import_running: bool,
    gaussian_picker: crate::image_file_picker::ImagePicker,
    asset_thumbnail_host: crate::asset_thumbnail::AssetThumbnailHost,
    completed_asset_thumbnail: Option<crate::asset_thumbnail::ThumbnailResult>,
    thumbnail_activity: crate::thumbnail_activity::ThumbnailActivity,
    scene_drop_configuration: Option<(String, math::Rect)>,
    scene_tools_project: Option<db::ProjectId>,
    #[cfg(feature = "scene-demo")]
    scene_demo_request: Option<cell_project::ProjectCreateRequest>,
    inspector_owner: InspectorOwner,
    commands: CellEditorCommandRegistry,
    basic_edits: basic_edit::BasicEditState,
    input_state: EditorInputState,
    disconnect_cursor_visible: bool,
    node_drag_cursor_visible: bool,
    #[cfg(not(target_arch = "wasm32"))]
    project_picker: Box<dyn ProjectPicker>,
    #[cfg(target_arch = "wasm32")]
    project_dialog: Option<ProjectSelectionPurpose>,
    #[cfg(target_arch = "wasm32")]
    web_project_items: Vec<(ListItemId, db::ProjectId)>,
}

impl CellEditor {
    /// Change the Workbench theme together with every mounted frontend template.
    pub fn set_theme(&mut self, theme: eui::Theme) -> Result<(), eui::DeclarativeError> {
        let mut mounted_rows = self.scene_ui.material_binding_outputs_mut();
        mounted_rows.extend(self.blueprint_inspector_rows.outputs_mut());
        mounted_rows.extend(self.ui_inspector_rows.outputs_mut());
        self.editor_documents
            .set_theme(&mut self.declarative, theme, &mut mounted_rows)
    }

    pub fn new() -> Self {
        Self::new_with_platform(PlatformCapabilities::current())
    }

    fn new_with_platform(platform: PlatformCapabilities) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        return Self::new_with_platform_and_picker(platform, Box::new(PlatformProjectPicker));
        #[cfg(target_arch = "wasm32")]
        return Self::new_with_platform_inner(platform);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn new_with_platform_and_picker(
        platform: PlatformCapabilities,
        project_picker: Box<dyn ProjectPicker>,
    ) -> Self {
        Self::new_with_platform_inner(platform, project_picker)
    }

    fn new_with_platform_inner(
        platform: PlatformCapabilities,
        #[cfg(not(target_arch = "wasm32"))] project_picker: Box<dyn ProjectPicker>,
    ) -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut factories)
            .expect("failed to register Cell Editor factories");
        let hierarchy_views = crate::hierarchy_views::HierarchyViews::new();
        hierarchy_views
            .register_factories(&mut factories)
            .expect("Hierarchy TreeView factories");
        let author_views = crate::ui_author_view::UiAuthorViews::new();
        author_views
            .register_factories(&mut factories)
            .expect("UI author view factories");
        crate::blueprint_messages::BlueprintMessages::register(&mut factories)
            .expect("Blueprint message overlay");
        let blueprint_palette = crate::blueprint_palette::BlueprintPalette::new();
        blueprint_palette
            .register_factories(&mut factories)
            .expect("Blueprint node library factory");
        let blueprint_views = crate::blueprint_surface::BlueprintViews::new();
        blueprint_views
            .register_factories(&mut factories)
            .expect("Blueprint view factories");
        let theme = ThemeDefinition::dark()
            .resolve()
            .expect("Cell Editor theme must remain valid");
        let shell_layout = if platform.kind == eui_winit::PlatformKind::Web {
            LAYOUT_XML.to_owned()
        } else {
            LAYOUT_XML
                .lines()
                .filter(|line| !line.contains("key=\"file.import-project\""))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let registry = crate::editor_registry::EditorRegistry::new();
        let mut layout = shell_layout.replace(
            "<!-- editor-inspector-templates -->",
            &registry.inspector_markup(),
        );
        for (marker, markup) in [
            (
                "<!-- scene-hierarchy-template -->",
                registry.hierarchy_markup(EditorKind::Scene),
            ),
            (
                "<!-- ui-hierarchy-template -->",
                registry.hierarchy_markup(EditorKind::Ui),
            ),
            (
                "<!-- ui-library-template -->",
                registry.library_markup(EditorKind::Ui),
            ),
            (
                "<!-- blueprint-hierarchy-template -->",
                registry.hierarchy_markup(EditorKind::Blueprint),
            ),
            (
                "<!-- blueprint-library-template -->",
                registry.library_markup(EditorKind::Blueprint),
            ),
        ] {
            assert_eq!(
                layout.matches(marker).count(),
                1,
                "missing Workbench slot: {marker}"
            );
            layout = layout.replace(marker, markup);
        }
        let styles = format!("{LAYOUT_CSS}\n{}", registry.inspector_styles());
        let mut declarative = DeclarativeUi::new_with_theme(
            &layout,
            &styles,
            &factories,
            BTreeMap::from([
                (
                    "editor.workspace-caption".into(),
                    UiValue::Text("Cell Editor · Unified Workbench".into()),
                ),
                (
                    "editor.properties-empty".into(),
                    UiValue::Text("请选择一个对象".into()),
                ),
                (
                    "editor.primary-structure".into(),
                    UiValue::Text("Scene Hierarchy · Entity / Component / Prefab".into()),
                ),
                (
                    "editor.active-status".into(),
                    UiValue::Text(
                        "Scene Editor · Hierarchy、Component、Prefab 与 Transform".into(),
                    ),
                ),
                (
                    "project.dialog-title".into(),
                    UiValue::Text("打开 Web 项目".into()),
                ),
                (
                    "project.dialog-message".into(),
                    UiValue::Text("浏览器项目由 IndexedDB 与 OPFS Provider 持久化".into()),
                ),
            ]),
            theme,
            FontAtlas::default(),
        )
        .expect("failed to build Cell Editor layout");
        let mut icons = cell_icons::IconRegistry::default();
        icons
            .register_pack(cell_icons::builtin::pack().expect("embedded Cell icon manifest"))
            .expect("validated Cell icon package");
        declarative
            .runtime_mut()
            .scene_mut()
            .set_icon_resources(eui::IconResourceContext::shared(icons));
        author_views.set_resources(
            declarative.runtime().scene().font_atlas(),
            declarative.runtime().scene().image_atlas(),
        );
        let ids = CellEditorIds::from_output(declarative.output())
            .expect("Cell Editor layout is missing required ids");
        let project_controller = ProjectController::new();
        declarative.view_model_mut().insert(
            "editor.active-status".into(),
            UiValue::Text(project_controller.active_editor_status()),
        );
        declarative.apply_bindings();
        let restored_browser_state = project_controller.restored_browser_state();
        declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(ids.project_browser, |widget| {
                let browser = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                browser
                    .set_model(project_controller.model().clone())
                    .expect("project session projection must form a valid browser model");
                if let Some(state) = &restored_browser_state {
                    browser.restore(state);
                }
            });
        let scene_ui = crate::scene_ui::SceneUi::new(declarative.output())
            .expect("Cell Editor Scene layout must have stable ids");
        let blueprint_inspector_rows =
            blueprint_editor_frontend::inspector_rows::BlueprintInspectorRows::new(
                declarative.output(),
            )
            .expect("Cell Editor Blueprint Inspector rows");
        let ui_inspector_rows =
            ui_editor_frontend::inspector_rows::UiInspectorRows::new(declarative.output())
                .expect("Cell Editor UI Inspector rows");
        let mut editor_documents = crate::editor_documents::EditorDocuments::new(
            declarative
                .output()
                .id("editor-document-grid")
                .expect("document tabs"),
        );
        editor_documents.set_effect_modal(ids.effect_binding_modal);
        let mut app = Self {
            declarative,
            author_views,
            ui_inspector_rows,
            blueprint_views,
            blueprint_inspector_rows,
            hierarchy_views,
            hierarchy_sources: [None; 3],
            blueprint_palette,
            blueprint_run: crate::blueprint_runtime::BlueprintRunState::default(),
            blueprint_view_key: None,
            author_view_key: None,
            ids,
            platform,
            project_controller,
            scene_ui,
            scene_run: Default::default(),
            editor_documents,
            structure_editor: None,
            presented_document: None,
            preview_error: None,
            pending_preview_status: None,
            scene_gltf_picker: crate::scene_file_picker::GltfPicker::default(),
            package_picker: Default::default(),
            effect_picker: Default::default(),
            scene_import_feedback_pending: false,
            image_picker: crate::image_file_picker::ImagePicker::default(),
            #[cfg(target_arch = "wasm32")]
            project_import_picker: Default::default(),
            #[cfg(target_arch = "wasm32")]
            project_import_running: false,
            gaussian_picker: crate::image_file_picker::ImagePicker::gaussian(),
            asset_thumbnail_host: crate::asset_thumbnail::AssetThumbnailHost::default(),
            completed_asset_thumbnail: None,
            thumbnail_activity: crate::thumbnail_activity::ThumbnailActivity::default(),
            scene_drop_configuration: None,
            scene_tools_project: None,
            #[cfg(feature = "scene-demo")]
            scene_demo_request: crate::scene_demo::startup_request(),
            inspector_owner: InspectorOwner::Editor,
            commands: CellEditorCommandRegistry::new(),
            basic_edits: basic_edit::BasicEditState::default(),
            input_state: EditorInputState::default(),
            disconnect_cursor_visible: false,
            node_drag_cursor_visible: false,
            #[cfg(not(target_arch = "wasm32"))]
            project_picker,
            #[cfg(target_arch = "wasm32")]
            project_dialog: None,
            #[cfg(target_arch = "wasm32")]
            web_project_items: Vec::new(),
        };
        app.with_workbench_mut(|workbench| {
            let chrome = workbench.chrome_mut();
            chrome.application_name = APPLICATION_NAME.into();
            chrome.status_left = "就绪".into();
            chrome.status_right = "Cell Editor".into();
            if platform.supports_native_menu() {
                workbench.set_title_bar_menu(None);
            }
            workbench.apply_style_patch(WorkbenchStylePatch {
                title_bar_leading_inset: Some(platform.title_bar_leading_inset()),
                ..WorkbenchStylePatch::default()
            });
            if let Some(state) = &restored_browser_state {
                workbench.set_panel_maximized(state.maximized);
            }
        });
        app.declarative.runtime_mut().scene_mut().with_widget_mut(
            app.ids.primary_side_bar,
            |widget| {
                let host = widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::SideBarHost>()
                    .unwrap();
                if let Some(palette) = host.take_page("ui-palette-view") {
                    host.merge_page_into(
                        "ui-hierarchy-view",
                        palette,
                        eui_components::SideBarViewPlacement::Bottom,
                    );
                }
            },
        );
        app.declarative.runtime_mut().scene_mut().with_widget_mut(
            app.ids.primary_side_bar,
            |widget| {
                let host = widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::SideBarHost>()
                    .unwrap();
                if let Some(library) = host.take_page("blueprint-library-view") {
                    host.merge_page_into(
                        "blueprint-hierarchy-view",
                        library,
                        eui_components::SideBarViewPlacement::Bottom,
                    );
                }
            },
        );
        app.scene_ui.hierarchy = app
            .hierarchy_views
            .tree_id(crate::hierarchy_views::HierarchyKind::Scene)
            .expect("scene tree");
        app.restore_scene_tool_state();
        app.sync_primary_structure();
        app.refresh_inspector_binding();
        app.sync_command_states();
        app.refresh_scene_ui();
        app.declarative.apply_bindings();
        app
    }

    fn with_workbench_mut(&mut self, apply: impl FnOnce(&mut Workbench)) -> bool {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.workbench, |widget| {
                let Some(workbench) = widget.as_any_mut().downcast_mut::<Workbench>() else {
                    return false;
                };
                apply(workbench);
                true
            })
            .unwrap_or(false)
    }

    fn reset_global_activity(&mut self) -> bool {
        let key = Self::hierarchy_key(
            self.structure_editor
                .unwrap_or(crate::editor_registry::EditorKind::Scene),
        );
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.activity_bar, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ActivityBar>()
                    .is_some_and(|activity| activity.set_active_key(Some(key)))
            })
            .unwrap_or(false)
    }

    fn title_bar_drag_region(&self, position: Vec2) -> bool {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .is_some_and(|workbench| workbench.is_title_bar_drag_region(position))
            })
            .unwrap_or(false)
    }

    fn browser_actions(&mut self, action: &eui::UiAction) -> Vec<ProjectBrowserAction> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.project_browser, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser")
                    .actions_from_ui(action)
            })
            .unwrap_or_default()
    }

    fn handle_browser_action(&mut self, action: ProjectBrowserAction) {
        match action {
            ProjectBrowserAction::ImportPackage { destination } => {
                if self.package_picker.is_pending() {
                    return;
                }
                match self.project_controller.package_import_target(&destination) {
                    Ok((project, destination, revision)) => {
                        self.package_picker.pick(project, destination, revision)
                    }
                    Err(error) => self.apply_project_outcome(error),
                }
            }
            ProjectBrowserAction::ExportPackage { entries } => {
                if self.package_picker.is_pending() {
                    return;
                }
                let outcome = self.project_controller.export_resource_package(&entries);
                self.apply_project_outcome(outcome);
            }
            ProjectBrowserAction::Explorer { source_id, action } => {
                if let ProjectExplorerAction::DropOnTarget {
                    keys,
                    target,
                    position,
                } = action
                {
                    self.handle_scene_drop(source_id, keys, target, position);
                    return;
                }
                let begin_rename = matches!(&action, ProjectExplorerAction::BeginRename { .. });
                let inspected_key = match &action {
                    ProjectExplorerAction::Select { key }
                    | ProjectExplorerAction::OpenPreview { key }
                    | ProjectExplorerAction::OpenPinned { key }
                    | ProjectExplorerAction::ContextRequested { key } => Some(key.clone()),
                    _ => None,
                };
                if let Some(entry_key) = inspected_key {
                    self.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
                        source_id: source_id.clone(),
                        entry_key,
                    });
                }
                self.handle_explorer_action(&source_id, action);
                if begin_rename && source_id == "project" {
                    self.request_project_browser_rename_focus();
                }
            }
            ProjectBrowserAction::Import3d { destination } => {
                match self.project_controller.scene_import_target(&destination) {
                    Ok((project, target)) => {
                        if self.scene_gltf_picker.pick_into(project, Some(target)) {
                            self.apply_project_outcome(crate::scene_ui::status(
                                "选择 glTF / GLB 模型导入到该文件夹",
                            ));
                        }
                    }
                    Err(error) => self.apply_project_outcome(error),
                }
            }
            ProjectBrowserAction::MaximizeRequested { maximized } => {
                if maximized
                    && self
                        .tool_view_owner("project")
                        .is_some_and(|(region, _, _)| region != WorkbenchRegion::Panel)
                {
                    self.declarative.runtime_mut().scene_mut().with_widget_mut(
                        self.ids.project_browser,
                        |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<ProjectBrowser>()
                                .unwrap()
                                .set_maximized(false);
                        },
                    );
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left =
                            "将项目浏览器停靠到底部后可最大化".into();
                    });
                    return;
                }
                let mut applied = maximized;
                self.with_workbench_mut(|workbench| {
                    workbench.set_panel_maximized(maximized);
                    applied = workbench.layout_state().panel_maximized;
                });
                self.declarative.runtime_mut().scene_mut().with_widget_mut(
                    self.ids.project_browser,
                    |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<ProjectBrowser>()
                            .expect("project-browser id must reference ProjectBrowser")
                            .set_maximized(applied);
                    },
                );
                self.persist_browser_state();
            }
            ProjectBrowserAction::StateChanged => self.persist_browser_state(),
        }
    }

    fn handle_explorer_action(&mut self, source_id: &str, action: ProjectExplorerAction) {
        let document = match &action {
            ProjectExplorerAction::Select { key }
            | ProjectExplorerAction::OpenPreview { key }
            | ProjectExplorerAction::OpenPinned { key } => {
                self.project_controller.document_for_entry(source_id, key)
            }
            _ => None,
        };
        let outcome = self.project_controller.handle(source_id, action);
        if let Some((asset, kind)) = document {
            if self.project_controller.active_document() == Some((asset, kind)) {
                if matches!(
                    kind,
                    crate::editor_registry::EditorKind::Asset
                        | crate::editor_registry::EditorKind::Material
                        | crate::editor_registry::EditorKind::Model
                        | crate::editor_registry::EditorKind::Effect
                ) {
                    self.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
                        source_id: source_id.into(),
                        entry_key: asset.to_string(),
                    });
                } else {
                    self.inspector_owner = InspectorOwner::Editor;
                    self.show_hierarchy(kind);
                }
            }
        }
        self.apply_project_outcome(outcome);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        self.wait_for_project_task_for_test();
    }

    fn apply_project_outcome(&mut self, outcome: ProjectControllerOutcome) {
        if outcome.scene_residency_only
            && outcome.error_code.is_none()
            && !outcome.discard_submitted_edit
        {
            self.editor_documents
                .sync_scene_residency(&self.project_controller);
            self.with_workbench_mut(|workbench| {
                workbench.chrome_mut().status_left = outcome.status;
            });
            return;
        }
        #[cfg(target_arch = "wasm32")]
        if self.project_import_running && !self.project_controller.has_pending_operation() {
            self.project_import_running = false;
            let kind = if outcome.error_code.is_some() {
                eui::MessageKind::Error
            } else {
                eui::MessageKind::Success
            };
            self.show_scene_import_message(&outcome.status, kind, outcome.error_code.is_some());
        }
        if self.scene_run.active() {
            let invalid = self.scene_run.session.source().and_then(|source| {
                self.project_controller
                    .scene_execution_source_is_current(source)
                    .err()
            });
            if let Some(error) = invalid {
                self.stop_scene_run();
                self.set_scene_preview_error(Some(error));
            }
        }
        let import_feedback =
            if self.scene_import_feedback_pending && outcome.scene_import_completed {
                self.scene_import_feedback_pending = false;
                let kind = if outcome.error_code.is_some() {
                    eui::MessageKind::Error
                } else if outcome.status.starts_with("导入 glTF") {
                    eui::MessageKind::Success
                } else {
                    eui::MessageKind::Warning
                };
                let content = if kind == eui::MessageKind::Success {
                    "3D 资源导入完成，已加入项目文件夹".into()
                } else {
                    outcome.status.clone()
                };
                Some((content, kind))
            } else {
                None
            };
        if outcome.discard_submitted_edit {
            self.scene_ui.reject_submitted_transform();
            self.editor_documents.discard_submitted_edits();
            self.blueprint_views.reject_submitted_move();
        }
        if outcome.model_changed {
            self.scene_drop_configuration = None;
        }
        #[cfg(target_arch = "wasm32")]
        if outcome.project_list_changed {
            self.sync_web_project_list();
        }
        if outcome.model_changed || outcome.restore_browser_state || outcome.finish_rename {
            let model = self.project_controller.model().clone();
            let restored_browser_state = outcome
                .restore_browser_state
                .then(|| self.project_controller.restored_browser_state())
                .flatten();
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_browser,
                |widget| {
                    let browser = widget
                        .as_any_mut()
                        .downcast_mut::<ProjectBrowser>()
                        .expect("project-browser id must reference ProjectBrowser");
                    if outcome.model_changed {
                        browser
                            .set_model(model)
                            .expect("project diff must form a valid browser model");
                    }
                    if let Some(state) = &restored_browser_state {
                        browser.restore(state);
                    }
                    if outcome.finish_rename {
                        browser.finish_rename();
                    }
                },
            );
            if let Some(state) = &restored_browser_state {
                self.with_workbench_mut(|workbench| {
                    workbench.set_panel_maximized(state.maximized);
                });
            }
        }
        self.with_workbench_mut(|workbench| {
            workbench.chrome_mut().status_left = outcome.status;
        });
        let active_status = self.project_controller.active_editor_status();
        self.declarative
            .view_model_mut()
            .insert("editor.active-status".into(), UiValue::Text(active_status));
        self.sync_primary_structure();
        self.refresh_inspector_binding();
        self.sync_command_states();
        self.refresh_scene_ui();
        // Completion may arrive during update with no UI actions in the frame.
        // Publish its bindings now instead of waiting for another user input.
        self.declarative.apply_bindings();
        if let Some((content, kind)) = import_feedback {
            self.show_scene_import_message(content, kind, true);
        }
        if outcome.restore_browser_state {
            self.restore_scene_tool_state();
            self.persist_browser_state();
        }
    }

    fn sync_primary_structure(&mut self) {
        self.declarative.view_model_mut().insert(
            "editor.primary-structure".into(),
            UiValue::Text(self.project_controller.active_editor_status()),
        );
    }

    fn refresh_author_ui(&mut self) {
        let active = self.project_controller.ui_editor_active()
            && self.project_controller.active_document().is_some();
        if !active {
            if self.author_view_key.is_some_and(|(project, asset, _)| {
                self.project_controller.current_project_id() != Some(project)
                    || self
                        .project_controller
                        .document_catalog()
                        .is_ok_and(|items| !items.iter().any(|(id, _, _)| *id == asset))
            }) {
                self.author_views.set_document(None, 0);
                self.author_view_key = None;
            }
            self.author_views.set_read_only(true);
            return;
        }
        let palette = self.declarative.runtime().scene().theme().palette;
        let active_button = if active {
            "editor-ui-button"
        } else if self.project_controller.scene_editor_active() {
            "editor-scene-button"
        } else {
            "editor-blueprint-button"
        };
        for name in [
            "editor-ui-button",
            "editor-scene-button",
            "editor-blueprint-button",
        ] {
            if let Some(id) = self.declarative.output().id(name) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                        let background = if name == active_button {
                            palette.accent
                        } else {
                            palette.field
                        };
                        let foreground = if name == active_button {
                            palette.canvas
                        } else {
                            palette.text
                        };
                        if button.style().normal.background != background
                            || button.style().normal.text_color != foreground
                        {
                            let style = button.style_mut();
                            style.normal.background = background;
                            style.normal.text_color = foreground;
                        }
                    });
            }
        }

        let snapshot: Option<&crate::project_controller::UiAuthorSnapshot> =
            self.project_controller.ui_snapshot();
        let key = snapshot.map(|s| (s.project, s.asset, s.document_revision));
        if key.is_some() && key != self.author_view_key {
            let patched = self
                .project_controller
                .ui_font_receipt()
                .is_some_and(|receipt| {
                    self.author_view_key
                        == Some((receipt.project, receipt.asset, receipt.before_revision))
                        && key == Some((receipt.project, receipt.asset, receipt.after_revision))
                        && snapshot.is_some_and(|s| s.project_revision == receipt.project_revision)
                        && self.author_views.apply_font_receipt(receipt)
                });
            self.author_view_key = key;
            if !patched {
                self.author_views.set_document(
                    snapshot
                        .and_then(|s| s.document.clone())
                        .map(std::sync::Arc::new),
                    snapshot.map_or(0, |s| s.document_revision),
                );
            }
        }
        let writable = self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_operation();
        let save_enabled = writable && snapshot.is_some_and(|s| s.dirty && !s.migration_required);
        let migrate_enabled = writable && snapshot.is_some_and(|s| s.migration_required);
        let refresh_enabled =
            snapshot.is_some() && !self.project_controller.has_pending_operation();
        for (name, enabled) in [
            ("ui-author-save", save_enabled),
            ("ui-author-migrate", migrate_enabled),
            ("ui-author-refresh", refresh_enabled),
        ] {
            if let Some(id) = self.declarative.output().id(name) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .unwrap()
                            .set_enabled(enabled);
                    });
            }
        }
        self.author_views.set_selections(
            self.project_controller.ui_selected_node(),
            self.project_controller.ui_selected_nodes().to_vec(),
        );
        self.author_views
            .set_read_only(!self.project_controller.can_modify_project());
        self.author_views
            .set_busy(self.project_controller.has_pending_operation());
        self.author_views
            .set_error(self.project_controller.ui_error().map(str::to_owned));
        self.author_views
            .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
        self.declarative.view_model_mut().insert(
            "ui.author-status".into(),
            UiValue::Text(self.project_controller.ui_status()),
        );
        if active {
            for name in ["scene-properties-tabs"] {
                if name == "scene-properties-tabs"
                    && !matches!(self.inspector_owner, InspectorOwner::Editor)
                {
                    continue;
                }
                if let Some(id) = self.declarative.output().id(name) {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::TabView>()
                                .unwrap()
                                .set_active_key("ui");
                        });
                }
            }
        }
    }

    fn process_author_actions(&mut self) -> bool {
        use crate::ui_author_view::UiAuthorAction;
        let actions = self.author_views.drain_actions();
        let changed = !actions.is_empty();
        for action in actions {
            self.inspector_owner = InspectorOwner::Editor;
            let valid = |node, revision| {
                self.project_controller.ui_snapshot().is_some_and(|s| {
                    s.document_revision == revision
                        && s.document
                            .as_ref()
                            .is_some_and(|d| d.nodes.contains_key(&node))
                })
            };
            let outcome = match action {
                UiAuthorAction::SelectMany { primary, nodes } => {
                    self.project_controller.ui_select_nodes(primary, nodes)
                }
                UiAuthorAction::SetSlots {
                    edits,
                    revision,
                    generation,
                } if !edits.is_empty()
                    && edits.iter().all(|(node, _)| valid(*node, revision))
                    && generation
                        .is_none_or(|g| self.author_views.geometry_generation() == Some(g)) =>
                {
                    self.project_controller.ui_set_layouts(edits)
                }
                UiAuthorAction::DeleteMany { nodes, revision }
                    if !nodes.is_empty() && nodes.iter().all(|node| valid(*node, revision)) =>
                {
                    self.project_controller.ui_delete_nodes(nodes)
                }
                UiAuthorAction::Select(Some(node)) => self.project_controller.ui_select_node(node),
                UiAuthorAction::Select(None) => self.project_controller.ui_clear_selection(),
                UiAuthorAction::Create {
                    parent,
                    tag,
                    revision,
                } if valid(parent, revision) => {
                    self.project_controller.ui_create_widget(&tag, Some(parent))
                }
                UiAuthorAction::Clone { node, revision } if valid(node, revision) => {
                    self.project_controller.ui_clone_node(node)
                }
                UiAuthorAction::Reorder {
                    node,
                    index,
                    revision,
                } if valid(node, revision) => self.project_controller.ui_reorder_node(node, index),
                UiAuthorAction::Reparent {
                    node,
                    parent,
                    index,
                    revision,
                    reset_layout,
                } if valid(node, revision) && valid(parent, revision) => self
                    .project_controller
                    .ui_reparent_node(node, parent, index, reset_layout),
                UiAuthorAction::Delete { node, revision } if valid(node, revision) => {
                    self.project_controller.ui_select_node(node);
                    self.project_controller.ui_delete_selected()
                }
                UiAuthorAction::Save { root, revision } if valid(root, revision) => {
                    self.project_controller.ui_save()
                }
                UiAuthorAction::SetProperty {
                    node,
                    revision,
                    property,
                    value,
                } if valid(node, revision) => {
                    self.project_controller.ui_select_node(node);
                    self.project_controller.ui_set_property(&property, value)
                }
                UiAuthorAction::SetSlot {
                    node,
                    revision,
                    generation,
                    slot,
                } if valid(node, revision)
                    && generation
                        .is_none_or(|g| self.author_views.geometry_generation() == Some(g)) =>
                {
                    self.project_controller.ui_select_node(node);
                    self.project_controller.ui_set_layout(slot)
                }
                _ => crate::scene_ui::status("UI 文档或布局已变化，请重新操作"),
            };
            self.apply_project_outcome(outcome);
        }
        changed
    }

    fn hierarchy_key(kind: crate::editor_registry::EditorKind) -> &'static str {
        match kind {
            crate::editor_registry::EditorKind::Scene => "scene-hierarchy-view",
            crate::editor_registry::EditorKind::Ui => "ui-hierarchy-view",
            _ => "blueprint-hierarchy-view",
        }
    }

    fn tool_view_owner(&self, key: &str) -> Option<(WorkbenchRegion, WidgetId, String)> {
        for (region, id) in [
            (WorkbenchRegion::PrimarySideBar, self.ids.primary_side_bar),
            (
                WorkbenchRegion::SecondarySideBar,
                self.ids.secondary_side_bar,
            ),
            (WorkbenchRegion::Panel, self.ids.panel),
        ] {
            let container = self
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    let host = widget
                        .as_any()
                        .downcast_ref::<eui_components::SideBarHost>()?;
                    host.pages()
                        .iter()
                        .find(|page| {
                            host.view_keys(&page.key)
                                .is_some_and(|keys| keys.contains(&key))
                        })
                        .map(|page| page.key.clone())
                })
                .flatten();
            if let Some(container) = container {
                return Some((region, id, container));
            }
        }
        None
    }

    fn show_hierarchy(&mut self, kind: crate::editor_registry::EditorKind) {
        if matches!(
            kind,
            crate::editor_registry::EditorKind::Material
                | crate::editor_registry::EditorKind::Model
                | crate::editor_registry::EditorKind::Effect
                | crate::editor_registry::EditorKind::Prefab
        ) {
            return;
        }
        self.structure_editor = Some(kind);
        let key = Self::hierarchy_key(kind);
        if let Some((region, host_id, container)) = self.tool_view_owner(key) {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.activity_bar,
                |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ActivityBar>()
                        .unwrap()
                        .set_active_key(Some(&container));
                },
            );
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(host_id, |widget| {
                    let host = widget
                        .as_any_mut()
                        .downcast_mut::<eui_components::SideBarHost>()
                        .unwrap();
                    host.set_active_key(&container);
                    host.set_view_expanded(&container, key, true);
                });
            self.with_workbench_mut(|workbench| workbench.set_region_visible(region, true));
        }
    }

    fn refresh_visible_images(&mut self) -> bool {
        if !self.project_browser_surface_visible() {
            let pictures = self.project_controller.set_visible_images(&[]);
            let assets = self.project_controller.set_visible_asset_thumbnails(&[]);
            return pictures || assets;
        }
        if self.project_controller.has_pending_operation() {
            return false;
        }
        let assets = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_browser, |widget| {
                resource_browser::visible_asset_interest(
                    widget
                        .as_any()
                        .downcast_ref::<ProjectBrowser>()
                        .expect("project browser"),
                )
            })
            .unwrap_or_default();
        let images_changed = self.project_controller.set_visible_images(&assets);
        let assets_changed = self
            .project_controller
            .set_visible_asset_thumbnails(&assets);
        images_changed || assets_changed
    }

    fn refresh_scene_ui(&mut self) {
        if let Some((lease, value)) = self.scene_ui.submitted_transform() {
            self.editor_documents
                .preview_inspector_submission(lease, value);
        }
        self.editor_documents.sync(
            &mut self.declarative,
            &mut self.project_controller,
            self.preview_error.is_some(),
        );
        let mut image_thumbnails = self
            .project_controller
            .image_previews()
            .into_iter()
            .map(|(asset, preview)| (asset, preview.thumbnail))
            .collect::<Vec<_>>();
        image_thumbnails.extend(self.project_controller.asset_thumbnail_previews());
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_browser,
            |widget| {
                let browser = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                let keys = image_thumbnails
                    .iter()
                    .map(|(asset, _)| asset.to_string())
                    .collect::<Vec<_>>();
                browser.retain_image_thumbnails(&keys);
                for (asset, preview) in image_thumbnails {
                    browser.set_image_thumbnail(
                        asset.to_string(),
                        preview.pixels,
                        preview.width,
                        preview.height,
                    );
                }
            },
        );
        if let Some(ids) = self.editor_documents.active_scene_ids() {
            self.scene_ui.set_canvas_ids(ids);
        }
        if let Some(views) = self.editor_documents.active_ui_views() {
            let ids: Vec<_> = [
                "ui-author-hierarchy",
                "ui-author-palette",
                "ui-author-inspector",
            ]
            .into_iter()
            .filter_map(|name| self.declarative.output().id(name))
            .collect();
            views.rebind_sidebars(self.declarative.runtime_mut().scene_mut(), &ids);
            self.author_views = views;
        }
        let ui_owner = self
            .project_controller
            .current_project_id()
            .zip(self.project_controller.active_ui_asset());
        self.ui_inspector_rows
            .sync(&mut self.declarative, &self.author_views, ui_owner)
            .expect("UI Inspector rows must reconcile");
        if let Some(views) = self.editor_documents.active_blueprint_views() {
            let ids: Vec<_> = ["blueprint-hierarchy", "blueprint-inspector"]
                .into_iter()
                .filter_map(|name| self.declarative.output().id(name))
                .collect();
            views.rebind_sidebars(self.declarative.runtime_mut().scene_mut(), &ids);
            self.blueprint_views = views;
            self.blueprint_view_key = self
                .project_controller
                .current_project_id()
                .zip(self.project_controller.active_document().map(|(id, _)| id));
        }
        if self.blueprint_view_key.is_some_and(|(project, asset)| {
            self.project_controller.current_project_id() != Some(project)
                || self
                    .project_controller
                    .document_catalog()
                    .is_ok_and(|items| !items.iter().any(|(id, _, _)| *id == asset))
        }) {
            self.blueprint_views
                .sync(None, None, "从 Projects 打开 Blueprint 资源".into());
            self.blueprint_view_key = None;
        }
        self.blueprint_inspector_rows
            .sync(&mut self.declarative, &self.blueprint_views)
            .expect("Blueprint Inspector rows must reconcile");

        let document = self
            .project_controller
            .current_project_id()
            .zip(self.project_controller.active_document())
            .map(|(project, (asset, kind))| (project, asset, kind));
        if self.presented_document != document {
            self.presented_document = document;
            if let Some((_, _, kind)) = document {
                self.show_hierarchy(kind);
                if kind == crate::editor_registry::EditorKind::Scene {
                    self.restore_scene_tool_state();
                }
            }
        }
        self.scene_ui.sync(
            &mut self.declarative,
            &self.project_controller,
            matches!(self.inspector_owner, InspectorOwner::Editor),
            self.preview_error.as_deref(),
        );
        self.editor_documents.validate_scene_gestures(
            &self.declarative,
            &self.project_controller,
            self.preview_error.is_some(),
        );
        if let Some(draft) = self.editor_documents.scene_visual_transform() {
            self.scene_ui
                .show_viewport_draft(&mut self.declarative, draft);
        }
        let hint = self.editor_documents.scene_gizmo_hint();
        self.declarative.view_model_mut().insert(
            "scene.transform-hint".into(),
            UiValue::Text(
                hint.clone()
                    .unwrap_or_else(|| "松开提交 · Enter 确认 · Esc 取消".into()),
            ),
        );
        if let Some(hint) = hint {
            self.declarative
                .view_model_mut()
                .insert("scene.status".into(), UiValue::Text(hint));
        }
        self.refresh_author_ui();
        if self
            .project_controller
            .active_document()
            .is_some_and(|(_, kind)| kind == crate::editor_registry::EditorKind::Blueprint)
        {
            for name in ["scene-properties-tabs"] {
                if name == "scene-properties-tabs" && self.inspector_owner != InspectorOwner::Editor
                {
                    continue;
                }
                if let Some(id) = self.declarative.output().id(name) {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(id, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::TabView>()
                                .unwrap()
                                .set_active_key("blueprint");
                        });
                }
            }
        }
        self.sync_hierarchy_trees();
        self.sync_blueprint_palette();
        self.sync_blueprint_runtime(0.);
        self.refresh_scene_drop_target();
    }

    fn editor_area_visible(&self) -> bool {
        if self.scene_run.active() {
            return false;
        }
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |widget| {
                let w = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let bounds = w.region_bounds(WorkbenchRegion::Editor);
                !w.layout_state().panel_maximized && bounds.width() > 0. && bounds.height() > 0.
            })
            .unwrap_or(false)
    }

    fn scene_drop_bounds(&self) -> Option<math::Rect> {
        self.preview_error
            .is_none()
            .then(|| self.scene_viewport_bounds())
            .flatten()
    }

    fn scene_viewport_bounds(&self) -> Option<math::Rect> {
        if !self.project_controller.scene_editor_active() {
            return None;
        }
        let scene = self.declarative.runtime().scene();
        let editor = scene.with_widget(self.ids.workbench, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            (!workbench.layout_state().panel_maximized)
                .then(|| workbench.region_bounds(WorkbenchRegion::Editor))
        })??;
        let viewport = scene.with_widget(self.scene_ui.viewport, |widget| widget.bounds())?;
        let bounds = math::Rect::from_min_max(
            Vec2::new(
                editor.min.x.max(viewport.min.x),
                editor.min.y.max(viewport.min.y),
            ),
            Vec2::new(
                editor.max.x.min(viewport.max.x),
                editor.max.y.min(viewport.max.y),
            ),
        );
        [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]
            .iter()
            .all(|value| value.is_finite())
            .then_some(bounds)
            .filter(|bounds| bounds.width() > 0. && bounds.height() > 0.)
    }

    fn refresh_scene_drop_target(&mut self) {
        let configuration = self
            .project_controller
            .scene_drop_target_id()
            .zip(self.scene_drop_bounds());
        if configuration.is_some() && configuration == self.scene_drop_configuration {
            return;
        }
        let geometry_changed = self
            .scene_drop_configuration
            .as_ref()
            .zip(configuration.as_ref())
            .is_some_and(|((_, previous), (_, current))| previous != current);
        self.scene_drop_configuration = configuration.clone();
        let target = configuration.map(|(id, bounds)| eui_components::ProjectBrowserDropTarget {
            id,
            bounds,
            accepted_entries: self
                .project_controller
                .model()
                .items
                .iter()
                .filter(|item| {
                    item.kind == eui_components::ProjectExplorerItemKind::Prefab
                        || item.kind
                            == eui_components::ProjectExplorerItemKind::Custom("cell.effect".into())
                        || item.kind
                            == eui_components::ProjectExplorerItemKind::Custom(
                                "gaussian-splat".into(),
                            )
                })
                .map(|item| ProjectBrowserEntryRef {
                    source_id: "project".into(),
                    entry_key: item.key.clone(),
                })
                // Keep the temporary allocation bounded as well as the component's
                // accepted target. The sentinel entry causes atomic rejection above its limit.
                .take(65_537)
                .collect(),
        });
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_browser,
            |widget| {
                let browser = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .unwrap();
                if geometry_changed {
                    // A layout change ends the old pointer gesture. Completed intents remain
                    // queued and still pass the current Scene/geometry checks before writing.
                    browser.cancel_drag();
                }
                if browser
                    .set_drop_targets(target.into_iter().collect())
                    .is_err()
                {
                    // An oversized or invalid target never leaves a prior scene target active.
                    let _ = browser.set_drop_targets(Vec::new());
                }
            },
        );
    }

    fn handle_scene_drop(
        &mut self,
        source_id: String,
        keys: Vec<String>,
        target: String,
        position: Vec2,
    ) {
        let visible_target = self.scene_drop_bounds().is_some_and(|bounds| {
            position.x.is_finite()
                && position.y.is_finite()
                && position.x >= bounds.min.x
                && position.x < bounds.max.x
                && position.y >= bounds.min.y
                && position.y < bounds.max.y
        });
        if !visible_target
            || keys.len() != 1
            || !self
                .editor_documents
                .canvas_point_available(&self.declarative, position)
        {
            self.apply_project_outcome(crate::scene_ui::status(
                "请将单个 Prefab、特效或高斯模型拖入当前可编辑的场景视口",
            ));
            return;
        }
        let entry = ProjectBrowserEntryRef {
            source_id,
            entry_key: keys.into_iter().next().unwrap(),
        };
        let outcome = self.project_controller.scene_drop_resource(&target, entry);
        self.inspector_owner = InspectorOwner::Editor;
        self.apply_project_outcome(outcome);
    }

    fn set_scene_preview_error(&mut self, error: Option<String>) {
        if self.preview_error == error {
            return;
        }
        self.preview_error = error;
        self.pending_preview_status = Some(self.preview_error.as_deref().map_or_else(
            || "场景预览已恢复".into(),
            crate::scene_ui::preview_failure_status,
        ));
        // Invalidate a coordinate owner captured before this GPU completion immediately.
        // The next frame publishes the status; queued actions are already unable to write.
        self.refresh_scene_ui();
        self.declarative.apply_bindings();
    }

    fn show_scene_import_message(
        &mut self,
        content: impl Into<String>,
        kind: eui::MessageKind,
        persistent: bool,
    ) {
        let Some(id) = self.declarative.output().id("project-import-messages") else {
            return;
        };
        let mut config = eui::MessageConfig::new(content, kind)
            .with_key("scene-3d-import")
            .closable(true);
        config = if persistent {
            config.persistent()
        } else {
            config.with_duration(8.0)
        };
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<crate::blueprint_messages::BlueprintMessages>()
                    .expect("project import message host")
                    .message
                    .open(config);
            });
    }

    fn restore_scene_tool_state(&mut self) {
        self.scene_tools_project = self.project_controller.current_project_id();
        let state = self
            .project_controller
            .restored_scene_tool_state()
            .unwrap_or_default();
        if let Some(id) = self
            .editor_documents
            .active_scene_ids()
            .map(|ids| ids.tools)
        {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |widget| {
                    if let Some(tools) = widget
                        .as_any_mut()
                        .downcast_mut::<eui_components::ViewportTools>()
                    {
                        let _ = tools.restore(&state);
                    }
                });
        }
    }

    fn persist_scene_tool_state(&mut self) {
        let Some(project) = self.scene_tools_project else {
            return;
        };
        let state = self
            .editor_documents
            .active_scene_ids()
            .map(|ids| ids.tools)
            .and_then(|id| {
                self.declarative
                    .runtime()
                    .scene()
                    .with_widget(id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui_components::ViewportTools>()
                            .map(|tools| tools.snapshot())
                    })
                    .flatten()
            });
        if let Some(state) = state
            && let Some(outcome) = self
                .project_controller
                .persist_scene_tool_state(project, &state)
        {
            self.apply_project_outcome(outcome);
        }
    }

    fn handle_scene_command(&mut self, command: &str) {
        self.inspector_owner = InspectorOwner::Editor;
        if matches!(
            command,
            "scene-create" | "scene-place" | "scene-delete" | "scene-save"
        ) && let Some(error) = self.preview_error.as_deref()
        {
            self.apply_project_outcome(crate::scene_ui::status(
                crate::scene_ui::preview_failure_status(error),
            ));
            return;
        }
        let outcome = match command {
            "scene-display-fast" | "scene-display-preview" => {
                let fast = command == "scene-display-fast";
                let preset = if fast {
                    cell_3d::display::DisplayPreset::EditFast
                } else {
                    cell_3d::display::DisplayPreset::EditPreview
                };
                if let Some(demand) = self.editor_documents.set_scene_display_preset(preset) {
                    self.project_controller.set_scene_resource_demand(demand);
                }
                crate::scene_ui::status(if fast {
                    "Edit Fast · 简洁着色"
                } else {
                    "Edit Preview · 材质和场景光照预览"
                })
            }
            "scene-tool-move"
            | "scene-tool-rotate"
            | "scene-tool-scale"
            | "scene-tool-universal" => {
                use crate::scene_gizmo::Tool;
                let (tool, hint) = match command {
                    "scene-tool-rotate" => (Tool::Rotate, "旋转 · 局部坐标：拖动轴环，松开提交"),
                    "scene-tool-scale" => {
                        (Tool::Scale, "缩放 · 局部坐标：拖动轴端或中心方块，松开提交")
                    }
                    "scene-tool-universal" => {
                        (Tool::Universal, "通用变换 · 箭头平移、轴环旋转、方块缩放")
                    }
                    _ => (Tool::Move, "平移 · 局部坐标：拖动箭头或平面方块，松开提交"),
                };
                self.editor_documents.set_scene_tool(tool);
                crate::scene_ui::status(hint)
            }
            "scene-tools-reset" => {
                if let Some(id) = self
                    .editor_documents
                    .active_scene_ids()
                    .map(|ids| ids.tools)
                {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(id, |widget| {
                            if let Some(tools) = widget
                                .as_any_mut()
                                .downcast_mut::<eui_components::ViewportTools>()
                            {
                                tools.reset();
                            }
                        });
                }
                self.persist_scene_tool_state();
                crate::scene_ui::status("已重置工具位置")
            }
            "scene-fit" => {
                self.editor_documents.fit();
                crate::scene_ui::status("已适应场景")
            }
            "scene-refresh" => self.project_controller.scene_refresh(),
            "scene-create" => self.project_controller.scene_create_entity(),
            "scene-place" => self.project_controller.scene_instantiate_selected_prefab(),
            "scene-delete" => self.project_controller.scene_delete_entity(),
            "scene-save" => self.project_controller.scene_save(),
            "scene-next-clip" => self
                .editor_documents
                .next_scene_animation()
                .map_or_else(crate::scene_ui::status, |name| {
                    crate::scene_ui::status(format!("动画片段：{name} · 点击播放动画"))
                }),
            "scene-play" => self
                .editor_documents
                .play_scene_animation()
                .map_or_else(crate::scene_ui::status, |_| {
                    crate::scene_ui::status("动画播放中")
                }),
            "scene-pause" => self
                .editor_documents
                .pause_scene_animation()
                .map_or_else(crate::scene_ui::status, |_| {
                    crate::scene_ui::status("动画已暂停")
                }),
            "scene-step-back" => self
                .editor_documents
                .step_scene_animation_back()
                .map_or_else(crate::scene_ui::status, |_| {
                    crate::scene_ui::status("已退回前一帧")
                }),
            "scene-stop" => self
                .editor_documents
                .stop_scene_animation()
                .map_or_else(crate::scene_ui::status, |_| {
                    crate::scene_ui::status("已回到第0帧")
                }),
            "scene-step" => self
                .editor_documents
                .step_scene_animation()
                .map_or_else(crate::scene_ui::status, |_| {
                    crate::scene_ui::status("动画已单步")
                }),
            "scene-import-cancel" => self.project_controller.scene_cancel_import(),
            "effect-bindings" => self
                .editor_documents
                .open_effect_bindings(&mut self.declarative, &mut self.project_controller)
                .map_or_else(crate::scene_ui::status, |_| {
                    crate::scene_ui::status("修改为临时草稿；确认一次写入，取消不改作品")
                }),
            "effect-enable" => self.project_controller.scene_enable_effects(),
            "effect-import" => {
                let context = self.command_context();
                match self
                    .project_controller
                    .image_import_target(context.destination.as_ref())
                {
                    Ok((project, destination)) => {
                        self.effect_picker.pick(project, destination);
                    }
                    Err(error) => self.apply_project_outcome(error),
                }
                return;
            }
            "scene-import" => {
                self.import_scene_glb();
                return;
            }
            _ => return,
        };
        self.editor_documents
            .sync_scene_playback_widgets(&mut self.declarative);
        self.editor_documents
            .sync_scene_display_widgets(&mut self.declarative);
        self.apply_project_outcome(outcome);
    }

    fn import_scene_glb(&mut self) {
        if !self.project_controller.can_modify_project()
            || self.project_controller.has_pending_operation()
        {
            self.apply_project_outcome(crate::scene_ui::status("项目忙碌或不可写，请稍后导入"));
            return;
        }
        let Some(project) = self.project_controller.current_project_id() else {
            self.apply_project_outcome(crate::scene_ui::status("请先打开项目"));
            return;
        };
        if self.scene_gltf_picker.pick(project) {
            self.apply_project_outcome(crate::scene_ui::status(
                "选择 glTF / GLB 模型及其同目录来源",
            ));
        }
    }

    fn refresh_inspector_binding(&mut self) {
        let text = match &self.inspector_owner {
            InspectorOwner::Editor => self.project_controller.active_editor_status(),
            InspectorOwner::ProjectBrowser => "请选择一个项目资源".into(),
            InspectorOwner::Project(entry) if entry.source_id == "project" => self
                .project_controller
                .model()
                .items
                .iter()
                .find(|item| item.key == entry.entry_key)
                .map(|item| {
                    let kind = item.secondary.as_deref().unwrap_or("Folder");
                    item.tooltip.as_ref().map_or_else(
                        || format!("{} · {kind}", item.label),
                        |path| format!("{} · {kind}\n{path}", item.label),
                    )
                })
                .unwrap_or_else(|| "请选择一个项目资源".into()),
            InspectorOwner::Project(entry) => {
                format!("只读来源 {} · {}", entry.source_id, entry.entry_key)
            }
        };
        self.declarative
            .view_model_mut()
            .insert("editor.properties-empty".into(), UiValue::Text(text));
    }

    fn focus_project_browser_inspector(&mut self) {
        let entry = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                browser.selected_entry().cloned().or_else(|| {
                    browser
                        .current_location()
                        .map(|location| ProjectBrowserEntryRef {
                            source_id: location.source_id.clone(),
                            entry_key: location.entry_key.clone(),
                        })
                })
            })
            .flatten();
        self.inspector_owner =
            entry.map_or(InspectorOwner::ProjectBrowser, InspectorOwner::Project);
        self.refresh_inspector_binding();
    }

    fn request_project_browser_focus(&mut self) {
        let target = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                let state = browser.snapshot();
                if state.asset_view_visible {
                    Some(browser.asset_view_id())
                } else if state.source_tree_visible {
                    Some(browser.source_tree_id())
                } else {
                    None
                }
            })
            .flatten();
        if let Some(target) = target {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .request_focus(target);
        }
    }

    fn request_project_browser_rename_focus(&mut self) {
        let target =
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.project_browser, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectBrowser>()
                        .expect("project-browser id must reference ProjectBrowser")
                        .rename_input_id()
                });
        if let Some(target) = target {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .request_focus(target);
        }
    }

    fn handle_project_activity_action(&mut self, kind: UiActionKind) -> bool {
        match kind {
            UiActionKind::SelectionChanged | UiActionKind::Expanded => {
                self.focus_project_browser_inspector();
                self.request_project_browser_focus();
                true
            }
            UiActionKind::Collapsed if self.inspector_owner == InspectorOwner::Editor => {
                if let Some((region, _, _)) = self.tool_view_owner("project") {
                    self.with_workbench_mut(|workbench| {
                        workbench.set_region_visible(region, true);
                    });
                }
                self.focus_project_browser_inspector();
                self.request_project_browser_focus();
                true
            }
            _ => false,
        }
    }

    fn project_browser_project_owner_visible(&self) -> bool {
        self.project_browser_surface_visible()
            && matches!(&self.inspector_owner, InspectorOwner::Project(entry) if entry.source_id == "project")
    }

    fn project_browser_surface_visible(&self) -> bool {
        let Some((region, host_id, container)) = self.tool_view_owner("project") else {
            return false;
        };
        let scene = self.declarative.runtime().scene();
        let visible = scene
            .with_widget(self.ids.workbench, |widget| {
                let state = widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .layout_state();
                if state.panel_maximized {
                    return region == WorkbenchRegion::Panel;
                }
                match region {
                    WorkbenchRegion::PrimarySideBar => state.primary_side_bar_visible,
                    WorkbenchRegion::SecondarySideBar => state.secondary_side_bar_visible,
                    WorkbenchRegion::Panel => state.panel_visible,
                    _ => false,
                }
            })
            .unwrap_or(false);
        visible
            && scene
                .with_widget(host_id, |widget| {
                    let host = widget
                        .as_any()
                        .downcast_ref::<eui_components::SideBarHost>()
                        .unwrap();
                    host.active_key() == Some(container.as_str())
                        && host.view_expanded(&container, "project") == Some(true)
                })
                .unwrap_or(false)
    }

    fn project_browser_write_context_active(&self) -> bool {
        if !self.project_browser_project_owner_visible() {
            return false;
        }
        let scene = self.declarative.runtime().scene();
        let focused = scene.focused_widget();
        scene
            .with_widget(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                [
                    browser.asset_view_id(),
                    browser.source_tree_id(),
                    browser.rename_input_id(),
                ]
                .into_iter()
                .any(|id| focused == Some(id))
            })
            .unwrap_or(false)
    }

    fn project_browser_shortcut_action(
        &mut self,
        shortcut: ProjectBrowserShortcut,
    ) -> Option<ProjectBrowserAction> {
        if !self.project_browser_write_context_active() {
            return None;
        }
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                match shortcut {
                    ProjectBrowserShortcut::Rename => browser.begin_selected_rename_action(),
                    ProjectBrowserShortcut::Duplicate => browser.selected_duplicate_action(),
                    ProjectBrowserShortcut::Delete => browser.request_selected_delete_action(),
                }
            })
            .flatten()
    }

    fn command_context(&self) -> CellEditorCommandContext {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                let source_id = browser
                    .selected_entry()
                    .map(|entry| entry.source_id.clone())
                    .or_else(|| {
                        browser
                            .current_location()
                            .map(|location| location.source_id.clone())
                    });
                let mut selected_entries = browser.selected_entries().to_vec();
                if selected_entries.is_empty() {
                    selected_entries.extend(browser.selected_entry().cloned());
                }
                let destination = source_id.and_then(|source_id| {
                    browser
                        .selected_creation_parent_key()
                        .map(|entry_key| ProjectBrowserEntryRef {
                            source_id,
                            entry_key,
                        })
                });
                CellEditorCommandContext {
                    selected_entries,
                    destination,
                    ..CellEditorCommandContext::default()
                }
            })
            .unwrap_or_default()
    }

    fn execute_command_id(&mut self, id: &str) -> bool {
        if self.scene_run.active() {
            return false;
        }
        let Some(command) = self.commands.resolve(id) else {
            return false;
        };
        if basic_edit::is_basic(command) && self.queue_basic_menu(command) {
            return true;
        }
        #[allow(unused_mut)]
        let mut context = self.command_context();
        if !self.command_enabled(command, &context) {
            return false;
        }
        #[allow(unused_mut)]
        let mut execution =
            self.commands
                .execute(command, context.clone(), &mut self.project_controller);
        if execution == CellEditorCommandExecution::NeedsProjectImport {
            #[cfg(target_arch = "wasm32")]
            match self.project_import_picker.pick() {
                Ok(()) => self.show_scene_import_message(
                    "请在导入对话框中选择项目目录",
                    eui::MessageKind::Info,
                    true,
                ),
                Err(error) => self.show_scene_import_message(error, eui::MessageKind::Error, true),
            }
            return true;
        }
        if matches!(
            execution,
            CellEditorCommandExecution::NeedsImageSelection
                | CellEditorCommandExecution::NeedsGaussianSelection
                | CellEditorCommandExecution::NeedsGlbSelection
        ) {
            match self
                .project_controller
                .image_import_target(context.destination.as_ref())
            {
                Ok((project, destination)) => {
                    if matches!(execution, CellEditorCommandExecution::NeedsGlbSelection) {
                        if self.scene_gltf_picker.pick_into(project, Some(destination)) {
                            self.show_scene_import_message(
                                "正在选择 GLB 模型…",
                                eui::MessageKind::Info,
                                true,
                            );
                        }
                    } else if matches!(
                        execution,
                        CellEditorCommandExecution::NeedsGaussianSelection
                    ) {
                        self.gaussian_picker.pick(project, destination);
                    } else {
                        self.image_picker.pick(project, destination);
                    }
                }
                Err(outcome) => self.apply_project_outcome(outcome),
            }
            return true;
        }
        if let CellEditorCommandExecution::NeedsProjectSelection(purpose) = execution {
            #[cfg(target_arch = "wasm32")]
            {
                self.open_web_project_dialog(purpose);
                return true;
            }
            #[cfg(not(target_arch = "wasm32"))]
            match self.project_picker.pick(purpose) {
                ProjectSelectionResult::Selected(selection) => {
                    context = self.command_context();
                    match purpose {
                        ProjectSelectionPurpose::Create => context.new_project = Some(selection),
                        ProjectSelectionPurpose::Open => context.open_project = Some(selection),
                    }
                    execution =
                        self.commands
                            .execute(command, context, &mut self.project_controller);
                }
                ProjectSelectionResult::Cancelled => {
                    execution = CellEditorCommandExecution::Completed(ProjectControllerOutcome {
                        status: match purpose {
                            ProjectSelectionPurpose::Create => "已取消创建项目",
                            ProjectSelectionPurpose::Open => "已取消打开项目",
                        }
                        .into(),
                        ..ProjectControllerOutcome::default()
                    });
                }
                ProjectSelectionResult::Unsupported(message) => {
                    execution = CellEditorCommandExecution::Completed(ProjectControllerOutcome {
                        status: message,
                        ..ProjectControllerOutcome::default()
                    });
                }
            }
        }
        if let CellEditorCommandExecution::OpenHierarchy(kind) = execution {
            self.show_hierarchy(kind);
            self.refresh_scene_ui();
            return true;
        }
        let CellEditorCommandExecution::Completed(outcome) = execution else {
            unreachable!("project path picker must resolve or cancel the command")
        };
        self.apply_project_outcome(outcome);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        self.wait_for_project_task_for_test();
        true
    }

    fn command_enabled(
        &self,
        command: CellEditorCommand,
        context: &CellEditorCommandContext,
    ) -> bool {
        #[cfg(target_arch = "wasm32")]
        if self.project_import_picker.is_pending() {
            return false;
        }
        if self.scene_run.active() {
            return false;
        }
        if basic_edit::is_basic(command) && self.basic_command_enabled(command) {
            return true;
        }
        if command == CellEditorCommand::ImportProject
            && self.platform.kind != eui_winit::PlatformKind::Web
        {
            return false;
        }
        self.commands
            .is_enabled(command, context, &self.project_controller)
            && !(command == CellEditorCommand::ImportImages && self.image_picker.is_pending())
            && !(command == CellEditorCommand::ImportGaussian && self.gaussian_picker.is_pending())
            && !(command == CellEditorCommand::ImportGlb && self.scene_gltf_picker.is_pending())
            && !(self.text_editor_focused()
                && matches!(
                    command,
                    CellEditorCommand::Undo
                        | CellEditorCommand::Redo
                        | CellEditorCommand::Cut
                        | CellEditorCommand::Copy
                        | CellEditorCommand::Paste
                ))
            && (!matches!(
                command,
                CellEditorCommand::Cut | CellEditorCommand::Copy | CellEditorCommand::Paste
            ) || self.project_browser_project_owner_visible())
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    fn wait_for_project_task_for_test(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.project_controller.has_pending_operation() {
            if let Some(outcome) = self.project_controller.poll_async() {
                self.apply_project_outcome(outcome);
            } else {
                assert!(
                    std::time::Instant::now() < deadline,
                    "project task did not complete"
                );
                std::thread::yield_now();
            }
        }
    }

    fn sync_command_states(&mut self) {
        let context = self.command_context();
        let states = self
            .commands
            .groups()
            .iter()
            .flat_map(|group| group.commands.iter().copied())
            .map(|command| (command, self.command_enabled(command, &context)))
            .collect::<Vec<_>>();
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.title_menu, |widget| {
                let Some(menu) = widget.as_any_mut().downcast_mut::<eui::Menu>() else {
                    return;
                };
                for (command, enabled) in states {
                    menu.set_item_enabled(command.id(), enabled);
                    menu.set_item_extra(command.id(), command.title_shortcut().map(str::to_owned));
                }
            });
    }

    fn text_editor_focused(&self) -> bool {
        let scene = self.declarative.runtime().scene();
        let focused = scene.focused_widget();
        scene.clipboard_offer().is_some()
            || self.author_views.clipboard_context().is_some()
            || focused == Some(self.ids.project_name_input)
            || scene
                .with_widget(self.ids.project_browser, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectBrowser>()
                        .is_some_and(|browser| focused == Some(browser.rename_input_id()))
                })
                .unwrap_or(false)
    }

    fn handle_editor_command(&mut self, command: &str) {
        let outcome = self.project_controller.activate_editor(command);
        self.inspector_owner = InspectorOwner::Editor;
        self.apply_project_outcome(outcome);
    }

    #[cfg(target_arch = "wasm32")]
    fn open_web_project_dialog(&mut self, purpose: ProjectSelectionPurpose) {
        self.project_dialog = Some(purpose);
        let service_ready = self.project_controller.project_service_ready();
        let (title, message, name, name_enabled) = match purpose {
            ProjectSelectionPurpose::Create => (
                "创建 Web 项目",
                if service_ready {
                    "元数据以 IndexedDB 为权威，项目内容由 OPFS 安全镜像。"
                } else {
                    "Web 项目服务正在初始化；可以先输入项目名称。"
                },
                "Untitled",
                true,
            ),
            ProjectSelectionPurpose::Open => {
                ("打开 Web 项目", "选择此浏览器中已有的逻辑项目。", "", false)
            }
        };
        self.declarative
            .view_model_mut()
            .insert("project.dialog-title".into(), UiValue::Text(title.into()));
        self.declarative.view_model_mut().insert(
            "project.dialog-message".into(),
            UiValue::Text(message.into()),
        );
        self.declarative.apply_bindings();
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_name_input,
            |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<TextInput>()
                    .expect("project-name-input must reference TextInput");
                input.set_text(name);
                input.set_enabled(name_enabled);
                input.clear_error();
            },
        );
        self.sync_web_project_list();
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_modal,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Modal>()
                    .expect("project-modal must reference Modal")
                    .set_visible(true);
            },
        );
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_web_project_list(&mut self) {
        let projects = self.project_controller.web_projects().to_vec();
        let mut mapping = Vec::with_capacity(projects.len());
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_list,
            |widget| {
                let list = widget
                    .as_any_mut()
                    .downcast_mut::<ListView>()
                    .expect("project-list must reference ListView");
                list.clear_items();
                for project in projects {
                    let id = list.add_item(
                        ListItem::new(project.name)
                            .with_key(project.project_id.to_string())
                            .with_secondary(format!("ProjectId {}", project.project_id)),
                    );
                    mapping.push((id, project.project_id));
                }
                list.set_selected(mapping.first().map(|(id, _)| *id));
            },
        );
        self.web_project_items = mapping;
    }

    #[cfg(target_arch = "wasm32")]
    fn confirm_web_project_dialog(&mut self) {
        let Some(purpose) = self.project_dialog else {
            return;
        };
        if !self.project_controller.project_service_ready() {
            self.declarative.view_model_mut().insert(
                "project.dialog-message".into(),
                UiValue::Text("Web 项目服务仍在初始化，请稍候。".into()),
            );
            self.declarative.apply_bindings();
            return;
        }
        let selection = match purpose {
            ProjectSelectionPurpose::Create => {
                let name = self
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(self.ids.project_name_input, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<TextInput>()
                            .expect("project-name-input must reference TextInput")
                            .text()
                            .trim()
                            .to_owned()
                    })
                    .unwrap_or_default();
                if name.is_empty() {
                    self.declarative.runtime_mut().scene_mut().with_widget_mut(
                        self.ids.project_name_input,
                        |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<TextInput>()
                                .expect("project-name-input must reference TextInput")
                                .set_error("请输入项目名称");
                        },
                    );
                    return;
                }
                ProjectSelection::WebProjectName(name)
            }
            ProjectSelectionPurpose::Open => {
                let selected = self
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(self.ids.project_list, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<ListView>()
                            .expect("project-list must reference ListView")
                            .selected()
                    })
                    .flatten();
                let Some(project) = selected.and_then(|selected| {
                    self.web_project_items
                        .iter()
                        .find(|(item, _)| *item == selected)
                        .map(|(_, project)| *project)
                }) else {
                    self.declarative.view_model_mut().insert(
                        "project.dialog-message".into(),
                        UiValue::Text("请选择一个项目".into()),
                    );
                    self.declarative.apply_bindings();
                    return;
                };
                ProjectSelection::WebProject(project)
            }
        };
        self.close_web_project_dialog();
        let command = match purpose {
            ProjectSelectionPurpose::Create => CellEditorCommand::NewProject,
            ProjectSelectionPurpose::Open => CellEditorCommand::OpenProject,
        };
        let mut context = self.command_context();
        match purpose {
            ProjectSelectionPurpose::Create => context.new_project = Some(selection),
            ProjectSelectionPurpose::Open => context.open_project = Some(selection),
        }
        if let CellEditorCommandExecution::Completed(outcome) =
            self.commands
                .execute(command, context, &mut self.project_controller)
        {
            self.apply_project_outcome(outcome);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn close_web_project_dialog(&mut self) {
        self.project_dialog = None;
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_modal,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Modal>()
                    .expect("project-modal must reference Modal")
                    .set_visible(false);
            },
        );
    }

    fn persist_browser_state(&mut self) {
        if let Some(state) =
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.project_browser, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectBrowser>()
                        .expect("project-browser id must reference ProjectBrowser")
                        .snapshot()
                })
        {
            if self.project_controller.update_browser_projection(&state) {
                // Replacing Browser source data clears its external authorization even when
                // the Scene and viewport have not changed. Renew it for the new directory.
                self.scene_drop_configuration = None;
                let model = self.project_controller.model().clone();
                self.declarative.runtime_mut().scene_mut().with_widget_mut(
                    self.ids.project_browser,
                    |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<ProjectBrowser>()
                            .expect("project-browser id must reference ProjectBrowser")
                            .set_model(model)
                            .expect("directory query must form a valid browser model");
                    },
                );
            }
            if let Some(warning) = self.project_controller.save_browser_state(&state) {
                self.apply_project_outcome(warning);
            }
        }
    }
}

impl Default for CellEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl CellEditor {
    fn delete_requested(&self, input: &eui::UiInputFrame) -> bool {
        if self.input_state.delete {
            return true;
        }
        #[cfg(test)]
        return input.delete_count() > 0;
        #[cfg(not(test))]
        {
            let _ = input;
            false
        }
    }
    fn rename_requested(&self, input: &eui::UiInputFrame) -> bool {
        if self.input_state.rename {
            return true;
        }
        #[cfg(test)]
        return input.rename_requested();
        #[cfg(not(test))]
        {
            let _ = input;
            false
        }
    }
    fn duplicate_requested(&self, input: &eui::UiInputFrame) -> bool {
        if self.input_state.duplicate {
            return true;
        }
        #[cfg(test)]
        return input.duplicate_requested();
        #[cfg(not(test))]
        {
            let _ = input;
            false
        }
    }

    fn process_ui_navigation(&mut self, input: &InputFrame) {
        if !self.editor_area_visible() || !self.project_controller.ui_editor_active() {
            return;
        }
        let Some(point) = input.pointer_position() else {
            return;
        };
        if !self.author_views.canvas_point_available(point) {
            return;
        }
        if self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .topmost_blocking(point)
            .is_some()
        {
            return;
        }
        let pinch = input.axis1d("ui.canvas.zoom_pinch");
        if pinch.abs() > f32::EPSILON {
            let factor = (1.0 + pinch).clamp(0.5, 1.5);
            self.author_views.zoom_canvas_at(point, factor);
        }
    }
}

impl EuiApplication for CellEditor {
    fn init() -> Self {
        Self::new()
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn input_config() -> InputConfig {
        CellEditorCommandRegistry::new().input_config()
    }

    fn input_config_source() -> Option<&'static str> {
        Some(CellEditorCommandRegistry::input_config_source())
    }

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
        if self.scene_run.active() {
            self.input_state = EditorInputState::default();
            return;
        }
        self.input_state = EditorInputState {
            delete: input.just_triggered("editor.delete"),
            rename: input.just_triggered("editor.rename"),
            duplicate: input.just_triggered("editor.duplicate"),
        };
        self.author_views
            .set_input_actions(crate::ui_author_view::UiAuthorInputActions {
                author_shortcuts_managed: true,
                confirm: input.just_triggered("editor.confirm"),
                cancel: input.just_triggered("editor.cancel"),
                delete: input.just_triggered("editor.delete"),
                navigate_up: input.just_triggered("editor.navigate_up"),
                navigate_down: input.just_triggered("editor.navigate_down"),
                navigate_home: input.just_triggered("editor.navigate_home"),
                navigate_end: input.just_triggered("editor.navigate_end"),
            });
        self.blueprint_views
            .set_input_actions(crate::blueprint_surface::BlueprintInputActions {
                author_shortcuts_managed: true,
                disconnect: input.active("blueprint.disconnect"),
                confirm: input.just_triggered("editor.confirm"),
                cancel: input.just_triggered("editor.cancel"),
                delete: input.just_triggered("editor.delete"),
                navigate_up: input.just_triggered("editor.navigate_up"),
                navigate_down: input.just_triggered("editor.navigate_down"),
                navigate_home: input.just_triggered("editor.navigate_home"),
                navigate_end: input.just_triggered("editor.navigate_end"),
            });
        self.hierarchy_views
            .set_cancel_requested(input.just_triggered("editor.cancel"));
        self.process_ui_navigation(input);
        self.process_blueprint_navigation(input);
        self.queue_basic_input(input);
        let Some(command) = self.commands.triggered_command(input) else {
            return;
        };
        if self.text_editor_focused()
            && matches!(
                command,
                crate::command::CellEditorCommand::Undo
                    | crate::command::CellEditorCommand::Redo
                    | crate::command::CellEditorCommand::Cut
                    | crate::command::CellEditorCommand::Copy
                    | crate::command::CellEditorCommand::Paste
            )
        {
            return;
        }
        if matches!(
            command,
            CellEditorCommand::Cut | CellEditorCommand::Copy | CellEditorCommand::Paste
        ) && !self.project_browser_write_context_active()
        {
            return;
        }
        self.execute_command_id(command.id());
    }

    fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        let mut demand = if self.scene_run.active() {
            eui_winit::FrameDemand {
                cpu_preparation_pending: self.scene_run.view.cpu_preparation_pending(),
                budget_deferred: self.scene_run.view.budget_deferred(),
                ..Default::default()
            }
        } else if self.editor_area_visible() {
            self.editor_documents
                .scene_gpu_frame_demand(&self.declarative)
        } else {
            Default::default()
        };
        let thumbnail = self.asset_thumbnail_host.frame_demand();
        demand.gpu_readback_pending = thumbnail.gpu_readback_pending;
        demand.gpu_readback_generation = self.asset_thumbnail_host.readback_ticket().unwrap_or(0);
        if !self.scene_run.active() && self.thumbnail_activity.allows_background_work() {
            demand.cpu_preparation_pending |= thumbnail.cpu_preparation_pending;
            demand.budget_deferred |= thumbnail.budget_deferred;
        }
        demand
    }

    fn needs_continuous_redraw(&self) -> bool {
        if self.package_picker.is_pending() {
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        if self.project_import_picker.is_pending() {
            return true;
        }
        if self.scene_run.active() {
            return self.scene_run.needs_frame() || self.project_controller.needs_background_poll();
        }
        self.blueprint_run.is_running()
            || self.editor_documents.scene_animation_playing()
            || self.basic_edits.needs_frame()
            || self.author_views.pan_inertia_active()
            || self.blueprint_views.pan_inertia_active()
            || self.editor_documents.scene_camera_inertia_active()
            || self.editor_documents.material_feedback_pending()
            || self.editor_documents.model_animation_active()
            || self.project_controller.needs_background_poll()
            || self.pending_preview_status.is_some()
            || self.scene_gltf_picker.is_pending()
            || self.effect_picker.is_pending()
            || self.image_picker.is_pending()
            || self.gaussian_picker.is_pending()
    }

    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        if self.platform.supports_native_menu() {
            self.commands
                .groups()
                .iter()
                .map(|group| {
                    let context = self.command_context();
                    NativeMenuGroup::new(
                        group.title,
                        group
                            .commands
                            .iter()
                            .filter(|command| **command != CellEditorCommand::ImportProject)
                            .map(|command| {
                                let mut item = NativeMenuItem::new(command.id(), command.title())
                                    .with_enabled(self.command_enabled(*command, &context));
                                if let Some(accelerator) = command.accelerator() {
                                    item = item.with_accelerator(accelerator);
                                }
                                item
                            }),
                    )
                })
                .collect()
        } else {
            Vec::new()
        }
    }

    fn handle_native_menu_command(&mut self, command: &str) -> bool {
        self.execute_command_id(command)
    }

    fn clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        self.author_views
            .clipboard_context()
            .or_else(|| {
                let scene = self.declarative.runtime().scene();
                scene
                    .clipboard_offer()
                    .map(|(target, snapshot)| (scene.clipboard_session(), target, snapshot))
            })
            .or_else(|| self.basic_clipboard_context())
    }
    fn complete_clipboard(&mut self, completion: eui::ClipboardCompletion) {
        if self.basic_edits.accepts(&completion) {
            self.basic_edits.complete(completion);
        } else if completion.session == self.declarative.runtime().scene().clipboard_session() {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .complete_clipboard(completion);
        } else {
            self.author_views.complete_clipboard(completion);
        }
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(progress) = self.project_import_picker.take_progress() {
                self.with_workbench_mut(|w| w.chrome_mut().status_left = progress);
            }
            if let Some(result) = self.project_import_picker.poll() {
                match result {
                    Ok(Some(request)) => {
                        let outcome = self.project_controller.import_local_project(request);
                        self.project_import_running =
                            self.project_controller.has_pending_operation();
                        self.show_scene_import_message(
                            &outcome.status,
                            eui::MessageKind::Info,
                            true,
                        );
                        self.apply_project_outcome(outcome);
                    }
                    Ok(None) => self.show_scene_import_message(
                        "已取消项目导入",
                        eui::MessageKind::Info,
                        false,
                    ),
                    Err(error) => {
                        self.show_scene_import_message(error, eui::MessageKind::Error, true)
                    }
                }
            }
        }
        self.update_scene_run(input.delta_seconds());
        if self.scene_run.active() {
            if let Some(outcome) = self.project_controller.poll_async() {
                self.apply_project_outcome(outcome);
            }
            if let Some(result) = self.asset_thumbnail_host.poll() {
                self.project_controller
                    .accept_asset_thumbnail_result(result);
            }
            self.sync_scene_run_toolbar();
            return self
                .declarative
                .runtime_mut()
                .update_with_input(size, input);
        }
        if let Some(demand) = self.editor_documents.active_scene_display_demand() {
            self.project_controller.set_scene_resource_demand(demand);
        }
        self.editor_documents
            .flush_material_feedback(&mut self.declarative);
        self.thumbnail_activity.observe(input);
        let delta_seconds = input.delta_seconds();
        if let Err(error) = self.editor_documents.tick_scene_animation(delta_seconds) {
            self.set_scene_preview_error(Some(error));
        }
        self.editor_documents
            .tick_model_animations(&mut self.declarative, delta_seconds);
        self.editor_documents
            .sync_scene_playback_widgets(&mut self.declarative);
        self.editor_documents
            .sync_scene_display_widgets(&mut self.declarative);
        self.author_views.tick_pan_inertia(delta_seconds);
        self.blueprint_views
            .tick_pan_inertia(self.declarative.runtime_mut().scene_mut(), delta_seconds);
        self.editor_documents
            .tick_scene_camera_inertia(&self.declarative, delta_seconds);
        let scene_input = crate::editor_input::scene_frame_input(input);
        self.editor_documents.begin_scene_input();
        if scene_input.primary_pressed && self.editor_area_visible() {
            if let Some((project, asset)) = input
                .pointer_position()
                .and_then(|point| self.editor_documents.document_at(&self.declarative, point))
            {
                if self
                    .project_controller
                    .active_document()
                    .is_none_or(|(id, _)| id != asset)
                {
                    let outcome = self.project_controller.open_document(project, asset);
                    self.inspector_owner =
                        if self
                            .project_controller
                            .active_document()
                            .is_some_and(|(_, kind)| {
                                matches!(
                                    kind,
                                    crate::editor_registry::EditorKind::Asset
                                        | crate::editor_registry::EditorKind::Material
                                        | crate::editor_registry::EditorKind::Model
                                        | crate::editor_registry::EditorKind::Effect
                                )
                            })
                        {
                            InspectorOwner::Project(ProjectBrowserEntryRef {
                                source_id: "project".into(),
                                entry_key: asset.to_string(),
                            })
                        } else {
                            InspectorOwner::Editor
                        };
                    self.apply_project_outcome(outcome);
                }
            }
        }
        if input.cancel_requested() || input.window_focused() == Some(false) {
            self.blueprint_palette.cancel();
            self.editor_documents.cancel_scene_gestures();
            self.hierarchy_views
                .cancel(self.declarative.runtime_mut().scene_mut());
        }
        self.sync_blueprint_runtime(f64::from(input.delta_seconds()));
        self.scene_ui.begin_input(scene_input);
        if let Some(status) = self.pending_preview_status.take() {
            self.apply_project_outcome(crate::scene_ui::status(status));
        }
        if let Some(outcome) = self.project_controller.poll_async() {
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.asset_thumbnail_host.poll() {
            self.completed_asset_thumbnail = Some(result);
        }
        if !self.project_controller.has_pending_operation()
            && let Some(result) = self.completed_asset_thumbnail.take()
        {
            if self
                .project_controller
                .accept_asset_thumbnail_result(result)
            {
                self.refresh_scene_ui();
                self.declarative.apply_bindings();
            }
        }
        if !self.project_controller.has_pending_operation()
            && self.asset_thumbnail_host.allows_background_work()
            && !self.editor_documents.scene_camera_inertia_active()
        {
            self.project_controller
                .request_asset_thumbnail_cache_lookup();
        }
        if self.thumbnail_activity.allows_background_work()
            && !self.project_controller.has_pending_operation()
            && self.asset_thumbnail_host.allows_background_work()
            && !self.editor_documents.scene_camera_inertia_active()
        {
            self.project_controller.request_idle_asset_thumbnail();
            if let Some((key, snapshot)) = self.project_controller.take_ready_asset_thumbnail() {
                if let Err(message) = self.asset_thumbnail_host.start(key.clone(), snapshot) {
                    self.project_controller.accept_asset_thumbnail_result(
                        crate::asset_thumbnail::ThumbnailResult {
                            key,
                            result: Err(message),
                        },
                    );
                    self.refresh_scene_ui();
                }
            }
        }
        #[cfg(feature = "scene-demo")]
        if self.scene_demo_request.is_some()
            && self.project_controller.project_service_ready()
            && !self.project_controller.has_pending_operation()
        {
            let request = self
                .scene_demo_request
                .take()
                .expect("pending demo request");
            let outcome = self.project_controller.create_scene_demo(request);
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.image_picker.poll() {
            let outcome = match result {
                Ok(Some(selected)) => self.project_controller.import_selected_images(selected),
                Ok(None) => crate::scene_ui::status("已取消导入图片"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        if !self.package_picker.is_pending() {
            if let Some(bytes) = self.project_controller.take_package_export() {
                self.package_picker.save(bytes);
            }
        }
        if let Some(result) = self.package_picker.poll() {
            use crate::resource_package_picker::PackageFileResult;
            let outcome = match result {
                Ok(PackageFileResult::Import(Some(selected))) => {
                    self.project_controller.import_resource_package(selected)
                }
                Ok(PackageFileResult::Import(None)) => crate::scene_ui::status("已取消导入资源包"),
                Ok(PackageFileResult::Saved(true)) => {
                    crate::scene_ui::status(if cfg!(target_arch = "wasm32") {
                        "已请求浏览器下载资源包"
                    } else {
                        "资源包已保存到项目外"
                    })
                }
                Ok(PackageFileResult::Saved(false)) => crate::scene_ui::status("已取消导出资源包"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.gaussian_picker.poll() {
            let outcome = match result {
                Ok(Some(mut selected)) => {
                    let file = selected.files.remove(0);
                    self.project_controller.import_gaussian_file(
                        selected.project,
                        selected.destination,
                        file.name,
                        file.bytes,
                    )
                }
                Ok(None) => crate::scene_ui::status("已取消导入高斯模型"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.effect_picker.poll() {
            let outcome = match result {
                Ok(Some(file)) => self.project_controller.import_effect_descriptor(
                    file.project,
                    file.destination,
                    file.name,
                    file.bytes,
                    Default::default(),
                ),
                Ok(None) => crate::scene_ui::status("已取消特效导入"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.scene_gltf_picker.poll() {
            let outcome = match result {
                Ok(Some(file))
                    if self.project_controller.current_project_id() == Some(file.project) =>
                {
                    self.project_controller
                        .scene_import_source_into(file.source, file.destination)
                }
                Ok(Some(_)) => crate::scene_ui::status("项目已改变，未导入此前选择的文件"),
                Ok(None) => crate::scene_ui::status("已取消导入"),
                Err(error) => crate::scene_ui::status(error),
            };
            if outcome.status.starts_with("正在导入 glTF") {
                self.scene_import_feedback_pending = true;
                self.show_scene_import_message(
                    "正在导入 3D 资源，完成后会显示结果…",
                    eui::MessageKind::Loading,
                    true,
                );
            } else if outcome.error_code.is_some() {
                self.show_scene_import_message(
                    outcome.status.clone(),
                    eui::MessageKind::Error,
                    true,
                );
            }
            self.apply_project_outcome(outcome);
        }
        if input.cancel_requested() || input.window_focused() == Some(false) {
            self.refresh_scene_ui();
        }
        let focused = self.declarative.runtime().scene().focused_widget();
        if self.delete_requested(input)
            && self.author_target().is_none()
            && focused
                .is_some_and(|id| id == self.scene_ui.hierarchy || id == self.scene_ui.viewport)
        {
            self.handle_scene_command("scene-delete");
        }
        let browser_shortcut = if self.rename_requested(input) {
            Some(ProjectBrowserShortcut::Rename)
        } else if self.duplicate_requested(input) {
            Some(ProjectBrowserShortcut::Duplicate)
        } else if self.delete_requested(input) {
            Some(ProjectBrowserShortcut::Delete)
        } else {
            None
        };
        let shortcut_action =
            browser_shortcut.and_then(|shortcut| self.project_browser_shortcut_action(shortcut));
        if let Some(action) = shortcut_action {
            self.handle_browser_action(action);
        }
        if input.cancel_requested() {
            let cancelled_rename = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(self.ids.project_browser, |widget| {
                    let browser = widget
                        .as_any_mut()
                        .downcast_mut::<ProjectBrowser>()
                        .expect("project-browser id must reference ProjectBrowser");
                    let cancelled_rename = browser.rename_target().is_some();
                    browser.cancel_rename();
                    browser.cancel_drag();
                    cancelled_rename
                })
                .unwrap_or(false);
            if cancelled_rename {
                self.with_workbench_mut(|workbench| {
                    workbench.chrome_mut().status_left = "已取消重命名".into();
                });
            }
        }
        let point = input.pointer_position().filter(|p| {
            self.editor_area_visible()
                && self.blueprint_views.canvas_hit(*p).is_some()
                && self
                    .editor_documents
                    .canvas_point_available(&self.declarative, *p)
                && self
                    .declarative
                    .runtime()
                    .scene()
                    .overlay_manager()
                    .topmost_blocking(*p)
                    .is_none()
        });
        let disconnect_cursor = self.blueprint_views.update_disconnect_cursor(point);
        self.sync_scene_run_toolbar();
        let mut frame = self
            .declarative
            .runtime_mut()
            .update_with_input(size, input);
        let cursor_visible = disconnect_cursor == Some(eui::CursorIcon::Hidden);
        if cursor_visible || self.disconnect_cursor_visible {
            frame.cursor_icon = Some(if cursor_visible {
                eui::CursorIcon::Hidden
            } else {
                eui::CursorIcon::Default
            });
        }
        self.disconnect_cursor_visible = cursor_visible;
        let node_cursor = self
            .blueprint_views
            .node_drag_cursor(self.declarative.runtime().scene());
        if let Some(cursor) = node_cursor {
            frame.cursor_icon = Some(cursor);
        } else if self.node_drag_cursor_visible
            && frame.cursor_icon.is_none_or(|cursor| {
                matches!(
                    cursor,
                    eui::CursorIcon::Grabbing | eui::CursorIcon::Crosshair
                )
            })
        {
            // A receipt, owner switch or focus loss can cancel without a pointer Move.
            frame.cursor_icon = Some(eui::CursorIcon::Default);
        }
        self.node_drag_cursor_visible = node_cursor.is_some();
        self.editor_documents.validate_scene_gestures(
            &self.declarative,
            &self.project_controller,
            self.preview_error.is_some(),
        );
        let hover = crate::editor_input::scene_hover_probe(
            input,
            self.declarative.runtime().scene().is_window_focused(),
        )
        .filter(|_| {
            self.editor_area_visible()
                && self.preview_error.is_none()
                && self.project_controller.scene_error().is_none()
                && !self.project_controller.has_pending_author_operation()
        });
        self.editor_documents
            .update_scene_hover(&self.declarative, hover);
        self.author_views.merge_platform_frame(&mut frame);
        self.basic_edits.merge_frame(&mut frame);
        self.author_views
            .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
        frame
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        if let Some(output) = self.scene_run_frame(&frame, size) {
            return output;
        }
        let mut changed = self.declarative.capture_bindings(&frame);
        changed |= self.process_author_actions();
        for edit in self.blueprint_views.take_edit_actions() {
            self.apply_blueprint_action(edit);
            changed = true;
        }
        for drop in self.blueprint_palette.take_drops() {
            let current = self.blueprint_views.canvas_geometry();
            if self.editor_area_visible()
                && current == Some(drop.geometry)
                && self.project_controller.blueprint_edit_context() == Some(drop.context)
            {
                let point = drop
                    .point
                    .unwrap_or_else(|| (drop.geometry.bounds.min + drop.geometry.bounds.max) * 0.5);
                if !self
                    .editor_documents
                    .canvas_point_available(&self.declarative, point)
                {
                    continue;
                }
                if let Some(position) = drop.geometry.screen_to_document(point) {
                    self.apply_blueprint_action(crate::blueprint_actions::BlueprintEditAction {
                        context: drop.context,
                        kind: crate::blueprint_actions::BlueprintEditKind::Create {
                            template: drop.template,
                            position,
                        },
                    });
                    changed = true;
                }
            }
        }
        for node in self.blueprint_views.take_actions() {
            self.inspector_owner = InspectorOwner::Editor;
            let outcome = self.project_controller.blueprint_select_node(node);
            self.apply_project_outcome(outcome);
            changed = true;
        }
        for (nodes, primary) in self.blueprint_views.take_selection_actions() {
            self.inspector_owner = InspectorOwner::Editor;
            let outcome = self
                .project_controller
                .blueprint_select_nodes(nodes, primary);
            self.apply_project_outcome(outcome);
            changed = true;
        }
        let mut ui_inspector_changed = false;
        for action in &frame.actions {
            if self.ui_inspector_rows.handle_action(
                action,
                &self.author_views,
                &mut self.declarative,
            ) {
                ui_inspector_changed = true;
                changed = true;
                continue;
            }
            if self.blueprint_inspector_rows.handle_action(
                action,
                &self.blueprint_views,
                &mut self.declarative,
            ) {
                changed = true;
                continue;
            }
            if self.blueprint_views.handle_action(action) {
                changed = true;
                continue;
            }
            if self
                .hierarchy_views
                .handle_action(action, self.declarative.runtime().scene())
            {
                self.process_hierarchy_actions();
                changed = true;
                continue;
            }

            if self
                .blueprint_palette
                .handle_action(action, self.declarative.runtime_mut().scene_mut())
            {
                changed = true;
                continue;
            }

            let tool_action = self
                .editor_documents
                .active_scene_ids()
                .map(|ids| ids.tools)
                .and_then(|id| {
                    self.declarative
                        .runtime()
                        .scene()
                        .with_widget(id, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<eui_components::ViewportTools>()
                                .and_then(|tools| {
                                    eui_components::FloatingToolPanelAction::from_ui(
                                        action,
                                        tools.panel_id(),
                                    )
                                })
                        })
                        .flatten()
                });
            if let Some(tool_action) = tool_action {
                if matches!(
                    tool_action,
                    eui_components::FloatingToolPanelAction::Committed(_)
                ) {
                    self.persist_scene_tool_state();
                }
                changed = true;
                continue;
            }

            if let Some(outcome) = self.editor_documents.action(
                &mut self.declarative,
                &mut self.project_controller,
                action,
            ) {
                self.inspector_owner = InspectorOwner::Editor;
                if let Some((asset, kind)) = self.project_controller.active_document() {
                    if matches!(
                        kind,
                        crate::editor_registry::EditorKind::Asset
                            | crate::editor_registry::EditorKind::Material
                            | crate::editor_registry::EditorKind::Model
                            | crate::editor_registry::EditorKind::Effect
                    ) {
                        self.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
                            source_id: "project".into(),
                            entry_key: asset.to_string(),
                        });
                    } else {
                        self.show_hierarchy(kind);
                    }
                }
                self.apply_project_outcome(outcome);
                changed = true;
                continue;
            }

            if self
                .scene_ui
                .transform_action(action, &self.project_controller)
            {
                changed = true;
                continue;
            }
            if let Some(result) = self
                .scene_ui
                .material_action(action, &mut self.project_controller)
            {
                self.apply_project_outcome(result);
                changed = true;
                continue;
            }
            if let Some(entity) = self.scene_ui.hierarchy_action(action) {
                self.inspector_owner = InspectorOwner::Editor;
                let result = self.project_controller.select_scene_entity(entity);
                self.apply_project_outcome(result);
                changed = true;
                continue;
            }
            if let Some(result) = self
                .editor_documents
                .scene_display_action(&mut self.declarative, action)
            {
                match result {
                    Ok(demand) => {
                        self.project_controller.set_scene_resource_demand(demand);
                    }
                    Err(error) => self.apply_project_outcome(crate::scene_ui::status(error)),
                }
                changed = true;
                continue;
            }
            if let Some(result) = self
                .editor_documents
                .scene_playback_action(&mut self.declarative, action)
            {
                if let Err(error) = result {
                    self.apply_project_outcome(crate::scene_ui::status(error));
                }
                changed = true;
                continue;
            }
            if self.editor_documents.preview_action(
                &mut self.declarative,
                &mut self.project_controller,
                action,
            ) {
                changed = true;
                continue;
            }
            if let Some((asset, command)) = self.editor_documents.command_for(action) {
                if self
                    .project_controller
                    .active_document()
                    .is_some_and(|(id, _)| id == asset)
                {
                    if command.starts_with("blueprint-") {
                        self.handle_blueprint_command(command);
                    } else {
                        self.handle_scene_command(command);
                    }
                }
                changed = true;
                continue;
            }
            if let Some(outcome) = self.editor_documents.scene_gesture_action(
                &self.declarative,
                &mut self.project_controller,
                action,
                self.preview_error.is_some(),
            ) {
                if outcome == ProjectControllerOutcome::default() {
                    self.refresh_scene_ui();
                } else {
                    self.apply_project_outcome(outcome);
                }
                changed = true;
                continue;
            }
            if let Some(result) = self.editor_documents.pick_action(&self.declarative, action) {
                let selection = self.editor_documents.active_scene_ids().and_then(|ids| {
                    eui_components::ImageViewportAction::from_ui(action, ids.viewport)
                });
                match result {
                    Ok(Some(entity)) => {
                        self.inspector_owner = InspectorOwner::Editor;
                        let mut entities = self.project_controller.scene_selected_entities();
                        match selection {
                            Some(eui_components::ImageViewportAction::ActivateToggle(_)) => {
                                if let Some(index) = entities.iter().position(|id| *id == entity) {
                                    entities.remove(index);
                                } else {
                                    entities.push(entity);
                                }
                            }
                            Some(eui_components::ImageViewportAction::ActivateAdd(_)) => {
                                if !entities.contains(&entity) {
                                    entities.push(entity);
                                }
                            }
                            _ => entities = vec![entity],
                        }
                        self.editor_documents.cancel_scene_gestures();
                        let primary = entities
                            .contains(&entity)
                            .then_some(entity)
                            .or_else(|| entities.last().copied());
                        let outcome = self
                            .project_controller
                            .select_scene_entities(entities, primary);
                        self.apply_project_outcome(outcome);
                    }
                    Ok(None) => {
                        self.editor_documents.cancel_scene_gestures();
                        let outcome = self.project_controller.clear_scene_selection();
                        self.apply_project_outcome(outcome);
                    }
                    Err(error) => self.apply_project_outcome(crate::scene_ui::status(error)),
                }
                changed = true;
                continue;
            }
            if let Some(result) = self
                .editor_documents
                .camera_action(&mut self.declarative, action)
            {
                match result {
                    Ok(true) => {
                        self.inspector_owner = InspectorOwner::Editor;
                        self.refresh_scene_ui();
                    }
                    Ok(false) => {}
                    Err(error) => self.apply_project_outcome(crate::scene_ui::status(error)),
                }
                changed = true;
                continue;
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
                && command.starts_with("ui-author-")
            {
                let outcome = match command.as_str() {
                    "ui-author-migrate" => self.project_controller.ui_migrate_layout(),
                    "ui-author-save" => self.project_controller.ui_save(),
                    "ui-author-refresh" => self.project_controller.ui_refresh(),
                    _ => continue,
                };
                self.apply_project_outcome(outcome);
                changed = true;
                continue;
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
                && command.starts_with("scene-")
            {
                self.handle_scene_command(&command);
                changed = true;
                continue;
            }
            #[cfg(target_arch = "wasm32")]
            if action.source == self.ids.project_dialog_cancel
                && action.kind == UiActionKind::Activated
            {
                self.close_web_project_dialog();
                changed = true;
                continue;
            }
            #[cfg(target_arch = "wasm32")]
            if action.source == self.ids.project_dialog_confirm
                && action.kind == UiActionKind::Activated
            {
                self.confirm_web_project_dialog();
                changed = true;
                continue;
            }
            #[cfg(target_arch = "wasm32")]
            if action.source == self.ids.project_modal && action.kind == UiActionKind::Dismissed {
                self.project_dialog = None;
                changed = true;
                continue;
            }
            if action.source == self.ids.title_menu
                && action.kind == UiActionKind::Activated
                && let UiActionValue::Text(command) = &action.value
            {
                changed |= self.execute_command_id(command);
                continue;
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
                && command.starts_with("editor-")
            {
                self.handle_editor_command(&command);
                changed = true;
            }
            for browser_action in self.browser_actions(action) {
                self.handle_browser_action(browser_action);
                changed = true;
            }
            if action.source == self.ids.activity_bar
                && let UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(value)),
                    ..
                } = &action.value
            {
                if matches!(
                    action.kind,
                    UiActionKind::SelectionChanged | UiActionKind::Expanded
                ) {
                    self.structure_editor = match value.as_str() {
                        "scene-hierarchy-view" => Some(crate::editor_registry::EditorKind::Scene),
                        "ui-hierarchy-view" => Some(crate::editor_registry::EditorKind::Ui),
                        "blueprint-hierarchy-view" => {
                            Some(crate::editor_registry::EditorKind::Blueprint)
                        }
                        _ => self.structure_editor,
                    };
                }
                if value == "project"
                    && matches!(
                        action.kind,
                        UiActionKind::SelectionChanged
                            | UiActionKind::Expanded
                            | UiActionKind::Collapsed
                    )
                {
                    self.handle_project_activity_action(action.kind);
                    self.sync_command_states();
                    changed = true;
                } else if action.kind == UiActionKind::SelectionChanged
                    && (value == "user" || value == "settings")
                {
                    changed |= self.reset_global_activity();
                }
            }
        }
        if ui_inspector_changed {
            changed |= self.process_author_actions();
            let ui_owner = self
                .project_controller
                .current_project_id()
                .zip(self.project_controller.active_ui_asset());
            self.ui_inspector_rows
                .sync(&mut self.declarative, &self.author_views, ui_owner)
                .expect("UI Inspector action rows must reconcile");
        }
        for edit in self.blueprint_views.take_edit_actions() {
            self.apply_blueprint_action(edit);
            changed = true;
        }
        changed |= self.process_hierarchy_actions();
        if let Some(result) = self.scene_ui.finish_transform(&mut self.project_controller) {
            self.inspector_owner = InspectorOwner::Editor;
            self.apply_project_outcome(result);
            changed = true;
        }
        changed |= self.process_basic_edits();
        changed |= self.editor_documents.reflow(&mut self.declarative);
        if self.refresh_visible_images() {
            self.refresh_scene_ui();
            changed = true;
        }
        self.refresh_scene_drop_target();
        changed |= self.sync_scene_run_toolbar();
        let mesh_changed = changed || frame.mesh_changed;
        let mesh = if changed {
            self.declarative.apply_bindings();
            self.declarative.runtime_mut().render(size)
        } else {
            frame.mesh
        };
        self.sync_blueprint_palette();
        self.sync_basic_clipboard_offer();
        FrameOutput::new(mesh, mesh_changed)
    }

    fn window_chrome_hit_test(&self, position: Vec2, _window_size: Vec2) -> WindowChromeHitTest {
        if self.platform.supports_title_bar_overlay() && self.title_bar_drag_region(position) {
            WindowChromeHitTest::DragRegion
        } else {
            WindowChromeHitTest::Client
        }
    }

    fn encode_gpu_frame(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) {
        self.asset_thumbnail_host
            .set_device_resources(frame.context.device_resources().clone());
        if self.encode_scene_run(frame) {
            return;
        }
        if self.editor_area_visible() {
            match self.editor_documents.encode_gpu(&self.declarative, frame) {
                Ok(true) => self.set_scene_preview_error(None),
                Ok(false) => {}
                Err(error) => self.set_scene_preview_error(Some(error)),
            }
        } else {
            self.editor_documents.release_unused_material_images(frame);
        }
        if self.thumbnail_activity.allows_background_work()
            && !self.project_controller.has_pending_author_operation()
            && !self.editor_documents.scene_camera_inertia_active()
        {
            if let Err(error) = self.asset_thumbnail_host.encode_pending(frame) {
                log::warn!("thumbnail preparation deferred: {error}");
            }
        }
    }
}

impl CellEditorIds {
    fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "CellEditor".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            application_layers: id("application-layers")?,
            effect_binding_modal: id("effect-binding-modal")?,
            workbench: id("workbench")?,
            activity_bar: id("activity-bar")?,
            primary_side_bar: id("primary-side-bar")?,
            secondary_side_bar: id("secondary-side-bar")?,
            panel: id("panel-host")?,
            project_browser: id("project-browser")?,
            editor_focus_target: id("editor-document-grid")?,
            title_menu: id("title-menu")?,
            project_modal: id("project-modal")?,
            project_name_input: id("project-name-input")?,
            project_list: id("project-list")?,
            project_dialog_cancel: id("project-dialog-cancel")?,
            project_dialog_confirm: id("project-dialog-confirm")?,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/scene_tests.rs"]
mod scene_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/document_tabs_tests.rs"]
mod document_tabs_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/scene_drop_tests.rs"]
mod scene_drop_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn model_import_completion_keeps_an_accessible_message_after_bindings() {
        use super::*;
        let mut app = CellEditor::new();
        let id = app
            .declarative
            .output()
            .id("project-import-messages")
            .unwrap();
        app.scene_import_feedback_pending = true;
        app.apply_project_outcome(ProjectControllerOutcome {
            status: "导入 glTF · Revision 3".into(),
            scene_import_completed: true,
            ..Default::default()
        });
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let host = widget
                    .as_any()
                    .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                    .unwrap();
                let item = host.message.items().back().unwrap();
                assert_eq!(item.kind(), eui::MessageKind::Success);
                assert_eq!(item.content(), "3D 资源导入完成，已加入项目文件夹");
                assert_eq!(item.remaining(), None);
            })
            .unwrap();

        app.scene_import_feedback_pending = true;
        app.apply_project_outcome(ProjectControllerOutcome {
            status: "模型描述无效".into(),
            scene_import_completed: true,
            error_code: Some(crate::project_controller::ProjectControllerErrorCode::Import),
            ..Default::default()
        });
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let host = widget
                    .as_any()
                    .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                    .unwrap();
                let item = host.message.items().back().unwrap();
                assert_eq!(item.kind(), eui::MessageKind::Error);
                assert_eq!(item.content(), "模型描述无效");
                assert_eq!(item.remaining(), None);
            })
            .unwrap();
    }

    #[test]
    fn any_retained_text_input_blocks_project_edit_shortcuts() {
        use eui::Widget;
        let mut app = CellEditor::new();
        let input = TextInput::new();
        let id = input.id();
        assert_ne!(id, app.ids.project_name_input);
        let mut scene = eui::UiScene::new(input);
        scene.request_focus(id);
        scene.update(Vec2::new(200., 50.), eui::UiInput::default());
        *app.declarative.runtime_mut().scene_mut() = scene;
        assert!(app.text_editor_focused());
        for command in [
            CellEditorCommand::Undo,
            CellEditorCommand::Redo,
            CellEditorCommand::Cut,
            CellEditorCommand::Copy,
            CellEditorCommand::Paste,
        ] {
            assert!(!app.command_enabled(command, &CellEditorCommandContext::default()));
        }
    }
    use super::*;
    use crate::command::ProjectSelection;
    use crate::project_picker::{FixedProjectPicker, ProjectSelectionResult};
    use eui::{ApplicationLayerHost, ListView, Menu, Modal, TextInput, UiAction};
    use eui_components::{ActivityGroup, ActivityTarget, SideBarHost, WorkbenchPanelPosition};
    use eui_winit::PlatformKind;

    fn install_selected_project_asset(app: &mut CellEditor) {
        let actions = app
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(app.ids.project_browser, |widget| {
                let browser = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .unwrap();
                let mutable = eui_components::ProjectExplorerCapabilities {
                    rename: true,
                    duplicate: true,
                    delete: true,
                    ..eui_components::ProjectExplorerCapabilities::default()
                };
                browser
                    .set_model(eui_components::ProjectExplorerModel {
                        state: eui_components::ProjectExplorerState::Ready,
                        title: "PROJECT".into(),
                        items: vec![
                            eui_components::ProjectExplorerItem {
                                key: "root".into(),
                                parent_key: None,
                                label: "Demo.cell".into(),
                                secondary: None,
                                tooltip: None,
                                kind: eui_components::ProjectExplorerItemKind::ProjectRoot,
                                state: eui_components::ProjectExplorerItemState::Clean,
                                capabilities: mutable,
                            },
                            eui_components::ProjectExplorerItem {
                                key: "asset".into(),
                                parent_key: Some("root".into()),
                                label: "Demo.cellscene".into(),
                                secondary: Some("Scene".into()),
                                tooltip: None,
                                kind: eui_components::ProjectExplorerItemKind::Scene,
                                state: eui_components::ProjectExplorerItemState::Clean,
                                capabilities: mutable,
                            },
                        ],
                        ..eui_components::ProjectExplorerModel::default()
                    })
                    .unwrap();
                let selection =
                    UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged)
                        .with_value(UiActionValue::Selection {
                            index: 0,
                            key: Some(UiSelectionKey::Text("asset".into())),
                        });
                browser.actions_from_ui(&selection)
            })
            .unwrap();
        for action in actions {
            app.handle_browser_action(action);
        }
    }

    #[test]
    fn unified_layout_owns_one_browser_in_the_bottom_panel() {
        let app = CellEditor::new();
        let scene = app.declarative.runtime().scene();
        let icons = scene
            .icon_resources()
            .expect("Cell Editor registers its icon pack");
        let registry = icons.borrow().registry();
        for icon in [
            cell_icons::builtin::navigation::FOLDER,
            cell_icons::builtin::navigation::FOLDER_OPEN,
            cell_icons::builtin::resources::BLUEPRINT_SCENE,
            cell_icons::builtin::resources::UI_SCENE,
            cell_icons::builtin::resources::SCENE_3D,
        ] {
            assert!(registry.borrow().get(&icon).is_some(), "missing {icon}");
        }
        let mut root_children = Vec::new();
        scene
            .root()
            .visit_children(&mut |widget| root_children.push(widget.id()));
        assert_eq!(root_children, vec![app.ids.application_layers]);
        scene
            .with_widget(app.ids.application_layers, |widget| {
                let host = widget
                    .as_any()
                    .downcast_ref::<ApplicationLayerHost>()
                    .expect("application-layers must reference ApplicationLayerHost");
                assert_eq!(host.content().id(), app.ids.workbench);
                assert_eq!(
                    host.global_overlays()
                        .iter()
                        .map(|w| w.id())
                        .collect::<Vec<_>>(),
                    vec![
                        app.ids.project_modal,
                        app.ids.effect_binding_modal,
                        app.declarative.output().id("blueprint-messages").unwrap(),
                        app.declarative
                            .output()
                            .id("project-import-messages")
                            .unwrap()
                    ]
                );
            })
            .unwrap();
        let activity = scene
            .with_widget(app.ids.activity_bar, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap()
                    .items()
                    .iter()
                    .map(|item| {
                        let icon = item
                            .icon
                            .icon_ref()
                            .expect("product activities use registered icons");
                        assert!(registry.borrow().get(icon).is_some(), "missing {icon}");
                        (item.key.clone(), item.group, item.target)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(
            activity,
            vec![
                (
                    "scene-hierarchy-view".into(),
                    ActivityGroup::Primary,
                    ActivityTarget::PrimarySideBar,
                ),
                (
                    "ui-hierarchy-view".into(),
                    ActivityGroup::Primary,
                    ActivityTarget::PrimarySideBar
                ),
                (
                    "blueprint-hierarchy-view".into(),
                    ActivityGroup::Primary,
                    ActivityTarget::PrimarySideBar
                ),
                (
                    "project".into(),
                    ActivityGroup::Primary,
                    ActivityTarget::Panel,
                ),
                (
                    "user".into(),
                    ActivityGroup::Global,
                    ActivityTarget::PrimarySideBar,
                ),
                (
                    "settings".into(),
                    ActivityGroup::Global,
                    ActivityTarget::PrimarySideBar,
                ),
            ]
        );
        let primary = scene
            .with_widget(app.ids.primary_side_bar, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .pages()
                    .iter()
                    .map(|page| page.key.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        let secondary = scene
            .with_widget(app.ids.secondary_side_bar, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .pages()
                    .iter()
                    .map(|page| page.key.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(
            primary,
            vec![
                "scene-hierarchy-view",
                "ui-hierarchy-view",
                "blueprint-hierarchy-view"
            ]
        );
        assert_eq!(secondary, vec!["properties".to_owned()]);
        scene
            .with_widget(app.ids.primary_side_bar, |w| {
                assert_eq!(
                    w.as_any()
                        .downcast_ref::<SideBarHost>()
                        .unwrap()
                        .view_count("ui-hierarchy-view"),
                    Some(2)
                );
            })
            .unwrap();
        assert!(
            scene
                .with_widget(app.ids.project_browser, |widget| {
                    widget.as_any().downcast_ref::<ProjectBrowser>().is_some()
                })
                .unwrap()
        );
        assert!(
            scene
                .with_widget(app.ids.panel, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<SideBarHost>()
                        .is_some_and(|host| {
                            host.pages()
                                .iter()
                                .map(|page| page.key.as_str())
                                .eq(["project"])
                                && host.page_is_movable("project")
                        })
                })
                .unwrap()
        );
        scene
            .with_widget(app.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                assert_eq!(
                    workbench.layout_state().panel_position,
                    WorkbenchPanelPosition::Bottom
                );
                assert_eq!(workbench.layout_state().panel_size, 280.0);
            })
            .unwrap();
    }

    #[test]
    fn web_project_dialog_is_a_global_eui_overlay_with_name_and_project_list() {
        let app = CellEditor::new();
        let scene = app.declarative.runtime().scene();
        assert!(
            scene
                .with_widget(app.ids.project_modal, |widget| {
                    !widget
                        .as_any()
                        .downcast_ref::<Modal>()
                        .expect("project-modal must reference Modal")
                        .is_visible()
                })
                .unwrap()
        );
        assert!(
            scene
                .with_widget(app.ids.project_name_input, |widget| {
                    widget.as_any().downcast_ref::<TextInput>().is_some()
                })
                .unwrap()
        );
        assert!(
            scene
                .with_widget(app.ids.project_list, |widget| {
                    widget.as_any().downcast_ref::<ListView>().is_some()
                })
                .unwrap()
        );
    }

    #[test]
    fn unified_layout_renders_a_visible_first_frame() {
        let mut app = CellEditor::new();
        let mesh = app.runtime_mut().render(Vec2::new(1440.0, 900.0));
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
    }

    #[test]
    fn web_entry_keeps_the_verified_splash_asset_and_stage_contract() {
        let html = include_str!("../index.html");
        for required in [
            "web-splash-cosmic-ark-v7.png",
            "workbench-startup-status",
            "workbench-startup-status-text",
            "workbench-startup-status-detail",
            "data-stage-item=\"wasm\"",
            "data-stage-item=\"graphics\"",
            "data-stage-item=\"workspace\"",
            "prefers-reduced-motion",
        ] {
            assert!(html.contains(required), "Web Splash is missing {required}");
        }
    }

    #[test]
    fn editor_switches_use_one_registry_without_rebuilding_browser() {
        let mut app = CellEditor::new();
        let browser_id = app.ids.project_browser;
        app.handle_editor_command("editor-blueprint");
        assert!(
            app.project_controller
                .active_editor_status()
                .contains("Blueprint")
        );
        app.handle_editor_command("editor-ui");
        assert!(
            app.project_controller
                .active_editor_status()
                .contains("UI Editor")
        );
        app.handle_editor_command("editor-scene");
        assert!(
            app.project_controller
                .active_editor_status()
                .contains("Scene Editor")
        );
        assert_eq!(app.ids.project_browser, browser_id);
    }

    #[test]
    fn browser_maximize_preserves_identity_and_inspector_owner() {
        let mut app = CellEditor::new();
        let browser_id = app.ids.project_browser;
        assert_eq!(app.inspector_owner, InspectorOwner::Editor);

        app.handle_browser_action(ProjectBrowserAction::MaximizeRequested { maximized: true });
        let maximized = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .layout_state()
                    .panel_maximized
            })
            .unwrap();
        assert!(maximized);
        assert_eq!(app.ids.project_browser, browser_id);
        assert_eq!(app.inspector_owner, InspectorOwner::Editor);

        app.handle_browser_action(ProjectBrowserAction::MaximizeRequested { maximized: false });
        let maximized = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .layout_state()
                    .panel_maximized
            })
            .unwrap();
        assert!(!maximized);
        assert_eq!(app.ids.project_browser, browser_id);
        assert_eq!(app.inspector_owner, InspectorOwner::Editor);
    }

    #[test]
    fn browser_write_shortcuts_require_project_owner_and_visible_panel() {
        let mut app = CellEditor::new();
        install_selected_project_asset(&mut app);
        app.request_project_browser_focus();
        app.update(&eui::UiInputFrame::default(), Vec2::new(1200.0, 800.0));
        assert!(app.project_browser_write_context_active());

        app.with_workbench_mut(|workbench| {
            workbench.set_region_visible(WorkbenchRegion::Panel, false);
        });
        assert!(!app.project_browser_write_context_active());

        app.with_workbench_mut(|workbench| {
            workbench.set_region_visible(WorkbenchRegion::Panel, true);
        });
        app.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
            source_id: "library:system".into(),
            entry_key: "asset".into(),
        });
        assert!(!app.project_browser_write_context_active());

        app.inspector_owner = InspectorOwner::Editor;
        assert!(!app.project_browser_write_context_active());
    }

    #[test]
    fn moved_tool_views_keep_browser_shortcuts_and_menu_activation() {
        let mut app = CellEditor::new();
        install_selected_project_asset(&mut app);
        let scene = app.declarative.runtime_mut().scene_mut();
        let project = scene
            .with_widget_mut(app.ids.panel, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<SideBarHost>()
                    .unwrap()
                    .take_page("project")
                    .unwrap()
            })
            .unwrap();
        scene.with_widget_mut(app.ids.secondary_side_bar, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            assert!(host.insert_page(1, project));
            host.set_active_key("project");
        });
        app.with_workbench_mut(|w| w.set_region_visible(WorkbenchRegion::Panel, false));
        app.request_project_browser_focus();
        app.update(&eui::UiInputFrame::default(), Vec2::new(1200., 800.));
        assert!(app.project_browser_write_context_active());
        app.handle_browser_action(ProjectBrowserAction::MaximizeRequested { maximized: true });
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |widget| {
                assert!(
                    !widget
                        .as_any()
                        .downcast_ref::<Workbench>()
                        .unwrap()
                        .layout_state()
                        .panel_maximized
                );
            })
            .unwrap();
        let page = app
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(app.ids.primary_side_bar, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<SideBarHost>()
                    .unwrap()
                    .take_page("ui-hierarchy-view")
                    .unwrap()
            })
            .unwrap();
        app.declarative.runtime_mut().scene_mut().with_widget_mut(
            app.ids.secondary_side_bar,
            |widget| {
                assert!(
                    widget
                        .as_any_mut()
                        .downcast_mut::<SideBarHost>()
                        .unwrap()
                        .insert_page(2, page)
                );
            },
        );
        app.with_workbench_mut(|w| w.set_region_visible(WorkbenchRegion::PrimarySideBar, false));
        assert!(app.execute_command_id("view.ui-hierarchy"));
        assert_eq!(
            app.tool_view_owner("ui-hierarchy-view").unwrap().0,
            WorkbenchRegion::SecondarySideBar
        );
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.secondary_side_bar, |widget| {
                assert_eq!(
                    widget
                        .as_any()
                        .downcast_ref::<SideBarHost>()
                        .unwrap()
                        .active_key(),
                    Some("ui-hierarchy-view")
                );
            })
            .unwrap();
    }

    #[test]
    fn editor_area_focus_blocks_resource_rename_duplicate_and_delete_shortcuts() {
        let mut app = CellEditor::new();
        let size = Vec2::new(1200.0, 800.0);
        install_selected_project_asset(&mut app);
        app.request_project_browser_focus();
        app.update(&eui::UiInputFrame::default(), size);

        let rename = app
            .project_browser_shortcut_action(ProjectBrowserShortcut::Rename)
            .expect("focused Project Browser selection should start rename");
        app.handle_browser_action(rename);
        app.update(&eui::UiInputFrame::default(), size);
        let rename_input = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.project_browser, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .unwrap()
                    .rename_input_id()
            })
            .unwrap();
        assert_eq!(
            app.declarative.runtime().scene().focused_widget(),
            Some(rename_input)
        );

        app.declarative.runtime_mut().scene_mut().with_widget_mut(
            app.ids.project_browser,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .unwrap()
                    .cancel_rename();
            },
        );
        let content = eui::Button::new("Editor content");
        app.ids.editor_focus_target = eui::Widget::id(&content);
        app.declarative.runtime_mut().scene_mut().with_widget_mut(
            app.editor_documents.tabs,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::WorkbenchViewGrid>()
                    .unwrap()
                    .add_view(
                        "main",
                        eui_components::WorkbenchView::new(
                            "focus-test",
                            "Editor",
                            Box::new(content),
                        ),
                    );
            },
        );
        app.declarative
            .runtime_mut()
            .scene_mut()
            .request_focus(app.ids.editor_focus_target);
        app.update(&eui::UiInputFrame::default(), size);
        assert_eq!(
            app.declarative.runtime().scene().focused_widget(),
            Some(app.ids.editor_focus_target)
        );
        assert!(matches!(app.inspector_owner, InspectorOwner::Project(_)));
        assert!(
            app.project_browser_shortcut_action(ProjectBrowserShortcut::Rename)
                .is_none()
        );
        assert!(
            app.project_browser_shortcut_action(ProjectBrowserShortcut::Duplicate)
                .is_none()
        );
        assert!(
            app.project_browser_shortcut_action(ProjectBrowserShortcut::Delete)
                .is_none()
        );
    }

    #[test]
    fn first_project_activity_click_from_editor_focuses_instead_of_collapsing() {
        let mut app = CellEditor::new();
        let size = Vec2::new(1200.0, 800.0);
        install_selected_project_asset(&mut app);
        app.inspector_owner = InspectorOwner::Editor;
        app.with_workbench_mut(|workbench| {
            workbench.set_region_visible(WorkbenchRegion::Panel, false);
        });

        assert!(app.handle_project_activity_action(UiActionKind::Collapsed));
        app.update(&eui::UiInputFrame::default(), size);
        assert!(app.project_browser_write_context_active());
        assert!(matches!(
            &app.inspector_owner,
            InspectorOwner::Project(entry)
                if entry.source_id == "project" && entry.entry_key == "asset"
        ));

        app.with_workbench_mut(|workbench| {
            workbench.set_region_visible(WorkbenchRegion::Panel, false);
        });
        assert!(!app.handle_project_activity_action(UiActionKind::Collapsed));
        assert!(!app.project_browser_write_context_active());
    }

    #[test]
    fn macos_uses_native_file_edit_and_help_menus() {
        let mut app =
            CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::MacOs));
        app.runtime_mut().render(Vec2::new(1440.0, 900.0));
        let groups = app.native_menu_groups();

        assert_eq!(
            groups
                .iter()
                .map(|group| group.title.as_str())
                .collect::<Vec<_>>(),
            vec!["文件", "编辑", "视图", "帮助"]
        );
        assert_eq!(groups[0].items.len(), 9);
        assert!(
            groups[0]
                .items
                .iter()
                .any(|item| item.command == "file.import-glb")
        );
        assert!(
            !groups[0]
                .items
                .iter()
                .any(|item| item.command == "file.import-project")
        );
        assert_eq!(groups[1].items.len(), 9);
        assert_eq!(groups[2].items.len(), 3);
        assert_eq!(groups[3].items.len(), 2);
        let save = groups[0]
            .items
            .iter()
            .find(|item| item.command == "file.save-project")
            .unwrap();
        assert!(!save.enabled);
        assert_eq!(save.accelerator.as_deref(), Some("CmdOrCtrl+S"));
        let undo = groups[1]
            .items
            .iter()
            .find(|item| item.command == "edit.undo")
            .unwrap();
        assert!(!undo.enabled);
        assert!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(app.ids.title_menu, |_| ())
                .is_none(),
            "native macOS menus should replace the in-window title menu"
        );
        let title_slots = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (
                    workbench.title_bar().leading().is_some(),
                    workbench.title_bar().center().is_some(),
                    workbench.title_bar().trailing().is_some(),
                )
            })
            .unwrap();
        assert_eq!(title_slots, (false, false, false));
    }

    #[test]
    fn windows_and_web_use_left_aligned_title_bar_menu_widget() {
        for platform in [PlatformKind::Windows, PlatformKind::Web] {
            let mut app =
                CellEditor::new_with_platform(PlatformCapabilities::for_platform(platform));
            assert!(app.native_menu_groups().is_empty());
            let mesh = app.runtime_mut().render(Vec2::new(1440.0, 900.0));
            assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
            let scene = app.declarative.runtime().scene();
            let menu_bounds = scene
                .with_widget(app.ids.title_menu, |widget| {
                    let menu = widget.as_any().downcast_ref::<Menu>().unwrap();
                    assert_eq!(menu.style().background.a(), 0);
                    assert_eq!(menu.style().popup_background.a(), 255);
                    assert_eq!(menu.item_enabled("file.save-project"), Some(false));
                    assert_eq!(menu.item_enabled("edit.undo"), Some(false));
                    assert_eq!(menu.item_enabled("edit.redo"), Some(false));
                    assert_eq!(menu.item_extra("file.open-project"), Some("Ctrl+O"));
                    assert_eq!(
                        menu.item_enabled("file.import-project").is_some(),
                        platform == PlatformKind::Web
                    );
                    assert_eq!(menu.item_enabled("file.import-glb"), Some(false));
                    widget.bounds()
                })
                .unwrap();
            let title_bounds = scene
                .with_widget(app.ids.workbench, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Workbench>()
                        .unwrap()
                        .region_bounds(eui_components::WorkbenchRegion::TitleBar)
                })
                .unwrap();
            assert!(menu_bounds.min.x < (title_bounds.min.x + title_bounds.max.x) * 0.5);
            assert!(menu_bounds.width() < title_bounds.width() * 0.25);
        }
        assert!(!LAYOUT_XML.contains("<Dropdown"));
    }

    #[test]
    fn title_bar_and_native_menus_use_the_same_command_ids() {
        let registry = CellEditorCommandRegistry::new();
        for group in registry.groups() {
            for command in group.commands {
                assert!(
                    LAYOUT_XML.contains(&format!("key=\"{}\"", command.id())),
                    "title menu is missing native command {}",
                    command.id()
                );
            }
        }
    }

    #[test]
    fn menu_commands_share_one_dispatch_path() {
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));

        assert!(app.execute_command_id("help.documentation"));
        let status = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .chrome()
                    .status_left
                    .clone()
            })
            .unwrap();
        assert_eq!(status, "Cell 文档：docs/README.md");
        assert!(!app.execute_command_id("file.save-project"));
        assert!(!app.execute_command_id("edit.undo"));
        assert!(!app.execute_command_id("unknown.command"));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn completed_rename_updates_inspector_without_another_input_action() {
        fn contains_label(node: &eui::SemanticsNode, text: &str) -> bool {
            node.semantics
                .label
                .as_deref()
                .is_some_and(|label| label.contains(text))
                || node
                    .children
                    .iter()
                    .any(|child| contains_label(child, text))
        }
        let temporary = tempfile::tempdir().unwrap();
        let picker = FixedProjectPicker::new([ProjectSelectionResult::Selected(
            ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("Rename.cell")
                    .to_string_lossy()
                    .into_owned(),
            ),
        )]);
        let mut app = CellEditor::new_with_platform_and_picker(
            PlatformCapabilities::for_platform(PlatformKind::Windows),
            Box::new(picker),
        );
        app.project_controller
            .set_user_state_root_for_test(temporary.path().join("user"));
        assert!(app.execute_command_id("file.new-project"));
        assert!(app.execute_command_id("file.new-ui"));
        let key = app
            .project_controller
            .model()
            .items
            .iter()
            .find(|item| item.kind == eui_components::ProjectExplorerItemKind::UiDocument)
            .unwrap()
            .key
            .clone();
        app.handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::Select { key: key.clone() },
        });
        app.declarative.apply_bindings(); // Original selection input has been displayed.
        app.handle_explorer_action(
            "project",
            ProjectExplorerAction::CommitRename {
                key,
                name: "Acceptance.eui".into(),
            },
        );
        let size = Vec2::new(1200.0, 800.0);
        let frame = app.update(&eui::UiInputFrame::default(), size);
        assert!(frame.actions.is_empty());
        app.process_frame(frame, size);
        let tree = app.declarative.runtime().scene().semantics_tree().unwrap();
        assert!(contains_label(&tree, "Acceptance.eui"));
        assert_eq!(app.inspector_owner, InspectorOwner::Editor);
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.editor_documents.tabs, |w| {
                let mut found = false;
                w.visit_all_children(&mut |group| {
                    if let Some(tabs) = group.as_any().downcast_ref::<eui::TabView>() {
                        found |= tabs
                            .pages()
                            .iter()
                            .any(|page| page.title() == "Acceptance.eui");
                    }
                });
                assert!(found);
            })
            .unwrap();
        assert!(!contains_label(&tree, "New UI.eui · Custom"));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn menu_create_picker_command_session_explorer_and_save_form_one_flow() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Picked.cell");
        let picker = FixedProjectPicker::new([ProjectSelectionResult::Selected(
            ProjectSelection::NativePath(root.to_string_lossy().into_owned()),
        )]);
        let mut app = CellEditor::new_with_platform_and_picker(
            PlatformCapabilities::for_platform(PlatformKind::Windows),
            Box::new(picker),
        );
        app.project_controller
            .set_user_state_root_for_test(temporary.path().join("user-state"));

        assert!(app.execute_command_id("file.new-project"));
        assert!(root.join("project.json").is_file());
        assert!(root.join(".cell/catalog.json").is_file());
        let browser_count = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.project_browser, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .unwrap()
                    .visible_item_count()
            })
            .unwrap();
        assert!(browser_count >= 1);

        assert!(app.execute_command_id("file.new-blueprint"));
        assert!(app.execute_command_id("file.new-ui"));
        assert!(app.execute_command_id("file.new-scene"));
        assert!(app.execute_command_id("file.save-project"));
        assert!(app.project_controller.model().can_undo);
        let (undo_enabled, redo_enabled) = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.title_menu, |widget| {
                let menu = widget.as_any().downcast_ref::<Menu>().unwrap();
                (
                    menu.item_enabled("edit.undo"),
                    menu.item_enabled("edit.redo"),
                )
            })
            .unwrap();
        assert_eq!(undo_enabled, Some(true));
        assert_eq!(redo_enabled, Some(false));
        assert!(
            app.project_controller
                .model()
                .items
                .iter()
                .any(|item| item.kind == eui_components::ProjectExplorerItemKind::Blueprint)
        );
        assert!(
            app.project_controller
                .model()
                .items
                .iter()
                .any(|item| item.kind == eui_components::ProjectExplorerItemKind::UiDocument)
        );
        assert!(
            app.project_controller
                .model()
                .items
                .iter()
                .any(|item| item.kind == eui_components::ProjectExplorerItemKind::Scene)
        );
        let ui_key = app
            .project_controller
            .model()
            .items
            .iter()
            .find(|item| item.kind == eui_components::ProjectExplorerItemKind::UiDocument)
            .unwrap()
            .key
            .clone();
        app.handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::OpenPinned { key: ui_key },
        });
        assert!(
            matches!(
                app.declarative
                    .view_model()
                    .get("editor.active-status"),
                Some(UiValue::Text(status)) if status.contains("UI Editor")
            ),
            "activating a UI resource should route the center workspace to UI"
        );
        let blueprint_key = app
            .project_controller
            .model()
            .items
            .iter()
            .find(|item| item.kind == eui_components::ProjectExplorerItemKind::Blueprint)
            .unwrap()
            .key
            .clone();
        app.handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::OpenPinned {
                key: blueprint_key.clone(),
            },
        });
        assert!(matches!(
            app.declarative
                .view_model()
                .get("editor.active-status"),
            Some(UiValue::Text(status)) if status.contains("Blueprint")
        ));
        let ui_folder = app
            .project_controller
            .model()
            .items
            .iter()
            .find(|item| {
                item.kind == eui_components::ProjectExplorerItemKind::Folder && item.label == "UI"
            })
            .unwrap()
            .key
            .clone();
        app.handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::DropEntries {
                keys: vec![blueprint_key.clone()],
                destination_key: ui_folder.clone(),
                copy: false,
            },
        });
        assert!(
            !app.project_controller
                .model()
                .items
                .iter()
                .any(|item| item.key == blueprint_key)
        );
        app.declarative.runtime_mut().scene_mut().with_widget_mut(
            app.ids.project_browser,
            |widget| {
                assert!(
                    widget
                        .as_any_mut()
                        .downcast_mut::<ProjectBrowser>()
                        .unwrap()
                        .navigate_to(eui_components::ProjectBrowserLocation {
                            source_id: "project".into(),
                            entry_key: ui_folder.clone(),
                        })
                );
            },
        );
        app.persist_browser_state();
        assert_eq!(
            app.project_controller
                .model()
                .items
                .iter()
                .find(|item| item.key == blueprint_key)
                .and_then(|item| item.parent_key.as_deref()),
            Some(ui_folder.as_str())
        );

        drop(app);

        let picker = FixedProjectPicker::new([ProjectSelectionResult::Selected(
            ProjectSelection::NativePath(root.to_string_lossy().into_owned()),
        )]);
        let mut reopened = CellEditor::new_with_platform_and_picker(
            PlatformCapabilities::for_platform(PlatformKind::Windows),
            Box::new(picker),
        );
        reopened
            .project_controller
            .set_user_state_root_for_test(temporary.path().join("user-state"));
        assert!(reopened.execute_command_id("file.open-project"));
        assert_eq!(
            reopened
                .project_controller
                .current_catalog_for_test()
                .unwrap()
                .checkpoints
                .len(),
            1
        );
        assert!(
            reopened
                .project_controller
                .model()
                .items
                .iter()
                .any(|item| item.kind == eui_components::ProjectExplorerItemKind::Blueprint)
        );
    }
}
