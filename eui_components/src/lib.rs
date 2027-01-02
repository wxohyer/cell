//! Application-facing composite widgets built from EUI primitives.
//!
//! This crate owns reusable presentation structure and view models. It does
//! not own application services, commands, persistence, platform event loops,
//! or GPU submission.
//!
//! # Module Organization
//! - [`shell`]: Workbench and editor chrome (`Workbench`, `EditorWorkspaceShell`,
//!   `ActivityBar`, `SideBarHost`, `WorkbenchViewGrid`, `WorkbenchTitleBar`,
//!   `WorkbenchBottomBar`, `FloatingToolPanel`, `ViewSwitcher`).
//! - [`navigation`]: Command inputs, command palette, edit toolbars, and view navigation.
//! - [`browser`]: Project/asset browsers, drag payloads, and virtualized lists/grids.
//! - [`viewport`]: Image/canvas viewports, overscroll physics, transform inputs, tools, and timeline.
//! - [`inspectors`]: Property/variable inspectors, alignment strips, anchor pickers, and palettes.
//! - [`diagnostics`]: Console drawer, structured log view, code view, and stat overlay.
//! - [`plot`]: 2D/3D plotting subsystem.

// Domain modules
mod browser;
mod declarative;
mod diagnostics;
mod inspectors;
mod navigation;
pub mod plot;
mod scoped_message;
mod shell;
pub(crate) mod support;
mod viewport;

// ---------------------------------------------------------------------------
// Public submodules (preserved at crate root for backwards compatibility)
// ---------------------------------------------------------------------------

pub use browser::project_drag;
pub use browser::project_drag as drag;
pub use inspectors::{inspector, palette, variable_inspector};
pub use viewport::canvas_overscroll;

// ---------------------------------------------------------------------------
// Workbench & editor shell
// ---------------------------------------------------------------------------

pub use shell::activity_bar::{
    ActivityBadge, ActivityBar, ActivityBarState, ActivityBarStyle, ActivityBarStylePatch,
    ActivityGroup, ActivityIcon, ActivityItem, ActivityTarget,
};
pub use shell::editor_workspace::{
    EditorWorkspaceShell, EditorWorkspaceShellStyle, EditorWorkspaceShellStylePatch,
    WorkspaceChrome, WorkspacePane,
};
pub use shell::floating_tool_panel::{
    FloatingToolCorner, FloatingToolDirection, FloatingToolPanel, FloatingToolPanelAction,
    FloatingToolPanelState,
};
pub use shell::side_bar_host::{
    SideBarHeaderAction, SideBarHost, SideBarHostStyle, SideBarHostStylePatch, SideBarPage,
    SideBarPageInfo, SideBarView, SideBarViewAxis, SideBarViewPlacement,
};
pub use shell::view_grid::{
    ViewDropDirection, ViewGridRestoreError, ViewGroupState, ViewLayoutState, ViewSplitAxis,
    ViewSplitState, ViewTransferKind, ViewTransferRequest, WorkbenchSplitView,
    WorkbenchSplitViewStyle, WorkbenchView, WorkbenchViewGrid, WorkbenchViewGridState,
    WorkbenchViewGridStyle, WorkbenchViewGridStylePatch,
};
pub use shell::view_switcher::{ViewSwitcher, ViewSwitcherLayer};
pub use shell::workbench::{
    Workbench, WorkbenchChrome, WorkbenchKeyChord, WorkbenchKeymap, WorkbenchLayoutState,
    WorkbenchPanelPosition, WorkbenchRegion, WorkbenchShortcut, WorkbenchSide,
    WorkbenchSplitterStyle, WorkbenchStyle, WorkbenchStylePatch,
};
pub use shell::workbench_bar::{
    StatusBarAlignment, StatusBarItem, WorkbenchBottomBar, WorkbenchBottomBarStyle,
    WorkbenchTitleBar, WorkbenchTitleBarStyle,
};

// ---------------------------------------------------------------------------
// Navigation, commands & toolbars
// ---------------------------------------------------------------------------

pub use navigation::command_input::{CommandInput, CommandSuggestion};
pub use navigation::command_palette::{
    CommandPalette, CommandPaletteItem, CommandPaletteStyle, fuzzy_match_score,
};
pub use navigation::edit_toolbar::{
    EditToolbar, edit_toolbar_button, edit_toolbar_button_with_icon_ref,
};
pub use navigation::view_navigation::{
    NavigationAxis, ViewNavigation, ViewNavigationAction, ViewNavigationModel,
};

