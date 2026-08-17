//! EUI（Editor UI） 框架主入口。
//!
//! 该 crate 为编辑器提供保留模式 UI 的所有基元：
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

/// XML/CSS 声明式 UI 文档、控件构建、绑定与命令元数据。
pub mod declarative;
/// UI mesh diagnostics and DCC export.
pub mod export;
/// 字体资源与字形缓存。
pub mod font;
/// 框架元素（边距、阴影）与视觉容器。
pub mod frame;
/// UI 纹理图集与图片资源管理。
pub mod image;
/// 布局系统与节点测量逻辑。
pub mod layout;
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
/// 各种交互控件与复合组件。
pub mod widgets;

/// 声明式 UI 的常用入口。
pub use declarative::{
    BindingProperty, BuildOutput, CommandMap, DeclarativeBuildStage, DeclarativeError,
    DeclarativeUi, ResolvedStyle, StyleSheet, UiBinding, UiDocument, UiElement, UiValue,
    WidgetFactoryRegistry,
};
pub use export::{UiAtlasPixels, UiGltfExport, UiMeshNode, UiMeshSnapshot};
/// 字体资源相关的核心类型。
pub use font::{FontAtlas, FontId, SharedFontAtlas};
/// 视觉框架的构建块（容器、边距、阴影等）。
pub use frame::{Frame, Margin, Shadow};
/// UI 图片图集相关的类型。
pub use image::{ImageHandle, ImageInfo, SharedImageAtlas, UiTextureAtlas};
/// UI 交互缓动的公共类型。
pub use motion::{InteractionMotion, MotionTheme, TransitionSpec};
/// 渲染器与描边样式。
pub use renderer::{Renderer, StrokeStyle};
/// UI 运行时入口。
pub use runtime::UiRuntime;
/// 样式系统中的常用别名。
pub use style::{
    FrameVisuals, Spacing as FrameSpacing, Style, Theme, ThemeMetrics, ThemeMode, ThemePalette,
};
/// 控件集合的快捷导出，便于直接访问常用 Widget。
pub use widgets::{
    Badge, BadgeIndicator, BadgeRibbon, BadgeRibbonPlacement, BadgeRibbonStyle, BadgeSize,
    BadgeStatus, BadgeStyle, Button, ButtonEvent, ButtonStyle, ButtonVisual, Canvas,
    CanvasTransform, Checkbox, CheckboxEvent, CheckboxStyle, CheckboxVisual, Collapse,
    CollapseError, CollapseEvent, CollapseIconMode, CollapseItem, CollapseSize, CollapseStyle,
    CollapseTrigger, ColorPicker, ColorPickerEvent, ColorPickerPart, ColorPickerStyle, ContextMenu,
    ContextMenuEvent, ContextMenuStyle, CursorIcon, DatePicker, DatePickerEvent, DatePickerStyle,
    DateValue, DetailsPanel, Divider, DividerOrientation, DividerStyle, DockItem, DockPanel,
    DockPanelStyle, DockRegion, DockSize, Dropdown, DropdownEvent, DropdownOpenSource,
    DropdownPlacement, DropdownStyle, DropdownTrigger, FrameContainer, GridPanel, HBox, Icon,
    IconStyle, Image, ImageAlignment, ImageDrawType, ImageFill, ImageFillDirection, ImageFit,
    ImageNineSlice, ImageSource, ImageStyle, ImageTiling, InputNumber, InputNumberEvent,
    InputNumberStyle, Inspector, InspectorCategory, InspectorEvent, InspectorProperty,
    InspectorResponse, InspectorStyle, InspectorValue, Label, LabelStyle, ListItem, ListItemId,
    ListView, ListViewEvent, ListViewStyle, Menu, MenuEntry, MenuError, MenuEvent, MenuItem,
    MenuItemId, MenuMode, MenuStyle, Message, MessageCloseReason, MessageConfig, MessageEvent,
    MessageId, MessageItem, MessageKind, MessageStyle, Modal, ModalEvent, ModalStyle,
    NavigationMenuGroup, NavigationMenuItem, NavigationSubMenu, Panel, PointerState, Popconfirm,
    PopconfirmEvent, PopconfirmStyle, Popover, PopoverEvent, PopoverStyle, ProgressBar,
    ProgressBarStyle, RadioButton, RadioButtonEvent, RadioButtonStyle, RadioVisual, RetainerPanel,
    RetainerUpdateMode, SegmentId, SegmentItem, SegmentVisual, SegmentVisualSet, SegmentedControl,
    SegmentedEvent, SegmentedStyle, Select, SelectEvent, SelectStyle, SizeBox, Slider,
    SliderResponse, SliderStyle, Switch, SwitchEvent, SwitchStyle, TabEvent, TabId, TabPage,
    TabStyle, TabView, Text, TextEditState, TextInput, TextInputEvent, TextInputStyle, TextStyle,
    TimePicker, TimePickerEvent, TimePickerStyle, TimeValue, TreeNode, TreeNodeId, TreeView,
    TreeViewEvent, TreeViewStyle, UiFrame, UiInput, UiScene, UniformGridPanel, VBox, Widget,
    WidgetId, WidgetInteraction, WidgetInvalidation, WidgetRef, Window, WindowEvent, WindowStyle,
    WrapBox,
};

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
