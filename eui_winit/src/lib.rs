//! Desktop and Web host integration for EUI applications.
//!
//! This crate owns the winit event loop, normalized [`input::InputFrame`]
//! production, surface lifecycle, DPI conversion, IME placement, cursor state,
//! and UI atlas synchronization. Applications never receive raw window input.

mod accessibility;
mod app;
mod clipboard;
pub mod control;
#[cfg(not(target_arch = "wasm32"))]
pub mod devtools_host;
mod frame_admission;
mod host_state;
mod input_trace;
#[cfg(target_os = "macos")]
mod macos_drawable_recovery;
#[cfg(target_os = "macos")]
mod macos_font_fault_title;
#[cfg(target_os = "macos")]
mod macos_scrub_cursor;
#[cfg(target_os = "macos")]
mod macos_titlebar_zoom;
#[cfg(not(target_arch = "wasm32"))]
pub mod native_dialog;
#[cfg(not(target_arch = "wasm32"))]
mod native_file_drop;
mod native_loop;
mod native_menu;
mod platform;
#[cfg(not(target_arch = "wasm32"))]
pub mod perf_trace;
#[cfg(not(target_arch = "wasm32"))]
mod startup_visibility;
mod surface_graph;
mod surface_settling;
mod system_motion;
mod ui_font_preparation;
mod ui_preparation_retry;
#[cfg(target_arch = "wasm32")]
mod web_file_drop;
mod web_host;

pub use app::{
    AuxiliaryWindowRequest, EuiApplication, FrameOutput, HostFrameStats, HostWaker, HostWindowId,
    MultiWindowEuiApplication, NativeMenuGroup, NativeMenuItem, UiGpuFrame, UiSurfaceGpuFrame,
    WindowChromeHitTest, WindowSpec, WindowTitleBarStyle,
};
#[cfg(not(target_arch = "wasm32"))]
pub use app::{HostScreenshotPixels, HostScreenshotRequest, NativeHostWindow};
#[cfg(not(target_arch = "wasm32"))]
pub use devtools_host::{DevToolsConfig, DevToolsTransport};
#[cfg(not(target_arch = "wasm32"))]
pub use native_loop::{run_app, run_multi_window_app};
#[cfg(not(target_arch = "wasm32"))]
pub use perf_trace::{PerfAutoplayEvent, PerfPhase};
pub use platform::{
    AccessibilitySupport, AuxiliaryWindowSupport, MenuPresentation, PlatformCapabilities,
    PlatformKind, TitleBarPresentation,
};
pub use render::core::frame_resources::{
    FrameDemand, FrameResourceBudget, FrameResourceLimits, FrameResourceStats, GpuReadbackSignal,
};
pub use control::UiFrameControl;
pub use system_motion::system_prefers_reduced_motion;
pub use render::{FramePolicy, UiDebugMode, core::device_profile::GpuRequirements};
#[cfg(target_arch = "wasm32")]
pub use web_host::{WebHostHandle, run_app, run_multi_window_app, run_web_app};

#[cfg(all(test, not(target_arch = "wasm32")))]
use app::HostUserEvent;

#[cfg(test)]
#[allow(unused_imports)]
use app::{
    PendingApplicationWork, accessibility_changed, application_waker,
    application_work_requires_frame, deferred_application_work_flow,
    drain_external_image_retirements, route_accessibility_actions,
};
#[cfg(test)]
#[allow(unused_imports)]
use frame_admission::{
    arm_readback_generation, host_has_upload_and_present_slots, host_resource_fairness_retry,
    host_submission_admission, host_submission_backpressure, host_surface_frame_admission,
    host_ui_frame_admission, map_cursor, physical_size_for_css_size, readback_generation_submitted,
    resource_completion_epoch_progress, resource_completion_redraw, window_event_needs_ui_frame,
};
#[cfg(test)]
#[allow(unused_imports)]
use host_state::{
    DeferredSurfaceConfiguration, HostViewportPreparation, OverlayTitleBarAction,
    OverlayTitleBarInteraction, host_viewport_target, surface_resize_requires_configuration,
};
#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(unused_imports)]
use native_loop::{
    completion_control_flow, merge_control_flow, native_frame_control_flow,
    request_redraw_on_resume, retry_occluded_surface,
};
#[cfg(test)]
#[allow(unused_imports)]
use native_menu::{NativeMenuExitEvent, retire_native_menu, with_live_native_menu};
#[cfg(test)]
#[allow(unused_imports)]
use web_host::WebGpuStartup;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod ui_preparation_retry_gpu_tests;

#[cfg(test)]
#[allow(unused_imports)]
use eui::{UiFrame, UiRuntime};
#[cfg(test)]
#[allow(unused_imports)]
use math::Vec2;
#[cfg(test)]
mod application_work_tests;

#[cfg(test)]
mod tests;
