//! UI 控件模块：包含基础控件、复合控件、场景以及事件基础设施。
//!
//! 这里的类型主要表达“用户看到了什么、能做什么”；布局容器虽然实现了同一套
//! `Widget` 接口，但仍从 `layout` 模块统一导出，方便调用端组合。
//! 控件保留自身展示与交互状态，场景统一路由输入和浮层；产品级展示模型与工作区组合
//! 位于 `eui_components`，作品事务与持久化由宿主接入 ProjectSession。
// 组合控件在构建期指定一个无捕获的样式函数。保留控件原本的主题解析、
// 状态和失效逻辑，显式 style_mut / 声明式样式仍可接管完整样式。
macro_rules! theme_style_setter {
    ($style:ty $(, $model:ident)?) => {
        /// 在构建控件时设置样式定制函数。先按默认主题初始化，挂载和换肤时
        /// 在当前主题的基础样式上重新应用。动态挂载请用 Theme::apply_to_subtree。
        pub fn set_theme_style(&mut self, customize: fn(&$crate::Theme, &mut $style)) {
            self$(.$model)?.theme_style = Some(customize);
            self$(.$model)?.theme_managed = true;
            self$(.$model)?.declarative_managed = false;
            $crate::Widget::apply_theme(self, &$crate::Theme::default());
        }
    };
}

/// 统一生成 `apply_resolved_style` 与 `set_declarative_style`，按 `same_layout` 区分 Layout 与 Paint 失效。
macro_rules! declarative_style_methods {
    ($style:ty) => {
        fn apply_resolved_style(&mut self, style: $style) {
            if self.style == style {
                return;
            }
            self.layout_dirty |= !self.style.same_layout(&style);
            self.style = style;
            self.dirty = true;
        }
        /// 接纳已解析的声明式样式并记录其所有权，沿样式差异检查更新绘制或布局。
        pub(crate) fn set_declarative_style(&mut self, style: $style) {
            self.theme_managed = false;
            self.declarative_managed = true;
            self.apply_resolved_style(style);
        }
    };
    ($style:ty, owned) => {
        declarative_style_methods!($style);
        /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
        pub(crate) fn declarative_style_owned(&self) -> bool {
            !self.theme_managed && !self.declarative_managed
        }
    };
}

pub mod action;
pub mod alert;
pub mod application_layer_host;
pub mod auto_complete;
pub mod badge;
pub mod breadcrumb;
pub mod button;
pub mod button_group;
pub mod checkbox;
pub mod collapse;
#[cfg(feature = "color-picker")]
pub mod color_picker;
pub mod combo_box;
pub mod context_menu;
pub mod cursor;
#[cfg(feature = "date-picker")]
pub mod date_picker;
#[cfg(feature = "descriptions")]
pub mod descriptions;
pub mod divider;
pub mod drag_drop;
pub mod drawer;
pub mod dropdown;
pub(crate) mod edit_context_menu;
pub mod empty;
pub mod external_image;
pub mod focus;
pub mod form;
pub mod frame_container;
pub(crate) mod gesture;
pub mod icon;
pub mod keyed_rows;
pub mod image;
pub mod input_number;
#[cfg(feature = "inspector")]
pub mod inspector;
#[cfg(feature = "inspector")]
mod inspector_composite;
pub mod kbd;
pub mod key_binding_editor;
pub mod label;
pub mod list;
mod marker;
#[cfg(feature = "math-formula")]
pub mod math_formula;
pub mod menu;
pub mod message;
pub mod modal;
pub mod overlay;
pub mod pagination;
pub mod popconfirm;
pub mod popover;
mod pressable;
pub mod progress_bar;
pub mod radio_button;
pub mod radio_group;
#[cfg(feature = "retainer")]
pub mod retainer;
pub mod rich_text;
pub mod scene;
pub mod scroll_view;
pub mod search_box;
pub mod segmented;
pub mod select;
pub mod slider;
pub mod spinner;
pub mod split_button;
pub mod status_bar;
pub mod surface;
pub mod switch;
pub mod tab;
pub mod tag;
pub mod tag_input;
pub mod text;
pub(crate) mod text_helpers;
pub mod text_input;
#[cfg(feature = "time-picker")]
pub mod time_picker;
pub mod toolbar;
pub mod tooltip;
pub mod tree;
pub mod tree_grid;
pub mod typography;
pub(crate) mod visual;
pub mod widget;
#[cfg(feature = "floating-window")]
pub mod window;

