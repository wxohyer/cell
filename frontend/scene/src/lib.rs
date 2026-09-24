//! Scene viewport, Gizmo, tools, Effect frames and runtime presentation.

use editor_ui_shared::{EditorDescriptor, EditorKind};

pub mod scene_execution;
pub mod scene_execution_view;
pub mod scene_tools;
pub use scene_view::{scene_effects, scene_gizmo, scene_interaction, scene_preview};

pub const DESCRIPTOR: EditorDescriptor = EditorDescriptor {
    kind: EditorKind::Scene,
    title: "Scene Editor",
    summary: "Hierarchy、Component、Prefab 与 Transform",
};
