//! EUI 控件与布局容器的统一公开重导出。
//!
//! crate 根和 prelude 都使用本模块，避免分别维护两份公开控件列表而发生漂移。

pub use crate::layout::{
    Align, AnchorAxis, AnchorPanel, AnchorSlot, Insets, ItemLayout, LayoutError, LayoutLength,
    LayoutSize, LayoutSupport, LinearDistribution, LinearSlot, MeasureInput, OverlayPanel,
    OverlaySlot, SizeLimits, Visibility,
};

pub use crate::widgets::{
    ActivationFocusPolicy, Alert, AlertKind, AlertStyle, ApplicationLayerHost, AutoComplete,
    AutoCompleteOption,
    AutoCompleteStyle, Badge, BadgeIndicator, BadgeRibbon, BadgeRibbonPlacement, BadgeRibbonStyle,
    BadgeSize, BadgeStatus, BadgeStyle, Breadcrumb, BreadcrumbItem, BreadcrumbStyle, Button,
    ButtonEvent, ButtonIconPlacement, ButtonKind, ButtonShape, ButtonSize, ButtonStyle,
    ButtonVisual, Canvas, CanvasTransform, Checkbox, CheckboxEvent, CheckboxStyle, CheckboxVisual,
    CheckedState, Collapse, CollapseError, CollapseEvent, CollapseIconMode, CollapseItem,
    CollapseSize, CollapseStyle, CollapseTrigger, ContextMenu, ContextMenuEvent,
    ContextMenuItemsError, ContextMenuStyle, ContextMenuStyleError, ContextMenuStylePatch,
    CursorIcon, Divider, DividerOrientation, DividerStyle, DockItem, DockPanel, DockPanelStyle,
    DockRegion, DockSize, Drawer, DrawerCloseSource, DrawerEvent, DrawerPlacement, DrawerStyle,
    Dropdown, DropdownEvent, DropdownOpenSource, DropdownPlacement, DropdownStyle, DropdownTrigger,
    Empty, EmptyStyle, EventContext, EventState, ExternalImage, FocusManager, FocusOrigin, FocusPolicy,
    Form, FormItem, FormLayout, FormStyle, FrameClip,
    FrameContainer, GridPanel, HBox, HitTestBehavior, Icon, IconStyle, Image, ImageAlignment,
    ImageDrawType, ImageFill, ImageFillDirection, ImageFit, ImageNineSlice, ImageSource,
    ImageStyle, ImageTiling, InputNumber, InputNumberEvent, InputNumberStyle, Label, LabelStyle,
    LayoutConstraints, LayoutParticipation, ListItem, ListItemId, ListView, ListViewEvent,
    ListViewStyle, Menu, MenuEntry, MenuError, MenuEvent, MenuItem, MenuItemId, MenuItemKind,
    MenuMode, MenuStyle, Message, MessageCloseReason, MessageConfig, MessageEvent, MessageId,
    MessageItem, MessageKind, MessageStyle, Modal, ModalStyle, NavigationMenuGroup,
    NavigationMenuItem, NavigationSubMenu, OverlayDescriptor, OverlayDismissPolicy,
    OverlayDismissReason, OverlayEntry, OverlayKind, OverlayLayer, OverlayManager,
    OverlayPointerPolicy, PROGRESS_MAX_COLORS, PROGRESS_MAX_GRADIENT_STOPS, PROGRESS_MAX_STEPS,
    PROGRESS_MAX_TEXT_BYTES, Panel, PointerButton, PointerCaptureRequest, PointerEvent,
    PointerEventKind, PointerState, Popconfirm, PopconfirmStyle, Popover, PopoverStyle,
    ProgressBar, ProgressBarStyle, ProgressConfig, ProgressConfigError, ProgressGapPlacement,
    ProgressGradientStop, ProgressInfoAlign, ProgressInfoPlacement, ProgressKind, ProgressLinecap,
    ProgressPercentPosition, ProgressSize, ProgressStatus, ProgressSteps, ProgressStroke,
    RadioButton, RadioButtonEvent, RadioButtonStyle, RadioButtonVariant, RadioGroup, RadioOption,
    RadioOptionType, RadioOrientation, RadioSize, RadioVisual, RichBlock, RichInline, RichText,
    RichTextStyle, SegmentId, SegmentItem,
    SegmentVisual, SegmentVisualSet, SegmentedControl, SegmentedEvent, SegmentedOrientation,
    SegmentedShape, SegmentedSize, SegmentedStyle, Select, SelectEvent, SelectGroup, SelectOption,
    SelectStyle, SemanticsNode, SemanticsRole, SemanticsTextRun, SharedUiMesh, SizeBox, Slider, SliderHandleShape,
    SliderMark, SliderOrientation, SliderResponse, SliderStyle, SliderTooltipVisibility, Splitter,
    SplitterCollapseIconMode, SplitterError, SplitterOrientation, SplitterPanel,
    SplitterPanelConfig, SplitterSize, SplitterStyle, Spinner, SpinnerSize, SpinnerStyle, SpringParams, SpringValue, StrokeAlign, Surface,
    SurfaceCornerRadii, SurfaceEffect, SurfaceFocusRing, SurfaceInnerGlow,
    SurfaceInteractionState, SurfaceMotionPreset, SurfaceMotionState, SurfaceMotionTargets,
    BackdropGroupPlan, DecoratedWidget, EffectClassification, EffectStack, EffectTier,
    NodeDecorations, SurfaceOuterGlow, SurfaceShadow, SurfaceStroke, SurfaceStyle, Switch,
    UiEffect, WidgetDecorationsExt, classify_effects, coalesce_backdrop_groups,
    render_decorated_node, render_decorated_surface,
    SwitchEvent, SwitchSize, SwitchStyle, TabBarVisibility, TabEvent, TabId, TabPage, TabStyle,
    TabView, Tag, TagStyle, TagTone, Text, TextEditState, TextInput,
    TextInputCountMode, TextInputEvent, TextInputSize, TextInputStatus, TextInputStyle,
    TextInputVariant, TextStyle, ThemedMarker, Tooltip, TooltipPlacement, TooltipStyle,
    TooltipTrigger, TreeNode, TreeNodeIcon, TreeNodeId, TreeView, TreeViewEvent, TreeViewState,
    TreeViewStyle, Typography, TypographyCopyable, TypographyDecorations, TypographyEditable,
    TypographyEllipsis, TypographyStyle, TypographyTone, TypographyVariant, UiAction, UiActionKind,
    UiActionValue, UiCommand, UiCommandEvent, UiDockRegion, UiEvent, UiEventKind, UiEventPhase,
    UiFocusEvent, UiFocusEventKind, UiFrame, UiImeEvent, UiInput, UiKey, UiKeyEvent, UiScene,
    UiSelectionKey, UiTextEvent, UiWheelEvent, UniformGridPanel, VBox, Widget, WidgetExt, WidgetId,
    WidgetInvalidation, WidgetPolicy, WidgetRef, WidgetSemantics, WidgetState, WidgetSurface,
    WidgetUpdate, WidgetVisibility, WrapBox,
};
pub use crate::widgets::{BoundedSemanticsWidget, ClipboardWidget, OverlayWidget};
pub use crate::widgets::{
    TreeGrid, TreeGridColumn, TreeGridError, TreeGridPaintStats, TreeGridRow,
    TreeGridRowDragHandler, TreeGridRowId, TreeGridSortOrder, TreeGridStyle,
};

