//! UI author views, palette, Inspector and retained preview presentation.

use editor_ui_shared::{
    EditorDescriptor, EditorInspectorContribution, EditorKind, EditorModuleRegistration,
};

pub mod author_preview;
mod author_toolbar;
pub mod document;
pub mod hierarchy;
pub mod hierarchy_intent;
pub mod inspector_schema;
pub use author_preview::{LayoutPreview, PreviewGeneration, PreviewGeometry, PreviewNodeGeometry};
pub mod author_view;
pub use author_view::{UiAuthorAction, UiAuthorInputActions, UiAuthorViews};
mod font_receipt;
pub use font_receipt::UiFontReceipt;

/// Declarative UI Inspector slot; the retained author leaf owns dynamic fields.
pub const INSPECTOR_TEMPLATE: &str = include_str!("../ui/inspector.eui.xml");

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
        css: "",
    }),
};
