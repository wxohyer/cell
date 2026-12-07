#[path = "ui/application_run.rs"]
mod application_run;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/application_run_gate_tests.rs"]
mod application_run_gate_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/application_run_preparation_tests.rs"]
mod application_run_preparation_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/application_run_project_concurrency_tests.rs"]
mod application_run_project_concurrency_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/application_run_query_tests.rs"]
mod application_run_query_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/application_run_tests.rs"]
mod application_run_tests;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/automation_breakpoints.rs"]
mod automation_breakpoints;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/automation_debug.rs"]
mod automation_debug;
#[path = "ui/automation_lifecycle.rs"]
mod automation_lifecycle;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/automation_model_preview.rs"]
mod automation_model_preview;
#[path = "ui/automation_runtime.rs"]
mod automation_runtime;
#[path = "ui/basic_edit.rs"]
mod basic_edit;
#[path = "ui/behavior_reuse.rs"]
mod behavior_reuse;
#[path = "ui/blueprint.rs"]
mod blueprint;
mod blueprint_breakpoints;
#[path = "ui/blueprint_functions.rs"]
mod blueprint_functions;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/blueprint_library_inspector_tests.rs"]
mod blueprint_library_inspector_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_maximize_tests;
mod blueprint_navigation;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_palette_refresh_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/blueprint_pan_perf.rs"]
mod blueprint_pan_perf;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_pan_visual;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_property_v4_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_shortcut_burst_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/blueprint_sidebar_tests.rs"]
mod blueprint_sidebar_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/blueprint_tests.rs"]
mod blueprint_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/blueprint_ui_v3_tests.rs"]
mod blueprint_ui_v3_tests;
#[path = "ui/blueprint_variables.rs"]
mod blueprint_variables;
#[path = "ui/breakpoint_binding.rs"]
mod breakpoint_binding;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/breakpoint_binding_tests.rs"]
mod breakpoint_binding_tests;
#[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
#[path = "ui/browser_lifecycle.rs"]
mod browser_lifecycle;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/camera_controller_tests.rs"]
mod camera_controller_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/debug_calls_p5_tests.rs"]
mod debug_calls_p5_tests;
mod debug_inspection;
#[path = "ui/debugger.rs"]
mod debugger;
#[path = "ui/debugger_host.rs"]
mod debugger_host;
#[path = "ui/effects.rs"]
mod effects;
#[path = "ui/audio_inspector.rs"]
mod audio_inspector;
#[path = "ui/inspector_host.rs"]
mod inspector_host;
#[cfg(all(test, feature = "pathtrace", not(target_arch = "wasm32")))]
#[path = "ui/model_trace_host_tests.rs"]
mod model_trace_host_tests;
#[cfg(feature = "read-scale-benchmark")]
mod read_scale_benchmark;

#[path = "ui/function_libraries.rs"]
mod function_libraries;
#[path = "ui/function_library_integration.rs"]
mod function_library_integration;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod function_library_integration_tests;
#[path = "ui/global_settings.rs"]
mod global_settings;
#[path = "ui/graph_navigation.rs"]
mod graph_navigation;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/graph_navigation_tests.rs"]
mod graph_navigation_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/hdr_import_tests.rs"]
mod hdr_import_tests;
#[path = "ui/hierarchy.rs"]
mod hierarchy;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/hierarchy_tests.rs"]
mod hierarchy_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/library_diagnostic_tests.rs"]
mod library_diagnostic_tests;
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
mod library_external_animator_tests;
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
mod library_external_number_tests;
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
mod library_host_progress_tests;
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
mod library_public_number_tests;
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
mod library_scene_animator_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod library_ui_value_tests;
#[path = "ui/material_author.rs"]
mod material_author;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/material_author_tests.rs"]
mod material_author_tests;
#[path = "ui/material_full_overlay.rs"]
mod material_full_overlay;
#[path = "ui/material_overlay.rs"]
mod material_overlay;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/material_overlay_tests.rs"]
mod material_overlay_tests;
#[path = "ui/model_controls.rs"]
mod model_controls;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/model_hierarchy_tests.rs"]
mod model_hierarchy_tests;
#[path = "ui/plot_author.rs"]
mod plot_author;
#[path = "ui/project_settings.rs"]
mod project_settings;
#[path = "ui/project_switch.rs"]
mod project_switch;
mod recent_projects;
#[path = "ui/recovery_integration.rs"]
mod recovery_integration;
#[path = "ui/recovery_layer.rs"]
mod recovery_layer;
#[path = "ui/render_recipe_author.rs"]
mod render_recipe_author;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/render_recipe_author_tests.rs"]
mod render_recipe_author_tests;
#[path = "ui/run_messages.rs"]
mod run_messages;
#[path = "ui/run_targets.rs"]
mod run_targets;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/saved_open_preview.rs"]
mod saved_open_preview;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/saved_scene_preview.rs"]
mod saved_scene_preview;
#[path = "ui/scene_create.rs"]
mod scene_create;
#[path = "ui/scene_display_panel.rs"]
mod scene_display_panel;
#[path = "ui/scene_logic.rs"]
mod scene_logic;
#[path = "ui/scene_parameters.rs"]
mod scene_parameters;
#[cfg(feature = "memory-first-authoring")]
#[path = "ui/session_recovery.rs"]
mod session_recovery;
#[path = "ui/shared_event_navigation.rs"]
mod shared_event_navigation;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/spatial_logic_tests.rs"]
mod spatial_logic_tests;
#[path = "ui/status_fps.rs"]
mod status_fps;
#[path = "ui/titlebar.rs"]
mod titlebar;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/titlebar_tests.rs"]
mod titlebar_tests;
mod ui_behavior_test;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod ui_behavior_tests;
#[path = "ui/ui_control_refs.rs"]
mod ui_control_refs;
#[path = "ui/ui_logic.rs"]
mod ui_logic;
#[path = "ui/ui_resource_author.rs"]
mod ui_resource_author;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/visual_regression.rs"]
mod visual_regression;
use std::collections::BTreeMap;
#[cfg(all(unix, not(target_arch = "wasm32")))]
#[path = "ui/automation_editor_ui.rs"]
mod automation_editor_ui;
#[path = "ui/automation_host.rs"]
mod automation_host;
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
#[path = "ui/automation_integration_tests.rs"]
mod automation_integration_tests;
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
#[path = "ui/automation_preview_tests.rs"]
mod automation_preview_tests;
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
#[path = "ui/preview_clipboard_tests.rs"]
mod preview_clipboard_tests;

use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, FontAtlas, ThemeDefinition, UiActionKind,
    UiActionValue, UiFrame, UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
#[cfg(target_arch = "wasm32")]
use eui::{ListItem, ListItemId, ListView, Modal, TextInput};
use eui_components::{
    ActivityBar, ProjectBrowser, ProjectBrowserAction, ProjectBrowserAssetTemplate,
    ProjectBrowserEntryRef, ProjectExplorerAction, Workbench, WorkbenchRegion, WorkbenchStylePatch,
    register_declarative_factories,
};
use eui_winit::{
    EuiApplication, FrameOutput, NativeMenuGroup, NativeMenuItem, PlatformCapabilities,
    WindowChromeHitTest,
};
use input::{InputConfig, InputFrame};
use math::Vec2;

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

#[derive(Clone, Copy)]
struct CellEditorIds {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    application_layers: WidgetId,
    effect_binding_modal: WidgetId,
    workbench: WidgetId,
    activity_bar: WidgetId,
    primary_side_bar: WidgetId,
    secondary_side_bar: WidgetId,
    panel: WidgetId,
    project_browser: WidgetId,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    editor_focus_target: WidgetId,
    title_menu: WidgetId,
    project_modal: WidgetId,
    project_settings_modal: WidgetId,
    global_settings: global_settings::GlobalSettingsIds,
    project_switch_modal: WidgetId,
    debugger_panel: WidgetId,
    behavior_reuse_panel: WidgetId,
    blueprint_variables_panel: WidgetId,
    blueprint_functions_panel: WidgetId,
    function_library_panel: WidgetId,
    #[cfg(feature = "memory-first-authoring")]
    session_recovery_panel: WidgetId,
    ui_test_layer: WidgetId,
    ui_resource_author_panel: WidgetId,
    project_name_input: WidgetId,
    #[cfg(any(test, target_arch = "wasm32"))]
    project_list: WidgetId,
    #[cfg(target_arch = "wasm32")]
    project_dialog_cancel: WidgetId,
    #[cfg(target_arch = "wasm32")]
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
    status_fps: Option<status_fps::FrameRate>,
    realtime_rendering: crate::editor_documents::RealtimeRendering,
    ui_offscreen_rendering: bool,
    automation_lifecycle: automation_lifecycle::AutomationLifecycleState,
    #[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
    browser_lifecycle: browser_lifecycle::BrowserLifecycleBridge,
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    automation: Option<crate::automation::Automation>,
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    automation_editor_ui: automation_editor_ui::EditorUiHost,
    declarative: DeclarativeUi,
    author_views: crate::ui_author_view::UiAuthorViews,
    recipe_inspector: asset_preview::render_recipe_inspector::RenderRecipeInspector,
    recipe_author_ui: render_recipe_author::RecipeAuthorUi,
    material_overlay: material_overlay::MaterialOverlayUi,
    blueprint_views: crate::blueprint_surface::BlueprintViews,
    inspector_host: inspector_host::InspectorHost,
    model_hierarchy: asset_preview::model_hierarchy::ModelHierarchyPanel,
    model_controls: model_controls::ModelControlsDock,
    hierarchy_views: crate::hierarchy_views::HierarchyViews,
    hierarchy_sources: [Option<(db::ProjectId, db::AssetId)>; 3],
    blueprint_palette: crate::blueprint_palette::BlueprintPalette,
    run_output: crate::run_output::RunOutputPanel,
    blueprint_maximize_project: Option<(db::ProjectId, db::AssetId)>,
    blueprint_navigation: blueprint_navigation::Navigation,
    ids: CellEditorIds,
    platform: PlatformCapabilities,
    project_controller: ProjectController,
    browser_state_generation: u64,
    project_panel_collapsed: bool,
    scene_ui: crate::scene_ui::SceneUi,
    scene_create_lease: Option<scene_create::Lease>,
    scene_parameter_draft: Option<scene_parameters::Draft>,
    author_publication_quiet: recovery_integration::AuthorPublicationQuiet,
    scene_parameter_blocked: bool,
    application_run_ui: crate::application_run_control::ApplicationRunUi,
    project_settings: project_settings::ProjectSettingsUi,
    project_switch: Option<project_switch::ProjectSwitch>,
    debugger_ui: debugger::DebuggerUi,
    breakpoint_binding: breakpoint_binding::BindingState,
    breakpoint_canvas: blueprint_breakpoints::BreakpointCanvasUi,
    behavior_reuse: behavior_reuse::BehaviorReuseUi,
    blueprint_variables: Option<blueprint_editor_frontend::author_members::BlueprintAuthorForm>,
    blueprint_functions: Option<blueprint_editor_frontend::author_members::BlueprintAuthorForm>,
    blueprint_member_submission: Option<blueprint_functions::MemberSubmission>,
    #[cfg(feature = "memory-first-authoring")]
    recovery_prompt: session_recovery::RecoveryPrompt,
    #[cfg(feature = "memory-first-authoring")]
    recovery_scope: Option<(db::ProjectId, u64)>,
    #[cfg(feature = "memory-first-authoring")]
    recovery_reconciliation: recovery_integration::RecoveryReconciliation,
    ui_resource_author: ui_resource_author::UiResourceAuthorUi,
    plot_author: plot_author::PlotAuthorUi,
    model_titlebar_owner: Option<eui::ExternalImageId>,
    editor_titlebar: Option<(WidgetId, crate::titlebar_toolbar::ToolbarOwner)>,
    editor_documents: crate::editor_documents::EditorDocuments,
    #[cfg(not(target_arch = "wasm32"))]
    saved_open_preview: Option<saved_open_preview::MountedPreview>,
    #[cfg(not(target_arch = "wasm32"))]
    saved_scene_gpu: saved_scene_preview::SavedSceneGpu,
    structure_editor: Option<crate::editor_registry::EditorKind>,
    presented_document: Option<(
        db::ProjectId,
        db::AssetId,
        crate::editor_registry::EditorKind,
    )>,
    preview_error: Option<String>,
    pending_preview_status: Option<String>,
    shared_event_navigation: shared_event_navigation::Navigation,
    display_panel_preferences: scene_display_panel::Preferences,
    pending_ui_logic_navigation: Option<ui_editor_frontend::author_view::UiEventHandlerIntent>,
    pending_ui_entry_focus: Option<(
        db::ProjectId,
        db::AssetId,
        u64,
        blueprint_editor::GraphTarget,
        blueprint_editor::NodeId,
    )>,
    scene_gltf_picker: crate::scene_file_picker::GltfPicker,
    package_picker: crate::resource_package_picker::ResourcePackagePicker,
    function_package_picker: crate::function_package_picker::FunctionPackagePicker,
    function_execution_approvals: crate::frozen_function_input::FunctionExecutionApprovals,
    function_libraries: function_libraries::FunctionLibraryUi,
    function_catalog_scope: Option<(db::ProjectId, u64, Vec<(db::AssetId, String)>)>,
    function_catalog_retries: u8,
    effect_picker: crate::effect_file_picker::EffectPicker,
    scene_import_feedback_pending: bool,
    image_picker: crate::image_file_picker::ImagePicker,
    hdr_texture_picker: crate::image_file_picker::ImagePicker,
    audio_picker: crate::image_file_picker::ImagePicker,
    audio_device: crate::audio_device::SharedAudioDevice,
    audio_preview: crate::audio_preview::AudioPreview,
    audio_inspector: audio_inspector::AudioInspector,
    #[cfg(target_arch = "wasm32")]
    project_import_picker: crate::project_import_picker::ProjectImportPicker,
    #[cfg(target_arch = "wasm32")]
    project_import_running: bool,
    gaussian_picker: crate::image_file_picker::ImagePicker,
    asset_thumbnail_host: crate::asset_thumbnail::AssetThumbnailHost,
    completed_asset_thumbnail: Option<crate::asset_thumbnail::ThumbnailResult>,
    thumbnail_activity: crate::thumbnail_activity::ThumbnailActivity,
    browser_thumbnail_projection:
        Option<Vec<(db::AssetId, asset_preview::image_decode::ImageRaster)>>,
    scene_drop_configuration: Option<(String, math::Rect)>,
    scene_tools_project: Option<db::ProjectId>,
    #[cfg(feature = "scene-demo")]
    scene_demo_request: Option<cell_project::ProjectCreateRequest>,
    inspector_owner: InspectorOwner,
    commands: CellEditorCommandRegistry,
    pending_recent_project: Option<(u64, ProjectSelection)>,
    pending_settings_navigation: Option<(CellEditorCommand, u64)>,
    global_settings: global_settings::GlobalSettingsState,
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
    // Export after normal app-owned fields retire; diagnostics never delays close.
    authoring_observations: crate::authoring_diagnostics::UiObservations,
    #[cfg(feature = "read-scale-benchmark")]
    read_scale_benchmark: read_scale_benchmark::Driver,
}

