mod chrome;
mod dragging;
mod layout;
mod shortcuts;
mod types;
mod widget;

pub use shortcuts::{WorkbenchKeyChord, WorkbenchKeymap, WorkbenchShortcut};
pub use types::{
    WorkbenchChrome, WorkbenchLayoutState, WorkbenchPanelPosition, WorkbenchRegion, WorkbenchSide,
    WorkbenchSplitterStyle, WorkbenchStyle, WorkbenchStylePatch,
};

use eui::font::MeasurementStamp;
use eui::{
    CursorIcon, UiAction, UiActionKind, UiActionValue, UiDockRegion, Widget, WidgetId, WidgetRef,
};
use math::{Rect, Vec2};
use uuid::Uuid;
use web_time::{Duration, Instant};

use crate::SideBarPage;
use crate::activity_bar::ActivityTarget;
use crate::workbench_bar::{
    WorkbenchBarEdge, WorkbenchBottomBar, WorkbenchBottomBarStyle, WorkbenchTitleBar,
    WorkbenchTitleBarControl, WorkbenchTitleBarStyle,
};
use crate::{
    ActivityBar, ActivityIcon, ActivityItem, SideBarHost, SideBarViewAxis, SideBarViewPlacement,
};
use types::{
    SideBarPageDrag, SideBarPageDragCandidate, SideBarPageDragOutcome, SideBarPageDropMode,
    SideBarPageDropTarget, SideBarSlot, SplitterDrag, SplitterKind, WorkbenchGeometry,
    WorkbenchSplitter, horizontal_splitter, rect_contains, rect_xywh, vertical_splitter, zero_at,
    zero_rect,
};

/// A reusable, business-neutral application workbench inspired by VS Code's layout model.
///
/// The workbench owns only spatial state and Widget slots. Applications own view registration,
/// commands, persistence, editor documents, terminal sessions, and every other domain service.
pub struct Workbench {
    id: WidgetId,
    bounds: Rect,
    style: WorkbenchStyle,
    style_patch: WorkbenchStylePatch,
    chrome: WorkbenchChrome,
    layout_state: WorkbenchLayoutState,
    activity_bar: Option<WidgetRef>,
    // Last synchronized activity choice, not an authority over independent panel tabs.
    activity_selection: Option<(Option<String>, ActivityTarget, bool)>,
    primary_side_bar: WidgetRef,
    editor: WidgetRef,
    secondary_side_bar: WidgetRef,
    panel: WidgetRef,
    title_bar: WorkbenchTitleBar,
    bottom_bar: WorkbenchBottomBar,
    overlay: Option<WidgetRef>,
    modal: Option<WidgetRef>,
    exclusive_body: Option<WidgetRef>,
    /// Temporary author-area projection; never changes the saved layout state.
    editor_maximized: bool,
    /// Transient runtime attachment; never part of the persisted Dock layout.
    exclusive_auxiliary_region: Option<WorkbenchRegion>,
    exclusive_primary_sidebar: bool,
    geometry: WorkbenchGeometry,
    arranged_font: Option<MeasurementStamp>,
    splitters: Vec<WorkbenchSplitter>,
    hovered_splitter: Option<SplitterKind>,
    splitter_hover_started: Option<(SplitterKind, Instant)>,
    splitter_hover_highlighted: Option<SplitterKind>,
    splitter_hover_delay: Duration,
    last_splitter_click: Option<(SplitterKind, Instant)>,
    keymap: WorkbenchKeymap,
    splitter_pointer: Option<Vec2>,
    dragging_splitter: Option<SplitterDrag>,
    side_bar_drag_candidate: Option<SideBarPageDragCandidate>,
    side_bar_drag: Option<SideBarPageDrag>,
    side_bar_drop_target: Option<SideBarPageDropTarget>,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

/// A clean parent can contain a child that changed its intrinsic geometry.
fn region_needs_layout(widget: &dyn Widget) -> bool {
    if widget.invalidation().needs_layout() {
        return true;
    }
    let mut needs_layout = false;
    widget.visit_children(&mut |child| needs_layout |= region_needs_layout(child));
    needs_layout
}

pub(super) fn arrange_region(widget: &mut dyn Widget, next: Rect, previous: Option<Rect>) {
    if previous != Some(next) || region_needs_layout(widget) {
        widget.layout(next.min, next.size());
    }
}

impl Workbench {
    pub(crate) fn validate_declarative_patch(
        &self,
        patch: &WorkbenchStylePatch,
        theme: &eui::Theme,
    ) -> Result<(), String> {
        let mut style = if self.theme_managed {
            WorkbenchStyle::from_theme(theme)
        } else {
            self.style
        };
        style.apply_patch(&self.style_patch);
        style.apply_patch(patch);
        for (name, min, max) in [
            ("primary", style.primary_min_size, style.primary_max_size),
            (
                "secondary",
                style.secondary_min_size,
                style.secondary_max_size,
            ),
            ("panel", style.panel_min_size, style.panel_max_size),
        ] {
            if !min.is_finite() || !max.is_finite() || min > max {
                return Err(format!(
                    "{name} min-size must be finite and at most max-size"
                ));
            }
        }
        Ok(())
    }