#[cfg(feature = "math-formula")]
pub use crate::formula::MathStyle;
#[cfg(feature = "math-formula")]
pub use crate::widgets::math_formula::{
    MATH_FORMULA_MAX_FONT_SIZE, MATH_FORMULA_MAX_SEMANTICS_LABEL_BYTES, MATH_FORMULA_MIN_FONT_SIZE,
    MathFormula, MathFormulaAlign, MathFormulaStatus, MathFormulaStyle,
};

#[cfg(feature = "border-beam")]
#[allow(deprecated)]
pub use crate::widgets::border_beam::{
    BORDER_BEAM_MAX_COUNT, BORDER_BEAM_MAX_GRADIENT_STOPS, BorderBeam, BorderBeamColor,
    BorderBeamConfig, BorderBeamConfigError, BorderBeamGradientStop,
};

#[cfg(feature = "color-picker")]
pub use crate::widgets::color_picker::{
    ColorFormat, ColorPicker, ColorPickerEvent, ColorPickerMode, ColorPickerPart,
    ColorPickerPlacement, ColorPickerSize, ColorPickerStyle, ColorPickerTrigger, ColorPickerValue,
    ColorPresetGroup, ColorStop,
};

#[cfg(feature = "date-picker")]
pub use crate::widgets::date_picker::{
    DatePanelMode, DatePicker, DatePickerEvent, DatePickerStyle, DateValue,
};

#[cfg(feature = "time-picker")]
pub use crate::widgets::time_picker::{
    TimePicker, TimePickerDisabledRules, TimePickerEvent, TimePickerPlacement, TimePickerSize,
    TimePickerStatus, TimePickerStyle, TimePickerVariant, TimeValue,
};

#[cfg(feature = "inspector")]
pub use crate::widgets::inspector::{
    DetailsPanel, Inspector, InspectorCategory, InspectorEvent, InspectorFilter, InspectorProperty,
    InspectorResponse, InspectorStyle, InspectorValue,
};

#[cfg(feature = "floating-window")]
pub use crate::widgets::window::{Window, WindowEvent, WindowStyle};

#[cfg(feature = "retainer")]
pub use crate::widgets::retainer::{RetainerPanel, RetainerUpdateMode};

#[cfg(feature = "descriptions")]
pub use crate::widgets::descriptions::{
    DescriptionItem, DescriptionLayout, DescriptionSize, DescriptionSpan, Descriptions,
    DescriptionsError, DescriptionsStyle,
};
