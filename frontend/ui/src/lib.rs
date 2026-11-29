//! UI 编辑器前端：作者画布、组件库、层级、属性面板与保留式预览。
//!
//! 本模块将作者文档投影为界面并产生编辑意图；领域规则由 `ui_editor` 提供，
//! 作品状态、命令执行与历史由 Host 接入统一 ProjectSession。
//! 运行实例和物化能力复用 `cell_player`，不在前端另建运行器。

use editor_ui_shared::{
    EditorDescriptor, EditorInspectorContribution, EditorKind, EditorModuleRegistration,
    EditorSidebarContribution,
};

pub mod author_preview;
pub mod document;
pub mod hierarchy;
pub mod hierarchy_intent;
pub mod inspector;
pub mod inspector_schema;
pub use author_preview::{LayoutPreview, PreviewGeneration, PreviewGeometry, PreviewNodeGeometry};
pub mod author_view;
pub use author_view::{
    UiAuthorAction, UiAuthorInputActions, UiAuthorSurface, UiAuthorViews, UiBehaviorEvent,
    UiEventHandlerIntent,
};
mod font_receipt;
pub use font_receipt::UiFontReceipt;
mod property_receipt;
pub use property_receipt::{UiPropertyNodePatch, UiPropertyReceipt};
mod embedded_receipt;
pub use embedded_receipt::{UiEmbeddedContentNodePatch, UiEmbeddedContentReceipt};

/// UI 属性面板的声明式外壳；动态字段行使用独立模板并按稳定键保留控件。
pub const INSPECTOR_TEMPLATE: &str = eui_components::inspector_panel_xml!(
    "ui",
    "UI 属性",
    "ui",
    "ui",
    "请选择控件",
    include_str!("../ui/inspector.eui.xml"),
);
pub const INSPECTOR_STYLES: &str = include_str!("../ui/inspector.eui.css");
pub const HIERARCHY_TEMPLATE: &str = include_str!("../ui/hierarchy.eui.xml");
pub const LIBRARY_TEMPLATE: &str = include_str!("../ui/palette.eui.xml");

pub const DESCRIPTOR: EditorDescriptor = EditorDescriptor {
    kind: EditorKind::Ui,
    title: "UI Editor",
    summary: "层级、布局、属性与绑定",
};
pub const REGISTRATION: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: DESCRIPTOR,
    accepts: |kind, _| matches!(kind, db::AssetKind::Custom(value) if value == "ui"),
    inspector: Some(EditorInspectorContribution {
        xml: INSPECTOR_TEMPLATE,
        css: INSPECTOR_STYLES,
    }),
    sidebar: Some(EditorSidebarContribution {
        hierarchy: HIERARCHY_TEMPLATE,
        library: Some(LIBRARY_TEMPLATE),
    }),
};

pub mod prepared_scene;
pub mod runtime_instance;

pub mod resource_proxy;