pub use crate::layout::{
    Canvas, CanvasTransform, ContainerStyle, DockItem, DockPanel, DockPanelStyle, DockRegion,
    DockSize, GridPanel, HBox, Panel, PanelStyle, SizeBox, Splitter, SplitterCollapseIconMode,
    SplitterError, SplitterOrientation, SplitterPanel, SplitterPanelConfig, SplitterSize,
    SplitterStyle, UniformGridPanel, VBox, WrapBox,
};
pub use action::{
    UiAction, UiActionKind, UiActionValue, UiCloseReason, UiColorSource, UiDockRegion,
    UiOpenSource, UiPropertyValue, UiSelectionKey,
};
pub use alert::{Alert, AlertKind, AlertStyle};
pub use application_layer_host::ApplicationLayerHost;
pub use auto_complete::{AutoComplete, AutoCompleteOption, AutoCompleteStyle};
pub use badge::{
    Badge, BadgeIndicator, BadgeRibbon, BadgeRibbonPlacement, BadgeRibbonStyle, BadgeSize,
    BadgeStatus, BadgeStyle,
};
pub use breadcrumb::{Breadcrumb, BreadcrumbItem, BreadcrumbStyle};
pub use button::{
    Button, ButtonEvent, ButtonIconPlacement, ButtonKind, ButtonShape, ButtonSize, ButtonStyle,
    ButtonVisual,
};
pub use button_group::{ButtonGroup, ButtonGroupItem, ButtonGroupMode, ButtonGroupStyle};
pub use checkbox::{Checkbox, CheckboxEvent, CheckboxStyle, CheckboxVisual};
pub use collapse::{
    Collapse, CollapseError, CollapseEvent, CollapseIconMode, CollapseItem, CollapseSize,
    CollapseStyle, CollapseTrigger,
};
#[cfg(feature = "color-picker")]
pub use color_picker::{
    ColorFormat, ColorPicker, ColorPickerEvent, ColorPickerMode, ColorPickerPart,
    ColorPickerPlacement, ColorPickerSize, ColorPickerStyle, ColorPickerTrigger, ColorPickerValue,
    ColorPresetGroup, ColorStop,
};
pub use combo_box::{ComboBox, ComboBoxStyle};
pub use context_menu::{
    ContextMenu, ContextMenuEvent, ContextMenuItemsError, ContextMenuStyle, ContextMenuStyleError,
    ContextMenuStylePatch, MenuItem, MenuItemId, MenuItemKind,
};
pub use cursor::CursorIcon;
#[cfg(feature = "date-picker")]
pub use date_picker::{DatePanelMode, DatePicker, DatePickerEvent, DatePickerStyle, DateValue};
#[cfg(feature = "descriptions")]
pub use descriptions::{
    DescriptionItem, DescriptionLayout, DescriptionSize, DescriptionSpan, Descriptions,
    DescriptionsError, DescriptionsStyle,
};
pub use divider::{Divider, DividerOrientation, DividerStyle};
pub use drag_drop::{
    DragEvent, DragSession, DragSessionState, DropZoneVisualState, FileDropZone, FileDropZoneStyle,
};
pub use drawer::{Drawer, DrawerCloseSource, DrawerEvent, DrawerPlacement, DrawerStyle};
pub use dropdown::{
    Dropdown, DropdownEvent, DropdownOpenSource, DropdownPlacement, DropdownStyle, DropdownTrigger,
};
pub use empty::{Empty, EmptyStyle};
pub use external_image::ExternalImage;
pub use focus::{FocusManager, FocusOrigin};
pub use form::{Form, FormItem, FormLayout, FormStyle};
pub use frame_container::{FrameClip, FrameContainer};
pub use icon::{Icon, IconStyle};
pub use image::{
    HorizontalAlignment, Image, ImageAlignment, ImageDrawType, ImageFill, ImageFillDirection,
    ImageFit, ImageNineSlice, ImageSource, ImageStyle, ImageTiling, VerticalAlignment,
};
pub use input_number::{InputNumber, InputNumberEvent, InputNumberStyle};
#[cfg(feature = "inspector")]
pub use inspector::{
    DetailsPanel, Inspector, InspectorCategory, InspectorEvent, InspectorFilter, InspectorProperty,
    InspectorResponse, InspectorStyle, InspectorValue,
};
pub use kbd::{Kbd, KbdStyle};
pub use key_binding_editor::{KeyBindingEditor, KeyBindingEditorStyle};
pub use label::{Label, LabelStyle};
pub use list::{ListItem, ListItemId, ListView, ListViewEvent, ListViewStyle};
pub use marker::ThemedMarker;
#[cfg(feature = "math-formula")]
pub use math_formula::{
    MATH_FORMULA_MAX_FONT_SIZE, MATH_FORMULA_MAX_SEMANTICS_LABEL_BYTES, MATH_FORMULA_MIN_FONT_SIZE,
    MathFormula, MathFormulaAlign, MathFormulaStatus, MathFormulaStyle,
};
pub use menu::{
    Menu, MenuEntry, MenuError, MenuEvent, MenuMode, MenuStyle, NavigationMenuGroup,
    NavigationMenuItem, NavigationSubMenu,
};
pub use message::{
    Message, MessageCloseReason, MessageConfig, MessageEvent, MessageId, MessageItem, MessageKind,
    MessageStyle,
};
pub use modal::{Modal, ModalStyle};
pub use overlay::{
    OverlayDescriptor, OverlayDismissPolicy, OverlayDismissReason, OverlayEntry, OverlayKind,
    OverlayLayer, OverlayManager, OverlayPointerPolicy,
};
pub use pagination::{Pagination, PaginationStyle};
pub use popconfirm::{Popconfirm, PopconfirmStyle};
pub use popover::{Popover, PopoverStyle};
pub use progress_bar::{
    PROGRESS_MAX_COLORS, PROGRESS_MAX_GRADIENT_STOPS, PROGRESS_MAX_STEPS, PROGRESS_MAX_TEXT_BYTES,
    ProgressBar, ProgressBarStyle, ProgressConfig, ProgressConfigError, ProgressGapPlacement,
    ProgressGradientStop, ProgressInfoAlign, ProgressInfoPlacement, ProgressKind, ProgressLinecap,
    ProgressPercentPosition, ProgressSize, ProgressStatus, ProgressSteps, ProgressStroke,
};
pub use radio_button::{RadioButton, RadioButtonEvent, RadioButtonStyle, RadioVisual};
pub use radio_group::{
    RadioButtonVariant, RadioGroup, RadioOption, RadioOptionType, RadioOrientation, RadioSize,
};
#[cfg(feature = "retainer")]
pub use retainer::{RetainerPanel, RetainerUpdateMode};
pub use rich_text::{
    MAX_RICH_TEXT_BLOCKS, MAX_RICH_TEXT_BYTES, RichBlock, RichInline, RichText, RichTextStyle,
    parse_rich_blocks, parse_rich_inlines,
};
pub use scene::{SharedUiMesh, UiEventRecord, UiFrame, UiInput, UiScene};
pub use scroll_view::ScrollView;
pub use search_box::{SearchBox, SearchBoxStyle};
pub use segmented::{
    SegmentId, SegmentItem, SegmentVisual, SegmentVisualSet, SegmentedControl, SegmentedEvent,
    SegmentedOrientation, SegmentedShape, SegmentedSize, SegmentedStyle,
};
pub use select::{Select, SelectEvent, SelectGroup, SelectOption, SelectStyle};
pub use slider::{
    Slider, SliderHandleShape, SliderMark, SliderOrientation, SliderResponse, SliderStyle,
    SliderTooltipVisibility,
};
pub use spinner::{Spinner, SpinnerSize, SpinnerStyle};
pub use split_button::{SplitButton, SplitButtonKind, SplitButtonSize, SplitButtonStyle};
pub use status_bar::{StatusBar, StatusBarEntry, StatusBarSide, StatusBarStyle, StatusBarTone};
pub use surface::{
    BackdropGroupPlan, CornerRadii as SurfaceCornerRadii, DecoratedWidget, EffectClassification,
    EffectStack,
    EffectTier, FrameMigrationRoute, NodeDecorations, SpringParams, SpringValue, StrokeAlign,
    Surface, SurfaceEffect, SurfaceFocusRing, SurfaceInnerGlow, SurfaceInteractionState,
    SurfaceMotionPreset, SurfaceMotionState, SurfaceMotionTargets, SurfaceOuterGlow,
    SurfacePreset, SurfaceShadow, SurfaceStroke, SurfaceStyle, SurfaceThemeBinding, UiEffect,
    WidgetDecorationsExt, classify_effects, classify_legacy_frame, coalesce_backdrop_groups,
    render_decorated_node, render_decorated_surface,
};
pub use switch::{Switch, SwitchEvent, SwitchSize, SwitchStyle};
pub use tab::{
    TabBarAppearance, TabBarVisibility, TabCloseButtonVisibility, TabEvent, TabId, TabPage,
    TabStyle, TabView,
};
pub use tag::{Tag, TagStyle, TagTone};
pub use tag_input::{TagInput, TagInputStyle};
pub use text::{Text, TextStyle};
pub use text_input::{
    TextInput, TextInputCountMode, TextInputEvent, TextInputSize, TextInputStatus, TextInputStyle,
    TextInputVariant,
};
#[cfg(feature = "time-picker")]
pub use time_picker::{
    TimePicker, TimePickerDisabledRules, TimePickerEvent, TimePickerPlacement, TimePickerSize,
    TimePickerStatus, TimePickerStyle, TimePickerVariant, TimeValue,
};
pub use tree::{
    TreeNode, TreeNodeIcon, TreeNodeId, TreeView, TreeViewEvent, TreeViewState, TreeViewStyle,
};
pub use tree_grid::{
    TreeGrid, TreeGridColumn, TreeGridError, TreeGridPaintStats, TreeGridRow,
    TreeGridRowDragHandler, TreeGridRowId, TreeGridSortOrder, TreeGridStyle,
};
pub use typography::{
    Typography, TypographyCopyable, TypographyDecorations, TypographyEditable, TypographyEllipsis,
    TypographyStyle, TypographyTone, TypographyVariant,
};
pub use widget::{
    ActivationFocusPolicy, BoundedSemanticsWidget, CheckedState, ClipboardWidget, FocusPolicy,
    HitTestBehavior, OverlayWidget, SemanticsNode, SemanticsRole, SemanticsTextRun, WidgetExt,
    WidgetPolicy, WidgetSemantics, WidgetState, WidgetSurface, WidgetVisibility,
};
pub use widget::{
    EventContext, EventState, LayoutConstraints, LayoutParticipation, PointerButton,
    PointerCaptureRequest, PointerEvent, PointerEventKind, PointerState, TextEditState, UiCommand,
    UiCommandEvent, UiEvent, UiEventKind, UiEventPhase, UiFocusEvent, UiFocusEventKind, UiImeEvent,
    UiKey, UiKeyEvent, UiTextEvent, UiWheelEvent, Widget, WidgetId, WidgetInvalidation, WidgetRef,
    WidgetUpdate,
};
#[cfg(feature = "floating-window")]
pub use window::{Window, WindowEvent, WindowStyle};

pub use toolbar::{Toolbar, ToolbarItem, ToolbarItemKind, ToolbarStyle};
pub use tooltip::{Tooltip, TooltipPlacement, TooltipStyle, TooltipTrigger};

pub(crate) use label::decimal_places as label_format_precision;