impl CellEditor {
    /// Change the Workbench theme together with every mounted frontend template.
    pub fn set_theme(&mut self, theme: eui::Theme) -> Result<(), eui::DeclarativeError> {
        let mut mounted_rows = self.scene_ui.inspector_outputs_mut();
        mounted_rows.extend(self.inspector_host.blueprint.outputs_mut());
        mounted_rows.extend(self.inspector_host.ui.outputs_mut());
        mounted_rows.extend(self.inspector_host.material.outputs_mut());
        mounted_rows.extend(self.recipe_inspector.outputs_mut());
        mounted_rows.extend(self.project_settings.template_outputs_mut());
        if let Some(output) = self.debugger_ui.template_output_mut() {
            mounted_rows.push(output);
        }
        mounted_rows.extend(self.behavior_reuse.outputs_mut());
        if let Some(form) = &mut self.blueprint_variables {
            mounted_rows.extend(form.outputs_mut());
        }
        if let Some(form) = &mut self.blueprint_functions {
            mounted_rows.extend(form.outputs_mut());
        }
        mounted_rows.extend(self.ui_resource_author.outputs_mut());
        mounted_rows.push(self.run_output.output_mut());
        self.editor_documents
            .set_theme(&mut self.declarative, theme, &mut mounted_rows)?;
        #[cfg(feature = "memory-first-authoring")]
        self.recovery_prompt.invalidate_view();
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.host
                .set_theme(theme)
                .map_err(|error| eui::DeclarativeError::Build {
                    tag: "ApplicationRun".into(),
                    message: error.to_string(),
                })?;
        }
        if let Some(view) = self.application_run_ui.view {
            crate::application_run_surface::ApplicationRunSurface::invalidate_changed_view(
                self.declarative.runtime_mut().scene_mut(),
                view,
            );
        }
        Ok(())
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
        crate::ui_test_layer::UiTestLayer::register(&mut factories).expect("UI test layer factory");
        recovery_layer::RecoveryLayer::register(&mut factories).expect("recovery overlay layer");
        crate::blueprint_messages::BlueprintMessages::register(&mut factories)
            .expect("Blueprint message overlay");
        let blueprint_palette = crate::blueprint_palette::BlueprintPalette::new();
        blueprint_palette.set_operation_availability(Default::default());
        blueprint_palette
            .set_library_catalog(crate::builtin_function_libraries::catalog().to_vec());
        blueprint_palette
            .register_factories(&mut factories)
            .expect("Blueprint node library factory");
        let blueprint_views = crate::blueprint_surface::BlueprintViews::new();
        blueprint_views.set_operation_availability(Default::default());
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
                "<!-- model-hierarchy-template -->",
                registry.hierarchy_markup(EditorKind::Model),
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
        let preferences = crate::global_preferences::GlobalPreferences::load()
            .inspect_err(|error| log::warn!("无法读取编辑器偏好：{error}"))
            .unwrap_or_default();
        // 保留环境变量作为桌面单次性能诊断覆盖；桌面与 Web 均读取并应用持久化偏好。
        #[cfg(not(target_arch = "wasm32"))]
        let surface_cache_enabled = preferences
            .ui_surface_cache_enabled(std::env::var("CELL_UI_SURFACE_CACHE").ok().as_deref());
        #[cfg(target_arch = "wasm32")]
        let surface_cache_enabled = preferences.ui_surface_cache_enabled(None);
        declarative
            .runtime_mut()
            .scene_mut()
            .set_surface_cache_enabled(surface_cache_enabled);
        log::debug!(target: "cell_ui_surface", "enabled={surface_cache_enabled} hierarchy={:?} inspector={:?}", ids.primary_side_bar, ids.secondary_side_bar);
        let project_controller = ProjectController::new();
        declarative.view_model_mut().insert(
            "editor.active-status".into(),
            UiValue::Text(project_controller.active_editor_status()),
        );
        declarative.apply_bindings();
        let restored_browser_state = project_controller.restored_browser_state();
        let browser_state_generation = project_controller.application_session_generation();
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
                browser.set_file_manager_host(
                    "project",
                    project_controller.file_manager_label(),
                    project_controller.application_session_generation(),
                );
                if let Some(state) = &restored_browser_state {
                    browser.restore(&state.browser);
                }
            });
        let scene_ui = crate::scene_ui::SceneUi::new(declarative.output())
            .expect("Cell Editor Scene layout must have stable ids");
        let inspector_host = inspector_host::InspectorHost::new(declarative.output())
            .expect("Cell Editor property inspectors");
        let recipe_inspector = asset_preview::render_recipe_inspector::RenderRecipeInspector::new(
            declarative.output(),
        )
        .expect("Cell Editor Recipe Inspector");
        let mut editor_documents = crate::editor_documents::EditorDocuments::new(
            declarative
                .output()
                .id("editor-document-grid")
                .expect("document tabs"),
        );
        editor_documents.set_effect_modal(ids.effect_binding_modal);
        let (output_root, run_output) =
            crate::run_output::RunOutputPanel::new(&declarative.theme());
        let output_slot = declarative
            .output()
            .id("run-output-panel")
            .expect("output panel");
        declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(output_slot, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(output_root, crate::run_output::RunOutputPanel::mount_slot())
                    .expect("mount output");
            });
        let (model_tree, model_hierarchy) =
            asset_preview::model_hierarchy::ModelHierarchyPanel::new();
        let model_slot = declarative
            .output()
            .id("model-hierarchy")
            .expect("model hierarchy slot");
        declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(model_slot, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(
                        model_tree,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .expect("mount model hierarchy");
            });
        let mut app = Self {
            status_fps: None,
            realtime_rendering: Default::default(),
            ui_offscreen_rendering: surface_cache_enabled,
            #[cfg(feature = "read-scale-benchmark")]
            read_scale_benchmark: read_scale_benchmark::Driver::from_environment(),
            authoring_observations: crate::authoring_diagnostics::UiObservations::from_environment(
            ),
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            automation: None,
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            automation_editor_ui: Default::default(),
            declarative,
            run_output,
            author_views,
            recipe_inspector,
            recipe_author_ui: Default::default(),
            material_overlay: Default::default(),
            blueprint_views,
            inspector_host,
            model_hierarchy,
            model_controls: model_controls::ModelControlsDock::new(),
            hierarchy_views,
            hierarchy_sources: [None; 3],
            blueprint_palette,
            blueprint_maximize_project: None,
            blueprint_navigation: Default::default(),
            ids,
            platform,
            project_controller,
            browser_state_generation,
            project_panel_collapsed: false,
            automation_lifecycle: Default::default(),
            #[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
            browser_lifecycle: browser_lifecycle::BrowserLifecycleBridge::from_environment(),
            scene_ui,
            scene_create_lease: None,
            scene_parameter_draft: None,
            author_publication_quiet: recovery_integration::AuthorPublicationQuiet::default(),
            scene_parameter_blocked: false,
            application_run_ui: Default::default(),
            project_settings: Default::default(),
            project_switch: None,
            debugger_ui: Default::default(),
            breakpoint_binding: Default::default(),
            breakpoint_canvas: Default::default(),
            behavior_reuse: Default::default(),
            blueprint_variables: None,
            blueprint_functions: None,
            blueprint_member_submission: None,
            #[cfg(feature = "memory-first-authoring")]
            recovery_prompt: session_recovery::RecoveryPrompt::new(),
            #[cfg(feature = "memory-first-authoring")]
            recovery_scope: None,
            #[cfg(feature = "memory-first-authoring")]
            recovery_reconciliation: Default::default(),
            ui_resource_author: Default::default(),
            plot_author: Default::default(),
            model_titlebar_owner: None,
            editor_titlebar: None,
            editor_documents,
            #[cfg(not(target_arch = "wasm32"))]
            saved_open_preview: None,
            #[cfg(not(target_arch = "wasm32"))]
            saved_scene_gpu: Default::default(),
            structure_editor: None,
            presented_document: None,
            preview_error: None,
            pending_preview_status: None,
            shared_event_navigation: Default::default(),
            display_panel_preferences: Default::default(),
            pending_ui_logic_navigation: None,
            pending_ui_entry_focus: None,
            scene_gltf_picker: crate::scene_file_picker::GltfPicker::default(),
            package_picker: Default::default(),
            function_package_picker: Default::default(),
            function_execution_approvals: Default::default(),
            function_libraries: function_libraries::FunctionLibraryUi::new(),
            function_catalog_scope: None,
            function_catalog_retries: 0,
            effect_picker: Default::default(),
            scene_import_feedback_pending: false,
            image_picker: crate::image_file_picker::ImagePicker::default(),
            hdr_texture_picker: crate::image_file_picker::SourcePicker::hdr_texture(),
            audio_picker: crate::image_file_picker::ImagePicker::audio(),
            audio_device: crate::audio_device::AudioDevice::shared(),
            audio_preview: Default::default(),
            audio_inspector: Default::default(),
            #[cfg(target_arch = "wasm32")]
            project_import_picker: Default::default(),
            #[cfg(target_arch = "wasm32")]
            project_import_running: false,
            gaussian_picker: crate::image_file_picker::ImagePicker::gaussian(),
            asset_thumbnail_host: crate::asset_thumbnail::AssetThumbnailHost::default(),
            completed_asset_thumbnail: None,
            thumbnail_activity: crate::thumbnail_activity::ThumbnailActivity::default(),
            browser_thumbnail_projection: None,
            scene_drop_configuration: None,
            scene_tools_project: None,
            #[cfg(feature = "scene-demo")]
            scene_demo_request: crate::scene_demo::startup_request(),
            inspector_owner: InspectorOwner::Editor,
            commands: CellEditorCommandRegistry::new(),
            pending_recent_project: None,
            pending_settings_navigation: None,
            global_settings: Default::default(),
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
        app.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(app.ids.title_menu, |widget| {
                if let Some(menu) = widget.as_any_mut().downcast_mut::<eui::Menu>() {
                    menu.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                }
            });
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
        });
        app.set_status_fps_visible(preferences.show_status_fps);
        app.apply_global_rendering_preferences(&preferences);
        app.global_settings.record_startup_preferences(&preferences);
        app.restore_project_panel(restored_browser_state.as_ref());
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

    fn set_status_left(&mut self, text: String) {
        let changed = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |w| {
                w.as_any()
                    .downcast_ref::<Workbench>()
                    .is_some_and(|workbench| workbench.chrome().status_left != text)
            })
            .unwrap_or(false);
        if changed {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.ids.workbench, |w| {
                    w.as_any_mut()
                        .downcast_mut::<Workbench>()
                        .unwrap()
                        .set_status_left(text);
                });
        }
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
            ProjectBrowserAction::RevealInFileManager {
                target,
                source_root,
                source_generation,
                host_generation,
            } => {
                let outcome = self.project_controller.reveal_in_file_manager(
                    target,
                    source_root,
                    source_generation,
                    host_generation,
                );
                self.apply_project_outcome(outcome);
            }
            ProjectBrowserAction::CreateAsset {
                destination,
                template,
            } => {
                let command = match template {
                    ProjectBrowserAssetTemplate::Blueprint => CellEditorCommand::NewBlueprint,
                    ProjectBrowserAssetTemplate::Ui => CellEditorCommand::NewUi,
                    ProjectBrowserAssetTemplate::Scene => CellEditorCommand::NewScene,
                    ProjectBrowserAssetTemplate::Prefab => CellEditorCommand::NewPrefab,
                    ProjectBrowserAssetTemplate::RenderRecipe => CellEditorCommand::NewRenderRecipe,
                };
                let context = CellEditorCommandContext {
                    destination: Some(destination),
                    ..CellEditorCommandContext::default()
                };
                if self.command_enabled(command, &context) {
                    let execution =
                        self.commands
                            .execute(command, context, &mut self.project_controller);
                    if let CellEditorCommandExecution::Completed(outcome) = execution {
                        self.apply_project_outcome(outcome);
                    }
                }
            }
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
                if applied {
                    self.project_panel_collapsed = false;
                }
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
        let function_package = source_id == "project"
            && match &action {
                ProjectExplorerAction::OpenPreview { key }
                | ProjectExplorerAction::OpenPinned { key } => {
                    key.parse::<db::AssetId>().ok().is_some_and(|asset| {
                        self.project_controller
                            .function_package_stamp()
                            .iter()
                            .any(|(id, _)| *id == asset)
                    })
                }
                _ => false,
            };
        if function_package {
            self.function_catalog_retries = 0;
            self.capture_function_rebind_target();
            self.function_libraries.show();
            if let Err(error) = self.refresh_function_catalog() {
                self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
            }
            return;
        }
        let document = match &action {
            ProjectExplorerAction::Select { key }
            | ProjectExplorerAction::OpenPreview { key }
            | ProjectExplorerAction::OpenPinned { key } => {
                self.project_controller.document_for_entry(source_id, key)
            }
            _ => None,
        };
        let outcome = self.project_controller.handle(source_id, action);
        if let Some((asset, kind)) = document
            && self.project_controller.active_document() == Some((asset, kind))
        {
            if matches!(
                kind,
                crate::editor_registry::EditorKind::Asset
                    | crate::editor_registry::EditorKind::Model
                    | crate::editor_registry::EditorKind::Effect
            ) {
                self.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
                    source_id: source_id.into(),
                    entry_key: asset.to_string(),
                });
            } else {
                self.inspector_owner = InspectorOwner::Editor;
                self.show_author_hierarchy(kind);
            }
        }
        self.apply_project_outcome(outcome);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        self.wait_for_project_task_for_test();
    }

    fn apply_project_outcome(&mut self, mut outcome: ProjectControllerOutcome) {
        if let Some(owner) = outcome.ui_projection_rejected
            && self
                .project_controller
                .current_project_id()
                .zip(self.project_controller.active_ui_asset())
                == Some(owner)
        {
            self.author_views.discard_pending_canvas_inspector_preview();
        }
        self.observe_project_switch(&mut outcome);
        #[cfg(not(target_arch = "wasm32"))]
        let preview_detached = self.sync_saved_open_preview();
        if outcome.asset_creation_capabilities_changed {
            self.sync_command_states();
            return;
        }
        if outcome.blueprint_capabilities_changed {
            self.sync_blueprint_palette();
            // 能力是独立的只读完成事件；同时刷新已有属性行的可用状态，
            // 不重新读取作者正文，也不以全量视图刷新覆盖正在输入的 Draft。
            self.inspector_host
                .blueprint
                .sync(&mut self.declarative, &self.blueprint_views)
                .expect("Blueprint capability rows must reconcile");
            self.sync_command_states();
            return;
        }
        let blueprint_failure_owner = outcome.blueprint_failure.and_then(|origin| {
            (origin.binding_generation == self.project_controller.application_session_generation())
                .then(|| self.blueprint_views.operation_owner_context())
                .flatten()
                .filter(|owner| owner.same_graph(origin.context))
        });
        if outcome.error_code.is_some()
            && let Some(owner) = blueprint_failure_owner
        {
            let message = blueprint::blueprint_operation_failure_message(&outcome);
            log::debug!(target: "cell_editor::blueprint", "author operation failed: {}", outcome.status);
            outcome.status.clone_from(&message);
            self.project_controller
                .invalidate_blueprint_operation_availability();
            self.blueprint_views
                .set_operation_feedback(Some(owner), Some(message));
        }
        if outcome.error_code.is_none() && outcome.restore_browser_state {
            self.blueprint_views.set_operation_feedback(None, None);
        }
        #[cfg(feature = "allocation-diagnostics")]
        let _receipt_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::RECEIPT_PROJECTION);
        let _receipt_refresh = outcome.authoring_trace.map(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiReceiptRefresh)
        });
        self.authoring_observations
            .received(outcome.authoring_trace);
        // Retire disposable package projections at the lifecycle completion,
        // before a following close/open request can reuse the same project path.
        self.retire_function_library_scope();
        self.consume_blueprint_member_outcome(&outcome);
        if let Some(receipt) = outcome.blueprint_submission.as_deref() {
            self.blueprint_views.field_submission_result(
                receipt.request,
                receipt.binding_generation,
                receipt.view_generation,
                matches!(
                    receipt.result,
                    crate::project_controller::BlueprintSubmissionResult::Accepted { .. }
                ),
            );
        }
        if let Some(pixels) = outcome.preview_pixels
            && !outcome.scene_residency_only
            && !outcome.scene_import_completed
            && !outcome.model_changed
            && !outcome.finish_rename
            && !outcome.project_list_changed
            && !outcome.restore_browser_state
            && outcome.error_code.is_none()
            && !outcome.discard_submitted_edit
            && outcome.blueprint_submission.is_none()
        {
            // Read/GPU qualification has already completed in the one controller.
            // Publish only its actual pixel consumers; no author/Inspector refresh.
            if pixels == crate::project_controller::PreviewPixelsChange::Images {
                self.editor_documents
                    .sync_image_previews(&mut self.declarative, &self.project_controller);
            }
            self.sync_project_browser_thumbnails();
            self.set_status_left(outcome.status);
            return;
        }
        if outcome.scene_residency_only
            && outcome.error_code.is_none()
            && !outcome.discard_submitted_edit
        {
            self.editor_documents
                .sync_scene_residency(&self.project_controller);
            self.set_status_left(outcome.status);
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
            self.scene_ui.reject_section(outcome.status.clone());
            self.editor_documents
                .discard_submitted_edits(outcome.blueprint_submission.is_some());
            if self.scene_parameter_draft.is_none() {
                self.editor_documents.set_scene_parameter_preview(None);
            }
            if outcome.blueprint_submission.is_some() {
                self.blueprint_views.reject_submitted_pointer_edits();
            } else {
                self.blueprint_views.reject_submitted_move();
            }
        }
        if outcome.model_changed {
            self.scene_drop_configuration = None;
        }
        #[cfg(target_arch = "wasm32")]
        if outcome.project_list_changed {
            self.sync_web_project_list();
        }
        if outcome.model_changed || outcome.restore_browser_state || outcome.finish_rename {
            self.browser_thumbnail_projection = None;
            let model = self.project_controller.model().clone();
            let file_manager_label = self.project_controller.file_manager_label();
            let file_manager_generation = self.project_controller.application_session_generation();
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
                    browser.set_file_manager_host(
                        "project",
                        file_manager_label,
                        file_manager_generation,
                    );
                    if let Some(state) = &restored_browser_state {
                        browser.restore(&state.browser);
                    } else if outcome.restore_browser_state {
                        browser.set_maximized(false);
                    }
                    if outcome.finish_rename {
                        browser.finish_rename();
                    }
                },
            );
            if outcome.restore_browser_state {
                self.restore_project_panel(restored_browser_state.as_ref());
            }
        }
        self.set_status_left(outcome.status);
        let active_status = self.project_controller.active_editor_status();
        self.declarative
            .view_model_mut()
            .insert("editor.active-status".into(), UiValue::Text(active_status));
        self.sync_primary_structure();
        self.refresh_inspector_binding();
        self.sync_command_states();
        #[cfg(not(target_arch = "wasm32"))]
        if outcome.restore_browser_state
            && self
                .project_controller
                .clean_document_open_frame()
                .is_some()
        {
            self.reveal_saved_preview_handoff();
        }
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
            #[cfg(not(target_arch = "wasm32"))]
            if preview_detached
                && outcome.error_code.is_none()
                && self.project_controller.active_document().is_some()
            {
                // Reveal the newly opened Main tab even if the restored browser
                // preference had covered the entire editor.
                self.reveal_saved_preview_handoff();
            }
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
            self.project_controller
                .set_ui_layout_projection_active(false);
            self.author_views.set_read_only(true);
            return;
        }
        let layout_active = self.ui_author_surface()
            == Some(ui_editor_frontend::author_view::UiAuthorSurface::Layout);
        if let Some(outcome) = self
            .project_controller
            .set_ui_layout_projection_active(layout_active)
        {
            self.apply_project_outcome(outcome);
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
        let writable = self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_operation();
        let save_enabled = writable && snapshot.is_some_and(|s| s.dirty);
        let refresh_enabled =
            snapshot.is_some() && !self.project_controller.has_pending_operation();
        for (name, enabled) in [
            ("ui-author-save", save_enabled),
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
        // Keep actual write access independent of the command-in-flight gate below.
        // A normal geometry submission must not disable and re-enable every field.
        self.author_views.set_read_only(
            !self
                .project_controller
                .project_write_access_for_presentation(),
        );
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
    }

    fn process_author_actions(&mut self) -> bool {
        self.dispatch_author_actions().0
    }

    fn dispatch_author_actions(
        &mut self,
    ) -> (
        bool,
        Option<ui_editor_frontend::inspector::UiInspectorDispatchResult>,
    ) {
        use crate::ui_author_view::UiAuthorAction;
        use ui_editor_frontend::inspector::UiInspectorDispatchResult;
        let actions = self.author_views.drain_actions();
        let changed = !actions.is_empty();
        let mut dispatched = None;
        for action in actions {
            self.inspector_owner = InspectorOwner::Editor;
            let canvas_placement = matches!(
                &action,
                UiAuthorAction::SetSlot {
                    generation: Some(_),
                    ..
                } | UiAuthorAction::SetSlots {
                    generation: Some(_),
                    ..
                }
            );
            let valid = |node, revision| {
                self.project_controller.ui_snapshot().is_some_and(|s| {
                    s.document_revision == revision
                        && s.document
                            .as_ref()
                            .is_some_and(|d| d.nodes.contains_key(&node))
                })
            };
            let outcome = match action {
                UiAuthorAction::EnsureEventHandler(intent) => {
                    if self
                        .project_controller
                        .ui_snapshot()
                        .is_some_and(|snapshot| {
                            snapshot.project == intent.project
                                && snapshot.asset == intent.asset
                                && snapshot.project_revision == intent.project_revision
                                && snapshot.document_revision == intent.revision
                        })
                    {
                        self.inspector_host.ui.cancel_focused_draft_for_transition(
                            &mut self.declarative,
                            &self.author_views,
                        );
                        self.author_views
                            .cancel_canvas_drafts(self.declarative.runtime_mut().scene_mut());
                    }
                    let outcome = self.project_controller.ui_ensure_event_handler(&intent);
                    if outcome.error_code.is_none()
                        && intent.action
                            != ui_editor_frontend::author_view::UiEventHandlerAction::Unbind
                    {
                        self.pending_ui_logic_navigation = Some(intent);
                    }
                    outcome
                }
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
                } if valid(parent, revision) => self
                    .project_controller
                    .ui_create_widget_from_palette(&tag, parent),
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
                UiAuthorAction::SetProperties { edits, revision }
                    if !edits.is_empty() && edits.iter().all(|edit| valid(edit.node, revision)) =>
                {
                    self.project_controller.ui_set_properties(edits)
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
                UiAuthorAction::CreatePlotCurve {
                    revision,
                    catalog_token,
                    curve,
                } if valid(curve.target, revision) => match catalog_token {
                    Some(token) => match self.plot_author.valid_context(token) {
                        Some(c) => self.project_controller.ui_create_plot_curve(Some(c), curve),
                        None => crate::scene_ui::status("函数目录来源已变化，请重新读取"),
                    },
                    None => self.project_controller.ui_create_plot_curve(None, curve),
                },
                UiAuthorAction::SetPlotCurve {
                    revision,
                    catalog_token,
                    curve,
                } if valid(curve.target, revision) => {
                    if let Some(token) = catalog_token {
                        match self.plot_author.valid_context(token) {
                            Some(context) => self
                                .project_controller
                                .ui_set_plot_curve_from_context(context, curve),
                            None => crate::scene_ui::status("函数目录来源已变化，请重新读取"),
                        }
                    } else {
                        self.project_controller.ui_set_plot_curve(curve)
                    }
                }
                UiAuthorAction::RemovePlotCurve {
                    node,
                    revision,
                    series,
                } if valid(node, revision) => {
                    self.project_controller.ui_remove_plot_curve(node, series)
                }
                UiAuthorAction::ReloadPlotCatalog { node, revision } if valid(node, revision) => {
                    match self.plot_author.reload() {
                        Ok(()) => {
                            self.author_views.clear_plot_function_catalog();
                            crate::scene_ui::status("正在重新读取函数目录…")
                        }
                        Err(error) => crate::scene_ui::status(&error),
                    }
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
            dispatched = Some(
                if outcome.error_code.is_some()
                    || outcome.status == "UI 文档或布局已变化，请重新操作"
                {
                    UiInspectorDispatchResult::Rejected(outcome.status.clone())
                } else if self.project_controller.has_pending_operation() {
                    UiInspectorDispatchResult::Pending
                } else {
                    UiInspectorDispatchResult::Completed
                },
            );
            self.apply_project_outcome(outcome);
            if canvas_placement && !matches!(dispatched, Some(UiInspectorDispatchResult::Pending)) {
                self.author_views.discard_pending_canvas_inspector_preview();
            }
        }
        (changed, dispatched)
    }

    fn hierarchy_key(kind: crate::editor_registry::EditorKind) -> &'static str {
        match kind {
            crate::editor_registry::EditorKind::RenderRecipe => "project",
            crate::editor_registry::EditorKind::Scene
            | crate::editor_registry::EditorKind::Prefab => "scene-hierarchy-view",
            EditorKind::Model => "model-hierarchy-view",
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

    /// Current active tool attachment; retained Widget lookup also finds hidden docks.
    pub(super) fn tool_view_visible(&self, key: &str) -> bool {
        let Some((region, host_id, container)) = self.tool_view_owner(key) else {
            return false;
        };
        let scene = self.declarative.runtime().scene();
        let region_visible = scene
            .with_widget(self.ids.workbench, |widget| {
                let workbench = widget
                    .as_any()
                    .downcast_ref::<eui_components::Workbench>()
                    .unwrap();
                if workbench.has_exclusive_body() {
                    return workbench.exclusive_auxiliary_region() == Some(region);
                }
                if workbench.editor_maximized() {
                    return false;
                }
                let state = workbench.layout_state();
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
        region_visible
            && scene
                .with_widget(host_id, |widget| {
                    let host = widget
                        .as_any()
                        .downcast_ref::<eui_components::SideBarHost>()
                        .unwrap();
                    host.active_key() == Some(container.as_str())
                        && (host.view_count(&container) == Some(1)
                            || host.view_expanded(&container, key) == Some(true))
                })
                .unwrap_or(false)
    }

    pub(super) fn sync_run_output(&mut self) -> bool {
        let visible = self.tool_view_visible("run-output");
        self.run_output
            .sync_for_visibility(&mut self.declarative, visible)
    }

    fn show_author_hierarchy(&mut self, kind: crate::editor_registry::EditorKind) {
        self.show_hierarchy(
            if self.author_surface_is_blueprint() && kind != EditorKind::Ui {
                crate::editor_registry::EditorKind::Blueprint
            } else if kind == EditorKind::Prefab {
                EditorKind::Scene
            } else {
                kind
            },
        );
    }

    fn show_hierarchy(&mut self, kind: crate::editor_registry::EditorKind) {
        if kind == EditorKind::RenderRecipe {
            self.structure_editor = Some(kind);
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.activity_bar,
                |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ActivityBar>()
                        .unwrap()
                        .set_active_key(Some("project"))
                },
            );
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(self.ids.panel, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui_components::SideBarHost>()
                        .unwrap()
                        .set_active_key("project")
                });
            self.with_workbench_mut(|workbench| {
                workbench.set_region_visible(WorkbenchRegion::PrimarySideBar, false);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
            });
            return;
        }
        if matches!(
            kind,
            crate::editor_registry::EditorKind::Material
                | crate::editor_registry::EditorKind::Effect
                | crate::editor_registry::EditorKind::Prefab
        ) {
            if kind == EditorKind::Material
                && let Some((region, host_id, container)) = self.tool_view_owner("project")
            {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(host_id, |widget| {
                        let host = widget
                            .as_any_mut()
                            .downcast_mut::<eui_components::SideBarHost>()
                            .unwrap();
                        host.set_active_key(&container);
                        host.set_view_expanded(&container, "project", true);
                    });
                self.with_workbench_mut(|workbench| {
                    if region != WorkbenchRegion::PrimarySideBar {
                        workbench.set_region_visible(WorkbenchRegion::PrimarySideBar, false);
                    }
                    workbench.set_region_visible(region, true);
                });
            }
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

    /// Interest is scheduling state; only a changed authorized pixel projection
    /// mutates Browser widgets. It must never refresh unrelated editor panels.
    fn sync_project_browser_thumbnails(&mut self) -> bool {
        let mut image_thumbnails = self
            .project_controller
            .image_previews()
            .into_iter()
            .map(|(asset, preview)| (asset, preview.thumbnail))
            .collect::<Vec<_>>();
        image_thumbnails.extend(self.project_controller.asset_thumbnail_previews());
        image_thumbnails.sort_by_key(|(asset, _)| *asset);
        if self
            .browser_thumbnail_projection
            .as_ref()
            .is_some_and(|before| {
                before.len() == image_thumbnails.len()
                    && before.iter().zip(&image_thumbnails).all(
                        |((asset, pixels), (next_asset, next))| {
                            asset == next_asset
                                && pixels.width == next.width
                                && pixels.height == next.height
                                && std::sync::Arc::ptr_eq(&pixels.pixels, &next.pixels)
                        },
                    )
            })
        {
            return false;
        }
        self.browser_thumbnail_projection = Some(image_thumbnails.clone());
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.project_browser, |widget| {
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
            });
        true
    }

    fn refresh_scene_ui(&mut self) {
        self.advance_blueprint_navigation();
        self.resume_active_ui_projection();
        if self.blueprint_maximize_project.is_some()
            && (self.blueprint_maximize_project
                != self.project_controller.current_project_id().zip(
                    self.project_controller
                        .active_document()
                        .map(|(asset, _)| asset),
                )
                || !self.author_surface_is_blueprint())
        {
            self.restore_blueprint_maximize();
        }
        if let Some((lease, value)) = self.scene_ui.submitted_transform() {
            self.editor_documents
                .preview_inspector_submission(lease, value);
        }
        let mut opened_ui_logic = false;
        if self.pending_ui_logic_navigation.is_some()
            && !self.project_controller.has_pending_operation()
        {
            let intent = self
                .pending_ui_logic_navigation
                .take()
                .expect("pending navigation");
            if self.project_controller.current_project_id() == Some(intent.project)
                && self.project_controller.active_document() == Some((intent.asset, EditorKind::Ui))
            {
                if let Some((revision, graph, node)) = self
                    .project_controller
                    .ui_behavior_entry(&intent.host_event, intent.target)
                {
                    self.inspector_host.ui.cancel_focused_draft_for_transition(
                        &mut self.declarative,
                        &self.author_views,
                    );
                    self.inspector_host
                        .blueprint
                        .cancel_focused_draft(&mut self.declarative, &self.blueprint_views);
                    self.project_controller.select_blueprint_graph_target(graph);
                    self.pending_ui_entry_focus =
                        Some((intent.project, intent.asset, revision, graph, node));
                    self.editor_documents.set_ui_author_surface(
                        &mut self.declarative,
                        ui_editor_frontend::author_view::UiAuthorSurface::Logic,
                    );
                    self.inspector_owner = InspectorOwner::Editor;
                    self.basic_edits.retire_view_offers();
                    opened_ui_logic = true;
                } else if let Err(error) = self.start_shared_event_navigation(intent) {
                    self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
                }
            }
        }
        let scene_observation = self.authoring_observations.spans(
            cell_project::diagnostics::ProjectPerformanceStage::UiSceneBuild,
            &self.project_controller,
        );
        self.editor_documents.sync_observed(
            &mut self.declarative,
            &mut self.project_controller,
            self.preview_error.is_some(),
            self.authoring_observations.pending(),
        );
        drop(scene_observation);
        self.sync_project_browser_thumbnails();
        if let Some(ids) = self.editor_documents.active_scene_ids() {
            self.scene_ui.set_canvas_ids(ids);
        }
        if let Some(views) = self.editor_documents.active_ui_views() {
            let ids: Vec<_> = ["ui-author-hierarchy", "ui-author-palette"]
                .into_iter()
                .filter_map(|name| self.declarative.output().id(name))
                .collect();
            views.rebind_sidebars(self.declarative.runtime_mut().scene_mut(), &ids);
            self.author_views = views;
        }
        let inspector_observation = self.authoring_observations.spans(
            cell_project::diagnostics::ProjectPerformanceStage::UiInspectorRefresh,
            &self.project_controller,
        );
        #[cfg(feature = "allocation-diagnostics")]
        let _ui_inspector_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::INSPECTOR_REFRESH);
        self.inspector_host
            .sync_ui(
                &mut self.declarative,
                &self.project_controller,
                &self.author_views,
            )
            .expect("UI Inspector rows must reconcile");
        #[cfg(feature = "allocation-diagnostics")]
        drop(_ui_inspector_phase);
        self.inspector_host
            .sync_blueprint(
                &mut self.declarative,
                &mut self.project_controller,
                self.editor_documents.active_blueprint_views(),
                &mut self.blueprint_views,
            )
            .expect("Blueprint Inspector rows must reconcile");
        drop(inspector_observation);
        self.authoring_observations
            .after_refresh(&self.project_controller, &self.editor_documents);

        let document = self
            .project_controller
            .current_project_id()
            .zip(self.project_controller.active_document())
            .map(|(project, (asset, kind))| (project, asset, kind));
        if self.presented_document != document {
            self.presented_document = document;
            if let Some((_, _, kind)) = document {
                self.show_author_hierarchy(kind);
                if matches!(
                    kind,
                    crate::editor_registry::EditorKind::Scene
                        | crate::editor_registry::EditorKind::Prefab
                ) {
                    self.restore_scene_tool_state();
                }
            }
        }
        self.editor_documents.validate_scene_gestures(
            &self.declarative,
            &self.project_controller,
            self.preview_error.is_some(),
        );
        self.sync_scene_inspector();
        if let Some((component, point)) = self.editor_documents.scene_curve_control_point() {
            self.scene_ui.select_curve_control_point(component, point);
        }
        let curve_mode = self.editor_documents.scene_curve_control_mode();
        if let Some(snapshot) = self.project_controller.scene_snapshot() {
            let curves = snapshot
                .scene
                .components
                .values()
                .filter(|component| {
                    cell_3d::parametric::ParametricCurve::from_component(&component.kind).is_some()
                })
                .map(|component| component.id)
                .collect::<Vec<_>>();
            for component in curves {
                self.scene_ui
                    .set_curve_control_mode(component, curve_mode == Some(component));
            }
        }
        if let Some((component, kind)) = self.editor_documents.scene_visual_component() {
            self.scene_ui
                .sync_parametric_preview(&mut self.declarative, component, &kind);
        } else if let Some(draft) = &self.scene_parameter_draft {
            let (component, kind) = draft.inspector_preview();
            self.scene_ui
                .sync_parametric_preview(&mut self.declarative, component, kind);
        }
        self.refresh_author_ui();
        if opened_ui_logic {
            self.show_hierarchy(EditorKind::Ui);
            if let Some(canvas) = self
                .blueprint_views
                .canvas_widget_id(self.declarative.runtime().scene())
            {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .request_focus(canvas);
            }
        }
        self.sync_hierarchy_trees();
        self.sync_model_hierarchy();
        self.sync_model_controls();
        self.sync_graph_directory();
        self.sync_blueprint_breadcrumb();
        self.sync_blueprint_palette();
        self.select_inspector_tab();
        // Document mounting establishes the real view identity after the early binding pass.
        self.sync_recipe_author();
        self.sync_material_author();
        if let Some((project, asset, revision, graph, node)) = self.pending_ui_entry_focus {
            if self.project_controller.current_project_id() != Some(project)
                || self.project_controller.active_document() != Some((asset, EditorKind::Ui))
                || self.project_controller.blueprint_graph_target() != Some(graph)
                || !self
                    .editor_documents
                    .active_ui_views()
                    .is_some_and(|views| {
                        views.surface() == ui_editor_frontend::author_view::UiAuthorSurface::Logic
                    })
                || self
                    .project_controller
                    .ui_snapshot()
                    .is_some_and(|snapshot| snapshot.document_revision != revision)
            {
                self.pending_ui_entry_focus = None;
            } else if self
                .project_controller
                .blueprint_snapshot()
                .is_some_and(|snapshot| {
                    snapshot.project == project
                        && snapshot.asset == asset
                        && snapshot.document_revision == revision
                        && snapshot.graph == graph
                        && snapshot.document.node(node).is_some()
                })
            {
                self.project_controller.blueprint_select_node(Some(node));
                if self
                    .blueprint_views
                    .focus_node(self.declarative.runtime_mut().scene_mut(), node)
                {
                    self.pending_ui_entry_focus = None;
                }
            }
        }
        self.sync_application_output();
        self.sync_editor_titlebar();
        self.refresh_scene_drop_target();
    }

    fn editor_area_visible(&self) -> bool {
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
        if configuration == self.scene_drop_configuration {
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
        // Drop targets contain presentation data, never Widget identities or children.

        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.project_browser, |widget| {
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
            });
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
                "请将单个 Prefab、特效、高斯模型或声音拖入当前可编辑的场景视口",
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
        self.show_project_message("scene-3d-import", content, kind, persistent);
    }

    fn show_project_message(
        &mut self,
        key: &str,
        content: impl Into<String>,
        kind: eui::MessageKind,
        persistent: bool,
    ) {
        let Some(id) = self.declarative.output().id("project-import-messages") else {
            return;
        };
        let mut config = eui::MessageConfig::new(content, kind)
            .with_key(key)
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
        if self.display_panel_command(command) {
            return;
        }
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
        self.sync_audio_inspector();
        self.sync_material_author();
        self.sync_recipe_author();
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
        self.select_inspector_tab();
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
        if id.starts_with("file.recent.") {
            return self.open_recent_project(id);
        }
        if matches!(
            self.commands.resolve(id),
            Some(
                CellEditorCommand::OpenProject
                    | CellEditorCommand::NewProject
                    | CellEditorCommand::ImportProject
            )
        ) {
            self.pending_recent_project = None;
            self.pending_settings_navigation = None;
        }
        self.execute_navigation_continuation(id)
    }

    fn execute_navigation_continuation(&mut self, id: &str) -> bool {
        let Some(command) = self.commands.resolve(id) else {
            return false;
        };

        if self.ui_behavior_test_active()
            && !matches!(
                command,
                CellEditorCommand::StopProject
                    | CellEditorCommand::PauseProject
                    | CellEditorCommand::ResumeProject
                    | CellEditorCommand::OutputConsole
            )
        {
            return false;
        }
        if self.handle_settings_command(command) {
            return true;
        }
        if let Some(result) = self.handle_explicit_run_command(command) {
            let status = result
                .err()
                .unwrap_or_else(|| self.application_run_ui.status.clone());
            self.with_workbench_mut(|w| w.chrome_mut().status_left = status);
            return true;
        }
        if matches!(
            command,
            CellEditorCommand::RunProject
                | CellEditorCommand::PauseProject
                | CellEditorCommand::ResumeProject
                | CellEditorCommand::StopProject
        ) {
            let result = match command {
                CellEditorCommand::RunProject => self.start_application_run(),
                CellEditorCommand::PauseProject => self.pause_application_run(),
                CellEditorCommand::ResumeProject => self.resume_application_run(),
                CellEditorCommand::StopProject => {
                    self.stop_application_run();
                    Ok(())
                }
                _ => unreachable!(),
            };
            let status = result
                .err()
                .unwrap_or_else(|| self.application_run_ui.status.clone());
            self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = status);
            return true;
        }

        if self.application_input_owned()
            && (basic_edit::is_basic(command)
                || matches!(command, CellEditorCommand::Undo | CellEditorCommand::Redo))
        {
            return false;
        }
        if basic_edit::is_basic(command) && self.queue_basic_menu(command) {
            return true;
        }
        if matches!(
            command,
            CellEditorCommand::OpenProject | CellEditorCommand::NewProject
        ) && !self.project_navigation_ready()
        {
            self.pending_recent_project = None;
            return true;
        }
        #[allow(unused_mut)]
        let mut context = self.command_context();
        if command == CellEditorCommand::OpenProject {
            if let Some((generation, selection)) = self.pending_recent_project.take() {
                if generation != self.project_controller.application_session_generation() {
                    return false;
                }
                context.open_project = Some(selection);
            }
        } else if matches!(
            command,
            CellEditorCommand::NewProject | CellEditorCommand::ImportProject
        ) {
            self.pending_recent_project = None;
        }
        if !self.command_enabled(command, &context) {
            return false;
        }
        #[allow(unused_mut)]
        let mut execution =
            self.commands
                .execute(command, context.clone(), &mut self.project_controller);
        if execution == CellEditorCommandExecution::OpenFunctionLibraries {
            self.function_catalog_retries = 0;
            self.capture_function_rebind_target();
            self.function_libraries.show();
            if let Err(error) = self.refresh_function_catalog() {
                self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
            }
            return true;
        }
        if execution == CellEditorCommandExecution::NeedsFunctionPackageSelection {
            let target = self
                .project_controller
                .image_import_target(context.destination.as_ref());
            match target {
                Ok((project, destination)) => {
                    match self.project_controller.application_run_source() {
                        Ok((_, revision, _)) => {
                            self.function_package_picker
                                .pick(project, destination, revision)
                        }
                        Err(error) => {
                            self.with_workbench_mut(|workbench| {
                                workbench.chrome_mut().status_left = error
                            });
                        }
                    }
                }
                Err(error) => self.apply_project_outcome(error),
            }
            return true;
        }
        if execution == CellEditorCommandExecution::NeedsProjectSettings {
            if let Err(error) = self.open_project_settings() {
                self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
            }
            return true;
        }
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
                | CellEditorCommandExecution::NeedsHdrTextureSelection
                | CellEditorCommandExecution::NeedsAudioSelection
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
                    } else if matches!(
                        execution,
                        CellEditorCommandExecution::NeedsHdrTextureSelection
                    ) {
                        self.hdr_texture_picker.pick(project, destination);
                    } else if matches!(execution, CellEditorCommandExecution::NeedsAudioSelection) {
                        self.audio_picker.pick(project, destination);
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
            match if command == CellEditorCommand::ReopenHdrReadOnly {
                self.project_picker.pick_hdr_recovery_readonly()
            } else {
                self.project_picker.pick(purpose)
            } {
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
        if execution == CellEditorCommandExecution::ToggleBlueprintMaximize {
            self.toggle_blueprint_maximize();
            return true;
        }
        if execution == CellEditorCommandExecution::ToggleOutputConsole {
            self.toggle_output_console();
            return true;
        }
        if execution == CellEditorCommandExecution::OpenFunctions {
            match self.open_blueprint_functions() {
                Ok(()) => {
                    self.declarative.runtime_mut().scene_mut().with_widget_mut(
                        self.ids.secondary_side_bar,
                        |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui_components::SideBarHost>()
                                .unwrap()
                                .set_active_key("blueprint-functions");
                        },
                    );
                    self.with_workbench_mut(|workbench| {
                        workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, true)
                    });
                }
                Err(error) => {
                    self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
                }
            }
            return true;
        }
        if execution == CellEditorCommandExecution::OpenVariables {
            match self.open_blueprint_variables() {
                Ok(()) => {
                    self.declarative.runtime_mut().scene_mut().with_widget_mut(
                        self.ids.secondary_side_bar,
                        |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui_components::SideBarHost>()
                                .unwrap()
                                .set_active_key("blueprint-variables");
                        },
                    );
                    self.with_workbench_mut(|workbench| {
                        workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, true)
                    });
                }
                Err(error) => {
                    self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
                }
            }
            return true;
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
        self.command_enabled_with_run_gate(command, context, &std::cell::OnceCell::new())
    }

    fn command_enabled_with_run_gate(
        &self,
        command: CellEditorCommand,
        context: &CellEditorCommandContext,
        run_gate: &std::cell::OnceCell<bool>,
    ) -> bool {
        if self.project_switch_pending()
            && matches!(
                command,
                CellEditorCommand::OpenProject
                    | CellEditorCommand::NewProject
                    | CellEditorCommand::ImportProject
                    | CellEditorCommand::SaveProject
            )
        {
            return false;
        }
        if self.ui_behavior_test_active()
            && !matches!(
                command,
                CellEditorCommand::StopProject
                    | CellEditorCommand::PauseProject
                    | CellEditorCommand::ResumeProject
                    | CellEditorCommand::OutputConsole
                    | CellEditorCommand::ManageFunctionLibraries
            )
        {
            return false;
        }
        if matches!(
            command,
            CellEditorCommand::ExportSavedNativeRun | CellEditorCommand::ExportSavedWebRun
        ) && self.package_picker.is_pending()
        {
            return false;
        }
        if command == CellEditorCommand::SaveProject && self.settings_tab_active() {
            return self.project_settings.save_available()
                && self.project_controller.can_modify_project();
        }
        if self.author_surface_is_blueprint() {
            let operation = match command {
                CellEditorCommand::SaveProject => Some("project.save"),
                CellEditorCommand::Undo => Some("project.undo"),
                CellEditorCommand::Redo => Some("project.redo"),
                _ => None,
            };
            if operation.is_some_and(|op| self.blueprint_views.operation_reason(op).is_some()) {
                return false;
            }
            if basic_edit::is_basic(command)
                && !self.text_editor_focused()
                && self.blueprint_basic_target_active()
            {
                return self.basic_command_enabled(command);
            }
        }
        if let Some(enabled) = self.explicit_run_command_enabled_with_gate(command, run_gate) {
            return enabled;
        }
        #[cfg(target_arch = "wasm32")]
        if self.project_import_picker.is_pending() {
            return false;
        }

        if matches!(
            command,
            CellEditorCommand::RunProject
                | CellEditorCommand::PauseProject
                | CellEditorCommand::ResumeProject
                | CellEditorCommand::StopProject
        ) {
            let shared = self.application_run_ui.shared.borrow();
            return match command {
                CellEditorCommand::RunProject => {
                    self.project_controller.current_project_id().is_some()
                        && !self.application_run_ui.running()
                        && !self.application_run_ui.tasks.is_pending()
                }
                CellEditorCommand::PauseProject => shared.as_ref().is_some_and(|live| {
                    live.run.observe().state == cell_runtime::RunState::Running
                }),
                CellEditorCommand::ResumeProject => shared
                    .as_ref()
                    .is_some_and(|live| live.run.observe().state == cell_runtime::RunState::Paused),
                CellEditorCommand::StopProject => {
                    self.application_run_ui.preparing.is_some() || shared.is_some()
                }
                _ => false,
            };
        }
        if self.application_input_owned()
            && (basic_edit::is_basic(command)
                || matches!(command, CellEditorCommand::Undo | CellEditorCommand::Redo))
        {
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
            && !(command == CellEditorCommand::ImportHdrTexture
                && self.hdr_texture_picker.is_pending())
            && !(command == CellEditorCommand::ImportAudio && self.audio_picker.is_pending())
            && !(command == CellEditorCommand::ImportFunctionPackage
                && self.function_package_picker.is_pending())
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
        while self.project_controller.has_pending_operation()
            || self.project_controller.has_pending_publication()
        {
            self.sync_author_interaction_hint();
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
        self.project_controller
            .refresh_asset_creation_capabilities();
        let creation = [
            (
                ProjectBrowserAssetTemplate::Blueprint,
                crate::project_controller::ProjectAssetTemplate::Blueprint,
            ),
            (
                ProjectBrowserAssetTemplate::Ui,
                crate::project_controller::ProjectAssetTemplate::Ui,
            ),
            (
                ProjectBrowserAssetTemplate::Scene,
                crate::project_controller::ProjectAssetTemplate::Scene,
            ),
            (
                ProjectBrowserAssetTemplate::Prefab,
                crate::project_controller::ProjectAssetTemplate::Prefab,
            ),
            (
                ProjectBrowserAssetTemplate::RenderRecipe,
                crate::project_controller::ProjectAssetTemplate::RenderRecipe,
            ),
        ]
        .into_iter()
        .map(|(browser, template)| {
            (
                browser,
                self.project_controller
                    .asset_creation_disabled_reason(template),
            )
        })
        .collect::<Vec<_>>();
        let unchanged = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_browser, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .is_some_and(|browser| {
                        browser.creation_availability_matches("project", &creation)
                    })
            })
            .unwrap_or(false);
        if !unchanged {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.ids.project_browser, |widget| {
                    if let Some(browser) = widget.as_any_mut().downcast_mut::<ProjectBrowser>() {
                        browser.set_creation_availability("project", creation);
                    }
                });
        }
        self.sync_recent_project_menu();
        let context = self.command_context();
        let states = self
            .commands
            .groups()
            .iter()
            .flat_map(|group| group.commands.iter().copied())
            .map(|command| {
                let enabled = self.command_enabled(command, &context);
                let creation_template = match command {
                    CellEditorCommand::NewBlueprint => {
                        Some(crate::project_controller::ProjectAssetTemplate::Blueprint)
                    }
                    CellEditorCommand::NewUi => {
                        Some(crate::project_controller::ProjectAssetTemplate::Ui)
                    }
                    CellEditorCommand::NewScene => {
                        Some(crate::project_controller::ProjectAssetTemplate::Scene)
                    }
                    CellEditorCommand::NewPrefab => {
                        Some(crate::project_controller::ProjectAssetTemplate::Prefab)
                    }
                    CellEditorCommand::NewRenderRecipe => {
                        Some(crate::project_controller::ProjectAssetTemplate::RenderRecipe)
                    }
                    _ => None,
                };
                let extra = if let Some(template) = creation_template.filter(|_| !enabled) {
                    self.project_controller
                        .asset_creation_disabled_reason(template)
                } else if command == CellEditorCommand::Duplicate && !enabled {
                    self.basic_command_disabled_reason(command)
                } else {
                    command.title_shortcut().map(str::to_owned)
                };
                (command, enabled, extra)
            })
            .collect::<Vec<_>>();
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.title_menu, |widget| {
                let Some(menu) = widget.as_any_mut().downcast_mut::<eui::Menu>() else {
                    return;
                };
                for (command, enabled, extra) in states {
                    menu.set_item_enabled(command.id(), enabled);
                    menu.set_item_extra(command.id(), extra);
                }
            });
    }

    fn text_editor_focused(&self) -> bool {
        let scene = self.declarative.runtime().scene();
        let focused = scene.focused_widget();
        self.application_clipboard_context().is_some()
            || focused.is_some_and(|id| {
                scene
                    .with_widget(id, |widget| widget.as_any().is::<eui::TextInput>())
                    .unwrap_or(false)
            })
            || scene.clipboard_offer().is_some()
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

    fn restore_project_panel(&mut self, state: Option<&resource_browser::ProjectBrowserViewState>) {
        self.browser_state_generation = self.project_controller.application_session_generation();
        let collapsed = state.is_some_and(|state| state.panel_collapsed);
        let maximized = state.is_some_and(|state| state.browser.maximized);
        self.project_panel_collapsed = collapsed;
        self.with_workbench_mut(|workbench| {
            workbench.set_panel_maximized(maximized);
            workbench.set_region_visible(WorkbenchRegion::Panel, !collapsed);
        });
    }

    fn set_project_panel_collapsed(&mut self, collapsed: bool) {
        if self.project_panel_collapsed != collapsed {
            self.project_panel_collapsed = collapsed;
            self.persist_browser_state();
        }
    }

    fn persist_browser_state(&mut self) {
        if self.browser_state_generation != self.project_controller.application_session_generation()
        {
            return;
        }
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
                self.browser_thumbnail_projection = None;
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
            let state = resource_browser::ProjectBrowserViewState {
                browser: state,
                panel_collapsed: self.project_panel_collapsed,
            };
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
        self.author_views.set_canvas_wheel_routed(false);
        if !self.editor_area_visible()
            || !self.project_controller.ui_editor_active()
            || self.ui_behavior_test_active()
        {
            return;
        }
        let Some(point) = input.pointer_position() else {
            return;
        };
        if !self.author_views.canvas_point_available(point)
            || !self
                .editor_documents
                .canvas_point_available(&self.declarative, point)
        {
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
        let pixel_pan = input.axis2d("ui.canvas.pan_pixel_scroll");
        let pixel_zoom = input.axis2d("ui.canvas.zoom_pixel_scroll");
        let wheel_pan = input.axis2d("ui.canvas.pan_wheel");
        let pan = pixel_pan + wheel_pan + input.axis2d("ui.canvas.pan_trackpad");
        let scroll_zoom = pixel_zoom.y + input.axis2d("ui.canvas.zoom_trackpad").y;
        let pinch = input.axis1d("ui.canvas.zoom_pinch");
        self.author_views.set_canvas_wheel_routed(
            pixel_pan != Vec2::ZERO || pixel_zoom != Vec2::ZERO || wheel_pan != Vec2::ZERO,
        );
        let factor = crate::editor_input::canvas_scroll_zoom_factor(scroll_zoom)
            * (1. + pinch).clamp(0.5, 1.5);
        let zoomed = self.author_views.zoom_canvas_at(point, factor);
        let panned = self.author_views.pan_canvas_by(pan);
        if zoomed || panned {
            self.author_views
                .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
        }
    }

    /// Last arranged title-bar geometry, shared by live hit testing and the
    /// host's native-event snapshot. This is presentation, not author state.
    fn title_bar_interaction_geometry(&self) -> Option<(math::Rect, Vec<math::Rect>)> {
        if !self.platform.supports_title_bar_overlay() {
            return None;
        }
        let scene = self.declarative.runtime().scene();
        let (chrome, regions) = scene
            .with_widget(self.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>()?;
                Some((
                    workbench.title_bar_custom_chrome_bounds(),
                    workbench.title_bar_interactive_regions_with_overlays(scene.overlay_manager()),
                ))
            })
            .flatten()?;
        Some((chrome, regions))
    }
}