    fn apply_resolved_style(&mut self, style: WorkbenchStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }

    pub(crate) fn declarative_patch_state(&self) -> (WorkbenchStylePatch, bool) {
        (self.style_patch, !self.theme_managed)
    }

    pub fn new(
        mut primary_side_bar: WidgetRef,
        editor: WidgetRef,
        mut secondary_side_bar: WidgetRef,
        mut panel: WidgetRef,
    ) -> Self {
        if let Some(host) = primary_side_bar.as_any_mut().downcast_mut::<SideBarHost>() {
            host.set_tab_bar_visibility(eui::TabBarVisibility::Hidden);
            host.set_view_axis(SideBarViewAxis::Vertical);
        }
        if let Some(host) = secondary_side_bar
            .as_any_mut()
            .downcast_mut::<SideBarHost>()
        {
            host.set_tab_bar_visibility(eui::TabBarVisibility::Visible);
            host.set_view_axis(SideBarViewAxis::Vertical);
            host.set_header_controls(true, true);
        }
        if let Some(host) = panel.as_any_mut().downcast_mut::<SideBarHost>() {
            host.set_tab_bar_visibility(eui::TabBarVisibility::Visible);
            host.set_view_axis(SideBarViewAxis::Horizontal);
        }
        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            style: WorkbenchStyle::default(),
            style_patch: WorkbenchStylePatch::default(),
            chrome: WorkbenchChrome::default(),
            layout_state: WorkbenchLayoutState::default(),
            activity_bar: None,
            activity_selection: None,
            primary_side_bar,
            editor,
            secondary_side_bar,
            panel,
            title_bar: WorkbenchTitleBar::new(),
            bottom_bar: WorkbenchBottomBar::new(),
            overlay: None,
            modal: None,
            exclusive_body: None,
            editor_maximized: false,
            exclusive_auxiliary_region: None,
            exclusive_primary_sidebar: false,
            geometry: WorkbenchGeometry::default(),
            arranged_font: None,
            splitters: Vec::new(),
            hovered_splitter: None,
            splitter_hover_started: None,
            splitter_hover_highlighted: None,
            splitter_hover_delay: Duration::from_millis(250),
            last_splitter_click: None,
            keymap: WorkbenchKeymap::default(),
            splitter_pointer: None,
            dragging_splitter: None,
            side_bar_drag_candidate: None,
            side_bar_drag: None,
            side_bar_drop_target: None,
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn with_style(mut self, style: WorkbenchStyle) -> Self {
        self.style = style;
        self.style_patch = WorkbenchStylePatch::default();
        self.theme_managed = false;
        self.normalize_layout_state();
        self
    }

    pub fn with_chrome(mut self, chrome: WorkbenchChrome) -> Self {
        self.chrome = chrome;
        self
    }

    /// Temporarily owns all space below the title bar without replacing editor state.
    /// Covered widgets remain discoverable through visit_all_children for authoritative updates.
    /// Only the title, runtime body and explicitly opted-in auxiliary region stay active.
    pub fn set_exclusive_body(&mut self, body: Option<WidgetRef>) -> Option<WidgetRef> {
        self.clear_competing_drag_interactions();
        self.cancel_side_bar_view_interactions();
        self.side_bar_drag_candidate = None;
        self.side_bar_drag = None;
        self.side_bar_drop_target = None;
        self.splitters.clear();
        if let Some(activity) = self
            .activity_bar
            .as_mut()
            .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
        {
            activity.cancel_drag();
        }
        if body.is_none() {
            self.exclusive_auxiliary_region = None;
            self.exclusive_primary_sidebar = false;
        }
        self.dirty = true;
        self.layout_dirty = true;
        std::mem::replace(&mut self.exclusive_body, body)
    }

    /// Opt one existing auxiliary region into an exclusive runtime. The caller
    /// selects its intended view; covered editor regions stay outside the active tree.
    /// Use the ordinary structural UiScene mutation path, since traversal changes.
    pub fn set_exclusive_auxiliary_region(&mut self, region: Option<WorkbenchRegion>) -> bool {
        if region.is_some_and(|region| {
            !matches!(
                region,
                WorkbenchRegion::PrimarySideBar
                    | WorkbenchRegion::SecondarySideBar
                    | WorkbenchRegion::Panel
            )
        }) {
            return false;
        }
        if self.exclusive_auxiliary_region == region {
            return false;
        }
        self.clear_competing_drag_interactions();
        self.cancel_side_bar_view_interactions();
        self.exclusive_auxiliary_region = region;
        self.dirty = true;
        self.layout_dirty = true;
        true
    }
    pub fn exclusive_auxiliary_region(&self) -> Option<WorkbenchRegion> {
        self.exclusive_auxiliary_region
    }

    /// Keep the primary navigation tree mounted alongside a switchable tool.
    /// This is transient and is reset when the exclusive body is removed.
    pub fn set_exclusive_primary_sidebar(&mut self, show: bool) {
        if self.exclusive_primary_sidebar != show {
            self.exclusive_primary_sidebar = show;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn exclusive_region_visible(&self, region: WorkbenchRegion) -> bool {
        self.visible_exclusive_regions()
            .any(|visible| visible == region)
    }

    fn visible_exclusive_regions(&self) -> impl Iterator<Item = WorkbenchRegion> + use<> {
        let primary = WorkbenchRegion::PrimarySideBar;
        let pinned = self.exclusive_primary_sidebar.then_some(primary);
        let tool = self
            .exclusive_auxiliary_region
            .filter(|region| Some(*region) != pinned);
        let state = &self.layout_state;
        [pinned, tool]
            .map(|region| {
                region.filter(|region| match region {
                    WorkbenchRegion::PrimarySideBar => state.primary_side_bar_visible,
                    WorkbenchRegion::SecondarySideBar => state.secondary_side_bar_visible,
                    WorkbenchRegion::Panel => state.panel_visible,
                    _ => false,
                })
            })
            .into_iter()
            .flatten()
    }

    fn exclusive_auxiliary_widget(&self, region: WorkbenchRegion) -> Option<&dyn Widget> {
        match region {
            WorkbenchRegion::PrimarySideBar => Some(self.primary_side_bar.as_ref()),
            WorkbenchRegion::SecondarySideBar => Some(self.secondary_side_bar.as_ref()),
            WorkbenchRegion::Panel => Some(self.panel.as_ref()),
            _ => None,
        }
    }
    fn exclusive_auxiliary_widget_mut(&mut self, region: WorkbenchRegion) -> Option<&mut dyn Widget> {
        match region {
            WorkbenchRegion::PrimarySideBar => Some(self.primary_side_bar.as_mut()),
            WorkbenchRegion::SecondarySideBar => Some(self.secondary_side_bar.as_mut()),
            WorkbenchRegion::Panel => Some(self.panel.as_mut()),
            _ => None,
        }
    }

    fn arrange_exclusive_content(&mut self, content: Rect) -> Rect {
        let mut remaining = content;
        for region in self.visible_exclusive_regions() {
            remaining = self.arrange_exclusive_region(remaining, region);
        }
        self.geometry.editor = remaining;
        remaining
    }

    fn arrange_exclusive_region(&mut self, content: Rect, region: WorkbenchRegion) -> Rect {
        let (position, requested) = match region {
            WorkbenchRegion::Panel => (
                self.layout_state.panel_position,
                self.layout_state
                    .panel_size
                    .clamp(self.style.panel_min_size, self.style.panel_max_size),
            ),
            WorkbenchRegion::PrimarySideBar => (
                match self.layout_state.primary_side {
                    WorkbenchSide::Left => WorkbenchPanelPosition::Left,
                    WorkbenchSide::Right => WorkbenchPanelPosition::Right,
                },
                self.layout_state
                    .primary_side_bar_size
                    .clamp(self.style.primary_min_size, self.style.primary_max_size),
            ),
            WorkbenchRegion::SecondarySideBar => (
                match self.layout_state.primary_side.opposite() {
                    WorkbenchSide::Left => WorkbenchPanelPosition::Left,
                    WorkbenchSide::Right => WorkbenchPanelPosition::Right,
                },
                self.layout_state
                    .secondary_side_bar_size
                    .clamp(self.style.secondary_min_size, self.style.secondary_max_size),
            ),
            _ => return content,
        };
        let vertical = position == WorkbenchPanelPosition::Bottom;
        let available = if vertical {
            content.height()
        } else {
            content.width()
        };
        let runtime_min = if vertical {
            self.style.editor_min_height
        } else {
            self.style.editor_min_width
        };
        let size = requested.min((available - runtime_min - self.style.splitter_size).max(0.));
        let gap = if size > 0. {
            self.style.splitter_size.min((available - size).max(0.))
        } else {
            0.
        };
        let (runtime, auxiliary) = match position {
            WorkbenchPanelPosition::Bottom => (
                Rect::from_min_max(
                    content.min,
                    Vec2::new(content.max.x, content.max.y - size - gap),
                ),
                rect_xywh(content.min.x, content.max.y - size, content.width(), size),
            ),
            WorkbenchPanelPosition::Left => (
                Rect::from_min_max(
                    Vec2::new(content.min.x + size + gap, content.min.y),
                    content.max,
                ),
                rect_xywh(content.min.x, content.min.y, size, content.height()),
            ),
            WorkbenchPanelPosition::Right => (
                Rect::from_min_max(
                    content.min,
                    Vec2::new(content.max.x - size - gap, content.max.y),
                ),
                rect_xywh(content.max.x - size, content.min.y, size, content.height()),
            ),
        };
        match region {
            WorkbenchRegion::PrimarySideBar => self.geometry.primary_side_bar = auxiliary,
            WorkbenchRegion::SecondarySideBar => self.geometry.secondary_side_bar = auxiliary,
            WorkbenchRegion::Panel => self.geometry.panel = auxiliary,
            _ => return content,
        }
        if let Some(widget) = self.exclusive_auxiliary_widget_mut(region) {
            widget.layout(auxiliary.min, auxiliary.size());
        }
        runtime
    }

    pub fn keymap(&self) -> &WorkbenchKeymap {
        &self.keymap
    }

    pub fn set_keymap(&mut self, keymap: WorkbenchKeymap) {
        self.keymap = keymap;
    }

    pub fn splitter_hover_delay(&self) -> Duration {
        self.splitter_hover_delay
    }

    pub fn set_splitter_hover_delay(&mut self, delay: Duration) {
        self.splitter_hover_delay = delay;
        if delay.is_zero() {
            if let Some(kind) = self.hovered_splitter {
                self.splitter_hover_highlighted = Some(kind);
                self.splitter_hover_started = None;
                self.dirty = true;
            }
        }
    }

    /// Dispatches a platform-neutral key chord through the active workbench keymap.
    pub fn handle_key_chord(&mut self, chord: WorkbenchKeyChord) -> eui::WidgetUpdate {
        let Some(shortcut) = self.keymap.match_chord(chord) else {
            return eui::WidgetUpdate::default();
        };
        self.handle_shortcut(shortcut)
    }

    /// Executes a logical workbench shortcut, returning the resulting layout/action update.
    pub fn handle_shortcut(&mut self, shortcut: WorkbenchShortcut) -> eui::WidgetUpdate {
        let mut output = eui::WidgetUpdate::default();
        match shortcut {
            WorkbenchShortcut::TogglePrimarySideBar => {
                self.toggle_primary_side_bar();
                output.layout_requested = true;
                output.actions.push(
                    UiAction::new(self.id, UiActionKind::ViewChanged).with_value(
                        UiActionValue::Text(format!(
                            "primary-side-bar:{}",
                            self.layout_state.primary_side_bar_visible
                        )),
                    ),
                );
            }
            WorkbenchShortcut::TogglePanel => {
                self.toggle_panel();
                output.layout_requested = true;
                output.actions.push(
                    UiAction::new(self.id, UiActionKind::ViewChanged).with_value(
                        UiActionValue::Text(format!(
                            "panel:{}",
                            self.layout_state.panel_visible
                        )),
                    ),
                );
            }
            WorkbenchShortcut::ToggleSecondarySideBar => {
                self.toggle_secondary_side_bar();
                output.layout_requested = true;
                output.actions.push(
                    UiAction::new(self.id, UiActionKind::ViewChanged).with_value(
                        UiActionValue::Text(format!(
                            "secondary-side-bar:{}",
                            self.layout_state.secondary_side_bar_visible
                        )),
                    ),
                );
            }
            WorkbenchShortcut::Escape => {
                if self.handle_escape_cascade() {
                    output.layout_requested = true;
                }
            }
        }
        output
    }

    /// Escape cascade matching VS Code: cancel drag -> cancel splitter resize -> restore maximized.
    pub(super) fn handle_escape_cascade(&mut self) -> bool {
        if self.overlay.is_some() || self.modal.is_some() {
            return false;
        }
        if self.cancel_side_bar_drag() {
            return true;
        }
        if self.dragging_splitter.is_some() {
            self.cancel_splitter();
            return true;
        }
        if self.editor_maximized {
            self.set_editor_maximized(false);
            return true;
        }
        if self.layout_state.panel_maximized {
            self.layout_state.panel_maximized = false;
            self.layout_dirty = true;
            self.dirty = true;
            return true;
        }
        if self.layout_state.secondary_side_bar_maximized {
            self.layout_state.secondary_side_bar_maximized = false;
            self.layout_dirty = true;
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn has_exclusive_body(&self) -> bool {
        self.exclusive_body.is_some()
    }

    pub fn editor_maximized(&self) -> bool {
        self.editor_maximized
    }

    pub fn set_editor_maximized(&mut self, maximized: bool) {
        if self.editor_maximized != maximized {
            self.editor_maximized = maximized;
            if maximized && self.layout_state.secondary_side_bar_maximized {
                self.layout_state.secondary_side_bar_maximized = false;
                self.sync_hosts_from_layout();
            }
            self.cancel_splitter();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_activity_bar(&mut self, activity_bar: Option<WidgetRef>) {
        self.activity_bar = activity_bar;
        self.arranged_font = None;
        self.sync_activity_from_layout();
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_title_action(&mut self, action: Option<WidgetRef>) {
        self.title_bar.set_trailing(action);
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_command_center(&mut self, command_center: Option<WidgetRef>) {
        self.title_bar.set_center(command_center);
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_title_bar_menu(&mut self, menu: Option<WidgetRef>) {
        self.title_bar.set_leading(menu);
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn title_bar_menu(&self) -> Option<&dyn Widget> {
        self.title_bar.leading()
    }

    pub fn title_bar(&self) -> &WorkbenchTitleBar {
        &self.title_bar
    }

    pub fn set_title_bar(&mut self, title_bar: WorkbenchTitleBar) {
        self.title_bar = title_bar;
        self.arranged_font = None;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn title_bar_mut(&mut self) -> &mut WorkbenchTitleBar {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.title_bar
    }

    pub fn bottom_bar(&self) -> &WorkbenchBottomBar {
        &self.bottom_bar
    }

    pub fn set_bottom_bar(&mut self, bottom_bar: WorkbenchBottomBar) {
        self.bottom_bar = bottom_bar;
        self.arranged_font = None;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn bottom_bar_mut(&mut self) -> &mut WorkbenchBottomBar {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.bottom_bar
    }

    pub fn set_overlay(&mut self, overlay: Option<WidgetRef>) {
        self.overlay = overlay;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_modal(&mut self, modal: Option<WidgetRef>) {
        self.modal = modal;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn chrome(&self) -> &WorkbenchChrome {
        &self.chrome
    }

    /// Status text occupies a fixed footer slot; changing it only repaints.
    pub fn set_status_left(&mut self, text: impl Into<String>) -> bool {
        let text = text.into();
        if self.chrome.status_left == text {
            return false;
        }
        self.chrome.status_left = text;
        self.sync_status_bar_presentation();
        self.dirty = true;
        true
    }

    pub fn chrome_mut(&mut self) -> &mut WorkbenchChrome {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.chrome
    }

    pub fn style(&self) -> &WorkbenchStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut WorkbenchStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// Applies explicit fields without freezing the remaining Theme-managed style.
    pub fn apply_style_patch(&mut self, patch: WorkbenchStylePatch) {
        self.style_patch.merge(patch);
        let mut style = self.style;
        style.apply_patch(&patch);
        self.apply_resolved_style(style);
        self.normalize_layout_state();
    }

    pub fn style_patch(&self) -> &WorkbenchStylePatch {
        &self.style_patch
    }

    pub fn layout_state(&self) -> &WorkbenchLayoutState {
        &self.layout_state
    }

    /// A captured splitter still displays a preview size that Escape can revert.
    pub fn is_resizing(&self) -> bool {
        self.dragging_splitter.is_some()
    }

    pub fn snapshot(&self) -> WorkbenchLayoutState {
        self.layout_state.clone()
    }

    pub fn restore(&mut self, state: &WorkbenchLayoutState) {
        self.cancel_splitter();
        self.layout_state = state.clone();
        self.normalize_layout_state();
        self.sync_hosts_from_layout();
        self.sync_activity_from_layout();
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn reset_layout(&mut self) {
        self.restore(&WorkbenchLayoutState::default());
    }

    pub fn set_primary_side(&mut self, side: WorkbenchSide) {
        if self.layout_state.primary_side != side {
            self.cancel_splitter();
            self.layout_state.primary_side = side;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_panel_position(&mut self, position: WorkbenchPanelPosition) {
        if self.layout_state.panel_position != position {
            self.cancel_splitter();
            self.layout_state.panel_position = position;
            self.sync_hosts_from_layout();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_region_visible(&mut self, region: WorkbenchRegion, visible: bool) {
        let target = match region {
            WorkbenchRegion::ActivityBar => &mut self.layout_state.activity_bar_visible,
            WorkbenchRegion::PrimarySideBar => &mut self.layout_state.primary_side_bar_visible,
            WorkbenchRegion::SecondarySideBar => &mut self.layout_state.secondary_side_bar_visible,
            WorkbenchRegion::Panel => &mut self.layout_state.panel_visible,
            WorkbenchRegion::TitleBar => &mut self.layout_state.title_bar_visible,
            WorkbenchRegion::StatusBar => &mut self.layout_state.status_bar_visible,
            WorkbenchRegion::Editor => return,
        };
        if *target != visible {
            *target = visible;
            match region {
                WorkbenchRegion::PrimarySideBar => {
                    if let Some(host) = self
                        .primary_side_bar
                        .as_any_mut()
                        .downcast_mut::<SideBarHost>()
                    {
                        host.set_visible(visible);
                    }
                }
                WorkbenchRegion::SecondarySideBar => {
                    if !visible && self.layout_state.secondary_side_bar_maximized {
                        self.layout_state.secondary_side_bar_maximized = false;
                    }
                    if let Some(host) = self
                        .secondary_side_bar
                        .as_any_mut()
                        .downcast_mut::<SideBarHost>()
                    {
                        host.set_visible(visible);
                        host.set_maximized(self.layout_state.secondary_side_bar_maximized);
                        if !visible {
                            host.close_overflow_menu();
                        }
                    }
                }
                WorkbenchRegion::Panel => {
                    if let Some(host) = self.panel.as_any_mut().downcast_mut::<SideBarHost>() {
                        host.set_visible(visible);
                    }
                }
                WorkbenchRegion::ActivityBar
                | WorkbenchRegion::Editor
                | WorkbenchRegion::TitleBar
                | WorkbenchRegion::StatusBar => {}
            }
            if matches!(
                region,
                WorkbenchRegion::PrimarySideBar | WorkbenchRegion::Panel
            ) {
                self.sync_activity_from_layout();
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn toggle_primary_side_bar(&mut self) {
        let visible = !self.layout_state.primary_side_bar_visible;
        self.set_region_visible(WorkbenchRegion::PrimarySideBar, visible);
    }

    pub fn toggle_secondary_side_bar(&mut self) {
        let visible = !self.layout_state.secondary_side_bar_visible;
        self.set_region_visible(WorkbenchRegion::SecondarySideBar, visible);
    }

    pub fn toggle_panel(&mut self) {
        let visible = !self.layout_state.panel_visible;
        self.set_region_visible(WorkbenchRegion::Panel, visible);
    }

    pub fn is_secondary_side_bar_maximized(&self) -> bool {
        self.layout_state.secondary_side_bar_maximized
    }

    pub fn set_secondary_side_bar_maximized(&mut self, maximized: bool) {
        let mut changed = self.layout_state.secondary_side_bar_maximized != maximized;
        if changed {
            self.cancel_splitter();
            self.layout_state.secondary_side_bar_maximized = maximized;
        }
        if maximized {
            if !self.layout_state.secondary_side_bar_visible {
                self.layout_state.secondary_side_bar_visible = true;
                changed = true;
            }
            if self.layout_state.panel_maximized {
                self.layout_state.panel_maximized = false;
                changed = true;
            }
            if self.editor_maximized {
                self.editor_maximized = false;
                changed = true;
            }
        }
        self.sync_hosts_from_layout();
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn toggle_secondary_side_bar_maximized(&mut self) {
        let maximized = !self.layout_state.secondary_side_bar_maximized;
        self.set_secondary_side_bar_maximized(maximized);
    }

    pub fn set_panel_maximized(&mut self, maximized: bool) {
        let mut changed = self.layout_state.panel_maximized != maximized;
        if changed {
            self.cancel_splitter();
            self.layout_state.panel_maximized = maximized;
        }
        if maximized && self.layout_state.secondary_side_bar_maximized {
            self.layout_state.secondary_side_bar_maximized = false;
            changed = true;
        }
        if maximized && !self.layout_state.panel_visible {
            self.layout_state.panel_visible = true;
            changed = true;
        }
        self.sync_hosts_from_layout();
        if maximized {
            self.sync_panel_activity_from_layout();
        } else {
            self.sync_activity_from_layout();
        }
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_centered_layout(&mut self, centered: bool) {
        if self.layout_state.centered_layout != centered {
            self.layout_state.centered_layout = centered;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn primary_side_bar(&self) -> &dyn Widget {
        self.primary_side_bar.as_ref()
    }

    pub fn activity_bar(&self) -> Option<&dyn Widget> {
        self.activity_bar.as_deref()
    }

    pub fn activity_bar_mut(&mut self) -> Option<&mut dyn Widget> {
        self.dirty = true;
        self.layout_dirty = true;
        self.activity_bar
            .as_mut()
            .map(|widget| widget.as_mut() as &mut dyn Widget)
    }

    pub fn primary_side_bar_mut(&mut self) -> &mut dyn Widget {
        self.dirty = true;
        self.layout_dirty = true;
        self.primary_side_bar.as_mut()
    }

    pub fn editor(&self) -> &dyn Widget {
        self.editor.as_ref()
    }

    pub fn editor_mut(&mut self) -> &mut dyn Widget {
        self.dirty = true;
        self.layout_dirty = true;
        self.editor.as_mut()
    }

    pub fn secondary_side_bar(&self) -> &dyn Widget {
        self.secondary_side_bar.as_ref()
    }

    pub fn secondary_side_bar_mut(&mut self) -> &mut dyn Widget {
        self.dirty = true;
        self.layout_dirty = true;
        self.secondary_side_bar.as_mut()
    }

    pub fn panel(&self) -> &dyn Widget {
        self.panel.as_ref()
    }

    pub fn panel_mut(&mut self) -> &mut dyn Widget {
        self.dirty = true;
        self.layout_dirty = true;
        self.panel.as_mut()
    }

    pub fn region_bounds(&self, region: WorkbenchRegion) -> Rect {
        match region {
            WorkbenchRegion::ActivityBar => self.geometry.activity_bar,
            WorkbenchRegion::PrimarySideBar => self.geometry.primary_side_bar,
            WorkbenchRegion::Editor => self.geometry.editor,
            WorkbenchRegion::SecondarySideBar => self.geometry.secondary_side_bar,
            WorkbenchRegion::Panel => self.geometry.panel,
            WorkbenchRegion::TitleBar => self.geometry.title_bar,
            WorkbenchRegion::StatusBar => self.geometry.status_bar,
        }
    }

    /// Returns whether a point belongs to non-interactive Workbench title-bar
    /// chrome that the platform host may use for native window dragging.
    pub fn is_title_bar_drag_region(&self, position: Vec2) -> bool {
        self.title_bar.is_drag_region(position)
    }

    /// Interactive retained controls in an overlay title bar, excluding the
    /// native window buttons and empty chrome.
    pub fn is_title_bar_interactive_region(&self, position: Vec2) -> bool {
        self.title_bar.is_interactive_region(position)
    }

    /// Arranged custom title-bar chrome, excluding native window buttons.
    pub fn title_bar_custom_chrome_bounds(&self) -> Rect {
        self.title_bar.custom_chrome_bounds()
    }

    /// Arranged logical regions whose controls block native title-bar behavior.
    /// This uses the same coverage policy as title-bar point hit testing.
    pub fn title_bar_interactive_regions(&self) -> Vec<Rect> {
        self.title_bar.interactive_regions()
    }

    /// Adds retained overlay pointer coverage to the same title-bar snapshot.
    /// Overlays cannot claim the reserved native-button area; actual EUI
    /// controls retain their complete arranged bounds, including inset edges.
    pub fn title_bar_interactive_regions_with_overlays(
        &self,
        overlays: &eui::OverlayManager,
    ) -> Vec<Rect> {
        let mut regions = self.title_bar_interactive_regions();
        let chrome = self.title_bar_custom_chrome_bounds();
        if chrome.width() <= 0.0 || chrome.height() <= 0.0 {
            return regions;
        }
        for overlay in overlays.entries() {
            let bounds = match overlay.pointer_policy {
                eui::OverlayPointerPolicy::PassThrough => continue,
                eui::OverlayPointerPolicy::BlockWithin => overlay.bounds,
                eui::OverlayPointerPolicy::BlockAll => chrome,
            };
            let bounds = Rect::from_min_max(
                Vec2::new(
                    bounds.min.x.max(chrome.min.x),
                    bounds.min.y.max(chrome.min.y),
                ),
                Vec2::new(
                    bounds.max.x.min(chrome.max.x),
                    bounds.max.y.min(chrome.max.y),
                ),
            );
            if bounds.width() > 0.0 && bounds.height() > 0.0 {
                regions.push(bounds);
            }
        }
        regions
    }

    fn children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(body) = &self.exclusive_body {
            visitor(&self.title_bar);
            visitor(body.as_ref());
            for region in self.visible_exclusive_regions() {
                let bounds = self.region_bounds(region);
                if bounds.width() > 0.
                    && bounds.height() > 0.
                    && let Some(widget) = self.exclusive_auxiliary_widget(region)
                {
                    visitor(widget);
                }
            }
            return;
        }
        if self.editor_maximized {
            visitor(&self.title_bar);
            visitor(self.editor.as_ref());
            if let Some(child) = &self.overlay {
                visitor(child.as_ref());
            }
            if let Some(child) = &self.modal {
                visitor(child.as_ref());
            }
            return;
        }
        self.all_children(visitor);
    }

    fn all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(body) = &self.exclusive_body {
            visitor(body.as_ref());
        }
        if let Some(child) = &self.activity_bar {
            visitor(child.as_ref());
        }
        visitor(self.primary_side_bar.as_ref());
        visitor(self.editor.as_ref());
        visitor(self.secondary_side_bar.as_ref());
        visitor(self.panel.as_ref());
        visitor(&self.title_bar);
        visitor(&self.bottom_bar);
        if let Some(child) = &self.overlay {
            visitor(child.as_ref());
        }
        if let Some(child) = &self.modal {
            visitor(child.as_ref());
        }
    }

    fn children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.exclusive_body.is_some() {
            visitor(&mut self.title_bar);
            if let Some(body) = self.exclusive_body.as_mut() {
                visitor(body.as_mut());
            }
            for region in self.visible_exclusive_regions() {
                let bounds = self.region_bounds(region);
                if bounds.width() > 0.
                    && bounds.height() > 0.
                    && let Some(widget) = self.exclusive_auxiliary_widget_mut(region)
                {
                    visitor(widget);
                }
            }
            return;
        }
        if self.editor_maximized {
            visitor(&mut self.title_bar);
            visitor(self.editor.as_mut());
            if let Some(child) = &mut self.overlay {
                visitor(child.as_mut());
            }
            if let Some(child) = &mut self.modal {
                visitor(child.as_mut());
            }
            return;
        }
        self.all_children_mut(visitor);
    }

    fn all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(body) = &mut self.exclusive_body {
            visitor(body.as_mut());
        }
        if let Some(child) = &mut self.activity_bar {
            visitor(child.as_mut());
        }
        visitor(self.primary_side_bar.as_mut());
        visitor(self.editor.as_mut());
        visitor(self.secondary_side_bar.as_mut());
        visitor(self.panel.as_mut());
        visitor(&mut self.title_bar);
        visitor(&mut self.bottom_bar);
        if let Some(child) = &mut self.overlay {
            visitor(child.as_mut());
        }
        if let Some(child) = &mut self.modal {
            visitor(child.as_mut());
        }
    }
}


#[cfg(test)]
mod surface_tests;
#[cfg(test)]
mod tests;
