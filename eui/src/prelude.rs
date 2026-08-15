//! `eui::prelude` 模块整合了构建界面时最常用的类型，
//! 便于在应用入口通过一次 `use eui::prelude::*;` 引入所需能力。
//!
//! 该模块按照功能分区整理：基础框架与样式、运行时驱动以及控件集合，
//! 既保持结构清晰，也利于阅读和查找。

pub use crate::declarative::{
    BindingProperty, BuildOutput, CommandMap, DeclarativeBuildStage, DeclarativeError,
    DeclarativeUi, ResolvedStyle, StyleSheet, UiBinding, UiDocument, UiElement, UiValue,
    WidgetFactoryRegistry,
};
pub use crate::frame::{Frame, Margin, Shadow};
pub use crate::motion::{InteractionMotion, MotionTheme, TransitionSpec};
pub use crate::renderer::{Renderer, StrokeStyle};
pub use crate::runtime::UiRuntime;
pub use crate::style::{
    FrameVisuals, Spacing as FrameSpacing, Style, Theme, ThemeMetrics, ThemeMode, ThemePalette,
};

pub use crate::widgets::{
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
