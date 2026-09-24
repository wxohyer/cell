//! Blueprint presentation registration. Canvas and Inspector migration is M3.

use editor_ui_shared::{EditorDescriptor, EditorKind};

pub const DESCRIPTOR: EditorDescriptor = EditorDescriptor {
    kind: EditorKind::Blueprint,
    title: "Blueprint Editor",
    summary: "节点、连线、属性与运行图",
};
