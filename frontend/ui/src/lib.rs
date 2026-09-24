//! UI presentation registration. Canvas, palette and Inspector migration is M3.

use editor_ui_shared::{EditorDescriptor, EditorKind};

pub const DESCRIPTOR: EditorDescriptor = EditorDescriptor {
    kind: EditorKind::Ui,
    title: "UI Editor",
    summary: "层级、布局、属性与绑定",
};
