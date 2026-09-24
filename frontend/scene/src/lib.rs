//! Scene viewport, Gizmo, tools, Effect frames and runtime presentation.

use editor_ui_shared::{EditorDescriptor, EditorKind};

pub mod scene_effects;
pub mod scene_execution;
pub mod scene_execution_view;
pub mod scene_gizmo;
pub mod scene_interaction;
pub mod scene_preview;
pub mod scene_tools;

pub const DESCRIPTOR: EditorDescriptor = EditorDescriptor {
    kind: EditorKind::Scene,
    title: "Scene Editor",
    summary: "Hierarchy、Component、Prefab 与 Transform",
};
