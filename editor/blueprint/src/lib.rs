//! Shared state and interaction rules for Cell's blueprint editor.
//!
//! Rendering stays in the application layer. This crate owns canvas transforms,
//! node templates, graph editing and type-safe connections so desktop and Web
//! front-ends can share exactly the same editor behaviour.

pub mod author_commands;
mod fragment;
pub mod inspector_schema;
mod model;
mod project_adapter;
mod semantics;

pub use author_commands::BlueprintEditKind;
pub use fragment::copy_blueprint_fragment;
pub use model::{
    BlueprintConnection, BlueprintEditor, BlueprintNode, BlueprintNodeId, BlueprintPinId,
    CanvasView, CompileError, CompiledBlueprint, ConnectionError, NodeCategory, NodeId,
    NodeProperty, NodeTemplate, PinDefinition, PinDirection, PinType, PrintStringColor,
    PrintStringProperty, RunState,
};
pub use project_adapter::BlueprintProjectAdapter;
pub use semantics::{
    BlueprintEditSession, BlueprintNodeDefinition, BlueprintNodeRegistry, BlueprintPortDefinition,
    BlueprintSemanticAdapter, NodeIntent,
};