impl CellEditor {
    fn retire_unconfirmed_author_drafts_for_font_failure(&mut self) {
        // A confirmed parameter has no local Draft and retains its submitted preview.
        if self.scene_parameter_draft.is_some() {
            self.cancel_scene_parameter_draft();
        } else {
            // Rejected/late BeginEdit can set blocked without owning the
            // submitted preview. Retire only that empty editing qualification.
            self.scene_parameter_blocked = false;
            self.scene_ui.cancel_parameter_interaction();
            self.scene_ui
                .cancel_parameter_widgets(&mut self.declarative);
        }
        self.cancel_scene_create();
        if let Some(id) = self.editor_titlebar.as_ref().map(|(id, _)| *id) {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(toolbar) = widget
                        .as_any_mut()
                        .downcast_mut::<crate::titlebar_toolbar::TitlebarToolbar>(
                    ) {
                        toolbar.cancel_unconfirmed_draft();
                    }
                });
        }
        for form in [&mut self.blueprint_variables, &mut self.blueprint_functions]
            .into_iter()
            .flatten()
        {
            form.cancel_unconfirmed_draft(&mut self.declarative);
        }
        self.retire_unconfirmed_behavior_reuse_drafts();
        self.hierarchy_views
            .cancel(self.declarative.runtime_mut().scene_mut());
        self.inspector_host
            .material
            .cancel_draft(&mut self.declarative);
        self.recipe_inspector.cancel_draft(&mut self.declarative);
        self.sync_material_overlay();
        self.sync_recipe_candidate();
        self.cancel_ui_resource_author_draft();
        self.scene_ui.cancel_author_drafts(&mut self.declarative);
        self.inspector_host
            .ui
            .cancel_focused_draft_for_transition(&mut self.declarative, &self.author_views);
        self.author_views
            .cancel_canvas_drafts(self.declarative.runtime_mut().scene_mut());
        self.inspector_host
            .blueprint
            .cancel_focused_draft_for_transition(&mut self.declarative, &self.blueprint_views);
        self.blueprint_views
            .cancel_input_drafts(self.declarative.runtime_mut().scene_mut());
        self.editor_documents
            .retire_unconfirmed_input_drafts(&mut self.declarative);
        // Refresh existing projections in this non-content turn. Keep the
        // established autosave quiet window and every actual pending command.
        self.sync_author_interaction_hint();
        self.application_run_ui.gate = self.current_live_gate();
    }

    fn retire_font_failed_runtime_surface(&mut self) {
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.surface_visible = false;
            live.host.scene_host.cancel_camera_navigation();
            live.scene_presentation.retire_input();
            if let Some(owner) = live.focused.take() {
                let _ = live.host.blur_owner(owner);
            }
            live.platform = Default::default();
            live.flush_input = false;
        }
    }
}

