//! `eui::prelude` 模块整合了构建界面时最常用的类型，
//! 便于在应用入口通过一次 `use eui::prelude::*;` 引入所需能力。
//!
//! 该模块按照功能分区整理：基础框架与样式、运行时驱动以及控件集合，
//! 既保持结构清晰，也利于阅读和查找。

pub use crate::declarative::{
    BindingProperty, BuildOutput, CommandMap, DeclarativeBuildStage, DeclarativeError,
    DeclarativeImageResource, DeclarativeUi, DeclarativeUiResources, ResolvedStyle, StyleSheet,
    PropertyKind, UiBinding, UiDocument, UiElement, UiValue, WidgetChildPolicy,
    WidgetDescriptor, WidgetFactoryRegistry, WidgetPropertyMeta,
};
pub use crate::font::{
    FontFamily, FontFamilyList, FontManager, FontRequest, FontResolutionStatus, FontRole,
    FontSourceKind, FontStyle, FontWeight, TextLayoutOptions,
};
pub use crate::frame::{
    Frame, FrameBrush, FrameRects, FrameRole, Margin, NineSliceBrush, SdfBrush, SdfGlow, Shadow,
};
pub use crate::motion::{InteractionMotion, MotionCurve, MotionPreset, MotionTheme, TransitionSpec};
pub use crate::renderer::{Renderer, StrokeStyle};
pub use crate::runtime::UiRuntime;
pub use crate::style::{
    FrameTheme, FrameVisuals, Spacing as FrameSpacing, SrgbColor, StyleOverride, Theme,
    ThemeDefinition, ThemeDensity, ThemeMetrics, ThemeMode, ThemePalette, ThemePaletteDefinition,
    ThemeTypography, TypographyToken, color_from_srgb, color_from_srgb_rgba,
};
pub use crate::{
    UiSurfaceDependency, UiSurfaceFallback, UiSurfaceFallbackReason, UiSurfaceOutput,
    UiSurfacePlan, UiSurfacePolicy,
};

pub use crate::widget_api::*;
