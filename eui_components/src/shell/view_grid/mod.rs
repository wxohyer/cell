mod interaction;
mod layout;
mod model;
mod render;
mod restore;
mod split_view;
mod state;

pub use model::{
    ViewDropDirection, ViewGroupState, ViewLayoutState, ViewSplitAxis, ViewSplitState,
    ViewTransferKind, ViewTransferRequest, WorkbenchView, WorkbenchViewGridState,
};
pub use restore::ViewGridRestoreError;
pub use split_view::{WorkbenchSplitView, WorkbenchSplitViewStyle};

use layout::{
    ViewGroup, ViewLayoutNode, expand_group_path, internal_layout_from_state, normalize_ratio,
    remove_group_from_layout, split_layout_group,
};
use state::{ViewGridGeometry, ViewGridGestureState, ViewGridModel};

use eui::{
    EventContext, IconRequestCollector, OverlayDescriptor, Renderer, TabId, TabPage, TabStyle,
    Theme, UiEvent, Widget, WidgetId, WidgetInvalidation,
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
        tabs.container.corner_radii = CornerRadii::same(8.0);
        tabs.appearance = eui::TabBarAppearance::ConnectedFolder;
        tabs.close_button_visibility = eui::TabCloseButtonVisibility::ActiveOrHover;
        tabs.outer_padding = Vec2::ZERO;
        tabs.content_padding = Vec2::ZERO;
        tabs.tab_padding = Vec2::new(12.0, 0.0);
        tabs.tab_spacing = 0.0;
        tabs.bar_content_gap = 0.0;
        tabs.font_size = 12.0;
        tabs.tab_min_width = 88.0;
        tabs.tab_bar_height = 34.0;
        tabs.tab_vertical_inset = 0.0;
        tabs.tab_corner_radii = CornerRadii::new(8.0, 8.0, 0.0, 0.0);
        tabs.active_fillet_radius = 6.0;
        tabs.close_button_size = Vec2::new(18.0, 18.0);
        tabs.close_button_padding = 6.0;
        tabs.close_icon_thickness = 1.25;
        tabs.close_corner_radius = 4.0;
        tabs.bar_background = theme.palette.surface;
        tabs.active_tab_color = theme.palette.canvas;
        tabs.inactive_tab_color = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        tabs.hover_tab_color = match theme.mode {
            eui::ThemeMode::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 14),
            eui::ThemeMode::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 12),
        };
        tabs.active_text_color = theme.palette.text;
        tabs.inactive_text_color = theme.palette.muted;
        tabs.hover_text_color = theme.palette.text;
        tabs.bar_border_color = theme.palette.border;
        tabs.active_border_color = theme.palette.border;
        tabs.divider_color = match theme.mode {
            eui::ThemeMode::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 24),
            eui::ThemeMode::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 22),
        };
        tabs.close_icon_color = theme.palette.muted;
        tabs.close_icon_hover_color = theme.palette.text;
        tabs.close_hover_background = match theme.mode {
            eui::ThemeMode::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 28),
            eui::ThemeMode::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 20),
        };
        tabs.close_pressed_background = match theme.mode {
            eui::ThemeMode::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 42),
            eui::ThemeMode::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 32),
        };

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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorkbenchViewGridStylePatch {
    pub min_group_size: Option<f32>,
    pub splitter_size: Option<f32>,
    pub background: Option<Color32>,
    pub border: Option<Color32>,
    pub tab_bar_height: Option<f32>,
}

impl WorkbenchViewGridStylePatch {
    pub(crate) fn apply_to(self, style: &mut WorkbenchViewGridStyle) {
        if let Some(value) = self.min_group_size {
            style.min_group_size = value.max(80.0);
        }
        if let Some(value) = self.splitter_size {
            style.splitter_size = value.max(1.0);
        }
        if let Some(value) = self.background {
            style.background = value;
        }
        if let Some(value) = self.border {
            style.border = value;
        }
        if let Some(value) = self.tab_bar_height {
            style.tabs.tab_bar_height = value.max(20.0);
        }
    }

    pub(crate) fn merge(&mut self, newer: Self) {
        if newer.min_group_size.is_some() {
            self.min_group_size = newer.min_group_size;
        }
        if newer.splitter_size.is_some() {
            self.splitter_size = newer.splitter_size;
        }
        if newer.background.is_some() {
            self.background = newer.background;
        }
        if newer.border.is_some() {
            self.border = newer.border;
        }
        if newer.tab_bar_height.is_some() {
            self.tab_bar_height = newer.tab_bar_height;
        }
    }
}

