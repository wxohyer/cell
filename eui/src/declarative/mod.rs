//! 面向 EUI 的轻量 XML/CSS 描述层。
//!
//! MVP 阶段把行为保留在 Rust：XML 负责控件树和布局，CSS 负责可复用视觉，
//! `bind` 与命令名称则作为元数据交给应用运行时处理。

mod authoring_fields;
pub use authoring_fields::AuthoringFieldSources;
mod builder;
mod document;
mod runtime;
mod style_adapter;
mod style_sheet;
pub use style_adapter::{PreparedWidgetStyle, WidgetStyleAdapter};

pub use builder::{
    AuthoringCatalog, AuthoringInputShape, AuthoringLeaf, AuthoringParentLayout,
    AuthoringValidationUpper, BindingProperty, BuildOutput, CommandMap, DeclarativeImageResource,
    LayoutChildTopology, LayoutDiagnostic, LayoutUnit, LayoutValidationReport, PreparedOutputTheme,
    SlotFieldDescriptor, SlotFieldType, SlotParentKind, UiBinding, UiValue, ValidatedLayoutNode,
    ValidatedSlot, WidgetAuthoringContract, WidgetBindingAdapter, WidgetBuildContext,
    WidgetChildPolicy, WidgetDescriptor, WidgetFactoryRegistry, WidgetLayoutCapability,
    WidgetLayoutDescriptor, author_validation_builder_allocation, validate_layout_document,
};
pub use document::{DeclarativeError, SourceElementKey, UiDocument, UiElement};
pub use runtime::{DeclarativeBuildStage, DeclarativeUi, DeclarativeUiResources};
pub use style_sheet::{
    ResolvedStyle, StyleDeclarationShape, StyleMatchWork, StyleParseShape, StyleResolveShape,
    StyleSheet, StyleSheetShape, StyleSource,
};
