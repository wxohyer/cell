//! 编辑器主 UI 壳体入口模块：管理工作台布局、前端视图、命令注册与宿主事件路由。

// 核心拆分模块：初始化、浏览器与结果、场景与检视器、命令与弹窗、宿主接口、每帧管线
mod blueprint_spawn_input;
mod bootstrap;
mod browser_and_outcomes;
mod commands_and_dialogs;
mod effect_alias_import;
mod frame_pipeline;
mod host_application;
mod scene_and_inspector;
mod shell_services;
mod workbench_layout;

mod appearance_card;
mod application_run;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod application_run_preparation_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod application_run_project_concurrency_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod application_run_query_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod application_run_tests;
mod audio_drop;
mod audio_inspector;
#[cfg(not(target_arch = "wasm32"))]
mod automation_breakpoints;
#[cfg(not(target_arch = "wasm32"))]
mod automation_debug;
#[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
mod automation_lifecycle;
#[cfg(not(target_arch = "wasm32"))]
mod automation_model_preview;
mod automation_runtime;
mod basic_edit;
mod behavior_reuse;
mod blueprint;
mod blueprint_breakpoints;
mod blueprint_functions;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_maximize_tests;
mod blueprint_navigation;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_shortcut_burst_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_sidebar_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_tests;
mod blueprint_timeline;
mod blueprint_variables;
mod breakpoint_binding;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod breakpoint_binding_tests;
#[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
mod browser_lifecycle;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod camera_controller_tests;
mod debug_inspection;
mod debugger;
mod debugger_host;
mod effect_logic_preview;
mod effects;
mod inspector_host;
#[cfg(all(test, feature = "pathtrace", not(target_arch = "wasm32")))]
mod model_trace_host_tests;

mod function_libraries;
mod function_library_integration;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod function_library_integration_tests;
mod global_settings;
mod graph_navigation;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod graph_navigation_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod hdr_import_tests;
mod hierarchy;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod hierarchy_tests;
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
mod library_host_progress_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod library_ui_value_tests;
mod material_author;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod material_author_tests;
mod material_full_overlay;
mod material_overlay;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod material_overlay_tests;
mod model_controls;
mod particle_workbench;
mod plot_author;
mod project_settings;
mod project_switch;
mod recent_projects;
mod recovery_integration;
mod recovery_layer;
mod render_recipe_author;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod render_recipe_author_tests;
mod run_messages;
mod run_targets;
#[cfg(not(target_arch = "wasm32"))]
mod saved_open_preview;
#[cfg(not(target_arch = "wasm32"))]
mod saved_scene_preview;
mod scene_create;
mod scene_logic;
mod scene_parameters;
mod shared_event_navigation;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod spatial_logic_tests;
mod start_page;
mod status_fps;
mod titlebar;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod titlebar_tests;
mod ui_behavior_test;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod ui_behavior_tests;
mod ui_control_refs;
mod ui_logic;
mod ui_resource_author;
#[cfg(all(unix, not(target_arch = "wasm32")))]
mod automation_editor_ui;
mod automation_host;
#[cfg(all(unix, not(target_arch = "wasm32")))]
mod automation_screenshot;
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
mod preview_clipboard_tests;

use std::collections::BTreeMap;

use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, FontAtlas, UiActionKind, UiActionValue, UiFrame,
    UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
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
    start_page_layer: WidgetId,
    start_page: WidgetId,
    title_menu: WidgetId,
    project_modal: WidgetId,
    project_settings_modal: WidgetId,
    effect_alias_modal: WidgetId,
    effect_alias_label: WidgetId,
    effect_alias_choice: WidgetId,
    effect_alias_next: WidgetId,
    effect_alias_cancel: WidgetId,
    global_settings: global_settings::GlobalSettingsIds,
    project_switch_modal: WidgetId,
    debugger_panel: WidgetId,
    behavior_reuse_panel: WidgetId,
    blueprint_variables_panel: WidgetId,
    blueprint_functions_panel: WidgetId,
    variable_declarations_panel: WidgetId,
    function_declarations_panel: WidgetId,
    function_library_panel: WidgetId,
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

#[derive(Default, PartialEq, Eq)]
enum FontRecovery {
    #[default]
    Ready,
    Requested,
    Repainted,
    AwaitingNormalFrame,
}

