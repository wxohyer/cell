//! Scene viewport, Gizmo, tools, Effect frames and runtime presentation.

use editor_ui_shared::{
    EditorDescriptor, EditorInspectorContribution, EditorKind, EditorModuleRegistration,
    EditorSidebarContribution,
};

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
pub mod inspector_widgets;
pub mod scene_create_menu;
pub mod scene_display;
pub mod scene_document_view;
pub mod scene_execution;
pub mod scene_execution_view;
pub mod scene_tools;
pub mod scene_ui;
pub use scene_view::scene_camera::resolve_source_main_camera;
pub use scene_view::{
    parametric_gizmo, scene_camera, scene_effects, scene_gizmo, scene_interaction, scene_preview,
};

/// Declarative Scene Inspector contribution mounted into the shared Workbench.
pub const INSPECTOR_TEMPLATE: &str = include_str!("../ui/inspector.eui.xml");
pub const INSPECTOR_STYLES: &str = include_str!("../ui/inspector.eui.css");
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

pub use scene_view::runtime_overrides;
