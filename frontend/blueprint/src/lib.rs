//! 蓝图作者画布、节点库、交互草稿和运行展示。

use editor_ui_shared::{
    EditorDescriptor, EditorInspectorContribution, EditorKind, EditorModuleRegistration,
    EditorSidebarContribution,
};

pub mod author_members;
pub mod blueprint_actions;
pub mod blueprint_availability;
pub mod blueprint_debug;
pub mod blueprint_messages;
pub mod blueprint_paint;
pub mod blueprint_palette;
pub mod blueprint_pan_cache;
pub mod blueprint_pan_gpu;
pub mod blueprint_surface;
pub mod blueprint_theme;
pub mod content_receipt;
pub mod debugger;
pub mod debugger_inspection;
pub mod document;
mod form_projection;
pub mod geometry_receipt;
mod geometry_snapshot;
pub mod graph_canvas_adapter;
pub mod hierarchy;
pub mod input_intent;
pub mod inspector;
pub mod inspector_metadata;
#[cfg(test)]
mod library_type_test_support;
pub mod member_functions;
pub mod member_variables;
mod node_color_preview;
pub mod organization_view;
pub mod pin_effects;
pub mod slot_inspector;
pub mod spatial_index;
pub mod timeline_panel;
pub mod variable_inspection;

/// 声明式蓝图属性槽；节点族字段规则仍归领域层。
pub const INSPECTOR_TEMPLATE: &str = eui_components::inspector_panel_xml!(
    @header
    "blueprint",
    "蓝图属性",
    "blueprint",
    "bp",
    include_str!("../ui/inspector_title.eui.xml"),
    include_str!("../ui/inspector.eui.xml")
);
pub const INSPECTOR_STYLES: &str =
    eui_components::inspector_styles!(include_str!("../ui/inspector.eui.css"));
pub const HIERARCHY_TEMPLATE: &str = include_str!("../ui/hierarchy.eui.xml");
pub const LIBRARY_TEMPLATE: &str = include_str!("../ui/palette.eui.xml");

pub const DESCRIPTOR: EditorDescriptor = EditorDescriptor {
    kind: EditorKind::Blueprint,
    title: "Blueprint Editor",
    summary: "节点、连线、属性与运行图",
};
pub const REGISTRATION: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: DESCRIPTOR,
    accepts: |kind, _| {
        matches!(kind, db::AssetKind::Blueprint)
            || matches!(kind, db::AssetKind::Custom(name) if name=="blueprint_library")
    },
    inspector: Some(EditorInspectorContribution {
        xml: INSPECTOR_TEMPLATE,
        css: INSPECTOR_STYLES,
    }),
    sidebar: Some(EditorSidebarContribution {
        hierarchy: HIERARCHY_TEMPLATE,
        library: Some(LIBRARY_TEMPLATE),
    }),
};

#[cfg(test)]
mod runtime_projection_tests;

#[cfg(test)]
mod test_support;
