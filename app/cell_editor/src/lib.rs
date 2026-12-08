//! Unified Cell editor composition root with one project session and Explorer.

#[cfg(feature = "allocation-observation")]
#[global_allocator]
static OBSERVED_ALLOCATOR: cell_perf::allocation::ObservedAllocator<std::alloc::System> =
    cell_perf::allocation::ObservedAllocator::new(std::alloc::System);

use asset_preview::asset_thumbnail;
use blueprint_editor_frontend::blueprint_actions;
use blueprint_editor_frontend::blueprint_messages;
#[cfg(test)]
use blueprint_editor_frontend::blueprint_paint;
use blueprint_editor_frontend::blueprint_palette;
use blueprint_editor_frontend::blueprint_surface;
#[cfg(feature = "allocation-diagnostics")]
mod allocation_diagnostics;
pub mod application_run;
mod application_run_authorization_retry;
mod application_run_control;
mod application_run_surface;
mod application_runtime_host;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod application_runtime_rollback_tests;
mod audio_device;
mod audio_preview;
pub mod author_run_service;
pub mod authoring_diagnostics;
pub use cell_editor_host::automation;
mod blueprint_navigation_view;
pub(crate) use cell_editor_host::builtin_function_libraries;
mod command;
mod debug_breakpoints;
pub use cell_editor_host::document_upgrade_compactor;
mod editor_documents;
mod editor_input;
mod editor_registry;
#[cfg(all(any(test, feature = "three-d-acceptance"), not(target_arch = "wasm32")))]
pub mod effect_acceptance;
mod format_registry;
pub mod frozen_function_input;
mod frozen_library_types;
pub mod frozen_resource_input;
pub mod frozen_scene_input;
pub mod frozen_sync_input;
pub(crate) use cell_editor_host::function_library_catalog;
pub use cell_editor_host::function_package_execution;
mod function_package_picker;
#[cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]
pub use cell_editor_host::headless;
#[cfg(all(unix, not(target_arch = "wasm32"), feature = "headless-runtime"))]
pub mod headless_runtime;
mod library_diagnostics;
pub mod material_draft_input;
pub(crate) use cell_editor_host::native_file_delivery;
mod output_service;
mod player_function_helper;
mod player_input;
pub use cell_editor_host::project_lifecycle_service;
pub use cell_editor_host::publication_delivery;
pub use cell_editor_host::publication_service;
#[cfg(feature = "read-scale-benchmark")]
pub mod read_scale_benchmark;
#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
pub mod recipe_render_cli;
#[cfg(feature = "pathtrace")]
pub mod recipe_render_exr;
#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
pub mod recipe_render_job_cli;
#[cfg(feature = "pathtrace")]
pub mod recipe_render_png;
pub mod render_recipe_input;
pub use cell_editor_host::resource_exchange_delivery;
pub use cell_editor_host::resource_exchange_service;
pub mod run_compile;
pub mod run_input;
pub use cell_editor_host::run_observation;
mod run_output;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod run_release;
mod runtime_camera_input;
pub mod runtime_options;
mod runtime_scene_host;
mod runtime_scene_surface;
pub mod runtime_ui_host;
pub use cell_editor_host::session_api;
#[cfg(feature = "memory-authoring-test")]
pub(crate) use cell_editor_host::session_recovery_host;
mod spatial_author_document;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod test_session;
mod titlebar_toolbar;
#[cfg(feature = "pathtrace")]
pub mod trace_recipe_input;
mod ui_editor_document;
mod ui_test_layer;
use scene_editor_frontend::effect_binding_dialog;
mod effect_file_picker;
pub(crate) use cell_editor_host::gltf_source;
use editor_ui_shared::hierarchy_tree as hierarchy_views;
#[cfg(all(feature = "image-browser-acceptance", not(target_arch = "wasm32")))]
pub mod image_browser_acceptance;
use asset_preview::image_decode;
mod image_file_picker;
#[cfg(test)]
use asset_preview::image_preview;
#[cfg(test)]
use asset_preview::image_view_state;
#[cfg(test)]
use asset_preview::model_preview;
#[cfg(feature = "audio-demo")]
pub mod audio_demo;
mod global_preferences;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod model_preview_fixtures;
mod preview_project_port;
mod project_controller;
#[cfg(target_arch = "wasm32")]
mod project_import_picker;
#[cfg(not(target_arch = "wasm32"))]
mod project_picker;
mod resource_package_picker;
#[cfg(feature = "scene-demo")]
mod scene_demo;
#[cfg(test)]
use scene_editor_frontend::scene_effects;
mod scene_file_picker;
use scene_editor_frontend::scene_gizmo;
use scene_editor_frontend::scene_interaction;
#[cfg(test)]
use scene_editor_frontend::scene_preview;
use scene_editor_frontend::scene_tools;
mod scene_ui;
#[cfg(all(any(test, feature = "three-d-acceptance"), not(target_arch = "wasm32")))]
pub mod three_d_acceptance;
mod thumbnail_activity;
mod ui;
use ui_editor_frontend as ui_author_view;
#[cfg(target_arch = "wasm32")]
mod web_resource_file_dialog;

use eui_winit::{PlatformCapabilities, WindowSpec, run_app};
pub use ui::CellEditor;

pub fn run() -> anyhow::Result<()> {
    let options = runtime_options::RuntimeOptions::platform().map_err(anyhow::Error::msg)?;
    run_with_runtime_options(options)
}
/// Freeze runtime policy once for this process/page, before opening any Project.
pub fn run_with_runtime_options(options: runtime_options::RuntimeOptions) -> anyhow::Result<()> {
    options.freeze().map_err(anyhow::Error::msg)?;
    let platform = PlatformCapabilities::current();
    let mut spec = WindowSpec::new(ui::APPLICATION_NAME, (1440, 900)).with_min_size(900, 620);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (rgba, width, height) = cell_icons::app::window_icon_rgba()?;
        spec = spec.with_icon_rgba(rgba, width, height)?;
    }
    if platform.supports_title_bar_overlay() {
        spec = spec.with_title_bar_overlay();
    }
    run_app::<CellEditor>(spec)
}

#[cfg(target_arch = "wasm32")]
#[cfg_attr(not(test), wasm_bindgen::prelude::wasm_bindgen(start))]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    console_error_panic_hook::set_once();
    #[cfg(feature = "read-scale-benchmark")]
    if read_scale_benchmark::start_web_command_only()? {
        return Ok(());
    }
    run().map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod effect_performance_tests;

#[cfg(all(test, target_arch = "wasm32", feature = "pathtrace"))]
mod web_pipeline_lifecycle_tests;

#[cfg(all(test, target_arch = "wasm32"))]
mod sync_reuse_cost_web_tests;