impl EuiApplication for CellEditor {
    fn native_accessibility_enabled() -> bool {
        crate::runtime_options::frozen().native_accessibility
    }

    fn gpu_requirements() -> render::core::device_profile::GpuRequirements {
        #[cfg(feature = "pathtrace")]
        let mut requirements = render::pathtrace::gpu_requirements(false);
        #[cfg(not(feature = "pathtrace"))]
        let mut requirements = render::core::device_profile::GpuRequirements::default();
        requirements.preferred_compute_storage_buffers =
            requirements.preferred_compute_storage_buffers.max(8);
        requirements
    }
    fn optional_gpu_features() -> wgpu::Features {
        render::fire_preview::OPTIONAL_FEATURES
    }
    fn set_host_waker(&mut self, wake: eui_winit::HostWaker) {
        self.model_controls.set_waker(wake.clone());
        #[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
        self.browser_lifecycle.set_waker(wake.clone());
        #[cfg(feature = "pathtrace")]
        self.editor_documents
            .set_recipe_trace_host_waker(wake.clone());
        self.blueprint_navigation
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.asset_thumbnail_host.set_host_waker(wake.clone());
        self.shared_event_navigation
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.display_panel_preferences
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.project_settings.set_completion_waker(wake.clone());
        self.audio_inspector.set_completion_waker(wake.clone());
        self.behavior_reuse.set_completion_waker(wake.clone());
        #[cfg(feature = "memory-first-authoring")]
        self.recovery_prompt.set_waker(wake.clone());
        #[cfg(feature = "memory-first-authoring")]
        self.set_recovery_reconciliation_waker(wake.clone());
        self.run_output.set_waker(wake.clone());
        self.function_libraries.set_waker(wake.clone());
        self.ui_resource_author.set_completion_waker(wake.clone());
        self.plot_author
            .tasks
            .set_completion_waker(Some(wake.clone()));
        let runtime_wake = self
            .application_run_ui
            .bind_runtime_progress_waker(wake.clone());
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.host
                .set_runtime_progress_waker(Some(runtime_wake.clone()));
        }
        self.application_run_ui
            .scene_tasks
            .set_completion_waker(Some(runtime_wake.clone()));
        self.application_run_ui
            .authorization_retry
            .set_waker(runtime_wake);
        self.application_run_ui
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.boot_automation(wake);
    }

    fn can_close_host_window(&mut self) -> bool {
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        if let Some(automation) = &mut self.automation {
            automation.set_accepting_requests(false);
        }
        self.project_controller
            .resume_retained_import_observation_for_close();
        self.pump_automation();
        self.project_controller.cancel_runtime_export_for_close();
        self.project_controller.cancel_package_export_for_close();
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        let engine_drained = self.automation.as_ref().is_none_or(|automation| {
            automation.close_is_drained() && !automation.has_unresolved_project_results()
        });
        #[cfg(not(all(unix, not(target_arch = "wasm32"))))]
        let engine_drained = true;
        let ready = if !engine_drained
            || self.project_controller.has_pending_operation()
            || self.project_controller.recent_projects_pending()
        {
            self.apply_project_outcome(crate::scene_ui::status(
                "项目操作、发布交付或原请求回执仍未完成，请完成后再退出",
            ));
            false
        } else if self.project_settings.dirty() {
            self.protect_settings_exit();
            false
        } else {
            true
        };
        let ready = if ready
            && let Some(outcome) = self.project_controller.guard_document_recovery_transition()
        {
            self.apply_project_outcome(outcome);
            false
        } else {
            ready
        };
        if !ready {
            // A refused close is not a persistent pause. Original work continues,
            // and clients can resolve/save/query it through the same service.
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            if let Some(automation) = &mut self.automation {
                automation.set_accepting_requests(true);
            }
        }
        ready
    }

    fn service_host_work(&mut self) -> bool {
        #[cfg(feature = "pathtrace")]
        let trace_changed = self.editor_documents.retire_recipe_trace_receipts();
        #[cfg(feature = "pathtrace")]
        let trace_changed = self
            .editor_documents
            .sync_trace_cpu_budget(&mut self.project_controller)
            || trace_changed;
        #[cfg(not(feature = "pathtrace"))]
        let trace_changed = false;
        let project_changed = self.pump_automation();
        let publication_changed = self.service_export_files();
        let model_environment_changed = self.poll_model_environment();
        // Resource receipts must be consumed even when the window has no visible frames.
        // A host notification does not advance the independent simulation clock.
        let prepared = self.service_application_run_preparation();
        let breakpoints_changed = self.poll_runtime_breakpoint_binding();
        let breakpoint_canvas_changed = self.poll_blueprint_breakpoints();
        if self.application_run_ui.take_runtime_progress() {
            self.service_application_runtime_progress();
        }
        // Computation receipts service only the original zero-time continuation.
        // An accepted, due diagnostic projection can separately request a normal
        // UI frame; ordinary Console traffic keeps its previous scheduling.
        project_changed
            || model_environment_changed
            || publication_changed
            || prepared
            || breakpoints_changed
            || breakpoint_canvas_changed
            || trace_changed
            || (self.tool_view_visible("run-output")
                && ((self.application_run_ui.diagnostic_output_run.is_some()
                    && self.run_output.library_progress_frame_due())
                    || self.run_output.library_ui_access_frame_due()))
    }
    fn retire_gpu_receipts(&mut self) -> bool {
        #[cfg(feature = "pathtrace")]
        {
            let retired = self.editor_documents.retire_recipe_trace_receipts();
            return self
                .editor_documents
                .sync_trace_cpu_budget(&mut self.project_controller)
                || retired;
        }
        #[cfg(not(feature = "pathtrace"))]
        false
    }
    fn init() -> Self {
        Self::new()
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn ui_preparation_failed(&mut self, error: eui::FontLoadError) {
        // A presentation failure never cancels accepted Project commands or their
        // Applied receipts. Only the unavailable view loses input qualification.
        self.retire_unconfirmed_author_drafts_for_font_failure();
        self.retire_font_failed_runtime_surface();
        self.application_run_ui.status = format!("运行视图字体准备失败：{error}");
    }
    fn suspended_ui_window_focus(&mut self, focused: bool) {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .observe_suspended_window_focus(focused);
        self.author_views.set_preview_host_window_focused(focused);
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.window_focused = focused;
            if let Err(error) = live.host.observe_display_suspended_window_focus(focused) {
                log::error!("failed to observe actual focus on suspended runtime UI: {error}");
            }
        }
        self.retire_font_failed_runtime_surface();
    }

    fn input_config() -> InputConfig {
        CellEditorCommandRegistry::new().input_config()
    }

    fn input_config_source() -> Option<&'static str> {
        Some(CellEditorCommandRegistry::input_config_source())
    }

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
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
                disconnect_modifiers: input.modifier_mask("blueprint.disconnect"),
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
        // 搜索是当前输入所有者；仍将原始规范 UI 帧交给 TextInput/按钮，
        // 但不能先行执行底层画布导航、作品快捷键或 Space 试跑。
        if self.blueprint_views.node_search_open() {
            return;
        }
        self.process_ui_navigation(input);
        self.process_blueprint_navigation(input);
        if self.application_input_owned() {
            return;
        }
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
        let mut demand = if self.editor_area_visible() {
            self.editor_documents
                .scene_gpu_frame_demand(&self.declarative)
        } else {
            Default::default()
        };
        #[cfg(not(target_arch = "wasm32"))]
        demand.merge(self.saved_scene_gpu.gpu_frame_demand());
        demand.merge(self.editor_documents.recipe_trace_readback_demand());
        demand.merge(self.model_material_frame_demand());
        let thumbnail = self.asset_thumbnail_host.frame_demand();
        demand.merge(eui_winit::FrameDemand {
            gpu_readback_pending: thumbnail.gpu_readback_pending,
            gpu_readback_generation: thumbnail.gpu_readback_generation,
            ..Default::default()
        });
        if self.thumbnail_activity.allows_background_work() {
            demand.cpu_preparation_pending |= thumbnail.cpu_preparation_pending;
            demand.budget_deferred |= thumbnail.budget_deferred;
        }
        demand
    }

    fn frame_policy(&self) -> eui_winit::FramePolicy {
        if self.editor_area_visible() && self.editor_documents.live_fire_playing() {
            eui_winit::FramePolicy::Max
        } else {
            eui_winit::FramePolicy::Dirty
        }
    }

    fn ui_retained_layer_enabled(&self) -> bool {
        self.ui_offscreen_rendering
    }

    fn needs_continuous_redraw(&self) -> bool {
        if self.realtime_rendering.enabled()
            && self.editor_area_visible()
            && self
                .editor_documents
                .needs_realtime_redraw(&self.declarative, self.realtime_rendering)
        {
            return true;
        }
        #[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
        if self.browser_lifecycle.needs_frame() {
            return true;
        }
        #[cfg(feature = "read-scale-benchmark")]
        if self.read_scale_benchmark.needs_frame() {
            return true;
        }
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        if self.automation_editor_ui.needs_frame() {
            return true;
        }
        if self.package_picker.is_pending()
            || self.function_package_picker.is_pending()
            || self.function_libraries.is_pending()
        {
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        if self.project_import_picker.is_pending() {
            return true;
        }

        self.audio_preview.needs_frame(&self.audio_device)
            || self.audio_inspector.needs_frame()
            || self.blueprint_navigation.tasks.is_pending()
            || self.blueprint_navigation.selecting_pending()
            || self.shared_event_navigation.tasks.is_pending()
            || self.display_panel_preferences.tasks.is_pending()
            || self.application_run_ui.needs_frame()
            || self.project_settings.needs_frame()
            || self.debugger_ui.needs_frame()
            || self.behavior_reuse.needs_frame()
            || self.recovery_prompt_needs_frame()
            || self
                .run_output
                .needs_frame_for_visibility(self.tool_view_visible("run-output"))
            || self.ui_resource_author.needs_frame()
            || self.plot_author.needs_frame()
            || self.editor_documents.scene_animation_playing()
            || self.basic_edits.needs_frame()
            || self.author_views.pan_inertia_active()
            || self.blueprint_views.pan_inertia_active()
            || self.editor_documents.scene_camera_inertia_active()
            || self.editor_documents.material_feedback_pending()
            || (self.material_overlay.inspector_pending
                && self
                    .project_controller
                    .active_document()
                    .is_some_and(|(_, kind)| kind == EditorKind::Material))
            || self.editor_documents.model_animation_active()
            || self.project_controller.needs_background_poll()
            || self.pending_settings_navigation.is_some()
            || self.pending_preview_status.is_some()
            || self.scene_gltf_picker.is_pending()
            || self.effect_picker.is_pending()
            || self.image_picker.is_pending()
            || self.hdr_texture_picker.is_pending()
            || self.audio_picker.is_pending()
            || self.gaussian_picker.is_pending()
    }

    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        if self.platform.supports_native_menu() {
            let context = self.command_context();
            let run_gate = std::cell::OnceCell::new();
            self.commands
                .groups()
                .iter()
                .map(|group| {
                    NativeMenuGroup::new(
                        group.title,
                        group
                            .commands
                            .iter()
                            .filter(|command| **command != CellEditorCommand::ImportProject)
                            .flat_map(|command| {
                                let enabled = self
                                    .command_enabled_with_run_gate(*command, &context, &run_gate);
                                let title = if *command == CellEditorCommand::Duplicate && !enabled
                                {
                                    self.basic_command_disabled_reason(*command)
                                        .map(|reason| format!("{} · {reason}", command.title()))
                                        .unwrap_or_else(|| command.title().into())
                                } else {
                                    command.title().into()
                                };
                                let mut item =
                                    NativeMenuItem::new(command.id(), title).with_enabled(enabled);
                                if let Some(accelerator) = command.accelerator() {
                                    item = item.with_accelerator(accelerator);
                                }
                                if *command == CellEditorCommand::OpenProject {
                                    vec![
                                        item,
                                        NativeMenuItem::submenu(
                                            "Open Recent",
                                            self.recent_native_items(),
                                        ),
                                    ]
                                } else {
                                    vec![item]
                                }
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
        if self.settings_tab_active() {
            let scene = self.declarative.runtime().scene();
            return scene
                .clipboard_offer()
                .map(|(target, snapshot)| (scene.clipboard_session(), target, snapshot));
        }
        self.application_clipboard_context()
            .or_else(|| self.author_views.clipboard_context())
            .or_else(|| {
                let scene = self.declarative.runtime().scene();
                scene
                    .clipboard_offer()
                    .map(|(target, snapshot)| (scene.clipboard_session(), target, snapshot))
            })
            .or_else(|| self.basic_clipboard_context())
    }
    fn complete_clipboard(&mut self, completion: eui::ClipboardCompletion) {
        if self.complete_application_clipboard(&completion) {
            return;
        }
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
        self.publish_status_fps();
        #[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
        self.pump_browser_lifecycle();
        #[cfg(feature = "allocation-diagnostics")]
        let _allocation_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::UI_UPDATE);
        #[cfg(feature = "read-scale-benchmark")]
        self.advance_read_scale_benchmark(size);
        self.material_overlay.frame_index = self.material_overlay.frame_index.wrapping_add(1);

        self.application_run_ui.library_advance.begin_frame();
        self.tick_audio_preview();
        self.sync_audio_inspector();
        self.publish_audio_device_warnings();
        self.poll_project_settings();
        self.poll_runtime_breakpoint_binding();
        self.poll_runtime_debugger();
        self.poll_blueprint_breakpoints();
        self.prepare_ui_test_geometry(size);
        self.refresh_ui_test_layer_context();
        self.poll_shared_event_navigation();
        self.poll_blueprint_reference_navigation();
        self.poll_display_panel_preferences();
        self.poll_recovery_prompt();
        self.poll_function_libraries();
        self.poll_behavior_reuse();
        self.poll_blueprint_declarations();
        self.sync_run_output();
        self.poll_ui_resource_author();
        self.poll_plot_author();
        // Retire completed author forms before freezing the gate for this input frame.
        self.application_run_ui.gate = self.current_live_gate();
        let focused = input
            .window_focused()
            .unwrap_or_else(|| self.declarative.runtime().scene().is_window_focused());
        self.author_views.set_preview_host_window_focused(focused);
        let run_view_visible = self.ui_behavior_test_view_visible()
            && self.application_run_ui.view.is_some_and(|id| {
                self.declarative
                    .runtime()
                    .scene()
                    .with_widget(id, |w| {
                        w.visibility().is_visible()
                            && w.bounds().width() > 0.
                            && w.bounds().height() > 0.
                    })
                    .unwrap_or(false)
            });
        let overlay_keyboard_owned = self.declarative.runtime().scene().overlay_keyboard_owned();
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            let retire_scene_input = (!focused && live.window_focused)
                || (!run_view_visible && live.surface_visible)
                || overlay_keyboard_owned;
            live.window_focused = focused;
            live.surface_visible = run_view_visible;
            if retire_scene_input {
                live.host.scene_host.cancel_camera_navigation();
                live.scene_presentation.retire_input();
            }
            if !focused || !run_view_visible {
                if let Some(owner) = live.focused.take() {
                    let _ = live.host.blur_owner(owner);
                }
                live.platform = Default::default();
                live.flush_input = false;
            }
        }
        self.update_application_run(0.);

        self.pump_automation();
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

        if let Some(demand) = self.editor_documents.active_scene_display_demand() {
            self.project_controller.set_scene_resource_demand(demand);
        }
        let model_camera_or_trace_feedback =
            self.editor_documents
                .active_model_mut()
                .is_some_and(|model| {
                    matches!(
                        model.control_state().tab,
                        asset_preview::model_controls::ControlTab::Camera
                            | asset_preview::model_controls::ControlTab::Ray
                    ) && model.feedback_pending()
                });
        self.editor_documents
            .flush_material_feedback(&mut self.declarative);
        self.thumbnail_activity.observe(input);
        let delta_seconds = input.delta_seconds();
        if let Err(error) = self.editor_documents.tick_scene_animation(delta_seconds) {
            self.set_scene_preview_error(Some(error));
        }
        if self
            .editor_documents
            .tick_preview_animations(&mut self.declarative, delta_seconds)
        {
            self.sync_model_controls();
        }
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
        if scene_input.primary_pressed
            && self.editor_area_visible()
            && let Some((project, asset)) = input
                .pointer_position()
                .and_then(|point| self.editor_documents.document_at(&self.declarative, point))
            && self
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
        if input.cancel_requested() || input.window_focused() == Some(false) {
            if input.cancel_requested() {
                self.project_controller.cancel_hdr_texture_import();
            }
            self.cancel_scene_create();
            self.inspector_host
                .material
                .cancel_draft(&mut self.declarative);
            self.recipe_inspector.cancel_draft(&mut self.declarative);
            self.sync_recipe_candidate();
            self.sync_material_overlay();
            self.cancel_ui_resource_author_draft();
            self.blueprint_palette.cancel();
            if input.cancel_requested() && self.scene_parameter_draft.is_none() {
                self.editor_documents.escape_scene_curve_controls();
            } else {
                self.editor_documents.cancel_scene_gestures();
            }
            self.hierarchy_views
                .cancel(self.declarative.runtime_mut().scene_mut());
        }
        // Publish messages produced by this tick before an instantaneous UI event goes idle.
        self.update_application_run(input.delta_seconds());
        self.sync_application_output();
        self.scene_ui.begin_input(scene_input);
        if let Some(status) = self.pending_preview_status.take() {
            self.apply_project_outcome(crate::scene_ui::status(status));
        }
        // This frame has not produced its author actions/Drafts yet. Consume
        // receipts and recovery here, but decide new publication only after
        // process_frame has handled the current device-independent actions.
        if let Some(outcome) = self.project_controller.poll_async_without_publication() {
            self.apply_project_outcome(outcome);
        }
        #[cfg(feature = "pathtrace")]
        let trace_serviced = {
            self.editor_documents
                .sync_trace_cpu_budget(&mut self.project_controller);
            self.editor_documents
                .service_model_trace_views(&mut self.declarative, &mut self.project_controller)
        };
        #[cfg(not(feature = "pathtrace"))]
        let trace_serviced = false;
        if trace_serviced || model_camera_or_trace_feedback {
            self.sync_model_controls();
        }
        if self.material_overlay.inspector_pending {
            self.sync_material_author();
        }
        if let Some(result) = self.asset_thumbnail_host.poll() {
            self.completed_asset_thumbnail = Some(result);
        }
        if !self.project_controller.has_pending_operation()
            && let Some(result) = self.completed_asset_thumbnail.take()
            && self
                .project_controller
                .accept_asset_thumbnail_result(result)
        {
            self.sync_project_browser_thumbnails();
        }
        if self.thumbnail_activity.allows_background_work()
            && !self.project_controller.has_pending_operation()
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
            if let Some((key, snapshot)) = self.project_controller.take_ready_asset_thumbnail()
                && let Err(message) = self.asset_thumbnail_host.start(key.clone(), snapshot)
            {
                self.project_controller.accept_asset_thumbnail_result(
                    crate::asset_thumbnail::ThumbnailResult {
                        key,
                        result: Err(message),
                    },
                );
                self.refresh_scene_ui();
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
        if let Some(result) = self.hdr_texture_picker.poll() {
            let outcome = match result {
                Ok(Some(selected)) => self
                    .project_controller
                    .import_selected_hdr_texture(selected),
                Ok(None) => crate::scene_ui::status("已取消导入HDR纹理"),
                Err(error) => crate::scene_ui::status(error),
            };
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
        if let Some(result) = self.audio_picker.poll() {
            let outcome = match result {
                Ok(Some(selected)) => self.project_controller.import_selected_audio(selected),
                Ok(None) => crate::scene_ui::status("已取消导入声音"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.function_package_picker.poll() {
            let outcome = match result {
                Ok(Some(selected)) => self.project_controller.import_function_package(selected),
                Ok(None) => crate::scene_ui::status("已取消导入函数包"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        self.poll_package_file_result();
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
        if input.cancel_requested() && !self.declarative.runtime().scene().overlay_keyboard_owned()
        {
            self.inspector_host
                .ui
                .cancel_focused_draft(&mut self.declarative, &self.author_views);
            self.inspector_host
                .blueprint
                .cancel_focused_draft(&mut self.declarative, &self.blueprint_views);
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
        self.sync_editor_titlebar();
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        self.editor_ui_before_input(input);
        if self.realtime_rendering.ui && self.editor_area_visible() {
            self.editor_documents
                .repaint_visible_ui_canvases(&mut self.declarative);
        }
        if input.cancel_requested() {
            self.sync_blueprint_inspector_group_interaction();
        }
        let mut frame = if input.pointer_pressed() && self.blueprint_inspector_active() {
            let inspector = &self.inspector_host.blueprint;
            let views = &self.blueprint_views;
            self.declarative
                .runtime_mut()
                .update_with_pointer_preparation(
                    size,
                    input,
                    Some(&mut |scene| {
                        inspector.sync_group_interaction(scene, views);
                    }),
                )
        } else {
            self.declarative
                .runtime_mut()
                .update_with_input(size, input)
        };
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
        self.finish_application_input_batch();
        self.merge_application_platform(&mut frame);
        if let Some(text) = self.run_output.take_clipboard_text() {
            let request = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .request_clipboard_copy(text);
            frame.clipboard_requests.push(request);
        }
        if self.declarative.runtime().scene().overlay_keyboard_owned()
            && let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut()
        {
            live.host.scene_host.cancel_camera_navigation();
            live.scene_presentation.retire_input();
        }
        self.author_views.merge_platform_frame(&mut frame);
        self.basic_edits.merge_frame(&mut frame);
        self.author_views
            .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
        self.authoring_observations.update_complete();
        frame
    }

    fn observe_host_frame(&mut self, stats: eui_winit::HostFrameStats) {
        self.observe_status_fps();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.observe_clean_document_frame();
            self.observe_saved_open_preview_frame();
        }
        self.authoring_observations.observe_host_frame(stats);
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        #[cfg(feature = "allocation-diagnostics")]
        let _allocation_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::PROCESS_FRAME);
        self.retire_scene_create_if_stale();
        self.retire_scene_parameter_if_stale();
        self.inspector_host
            .ui
            .begin_action_batch(&self.author_views);
        let mut changed = self.declarative.capture_bindings(&frame);
        changed |= self.process_author_actions();
        for request in self.blueprint_views.take_event_once_requests() {
            if let Err(error) = self.trigger_event_once(request) {
                self.run_output.fail(&error);
                self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
            }
            changed = true;
        }
        for message in self.blueprint_views.take_ui_feedback() {
            self.set_status_left(message);
            changed = true;
        }
        for edit in self.blueprint_views.take_edit_actions() {
            self.apply_blueprint_action(edit);
            changed = true;
        }
        for drop in self.blueprint_palette.take_drops() {
            let current = self.blueprint_views.canvas_geometry();
            if !self.editor_area_visible()
                || current != Some(drop.geometry)
                || self.project_controller.blueprint_edit_context() != Some(drop.context)
            {
                self.blueprint_views.set_operation_feedback(
                    self.project_controller.blueprint_edit_context(),
                    Some("画布已变化，未添加节点；请在当前画布重新操作。".into()),
                );
                self.set_status_left("画布已变化，未添加节点；请重新操作".into());
                changed = true;
                continue;
            }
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
                    self.blueprint_views.set_operation_feedback(
                        Some(drop.context),
                        Some("此位置不能放置节点，请选择可见的空白画布。".into()),
                    );
                    self.set_status_left("此位置不能放置节点，请选择空白画布".into());
                    changed = true;
                    continue;
                }
                if let Some(position) = drop.geometry.screen_to_document(point) {
                    self.apply_blueprint_action(crate::blueprint_actions::BlueprintEditAction {
                        context: drop.context,
                        kind: match drop.library {
                            Some(entry) => {
                                crate::blueprint_actions::BlueprintEditKind::CreateLibraryCall {
                                    entry,
                                    position,
                                }
                            }
                            None => crate::blueprint_actions::BlueprintEditKind::Create {
                                template: drop.template,
                                position,
                            },
                        },
                    });
                    changed = true;
                } else {
                    self.blueprint_views.set_operation_feedback(
                        Some(drop.context),
                        Some("画布位置已失效，请重新选择放置位置。".into()),
                    );
                    self.set_status_left("画布位置已失效，请重新操作".into());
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
            if action.source == self.ids.workbench
                && action.kind == UiActionKind::ViewChanged
                && let UiActionValue::Text(view) = &action.value
                && let Some(collapsed) = match view.as_str() {
                    "panel:false" => Some(true),
                    "panel:true" => Some(false),
                    _ => None,
                }
            {
                self.set_project_panel_collapsed(collapsed);
                self.sync_command_states();
                changed = true;
                continue;
            }
            if self.handle_model_controls_action(action)
                || self.handle_model_hierarchy_action(action)
                || self.handle_audio_inspector_action(action)
            {
                changed = true;
                continue;
            }
            if self.handle_ui_test_window_action(action) {
                changed = true;
                continue;
            }
            if self.run_output.handle_action(action) {
                if let Some((run, generation)) = self.run_output.take_library_diagnostics_revoke() {
                    let status = self
                        .revoke_application_library_diagnostics(run, generation)
                        .map_or_else(|error| error, |_| "此运行的日志与进度权限已撤销".to_owned());
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = status
                    });
                }
                if let Some((run, generation)) = self.run_output.take_library_ui_revoke() {
                    let status = self
                        .revoke_application_ui_value(run, generation)
                        .map_or_else(
                            |error| error,
                            |_| "此运行的控件函数读写权限已撤销".to_owned(),
                        );
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = status
                    });
                }
                while let Some((run, generation, access)) =
                    self.run_output.take_library_animator_revoke()
                {
                    let status = self
                        .revoke_application_scene_animator(run, generation, access)
                        .map_or_else(|error| error, |_| "此运行的动画函数权限已撤销".to_owned());
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = status
                    });
                }
                while let Some((run, generation, access)) =
                    self.run_output.take_library_public_number_revoke()
                {
                    let status = self
                        .revoke_application_public_number(run, generation, access)
                        .map_or_else(|error| error, |_| "此运行的公开属性函数权限已撤销".into());
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = status
                    });
                }
                self.sync_run_output();
                changed = true;
                continue;
            }
            if self.process_blueprint_breadcrumb_action(action) {
                continue;
            }
            if self.process_graph_directory_action(action) {
                changed = true;
                continue;
            }
            if self.handle_runtime_debugger_tab_action(action) {
                changed = true;
            }
            if matches!(action.source, source if source == self.ids.activity_bar || source == self.ids.primary_side_bar)
                && matches!(
                    action.kind,
                    UiActionKind::SelectionChanged | UiActionKind::Expanded
                )
                && matches!(&action.value, UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "behavior-reuse")
            {
                if let Err(error) = self.open_behavior_reuse() {
                    self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
                }
                changed = true;
            }
            if (action.source == self.ids.activity_bar
                || action.source == self.ids.primary_side_bar)
                && matches!(
                    action.kind,
                    UiActionKind::SelectionChanged | UiActionKind::Expanded
                )
                && matches!(&action.value, UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "ui-resource-author")
            {
                if let Err(error) = self.open_ui_resource_author() {
                    self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
                }
                changed = true;
            }
            if self.handle_ui_resource_author_action(action) {
                changed = true;
                continue;
            }
            if (action.source == self.ids.activity_bar
                || action.source == self.ids.primary_side_bar
                || self.is_blueprint_member_tab_source(action.source))
                && matches!(
                    action.kind,
                    UiActionKind::SelectionChanged | UiActionKind::Expanded
                )
                && matches!(&action.value, UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "blueprint-variables")
            {
                if let Err(error) = self.open_blueprint_variables() {
                    self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
                }
                changed = true;
            }
            if self.is_blueprint_member_tab_source(action.source)
                && matches!(
                    action.kind,
                    UiActionKind::SelectionChanged | UiActionKind::Expanded
                )
                && matches!(&action.value, UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "blueprint-functions")
            {
                if let Err(error) = self.open_blueprint_functions() {
                    self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
                }
                changed = true;
            }
            #[cfg(feature = "memory-first-authoring")]
            if self.recovery_prompt.handle_action(action) {
                self.project_controller
                    .set_recovery_pending(self.recovery_prompt.blocks_authoring());
                changed = true;
                continue;
            }
            if self.handle_blueprint_functions_action(action) {
                changed = true;
                continue;
            }
            if self.handle_function_library_action(action) {
                changed = true;
                continue;
            }
            if self.handle_blueprint_variables_action(action) {
                changed = true;
                continue;
            }
            if self.handle_behavior_reuse_action(action) {
                changed = true;
                continue;
            }
            if self.handle_debugger_action(action) {
                changed = true;
                continue;
            }
            if self.handle_recipe_author_action(action) {
                changed = true;
                continue;
            }
            if self.handle_material_author_action(action) {
                changed = true;
                continue;
            }
            if self.handle_project_switch_action(action) {
                changed = true;
                continue;
            }
            if self.handle_global_settings_action(action) {
                changed = true;
                continue;
            }
            if self.handle_project_settings_action(action) {
                changed = true;
                continue;
            }
            if self.apply_application_viewport_action(action) {
                changed = true;
                continue;
            }
            if self.inspector_host.ui.handle_action(
                action,
                &self.author_views,
                &mut self.declarative,
            ) {
                ui_inspector_changed = true;
                // Settle each explicit confirmation before admitting the next
                // candidate. Later fields keep their original lease and receive
                // Busy/conflict feedback instead of silently disappearing.
                let (_, result) = self.dispatch_author_actions();
                if let Some(result) = result {
                    self.inspector_host
                        .ui
                        .finish_dispatch(action.source, result);
                }
                changed = true;
                continue;
            }
            if self.inspector_host.blueprint.handle_action(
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
                .blueprint_views
                .handle_node_search_action(action, self.declarative.runtime_mut().scene_mut())
            {
                // AX/按钮确认与指针/键盘确认进入相同作者队列，不依赖下一次人机输入才提交。
                for edit in self.blueprint_views.take_edit_actions() {
                    self.apply_blueprint_action(edit);
                }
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

            if self.shared_event_action(action) {
                changed = true;
                continue;
            }
            if self.display_panel_action(action) {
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
                            | crate::editor_registry::EditorKind::Model
                            | crate::editor_registry::EditorKind::Effect
                    ) {
                        self.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
                            source_id: "project".into(),
                            entry_key: asset.to_string(),
                        });
                    } else if self
                        .editor_documents
                        .is_navigation_action(&self.declarative, action)
                    {
                        self.show_author_hierarchy(kind);
                    }
                }
                self.apply_project_outcome(outcome);
                // Retire the previous owner even when multiple tab switches share one frame.
                self.sync_editor_titlebar();
                changed = true;
                continue;
            }

            if self.handle_editor_titlebar_action(action) {
                changed = true;
                continue;
            }

            if self
                .scene_ui
                .transform_group_action(&mut self.declarative, action)
                || self.scene_transform_action(action)
            {
                // Expansion and local numeric edits can finish without a Project outcome.
                // Present changed rows in this input batch, before the shell renders again.
                self.sync_scene_inspector();
                changed = true;
                continue;
            }
            if self.handle_section_author_action(action) {
                changed = true;
                continue;
            }
            if let Some((version, entity, active)) = self.scene_ui.entity_active_action(action) {
                let valid = self
                    .project_controller
                    .scene_snapshot()
                    .is_some_and(|snapshot| {
                        (
                            snapshot.project,
                            snapshot.scene_asset,
                            snapshot.project_revision,
                            snapshot.author_revision,
                        ) == version
                            && snapshot.scene.entities.contains_key(&entity)
                    })
                    && self.project_controller.scene_selected_entity() == Some(entity)
                    && self.project_controller.scene_edit_ready()
                    && self.project_controller.can_modify_project();
                if valid {
                    let outcome = self.project_controller.scene_submit_edit(
                        scene_editor::SceneEditRequest::SetEntityActive { entity, active },
                        "设置实体启用状态",
                        false,
                    );
                    self.apply_project_outcome(outcome);
                } else {
                    self.apply_project_outcome(crate::scene_ui::status(
                        "实体状态已改变，请重新操作",
                    ));
                }
                changed = true;
                continue;
            }
            if self.scene_parameter_action(action) {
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
            if self.scene_create_action(action) {
                changed = true;
                continue;
            }
            if self.editor_documents.preview_action(
                &mut self.declarative,
                &mut self.project_controller,
                action,
            ) {
                if self
                    .editor_documents
                    .active_model_mut()
                    .is_some_and(|model| model.is_trace_mode_action(action))
                {
                    self.reveal_model_controls();
                }
                self.sync_model_controls();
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
                if self.editor_documents.scene_interaction_active()
                    && self.scene_parameter_draft.is_some()
                {
                    self.scene_parameter_draft = None;
                    self.editor_documents.set_scene_parameter_preview(None);
                    self.scene_ui.cancel_author_drafts(&mut self.declarative);
                }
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
                        "model-hierarchy-view" => Some(EditorKind::Model),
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
                    let handled = self.handle_project_activity_action(action.kind);
                    if self
                        .tool_view_owner("project")
                        .is_some_and(|(region, _, _)| region == WorkbenchRegion::Panel)
                    {
                        self.set_project_panel_collapsed(
                            action.kind == UiActionKind::Collapsed && !handled,
                        );
                    }
                    self.sync_command_states();
                    changed = true;
                } else if action.kind == UiActionKind::SelectionChanged
                    && (value == "user" || value == "settings")
                {
                    changed |= self.reset_global_activity();
                    if value == "settings" {
                        self.open_global_settings();
                        changed = true;
                    }
                }
            }
        }
        if ui_inspector_changed {
            changed |= self.process_author_actions();
            #[cfg(feature = "allocation-diagnostics")]
            let _ui_inspector_phase = crate::allocation_diagnostics::stage(
                crate::allocation_diagnostics::INSPECTOR_REFRESH,
            );
            self.inspector_host
                .sync_ui(
                    &mut self.declarative,
                    &self.project_controller,
                    &self.author_views,
                )
                .expect("UI Inspector action rows must reconcile");
            #[cfg(feature = "allocation-diagnostics")]
            drop(_ui_inspector_phase);
        }
        if !frame.actions.is_empty() {
            changed |= self.sync_blueprint_inspector_group_interaction();
        }
        for edit in self.blueprint_views.take_edit_actions() {
            self.apply_blueprint_action(edit);
            changed = true;
        }
        changed |= self.process_ui_widget_getter_requests();
        changed |= self.process_hierarchy_actions();
        if self.finish_scene_parameters() {
            changed = true;
        }
        changed |= self.process_basic_edits();
        self.sync_author_interaction_hint();
        if let Some(outcome) = self.project_controller.poll_async() {
            self.apply_project_outcome(outcome);
            changed = true;
        }
        // This turn can receive a completed export after update's earlier poll.
        // Handoff only after the final normal-frame receipt consumer, without
        // keeping an extra redraw/pending gate alive while content is suspended.
        changed |= self.service_export_files();
        changed |= self.resume_settings_navigation();
        changed |= self.resume_project_switch();
        changed |= self.editor_documents.reflow(&mut self.declarative);
        if self.refresh_visible_images() {
            changed |= self.sync_project_browser_thumbnails();
        }
        changed |= self.reconcile_project_settings_tab();
        self.refresh_scene_drop_target();
        // All input-batch actions and their available receipts are complete.
        // Release only the old frame snapshot before the final Run projection.
        changed |= self.settle_application_run_gate();
        changed |= self.sync_editor_titlebar();
        // Actions can reveal a dock or restore it after Stop. Publish its newest
        // accepted presentation before this frame is rendered, without another input.
        changed |= self.sync_run_output();
        // A canvas drag can move the preview without emitting a Project command or EUI
        // action. Consume its field changes in this input frame, including hidden axes.
        if self.inspector_host.ui.needs_field_sync(&self.author_views) {
            changed |= self
                .inspector_host
                .sync_ui(
                    &mut self.declarative,
                    &self.project_controller,
                    &self.author_views,
                )
                .expect("UI Inspector canvas projection");
        }
        let mut mesh_changed = changed || frame.mesh_changed;
        let mut mesh = if changed {
            self.declarative.apply_bindings();
            let _render_observation = self.authoring_observations.spans(
                cell_project::diagnostics::ProjectPerformanceStage::UiRenderFrame,
                &self.project_controller,
            );
            self.declarative.runtime_mut().render(size)
        } else {
            frame.mesh.clone()
        };
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        if self.editor_ui_after_frame(&frame) {
            self.declarative.apply_bindings();
            mesh = self.declarative.runtime_mut().render(size);
            self.editor_ui_after_selection_render();
            mesh_changed = true;
        }
        self.sync_blueprint_palette();
        self.sync_basic_clipboard_offer();
        self.application_run_ui.library_advance.end_frame();
        FrameOutput::new(mesh, mesh_changed)
    }

    fn window_chrome_hit_test(&self, position: Vec2, _window_size: Vec2) -> WindowChromeHitTest {
        let Some((chrome, regions)) = self.title_bar_interaction_geometry() else {
            return WindowChromeHitTest::Client;
        };
        let contains = |bounds: math::Rect| {
            position.x >= bounds.min.x
                && position.x <= bounds.max.x
                && position.y >= bounds.min.y
                && position.y <= bounds.max.y
        };
        if regions.into_iter().any(contains) {
            WindowChromeHitTest::InteractiveTitleBar
        } else if chrome.width() > 0.0 && chrome.height() > 0.0 && contains(chrome) {
            WindowChromeHitTest::DragRegion
        } else {
            WindowChromeHitTest::Client
        }
    }

    fn window_chrome_interactive_regions(&self, _window_size: Vec2) -> Vec<math::Rect> {
        self.title_bar_interaction_geometry()
            .map(|(_, regions)| regions)
            .unwrap_or_default()
    }

    fn gpu_surface_unavailable(&mut self) {
        self.editor_documents.suspend_fire_presentation();
        self.asset_thumbnail_host.suspend_background_work();
        #[cfg(feature = "pathtrace")]
        self.editor_documents.withdraw_recipe_trace_surface_work();
    }

    fn gpu_ui_surface_plans(&self, plans: &mut Vec<eui::UiSurfacePlan>) {
        if let Some(live) = self.application_run_ui.shared.borrow().as_ref() {
            if live.authorized && live.surface_visible {
                live.host.export_gpu_plans(plans);
            }
        }
    }
    fn invalidate_detached_ui_surface_residency(&mut self) {
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.host.invalidate_gpu_surface_residency();
        }
    }
    fn gpu_ui_surface_ready(
        &mut self,
        image: eui::ExternalImageId,
        generation: u64,
        ready: bool,
    ) -> bool {
        self.application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .is_some_and(|live| live.host.accept_gpu_surface(image, generation, ready))
    }
    fn gpu_frame_presented(&mut self) {
        if self.editor_area_visible() {
            self.editor_documents
                .gpu_frame_presented(self.declarative.runtime().scene().is_window_focused());
        }
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            let current = live.scene_presentation.world_ui_presentation();
            live.host.world_input().publish(current);
        }
    }
    fn encode_gpu_frame_after_ui_surfaces(&mut self, post: &mut eui_winit::UiSurfaceGpuFrame<'_>) {
        self.encode_application_scene(post);
    }
    fn encode_gpu_frame(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) {
        #[cfg(not(target_arch = "wasm32"))]
        self.saved_scene_gpu.encode(
            frame,
            self.project_controller
                .saved_open_preview()
                .map(|source| source.generation),
        );
        #[cfg(feature = "read-scale-benchmark")]
        self.read_scale_benchmark
            .observe_scale_factor(f64::from(frame.scale_factor));
        if let Some(views) = &self.shared_event_navigation.views {
            let _ = views.encode_grid(self.declarative.runtime().scene(), frame);
        }

        self.asset_thumbnail_host
            .set_device_resources(frame.context.device_resources().clone());

        if self.editor_area_visible() {
            match self.editor_documents.encode_gpu(&self.declarative, frame) {
                Ok(true) => self.set_scene_preview_error(None),
                Ok(false) => {}
                Err(error) => self.set_scene_preview_error(Some(error)),
            }
        } else {
            self.editor_documents.release_unused_material_images(frame);
        }
        self.encode_model_material_images(frame);
        if self.thumbnail_activity.allows_background_work()
            && !self.project_controller.has_pending_author_operation()
            && !self.editor_documents.scene_camera_inertia_active()
        {
            if let Err(error) = self.asset_thumbnail_host.encode_pending(frame) {
                log::warn!("thumbnail preparation deferred: {error}");
            }
        } else {
            self.asset_thumbnail_host.suspend_background_work();
        }
    }
}

