//! Shared state and interaction rules for Cell's blueprint editor.
//!
//! Rendering stays in the application layer. This crate owns canvas transforms,
//! node templates, graph editing and type-safe connections so desktop and Web
//! front-ends can share exactly the same editor behaviour.

mod model;

pub use model::{
    BlueprintConnection, BlueprintEditor, BlueprintNode, CanvasView, CompileError,
    CompiledBlueprint, ConnectionError, NodeCategory, NodeId, NodeProperty, NodeTemplate,
    PinDefinition, PinDirection, PinType, PrintStringColor, PrintStringProperty, RunState,
};
