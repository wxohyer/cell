use eui::{
    CursorIcon, EventContext, PointerButton, PointerEventKind, Renderer, StrokeStyle, TabId,
    TabPage, TabStyle, TabView, Theme, UiActionKind, UiActionValue, UiDockRegion, UiEvent,
    UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, Widget, WidgetId, WidgetInvalidation,
    WidgetRef,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ViewSplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ViewDropDirection {
    Center,
    Left,
    Right,
    Top,
    Bottom,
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

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ViewGroupState {
    pub key: String,
    pub active_view: Option<String>,
    pub view_order: Vec<String>,
    pub locked: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct WorkbenchViewGridState {
    pub layout: Option<ViewLayoutState>,
    pub groups: Vec<ViewGroupState>,
    pub active_group: Option<String>,
}

pub struct WorkbenchView {
    pub key: String,
    pub title: String,
    pub closable: bool,
    content: WidgetRef,
}

impl WorkbenchView {
    pub fn new(key: impl Into<String>, title: impl Into<String>, content: WidgetRef) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            closable: false,
            content,
        }
    }

    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    fn into_page(self) -> TabPage {
        let mut page = TabPage::with_widget(self.title, self.content).with_key(self.key);
        page.set_closable(self.closable);
        page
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
        tabs.container.border_color = Some(theme.palette.border);
        tabs.container.border_width = 1.0;
        tabs.container.corner_radii = CornerRadii::ZERO;
        tabs.outer_padding = Vec2::ZERO;
        tabs.content_padding = Vec2::ZERO;
        tabs.tab_padding = Vec2::new(12.0, 8.0);
        tabs.tab_spacing = 0.0;
        tabs.bar_content_gap = 0.0;
        tabs.font_size = 11.0;
        tabs.tab_min_width = 132.0;
        tabs.tab_bar_height = 35.0;
        tabs.tab_corner_radii = CornerRadii::ZERO;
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
    split_id: u64,
    axis: ViewSplitAxis,
    outer: Rect,
    visual: Rect,
    hit: Rect,
}

#[derive(Clone, Copy)]
struct SplitDrag {
    split_id: u64,
    axis: ViewSplitAxis,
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
}

#[derive(Clone)]
struct ViewDropTarget {
    group: String,
    direction: ViewDropDirection,
    index: usize,
    bounds: Rect,
}

pub struct WorkbenchViewGrid {
    id: WidgetId,
    bounds: Rect,
    style: WorkbenchViewGridStyle,
    root: Option<ViewLayoutNode>,
    groups: Vec<ViewGroup>,
    active_group: Option<String>,
    splitters: Vec<ViewSplitter>,
    hovered_splitter: Option<u64>,
    split_drag: Option<SplitDrag>,
    view_drag_candidate: Option<ViewDragCandidate>,
    view_drag: Option<ViewDrag>,
    drop_target: Option<ViewDropTarget>,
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
            root: None,
            groups: Vec::new(),
            active_group: None,
            splitters: Vec::new(),
            hovered_splitter: None,
            split_drag: None,
            view_drag_candidate: None,
            view_drag: None,
            drop_target: None,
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
        self.groups[index].tabs.push_page(view.into_page());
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
        if !self.groups[index].tabs.set_active_key(view) {
            return false;
        }
        self.active_group = Some(group.to_owned());
        self.dirty = true;
        true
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
                    locked: group.locked,
                })
                .collect(),
            active_group: self.active_group.clone(),
        }
    }

    pub fn restore(&mut self, state: &WorkbenchViewGridState) -> bool {
        let known_groups = self
            .groups
            .iter()
            .map(|group| group.key.as_str())
            .collect::<Vec<_>>();
        let Some(layout) = state.layout.as_ref() else {
            return false;
        };
        if !layout_groups(layout)
            .iter()
            .all(|key| known_groups.contains(&key.as_str()))
        {
            return false;
        }
        let mut next_split_id = self.next_split_id;
        let root = internal_layout_from_state(layout, &mut next_split_id);
        for group_state in &state.groups {
            if self.group_index(&group_state.key).is_none() {
                self.groups
                    .push(ViewGroup::new(group_state.key.clone(), self.style.tabs));
            }
        }
        for group_state in &state.groups {
            for (index, view) in group_state.view_order.iter().enumerate() {
                self.move_view_internal(view, &group_state.key, index, false);
            }
        }
        for group_state in &state.groups {
            let Some(index) = self.group_index(&group_state.key) else {
                continue;
            };
            if let Some(active) = &group_state.active_view {
                self.groups[index].tabs.set_active_key(active);
            }
            self.groups[index].locked = group_state.locked;
        }
        self.root = Some(root);
        self.next_split_id = next_split_id;
        self.active_group = state
            .active_group
            .as_ref()
            .filter(|key| self.group_index(key).is_some())
            .cloned();
        self.invalidate_layout();
        true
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

    fn invalidate_layout(&mut self) {
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn update_splitter_drag(&mut self, position: Vec2, pressed: bool, released: bool) -> bool {
        let hovered = self
            .splitters
            .iter()
            .find(|splitter| rect_contains(splitter.hit, position))
            .copied();
        let hovered_id = hovered.map(|splitter| splitter.split_id);
        if self.hovered_splitter != hovered_id {
            self.hovered_splitter = hovered_id;
            self.dirty = true;
        }
        if pressed && self.split_drag.is_none() {
            self.split_drag = hovered.map(|splitter| SplitDrag {
                split_id: splitter.split_id,
                axis: splitter.axis,
            });
        }
        let mut changed = false;
        if let Some(drag) = self.split_drag
            && pressed
            && let Some(splitter) = self
                .splitters
                .iter()
                .find(|splitter| splitter.split_id == drag.split_id)
                .copied()
        {
            let available = match drag.axis {
                ViewSplitAxis::Horizontal => splitter.outer.width(),
                ViewSplitAxis::Vertical => splitter.outer.height(),
            }
            .max(1.0);
            let offset = match drag.axis {
                ViewSplitAxis::Horizontal => position.x - splitter.outer.min.x,
                ViewSplitAxis::Vertical => position.y - splitter.outer.min.y,
            };
            let min_ratio = (self.style.min_group_size / available).clamp(0.05, 0.45);
            let ratio = (offset / available).clamp(min_ratio, 1.0 - min_ratio);
            if let Some(root) = &mut self.root {
                changed = set_split_ratio(root, drag.split_id, ratio);
            }
        }
        if changed {
            self.invalidate_layout();
        }
        if released {
            self.split_drag = None;
            self.dirty = true;
        }
        changed
    }

    fn update_view_drag(
        &mut self,
        target: WidgetId,
        kind: PointerEventKind,
        position: Vec2,
    ) -> bool {
        match kind {
            PointerEventKind::Down => {
                let Some(group_index) = self.group_index_by_tabs(target) else {
                    return false;
                };
                if self.groups[group_index]
                    .tabs
                    .close_button_at(position)
                    .is_some()
                {
                    return false;
                }
                let Some((_, tab)) = self.groups[group_index].tabs.tab_at(position) else {
                    return false;
                };
                self.active_group = Some(self.groups[group_index].key.clone());
                self.view_drag_candidate = Some(ViewDragCandidate {
                    group: self.groups[group_index].key.clone(),
                    tab,
                    origin: position,
                });
                false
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
                    });
                }
                if self.view_drag.is_some() {
                    self.drop_target = self.drop_target_at(position);
                    self.dirty = true;
                }
                false
            }
            PointerEventKind::Up => {
                let moved = if let (Some(drag), Some(target)) =
                    (self.view_drag.take(), self.drop_target.take())
                {
                    self.perform_drop(drag, target)
                } else {
                    false
                };
                self.view_drag_candidate = None;
                self.dirty = true;
                moved
            }
            PointerEventKind::Cancel => {
                self.view_drag_candidate = None;
                self.view_drag = None;
                self.drop_target = None;
                self.dirty = true;
                false
            }
            PointerEventKind::Enter | PointerEventKind::Leave => false,
        }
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
            visitor(&group.tabs);
        }
    }

    fn children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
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
        if let Some(root) = &self.root {
            compute_layout(
                root,
                self.bounds,
                &self.style,
                &mut placements,
                &mut self.splitters,
            );
        }
        for (group_key, bounds) in placements {
            if let Some(index) = self.group_index(&group_key) {
                self.groups[index].bounds = bounds;
                self.groups[index].tabs.layout(bounds.min, bounds.size());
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
            renderer.render_widget(&group.tabs);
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

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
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
            let changed = self.update_splitter_drag(
                pointer.position,
                pointer.pressed || pointer.kind == PointerEventKind::Down,
                pointer.kind == PointerEventKind::Up,
            );
            if changed {
                ctx.request_layout();
                if let Some(splitter) = self.splitters.iter().find(|splitter| {
                    self.split_drag
                        .is_some_and(|drag| drag.split_id == splitter.split_id)
                }) {
                    ctx.emit_action_value(
                        UiActionKind::Resized,
                        UiActionValue::DockSize {
                            region: match splitter.axis {
                                ViewSplitAxis::Horizontal => UiDockRegion::Left,
                                ViewSplitAxis::Vertical => UiDockRegion::Top,
                            },
                            size: match splitter.axis {
                                ViewSplitAxis::Horizontal => splitter.visual.min.x,
                                ViewSplitAxis::Vertical => splitter.visual.min.y,
                            },
                        },
                    );
                }
            } else {
                ctx.request_paint();
            }
            ctx.set_cursor_icon(
                match self.split_drag.map(|drag| drag.axis).or_else(|| {
                    self.splitters
                        .iter()
                        .find(|splitter| rect_contains(splitter.hit, pointer.position))
                        .map(|splitter| splitter.axis)
                }) {
                    Some(ViewSplitAxis::Horizontal) => CursorIcon::EwResize,
                    Some(ViewSplitAxis::Vertical) => CursorIcon::NsResize,
                    None => CursorIcon::Default,
                },
            );
        } else if ctx.phase() == UiEventPhase::Bubble {
            let moved = self.update_view_drag(ctx.target(), pointer.kind, pointer.position);
            if moved {
                ctx.request_layout();
                let value = self
                    .active_group
                    .clone()
                    .unwrap_or_else(|| "unknown".to_owned());
                ctx.emit_action_value(UiActionKind::Moved, UiActionValue::Text(value));
            } else if self.view_drag.is_some() || self.view_drag_candidate.is_some() {
                ctx.request_paint();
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

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.children_mut(visitor);
    }

    fn apply_theme(&mut self, theme: &Theme) {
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

fn layout_groups(state: &ViewLayoutState) -> Vec<String> {
    match state {
        ViewLayoutState::Group { group } => vec![group.clone()],
        ViewLayoutState::Split { first, second, .. } => {
            let mut groups = layout_groups(first);
            groups.extend(layout_groups(second));
            groups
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
    use eui::{Label, PointerState, UiInput, UiScene};

    use super::*;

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
    fn managed_view_grid_and_internal_tabs_follow_light_theme() {
        let mut grid = two_group_grid();
        let light = Theme::light();
        grid.apply_theme(&light);

        assert_eq!(grid.style().background, light.palette.canvas);
        assert_eq!(grid.style().drop_border, light.palette.accent);
        assert!(grid.groups.iter().all(|group| {
            group.tabs.style().bar_background == light.palette.surface
                && group.tabs.style().active_text_color == light.palette.text
        }));
    }

    #[test]
    fn snapshot_restores_split_tree_order_active_view_and_lock() {
        let mut grid = two_group_grid();
        grid.set_group_locked("right", true);
        grid.set_active_view("main", "b");
        let state = grid.snapshot();
        grid.move_view("b", "right", 0);

        assert!(grid.restore(&state));
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b"]);
        assert_eq!(grid.is_group_locked("right"), Some(true));
        assert_eq!(grid.snapshot(), state);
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
        grid.update_view_drag(tabs_id, PointerEventKind::Down, start);
        grid.update_view_drag(tabs_id, PointerEventKind::Move, target);
        assert!(grid.drop_target.is_some());

        grid.cancel_interactions();

        assert!(grid.drop_target.is_none());
        assert!(grid.view_drag.is_none());
        assert_eq!(grid.group_count(), 2);
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a", "b"]);
    }
}