pub struct WorkbenchViewGrid {
    id: WidgetId,
    model: ViewGridModel,
    geometry: ViewGridGeometry,
    style: WorkbenchViewGridStyle,
    style_patch: WorkbenchViewGridStylePatch,
    theme: Theme,
    gesture: ViewGridGestureState,
    hovered_splitter: Option<u64>,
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
            model: ViewGridModel::new(),
            geometry: ViewGridGeometry::new(),
            style,
            style_patch: WorkbenchViewGridStylePatch::default(),
            theme: Theme::default(),
            gesture: ViewGridGestureState::Idle,
            hovered_splitter: None,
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

    pub(crate) fn declarative_patch_state(&self) -> (WorkbenchViewGridStylePatch, bool) {
        (self.style_patch, !self.theme_managed)
    }

    pub fn apply_style_patch(&mut self, patch: WorkbenchViewGridStylePatch) {
        self.style_patch.merge(patch);
        patch.apply_to(&mut self.style);
        for group in &mut self.model.groups {
            *group.tabs.style_mut() = self.style.tabs;
        }
        self.invalidate_layout();
    }

    pub fn add_group(&mut self, key: impl Into<String>) -> bool {
        let key = key.into();
        if key.is_empty() || self.group_index(&key).is_some() || self.model.root.is_some() {
            return false;
        }
        self.model
            .groups
            .push(ViewGroup::new(key.clone(), self.style.tabs));
        self.model.root = Some(ViewLayoutNode::Group(key.clone()));
        self.model.active_group = Some(key);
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
        let Some(root) = self.model.root.as_mut() else {
            return false;
        };
        if !split_layout_group(root, target, &new_group, direction, ratio, id) {
            return false;
        }
        self.model
            .groups
            .push(ViewGroup::new(new_group.clone(), self.style.tabs));
        self.model.active_group = Some(new_group);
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
        self.theme.apply_to_subtree(page.content_mut());
        if page.is_preview() {
            let existing = self.model.groups[index]
                .tabs
                .pages()
                .iter()
                .find(|page| page.is_preview())
                .map(TabPage::id);
            if let Some(existing) = existing {
                self.model.groups[index].tabs.take_page(existing);
            }
        }
        let insert = if page.is_pinned() {
            self.model.groups[index]
                .tabs
                .pages()
                .iter()
                .take_while(|page| page.is_pinned())
                .count()
        } else {
            self.model.groups[index].tabs.len()
        };
        self.model.groups[index].tabs.insert_page(insert, page);
        self.model.active_group = Some(group.to_owned());
        self.invalidate_layout();
        true
    }

    pub fn set_group_locked(&mut self, group: &str, locked: bool) -> bool {
        let Some(index) = self.group_index(group) else {
            return false;
        };
        if self.model.groups[index].locked != locked {
            self.model.groups[index].locked = locked;
            self.dirty = true;
        }
        true
    }

    pub fn is_group_locked(&self, group: &str) -> Option<bool> {
        self.group_index(group)
            .map(|index| self.model.groups[index].locked)
    }

    pub fn set_active_view(&mut self, group: &str, view: &str) -> bool {
        let Some(index) = self.group_index(group) else {
            return false;
        };
        if self.model.groups[index].tabs.active_key() == Some(view)
            && self.model.active_group.as_deref() == Some(group)
        {
            return true;
        }
        if !self.model.groups[index].tabs.set_active_key(view) {
            return false;
        }
        self.model.active_group = Some(group.to_owned());
        self.dirty = true;
        true
    }