impl CellEditor {
    fn apply_global_rendering_preferences(
        &mut self,
        preferences: &crate::global_preferences::GlobalPreferences,
    ) {
        self.realtime_rendering = crate::editor_documents::RealtimeRendering {
            ui: preferences.ui_realtime_rendering,
            scene: preferences.scene_realtime_rendering,
        };
        #[cfg(not(target_arch = "wasm32"))]
        let offscreen = preferences
            .ui_surface_cache_enabled(std::env::var("CELL_UI_SURFACE_CACHE").ok().as_deref());
        #[cfg(target_arch = "wasm32")]
        let offscreen = preferences.ui_surface_cache_enabled(None);
        if self.ui_offscreen_rendering != offscreen {
            self.ui_offscreen_rendering = offscreen;
            self.declarative
                .runtime_mut()
                .scene_mut()
                .set_surface_cache_enabled(offscreen);
        }
        #[cfg(feature = "pathtrace")]
        if self
            .project_controller
            .set_model_preview_ray_tracing_enabled(preferences.model_preview_ray_tracing)
        {
            self.editor_documents.sync_model_rendering_preference(
                &mut self.declarative,
                &mut self.project_controller,
            );
            self.sync_model_controls();
        }
    }

    fn poll_package_file_result(&mut self) -> bool {
        if let Some(result) = self.package_picker.poll() {
            use crate::resource_package_picker::PackageFileResult;
            let outcome = match result {
                Ok(PackageFileResult::Import(Some(selected))) => {
                    self.project_controller.import_resource_package(selected)
                }
                Ok(PackageFileResult::Import(None)) => crate::scene_ui::status("已取消导入资源包"),
                #[cfg(any(test, target_arch = "wasm32"))]
                Ok(PackageFileResult::Saved(true)) => {
                    crate::scene_ui::status(if cfg!(target_arch = "wasm32") {
                        "已请求浏览器下载资源包"
                    } else {
                        "资源包已保存到项目外"
                    })
                }
                #[cfg(any(test, target_arch = "wasm32"))]
                Ok(PackageFileResult::Saved(false)) => crate::scene_ui::status("已取消导出资源包"),
                #[cfg(not(target_arch = "wasm32"))]
                Ok(PackageFileResult::ResourceSelected(selected)) => self
                    .project_controller
                    .select_package_export_output(selected),
                #[cfg(not(target_arch = "wasm32"))]
                Ok(PackageFileResult::RuntimeSelected(selected)) => self
                    .project_controller
                    .select_runtime_export_output(selected),
                #[cfg(any(test, target_arch = "wasm32"))]
                Ok(PackageFileResult::Published(saved)) => crate::scene_ui::status(if saved {
                    if cfg!(target_arch = "wasm32") {
                        "已请求浏览器下载 .cellapp 已发布项目"
                    } else {
                        ".cellapp 已发布项目已保存，可使用 Cell 运行器打开"
                    }
                } else {
                    "已取消保存已发布项目"
                }),
                Err(error) => {
                    self.project_controller.cancel_runtime_export_selection();
                    self.project_controller.cancel_package_export_selection();
                    crate::scene_ui::status(error)
                }
            };
            self.apply_project_outcome(outcome);
            return true;
        }
        false
    }

