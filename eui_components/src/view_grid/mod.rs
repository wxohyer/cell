mod layout;
mod model;
mod restore;
mod split_view;

pub use model::{
    ViewDropDirection, ViewGroupState, ViewLayoutState, ViewSplitAxis, ViewSplitState,
    ViewTransferKind, ViewTransferRequest, WorkbenchView, WorkbenchViewGridState,
};
pub use restore::ViewGridRestoreError;
pub use split_view::{WorkbenchSplitView, WorkbenchSplitViewStyle};

use layout::{
    SplitDrag, SplitterGrab, ViewDrag, ViewDragCandidate, ViewDragOutcome, ViewDropTarget,
    ViewGroup, ViewLayoutNode, ViewSplitter, apply_content_theme, compute_layout, drop_bounds,
    expand_group_path, internal_layout_from_state,
    normalize_ratio, rect_contains, remove_group_from_layout,
    set_split_ratio, split_layout_group, zero_rect,
};

use eui::{
    CursorIcon, EventContext, FocusOrigin, IconRef, IconRequestCollector, OverlayDescriptor,
    OverlayDismissPolicy, OverlayKind, OverlayPointerPolicy, PointerButton, PointerEventKind,
    Renderer, StrokeStyle, TabId, TabPage, TabStyle, Theme, UiActionKind, UiActionValue,
    UiDockRegion, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, UiSelectionKey,
    Widget, WidgetId, WidgetInvalidation,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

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


#[cfg(test)]
mod tests;