    pub fn pin_view(&mut self, view: &str, pinned: bool) -> bool {
        let Some((group_index, tab_id)) = self.view_location(view) else {
            return false;
        };
        if self.model.groups[group_index]
            .tabs
            .pages()
            .iter()
            .any(|page| page.id() == tab_id && page.is_pinned() == pinned)
        {
            return true;
        }
        let Some(mut page) = self.model.groups[group_index].tabs.take_page(tab_id) else {
            return false;
        };
        page.set_pinned(pinned);
        let insert = if pinned {
            self.model.groups[group_index]
                .tabs
                .pages()
                .iter()
                .take_while(|page| page.is_pinned())
                .count()
        } else {
            self.model.groups[group_index]
                .tabs
                .pages()
                .iter()
                .take_while(|page| page.is_pinned())
                .count()
        };
        self.model.groups[group_index].tabs.insert_page(insert, page);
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
        let split = self.model.groups[group_index]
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
        self.model.groups[group_index]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == tab_id)
            .map(TabPage::is_pinned)
    }

    fn split_view_mut(&mut self, view: &str) -> Option<&mut WorkbenchSplitView> {
        let (group_index, tab_id) = self.view_location(view)?;
        self.model.groups[group_index]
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
        let source_key = self.model.groups[source_index].key.clone();
        let source_position = self.model.groups[source_index]
            .tabs
            .pages()
            .iter()
            .position(|page| page.id() == tab_id)
            .unwrap_or(0);
        let Some(page) = self.model.groups[source_index].tabs.take_page(tab_id) else {
            return false;
        };
        let source_empty = self.model.groups[source_index].tabs.is_empty();
        if source_key == target_group {
            let adjusted = if source_position < index {
                index.saturating_sub(1)
            } else {
                index
            };
            self.model.groups[source_index]
                .tabs
                .insert_page(adjusted, page);
        } else {
            if remove_empty && source_empty && self.model.groups.len() > 1 {
                self.remove_empty_group(&source_key);
                target_index = self.group_index(target_group).unwrap();
            }
            self.model.groups[target_index]
                .tabs
                .insert_page(index, page);
        }
        self.model.active_group = Some(target_group.to_owned());
        self.invalidate_layout();
        true
    }

    /// Focused group identity without cloning the document layout.
    pub fn active_group_key(&self) -> Option<&str> {
        self.model.active_group.as_deref()
    }

    /// Selected view within the currently active group.
    pub fn active_view_key(&self) -> Option<&str> {
        self.model.groups[self.group_index(self.active_group_key()?)?]
            .tabs
            .active_key()
    }

    pub fn snapshot(&self) -> WorkbenchViewGridState {
        WorkbenchViewGridState {
            layout: self.model.root.as_ref().map(ViewLayoutNode::snapshot),
            groups: self
                .model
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
            active_group: self.model.active_group.clone(),
            maximized_group: self.model.maximized_group.clone(),
            expanded_group: self.model.expanded_group.clone(),
            expanded_restore: self.model.expanded_restore.clone(),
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
        self.model.groups.len()
    }

    pub fn group_bounds(&self, group: &str) -> Option<Rect> {
        self.group_index(group)
            .map(|index| self.model.groups[index].bounds)
    }

    pub fn group_view_keys(&self, group: &str) -> Option<Vec<String>> {
        self.group_index(group).map(|index| {
            self.model.groups[index]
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
        self.model.maximized_group = if self.model.maximized_group.as_deref() == Some(group) {
            None
        } else {
            Some(group.to_owned())
        };
        self.invalidate_layout();
        true
    }

    pub fn maximized_group(&self) -> Option<&str> {
        self.model.maximized_group.as_deref()
    }

    /// Temporary editor focus projection, excluded from layout snapshots.
    pub fn set_transient_maximized_group(&mut self, group: Option<String>) {
        let group = group.filter(|key| self.group_index(key).is_some());
        if self.model.transient_maximized_group != group {
            self.model.transient_maximized_group = group;
            self.invalidate_layout();
        }
    }

    pub fn toggle_expand_group(&mut self, group: &str) -> bool {
        if self.group_index(group).is_none() {
            return false;
        }
        self.model.maximized_group = None;
        if self.model.expanded_group.as_deref() == Some(group) {
            if let Some(state) = self.model.expanded_restore.take() {
                let mut next = self.model.next_split_id;
                self.model.root = Some(internal_layout_from_state(&state, &mut next));
                self.model.next_split_id = next;
            }
            self.model.expanded_group = None;
            self.invalidate_layout();
            return true;
        }
        if let Some(state) = self.model.expanded_restore.take() {
            let mut next = self.model.next_split_id;
            self.model.root = Some(internal_layout_from_state(&state, &mut next));
            self.model.next_split_id = next;
        }
        let Some(root) = self.model.root.as_ref() else {
            return false;
        };
        self.model.expanded_restore = Some(root.snapshot());
        if let Some(root) = self.model.root.as_mut() {
            expand_group_path(root, group, 0.82);
        }
        self.model.expanded_group = Some(group.to_owned());
        self.invalidate_layout();
        true
    }

    pub fn expanded_group(&self) -> Option<&str> {
        self.model.expanded_group.as_deref()
    }

    pub fn take_transfer_request(&mut self) -> Option<ViewTransferRequest> {
        self.model.pending_transfer.take()
    }

    pub fn request_float(&mut self, view: &str) -> bool {
        let Some((group_index, _tab_id)) = self.view_location(view) else {
            return false;
        };
        self.model.pending_transfer = Some(ViewTransferRequest {
            kind: ViewTransferKind::Float,
            view: view.to_owned(),
            source_group: self.model.groups[group_index].key.clone(),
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
        let source_group = self.model.groups[group_index].key.clone();
        let page = self.model.groups[group_index].tabs.take_page(tab_id)?;
        let (key, title, icon, closable, pinned, preview, content) = page.into_parts_with_icon();
        if self.model.groups[group_index].tabs.is_empty() && self.model.groups.len() > 1 {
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
        let id = self.model.next_split_id;
        self.model.next_split_id += 1;
        id
    }

    fn allocate_group_key(&mut self) -> String {
        loop {
            let key = format!("group-{}", self.model.next_group_id);
            self.model.next_group_id += 1;
            if self.group_index(&key).is_none() {
                return key;
            }
        }
    }

    fn group_index(&self, key: &str) -> Option<usize> {
        self.model.groups.iter().position(|group| group.key == key)
    }

    fn group_index_by_tabs(&self, id: WidgetId) -> Option<usize> {
        self.model
            .groups
            .iter()
            .position(|group| group.tabs.id() == id)
    }

    fn view_location(&self, key: &str) -> Option<(usize, TabId)> {
        self.model
            .groups
            .iter()
            .enumerate()
            .find_map(|(index, group)| group.view_id(key).map(|id| (index, id)))
    }

    fn remove_empty_group(&mut self, key: &str) {
        if self.model.groups.len() <= 1 {
            return;
        }
        if let Some(root) = self.model.root.take() {
            self.model.root = remove_group_from_layout(root, key);
        }
        if let Some(index) = self.group_index(key) {
            self.model.groups.remove(index);
        }
    }

    fn clear_group_emphasis(&mut self) {
        self.model.maximized_group = None;
        self.model.expanded_group = None;
        if let Some(state) = self.model.expanded_restore.take() {
            let mut next = self.model.next_split_id;
            self.model.root = Some(internal_layout_from_state(&state, &mut next));
            self.model.next_split_id = next;
        }
    }

    fn invalidate_layout(&mut self) {
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for group in &self.model.groups {
            if group.bounds.width() > 0.0 && group.bounds.height() > 0.0 {
                visitor(&group.tabs);
            }
        }
    }

    fn children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for group in &mut self.model.groups {
            if group.bounds.width() > 0.0 && group.bounds.height() > 0.0 {
                visitor(&mut group.tabs);
            }
        }
    }

    fn all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for group in &self.model.groups {
            visitor(&group.tabs);
        }
    }

    fn all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for group in &mut self.model.groups {
            visitor(&mut group.tabs);
        }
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

    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.layout_grid(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.geometry.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        self.render_grid(renderer);
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.handle_grid_event(ctx, event);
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
        for group in &mut self.model.groups {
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
        self.theme = *theme;
        if self.theme_managed {
            self.style = WorkbenchViewGridStyle::from_theme(theme);
            self.style_patch.apply_to(&mut self.style);
            for group in &mut self.model.groups {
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
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for WorkbenchViewGrid {

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.overlay_descriptor_grid()
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        self.render_overlay_grid(renderer);
    }
}

impl eui::BoundedSemanticsWidget for WorkbenchViewGrid {

    // Raw group slots avoid a filtering allocation or an unbounded pre-scan.
    // Inactive groups are holes; the caller reserves every slot before lookup.
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(self.model.groups.len())
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.model
            .groups
            .get(index)
            .filter(|group| group.bounds.width() > 0. && group.bounds.height() > 0.)
            .map(|group| &group.tabs as &dyn Widget)
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        self.model
            .groups
            .get_mut(index)
            .filter(|group| group.bounds.width() > 0. && group.bounds.height() > 0.)
            .map(|group| &mut group.tabs as &mut dyn Widget)
    }
}

impl eui::WidgetSurface for WorkbenchViewGrid {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        self.collect_icon_requests_grid(collector);
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.captures_pointer_before_children_grid(position)
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.all_children(visitor);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.all_children_mut(visitor);
    }
}

#[cfg(test)]
mod tests;
