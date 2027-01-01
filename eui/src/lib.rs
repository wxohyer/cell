//! EUI 通用、平台无关的保留式 UI 库主入口。
//!
//! 为应用和编辑器提供控件、布局、输入路由、样式与 CPU 绘制基元。
//! 窗口生命周期、GPU 呈现和作品会话由宿主或上层应用拥有。
//!
//! 主要模块：
//! - `font` 模块负责字体图集与字形缓存；
//! - `frame` 模块定义框架、阴影等视觉装饰；
//! - `layout` 模块实现布局算法；
//! - `prelude` 模块整理常用导出，简化调用端引用；
//! - `renderer` 模块与渲染后端对接；
//! - `runtime` 模块驱动 UI 场景与输入事件；
//! - `style` 模块维护样式主题；
//! - `widgets` 模块提供丰富的控件集合。
//!
//! 为便于业务方快速上手，可直接 `use eui::prelude::*;` 引入常用类型。

/// 平台剪贴板事务与编辑完成租约。
pub mod clipboard;
/// 通用、平台无关的 Agent / 调试 DevTools JSON-RPC 2.0 协议处理器。
pub mod devtools;
pub mod semantics;
pub use clipboard::{
    ClipboardClient, ClipboardClientResult, ClipboardCompletion, ClipboardEdit, ClipboardFailure,
    ClipboardIntent, ClipboardOperation, ClipboardRejection, ClipboardReport, ClipboardRequest,
    ClipboardRequestId, ClipboardSessionId, ClipboardSnapshot, ClipboardStatus, ClipboardTarget,
};
pub use semantics::{
    BoundedSemanticsNode, BoundedSemanticsSnapshot, GuardedSemanticsAction, SemanticsAction,
    SemanticsActionKind, SemanticsActionRequest, SemanticsBudget, SemanticsDispatchStatus,
    SemanticsDispatchTicket, SemanticsLimits, SemanticsQuery, SemanticsQueueError,
    SemanticsRejection, SemanticsSelectOption, SemanticsSnapshotError, virtual_semantics_id,
};

/// XML/CSS 声明式 UI 文档、控件构建、绑定与命令元数据。
pub mod declarative;
/// UI 网格诊断与 DCC 导出。
pub mod export;
/// 字体资源与字形缓存。
pub use eui_font as font;
#[cfg(test)]
mod font_tests;
/// 供原生 UI 显示的有界 LaTeX 数学公式。
#[cfg(feature = "math-formula")]
pub mod formula;
#[cfg(feature = "math-formula")]
pub use formula::{
    FormulaDiagnostic, FormulaDiagnosticCode, FormulaLimits, MathStyle, validate_formula_source,
};
/// 框架元素（边距、阴影）与视觉容器。
pub mod frame;
pub mod icon_resources;
/// UI 纹理图集与图片资源管理。
pub mod image;
/// 对已有输入分发的有界观察，默认禁用。
pub mod input_diagnostics;
pub use cell_icons::{IconKey, IconRef, IconSize};
pub use icon_resources::{
    IconPaintStamp, IconRequestCollector, IconResourceContext, IconResourceStats,
    SharedIconRegistry, SharedIconResources,
};
/// 向组合 UI 控件提供设备无关的焦点遍历。
pub use input::UiFocusNavigation;
mod geometry;
mod texture_state;
pub use texture_state::TextureVersion;
/// 布局系统与节点测量逻辑。
pub mod layout;
/// 通用国际化文案注册表与区域格式化元数据。
pub mod locale;
pub use locale::{UiLocale, UiLocaleRegistry, UiTextDirection, UiTextKey, current_locale, with_locale};
/// 控件交互状态使用的统一缓动参数和进度通道。
pub mod motion;
/// 预导出模块，聚合常用类型。
pub mod prelude;
/// UI 网格、纹理与绘制命令的封装。
pub mod renderer;
/// UI 场景运行时，负责输入、调度与脏标记刷新。
pub mod runtime;
/// 样式与外观描述，包括间距、颜色与主题。
pub mod style;
mod surface;
mod widget_api;
/// 各种交互控件与复合组件。
pub mod widgets;
pub use widgets::gesture::{
    GestureConfig, LongPressTracker, current_gesture_config, with_gesture_config,
};
pub use widgets::drag_drop::{
    DragEvent, DragSession, DragSessionState, DropZoneVisualState, FileDropZone, FileDropZoneStyle,
};
pub use widgets::button_group::{ButtonGroup, ButtonGroupItem, ButtonGroupMode, ButtonGroupStyle};
pub use widgets::combo_box::{ComboBox, ComboBoxStyle};
pub use widgets::kbd::{Kbd, KbdStyle};
pub use widgets::key_binding_editor::{KeyBindingEditor, KeyBindingEditorStyle};
pub use widgets::keyed_rows::{KeyedRow, KeyedRowPanel};
pub use widgets::pagination::{Pagination, PaginationStyle};
pub use widgets::search_box::{SearchBox, SearchBoxStyle};
pub use widgets::split_button::{SplitButton, SplitButtonKind, SplitButtonSize, SplitButtonStyle};
pub use widgets::status_bar::{StatusBar, StatusBarEntry, StatusBarSide, StatusBarStyle, StatusBarTone};
pub use widgets::tag_input::{TagInput, TagInputStyle};
pub use widgets::toolbar::{Toolbar, ToolbarItem, ToolbarItemKind, ToolbarStyle};