// ---------------------------------------------------------------------------
// Project & asset browsers + virtualized views
// ---------------------------------------------------------------------------

pub use browser::project_browser::{
    ProjectBrowser, ProjectBrowserAction, ProjectBrowserAssetTemplate, ProjectBrowserDropTarget,
    ProjectBrowserDropTargetError, ProjectBrowserEntryRef, ProjectBrowserLocation,
    ProjectBrowserModelError, ProjectBrowserSource, ProjectBrowserSourceCapabilities,
    ProjectBrowserSourceModel, ProjectBrowserSourceOrigin, ProjectBrowserState,
    ProjectBrowserStyle, ProjectBrowserStylePatch, ProjectBrowserViewMode,
};
pub use browser::project_explorer::{
    ProjectExplorer, ProjectExplorerAction, ProjectExplorerCapabilities,
    ProjectExplorerExternalDropTarget, ProjectExplorerExternalDropTargetError,
    ProjectExplorerImportFile, ProjectExplorerItem, ProjectExplorerItemKind,
    ProjectExplorerItemState, ProjectExplorerModel, ProjectExplorerModelError,
    ProjectExplorerState, ProjectExplorerStyle, ProjectExplorerStylePatch,
};
pub use browser::virtual_viewport::{VirtualGridViewport, VirtualListViewport, VirtualRowLayout};
pub use browser::virtual_widgets::{VirtualGrid, VirtualItem, VirtualList, VirtualWidgetStyle};

// ---------------------------------------------------------------------------
// Viewport, tools & timeline
// ---------------------------------------------------------------------------

pub use viewport::image_viewport::{
    ImageViewport, ImageViewportAction, ImageViewportGestureAction, ImageViewportSecondaryPolicy,
    ViewportDirection, ViewportGuide, ViewportIntent, ViewportNavigationAction,
};
pub use viewport::timeline::{Timeline, TimelineKeyframe, TimelineStyle, TimelineTrack};
pub use viewport::viewport_tools::ViewportTools;
pub use viewport::viewport_transform_input::{
    ViewportTransformAction, ViewportTransformAxis, ViewportTransformKind,
};

// ---------------------------------------------------------------------------
// Inspectors, pickers & palettes
// ---------------------------------------------------------------------------

pub use inspectors::anchor_preset_picker::{AnchorPresetPicker, AnchorPresetPickerWidget};
pub use inspectors::inspector_alignment::{AlignmentAxis, AlignmentChoice, AlignmentStripWidget};
pub use inspectors::palette::{
    PaletteCardGrid, PaletteList, palette_collapse_style, palette_scroll_view, palette_search_input,
};
pub use inspectors::variable_inspector::{
    VariableInspector, VariableInspectorAction, VariableInspectorChildren,
    VariableInspectorContext, VariableInspectorContextKind, VariableInspectorModelError,
    VariableInspectorPage, VariableInspectorReadError, VariableInspectorRequest,
    VariableInspectorRow, VariableInspectorValue,
};

// ---------------------------------------------------------------------------
// Diagnostics, console, logs & code view
// ---------------------------------------------------------------------------

pub use diagnostics::code_view::{CodeLanguage, CodeView, CodeViewStyle};
pub use diagnostics::console_drawer::{
    ConsoleDrawer, ConsoleDrawerIds, ConsoleDrawerStyle, ConsoleDrawerStylePatch,
};
pub use diagnostics::log_view::{LogEntry, LogKind, LogView, LogViewStyle, LogViewStylePatch};
pub use diagnostics::stat_overlay::{
    ActiveStatGroups, StatOverlay, StatOverlayStyle, StatOverlayStylePatch, StatSnapshot,
};

// ---------------------------------------------------------------------------
// Plotting
// ---------------------------------------------------------------------------

pub use plot::{
    Plot, PlotAnnotation, PlotAspect, PlotAxes, PlotError, PlotStatus, PlotStyle,
    PlotTickPlacement, PlotView, PlotViewMode,
};

// ---------------------------------------------------------------------------
// Declarative registration & shared messaging host
// ---------------------------------------------------------------------------

pub use declarative::register_declarative_factories;
pub use scoped_message::ScopedMessageHost;
