//! UI author views, palette, Inspector and retained preview presentation.

use editor_ui_shared::{
    EditorDescriptor, EditorInspectorContribution, EditorKind, EditorModuleRegistration,
    EditorSidebarContribution,
};

pub mod author_preview;
pub mod document;
pub mod hierarchy;
pub mod hierarchy_intent;
pub mod inspector_rows;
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

/// Declarative UI Inspector shell and retained keyed field-row templates.
pub const INSPECTOR_TEMPLATE: &str = include_str!("../ui/inspector.eui.xml");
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
