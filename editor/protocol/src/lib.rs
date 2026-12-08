//! Lightweight, GUI-free protocol primitives shared by `cell_editor`,
//! `cell_editor_host`, and `cell_editor_cli`.
//!
//! This crate owns no GPU/windowing/UI/player/domain-reducer state and compiles
//! identically on Desktop and `wasm32-unknown-unknown`.

pub mod format_registry;
pub mod mcp;
pub mod wire_types;

pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_RESULT_BYTES: usize = 16 * 1024 * 1024;
