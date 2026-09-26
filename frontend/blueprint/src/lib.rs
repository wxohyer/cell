//! Blueprint author canvas, palette, intent Draft and runtime presentation.

use editor_ui_shared::{
    EditorDescriptor, EditorInspectorContribution, EditorKind, EditorModuleRegistration,
};

pub mod blueprint_actions;
pub mod blueprint_messages;
pub mod blueprint_paint;
pub mod blueprint_palette;
pub mod blueprint_pan_cache;
pub mod blueprint_pan_gpu;
pub mod blueprint_runtime;
pub mod blueprint_surface;
pub mod document;
pub mod hierarchy;
pub mod input_intent;
pub mod inspector_rows;

/// Declarative Blueprint Inspector slot; node-family fields stay domain owned.
pub const INSPECTOR_TEMPLATE: &str = include_str!("../ui/inspector.eui.xml");
pub const INSPECTOR_STYLES: &str = include_str!("../ui/inspector.eui.css");

pub const DESCRIPTOR: EditorDescriptor = EditorDescriptor {
    kind: EditorKind::Blueprint,
    title: "Blueprint Editor",
    summary: "节点、连线、属性与运行图",
};
pub const REGISTRATION: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: DESCRIPTOR,
    accepts: |kind, _| matches!(kind, db::AssetKind::Blueprint),
    inspector: Some(EditorInspectorContribution {
        xml: INSPECTOR_TEMPLATE,
        css: INSPECTOR_STYLES,
    }),
};