pub struct CellEditor {
    font_recovery: FontRecovery,
    status_fps: Option<status_fps::FrameRate>,
    realtime_rendering: crate::editor_documents::RealtimeRendering,
    render_quality: crate::global_preferences::RenderQuality,
    ui_offscreen_rendering: bool,
    ui_split_mesh_output: bool,
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    automation_lifecycle: automation_lifecycle::AutomationLifecycleState,
    #[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
    browser_lifecycle: browser_lifecycle::BrowserLifecycleBridge,
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    automation: Option<crate::automation::Automation>,
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    automation_wake: Option<eui_winit::HostWaker>,
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    mcp_enabled: bool,
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    mcp_allow_write: bool,
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    automation_editor_ui: automation_editor_ui::EditorUiHost,
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    automation_screenshot: automation_screenshot::AutomationScreenshotState,
    declarative: DeclarativeUi,
    author_views: crate::ui_author_view::UiAuthorViews,
    recipe_inspector: asset_preview::render_recipe_inspector::RenderRecipeInspector,
    recipe_author_ui: render_recipe_author::RecipeAuthorUi,
    material_overlay: material_overlay::MaterialOverlayUi,
    blueprint_views: crate::blueprint_surface::BlueprintViews,
    blueprint_timeline: blueprint_timeline::BlueprintTimelineDock,
    inspector_host: inspector_host::InspectorHost,
    model_hierarchy: asset_preview::model_hierarchy::ModelHierarchyPanel,
    model_controls: model_controls::ModelControlsDock,
    particle_workbench: particle_workbench::ParticleWorkbenchDock,
    hierarchy_views: crate::hierarchy_views::HierarchyViews,
    hierarchy_sources: [Option<(db::ProjectId, db::AssetId)>; 3],
    hierarchy_tree_cache: [Option<hierarchy::HierarchyTreeCacheKey>; 3],
    #[cfg(test)]
    hierarchy_tree_rebuilds: [u64; 3],
    blueprint_palette: crate::blueprint_palette::BlueprintPalette,
    run_output: crate::run_output::RunOutputPanel,
    blueprint_maximize_project: Option<(db::ProjectId, db::AssetId)>,
    scene_focus_owner: Option<(db::ProjectId, db::AssetId)>,
    blueprint_navigation: blueprint_navigation::Navigation,
    ids: CellEditorIds,
    platform: PlatformCapabilities,
    project_controller: ProjectController,
    browser_state_generation: u64,
    workbench_layout: workbench_layout::LayoutPreferences,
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
    variable_tree: Option<blueprint_variables::VariableTree>,
    function_tree: Option<blueprint_functions::FunctionTree>,
    blueprint_variables: Option<blueprint_editor_frontend::author_members::BlueprintAuthorForm>,
    blueprint_functions: Option<blueprint_editor_frontend::author_members::BlueprintAuthorForm>,
    detached_declarations: Vec<eui_components::SideBarPage>,
    blueprint_member_submission: Option<blueprint_functions::MemberSubmission>,
    ui_resource_author: ui_resource_author::UiResourceAuthorUi,
    plot_author: plot_author::PlotAuthorUi,
    model_titlebar_owner: Option<eui::ExternalImageId>,
    editor_titlebar: Option<(WidgetId, crate::titlebar_toolbar::ToolbarOwner)>,
    editor_documents: crate::editor_documents::EditorDocuments,
    start_page_pinned: bool,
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
    effect_alias_import: Option<effect_alias_import::EffectAliasImport>,
    function_package_picker: crate::function_package_picker::FunctionPackagePicker,
    function_execution_approvals: crate::frozen_function_input::FunctionExecutionApprovals,
    function_libraries: function_libraries::FunctionLibraryUi,
    function_catalog_scope: Option<(db::ProjectId, u64, Vec<(db::AssetId, String)>)>,
    function_catalog_retries: u8,
    scene_import_feedback_pending: bool,
    image_picker: crate::image_file_picker::ImagePicker,
    hdr_texture_picker: crate::image_file_picker::ImagePicker,
    audio_picker: crate::image_file_picker::ImagePicker,
    audio_import_generation: Option<u64>,
    audio_device: crate::audio_device::SharedAudioDevice,
    audio_preview: crate::audio_preview::AudioPreview,
    audio_inspector: audio_inspector::AudioInspector,
    effect_audio: audio_inspector::EffectAudio,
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
    #[cfg(feature = "scene-demo")]
    scene_demo_request: Option<cell_project::ProjectCreateRequest>,
    inspector_owner: InspectorOwner,
    commands: CellEditorCommandRegistry,
    pending_trash_purge: Option<String>,
    pending_recent_project: Option<(u64, ProjectSelection)>,
    pending_settings_navigation: Option<(CellEditorCommand, u64)>,
    global_settings: global_settings::GlobalSettingsState,
    basic_edits: basic_edit::BasicEditState,
    input_state: EditorInputState,
    quick_create_shortcuts: blueprint_spawn_input::QuickCreateShortcuts,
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
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod scene_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod document_tabs_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod run_output_visibility_tests;
