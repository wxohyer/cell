//! GUI-free Cell editor project session assembly, automation engine, and headless host.
//!
//! Both `cell_editor` (Desktop/Web GUI workbench) and `cell_editor_cli` (headless CLI &
//! standard MCP server) share this crate as their single project/session/automation core,
//! ensuring zero parallel authoring or persistence paths while keeping CLI free of GPU,
//! windowing, audio, icon, and GUI frontend dependencies.

pub mod automation;
pub mod builtin_function_libraries;
pub mod debug_breakpoints;
pub mod document_port;
pub mod document_upgrade_compactor;
pub mod function_library_catalog;
pub mod function_package_execution;
pub mod gltf_source;
#[cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-first-authoring"))]
pub mod headless;
pub mod native_file_delivery;
pub mod project_lifecycle_service;
pub mod publication_delivery;
pub mod publication_service;
pub mod resource_exchange_delivery;
pub mod resource_exchange_service;
pub mod run_observation;
pub mod session_api;
#[cfg(feature = "memory-first-authoring")]
pub mod session_recovery_host;

pub use cell_editor_protocol::format_registry;
pub use cell_publish::input as run_input;
