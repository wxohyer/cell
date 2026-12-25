//! Local automation is a transport into the running Host's sole project session.
//! GUI composition calls `pump` at a safe point; socket threads never operate on Widgets.
pub mod agent_authoring;
pub mod agent_discovery;
pub mod agent_protocol;
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub mod authorization;
pub mod breakpoint_protocol;
pub use breakpoint_protocol::BreakpointIntent;
pub mod debug_output;
pub mod debug_protocol;
pub mod debug_schema;
pub mod diagnostics;
pub mod editor_ui_protocol;
#[cfg(all(unix, not(target_arch = "wasm32")))]
mod engine;
pub mod headless_preview;
pub mod import_protocol;
pub use debug_protocol::{DebugIntent, DebugLease, DebugSource, DebugTaskRef};
pub mod lifecycle_protocol;
pub mod mcp;
pub mod model_preview_protocol;
pub use lifecycle_protocol::ProjectIntent;
pub use model_preview_protocol::ModelPreviewAction;
#[cfg(all(unix, not(target_arch = "wasm32")))]
mod native;
pub mod protocol;
pub mod read_contract;
pub mod runtime_protocol;
pub mod runtime_schema;
pub use runtime_protocol::{
    RuntimeAccess, RuntimeInstanceRef, RuntimeIntent, RuntimeObjectRef, RuntimeOwnerRef,
    RuntimePointerButton, RuntimeUiAction, RuntimeUiScalar,
};
pub mod schema;
pub mod screenshot_protocol;
pub use screenshot_protocol::{ScreenshotRegion, ScreenshotRequest};
pub mod transport;
pub mod write_context;
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub use engine::{
    AdmissionGate, Automation, CompletedProjectOutcome, CompletedProjectResult, HostAdmission,
    HostContext, OperationClass,
};
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub use native::{NativeClient, instances, request, select_session, sessions};
pub use protocol::{
    BridgeError, EditorMode, Envelope, HostKind, Instance, OperationState, PreviewAction, Reply,
    Request, ViewIntent,
};
#[cfg(not(all(unix, not(target_arch = "wasm32"))))]
pub fn instances() -> Result<Vec<Instance>, BridgeError> {
    Err(BridgeError::unsupported(
        "native Unix transport is unavailable on this platform",
    ))
}
#[cfg(not(all(unix, not(target_arch = "wasm32"))))]
pub fn request(_: &Instance, _: Request) -> Reply {
    Err(BridgeError::unsupported(
        "native Unix transport is unavailable on this platform",
    ))
}
