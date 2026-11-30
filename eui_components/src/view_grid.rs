mod restore;
pub use restore::ViewGridRestoreError;

use eui::{
    CursorIcon, EventContext, FocusOrigin, IconRef, IconRequestCollector, OverlayDescriptor,
    OverlayDismissPolicy, OverlayKind, OverlayPointerPolicy, PointerButton, PointerEventKind,
    Renderer, StrokeStyle, TabId, TabPage, TabStyle, TabView, Theme, UiActionKind, UiActionValue,
    UiDockRegion, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, UiSelectionKey,
    Widget, WidgetId, WidgetInvalidation, WidgetRef,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ViewSplitAxis {
    Horizontal,
    Vertical,
}

impl ViewSplitAxis {
    fn coord(self, point: Vec2) -> f32 {
        match self {
            Self::Horizontal => point.x,
            Self::Vertical => point.y,
        }
    }

    fn dragged_geometry(
        self,
        outer: Rect,
        sash: Rect,
        pointer: Vec2,
        grab: SplitterGrab,
        min: f32,
    ) -> (f32, f32) {
        let available = self.coord(outer.size() - sash.size()).max(0.0);
        let delta = self.coord(pointer) - grab.pointer_start;
        let ratio = if delta == 0.0 || available == 0.0 {
            grab.ratio_start
        } else {
            let min_ratio = (min / available).clamp(0.05, 0.45);
            (grab.ratio_start + delta / available).clamp(min_ratio, 1.0 - min_ratio)
        };
        (ratio, self.coord(outer.min) + ratio * available)
    }

    fn hit_after_resize(self, hit: Rect, pointer: Vec2, displacement: f32) -> bool {
        let offset = match self {
            Self::Horizontal => Vec2::new(displacement, 0.0),
            Self::Vertical => Vec2::new(0.0, displacement),
        };
        rect_contains(hit, pointer - offset)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ViewDropDirection {
    Center,
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ViewTransferKind {
    Copy,
    Float,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ViewTransferRequest {
    pub kind: ViewTransferKind,
    pub view: String,
    pub source_group: String,
    pub target_group: Option<String>,
    pub direction: ViewDropDirection,
    pub index: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum ViewLayoutState {
    Group {
        group: String,
    },
    Split {
        axis: ViewSplitAxis,
        ratio: f32,
        first: Box<ViewLayoutState>,
        second: Box<ViewLayoutState>,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ViewGroupState {
    pub key: String,
    pub active_view: Option<String>,
    pub view_order: Vec<String>,
    #[serde(default)]
    pub pinned_views: Vec<String>,
    #[serde(default)]
    pub preview_view: Option<String>,
    #[serde(default)]
    pub split_views: Vec<ViewSplitState>,
    pub locked: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ViewSplitState {
    pub view: String,
    pub visible: bool,
    pub axis: ViewSplitAxis,
    pub ratio: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct WorkbenchViewGridState {
    pub layout: Option<ViewLayoutState>,
    pub groups: Vec<ViewGroupState>,
    pub active_group: Option<String>,
    #[serde(default)]
    pub maximized_group: Option<String>,
    #[serde(default)]
    pub expanded_group: Option<String>,
    #[serde(default)]
    pub expanded_restore: Option<ViewLayoutState>,
}

pub struct WorkbenchView {
    pub key: String,
    pub title: String,
    pub icon: Option<IconRef>,
    pub closable: bool,
    pub pinned: bool,
    pub preview: bool,
    content: WidgetRef,
    split_content: Option<WidgetRef>,
    split_axis: ViewSplitAxis,
}

impl WorkbenchView {
    pub fn new(key: impl Into<String>, title: impl Into<String>, content: WidgetRef) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            icon: None,
            closable: false,
            pinned: false,
            preview: false,
            content,
            split_content: None,
            split_axis: ViewSplitAxis::Horizontal,
        }
    }

    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    pub fn with_icon(mut self, icon: IconRef) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        if pinned {
            self.preview = false;
        }
        self
    }

    pub fn preview(mut self, preview: bool) -> Self {
        self.preview = preview && !self.pinned;
        self
    }

    pub fn split_with(mut self, content: WidgetRef, axis: ViewSplitAxis) -> Self {
        self.split_content = Some(content);
        self.split_axis = axis;
        self
    }

    fn into_page(self) -> TabPage {
        let content = if let Some(secondary) = self.split_content {
            Box::new(WorkbenchSplitView::new(
                self.content,
                secondary,
                self.split_axis,
            )) as WidgetRef
        } else {
            self.content
        };
        let mut page = TabPage::with_widget(self.title, content).with_key(self.key);
        page.set_icon(self.icon);
        page.set_closable(self.closable);
        page.set_pinned(self.pinned);
        page.set_preview(self.preview);
        page
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WorkbenchSplitViewStyle {
    pub preferred_size: Vec2,
    pub min_pane_size: f32,
    pub splitter_size: f32,
    pub splitter_hit_extend: f32,
    pub background: Color32,
    pub border: Color32,
    pub splitter_hover: Color32,
    pub splitter_active: Color32,
}

impl WorkbenchSplitViewStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            preferred_size: Vec2::new(600.0, 400.0),
            min_pane_size: 80.0,
            splitter_size: 1.0,
            splitter_hit_extend: 4.0,
            background: theme.palette.canvas,
            border: theme.palette.border,
            splitter_hover: theme.palette.accent,
            splitter_active: theme.palette.accent,
        }
    }
}

impl Default for WorkbenchSplitViewStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

pub struct WorkbenchSplitView {
    id: WidgetId,
    bounds: Rect,
    primary: WidgetRef,
    secondary: WidgetRef,
    axis: ViewSplitAxis,
    ratio: f32,
    split_visible: bool,
    splitter: Rect,
    splitter_hit: Rect,
    splitter_hovered: bool,
    splitter_grab: Option<SplitterGrab>,
    style: WorkbenchSplitViewStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl WorkbenchSplitView {
    pub fn new(primary: WidgetRef, secondary: WidgetRef, axis: ViewSplitAxis) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            primary,
            secondary,
            axis,
            ratio: 0.5,
            split_visible: false,
            splitter: zero_rect(),
            splitter_hit: zero_rect(),
            splitter_hovered: false,
            splitter_grab: None,
            style: WorkbenchSplitViewStyle::default(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_split_visible(&mut self, visible: bool) {
        if self.split_visible != visible {
            self.split_visible = visible;
            if !visible {
                self.splitter_grab = None;
                self.splitter_hovered = false;
            }
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn is_split_visible(&self) -> bool {
        self.split_visible
    }

    pub fn set_axis(&mut self, axis: ViewSplitAxis) {
        if self.axis != axis {
            self.axis = axis;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn axis(&self) -> ViewSplitAxis {
        self.axis
    }

    pub fn set_ratio(&mut self, ratio: f32) {
        let ratio = normalize_ratio(ratio);
        if (self.ratio - ratio).abs() > f32::EPSILON {
            self.ratio = ratio;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn ratio(&self) -> f32 {
        self.ratio
    }

    fn children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.primary.as_ref());
        if self.split_visible {
            visitor(self.secondary.as_ref());
        }
    }

    fn children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.primary.as_mut());
        if self.split_visible {
            visitor(self.secondary.as_mut());
        }
    }
}

impl Widget for WorkbenchSplitView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        if !self.split_visible {
            self.primary.layout(origin, max_size);
            self.secondary.layout(origin, Vec2::ZERO);
            self.splitter = zero_rect();
            self.splitter_hit = zero_rect();
        } else {
            let size = self.style.splitter_size.max(0.0);
            match self.axis {
                ViewSplitAxis::Horizontal => {
                    let available = (max_size.x - size).max(0.0);
                    let first = available * self.ratio;
                    self.splitter = Rect::from_min_max(
                        Vec2::new(origin.x + first, origin.y),
                        Vec2::new(origin.x + first + size, origin.y + max_size.y),
                    );
                    self.splitter_hit =
                        expand_horizontal(self.splitter, self.style.splitter_hit_extend);
                    self.primary.layout(origin, Vec2::new(first, max_size.y));
                    self.secondary.layout(
                        Vec2::new(self.splitter.max.x, origin.y),
                        Vec2::new((available - first).max(0.0), max_size.y),
                    );
                }
                ViewSplitAxis::Vertical => {
                    let available = (max_size.y - size).max(0.0);
                    let first = available * self.ratio;
                    self.splitter = Rect::from_min_max(
                        Vec2::new(origin.x, origin.y + first),
                        Vec2::new(origin.x + max_size.x, origin.y + first + size),
                    );
                    self.splitter_hit =
                        expand_vertical(self.splitter, self.style.splitter_hit_extend);
                    self.primary.layout(origin, Vec2::new(max_size.x, first));
                    self.secondary.layout(
                        Vec2::new(origin.x, self.splitter.max.y),
                        Vec2::new(max_size.x, (available - first).max(0.0)),
                    );
                }
            }
        }
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        renderer.render_widget(self.primary.as_ref());
        if self.split_visible {
            renderer.render_widget(self.secondary.as_ref());
            renderer.draw_rect(
                self.splitter,
                Some(if self.splitter_grab.is_some() {
                    self.style.splitter_active
                } else if self.splitter_hovered {
                    self.style.splitter_hover
                } else {
                    self.style.border
                }),
                None,
            );
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        if pointer.button != PointerButton::Primary {
            return;
        }
        if !self.split_visible {
            if ctx.phase() == UiEventPhase::Target {
                ctx.release_pointer();
            }
            return;
        }
        let hit = !matches!(
            pointer.kind,
            PointerEventKind::Leave | PointerEventKind::Cancel
        ) && rect_contains(self.splitter_hit, pointer.position);
        if ctx.phase() == UiEventPhase::Bubble && self.splitter_grab.is_none() {
            if self.splitter_hovered != hit {
                self.splitter_hovered = hit;
                self.dirty = true;
                ctx.request_paint();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        // A host may hide and show the split between input transactions. Retire
        // capture from the cancelled sash instead of consuming a new gesture.
        if pointer.kind == PointerEventKind::Move && self.splitter_grab.is_none() {
            ctx.release_pointer();
        }
        self.splitter_hovered = hit;
        if let Some(grab) = self.splitter_grab
            && matches!(pointer.kind, PointerEventKind::Move | PointerEventKind::Up)
        {
            let (ratio, edge) = self.axis.dragged_geometry(
                self.bounds,
                self.splitter,
                pointer.position,
                grab,
                self.style.min_pane_size,
            );
            self.splitter_hovered = self.axis.hit_after_resize(
                self.splitter_hit,
                pointer.position,
                edge - self.axis.coord(self.splitter.min),
            );
            if (self.ratio - ratio).abs() > f32::EPSILON {
                self.ratio = ratio;
                self.layout_dirty = true;
                self.dirty = true;
                ctx.request_layout();
                ctx.emit_action_value(UiActionKind::Resized, UiActionValue::Number(ratio as f64));
            }
        }
        match pointer.kind {
            PointerEventKind::Down if hit => {
                self.splitter_grab = Some(SplitterGrab {
                    pointer_start: self.axis.coord(pointer.position),
                    ratio_start: self.ratio,
                });
                ctx.capture_pointer();
            }
            PointerEventKind::Up | PointerEventKind::Cancel => {
                self.splitter_grab = None;
                ctx.release_pointer();
                ctx.request_paint();
            }
            PointerEventKind::Enter
            | PointerEventKind::Leave
            | PointerEventKind::Down
            | PointerEventKind::Move => {
                ctx.request_paint();
            }
        }
        if self.splitter_hovered || self.splitter_grab.is_some() {
            ctx.set_cursor_icon(match self.axis {
                ViewSplitAxis::Horizontal => CursorIcon::EwResize,
                ViewSplitAxis::Vertical => CursorIcon::NsResize,
            });
        }
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.split_visible
            && (self.splitter_grab.is_some() || rect_contains(self.splitter_hit, position))
    }

    fn is_dirty(&self) -> bool {
        self.dirty || self.primary.is_dirty() || (self.split_visible && self.secondary.is_dirty())
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.primary.mark_clean();
        self.secondary.mark_clean();
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(2)
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        match index {
            0 => Some(self.primary.as_ref()),
            1 => Some(self.secondary.as_ref()),
            _ => None,
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        match index {
            0 => Some(self.primary.as_mut()),
            1 => Some(self.secondary.as_mut()),
            _ => None,
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.children_mut(visitor);
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.primary.as_ref());
        visitor(self.secondary.as_ref());
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.primary.as_mut());
        visitor(self.secondary.as_mut());
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = WorkbenchSplitViewStyle::from_theme(theme);
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WorkbenchViewGridStyle {
    pub preferred_size: Vec2,
    pub min_group_size: f32,
    pub splitter_size: f32,
    pub splitter_hit_extend: f32,
    pub drag_threshold: f32,
    pub background: Color32,
    pub border: Color32,
    pub splitter_hover: Color32,
    pub splitter_active: Color32,
    pub drop_background: Color32,
    pub drop_border: Color32,
    pub tabs: TabStyle,
}

impl WorkbenchViewGridStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let mut tabs = TabStyle::from_theme(theme);
        tabs.container.background = Some(theme.palette.canvas);
        tabs.container.border_color = None;
        tabs.container.border_width = 0.0;
        tabs.container.corner_radii = CornerRadii::ZERO;
        tabs.outer_padding = Vec2::ZERO;
        tabs.content_padding = Vec2::ZERO;
        tabs.tab_padding = Vec2::new(9.0, 4.0);
        tabs.tab_spacing = 2.0;
        tabs.bar_content_gap = 0.0;
        tabs.font_size = 10.5;
        tabs.tab_min_width = 148.0;
        tabs.tab_bar_height = 28.0;
        tabs.tab_vertical_inset = 3.0;
        tabs.tab_corner_radii = CornerRadii::same(4.0);
        tabs.close_button_size = Vec2::new(14.0, 14.0);
        tabs.close_button_padding = 4.0;
        tabs.close_icon_thickness = 1.25;
        tabs.bar_background = theme.palette.surface;
        tabs.active_tab_color = theme.palette.canvas;
        tabs.inactive_tab_color = theme.palette.surface;
        tabs.hover_tab_color = theme.palette.elevated;
        tabs.active_text_color = theme.palette.text;
        tabs.inactive_text_color = theme.palette.muted;
        tabs.hover_text_color = theme.palette.text;

        let accent = theme.palette.accent;
        Self {
            preferred_size: Vec2::new(900.0, 600.0),
            min_group_size: 160.0,
            splitter_size: 1.0,
            splitter_hit_extend: 4.0,
            drag_threshold: 6.0,
            background: theme.palette.canvas,
            border: theme.palette.border,
            splitter_hover: theme.palette.accent,
            splitter_active: theme.palette.accent,
            drop_background: Color32::from_rgba_unmultiplied(
                accent.r(),
                accent.g(),
                accent.b(),
                48,
            ),
            drop_border: theme.palette.accent,
            tabs,
        }
    }
}

impl Default for WorkbenchViewGridStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

struct ViewGroup {
    key: String,
    tabs: TabView,
    bounds: Rect,
    locked: bool,
}

impl ViewGroup {
    fn new(key: String, tab_style: TabStyle) -> Self {
        Self {
            key,
            tabs: TabView::with_style(tab_style),
            bounds: zero_rect(),
            locked: false,
        }
    }

    fn view_id(&self, key: &str) -> Option<TabId> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))
            .map(TabPage::id)
    }
}

enum ViewLayoutNode {
    Group(String),
    Split {
        id: u64,
        axis: ViewSplitAxis,
        ratio: f32,
        first: Box<ViewLayoutNode>,
        second: Box<ViewLayoutNode>,
    },
}

impl ViewLayoutNode {
    fn snapshot(&self) -> ViewLayoutState {
        match self {
            Self::Group(group) => ViewLayoutState::Group {
                group: group.clone(),
            },
            Self::Split {
                axis,
                ratio,
                first,
                second,
                ..
            } => ViewLayoutState::Split {
                axis: *axis,
                ratio: *ratio,
                first: Box::new(first.snapshot()),
                second: Box::new(second.snapshot()),
            },
        }
    }
}

#[derive(Clone, Copy)]
struct ViewSplitter {
    ratio: f32,
    split_id: u64,
    axis: ViewSplitAxis,
    outer: Rect,
    visual: Rect,
    hit: Rect,
}

#[derive(Clone, Copy)]
struct SplitterGrab {
    pointer_start: f32,
    ratio_start: f32,
}

#[derive(Clone, Copy)]
struct SplitDrag {
    split_id: u64,
    axis: ViewSplitAxis,
    grab: SplitterGrab,
}

#[derive(Clone)]
struct ViewDragCandidate {
    group: String,
    tab: TabId,
    origin: Vec2,
}

#[derive(Clone)]
struct ViewDrag {
    group: String,
    tab: TabId,
    position: Vec2,
}

#[derive(Clone)]
struct ViewDropTarget {
    group: String,
    direction: ViewDropDirection,
    index: usize,
    bounds: Rect,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ViewDragOutcome {
    None,
    Moved,
    TransferRequested,
}

pub struct WorkbenchViewGrid {
    id: WidgetId,
    bounds: Rect,
    style: WorkbenchViewGridStyle,
    theme: Theme,
    root: Option<ViewLayoutNode>,
    groups: Vec<ViewGroup>,
    active_group: Option<String>,
    maximized_group: Option<String>,
    transient_maximized_group: Option<String>,
    expanded_group: Option<String>,
    expanded_restore: Option<ViewLayoutState>,
    splitters: Vec<ViewSplitter>,
    hovered_splitter: Option<u64>,
    split_drag: Option<SplitDrag>,
    view_drag_candidate: Option<ViewDragCandidate>,
    view_drag: Option<ViewDrag>,
    drop_target: Option<ViewDropTarget>,
    pending_transfer: Option<ViewTransferRequest>,
    next_split_id: u64,
    next_group_id: u64,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl WorkbenchViewGrid {
    pub fn new() -> Self {
        Self::themed(WorkbenchViewGridStyle::default(), true)
    }

    pub fn with_style(style: WorkbenchViewGridStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: WorkbenchViewGridStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            style,
            theme: Theme::default(),
            root: None,
            groups: Vec::new(),
            active_group: None,
            maximized_group: None,
            transient_maximized_group: None,
            expanded_group: None,
            expanded_restore: None,
            splitters: Vec::new(),
            hovered_splitter: None,
            split_drag: None,
            view_drag_candidate: None,
            view_drag: None,
            drop_target: None,
            pending_transfer: None,
            next_split_id: 1,
            next_group_id: 1,
            theme_managed,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn style(&self) -> &WorkbenchViewGridStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut WorkbenchViewGridStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub fn add_group(&mut self, key: impl Into<String>) -> bool {
        let key = key.into();
        if key.is_empty() || self.group_index(&key).is_some() || self.root.is_some() {
            return false;
        }
        self.groups
            .push(ViewGroup::new(key.clone(), self.style.tabs));
        self.root = Some(ViewLayoutNode::Group(key.clone()));
        self.active_group = Some(key);
        self.invalidate_layout();
        true
    }

    pub fn split_group(
        &mut self,
        target: &str,
        new_group: impl Into<String>,
        direction: ViewDropDirection,
        ratio: f32,
    ) -> bool {
        if direction == ViewDropDirection::Center || self.group_index(target).is_none() {
            return false;
        }
        let new_group = new_group.into();
        if new_group.is_empty() || self.group_index(&new_group).is_some() {
            return false;
        }
        self.clear_group_emphasis();
        let id = self.allocate_split_id();
        let ratio = normalize_ratio(ratio);
        let Some(root) = self.root.as_mut() else {
            return false;
        };
        if !split_layout_group(root, target, &new_group, direction, ratio, id) {
            return false;
        }
        self.groups
            .push(ViewGroup::new(new_group.clone(), self.style.tabs));
        self.active_group = Some(new_group);
        self.invalidate_layout();
        true
    }

    pub fn add_view(&mut self, group: &str, view: WorkbenchView) -> bool {
        if view.key.is_empty() || self.view_location(&view.key).is_some() {
            return false;
        }
        let Some(index) = self.group_index(group) else {
            return false;
        };
        let mut page = view.into_page();
        // A split wrapper may be created here after the scene's last theme
        // pass, or content may arrive from a differently themed window.
        apply_content_theme(page.content_mut(), &self.theme);
        if page.is_preview() {
            let existing = self.groups[index]
                .tabs
                .pages()
                .iter()
                .find(|page| page.is_preview())
                .map(TabPage::id);
            if let Some(existing) = existing {
                self.groups[index].tabs.take_page(existing);
            }
        }
        let insert = if page.is_pinned() {
            self.groups[index]
                .tabs
                .pages()
                .iter()
                .take_while(|page| page.is_pinned())
                .count()
        } else {
            self.groups[index].tabs.len()
        };
        self.groups[index].tabs.insert_page(insert, page);
        self.active_group = Some(group.to_owned());
        self.invalidate_layout();
        true
    }

    pub fn set_group_locked(&mut self, group: &str, locked: bool) -> bool {
        let Some(index) = self.group_index(group) else {
            return false;
        };
        if self.groups[index].locked != locked {
            self.groups[index].locked = locked;
            self.dirty = true;
        }
        true
    }

    pub fn is_group_locked(&self, group: &str) -> Option<bool> {
        self.group_index(group)
            .map(|index| self.groups[index].locked)
    }

    pub fn set_active_view(&mut self, group: &str, view: &str) -> bool {
        let Some(index) = self.group_index(group) else {
            return false;
        };
        if self.groups[index].tabs.active_key() == Some(view)
            && self.active_group.as_deref() == Some(group)
        {
            return true;
        }
        if !self.groups[index].tabs.set_active_key(view) {
            return false;
        }
        self.active_group = Some(group.to_owned());
        self.dirty = true;
        true
    }

    pub fn pin_view(&mut self, view: &str, pinned: bool) -> bool {
        let Some((group_index, tab_id)) = self.view_location(view) else {
            return false;
        };
        if self.groups[group_index]
            .tabs
            .pages()
            .iter()
            .any(|page| page.id() == tab_id && page.is_pinned() == pinned)
        {
            return true;
        }
        let Some(mut page) = self.groups[group_index].tabs.take_page(tab_id) else {
            return false;
        };
        page.set_pinned(pinned);
        let insert = if pinned {
            self.groups[group_index]
                .tabs
                .pages()
                .iter()
                .take_while(|page| page.is_pinned())
                .count()
        } else {
            self.groups[group_index]
                .tabs
                .pages()
                .iter()
                .take_while(|page| page.is_pinned())
                .count()
        };
        self.groups[group_index].tabs.insert_page(insert, page);
        self.invalidate_layout();
        true
    }

    pub fn set_split_in_group(&mut self, view: &str, visible: bool) -> bool {
        match self.split_in_group_state(view) {
            None => return false,
            Some(state) if state.visible == visible => return true,
            Some(_) => {}
        }
        let Some(split) = self.split_view_mut(view) else {
            return false;
        };
        split.set_split_visible(visible);
        self.invalidate_layout();
        true
    }

    pub fn toggle_split_in_group_axis(&mut self, view: &str) -> bool {
        let Some(split) = self.split_view_mut(view) else {
            return false;
        };
        split.set_axis(match split.axis() {
            ViewSplitAxis::Horizontal => ViewSplitAxis::Vertical,
            ViewSplitAxis::Vertical => ViewSplitAxis::Horizontal,
        });
        self.invalidate_layout();
        true
    }

    pub fn split_in_group_state(&self, view: &str) -> Option<ViewSplitState> {
        let (group_index, tab_id) = self.view_location(view)?;
        let split = self.groups[group_index]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == tab_id)?
            .content()
            .as_any()
            .downcast_ref::<WorkbenchSplitView>()?;
        Some(ViewSplitState {
            view: view.to_owned(),
            visible: split.is_split_visible(),
            axis: split.axis(),
            ratio: split.ratio(),
        })
    }

    pub fn is_view_pinned(&self, view: &str) -> Option<bool> {
        let (group_index, tab_id) = self.view_location(view)?;
        self.groups[group_index]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == tab_id)
            .map(TabPage::is_pinned)
    }

    fn split_view_mut(&mut self, view: &str) -> Option<&mut WorkbenchSplitView> {
        let (group_index, tab_id) = self.view_location(view)?;
        self.groups[group_index]
            .tabs
            .tab_mut(tab_id)?
            .content_mut()
            .as_any_mut()
            .downcast_mut::<WorkbenchSplitView>()
    }

    pub fn move_view(&mut self, view: &str, target_group: &str, index: usize) -> bool {
        self.move_view_internal(view, target_group, index, true)
    }

    fn move_view_internal(
        &mut self,
        view: &str,
        target_group: &str,
        index: usize,
        remove_empty: bool,
    ) -> bool {
        if remove_empty {
            self.clear_group_emphasis();
        }
        let Some((source_index, tab_id)) = self.view_location(view) else {
            return false;
        };
        let Some(mut target_index) = self.group_index(target_group) else {
            return false;
        };
        let source_key = self.groups[source_index].key.clone();
        let source_position = self.groups[source_index]
            .tabs
            .pages()
            .iter()
            .position(|page| page.id() == tab_id)
            .unwrap_or(0);
        let Some(page) = self.groups[source_index].tabs.take_page(tab_id) else {
            return false;
        };
        let source_empty = self.groups[source_index].tabs.is_empty();
        if source_key == target_group {
            let adjusted = if source_position < index {
                index.saturating_sub(1)
            } else {
                index
            };
            self.groups[source_index].tabs.insert_page(adjusted, page);
        } else {
            if remove_empty && source_empty && self.groups.len() > 1 {
                self.remove_empty_group(&source_key);
                target_index = self.group_index(target_group).unwrap();
            }
            self.groups[target_index].tabs.insert_page(index, page);
        }
        self.active_group = Some(target_group.to_owned());
        self.invalidate_layout();
        true
    }

    /// Focused group identity without cloning the document layout.
    pub fn active_group_key(&self) -> Option<&str> {
        self.active_group.as_deref()
    }

    /// Selected view within the currently active group.
    pub fn active_view_key(&self) -> Option<&str> {
        self.groups[self.group_index(self.active_group_key()?)?]
            .tabs
            .active_key()
    }

    pub fn snapshot(&self) -> WorkbenchViewGridState {
        WorkbenchViewGridState {
            layout: self.root.as_ref().map(ViewLayoutNode::snapshot),
            groups: self
                .groups
                .iter()
                .map(|group| ViewGroupState {
                    key: group.key.clone(),
                    active_view: group.tabs.active_key().map(str::to_owned),
                    view_order: group
                        .tabs
                        .pages()
                        .iter()
                        .filter_map(|page| page.key().map(str::to_owned))
                        .collect(),
                    pinned_views: group
                        .tabs
                        .pages()
                        .iter()
                        .filter(|page| page.is_pinned())
                        .filter_map(|page| page.key().map(str::to_owned))
                        .collect(),
                    preview_view: group
                        .tabs
                        .pages()
                        .iter()
                        .find(|page| page.is_preview())
                        .and_then(TabPage::key)
                        .map(str::to_owned),
                    split_views: group
                        .tabs
                        .pages()
                        .iter()
                        .filter_map(|page| {
                            let key = page.key()?;
                            let split = page
                                .content()
                                .as_any()
                                .downcast_ref::<WorkbenchSplitView>()?;
                            Some(ViewSplitState {
                                view: key.to_owned(),
                                visible: split.is_split_visible(),
                                axis: split.axis(),
                                ratio: split.ratio(),
                            })
                        })
                        .collect(),
                    locked: group.locked,
                })
                .collect(),
            active_group: self.active_group.clone(),
            maximized_group: self.maximized_group.clone(),
            expanded_group: self.expanded_group.clone(),
            expanded_restore: self.expanded_restore.clone(),
        }
    }

    /// Validates the full snapshot before moving any existing view content.
    /// Missing groups are created; unknown or omitted views are rejected.
    pub fn try_restore(
        &mut self,
        state: &WorkbenchViewGridState,
    ) -> Result<(), ViewGridRestoreError> {
        let plan = restore::RestorePlan::validate(self, state)?;
        plan.apply(self, state);
        Ok(())
    }

    pub fn group_count(&self) -> usize {
        self.groups.len()
    }

    pub fn group_bounds(&self, group: &str) -> Option<Rect> {
        self.group_index(group)
            .map(|index| self.groups[index].bounds)
    }

    pub fn group_view_keys(&self, group: &str) -> Option<Vec<String>> {
        self.group_index(group).map(|index| {
            self.groups[index]
                .tabs
                .pages()
                .iter()
                .filter_map(|page| page.key().map(str::to_owned))
                .collect()
        })
    }

    pub fn toggle_maximize_group(&mut self, group: &str) -> bool {
        if self.group_index(group).is_none() {
            return false;
        }
        self.maximized_group = if self.maximized_group.as_deref() == Some(group) {
            None
        } else {
            Some(group.to_owned())
        };
        self.invalidate_layout();
        true
    }

    pub fn maximized_group(&self) -> Option<&str> {
        self.maximized_group.as_deref()
    }

    /// Temporary editor focus projection, excluded from layout snapshots.
    pub fn set_transient_maximized_group(&mut self, group: Option<String>) {
        let group = group.filter(|key| self.group_index(key).is_some());
        if self.transient_maximized_group != group {
            self.transient_maximized_group = group;
            self.invalidate_layout();
        }
    }

    pub fn toggle_expand_group(&mut self, group: &str) -> bool {
        if self.group_index(group).is_none() {
            return false;
        }
        self.maximized_group = None;
        if self.expanded_group.as_deref() == Some(group) {
            if let Some(state) = self.expanded_restore.take() {
                let mut next = self.next_split_id;
                self.root = Some(internal_layout_from_state(&state, &mut next));
                self.next_split_id = next;
            }
            self.expanded_group = None;
            self.invalidate_layout();
            return true;
        }
        if let Some(state) = self.expanded_restore.take() {
            let mut next = self.next_split_id;
            self.root = Some(internal_layout_from_state(&state, &mut next));
            self.next_split_id = next;
        }
        let Some(root) = self.root.as_ref() else {
            return false;
        };
        self.expanded_restore = Some(root.snapshot());
        if let Some(root) = self.root.as_mut() {
            expand_group_path(root, group, 0.82);
        }
        self.expanded_group = Some(group.to_owned());
        self.invalidate_layout();
        true
    }

    pub fn expanded_group(&self) -> Option<&str> {
        self.expanded_group.as_deref()
    }

    pub fn take_transfer_request(&mut self) -> Option<ViewTransferRequest> {
        self.pending_transfer.take()
    }

    pub fn request_float(&mut self, view: &str) -> bool {
        let Some((group_index, _tab_id)) = self.view_location(view) else {
            return false;
        };
        self.pending_transfer = Some(ViewTransferRequest {
            kind: ViewTransferKind::Float,
            view: view.to_owned(),
            source_group: self.groups[group_index].key.clone(),
            target_group: None,
            direction: ViewDropDirection::Center,
            index: 0,
        });
        self.dirty = true;
        true
    }

    pub fn complete_copy(&mut self, request: &ViewTransferRequest, view: WorkbenchView) -> bool {
        if request.kind != ViewTransferKind::Copy || self.view_location(&request.view).is_none() {
            return false;
        }
        let Some(target) = request.target_group.as_deref() else {
            return false;
        };
        let view_key = view.key.clone();
        if request.direction == ViewDropDirection::Center {
            if !self.add_view(target, view) {
                return false;
            }
            return self.move_view(&view_key, target, request.index);
        }
        let group = self.allocate_group_key();
        if !self.split_group(target, &group, request.direction, 0.5) {
            return false;
        }
        self.add_view(&group, view)
    }

    /// Detaches a View only after a host accepts a floating-window transfer request.
    pub fn detach_view(&mut self, view: &str) -> Option<WorkbenchView> {
        self.clear_group_emphasis();
        let (group_index, tab_id) = self.view_location(view)?;
        let source_group = self.groups[group_index].key.clone();
        let page = self.groups[group_index].tabs.take_page(tab_id)?;
        let (key, title, icon, closable, pinned, preview, content) = page.into_parts_with_icon();
        if self.groups[group_index].tabs.is_empty() && self.groups.len() > 1 {
            self.remove_empty_group(&source_group);
        }
        self.invalidate_layout();
        Some(WorkbenchView {
            key: key.unwrap_or_else(|| view.to_owned()),
            title,
            icon,
            closable,
            pinned,
            preview,
            content,
            split_content: None,
            split_axis: ViewSplitAxis::Horizontal,
        })
    }

    /// Closes a View and collapses its now-empty Group when other Groups remain.
    pub fn close_view(&mut self, view: &str) -> bool {
        self.detach_view(view).is_some()
    }

    fn allocate_split_id(&mut self) -> u64 {
        let id = self.next_split_id;
        self.next_split_id += 1;
        id
    }

    fn allocate_group_key(&mut self) -> String {
        loop {
            let key = format!("group-{}", self.next_group_id);
            self.next_group_id += 1;
            if self.group_index(&key).is_none() {
                return key;
            }
        }
    }

    fn group_index(&self, key: &str) -> Option<usize> {
        self.groups.iter().position(|group| group.key == key)
    }

    fn group_index_by_tabs(&self, id: WidgetId) -> Option<usize> {
        self.groups.iter().position(|group| group.tabs.id() == id)
    }

    fn emit_group_activation(&mut self, index: usize, ctx: &mut EventContext<'_>) {
        let group = &self.groups[index];
        if self.active_group.as_deref() == Some(group.key.as_str()) {
            return;
        }
        let selection = group.tabs.active_key().map(str::to_owned);
        let selected_index = group
            .tabs
            .pages()
            .iter()
            .position(|page| Some(page.id()) == group.tabs.active())
            .unwrap_or(0);
        self.active_group = Some(group.key.clone());
        self.dirty = true;
        ctx.request_paint();
        if let Some(key) = selection {
            ctx.emit_action_value(
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    index: selected_index,
                    key: Some(UiSelectionKey::Text(key)),
                },
            );
        }
    }

    fn view_location(&self, key: &str) -> Option<(usize, TabId)> {
        self.groups
            .iter()
            .enumerate()
            .find_map(|(index, group)| group.view_id(key).map(|id| (index, id)))
    }

    fn remove_empty_group(&mut self, key: &str) {
        if self.groups.len() <= 1 {
            return;
        }
        if let Some(root) = self.root.take() {
            self.root = remove_group_from_layout(root, key);
        }
        if let Some(index) = self.group_index(key) {
            self.groups.remove(index);
        }
    }

    fn clear_group_emphasis(&mut self) {
        self.maximized_group = None;
        self.expanded_group = None;
        if let Some(state) = self.expanded_restore.take() {
            let mut next = self.next_split_id;
            self.root = Some(internal_layout_from_state(&state, &mut next));
            self.next_split_id = next;
        }
    }

    fn invalidate_layout(&mut self) {
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn update_splitter_drag(
        &mut self,
        position: Vec2,
        kind: PointerEventKind,
    ) -> Option<(UiDockRegion, f32)> {
        let hovered = self
            .splitters
            .iter()
            .find(|splitter| {
                !matches!(kind, PointerEventKind::Leave | PointerEventKind::Cancel)
                    && rect_contains(splitter.hit, position)
            })
            .copied();
        let hovered_id = hovered.map(|splitter| splitter.split_id);
        if self.hovered_splitter != hovered_id {
            self.hovered_splitter = hovered_id;
            self.dirty = true;
        }
        let drag = match kind {
            PointerEventKind::Down => {
                self.split_drag = hovered.map(|splitter| SplitDrag {
                    split_id: splitter.split_id,
                    axis: splitter.axis,
                    grab: SplitterGrab {
                        pointer_start: splitter.axis.coord(position),
                        ratio_start: splitter.ratio,
                    },
                });
                self.dirty = true;
                return None;
            }
            PointerEventKind::Move => self.split_drag?,
            PointerEventKind::Up => {
                self.dirty = true;
                self.split_drag.take()?
            }
            PointerEventKind::Cancel => {
                self.split_drag = None;
                self.dirty = true;
                return None;
            }
            PointerEventKind::Enter | PointerEventKind::Leave => return None,
        };
        let splitter = self
            .splitters
            .iter()
            .find(|splitter| splitter.split_id == drag.split_id)?;
        let (ratio, size) = drag.axis.dragged_geometry(
            splitter.outer,
            splitter.visual,
            position,
            drag.grab,
            self.style.min_group_size,
        );
        if drag.axis.hit_after_resize(
            splitter.hit,
            position,
            size - drag.axis.coord(splitter.visual.min),
        ) {
            self.hovered_splitter = Some(drag.split_id);
        } else if self.hovered_splitter == Some(drag.split_id) {
            self.hovered_splitter = None;
        }
        if !set_split_ratio(self.root.as_mut()?, drag.split_id, ratio) {
            return None;
        }
        let region = match drag.axis {
            ViewSplitAxis::Horizontal => UiDockRegion::Left,
            ViewSplitAxis::Vertical => UiDockRegion::Top,
        };
        self.invalidate_layout();
        Some((region, size))
    }

    fn update_view_drag(
        &mut self,
        target: WidgetId,
        kind: PointerEventKind,
        position: Vec2,
        copy: bool,
    ) -> ViewDragOutcome {
        match kind {
            PointerEventKind::Down => {
                let Some(group_index) = self.group_index_by_tabs(target) else {
                    return ViewDragOutcome::None;
                };
                if self.groups[group_index]
                    .tabs
                    .close_button_at(position)
                    .is_some()
                {
                    return ViewDragOutcome::None;
                }
                let Some((_, tab)) = self.groups[group_index].tabs.tab_at(position) else {
                    return ViewDragOutcome::None;
                };
                self.view_drag_candidate = Some(ViewDragCandidate {
                    group: self.groups[group_index].key.clone(),
                    tab,
                    origin: position,
                });
                ViewDragOutcome::None
            }
            PointerEventKind::Move => {
                if self.view_drag.is_none()
                    && let Some(candidate) = &self.view_drag_candidate
                    && (position - candidate.origin).length_squared()
                        >= self.style.drag_threshold * self.style.drag_threshold
                {
                    self.view_drag = Some(ViewDrag {
                        group: candidate.group.clone(),
                        tab: candidate.tab,
                        position,
                    });
                }
                if let Some(drag) = &mut self.view_drag {
                    drag.position = position;
                    self.drop_target = self.drop_target_at(position);
                    self.dirty = true;
                }
                ViewDragOutcome::None
            }
            PointerEventKind::Up => {
                if self.view_drag.is_none()
                    && let Some(candidate) = &self.view_drag_candidate
                    && (position - candidate.origin).length_squared()
                        >= self.style.drag_threshold * self.style.drag_threshold
                {
                    self.view_drag = Some(ViewDrag {
                        group: candidate.group.clone(),
                        tab: candidate.tab,
                        position,
                    });
                    self.drop_target = self.drop_target_at(position);
                }
                let drag = self.view_drag.take();
                let target = self.drop_target.take();
                let outcome = match (drag, target) {
                    (Some(drag), Some(target)) if copy => {
                        if let Some(view) = self.view_key_for_tab(&drag.group, drag.tab) {
                            self.pending_transfer = Some(ViewTransferRequest {
                                kind: ViewTransferKind::Copy,
                                view,
                                source_group: drag.group,
                                target_group: Some(target.group),
                                direction: target.direction,
                                index: target.index,
                            });
                            ViewDragOutcome::TransferRequested
                        } else {
                            ViewDragOutcome::None
                        }
                    }
                    (Some(drag), Some(target)) => {
                        if self.perform_drop(drag, target) {
                            ViewDragOutcome::Moved
                        } else {
                            ViewDragOutcome::None
                        }
                    }
                    (Some(drag), None) if !rect_contains(self.bounds, position) => {
                        if let Some(view) = self.view_key_for_tab(&drag.group, drag.tab) {
                            self.pending_transfer = Some(ViewTransferRequest {
                                kind: ViewTransferKind::Float,
                                view,
                                source_group: drag.group,
                                target_group: None,
                                direction: ViewDropDirection::Center,
                                index: 0,
                            });
                            ViewDragOutcome::TransferRequested
                        } else {
                            ViewDragOutcome::None
                        }
                    }
                    _ => ViewDragOutcome::None,
                };
                self.view_drag_candidate = None;
                self.dirty = true;
                outcome
            }
            PointerEventKind::Cancel => {
                self.view_drag_candidate = None;
                self.view_drag = None;
                self.drop_target = None;
                self.dirty = true;
                ViewDragOutcome::None
            }
            PointerEventKind::Enter | PointerEventKind::Leave => ViewDragOutcome::None,
        }
    }

    fn view_key_for_tab(&self, group: &str, tab: TabId) -> Option<String> {
        let index = self.group_index(group)?;
        self.groups[index]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == tab)
            .and_then(TabPage::key)
            .map(str::to_owned)
    }

    fn view_title_for_tab(&self, group: &str, tab: TabId) -> Option<&str> {
        let index = self.group_index(group)?;
        self.groups[index]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == tab)
            .map(TabPage::title)
    }

    fn view_icon_for_tab(&self, group: &str, tab: TabId) -> Option<&IconRef> {
        self.groups[self.group_index(group)?]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == tab)
            .and_then(TabPage::icon)
    }

    fn drop_target_at(&self, position: Vec2) -> Option<ViewDropTarget> {
        let group = self
            .groups
            .iter()
            .find(|group| rect_contains(group.bounds, position))?;
        if rect_contains(group.tabs.tab_bar_bounds(), position) {
            let index = group
                .tabs
                .tab_at(position)
                .map(|(index, _)| index)
                .unwrap_or(group.tabs.len());
            return Some(ViewDropTarget {
                group: group.key.clone(),
                direction: ViewDropDirection::Center,
                index,
                bounds: group.tabs.tab_bar_bounds(),
            });
        }
        let bounds = group.tabs.content_bounds();
        if !rect_contains(bounds, position) {
            return None;
        }
        let nx = ((position.x - bounds.min.x) / bounds.width().max(1.0)).clamp(0.0, 1.0);
        let ny = ((position.y - bounds.min.y) / bounds.height().max(1.0)).clamp(0.0, 1.0);
        let candidates = [
            (nx, ViewDropDirection::Left),
            (1.0 - nx, ViewDropDirection::Right),
            (ny, ViewDropDirection::Top),
            (1.0 - ny, ViewDropDirection::Bottom),
        ];
        let (distance, direction) = candidates
            .into_iter()
            .min_by(|left, right| left.0.total_cmp(&right.0))?;
        let direction = if distance <= 0.25 {
            direction
        } else {
            ViewDropDirection::Center
        };
        let drop_bounds = drop_bounds(bounds, direction);
        Some(ViewDropTarget {
            group: group.key.clone(),
            direction,
            index: group.tabs.len(),
            bounds: drop_bounds,
        })
    }

    fn perform_drop(&mut self, drag: ViewDrag, target: ViewDropTarget) -> bool {
        let Some(source_index) = self.group_index(&drag.group) else {
            return false;
        };
        let view_key = self.groups[source_index]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == drag.tab)
            .and_then(TabPage::key)
            .map(str::to_owned);
        let Some(view_key) = view_key else {
            return false;
        };
        if target.direction == ViewDropDirection::Center {
            return self.move_view(&view_key, &target.group, target.index);
        }
        if drag.group == target.group && self.groups[source_index].tabs.len() <= 1 {
            return false;
        }
        let Some(page) = self.groups[source_index].tabs.take_page(drag.tab) else {
            return false;
        };
        let source_empty = self.groups[source_index].tabs.is_empty();
        if source_empty && drag.group != target.group {
            self.remove_empty_group(&drag.group);
        }
        let new_group = self.allocate_group_key();
        if !self.split_group(&target.group, &new_group, target.direction, 0.5) {
            if let Some(index) = self.group_index(&drag.group) {
                self.groups[index].tabs.push_page(page);
            }
            return false;
        }
        let index = self.group_index(&new_group).unwrap();
        self.groups[index].tabs.push_page(page);
        self.active_group = Some(new_group);
        self.invalidate_layout();
        true
    }

    fn children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for group in &self.groups {
            if group.bounds.width() > 0.0 && group.bounds.height() > 0.0 {
                visitor(&group.tabs);
            }
        }
    }

    fn children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for group in &mut self.groups {
            if group.bounds.width() > 0.0 && group.bounds.height() > 0.0 {
                visitor(&mut group.tabs);
            }
        }
    }

    fn all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for group in &self.groups {
            visitor(&group.tabs);
        }
    }

    fn all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for group in &mut self.groups {
            visitor(&mut group.tabs);
        }
    }

    fn cancel_interactions(&mut self) {
        self.split_drag = None;
        self.view_drag_candidate = None;
        self.view_drag = None;
        self.drop_target = None;
        self.hovered_splitter = None;
        self.dirty = true;
    }
}

impl Default for WorkbenchViewGrid {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for WorkbenchViewGrid {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if let (Some(drag), Some(descriptor)) = (&self.view_drag, self.overlay_descriptor())
            && let Some(icon) = self.view_icon_for_tab(&drag.group, drag.tab)
        {
            collector.request(
                icon,
                Rect::from_min_max(
                    descriptor.bounds.min + Vec2::new(7.0, 7.0),
                    descriptor.bounds.min + Vec2::new(23.0, 23.0),
                ),
            );
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.splitters.clear();
        let mut placements = Vec::new();
        if let Some(group) = self
            .transient_maximized_group
            .as_ref()
            .or(self.maximized_group.as_ref())
        {
            placements.push((group.clone(), self.bounds));
        } else if let Some(root) = &self.root {
            compute_layout(
                root,
                self.bounds,
                &self.style,
                &mut placements,
                &mut self.splitters,
            );
        }
        // Arrange each group once at its final bounds. An active group's
        // temporary zero layout would cancel captured child gestures before
        // restoring the same viewport later in this layout pass.
        for group in &mut self.groups {
            if let Some((_, bounds)) = placements.iter().find(|(key, _)| key == &group.key) {
                group.bounds = *bounds;
                group.tabs.layout(bounds.min, bounds.size());
            } else {
                group.bounds = zero_rect();
                group.tabs.layout(origin, Vec2::ZERO);
            }
        }
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        for group in &self.groups {
            if group.bounds.width() > 0.0 && group.bounds.height() > 0.0 {
                renderer.render_widget(&group.tabs);
            }
        }
        for splitter in &self.splitters {
            let color = if self
                .split_drag
                .is_some_and(|drag| drag.split_id == splitter.split_id)
            {
                self.style.splitter_active
            } else if self.hovered_splitter == Some(splitter.split_id) {
                self.style.splitter_hover
            } else {
                self.style.border
            };
            renderer.draw_rect(splitter.visual, Some(color), None);
        }
        if let Some(target) = &self.drop_target {
            renderer.draw_rect(
                target.bounds,
                Some(self.style.drop_background),
                Some(StrokeStyle::new(self.style.drop_border, 2.0)),
            );
        }
    }

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let drag = self.view_drag.as_ref()?;
        let title = self
            .view_title_for_tab(&drag.group, drag.tab)
            .unwrap_or("View");
        let width = (title.chars().count() as f32 * 7.0 + 42.0).clamp(120.0, 280.0);
        Some(OverlayDescriptor {
            kind: OverlayKind::DragPreview,
            bounds: Rect::from_min_max(
                drag.position + Vec2::new(14.0, 14.0),
                drag.position + Vec2::new(14.0 + width, 44.0),
            ),
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        })
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        let (Some(drag), Some(descriptor)) = (&self.view_drag, self.overlay_descriptor()) else {
            return;
        };
        let title = self
            .view_title_for_tab(&drag.group, drag.tab)
            .unwrap_or("View");
        let ghost = descriptor.bounds;
        renderer.draw_rounded_rect(
            ghost,
            CornerRadii::same(5.0),
            Some(self.style.tabs.active_tab_color),
            Some(StrokeStyle::new(self.style.drop_border, 1.0)),
        );
        if let Some(icon) = self.view_icon_for_tab(&drag.group, drag.tab) {
            renderer.draw_icon(
                icon,
                Rect::from_min_max(
                    ghost.min + Vec2::new(7.0, 7.0),
                    ghost.min + Vec2::new(23.0, 23.0),
                ),
                self.style.tabs.active_text_color,
            );
        } else {
            let icon = Rect::from_min_max(
                ghost.min + Vec2::new(9.0, 9.0),
                ghost.min + Vec2::new(20.0, 20.0),
            );
            renderer.draw_rect(
                icon,
                None,
                Some(StrokeStyle::new(self.style.tabs.active_text_color, 1.0)),
            );
        }
        renderer.draw_text(
            ghost.min + Vec2::new(27.0, 9.0),
            title,
            self.style.tabs.active_text_color,
            self.style.tabs.font_size,
            Some((ghost.width() - 34.0).max(0.0)),
        );
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target)
            && (self.view_drag.is_some() || self.view_drag_candidate.is_some())
            && let UiEventKind::Wheel(wheel) = &event.kind
            && self.groups.iter().any(|group| {
                group.bounds.width() > 0.0
                    && group.bounds.height() > 0.0
                    && rect_contains(group.tabs.tab_bar_bounds(), wheel.position)
            })
        {
            // Keep the drag's tab geometry and cached insertion target together.
            ctx.stop_propagation();
            return;
        }
        if ctx.phase() == UiEventPhase::Capture
            && let UiEventKind::Focus(focus) = &event.kind
            && focus.kind == UiFocusEventKind::In
        {
            // UiScene announces pointer focus before PointerDown. The pointer
            // path below handles group activation and inactive-tab selection,
            // so this focus hop must not activate the old selected tab first.
            if focus.origin != FocusOrigin::Pointer
                && let Some(index) = self.groups.iter().position(|group| {
                    group.tabs.id() == ctx.target() || ctx.path().contains(&group.tabs.id())
                })
            {
                self.emit_group_activation(index, ctx);
            }
            return;
        }
        if matches!(
            &event.kind,
            UiEventKind::Key(key) if key.key == UiKey::Escape
        ) || matches!(
            &event.kind,
            UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out
        ) {
            self.cancel_interactions();
            ctx.request_paint();
            return;
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        if pointer.button != PointerButton::Primary {
            return;
        }
        // Group activation is a semantic selection even when its selected tab
        // does not change. Capture catches clicks consumed by content controls.
        // An inactive tab already emits its own SelectionChanged on release.
        if matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target)
            && pointer.kind == PointerEventKind::Down
            && !self
                .splitters
                .iter()
                .any(|splitter| rect_contains(splitter.hit, pointer.position))
            && let Some(index) = self.groups.iter().position(|group| {
                group.bounds.width() > 0.0
                    && group.bounds.height() > 0.0
                    && rect_contains(group.bounds, pointer.position)
            })
            && self.active_group.as_deref() != Some(self.groups[index].key.as_str())
        {
            let group = &self.groups[index];
            let tab_will_select = group
                .tabs
                .tab_at(pointer.position)
                .is_some_and(|(_, tab)| group.tabs.active() != Some(tab));
            if !tab_will_select && group.tabs.close_button_at(pointer.position).is_none() {
                self.emit_group_activation(index, ctx);
            }
        }
        if ctx.phase() == UiEventPhase::Bubble
            && pointer.kind == PointerEventKind::Up
            && self.view_drag.is_none()
            && let Some(index) = self.group_index_by_tabs(ctx.target())
            && self.groups[index]
                .tabs
                .close_button_at(pointer.position)
                .is_none()
            && self.groups[index]
                .tabs
                .tab_at(pointer.position)
                .is_some_and(|(_, tab)| self.groups[index].tabs.active() == Some(tab))
            && self.active_group.as_deref() != Some(self.groups[index].key.as_str())
        {
            // The tab's selection action already names this view; only mirror
            // its group here, without producing a second selection action.
            self.active_group = Some(self.groups[index].key.clone());
            self.dirty = true;
            ctx.request_paint();
        }
        let view_drag_owns_pointer = self.view_drag.is_some()
            || (self.view_drag_candidate.is_some()
                && matches!(
                    pointer.kind,
                    PointerEventKind::Move | PointerEventKind::Cancel
                ))
            || (ctx.phase() == UiEventPhase::Target
                && self.view_drag_candidate.is_some()
                && pointer.kind == PointerEventKind::Up);
        if view_drag_owns_pointer
            && matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target)
        {
            self.hovered_splitter = None;
            self.split_drag = None;
            self.dirty = true;
            match self.update_view_drag(
                ctx.target(),
                pointer.kind,
                pointer.position,
                pointer.modifiers.alt,
            ) {
                ViewDragOutcome::Moved => {
                    ctx.release_pointer();
                    ctx.request_layout();
                    let value = self
                        .active_group
                        .clone()
                        .unwrap_or_else(|| "unknown".to_owned());
                    ctx.emit_action_value(UiActionKind::Moved, UiActionValue::Text(value));
                }
                ViewDragOutcome::TransferRequested => {
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.emit_action_value(
                        UiActionKind::Custom,
                        UiActionValue::Text("view-transfer-requested".to_owned()),
                    );
                }
                ViewDragOutcome::None => {
                    if self.view_drag.is_some() {
                        ctx.capture_pointer();
                    } else if matches!(
                        pointer.kind,
                        PointerEventKind::Up | PointerEventKind::Cancel
                    ) {
                        ctx.release_pointer();
                    }
                    ctx.request_paint();
                }
            }
            ctx.set_cursor_icon(CursorIcon::Default);
            ctx.stop_propagation();
            return;
        }
        if ctx.phase() == UiEventPhase::Bubble
            && self.split_drag.is_none()
            && self.hovered_splitter.is_some()
            && matches!(
                pointer.kind,
                PointerEventKind::Move | PointerEventKind::Leave | PointerEventKind::Cancel
            )
        {
            let previous = self.hovered_splitter;
            self.hovered_splitter = if pointer.kind == PointerEventKind::Move {
                self.splitters
                    .iter()
                    .find(|splitter| rect_contains(splitter.hit, pointer.position))
                    .map(|splitter| splitter.split_id)
            } else {
                None
            };
            if self.hovered_splitter != previous {
                self.dirty = true;
                ctx.request_paint();
            }
        }
        if ctx.phase() == UiEventPhase::Target
            && (self.split_drag.is_some()
                || self
                    .splitters
                    .iter()
                    .any(|splitter| rect_contains(splitter.hit, pointer.position)))
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
            if let Some((region, size)) = self.update_splitter_drag(pointer.position, pointer.kind)
            {
                ctx.request_layout();
                ctx.emit_action_value(
                    UiActionKind::Resized,
                    UiActionValue::DockSize { region, size },
                );
            } else {
                ctx.request_paint();
            }
            ctx.set_cursor_icon(
                match self.split_drag.map(|drag| drag.axis).or_else(|| {
                    self.splitters
                        .iter()
                        .find(|splitter| Some(splitter.split_id) == self.hovered_splitter)
                        .map(|splitter| splitter.axis)
                }) {
                    Some(ViewSplitAxis::Horizontal) => CursorIcon::EwResize,
                    Some(ViewSplitAxis::Vertical) => CursorIcon::NsResize,
                    None => CursorIcon::Default,
                },
            );
        } else if ctx.phase() == UiEventPhase::Bubble {
            match self.update_view_drag(
                ctx.target(),
                pointer.kind,
                pointer.position,
                pointer.modifiers.alt,
            ) {
                ViewDragOutcome::Moved => {
                    ctx.request_layout();
                    let value = self
                        .active_group
                        .clone()
                        .unwrap_or_else(|| "unknown".to_owned());
                    ctx.emit_action_value(UiActionKind::Moved, UiActionValue::Text(value));
                }
                ViewDragOutcome::TransferRequested => {
                    ctx.request_paint();
                    ctx.emit_action_value(
                        UiActionKind::Custom,
                        UiActionValue::Text("view-transfer-requested".to_owned()),
                    );
                }
                ViewDragOutcome::None
                    if self.view_drag.is_some() || self.view_drag_candidate.is_some() =>
                {
                    ctx.request_paint();
                }
                ViewDragOutcome::None => {}
            }
        }
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.split_drag.is_some()
            || self
                .splitters
                .iter()
                .any(|splitter| rect_contains(splitter.hit, position))
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.groups.iter().any(|group| group.tabs.is_dirty())
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for group in &mut self.groups {
            group.tabs.mark_clean();
        }
    }

    // Raw group slots avoid a filtering allocation or an unbounded pre-scan.
    // Inactive groups are holes; the caller reserves every slot before lookup.
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(self.groups.len())
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.groups
            .get(index)
            .filter(|group| group.bounds.width() > 0. && group.bounds.height() > 0.)
            .map(|group| &group.tabs as &dyn Widget)
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        self.groups
            .get_mut(index)
            .filter(|group| group.bounds.width() > 0. && group.bounds.height() > 0.)
            .map(|group| &mut group.tabs as &mut dyn Widget)
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.children_mut(visitor);
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.all_children(visitor);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.all_children_mut(visitor);
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        if self.theme_managed {
            self.style = WorkbenchViewGridStyle::from_theme(theme);
            for group in &mut self.groups {
                *group.tabs.style_mut() = self.style.tabs;
            }
            self.invalidate_layout();
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn apply_content_theme(widget: &mut dyn Widget, theme: &Theme) {
    widget.apply_theme(theme);
    widget.visit_all_children_mut(&mut |child| apply_content_theme(child, theme));
}

fn compute_layout(
    node: &ViewLayoutNode,
    bounds: Rect,
    style: &WorkbenchViewGridStyle,
    groups: &mut Vec<(String, Rect)>,
    splitters: &mut Vec<ViewSplitter>,
) {
    match node {
        ViewLayoutNode::Group(group) => groups.push((group.clone(), bounds)),
        ViewLayoutNode::Split {
            id,
            axis,
            ratio,
            first,
            second,
        } => {
            let splitter_size = style.splitter_size.max(0.0);
            match axis {
                ViewSplitAxis::Horizontal => {
                    let available = (bounds.width() - splitter_size).max(0.0);
                    let first_width = available * ratio.clamp(0.0, 1.0);
                    let visual = Rect::from_min_max(
                        Vec2::new(bounds.min.x + first_width, bounds.min.y),
                        Vec2::new(bounds.min.x + first_width + splitter_size, bounds.max.y),
                    );
                    let first_bounds =
                        Rect::from_min_max(bounds.min, Vec2::new(visual.min.x, bounds.max.y));
                    let second_bounds =
                        Rect::from_min_max(Vec2::new(visual.max.x, bounds.min.y), bounds.max);
                    splitters.push(ViewSplitter {
                        ratio: *ratio,
                        split_id: *id,
                        axis: *axis,
                        outer: bounds,
                        visual,
                        hit: expand_horizontal(visual, style.splitter_hit_extend),
                    });
                    compute_layout(first, first_bounds, style, groups, splitters);
                    compute_layout(second, second_bounds, style, groups, splitters);
                }
                ViewSplitAxis::Vertical => {
                    let available = (bounds.height() - splitter_size).max(0.0);
                    let first_height = available * ratio.clamp(0.0, 1.0);
                    let visual = Rect::from_min_max(
                        Vec2::new(bounds.min.x, bounds.min.y + first_height),
                        Vec2::new(bounds.max.x, bounds.min.y + first_height + splitter_size),
                    );
                    let first_bounds =
                        Rect::from_min_max(bounds.min, Vec2::new(bounds.max.x, visual.min.y));
                    let second_bounds =
                        Rect::from_min_max(Vec2::new(bounds.min.x, visual.max.y), bounds.max);
                    splitters.push(ViewSplitter {
                        ratio: *ratio,
                        split_id: *id,
                        axis: *axis,
                        outer: bounds,
                        visual,
                        hit: expand_vertical(visual, style.splitter_hit_extend),
                    });
                    compute_layout(first, first_bounds, style, groups, splitters);
                    compute_layout(second, second_bounds, style, groups, splitters);
                }
            }
        }
    }
}

fn split_layout_group(
    node: &mut ViewLayoutNode,
    target: &str,
    new_group: &str,
    direction: ViewDropDirection,
    ratio: f32,
    id: u64,
) -> bool {
    match node {
        ViewLayoutNode::Group(group) if group == target => {
            let target_node = ViewLayoutNode::Group(target.to_owned());
            let new_node = ViewLayoutNode::Group(new_group.to_owned());
            let (axis, first, second) = match direction {
                ViewDropDirection::Left => (ViewSplitAxis::Horizontal, new_node, target_node),
                ViewDropDirection::Right => (ViewSplitAxis::Horizontal, target_node, new_node),
                ViewDropDirection::Top => (ViewSplitAxis::Vertical, new_node, target_node),
                ViewDropDirection::Bottom => (ViewSplitAxis::Vertical, target_node, new_node),
                ViewDropDirection::Center => return false,
            };
            *node = ViewLayoutNode::Split {
                id,
                axis,
                ratio,
                first: Box::new(first),
                second: Box::new(second),
            };
            true
        }
        ViewLayoutNode::Split { first, second, .. } => {
            split_layout_group(first, target, new_group, direction, ratio, id)
                || split_layout_group(second, target, new_group, direction, ratio, id)
        }
        ViewLayoutNode::Group(_) => false,
    }
}

fn remove_group_from_layout(node: ViewLayoutNode, key: &str) -> Option<ViewLayoutNode> {
    match node {
        ViewLayoutNode::Group(group) => (group != key).then_some(ViewLayoutNode::Group(group)),
        ViewLayoutNode::Split {
            id,
            axis,
            ratio,
            first,
            second,
        } => {
            let first = remove_group_from_layout(*first, key);
            let second = remove_group_from_layout(*second, key);
            match (first, second) {
                (Some(first), Some(second)) => Some(ViewLayoutNode::Split {
                    id,
                    axis,
                    ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (Some(node), None) | (None, Some(node)) => Some(node),
                (None, None) => None,
            }
        }
    }
}

fn set_split_ratio(node: &mut ViewLayoutNode, split_id: u64, ratio: f32) -> bool {
    match node {
        ViewLayoutNode::Split {
            id,
            ratio: current,
            first,
            second,
            ..
        } => {
            if *id == split_id {
                if (*current - ratio).abs() > f32::EPSILON {
                    *current = ratio;
                    return true;
                }
                false
            } else {
                set_split_ratio(first, split_id, ratio) || set_split_ratio(second, split_id, ratio)
            }
        }
        ViewLayoutNode::Group(_) => false,
    }
}

fn expand_group_path(node: &mut ViewLayoutNode, group: &str, amount: f32) -> bool {
    match node {
        ViewLayoutNode::Group(key) => key == group,
        ViewLayoutNode::Split {
            ratio,
            first,
            second,
            ..
        } => {
            if layout_contains_group(first, group) {
                *ratio = amount;
                expand_group_path(first, group, amount)
            } else if layout_contains_group(second, group) {
                *ratio = 1.0 - amount;
                expand_group_path(second, group, amount)
            } else {
                false
            }
        }
    }
}

fn layout_contains_group(node: &ViewLayoutNode, group: &str) -> bool {
    match node {
        ViewLayoutNode::Group(key) => key == group,
        ViewLayoutNode::Split { first, second, .. } => {
            layout_contains_group(first, group) || layout_contains_group(second, group)
        }
    }
}

fn internal_layout_from_state(state: &ViewLayoutState, next_id: &mut u64) -> ViewLayoutNode {
    match state {
        ViewLayoutState::Group { group } => ViewLayoutNode::Group(group.clone()),
        ViewLayoutState::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let id = *next_id;
            *next_id += 1;
            ViewLayoutNode::Split {
                id,
                axis: *axis,
                ratio: normalize_ratio(*ratio),
                first: Box::new(internal_layout_from_state(first, next_id)),
                second: Box::new(internal_layout_from_state(second, next_id)),
            }
        }
    }
}

fn drop_bounds(bounds: Rect, direction: ViewDropDirection) -> Rect {
    match direction {
        ViewDropDirection::Center => bounds,
        ViewDropDirection::Left => Rect::from_min_max(
            bounds.min,
            Vec2::new(bounds.min.x + bounds.width() * 0.5, bounds.max.y),
        ),
        ViewDropDirection::Right => Rect::from_min_max(
            Vec2::new(bounds.min.x + bounds.width() * 0.5, bounds.min.y),
            bounds.max,
        ),
        ViewDropDirection::Top => Rect::from_min_max(
            bounds.min,
            Vec2::new(bounds.max.x, bounds.min.y + bounds.height() * 0.5),
        ),
        ViewDropDirection::Bottom => Rect::from_min_max(
            Vec2::new(bounds.min.x, bounds.min.y + bounds.height() * 0.5),
            bounds.max,
        ),
    }
}

fn normalize_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0.1, 0.9)
    } else {
        0.5
    }
}

