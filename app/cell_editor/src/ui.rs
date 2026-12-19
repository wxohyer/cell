//! 编辑器主 UI 壳体入口模块：管理工作台布局、前端视图、命令注册与宿主事件路由。

// 核心拆分模块：初始化、浏览器与结果、场景与检视器、命令与弹窗、宿主接口、每帧管线
mod bootstrap;
mod browser_and_outcomes;
mod commands_and_dialogs;
mod effect_alias_import;
mod frame_pipeline;
mod blueprint_spawn_input;
mod workbench_layout;
mod host_application;
mod scene_and_inspector;

#[path = "ui/appearance_card.rs"]
mod appearance_card;
#[path = "ui/application_run.rs"]
mod application_run;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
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
#[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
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
#[path = "ui/blueprint_timeline.rs"]
mod blueprint_timeline;
#[path = "ui/blueprint_functions.rs"]
mod blueprint_functions;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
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
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
mod blueprint_property_v4_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod blueprint_shortcut_burst_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/blueprint_sidebar_tests.rs"]
mod blueprint_sidebar_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui/blueprint_tests.rs"]
mod blueprint_tests;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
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
mod effect_logic_preview;
#[path = "ui/effects.rs"]
mod effects;
mod audio_drop;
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
#[path = "ui/particle_workbench.rs"]
mod particle_workbench;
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
#[path = "ui/start_page.rs"]
mod start_page;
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
#[cfg(all(unix, not(target_arch = "wasm32")))]
#[path = "ui/automation_screenshot.rs"]
mod automation_screenshot;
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
    #[cfg(feature = "read-scale-benchmark")]
    read_scale_benchmark: read_scale_benchmark::Driver,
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

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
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
