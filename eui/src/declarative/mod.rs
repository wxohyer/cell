//! 面向 EUI 的轻量 XML/CSS 描述层。
//!
//! MVP 阶段把行为保留在 Rust：XML 负责控件树和布局，CSS 负责可复用视觉，
//! `bind` 与命令名称则作为元数据交给应用运行时处理。

mod builder;
mod runtime;
mod style_adapter;
pub use style_adapter::{PreparedWidgetStyle, WidgetStyleAdapter};

pub use builder::{
    AuthoringCatalog, AuthoringInputShape, AuthoringLeaf, AuthoringParentLayout,
    AuthoringValidationUpper, BindingProperty, BuildOutput, CommandMap, DeclarativeImageResource,
    LayoutChildTopology, LayoutDiagnostic, LayoutUnit, LayoutValidationReport, PreparedOutputTheme,
    PropertyKind, SlotFieldDescriptor, SlotFieldType, SlotParentKind, UiBinding, UiValue,
    ValidatedLayoutNode, ValidatedSlot, WidgetAuthoringContract, WidgetBindingAdapter,
    WidgetBuildContext, WidgetChildPolicy, WidgetDescriptor, WidgetFactoryRegistry,
    WidgetLayoutCapability, WidgetLayoutDescriptor, WidgetPropertyMeta,
    author_validation_builder_allocation, validate_layout_document,
};
pub use eui_declarative::{
    AuthoringFieldSources, DeclarativeError, ResolvedStyle, SourceElementKey,
    StyleDeclarationShape, StyleMatchWork, StyleParseShape, StyleResolveShape, StyleSheet,
    StyleSheetShape, StyleSource, ThemeTokenResolver, UiElement,
};
pub use runtime::{DeclarativeBuildStage, DeclarativeUi, DeclarativeUiResources};

/// EUI 侧 `UiDocument` 透明封装：解析与加载委托给 `eui_declarative::UiDocument`，
/// 同时保留 `build` / `build_with_theme` / `validate_authoring` 等固有方法。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiDocument {
    pub root: UiElement,
}

impl UiDocument {
    pub fn parse(source: &str) -> Result<Self, DeclarativeError> {
        eui_declarative::UiDocument::parse(source).map(Self::from)
    }

    pub fn parse_with_includes<F>(source: &str, resolver: F) -> Result<Self, DeclarativeError>
    where
        F: FnMut(&str) -> Result<String, String>,
    {
        eui_declarative::UiDocument::parse_with_includes(source, resolver).map(Self::from)
    }

    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self, DeclarativeError> {
        eui_declarative::UiDocument::load(path).map(Self::from)
    }
}

impl From<eui_declarative::UiDocument> for UiDocument {
    fn from(doc: eui_declarative::UiDocument) -> Self {
        Self { root: doc.root }
    }
}

impl From<UiDocument> for eui_declarative::UiDocument {
    fn from(doc: UiDocument) -> Self {
        Self { root: doc.root }
    }
}
