//! Application-facing composite widgets built from EUI primitives.
//!
//! This crate owns reusable presentation structure and view models. It does
//! not own application services, commands, persistence, platform event loops,
//! or GPU submission.

mod activity_bar;
mod anchor_preset_picker;
pub mod canvas_overscroll;
mod code_view;
mod command_input;
mod command_palette;
mod console_drawer;
mod declarative;
mod edit_toolbar;
mod editor_workspace;
mod floating_tool_panel;
mod image_viewport;
pub mod inspector;
mod inspector_alignment;
mod log_view;
pub mod palette;
pub mod plot;
mod project_browser;
pub mod project_drag;
mod project_explorer;
mod scoped_message;
mod side_bar_host;
mod stat_overlay;
pub(crate) mod support;
mod theme;
mod timeline;
pub mod variable_inspector;
mod view_grid;
mod view_navigation;
mod view_switcher;
mod viewport_tools;
mod viewport_transform_input;
mod virtual_viewport;
mod virtual_widgets;
mod workbench;
mod workbench_bar;

pub use activity_bar::{
    ActivityBadge, ActivityBar, ActivityBarState, ActivityBarStyle, ActivityBarStylePatch,
    ActivityGroup, ActivityIcon, ActivityItem, ActivityTarget,
};
pub use anchor_preset_picker::{AnchorPresetPicker, AnchorPresetPickerWidget};
pub use code_view::{CodeLanguage, CodeView, CodeViewStyle};
pub use command_input::{CommandInput, CommandSuggestion};
pub use command_palette::{
    CommandPalette, CommandPaletteItem, CommandPaletteStyle, fuzzy_match_score,
};
pub use console_drawer::{
    ConsoleDrawer, ConsoleDrawerIds, ConsoleDrawerStyle, ConsoleDrawerStylePatch,
};
pub use declarative::register_declarative_factories;
pub use edit_toolbar::{EditToolbar, edit_toolbar_button, edit_toolbar_button_with_icon_ref};
pub use editor_workspace::{
    EditorWorkspaceShell, EditorWorkspaceShellStyle, EditorWorkspaceShellStylePatch,
    WorkspaceChrome, WorkspacePane,
};
pub use floating_tool_panel::{
    FloatingToolCorner, FloatingToolDirection, FloatingToolPanel, FloatingToolPanelAction,
    FloatingToolPanelState,
};
pub use image_viewport::{
    ImageViewport, ImageViewportAction, ImageViewportGestureAction, ImageViewportSecondaryPolicy,
    ViewportDirection, ViewportGuide, ViewportIntent, ViewportNavigationAction,
};
pub use inspector_alignment::{AlignmentAxis, AlignmentChoice, AlignmentStripWidget};
pub use viewport_transform_input::{
    ViewportTransformAction, ViewportTransformAxis, ViewportTransformKind,
};
pub use log_view::{LogEntry, LogKind, LogView, LogViewStyle, LogViewStylePatch};
pub use palette::{
    PaletteCardGrid, PaletteList, palette_collapse_style, palette_scroll_view, palette_search_input,
};
pub use project_browser::{
    ProjectBrowser, ProjectBrowserAction, ProjectBrowserAssetTemplate, ProjectBrowserDropTarget,
    ProjectBrowserDropTargetError, ProjectBrowserEntryRef, ProjectBrowserLocation,
    ProjectBrowserModelError, ProjectBrowserSource, ProjectBrowserSourceCapabilities,
    ProjectBrowserSourceModel, ProjectBrowserSourceOrigin, ProjectBrowserState,
    ProjectBrowserStyle, ProjectBrowserStylePatch, ProjectBrowserViewMode,
};
pub use project_explorer::{
    ProjectExplorer, ProjectExplorerAction, ProjectExplorerCapabilities,
    ProjectExplorerExternalDropTarget, ProjectExplorerExternalDropTargetError,
    ProjectExplorerImportFile, ProjectExplorerItem, ProjectExplorerItemKind,
    ProjectExplorerItemState, ProjectExplorerModel, ProjectExplorerModelError,
    ProjectExplorerState, ProjectExplorerStyle, ProjectExplorerStylePatch,
};
pub use project_drag as drag;
pub use scoped_message::ScopedMessageHost;
pub use side_bar_host::{
    SideBarHeaderAction, SideBarHost, SideBarHostStyle, SideBarHostStylePatch, SideBarPage,
    SideBarPageInfo, SideBarView, SideBarViewAxis, SideBarViewPlacement,
};
pub use stat_overlay::{
    ActiveStatGroups, StatOverlay, StatOverlayStyle, StatOverlayStylePatch, StatSnapshot,
};
pub use timeline::{Timeline, TimelineKeyframe, TimelineStyle, TimelineTrack};
pub use variable_inspector::{
    VariableInspector, VariableInspectorAction, VariableInspectorChildren,
    VariableInspectorContext, VariableInspectorContextKind, VariableInspectorModelError,
    VariableInspectorPage, VariableInspectorReadError, VariableInspectorRequest,
    VariableInspectorRow, VariableInspectorValue,
};
pub use view_grid::{
    ViewDropDirection, ViewGridRestoreError, ViewGroupState, ViewLayoutState, ViewSplitAxis,
    ViewSplitState, ViewTransferKind, ViewTransferRequest, WorkbenchSplitView,
    WorkbenchSplitViewStyle, WorkbenchView, WorkbenchViewGrid, WorkbenchViewGridState,
    WorkbenchViewGridStyle, WorkbenchViewGridStylePatch,
};
pub use view_navigation::{
    NavigationAxis, ViewNavigation, ViewNavigationAction, ViewNavigationModel,
};
pub use view_switcher::{ViewSwitcher, ViewSwitcherLayer};
pub use viewport_tools::ViewportTools;
pub use virtual_viewport::{VirtualGridViewport, VirtualListViewport, VirtualRowLayout};
pub use virtual_widgets::{VirtualGrid, VirtualItem, VirtualList, VirtualWidgetStyle};
pub use workbench::{
    Workbench, WorkbenchChrome, WorkbenchKeyChord, WorkbenchKeymap, WorkbenchLayoutState,
    WorkbenchPanelPosition, WorkbenchRegion, WorkbenchShortcut, WorkbenchSide,
    WorkbenchSplitterStyle, WorkbenchStyle, WorkbenchStylePatch,
};
pub use workbench_bar::{
    StatusBarAlignment, StatusBarItem, WorkbenchBottomBar, WorkbenchBottomBarStyle,
    WorkbenchTitleBar, WorkbenchTitleBarStyle,
};

pub use plot::{
    Plot, PlotAnnotation, PlotAspect, PlotAxes, PlotError, PlotStatus, PlotStyle,
    PlotTickPlacement, PlotView, PlotViewMode,
};