    fn service_export_files(&mut self) -> bool {
        let mut changed = false;
        // A synchronous Native choice can finish in this same service turn;
        // consume it and start the original write without requiring a UI frame.
        for _ in 0..2 {
            changed |= self.poll_package_file_result();
            changed |= self.handoff_ready_exports();
        }
        changed
    }
    fn handoff_ready_exports(&mut self) -> bool {
        let mut changed = false;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(outcome) = self.project_controller.service_package_export_delivery() {
            self.apply_project_outcome(outcome);
            changed = true;
        }
        if !self.package_picker.is_pending() {
            match self.project_controller.package_export_needs_selection() {
                Ok(true) => {
                    changed = true;
                    self.project_controller.package_export_selection_started();
                    #[cfg(not(target_arch = "wasm32"))]
                    self.package_picker.choose_resource_output();
                    #[cfg(target_arch = "wasm32")]
                    if let Some(bytes) = self.project_controller.take_package_export_for_browser() {
                        self.package_picker.save(bytes);
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    changed = true;
                    self.apply_project_outcome(crate::scene_ui::status(format!(
                        "资源包来源已失效，未交付：{error}"
                    )));
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(outcome) = self.project_controller.service_runtime_export_delivery() {
            self.apply_project_outcome(outcome);
            changed = true;
        }
        if !self.package_picker.is_pending() {
            match self.project_controller.runtime_export_needs_selection() {
                Ok(true) => {
                    changed = true;
                    self.project_controller.runtime_export_selection_started();
                    #[cfg(not(target_arch = "wasm32"))]
                    self.package_picker.choose_runtime_output();
                    #[cfg(target_arch = "wasm32")]
                    if let Some(bytes) = self.project_controller.take_runtime_export_for_browser() {
                        self.package_picker.save_runtime(bytes);
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    changed = true;
                    self.apply_project_outcome(crate::scene_ui::status(format!(
                        "运行包已构建；原来源已失效，未交付：{error}"
                    )));
                }
            }
        }
        changed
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
            #[cfg(all(test, not(target_arch = "wasm32")))]
            application_layers: id("application-layers")?,
            effect_binding_modal: id("effect-binding-modal")?,
            workbench: id("workbench")?,
            activity_bar: id("activity-bar")?,
            primary_side_bar: id("primary-side-bar")?,
            secondary_side_bar: id("secondary-side-bar")?,
            panel: id("panel-host")?,
            project_browser: id("project-browser")?,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            editor_focus_target: id("editor-document-grid")?,
            title_menu: id("title-menu")?,
            project_modal: id("project-modal")?,
            project_settings_modal: id("project-settings-modal")?,
            global_settings: global_settings::GlobalSettingsIds::from_output(output)?,
            project_switch_modal: id("project-switch-modal")?,
            debugger_panel: id("runtime-debugger-panel")?,
            behavior_reuse_panel: id("behavior-reuse-panel")?,
            blueprint_variables_panel: id("blueprint-variables-panel")?,
            blueprint_functions_panel: id("blueprint-functions-panel")?,
            function_library_panel: id("function-library-panel")?,
            #[cfg(feature = "memory-first-authoring")]
            session_recovery_panel: id("session-recovery-panel")?,
            ui_test_layer: id("ui-test-layer")?,
            ui_resource_author_panel: id("ui-resource-author-panel")?,
            project_name_input: id("project-name-input")?,
            #[cfg(any(test, target_arch = "wasm32"))]
            project_list: id("project-list")?,
            #[cfg(target_arch = "wasm32")]
            project_dialog_cancel: id("project-dialog-cancel")?,
            #[cfg(target_arch = "wasm32")]
            project_dialog_confirm: id("project-dialog-confirm")?,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/scene_tests.rs"]
mod scene_tests;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "ui/font_failure_tests.rs"]
mod font_failure_tests;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "ui/publish_handoff_tests.rs"]
mod publish_handoff_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/document_tabs_tests.rs"]
mod document_tabs_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/scene_drop_tests.rs"]
mod scene_drop_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/blueprint_execution_convergence_p6_tests.rs"]
mod blueprint_execution_convergence_p6_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/debug_execution_p6_tests.rs"]
mod debug_execution_p6_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/tests.rs"]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/run_output_visibility_tests.rs"]
mod run_output_visibility_tests;
