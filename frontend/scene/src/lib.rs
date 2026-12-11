//! Scene 作者前端：视口、工具栏、层级与组件属性；共享三维预览和 Player 运行能力。

use editor_ui_shared::{
    EditorDescriptor, EditorInspectorContribution, EditorKind, EditorModuleRegistration,
    EditorSidebarContribution,
};

pub mod editor_controller;
pub mod effect_binding_dialog;
pub mod effect_binding_view;
pub mod hierarchy;
pub mod hierarchy_intent;
pub mod inspector;
pub mod inspector_audio;
pub mod inspector_camera_controller;
pub mod inspector_components;
pub mod inspector_material;
pub mod inspector_parameters;
pub mod inspector_parametric;
pub mod inspector_transform;
pub mod inspector_ui_surface;
pub mod inspector_widgets;
pub mod scene_create_menu;
pub mod scene_display;
pub mod scene_document_view;
pub mod scene_tools;
pub mod scene_ui;
pub mod selection;
pub use scene_view::{
    parametric_gizmo, scene_gizmo, scene_interaction, scene_preview, scene_transform,
};

#[cfg(test)]
#[path = "scene_execution/tests.rs"]
mod scene_execution_tests;

/// 挂载到共用 Workbench 的声明式 Scene 属性面板。
pub const INSPECTOR_TEMPLATE: &str = eui_components::inspector_panel_xml!(
    "scene",
    "场景属性",
    "scene",
    "ce-scene",
    "请选择场景对象",
    include_str!("../ui/inspector.eui.xml"),
);
pub const INSPECTOR_STYLES: &str =
    eui_components::inspector_styles!(include_str!("../ui/inspector.eui.css"));
pub const HIERARCHY_TEMPLATE: &str = include_str!("../ui/hierarchy.eui.xml");

pub const DESCRIPTOR: EditorDescriptor = EditorDescriptor {
    kind: EditorKind::Scene,
    title: "Scene Editor",
    summary: "Hierarchy、Component、Prefab 与 Transform",
};
pub const REGISTRATION: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: DESCRIPTOR,
    accepts: |kind, _| matches!(kind, db::AssetKind::Scene),
    inspector: Some(EditorInspectorContribution {
        xml: INSPECTOR_TEMPLATE,
        css: INSPECTOR_STYLES,
    }),
    sidebar: Some(EditorSidebarContribution {
        hierarchy: HIERARCHY_TEMPLATE,
        library: None,
    }),
};

