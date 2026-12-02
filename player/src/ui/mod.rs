//! Shared UI running instances and EUI materialization. No authoring/session state.
pub mod prepared_scene;
pub mod resource_proxy;
pub mod runtime_instance;
pub use prepared_scene::{PreparedUiDocument, PreparedUiNode};
pub use runtime_instance::*;

#[cfg(feature = "hosts")]
pub mod host;
#[cfg(feature = "hosts")]
pub mod world_input;