pub use cell_graphics::paint_image::ExternalImageId;
pub use cell_graphics::post_process::{
    UiLiquifyBrush, UiLiquifyBulgeBrush, UiLiquifyEffect, UiPostProcessEffect, UiPostProcessStack,
};
/// 声明式 UI 的常用入口。
pub use declarative::{
    AuthoringLeaf, BindingProperty, BuildOutput, CommandMap, DeclarativeBuildStage,
    DeclarativeError, DeclarativeImageResource, DeclarativeUi, DeclarativeUiResources,
    LayoutChildTopology, LayoutDiagnostic, LayoutUnit, LayoutValidationReport, PreparedOutputTheme,
    ResolvedStyle, SlotFieldDescriptor, SlotFieldType, SlotParentKind, SourceElementKey,
    StyleSheet, UiBinding, UiDocument, UiElement, UiValue, ValidatedLayoutNode, ValidatedSlot,
    PropertyKind, WidgetAuthoringContract, WidgetBindingAdapter, WidgetBuildContext,
    WidgetChildPolicy, WidgetDescriptor, WidgetFactoryRegistry, WidgetLayoutCapability,
    WidgetLayoutDescriptor, WidgetPropertyMeta,
    validate_layout_document,
};
pub use export::{
    UiAtlasPixels, UiGltfExport, UiMeshNode, UiMeshSnapshot, UiVisualDiff, compare_png_files,
    compare_rgba_images, load_rgba_png, save_rgba_png,
};
/// 字体资源相关的核心类型。
pub use font::{
    BackendCacheStats, FontAtlas, FontAtlasLimits, FontDatabase, FontFamily,
    FontFamilyCatalogEntry, FontFamilyList,
    FontId, FontLoadError, FontManager, FontRegistrationReport, FontRequest, FontResolution,
    FontResolutionStatus, FontRole, FontSourceKind, FontStyle, FontWeight, SharedFontAtlas,
    TextLayoutOptions, author_validation_empty_font_allocation,
};
/// 视觉框架的构建块（容器、边距、阴影等）。
pub use frame::{
    BackdropEffect, BlurEffect, Frame, FrameBrush, FrameRects, FrameRole, InnerShadow, Margin,
    NineSliceBrush, NoiseEffect, NoiseMode, SdfBrush, SdfGlow, Shadow, SurfaceEffects,
    TextureEffect, TextureKind,
};
/// UI 图片图集相关的类型。
pub use image::{
    ImageHandle, ImageInfo, NineSlice, SharedImageAtlas, TextureDirtyRegion, UiTextureAtlas,
};
/// [`UiRuntime`] 消费的标准平台无关输入帧与修饰键快照。
pub use input::{UiInputFrame, UiInputKey, UiKeypadKey, UiModifiers, is_macos_host};
/// UI 交互缓动的公共类型。
pub use animation::{SpringSpec, SpringState};
pub use motion::{
    EXPRESSIVE_OVERLAY_SPRING, EXPRESSIVE_SELECTION_SPRING, InteractionMotion, MotionCurve,
    MotionPreset, MotionTheme, OverlayMotion, SelectionMotion, SelectionPositionMotion,
    TransitionSpec,
};
/// 渲染器与描边样式。
pub use renderer::{Renderer, StaleMeshError, StrokeStyle};
/// UI 运行时入口。
pub use runtime::UiRuntime;
/// 样式系统中的常用别名。
pub use style::{
    FrameTheme, FrameVisuals, ShadowLevel, Spacing as FrameSpacing, SrgbColor, StyleOverride,
    Theme,
    ThemeDefinition, ThemeDensity, ThemeMetrics, ThemeMode, ThemePalette, ThemePaletteDefinition,
    ThemeTypography, ThemeValidationError, TypographyToken, color_from_srgb, color_from_srgb_rgba,
    contrast_ratio,
};
pub use surface::{
    UiSurfaceDependency, UiSurfaceFallback, UiSurfaceFallbackReason, UiSurfaceOutput,
    UiSurfacePlan, UiSurfacePolicy,
};
/// 控件集合的快捷导出，便于直接访问常用 Widget。
pub use widget_api::*;

#[cfg(test)]
mod tests {
    use math::{Color32, Vec2};

    use super::*;

    #[test]
    fn scene_produces_mesh_geometry() {
        let mut root = Panel::new();
        root.push(Text::new("Status: Ready", TextStyle::default()));
        root.push(Button::new("Launch"));

        let mut scene = UiScene::new(root);
        let mesh = scene.render(Vec2::new(320.0, 240.0));
        assert!(!mesh.vertices.is_empty());
    }

    #[test]
    fn public_api_exposes_button_visual_for_theme_construction() {
        let visual = ButtonVisual::new(
            Color32::from_rgb(240, 240, 240),
            Color32::from_rgb(30, 30, 30),
            Some(Color32::from_rgb(180, 180, 180)),
        );
        let style = ButtonStyle {
            normal: visual,
            ..ButtonStyle::default()
        };
        assert_eq!(style.normal.background, visual.background);
    }
}
