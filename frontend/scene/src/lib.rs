//! Scene presentation registration. Viewport, tools and Inspector migration is M3.

use editor_ui_shared::{EditorDescriptor, EditorKind};

pub const DESCRIPTOR: EditorDescriptor = EditorDescriptor {
    kind: EditorKind::Scene,
    title: "Scene Editor",
    summary: "Hierarchy、Component、Prefab 与 Transform",
};
