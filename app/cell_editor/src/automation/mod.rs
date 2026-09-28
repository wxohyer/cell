//! Local automation is a transport into the running Host's sole project session.
//! GUI composition calls `pump` at a safe point; socket threads never operate on Widgets.
#[cfg(all(unix, not(target_arch = "wasm32")))]
mod engine;
pub mod mcp;
#[cfg(all(unix, not(target_arch = "wasm32")))]
mod native;
pub mod protocol;
pub mod schema;
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub use engine::{Automation, CompletedProjectResult, HostContext};
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub use native::{instances, request};
pub use protocol::{
    BridgeError, EditorMode, Envelope, Instance, OperationState, PreviewAction, Reply, Request,
    ViewIntent,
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