fn expand_horizontal(rect: Rect, amount: f32) -> Rect {
    Rect::from_min_max(
        Vec2::new(rect.min.x - amount.max(0.0), rect.min.y),
        Vec2::new(rect.max.x + amount.max(0.0), rect.max.y),
    )
}

fn expand_vertical(rect: Rect, amount: f32) -> Rect {
    Rect::from_min_max(
        Vec2::new(rect.min.x, rect.min.y - amount.max(0.0)),
        Vec2::new(rect.max.x, rect.max.y + amount.max(0.0)),
    )
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use eui::{
        Label, PointerState, SemanticsAction, SemanticsActionRequest, UiInput, UiRuntime, UiScene,
    };

    use super::*;

    #[test]
    fn refresh_audit_hiding_a_dragged_split_cancels_its_sash_before_reshowing() {
        let mut split = WorkbenchSplitView::new(
            Box::new(Label::new("primary")),
            Box::new(Label::new("secondary")),
            ViewSplitAxis::Horizontal,
        );
        split.set_split_visible(true);
        let id = split.id();
        let mut scene = UiScene::new(split);
        let size = Vec2::new(640., 300.);
        scene.update(size, UiInput::default());
        let start = scene
            .with_widget(id, |widget| {
                let split = widget
                    .as_any()
                    .downcast_ref::<WorkbenchSplitView>()
                    .unwrap();
                (split.splitter.min + split.splitter.max) * 0.5
            })
            .unwrap();
        let pointer = |position, pressed, released| UiInput {
            pointer: Some(PointerState {
                position,
                pressed,
                released,
            }),
            ..Default::default()
        };
        scene.update(
            size,
            UiInput {
                pointer_pressed: true,
                ..pointer(start, true, false)
            },
        );
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchSplitView>()
                .unwrap()
                .set_split_visible(false);
        });
        scene.update(size, pointer(start + Vec2::new(10., 0.), true, false));
        scene.update(size, pointer(start + Vec2::new(10., 0.), false, true));
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchSplitView>()
                .unwrap()
                .set_split_visible(true);
        });
        let shown = scene.update(size, pointer(Vec2::new(120., 100.), false, false));
        assert!(
            !shown
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Resized)
        );
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<WorkbenchSplitView>()
                .unwrap()
                .ratio()),
            Some(0.5)
        );
        let start = scene
            .with_widget(id, |widget| {
                let split = widget
                    .as_any()
                    .downcast_ref::<WorkbenchSplitView>()
                    .unwrap();
                assert!(split.splitter_grab.is_none());
                (split.splitter.min + split.splitter.max) * 0.5
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer_pressed: true,
                ..pointer(start, true, false)
            },
        );
        let moved = scene.update(size, pointer(start + Vec2::new(80., 0.), true, false));
        assert!(
            moved
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Resized)
        );
    }

    #[test]
    fn group_and_pane_splitters_apply_release_position_without_a_move() {
        let size = Vec2::new(900., 600.);
        let mut split = WorkbenchSplitView::new(
            Box::new(Label::new("first")),
            Box::new(Label::new("second")),
            ViewSplitAxis::Horizontal,
        );
        split.set_split_visible(true);
        let mut group = UiScene::new(two_group_grid());
        let mut pane = UiScene::new(split);
        group.update(size, UiInput::default());
        pane.update(size, UiInput::default());
        let group_center = |scene: &UiScene| {
            let grid = scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap();
            (grid.splitters[0].visual.min + grid.splitters[0].visual.max) * 0.5
        };
        let pane_center = |scene: &UiScene| {
            let split = scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchSplitView>()
                .unwrap();
            (split.splitter.min + split.splitter.max) * 0.5
        };
        let pointer = |position, down, pressed, released| UiInput {
            pointer: Some(PointerState {
                position,
                pressed,
                released,
            }),
            pointer_pressed: down,
            ..Default::default()
        };
        for (scene, center) in [
            (&mut group, group_center as fn(&UiScene) -> Vec2),
            (&mut pane, pane_center),
        ] {
            let start = center(scene);
            // A held move without a Down on the separator belongs to another gesture.
            scene.update(size, pointer(start, false, true, false));
            scene.update(size, pointer(start + Vec2::new(2., 0.), false, true, false));
            assert_eq!(center(scene), start);
            let target = start + Vec2::new(80., 0.);
            scene.update(size, pointer(target, false, false, true));
            assert_eq!(center(scene), start);
            scene.update(size, pointer(start, true, true, false));
            let ended = scene.update(size, pointer(target, false, false, true));
            assert_eq!(
                ended
                    .actions
                    .iter()
                    .filter(|action| action.kind == UiActionKind::Resized)
                    .count(),
                1
            );
            assert!((center(scene).x - target.x).abs() < 0.01);
            assert_eq!(ended.cursor_icon, Some(CursorIcon::EwResize));
            scene.update(size, pointer(target, true, true, false));
            let past_limit = Vec2::new(size.x - 1., target.y);
            let clamped = scene.update(size, pointer(past_limit, false, false, true));
            assert!(center(scene).x < past_limit.x - 10.);
            assert_eq!(clamped.cursor_icon, Some(CursorIcon::Default));
        }
    }

    #[test]
    fn refresh_audit_repeated_pin_and_activation_preserve_order_and_clean_state() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view("main", view("a").pinned(true));
        grid.add_view("main", view("b").pinned(true));
        grid.set_active_view("main", "a");
        grid.layout(Vec2::ZERO, Vec2::new(640., 300.));
        grid.mark_clean();
        let before = grid.snapshot();
        assert!(grid.pin_view("a", true));
        assert_eq!(
            grid.snapshot(),
            before,
            "same pinned value must not reorder pages"
        );
        assert_eq!(grid.invalidation(), WidgetInvalidation::Clean);
        assert!(grid.set_active_view("main", "a"));
        assert_eq!(grid.invalidation(), WidgetInvalidation::Clean);
        assert!(grid.pin_view("a", false));
        assert_eq!(grid.invalidation(), WidgetInvalidation::Layout);
    }

    #[test]
    fn refresh_audit_repeated_split_projection_preserves_layout_and_mesh() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view(
            "main",
            view("split").split_with(Box::new(Label::new("secondary")), ViewSplitAxis::Horizontal),
        );
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        let size = Vec2::new(640., 300.);
        scene.update(size, UiInput::default());
        for (visible, expected_layouts) in [(false, 0), (true, 1), (true, 0)] {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                assert!(
                    widget
                        .as_any_mut()
                        .downcast_mut::<WorkbenchViewGrid>()
                        .unwrap()
                        .set_split_in_group("split", visible)
                );
            });
            let frame = scene.update(size, UiInput::default());
            assert_eq!(frame.timings.layout_passes, expected_layouts);
            if expected_layouts == 0 {
                assert!(frame.timings.base_mesh_reused);
            }
        }
    }

    #[cfg(feature = "retainer")]
    #[test]
    fn refresh_audit_hidden_split_suspends_frames_and_restores_current_content() {
        let content = eui::Button::new("before");
        let content_id = content.id();
        let mut secondary = eui::widgets::RetainerPanel::new(Box::new(content));
        secondary.set_update_mode(eui::widgets::RetainerUpdateMode::Always);
        let split = WorkbenchSplitView::new(
            Box::new(Label::new("primary")),
            Box::new(secondary),
            ViewSplitAxis::Horizontal,
        );
        let id = split.id();
        let mut scene = UiScene::new(split);
        let size = Vec2::new(640., 300.);
        scene.update(size, UiInput::default());
        assert!(
            !scene.needs_frame(),
            "unpainted secondary must not drive visible frames"
        );
        assert!(
            scene.with_widget(content_id, Widget::bounds).is_some(),
            "hidden identity remains addressable"
        );
        scene.with_widget_mut_preserving_structure(content_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_label("latest");
        });
        for _ in 0..3 {
            let frame = scene.update(size, UiInput::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(!frame.animations_active);
        }
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchSplitView>()
                .unwrap()
                .set_split_visible(true);
        });
        let shown = scene.update(size, UiInput::default());
        assert_eq!(shown.timings.layout_passes, 1);
        assert!(shown.animations_active);
        assert!(
            scene
                .with_widget(content_id, Widget::bounds)
                .unwrap()
                .width()
                > 0.
        );
        assert_eq!(
            scene.with_widget(content_id, |widget| widget
                .as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .label()
                .to_owned()),
            Some("latest".into())
        );
        scene.request_focus(content_id);
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(content_id));
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchSplitView>()
                .unwrap()
                .set_split_visible(false);
        });
        scene.update(size, UiInput::default());
        assert_ne!(scene.focused_widget(), Some(content_id));
        assert!(!scene.needs_frame());
    }

    #[test]
    fn active_view_relayout_preserves_captured_tool_drag_but_hidden_group_cancels() {
        use crate::{FloatingToolPanel, FloatingToolPanelAction, ImageViewport, ViewportTools};
        let tools = ViewportTools::new(
            Box::new(ImageViewport::new(
                cell_graphics::paint_image::ExternalImageId::new(),
            )),
            Box::new(eui::Button::new("Tool")),
        )
        .unwrap();
        let panel = tools.panel_id();
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view(
            "main",
            WorkbenchView::new("tools", "Tools", Box::new(tools)),
        );
        grid.split_group("main", "other", ViewDropDirection::Right, 0.5);
        grid.add_view(
            "other",
            WorkbenchView::new("other", "Other", Box::new(Label::new("Other"))),
        );
        grid.toggle_maximize_group("main");
        let grid_id = grid.id();
        let mut scene = UiScene::new(grid);
        let size = Vec2::new(900., 600.);
        scene.update(size, UiInput::default());
        let handle = scene
            .with_widget(panel, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<FloatingToolPanel>()
                    .unwrap()
                    .handle_bounds()
            })
            .unwrap();
        let start = (handle.min + handle.max) * 0.5;
        let pointer = |position: Vec2, pressed: bool, released: bool| UiInput {
            pointer: Some(PointerState {
                position,
                pressed: !released,
                released,
            }),
            pointer_pressed: pressed,
            ..Default::default()
        };
        let mut actions = scene.update(size, pointer(start, true, false)).actions;
        actions.extend(
            scene
                .update(size, pointer(start + Vec2::new(30., 40.), false, false))
                .actions,
        );
        actions.extend(
            scene
                .update(size, pointer(start + Vec2::new(30., 40.), false, true))
                .actions,
        );
        assert_eq!(
            actions
                .iter()
                .filter(|action| matches!(
                    FloatingToolPanelAction::from_ui(action, panel),
                    Some(FloatingToolPanelAction::Committed(_))
                ))
                .count(),
            1
        );
        assert!(actions.iter().all(|action| !matches!(
            FloatingToolPanelAction::from_ui(action, panel),
            Some(FloatingToolPanelAction::Cancelled)
        )));
        let saved = scene
            .with_widget(panel, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<FloatingToolPanel>()
                    .unwrap()
                    .snapshot()
            })
            .unwrap();
        let handle = scene
            .with_widget(panel, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<FloatingToolPanel>()
                    .unwrap()
                    .handle_bounds()
            })
            .unwrap();
        let start = (handle.min + handle.max) * 0.5;
        scene.update(size, pointer(start, true, false));
        scene.update(size, pointer(start + Vec2::new(10., 10.), false, false));
        scene.with_widget_mut(grid_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchViewGrid>()
                .unwrap()
                .toggle_maximize_group("other");
        });
        let actions = scene
            .update(size, pointer(start + Vec2::new(15., 15.), false, true))
            .actions;
        assert!(actions.iter().all(|action| !matches!(
            FloatingToolPanelAction::from_ui(action, panel),
            Some(FloatingToolPanelAction::Committed(_))
        )));
        assert_eq!(
            scene
                .with_widget(panel, |widget| widget
                    .as_any()
                    .downcast_ref::<FloatingToolPanel>()
                    .unwrap()
                    .snapshot())
                .unwrap(),
            saved
        );
    }

    #[test]
    fn split_views_added_and_transferred_after_theme_change_inherit_the_destination_theme() {
        let light = Theme::light();
        let dark = Theme::dark();
        let custom = Color32::from_rgb(37, 73, 109);
        let mut input = eui::TextInput::new();
        input.set_text("unsaved split view");
        let input_id = input.id();
        let mut explicit = eui::TextInput::new();
        explicit.style_mut().background = custom;
        let explicit_id = explicit.id();
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        let id = grid.id;
        let mut scene = UiScene::new(grid);
        scene.set_theme(light).unwrap();
        scene
            .with_widget_mut(id, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap();
                assert!(
                    grid.add_view(
                        "main",
                        WorkbenchView::new("split", "Split", Box::new(input))
                            .split_with(Box::new(explicit), ViewSplitAxis::Horizontal)
                    )
                );
                assert!(grid.set_split_in_group("split", true));
                assert!(grid.split_group("main", "right", ViewDropDirection::Right, 0.5));
                assert!(grid.move_view("split", "right", 0));
            })
            .unwrap();
        scene.update(Vec2::new(900.0, 600.0), UiInput::default());
        let wrapper_id = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let group = &grid.groups[grid.group_index("right").unwrap()];
                assert_eq!(
                    group.tabs.style().container.background,
                    Some(light.palette.canvas)
                );
                let split = group.tabs.pages()[0]
                    .content()
                    .as_any()
                    .downcast_ref::<WorkbenchSplitView>()
                    .unwrap();
                assert_eq!(split.style.background, light.palette.canvas);
                assert_eq!(split.primary.id(), input_id);
                assert_eq!(split.secondary.id(), explicit_id);
                split.id()
            })
            .unwrap();
        assert_eq!(
            scene.with_widget(input_id, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                (input.text().to_owned(), input.style().background)
            }),
            Some(("unsaved split view".to_owned(), light.palette.field))
        );

        let detached = scene
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap()
                    .detach_view("split")
                    .unwrap()
            })
            .unwrap();
        let mut destination = WorkbenchViewGrid::new();
        destination.add_group("destination");
        let destination_id = destination.id();
        let mut destination_scene = UiScene::new(destination);
        destination_scene.set_theme(dark).unwrap();
        destination_scene
            .with_widget_mut(destination_id, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap();
                grid.style_mut().background = custom;
                grid.apply_theme(&dark);
                assert!(grid.add_view("destination", detached));
            })
            .unwrap();
        destination_scene.update(Vec2::new(900.0, 600.0), UiInput::default());
        destination_scene
            .with_widget(wrapper_id, |widget| {
                let split = widget
                    .as_any()
                    .downcast_ref::<WorkbenchSplitView>()
                    .unwrap();
                assert_eq!(split.style.background, dark.palette.canvas);
                assert_eq!(split.primary.id(), input_id);
                assert_eq!(split.secondary.id(), explicit_id);
            })
            .unwrap();
        assert_eq!(
            destination_scene.with_widget(input_id, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                (input.text().to_owned(), input.style().background)
            }),
            Some(("unsaved split view".to_owned(), dark.palette.field))
        );
        assert_eq!(
            destination_scene.with_widget(explicit_id, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .style()
                .background),
            Some(custom)
        );
        assert_eq!(
            destination_scene.with_widget(destination_id, |widget| widget
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .style
                .background),
            Some(custom)
        );
    }

    #[test]
    fn registered_view_icon_survives_move_detach_and_reattach_with_content() {
        let icon = IconRef::from_static("test/document");
        let content = Label::new("unsaved document");
        let content_id = content.id();
        let mut grid = WorkbenchViewGrid::new();
        assert!(grid.add_group("main"));
        assert!(
            grid.add_view(
                "main",
                WorkbenchView::new("document", "Document", Box::new(content))
                    .with_icon(icon.clone())
                    .closable(true)
                    .pinned(true)
            )
        );
        assert!(grid.split_group("main", "right", ViewDropDirection::Right, 0.5));
        assert!(grid.move_view("document", "right", 0));
        let (index, tab) = grid.view_location("document").unwrap();
        assert_eq!(
            grid.view_icon_for_tab(&grid.groups[index].key, tab),
            Some(&icon)
        );
        grid.view_drag = Some(ViewDrag {
            group: grid.groups[index].key.clone(),
            tab,
            position: Vec2::new(400.0, 200.0),
        });
        let mut requests =
            IconRequestCollector::new(Rect::from_min_max(Vec2::ZERO, Vec2::new(800.0, 600.0)), 2.0);
        grid.collect_icon_requests(&mut requests);
        assert_eq!(requests.len(), 1);
        grid.view_drag = None;
        let detached = grid.detach_view("document").unwrap();
        assert_eq!(detached.icon, Some(icon.clone()));
        assert_eq!(detached.content.id(), content_id);
        assert!(detached.closable && detached.pinned && !detached.preview);
        let mut other = WorkbenchViewGrid::new();
        assert!(other.add_group("other"));
        assert!(other.add_view("other", detached));
        let page = &other.groups[0].tabs.pages()[0];
        assert_eq!(page.icon(), Some(&icon));
        assert_eq!(page.content().id(), content_id);
    }

    fn view(key: &str) -> WorkbenchView {
        WorkbenchView::new(key, key, Box::new(Label::new(key)))
    }

    fn two_group_grid() -> WorkbenchViewGrid {
        let mut grid = WorkbenchViewGrid::new();
        assert!(grid.add_group("main"));
        assert!(grid.add_view("main", view("a")));
        assert!(grid.add_view("main", view("b")));
        assert!(grid.split_group("main", "right", ViewDropDirection::Right, 0.5));
        assert!(grid.add_view("right", view("c")));
        grid
    }

    fn click_selection_actions(scene: &mut UiScene, position: Vec2) -> Vec<eui::UiAction> {
        let size = Vec2::new(900.0, 600.0);
        let mut actions = scene
            .update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position,
                        pressed: true,
                        released: false,
                    }),
                    pointer_pressed: true,
                    ..UiInput::default()
                },
            )
            .actions;
        actions.extend(
            scene
                .update(
                    size,
                    UiInput {
                        pointer: Some(PointerState {
                            position,
                            pressed: false,
                            released: true,
                        }),
                        ..UiInput::default()
                    },
                )
                .actions,
        );
        actions.retain(|action| action.kind == UiActionKind::SelectionChanged);
        actions
    }

    fn focusable_group_runtime() -> (UiRuntime, WidgetId, WidgetId, WidgetId) {
        let first = eui::Button::new("First content");
        let first_id = first.id();
        let second = eui::Button::new("Second content");
        let second_id = second.id();
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view("main", WorkbenchView::new("a", "a", Box::new(first)));
        grid.split_group("main", "right", ViewDropDirection::Right, 0.5);
        grid.add_view("right", WorkbenchView::new("b", "b", Box::new(second)));
        grid.set_active_view("main", "a");
        let grid_id = grid.id();
        let mut runtime = UiRuntime::new(UiScene::new(grid));
        let size = Vec2::new(900.0, 600.0);
        runtime.update(size);
        runtime.focus_widget(first_id);
        runtime.update(size);
        assert_eq!(runtime.scene().focused_widget(), Some(first_id));
        (runtime, grid_id, first_id, second_id)
    }

    #[test]
    fn focus_widget_in_another_group_emits_one_grid_selection() {
        let (mut runtime, grid_id, _, second_id) = focusable_group_runtime();
        runtime.focus_widget(second_id);
        let frame = runtime.update(Vec2::new(900.0, 600.0));
        let selection = frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::SelectionChanged)
            .collect::<Vec<_>>();
        assert_eq!(selection.len(), 1);
        assert_eq!(selection[0].source, grid_id);
        assert!(matches!(
            &selection[0].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "b"
        ));
        assert_eq!(runtime.scene().focused_widget(), Some(second_id));
        let grid = runtime
            .scene()
            .root()
            .as_any()
            .downcast_ref::<WorkbenchViewGrid>()
            .unwrap();
        assert_eq!(grid.active_group_key(), Some("right"));
        assert_eq!(grid.active_view_key(), Some("b"));
        runtime.focus_widget(second_id);
        assert!(
            runtime
                .update(Vec2::new(900.0, 600.0))
                .actions
                .iter()
                .all(|action| action.kind != UiActionKind::SelectionChanged)
        );
    }

    #[test]
    fn accessibility_activation_of_selected_tab_in_another_group_emits_one_grid_selection() {
        let (mut runtime, grid_id, _, _) = focusable_group_runtime();
        let (tab, tabs_id) = runtime
            .scene()
            .with_widget(grid_id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let group = &grid.groups[grid.group_index("right").unwrap()];
                (group.view_id("b").unwrap().as_uuid(), group.tabs.id())
            })
            .unwrap();
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: tab,
            action: SemanticsAction::Activate,
        });
        let frame = runtime.update(Vec2::new(900.0, 600.0));
        let selection = frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::SelectionChanged)
            .collect::<Vec<_>>();
        assert_eq!(selection.len(), 1);
        assert_eq!(selection[0].source, grid_id);
        assert!(matches!(
            &selection[0].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "b"
        ));
        assert_eq!(runtime.scene().focused_widget(), Some(tabs_id));
        assert_eq!(
            runtime
                .scene()
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .active_view_key(),
            Some("b")
        );
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: tab,
            action: SemanticsAction::Activate,
        });
        assert!(
            runtime
                .update(Vec2::new(900.0, 600.0))
                .actions
                .iter()
                .all(|action| action.kind != UiActionKind::SelectionChanged)
        );
    }

    #[test]
    fn accessibility_activation_of_inactive_tab_leaves_only_current_grid_selection_valid() {
        let (mut runtime, grid_id, _, _) = focusable_group_runtime();
        let tab = runtime
            .scene_mut()
            .with_widget_mut(grid_id, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap();
                grid.add_view("right", view("next"));
                grid.set_active_view("right", "b");
                grid.set_active_view("main", "a");
                let group = &grid.groups[grid.group_index("right").unwrap()];
                group.view_id("next").unwrap().as_uuid()
            })
            .unwrap();
        runtime.update(Vec2::new(900.0, 600.0));
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: tab,
            action: SemanticsAction::Activate,
        });
        let frame = runtime.update(Vec2::new(900.0, 600.0));
        let grid = runtime
            .scene()
            .root()
            .as_any()
            .downcast_ref::<WorkbenchViewGrid>()
            .unwrap();
        assert_eq!(grid.active_group_key(), Some("right"));
        assert_eq!(grid.active_view_key(), Some("next"));
        let selection = frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::SelectionChanged)
            .collect::<Vec<_>>();
        assert_eq!(selection.len(), 2);
        // Accessibility commits owner focus before selecting its inactive tab.
        // The application's Grid-source identity guard rejects this old key.
        assert_eq!(selection[0].source, grid_id);
        assert!(matches!(
            &selection[0].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key != grid.active_view_key().unwrap()
        ));
        assert_ne!(selection[1].source, grid_id);
        assert!(matches!(
            &selection[1].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "next"
        ));
    }

    #[test]
    fn clicking_selected_tab_in_another_group_emits_one_grid_selection() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view("main", view("a"));
        grid.split_group("main", "right", ViewDropDirection::Right, 0.5);
        grid.add_view("right", view("b"));
        grid.set_active_view("main", "a");
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        scene.update(Vec2::new(900.0, 600.0), UiInput::default());
        let position = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let group = &grid.groups[grid.group_index("right").unwrap()];
                let rect = group.tabs.tab_bounds(group.view_id("b").unwrap()).unwrap();
                (rect.min + rect.max) * 0.5
            })
            .unwrap();
        let actions = click_selection_actions(&mut scene, position);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].source, id);
        assert_eq!(
            actions[0].value,
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text("b".into())),
            }
        );
        let grid = scene
            .root()
            .as_any()
            .downcast_ref::<WorkbenchViewGrid>()
            .unwrap();
        assert_eq!(grid.active_group_key(), Some("right"));
        assert_eq!(grid.active_view_key(), Some("b"));
        assert!(click_selection_actions(&mut scene, position).is_empty());
    }

    #[test]
    fn clicking_consuming_content_in_another_group_activates_its_view_once() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view("main", view("a"));
        grid.split_group("main", "right", ViewDropDirection::Right, 0.5);
        let button = eui::Button::new("Content control");
        let button_id = button.id();
        grid.add_view("right", WorkbenchView::new("b", "b", Box::new(button)));
        grid.set_active_view("main", "a");
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        scene.update(Vec2::new(900.0, 600.0), UiInput::default());
        let position = scene
            .with_widget(button_id, |widget| {
                let rect = widget.bounds();
                (rect.min + rect.max) * 0.5
            })
            .unwrap();
        let actions = click_selection_actions(&mut scene, position);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].source, id);
        assert!(matches!(
            &actions[0].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "b"
        ));
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .active_view_key(),
            Some("b")
        );
        assert!(click_selection_actions(&mut scene, position).is_empty());
    }

    #[test]
    fn selecting_inactive_tab_in_another_group_does_not_duplicate_tab_selection() {
        let mut grid = two_group_grid();
        grid.add_view("right", view("d"));
        grid.set_active_view("right", "c");
        grid.set_active_view("main", "a");
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        scene.update(Vec2::new(900.0, 600.0), UiInput::default());
        let (position, tab_id) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let group = &grid.groups[grid.group_index("right").unwrap()];
                let rect = group.tabs.tab_bounds(group.view_id("d").unwrap()).unwrap();
                ((rect.min + rect.max) * 0.5, group.tabs.id())
            })
            .unwrap();
        let main_tabs = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                grid.groups[grid.group_index("main").unwrap()].tabs.id()
            })
            .unwrap();
        let mut runtime = UiRuntime::new(scene);
        runtime.focus_widget(main_tabs);
        runtime.update(Vec2::new(900.0, 600.0));
        let scene = runtime.scene_mut();
        let actions = click_selection_actions(scene, position);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].source, tab_id);
        assert!(matches!(
            &actions[0].value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "d"
        ));
        let grid = scene
            .root()
            .as_any()
            .downcast_ref::<WorkbenchViewGrid>()
            .unwrap();
        assert_eq!(grid.active_group_key(), Some("right"));
        assert_eq!(grid.active_view_key(), Some("d"));
    }

    #[test]
    fn nested_split_tree_supports_spanning_non_uniform_layouts() {
        let mut grid = two_group_grid();
        assert!(grid.split_group("main", "bottom", ViewDropDirection::Bottom, 0.6));
        assert!(grid.add_view("bottom", view("d")));
        grid.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));

        let main = grid.group_bounds("main").unwrap();
        let bottom = grid.group_bounds("bottom").unwrap();
        let right = grid.group_bounds("right").unwrap();
        assert!(bottom.min.y > main.min.y);
        assert_eq!(bottom.min.x, main.min.x);
        assert!(right.min.x > main.max.x);
        assert_eq!(right.height(), 700.0);
    }

    #[test]
    fn views_move_and_reorder_without_rebuilding_content() {
        let mut grid = two_group_grid();
        assert!(grid.move_view("b", "right", 0));
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a"]);
        assert_eq!(grid.group_view_keys("right").unwrap(), vec!["b", "c"]);
        assert!(grid.move_view("c", "right", 0));
        assert_eq!(grid.group_view_keys("right").unwrap(), vec!["c", "b"]);
    }

    #[test]
    fn moving_the_last_view_collapses_the_empty_source_group() {
        let mut grid = two_group_grid();
        assert!(grid.move_view("c", "main", 2));

        assert_eq!(grid.group_count(), 1);
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b", "c"]);
        assert!(matches!(
            grid.snapshot().layout,
            Some(ViewLayoutState::Group { ref group }) if group == "main"
        ));
    }

    #[test]
    fn closing_the_last_view_collapses_only_its_group() {
        let mut grid = two_group_grid();

        assert!(grid.close_view("c"));
        assert_eq!(grid.group_count(), 1);
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b"]);
        assert!(!grid.close_view("missing"));
    }

    #[test]
    fn pinned_tabs_stay_left_and_preview_open_replaces_previous_preview() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view("main", view("regular"));
        grid.add_view("main", view("pinned").pinned(true));
        grid.add_view("main", view("preview-a").preview(true));
        grid.add_view("main", view("preview-b").preview(true));

        assert_eq!(
            grid.group_view_keys("main").unwrap(),
            vec!["pinned", "regular", "preview-b"]
        );
        assert!(grid.pin_view("regular", true));
        assert_eq!(
            grid.group_view_keys("main").unwrap(),
            vec!["pinned", "regular", "preview-b"]
        );
        let state = grid.snapshot();
        assert_eq!(state.groups[0].pinned_views, vec!["pinned", "regular"]);
        assert_eq!(state.groups[0].preview_view.as_deref(), Some("preview-b"));
    }

    #[test]
    fn group_maximize_hides_siblings_without_destroying_the_split_tree() {
        let mut grid = two_group_grid();
        let before = grid.snapshot().layout;
        grid.toggle_maximize_group("main");
        grid.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));

        let mut visible_children = 0;
        grid.visit_children(&mut |_| visible_children += 1);
        let mut owned_children = 0;
        grid.visit_all_children(&mut |_| owned_children += 1);

        assert_eq!(
            grid.group_bounds("main").unwrap().size(),
            Vec2::new(900.0, 600.0)
        );
        assert_eq!(grid.group_bounds("right").unwrap().size(), Vec2::ZERO);
        assert!(grid.splitters.is_empty());
        assert_eq!(visible_children, 1);
        assert_eq!(owned_children, 2);

        grid.toggle_maximize_group("main");
        grid.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
        assert_eq!(grid.snapshot().layout, before);
        assert!(grid.group_bounds("right").unwrap().width() > 0.0);
    }

    #[test]
    fn group_expand_biases_ancestor_ratios_and_toggles_back_exactly() {
        let mut grid = two_group_grid();
        grid.split_group("main", "bottom", ViewDropDirection::Bottom, 0.6);
        grid.add_view("bottom", view("d"));
        let before = grid.snapshot().layout;
        grid.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));
        let original = grid.group_bounds("main").unwrap();

        grid.toggle_expand_group("main");
        grid.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));
        let expanded = grid.group_bounds("main").unwrap();
        assert!(expanded.width() > original.width());
        assert!(expanded.height() > original.height());

        grid.toggle_expand_group("main");
        assert_eq!(grid.snapshot().layout, before);
    }

    #[test]
    fn split_in_group_toggles_visibility_axis_ratio_and_restores_state() {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view(
            "main",
            view("split").split_with(Box::new(Label::new("secondary")), ViewSplitAxis::Horizontal),
        );
        assert!(grid.set_split_in_group("split", true));
        assert!(grid.toggle_split_in_group_axis("split"));
        let state = grid.snapshot();
        let split = grid.split_in_group_state("split").unwrap();
        assert!(split.visible);
        assert_eq!(split.axis, ViewSplitAxis::Vertical);

        grid.set_split_in_group("split", false);
        grid.try_restore(&state).unwrap();
        assert!(grid.split_in_group_state("split").unwrap().visible);
        assert_eq!(grid.snapshot(), state);
    }

    #[test]
    fn managed_view_grid_and_internal_tabs_follow_light_theme() {
        let mut grid = two_group_grid();
        let light = Theme::light();
        grid.apply_theme(&light);

        assert_eq!(grid.style().splitter_size, 1.0);
        assert_eq!(grid.style().tabs.container.border_width, 0.0);
        assert_eq!(grid.style().tabs.tab_bar_height, 28.0);
        assert_eq!(grid.style().tabs.tab_min_width, 148.0);
        assert_eq!(grid.style().tabs.tab_corner_radii, CornerRadii::same(4.0));
        assert_eq!(grid.style().background, light.palette.canvas);
        assert_eq!(grid.style().drop_border, light.palette.accent);
        assert!(grid.groups.iter().all(|group| {
            group.tabs.style().bar_background == light.palette.surface
                && group.tabs.style().active_text_color == light.palette.text
        }));
    }

    #[test]
    fn group_splitter_hover_clears_over_group_content() {
        let size = Vec2::new(900.0, 600.0);
        let mut scene = UiScene::new(two_group_grid());
        scene.update(size, UiInput::default());
        let splitter_center = {
            let grid = scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap();
            (grid.splitters[0].hit.min + grid.splitters[0].hit.max) * 0.5
        };
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter_center,
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .hovered_splitter
                .is_some()
        );

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(100.0, 100.0),
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .hovered_splitter
                .is_none()
        );
    }

    #[test]
    fn split_in_group_hover_clears_over_pane_content() {
        let size = Vec2::new(600.0, 400.0);
        let mut split = WorkbenchSplitView::new(
            Box::new(Label::new("primary")),
            Box::new(Label::new("secondary")),
            ViewSplitAxis::Horizontal,
        );
        split.set_split_visible(true);
        let mut scene = UiScene::new(split);
        scene.update(size, UiInput::default());
        let splitter_center = {
            let split = scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchSplitView>()
                .unwrap();
            (split.splitter_hit.min + split.splitter_hit.max) * 0.5
        };
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter_center,
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchSplitView>()
                .unwrap()
                .splitter_hovered
        );

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(80.0, 80.0),
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            !scene
                .root()
                .as_any()
                .downcast_ref::<WorkbenchSplitView>()
                .unwrap()
                .splitter_hovered
        );
    }

    #[test]
    fn snapshot_restores_split_tree_order_active_view_and_lock() {
        let mut grid = two_group_grid();
        grid.set_group_locked("right", true);
        grid.set_active_view("main", "b");
        let state = grid.snapshot();
        grid.move_view("b", "right", 0);

        grid.try_restore(&state).unwrap();
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b"]);
        assert_eq!(grid.is_group_locked("right"), Some(true));
        assert_eq!(grid.snapshot(), state);
    }

    #[test]
    fn current_layout_json_defaults_optional_view_preferences() {
        let json = r#"{
          "layout":{"Group":{"group":"main"}},
          "groups":[{"key":"main","active_view":"a","view_order":["a"],"locked":false}],
          "active_group":"main"
        }"#;
        let state: WorkbenchViewGridState = serde_json::from_str(json).unwrap();
        assert!(state.maximized_group.is_none());
        assert!(state.expanded_group.is_none());
        assert!(state.expanded_restore.is_none());
        assert!(state.groups[0].pinned_views.is_empty());
        assert!(state.groups[0].preview_view.is_none());
        assert!(state.groups[0].split_views.is_empty());
        let serialized = serde_json::to_string(&state).unwrap();
        assert_eq!(
            serde_json::from_str::<WorkbenchViewGridState>(&serialized).unwrap(),
            state
        );
    }

    #[test]
    fn scene_drag_to_group_edge_creates_a_new_group_and_emits_moved() {
        let grid = two_group_grid();
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        let size = Vec2::new(900.0, 600.0);
        scene.update(size, UiInput::default());
        let (tab, target) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let source = &grid.groups[grid.group_index("main").unwrap()];
                let tab = source
                    .tabs
                    .tab_bounds(source.view_id("a").unwrap())
                    .unwrap();
                let target = grid.group_bounds("right").unwrap();
                (
                    (tab.min + tab.max) * 0.5,
                    Vec2::new(target.max.x - 4.0, (target.min.y + target.max.y) * 0.5),
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: tab,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(
            frame
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Moved })
        );
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .group_count()),
            Some(3)
        );
    }

    #[test]
    fn cancelling_drag_clears_drop_overlay_without_moving_views() {
        let mut grid = two_group_grid();
        grid.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
        let (tabs_id, start) = {
            let source = &grid.groups[grid.group_index("main").unwrap()];
            let tab = source
                .tabs
                .tab_bounds(source.view_id("a").unwrap())
                .unwrap();
            (source.tabs.id(), (tab.min + tab.max) * 0.5)
        };
        let target = grid.group_bounds("right").unwrap().max - Vec2::splat(4.0);
        grid.update_view_drag(tabs_id, PointerEventKind::Down, start, false);
        grid.update_view_drag(tabs_id, PointerEventKind::Move, target, false);
        assert!(grid.drop_target.is_some());
        let overlay = grid.overlay_descriptor().unwrap();
        assert_eq!(overlay.kind, OverlayKind::DragPreview);
        assert!(!overlay.portal);

        grid.cancel_interactions();

        assert!(grid.drop_target.is_none());
        assert!(grid.view_drag.is_none());
        assert_eq!(grid.group_count(), 2);
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b"]);
    }

    #[test]
    fn view_tab_drag_clears_and_suppresses_group_splitter_interaction() {
        let grid = two_group_grid();
        let id = grid.id();
        let size = Vec2::new(900.0, 600.0);
        let mut scene = UiScene::new(grid);
        scene.update(size, UiInput::default());
        let (start, splitter) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let source = &grid.groups[grid.group_index("main").unwrap()];
                let tab = source
                    .tabs
                    .tab_bounds(source.view_id("a").unwrap())
                    .unwrap();
                let splitter = grid.splitters[0].hit;
                (
                    (tab.min + tab.max) * 0.5,
                    (splitter.min + splitter.max) * 0.5,
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.with_widget_mut(id, |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<WorkbenchViewGrid>()
                .unwrap();
            grid.hovered_splitter = Some(grid.splitters[0].split_id);
        });
        let moved = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            !moved
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Resized })
        );
        let (view_drag, split_drag, split_hover) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                (
                    grid.view_drag.is_some(),
                    grid.split_drag.is_some(),
                    grid.hovered_splitter.is_some(),
                )
            })
            .unwrap();
        assert!(view_drag);
        assert!(!split_drag);
        assert!(!split_hover);
    }

    #[test]
    fn alt_drag_emits_copy_request_and_application_completes_with_new_content() {
        let grid = two_group_grid();
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        let size = Vec2::new(900.0, 600.0);
        scene.update(size, UiInput::default());
        let (tab, target) = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let source = &grid.groups[grid.group_index("main").unwrap()];
                let tab = source
                    .tabs
                    .tab_bounds(source.view_id("a").unwrap())
                    .unwrap();
                let target = grid.group_bounds("right").unwrap();
                ((tab.min + tab.max) * 0.5, (target.min + target.max) * 0.5)
            })
            .unwrap();
        let alt = eui::UiModifiers {
            alt: true,
            ..Default::default()
        };
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: tab,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                modifiers: alt,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                modifiers: alt,
                ..UiInput::default()
            },
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                modifiers: alt,
                ..UiInput::default()
            },
        );
        assert!(
            frame
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Custom })
        );
        let request = scene
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap()
                    .take_transfer_request()
            })
            .flatten()
            .unwrap();
        assert_eq!(request.kind, ViewTransferKind::Copy);
        assert_eq!(request.view, "a");
        scene.with_widget_mut(id, |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<WorkbenchViewGrid>()
                .unwrap();
            assert!(grid.complete_copy(&request, view("a-copy")));
            assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b"]);
            assert_eq!(grid.group_view_keys("right").unwrap(), vec!["c", "a-copy"]);
        });
    }

    #[test]
    fn dragging_outside_requests_floating_window_without_detaching_content() {
        let grid = two_group_grid();
        let id = grid.id();
        let mut scene = UiScene::new(grid);
        let size = Vec2::new(900.0, 600.0);
        scene.update(size, UiInput::default());
        let tab = scene
            .with_widget(id, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                let source = &grid.groups[grid.group_index("main").unwrap()];
                let bounds = source
                    .tabs
                    .tab_bounds(source.view_id("a").unwrap())
                    .unwrap();
                (bounds.min + bounds.max) * 0.5
            })
            .unwrap();
        let outside = Vec2::new(980.0, 650.0);
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: tab,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: outside,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: outside,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        let request = scene
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap()
                    .take_transfer_request()
            })
            .flatten()
            .unwrap();
        assert_eq!(request.kind, ViewTransferKind::Float);
        assert_eq!(request.view, "a");
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .group_view_keys("main")
                .unwrap()),
            Some(vec!["a".to_owned(), "b".to_owned()])
        );
        scene.with_widget_mut(id, |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<WorkbenchViewGrid>()
                .unwrap();
            let detached = grid.detach_view("a").unwrap();
            assert_eq!(detached.key, "a");
            assert_eq!(grid.group_view_keys("main").unwrap(), vec!["b"]);
        });
    }
}
