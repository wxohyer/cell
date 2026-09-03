use std::collections::{BTreeMap, BTreeSet};

use eui::widgets::{PanelStyle, ScrollView};
use eui::{
    ContextMenu, EventContext, EventState, LayoutConstraints, MenuItem as ContextMenuItem,
    MenuItemId, PointerButton, PointerEventKind, Renderer, SemanticsRole, StrokeStyle, TextInput,
    Theme, TreeNode, TreeNodeIcon, TreeView, TreeViewState, TreeViewStyle, UiAction, UiActionKind,
    UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiKey, UiSelectionKey, Widget, WidgetId,
    WidgetInvalidation, WidgetSemantics, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;
use web_time::{Duration, Instant};

use crate::{
    ProjectExplorerAction, ProjectExplorerImportFile, ProjectExplorerItem, ProjectExplorerItemKind,
    ProjectExplorerItemState, ProjectExplorerModel, ProjectExplorerState,
};

const DEFAULT_SOURCE_ID: &str = "project";
const DOUBLE_CLICK_INTERVAL: Duration = Duration::from_millis(450);

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectBrowserViewMode {
    #[default]
    Tiles,
    List,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum ProjectBrowserSourceOrigin {
    Project,
    Library,
    Package,
    Custom(String),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProjectBrowserSourceCapabilities {
    pub browse: bool,
    pub mutate: bool,
    pub import: bool,
    pub instantiate: bool,
}

impl ProjectBrowserSourceCapabilities {
    pub const fn project() -> Self {
        Self {
            browse: true,
            mutate: true,
            import: true,
            instantiate: true,
        }
    }

    pub const fn read_only_library() -> Self {
        Self {
            browse: true,
            mutate: false,
            import: false,
            instantiate: true,
        }
    }
}

impl Default for ProjectBrowserSourceCapabilities {
    fn default() -> Self {
        Self::project()
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProjectBrowserSource {
    pub id: String,
    pub label: String,
    pub origin: ProjectBrowserSourceOrigin,
    pub capabilities: ProjectBrowserSourceCapabilities,
}

impl ProjectBrowserSource {
    pub fn project(label: impl Into<String>) -> Self {
        Self {
            id: DEFAULT_SOURCE_ID.into(),
            label: label.into(),
            origin: ProjectBrowserSourceOrigin::Project,
            capabilities: ProjectBrowserSourceCapabilities::project(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProjectBrowserSourceModel {
    pub source: ProjectBrowserSource,
    pub explorer: ProjectExplorerModel,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ProjectBrowserLocation {
    pub source_id: String,
    pub entry_key: String,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ProjectBrowserEntryRef {
    pub source_id: String,
    pub entry_key: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ProjectBrowserState {
    pub current_location: Option<ProjectBrowserLocation>,
    pub back_stack: Vec<ProjectBrowserLocation>,
    pub forward_stack: Vec<ProjectBrowserLocation>,
    pub selected_entry: Option<ProjectBrowserEntryRef>,
    #[serde(default)]
    pub selected_entries: Vec<ProjectBrowserEntryRef>,
    pub expanded_source_locations: Vec<ProjectBrowserLocation>,
    pub source_tree_visible: bool,
    pub asset_view_visible: bool,
    pub view_mode: ProjectBrowserViewMode,
    pub maximized: bool,
    pub source_scroll_offset: [f32; 2],
    pub asset_scroll_offset: [f32; 2],
}

impl Default for ProjectBrowserState {
    fn default() -> Self {
        Self {
            current_location: None,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            selected_entry: None,
            selected_entries: Vec::new(),
            expanded_source_locations: Vec::new(),
            source_tree_visible: true,
            asset_view_visible: true,
            view_mode: ProjectBrowserViewMode::Tiles,
            maximized: false,
            source_scroll_offset: [0.0, 0.0],
            asset_scroll_offset: [0.0, 0.0],
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProjectBrowserAction {
    Explorer {
        source_id: String,
        action: ProjectExplorerAction,
    },
    MaximizeRequested {
        maximized: bool,
    },
    StateChanged,
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum ProjectBrowserModelError {
    #[error("project browser source id is empty")]
    EmptySourceId,
    #[error("duplicate project browser source: {0}")]
    DuplicateSource(String),
    #[error("project browser source has invalid reserved identity: {0}")]
    InvalidProjectSourceIdentity(String),
    #[error("project browser entry key is empty")]
    EmptyEntryKey,
    #[error("duplicate project browser entry: {0}")]
    DuplicateEntry(String),
    #[error("project browser entry has missing parent: {0}")]
    MissingParent(String),
    #[error("project browser hierarchy contains a cycle at: {0}")]
    Cycle(String),
    #[error("project browser location is invalid: {0}")]
    InvalidLocation(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectBrowserStyle {
    pub header_height: f32,
    pub source_width: f32,
    pub row_height: f32,
    pub tile_width: f32,
    pub tile_height: f32,
    pub gap: f32,
    pub padding: f32,
    pub background: Color32,
    pub header_background: Color32,
    pub source_background: Color32,
    pub field: Color32,
    pub elevated: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
}

impl ProjectBrowserStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            header_height: 36.0,
            source_width: 220.0,
            row_height: 28.0,
            tile_width: 104.0,
            tile_height: 108.0,
            gap: 8.0,
            padding: 8.0,
            background: theme.palette.canvas,
            header_background: theme.palette.surface,
            source_background: theme.palette.surface,
            field: theme.palette.field,
            elevated: theme.palette.elevated,
            border: theme.palette.border,
            text: theme.palette.text,
            muted: theme.palette.muted,
            accent: theme.palette.accent,
        }
    }
}

impl Default for ProjectBrowserStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProjectBrowserStylePatch {
    pub header_height: Option<f32>,
    pub source_width: Option<f32>,
    pub tile_width: Option<f32>,
}

impl ProjectBrowserStylePatch {
    fn apply_to(self, style: &mut ProjectBrowserStyle) {
        if let Some(value) = self.header_height {
            style.header_height = value.max(28.0);
        }
        if let Some(value) = self.source_width {
            style.source_width = value.max(140.0);
        }
        if let Some(value) = self.tile_width {
            style.tile_width = value.max(72.0);
            style.tile_height = (style.tile_width + 4.0).max(84.0);
        }
    }

    fn merge(&mut self, newer: Self) {
        if newer.header_height.is_some() {
            self.header_height = newer.header_height;
        }
        if newer.source_width.is_some() {
            self.source_width = newer.source_width;
        }
        if newer.tile_width.is_some() {
            self.tile_width = newer.tile_width;
        }
    }
}

#[derive(Clone)]
struct SourceData {
    source: ProjectBrowserSource,
    explorer_state: ProjectExplorerState,
    message: String,
    items: BTreeMap<String, ProjectExplorerItem>,
}

struct ProjectAssetView {
    id: WidgetId,
    items: Vec<ProjectExplorerItem>,
    mode: ProjectBrowserViewMode,
    style: ProjectBrowserStyle,
    bounds: Rect,
    hovered: Option<usize>,
    selected_key: Option<String>,
    selected_keys: BTreeSet<String>,
    selection_anchor: Option<usize>,
    toggle_selection: bool,
    range_selection: bool,
    focused_index: Option<usize>,
    pressed_index: Option<usize>,
    last_click: Option<(String, Instant)>,
    dirty: bool,
    layout_dirty: bool,
}

impl ProjectAssetView {
    fn new(style: ProjectBrowserStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            items: Vec::new(),
            mode: ProjectBrowserViewMode::Tiles,
            style,
            bounds: zero_rect(),
            hovered: None,
            selected_key: None,
            selected_keys: BTreeSet::new(),
            selection_anchor: None,
            toggle_selection: false,
            range_selection: false,
            focused_index: None,
            pressed_index: None,
            last_click: None,
            dirty: true,
            layout_dirty: true,
        }
    }

    fn set_items(&mut self, mut items: Vec<ProjectExplorerItem>) {
        items.sort_by(|left, right| item_sort_key(left).cmp(&item_sort_key(right)));
        let selected = self.selected_key.as_deref();
        if selected.is_some_and(|key| !items.iter().any(|item| item.key == key)) {
            self.selected_key = None;
        }
        self.selected_keys
            .retain(|key| items.iter().any(|item| &item.key == key));
        self.items = items;
        self.selection_anchor = None;
        self.last_click = None;
        self.focused_index = self
            .selected_key
            .as_deref()
            .and_then(|key| self.items.iter().position(|item| item.key == key))
            .or_else(|| (!self.items.is_empty()).then_some(0));
        self.hovered = None;
        self.pressed_index = None;
        self.layout_dirty = true;
        self.dirty = true;
    }

    fn set_mode(&mut self, mode: ProjectBrowserViewMode) {
        if self.mode != mode {
            self.mode = mode;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    fn set_selected_key(&mut self, key: Option<&str>) {
        let next = key.filter(|key| self.items.iter().any(|item| item.key == *key));
        let selection_matches = match next {
            Some(key) => self.selected_keys.len() == 1 && self.selected_keys.contains(key),
            None => self.selected_keys.is_empty(),
        };
        if self.selected_key.as_deref() != next || !selection_matches {
            self.selected_key = next.map(str::to_owned);
            self.selected_keys.clear();
            if let Some(key) = next {
                self.selected_keys.insert(key.to_owned());
            }
            self.focused_index =
                next.and_then(|key| self.items.iter().position(|item| item.key == key));
            self.dirty = true;
        }
    }

    fn set_selected_keys(&mut self, keys: impl IntoIterator<Item = String>, primary: Option<&str>) {
        self.selected_keys = keys
            .into_iter()
            .filter(|key| self.items.iter().any(|item| item.key == *key))
            .collect();
        self.selected_key = primary
            .filter(|key| self.selected_keys.contains(*key))
            .map(str::to_owned)
            .or_else(|| self.selected_keys.iter().next().cloned());
        self.focused_index = self
            .selected_key
            .as_deref()
            .and_then(|key| self.items.iter().position(|item| item.key == key));
        self.dirty = true;
    }

    fn item_at(&self, position: Vec2) -> Option<usize> {
        if !rect_contains(self.bounds, position) || self.items.is_empty() {
            return None;
        }
        let index = match self.mode {
            ProjectBrowserViewMode::List => {
                ((position.y - self.bounds.min.y) / self.style.row_height).floor() as usize
            }
            ProjectBrowserViewMode::Tiles => {
                let relative = position - self.bounds.min - Vec2::splat(self.style.padding);
                if relative.x < 0.0 || relative.y < 0.0 {
                    return None;
                }
                let stride_x = self.style.tile_width + self.style.gap;
                let stride_y = self.style.tile_height + self.style.gap;
                let column = (relative.x / stride_x).floor() as usize;
                let row = (relative.y / stride_y).floor() as usize;
                let index = row
                    .checked_mul(self.tile_columns(self.bounds.width()))?
                    .checked_add(column)?;
                let bounds = self.item_bounds(index)?;
                if !rect_contains(bounds, position) {
                    return None;
                }
                index
            }
        };
        (index < self.items.len()).then_some(index)
    }

    fn selection_value(&self, index: usize) -> UiActionValue {
        UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::Text(self.items[index].key.clone())),
        }
    }

    fn emit_selection(&mut self, index: usize, output: &mut WidgetUpdate) {
        let key = self.items[index].key.clone();
        if self.range_selection
            && let Some(anchor) = self.selection_anchor
        {
            let (start, end) = if anchor <= index {
                (anchor, index)
            } else {
                (index, anchor)
            };
            self.selected_keys = self.items[start..=end]
                .iter()
                .map(|item| item.key.clone())
                .collect();
        } else if self.toggle_selection {
            if self.selected_keys.contains(&key) && self.selected_keys.len() > 1 {
                self.selected_keys.remove(&key);
            } else {
                self.selected_keys.insert(key.clone());
            }
            self.selection_anchor = Some(index);
        } else {
            self.selected_keys.clear();
            self.selected_keys.insert(key.clone());
            self.selection_anchor = Some(index);
        }
        self.selected_key = if self.selected_keys.contains(&key) {
            Some(key)
        } else {
            self.selected_keys.iter().next().cloned()
        };
        self.focused_index = self
            .selected_key
            .as_deref()
            .and_then(|key| self.items.iter().position(|item| item.key == key))
            .or(Some(index));
        let primary_index = self.focused_index.unwrap_or(index);
        output.actions.push(
            UiAction::new(self.id, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: primary_index,
                    key: self.selected_key.clone().map(UiSelectionKey::Text),
                },
            ),
        );
        self.dirty = true;
    }

    fn emit_activation(&self, index: usize, output: &mut WidgetUpdate) {
        output.actions.push(
            UiAction::new(self.id, UiActionKind::Activated).with_value(self.selection_value(index)),
        );
    }

    fn tile_columns(&self, width: f32) -> usize {
        let available = (width - self.style.padding * 2.0).max(self.style.tile_width);
        ((available + self.style.gap) / (self.style.tile_width + self.style.gap))
            .floor()
            .max(1.0) as usize
    }

    fn item_bounds(&self, index: usize) -> Option<Rect> {
        if index >= self.items.len() {
            return None;
        }
        let style = self.style;
        Some(match self.mode {
            ProjectBrowserViewMode::List => {
                let y = self.bounds.min.y + index as f32 * style.row_height;
                Rect::from_min_max(
                    Vec2::new(self.bounds.min.x, y),
                    Vec2::new(self.bounds.max.x, y + style.row_height),
                )
            }
            ProjectBrowserViewMode::Tiles => {
                let columns = self.tile_columns(self.bounds.width());
                let column = index % columns;
                let row = index / columns;
                let x = self.bounds.min.x
                    + style.padding
                    + column as f32 * (style.tile_width + style.gap);
                let y = self.bounds.min.y
                    + style.padding
                    + row as f32 * (style.tile_height + style.gap);
                Rect::from_min_max(
                    Vec2::new(x, y),
                    Vec2::new(x + style.tile_width, y + style.tile_height),
                )
            }
        })
    }

    fn visible_range(&self, clip: Rect, overscan_rows: usize) -> std::ops::Range<usize> {
        if self.items.is_empty() || clip.max.y < self.bounds.min.y || clip.min.y > self.bounds.max.y
        {
            return 0..0;
        }
        let (row_height, columns, top) = match self.mode {
            ProjectBrowserViewMode::List => (self.style.row_height, 1, self.bounds.min.y),
            ProjectBrowserViewMode::Tiles => (
                self.style.tile_height + self.style.gap,
                self.tile_columns(self.bounds.width()),
                self.bounds.min.y + self.style.padding,
            ),
        };
        let first_row = (((clip.min.y - top) / row_height).floor().max(0.0) as usize)
            .saturating_sub(overscan_rows);
        let last_row = (((clip.max.y - top) / row_height).ceil().max(0.0) as usize)
            .saturating_add(overscan_rows);
        let start = first_row.saturating_mul(columns).min(self.items.len());
        let end = last_row
            .saturating_add(1)
            .saturating_mul(columns)
            .min(self.items.len());
        start..end.max(start)
    }
}

impl Widget for ProjectAssetView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::new(720.0, f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let width = if constraints.max.x.is_finite() {
            constraints
                .max
                .x
                .max(self.style.tile_width + self.style.padding * 2.0)
        } else {
            720.0
        };
        let height = match self.mode {
            ProjectBrowserViewMode::List => self.items.len() as f32 * self.style.row_height,
            ProjectBrowserViewMode::Tiles => {
                let available = (width - self.style.padding * 2.0).max(self.style.tile_width);
                let columns = ((available + self.style.gap)
                    / (self.style.tile_width + self.style.gap))
                    .floor()
                    .max(1.0) as usize;
                let rows = self.items.len().div_ceil(columns);
                self.style.padding * 2.0
                    + rows as f32 * self.style.tile_height
                    + rows.saturating_sub(1) as f32 * self.style.gap
            }
        };
        constraints.constrain(Vec2::new(width, height.max(self.style.row_height)))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: eui::MotionTheme,
    ) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        if let Some(pointer) = interaction.pointer {
            let hovered = self.item_at(pointer.position);
            if self.hovered != hovered {
                self.hovered = hovered;
                self.dirty = true;
            }
            if pointer.pressed {
                self.pressed_index = hovered;
            }
            if pointer.released {
                let pressed = self.pressed_index.take();
                if let Some(index) = hovered.filter(|index| {
                    Some(*index) == pressed && self.items[*index].capabilities.select
                }) {
                    let key = self.items[index].key.clone();
                    self.emit_selection(index, &mut output);
                    let now = Instant::now();
                    let double_click = self.last_click.as_ref().is_some_and(|(previous, at)| {
                        previous == &key && now.duration_since(*at) <= DOUBLE_CLICK_INTERVAL
                    });
                    if double_click {
                        self.emit_activation(index, &mut output);
                        self.last_click = None;
                    } else {
                        self.last_click = Some((key, now));
                    }
                }
            }
        }
        if let Some(edit) = interaction.text_edit {
            self.toggle_selection = false;
            self.range_selection = false;
            let current = self
                .focused_index
                .or_else(|| (!self.items.is_empty()).then_some(0));
            let next = if edit.move_to_start {
                (!self.items.is_empty()).then_some(0)
            } else if edit.move_to_end {
                self.items.len().checked_sub(1)
            } else if edit.move_up > 0 || edit.move_left > 0 {
                current.map(|index| index.saturating_sub(1))
            } else if edit.move_down > 0 || edit.move_right > 0 {
                current.map(|index| (index + 1).min(self.items.len().saturating_sub(1)))
            } else {
                current
            };
            if next != self.focused_index {
                self.focused_index = next;
                self.dirty = true;
            }
            if edit.submit
                && let Some(index) = self.focused_index
                && self.items.get(index).is_some_and(|item| {
                    item.capabilities.select
                        && (item.capabilities.open
                            || matches!(
                                item.kind,
                                ProjectExplorerItemKind::ProjectRoot
                                    | ProjectExplorerItemKind::Folder
                            ))
                })
            {
                self.emit_selection(index, &mut output);
                self.emit_activation(index, &mut output);
            }
        }
        output
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            if pointer.button == PointerButton::Primary
                && pointer.kind == PointerEventKind::Down
                && self.item_at(pointer.position).is_some()
            {
                self.toggle_selection = pointer.modifiers.command || pointer.modifiers.control;
                self.range_selection = pointer.modifiers.shift;
                ctx.request_focus();
                ctx.capture_pointer();
            }
            if pointer.button == PointerButton::Primary
                && matches!(
                    pointer.kind,
                    PointerEventKind::Up | PointerEventKind::Cancel
                )
            {
                ctx.release_pointer();
            }
            if pointer.button == PointerButton::Secondary
                && pointer.kind == PointerEventKind::Down
                && let Some(index) = self
                    .item_at(pointer.position)
                    .filter(|index| self.items[*index].capabilities.select)
            {
                let key = self.items[index].key.clone();
                self.selected_key = Some(key.clone());
                self.selected_keys.clear();
                self.selected_keys.insert(key);
                self.focused_index = Some(index);
                ctx.request_focus();
                ctx.emit_action_value(UiActionKind::SelectionChanged, self.selection_value(index));
                ctx.emit_action_value(UiActionKind::ContextRequested, self.selection_value(index));
                ctx.request_paint();
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        if self.items.is_empty() {
            renderer.draw_text(
                self.bounds.min + Vec2::new(14.0, 18.0),
                "当前目录为空",
                self.style.muted,
                11.0,
                Some((self.bounds.width() - 28.0).max(0.0)),
            );
            return;
        }
        let clip = renderer.clip_rect().unwrap_or(self.bounds);
        for index in self.visible_range(clip, 1) {
            let item = &self.items[index];
            let bounds = self
                .item_bounds(index)
                .expect("visible range only contains existing items");
            let selected = self.selected_keys.contains(&item.key);
            let hovered = self.hovered == Some(index);
            let focused = self.focused_index == Some(index);
            let fill = if selected {
                Some(self.style.field)
            } else if hovered {
                Some(self.style.elevated)
            } else {
                None
            };
            let stroke = selected
                .then_some(StrokeStyle::new(self.style.accent, 1.0))
                .or_else(|| focused.then_some(StrokeStyle::new(self.style.border, 1.0)));
            renderer.draw_rounded_rect(bounds, CornerRadii::same(4.0), fill, stroke);
            match self.mode {
                ProjectBrowserViewMode::List => {
                    renderer.draw_text(
                        bounds.min + Vec2::new(8.0, 7.0),
                        item_kind_glyph(&item.kind),
                        self.style.muted,
                        11.0,
                        Some(26.0),
                    );
                    renderer.draw_text(
                        bounds.min + Vec2::new(34.0, 7.0),
                        &item.label,
                        self.style.text,
                        11.0,
                        Some((bounds.width() * 0.62 - 34.0).max(0.0)),
                    );
                    renderer.draw_text(
                        Vec2::new(bounds.min.x + bounds.width() * 0.65, bounds.min.y + 7.0),
                        item_kind_label(&item.kind),
                        self.style.muted,
                        10.0,
                        Some((bounds.width() * 0.32).max(0.0)),
                    );
                }
                ProjectBrowserViewMode::Tiles => {
                    let preview = Rect::from_min_max(
                        bounds.min + Vec2::new(5.0, 5.0),
                        Vec2::new(bounds.max.x - 5.0, bounds.max.y - 27.0),
                    );
                    renderer.draw_rounded_rect(
                        preview,
                        CornerRadii::same(4.0),
                        Some(if matches!(item.kind, ProjectExplorerItemKind::Folder) {
                            self.style.header_background
                        } else {
                            self.style.elevated
                        }),
                        Some(StrokeStyle::new(self.style.border, 1.0)),
                    );
                    let glyph_size = if matches!(item.kind, ProjectExplorerItemKind::Folder) {
                        13.0
                    } else {
                        22.0
                    };
                    renderer.draw_text(
                        preview.min + Vec2::new(10.0, 14.0),
                        item_kind_glyph(&item.kind),
                        if selected {
                            self.style.accent
                        } else {
                            self.style.muted
                        },
                        glyph_size,
                        Some((preview.width() - 20.0).max(0.0)),
                    );
                    renderer.draw_text(
                        Vec2::new(bounds.min.x + 6.0, bounds.max.y - 19.0),
                        &item.label,
                        self.style.text,
                        10.5,
                        Some((bounds.width() - 12.0).max(0.0)),
                    );
                }
            }
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::List).with_label("Asset View")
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

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.style = ProjectBrowserStyle::from_theme(theme);
        self.layout_dirty = true;
        self.dirty = true;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub struct ProjectBrowser {
    id: WidgetId,
    sources: BTreeMap<String, SourceData>,
    source_order: Vec<String>,
    state: ProjectBrowserState,
    source_tree_scroll: ScrollView,
    asset_scroll: ScrollView,
    tree_locations: BTreeMap<String, ProjectBrowserLocation>,
    tree_entries: BTreeMap<String, ProjectBrowserEntryRef>,
    style: ProjectBrowserStyle,
    style_patch: ProjectBrowserStylePatch,
    bounds: Rect,
    source_bounds: Rect,
    asset_bounds: Rect,
    toolbar_bounds: [Rect; 9],
    breadcrumb_hits: Vec<(Rect, ProjectBrowserLocation, String)>,
    hovered_toolbar: Option<usize>,
    pressed_toolbar: Option<usize>,
    hovered_breadcrumb: Option<usize>,
    pressed_breadcrumb: Option<usize>,
    rename_input: TextInput,
    rename_target: Option<ProjectBrowserEntryRef>,
    rename_was_focused: bool,
    pending_delete: Option<ProjectBrowserEntryRef>,
    context_menu: ContextMenu,
    context_rename: MenuItemId,
    context_delete: MenuItemId,
    context_target: Option<ProjectBrowserEntryRef>,
    context_pointer: Option<Vec2>,
    drag_entries: Vec<ProjectBrowserEntryRef>,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for ProjectBrowser {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectBrowser {
    pub fn new() -> Self {
        let style = ProjectBrowserStyle::default();
        let mut tree = TreeView::new();
        configure_tree_style(&mut tree, &Theme::default());
        let mut source_tree_scroll = ScrollView::with_content(Box::new(tree));
        configure_scroll_style(&mut source_tree_scroll, &Theme::default());
        let mut asset_scroll = ScrollView::with_content(Box::new(ProjectAssetView::new(style)));
        configure_scroll_style(&mut asset_scroll, &Theme::default());
        let mut context_menu = ContextMenu::themed();
        let context_rename = context_menu.add_item(ContextMenuItem::new("重命名"));
        let context_delete = context_menu.add_item(ContextMenuItem::new("删除"));
        Self {
            id: Uuid::new_v4(),
            sources: BTreeMap::new(),
            source_order: Vec::new(),
            state: ProjectBrowserState::default(),
            source_tree_scroll,
            asset_scroll,
            tree_locations: BTreeMap::new(),
            tree_entries: BTreeMap::new(),
            style,
            style_patch: ProjectBrowserStylePatch::default(),
            bounds: zero_rect(),
            source_bounds: zero_rect(),
            asset_bounds: zero_rect(),
            toolbar_bounds: [zero_rect(); 9],
            breadcrumb_hits: Vec::new(),
            hovered_toolbar: None,
            pressed_toolbar: None,
            hovered_breadcrumb: None,
            pressed_breadcrumb: None,
            rename_input: TextInput::new(),
            rename_target: None,
            rename_was_focused: false,
            pending_delete: None,
            context_menu,
            context_rename,
            context_delete,
            context_target: None,
            context_pointer: None,
            drag_entries: Vec::new(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    fn source_tree(&self) -> &TreeView {
        self.source_tree_scroll
            .content()
            .and_then(|content| content.as_any().downcast_ref::<TreeView>())
            .expect("ProjectBrowser source content must remain a TreeView")
    }

    fn source_tree_mut(&mut self) -> &mut TreeView {
        self.source_tree_scroll
            .content_mut()
            .and_then(|content| content.as_any_mut().downcast_mut::<TreeView>())
            .expect("ProjectBrowser source content must remain a TreeView")
    }

    fn asset_view(&self) -> &ProjectAssetView {
        self.asset_scroll
            .content()
            .and_then(|content| content.as_any().downcast_ref::<ProjectAssetView>())
            .expect("ProjectBrowser asset content must remain ProjectAssetView")
    }

    fn asset_view_mut(&mut self) -> &mut ProjectAssetView {
        self.asset_scroll
            .content_mut()
            .and_then(|content| content.as_any_mut().downcast_mut::<ProjectAssetView>())
            .expect("ProjectBrowser asset content must remain ProjectAssetView")
    }

    pub fn set_model(
        &mut self,
        model: ProjectExplorerModel,
    ) -> Result<(), ProjectBrowserModelError> {
        let label = model
            .items
            .iter()
            .find(|item| matches!(item.kind, ProjectExplorerItemKind::ProjectRoot))
            .map(|item| item.label.clone())
            .unwrap_or_else(|| model.title.clone());
        self.upsert_source(ProjectBrowserSourceModel {
            source: ProjectBrowserSource::project(label),
            explorer: model,
        })
    }

    /// Inserts or replaces one source without discarding the other mounted
    /// project, library, or package sources.
    pub fn upsert_source(
        &mut self,
        source_model: ProjectBrowserSourceModel,
    ) -> Result<(), ProjectBrowserModelError> {
        let (source_id, data) = validated_source_data(source_model)?;
        if !self.sources.contains_key(&source_id) {
            if source_id == DEFAULT_SOURCE_ID {
                self.source_order.insert(0, source_id.clone());
            } else {
                self.source_order.push(source_id.clone());
            }
        }
        self.sources.insert(source_id, data);
        self.repair_state_after_model_change();
        self.rebuild_source_tree();
        self.rebuild_asset_items();
        self.layout_dirty = true;
        self.dirty = true;
        Ok(())
    }

    pub fn set_sources(
        &mut self,
        sources: Vec<ProjectBrowserSourceModel>,
    ) -> Result<(), ProjectBrowserModelError> {
        let mut next = BTreeMap::new();
        let mut order = Vec::with_capacity(sources.len());
        for source_model in sources {
            let (source_id, data) = validated_source_data(source_model)?;
            if next.contains_key(&source_id) {
                return Err(ProjectBrowserModelError::DuplicateSource(source_id));
            }
            order.push(source_id.clone());
            next.insert(source_id, data);
        }
        self.sources = next;
        self.source_order = order;
        self.repair_state_after_model_change();
        self.rebuild_source_tree();
        self.rebuild_asset_items();
        self.layout_dirty = true;
        self.dirty = true;
        Ok(())
    }

    fn repair_state_after_model_change(&mut self) {
        if self
            .state
            .current_location
            .as_ref()
            .is_some_and(|location| self.valid_location(location))
        {
            // Preserve the current location across snapshot generations.
        } else {
            self.state.current_location = self.first_root_location();
            self.state.back_stack.clear();
            self.state.forward_stack.clear();
        }
        let valid_locations = self
            .sources
            .iter()
            .filter(|(_, source)| source.source.capabilities.browse)
            .flat_map(|(source_id, source)| {
                source.items.values().filter_map(move |item| {
                    matches!(
                        item.kind,
                        ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                    )
                    .then(|| ProjectBrowserLocation {
                        source_id: source_id.clone(),
                        entry_key: item.key.clone(),
                    })
                })
            })
            .collect::<BTreeSet<_>>();
        self.state
            .back_stack
            .retain(|location| valid_locations.contains(location));
        self.state
            .forward_stack
            .retain(|location| valid_locations.contains(location));
        let sources = &self.sources;
        let current_location = self.state.current_location.clone();
        let asset_view_visible = self.state.asset_view_visible;
        let selection_source = if asset_view_visible {
            current_location
                .as_ref()
                .map(|location| location.source_id.clone())
        } else {
            self.state
                .selected_entry
                .as_ref()
                .map(|entry| entry.source_id.clone())
                .or_else(|| {
                    self.state
                        .selected_entries
                        .first()
                        .map(|entry| entry.source_id.clone())
                })
                .or_else(|| {
                    current_location
                        .as_ref()
                        .map(|location| location.source_id.clone())
                })
        };
        let selection_is_visible = |entry: &ProjectBrowserEntryRef| {
            selection_source.as_deref() == Some(entry.source_id.as_str())
                && sources.get(&entry.source_id).is_some_and(|source| {
                    source.source.capabilities.browse
                        && source.items.get(&entry.entry_key).is_some_and(|item| {
                            item.capabilities.select
                                && (!asset_view_visible
                                    || current_location.as_ref().is_some_and(|location| {
                                        item.parent_key.as_deref()
                                            == Some(location.entry_key.as_str())
                                    }))
                        })
                })
        };
        if self
            .state
            .selected_entry
            .as_ref()
            .is_some_and(|entry| !selection_is_visible(entry))
        {
            self.state.selected_entry = None;
        }
        self.state
            .selected_entries
            .retain(|entry| selection_is_visible(entry));
        if self.state.selected_entries.is_empty() {
            if let Some(selected) = self.state.selected_entry.clone() {
                self.state.selected_entries.push(selected);
            }
        } else if self
            .state
            .selected_entry
            .as_ref()
            .is_none_or(|entry| !self.state.selected_entries.contains(entry))
        {
            self.state.selected_entry = self.state.selected_entries.first().cloned();
        }
        let rename_valid = self
            .rename_target
            .as_ref()
            .is_none_or(|entry| self.entry_can_mutate(entry, |item| item.capabilities.rename));
        if !rename_valid {
            self.finish_rename();
        }
        if self
            .pending_delete
            .as_ref()
            .is_some_and(|entry| !self.entry_can_mutate(entry, |item| item.capabilities.delete))
        {
            self.pending_delete = None;
        }
        let sources = &self.sources;
        self.drag_entries.retain(|entry| {
            sources.get(&entry.source_id).is_some_and(|source| {
                source.source.capabilities.browse && source.items.contains_key(&entry.entry_key)
            })
        });
    }

    fn first_root_location(&self) -> Option<ProjectBrowserLocation> {
        self.source_order.iter().find_map(|source_id| {
            let source = self.sources.get(source_id)?;
            if !source.source.capabilities.browse {
                return None;
            }
            source
                .items
                .values()
                .find(|item| matches!(item.kind, ProjectExplorerItemKind::ProjectRoot))
                .map(|item| ProjectBrowserLocation {
                    source_id: source_id.clone(),
                    entry_key: item.key.clone(),
                })
        })
    }

    fn valid_location(&self, location: &ProjectBrowserLocation) -> bool {
        self.sources.get(&location.source_id).is_some_and(|source| {
            source.source.capabilities.browse
                && source.items.get(&location.entry_key).is_some_and(|item| {
                    item.capabilities.select
                        && matches!(
                            item.kind,
                            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                        )
                })
        })
    }

    fn valid_entry(&self, entry: &ProjectBrowserEntryRef) -> bool {
        self.sources.get(&entry.source_id).is_some_and(|source| {
            source.source.capabilities.browse
                && source
                    .items
                    .get(&entry.entry_key)
                    .is_some_and(|item| item.capabilities.select)
        })
    }

    fn entry_can_mutate(
        &self,
        entry: &ProjectBrowserEntryRef,
        capability: impl FnOnce(&ProjectExplorerItem) -> bool,
    ) -> bool {
        self.sources.get(&entry.source_id).is_some_and(|source| {
            source.source.capabilities.browse
                && source.source.capabilities.mutate
                && source.items.get(&entry.entry_key).is_some_and(capability)
        })
    }

    fn reconcile_transient_targets_with_selection(&mut self) {
        if self
            .pending_delete
            .as_ref()
            .is_some_and(|entry| !self.state.selected_entries.contains(entry))
        {
            self.pending_delete = None;
        }
        if self
            .rename_target
            .as_ref()
            .is_some_and(|entry| self.state.selected_entry.as_ref() != Some(entry))
        {
            self.finish_rename();
        }
    }

    fn source_for_current_location(&self) -> Option<&SourceData> {
        let location = self.state.current_location.as_ref()?;
        self.sources.get(&location.source_id)
    }

    fn selected_item(&self) -> Option<(&SourceData, &ProjectExplorerItem)> {
        let selected = self.state.selected_entry.as_ref()?;
        let source = self.sources.get(&selected.source_id)?;
        Some((source, source.items.get(&selected.entry_key)?))
    }

    fn current_location_item(&self) -> Option<(&SourceData, &ProjectExplorerItem)> {
        let location = self.state.current_location.as_ref()?;
        let source = self.sources.get(&location.source_id)?;
        Some((source, source.items.get(&location.entry_key)?))
    }

    fn rebuild_source_tree(&mut self) {
        self.rebuild_source_tree_with_expansion(false);
    }

    fn rebuild_source_tree_with_expansion(&mut self, restore_exactly: bool) {
        let first_populated_build = self.source_tree().roots().is_empty();
        let previous = self.source_tree().state();
        let mut tree_locations = BTreeMap::new();
        let mut tree_entries = BTreeMap::new();
        let mut roots = Vec::new();
        let include_assets = !self.state.asset_view_visible;
        for source_id in &self.source_order {
            let Some(source) = self.sources.get(source_id) else {
                continue;
            };
            let visible_keys = source
                .items
                .values()
                .filter(|item| {
                    include_assets
                        || matches!(
                            item.kind,
                            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                        )
                })
                .filter(|item| {
                    matches!(
                        item.kind,
                        ProjectExplorerItemKind::ProjectRoot
                            | ProjectExplorerItemKind::Folder
                            | ProjectExplorerItemKind::Blueprint
                            | ProjectExplorerItemKind::UiDocument
                            | ProjectExplorerItemKind::Scene
                            | ProjectExplorerItemKind::Prefab
                            | ProjectExplorerItemKind::Code
                            | ProjectExplorerItemKind::Model
                            | ProjectExplorerItemKind::Material
                            | ProjectExplorerItemKind::Texture
                            | ProjectExplorerItemKind::Image
                            | ProjectExplorerItemKind::Font
                            | ProjectExplorerItemKind::Audio
                            | ProjectExplorerItemKind::Animation
                            | ProjectExplorerItemKind::Document
                            | ProjectExplorerItemKind::Binary
                            | ProjectExplorerItemKind::Custom(_)
                    )
                })
                .map(|item| item.key.clone())
                .collect::<BTreeSet<_>>();
            let mut children = BTreeMap::<Option<String>, Vec<String>>::new();
            for key in &visible_keys {
                let item = &source.items[key];
                let parent = item
                    .parent_key
                    .as_ref()
                    .filter(|parent| visible_keys.contains(*parent))
                    .cloned();
                children.entry(parent).or_default().push(key.clone());
            }
            for keys in children.values_mut() {
                keys.sort_by(|left, right| {
                    item_sort_key(&source.items[left]).cmp(&item_sort_key(&source.items[right]))
                });
            }
            for root_key in children.get(&None).cloned().unwrap_or_default() {
                roots.push(build_source_node(
                    source_id,
                    &root_key,
                    source,
                    &children,
                    &mut tree_locations,
                    &mut tree_entries,
                ));
            }
        }
        self.tree_locations = tree_locations;
        self.tree_entries = tree_entries;
        let default_expanded_keys = roots
            .iter()
            .map(|root| root.key.clone())
            .collect::<Vec<_>>();
        let selected_key = self
            .state
            .selected_entry
            .as_ref()
            .filter(|_| include_assets)
            .and_then(|entry| self.ui_key_for_entry(entry))
            .or_else(|| {
                self.state
                    .current_location
                    .as_ref()
                    .and_then(|location| self.ui_key_for_location(location))
            });
        let expanded_keys = if restore_exactly {
            self.state
                .expanded_source_locations
                .iter()
                .filter_map(|location| self.ui_key_for_location(location))
                .collect()
        } else if self.state.expanded_source_locations.is_empty() {
            if first_populated_build {
                default_expanded_keys
            } else {
                previous.expanded_keys
            }
        } else {
            self.state
                .expanded_source_locations
                .iter()
                .filter_map(|location| self.ui_key_for_location(location))
                .collect()
        };
        let tree = self.source_tree_mut();
        tree.set_roots(roots);
        tree.restore_state(&TreeViewState {
            selected_key,
            expanded_keys,
        });
    }

    fn rebuild_asset_items(&mut self) {
        let Some(location) = self.state.current_location.clone() else {
            self.asset_view_mut().set_items(Vec::new());
            return;
        };
        let items = self
            .sources
            .get(&location.source_id)
            .filter(|source| source.source.capabilities.browse)
            .map(|source| {
                source
                    .items
                    .values()
                    .filter(|item| item.parent_key.as_deref() == Some(location.entry_key.as_str()))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let selected_key = self
            .state
            .selected_entry
            .as_ref()
            .filter(|entry| entry.source_id == location.source_id)
            .map(|entry| entry.entry_key.clone());
        let mode = self.state.view_mode;
        let selected_keys = self
            .state
            .selected_entries
            .iter()
            .filter(|entry| entry.source_id == location.source_id)
            .map(|entry| entry.entry_key.clone())
            .collect::<Vec<_>>();
        let asset = self.asset_view_mut();
        asset.set_items(items);
        asset.set_mode(mode);
        if selected_keys.is_empty() {
            asset.set_selected_key(selected_key.as_deref());
        } else {
            asset.set_selected_keys(selected_keys, selected_key.as_deref());
        }
    }

    fn ui_key_for_location(&self, location: &ProjectBrowserLocation) -> Option<String> {
        self.tree_locations
            .iter()
            .find_map(|(key, candidate)| (candidate == location).then_some(key.clone()))
    }

    fn ui_key_for_entry(&self, entry: &ProjectBrowserEntryRef) -> Option<String> {
        self.tree_entries
            .iter()
            .find_map(|(key, candidate)| (candidate == entry).then_some(key.clone()))
    }

    pub fn snapshot(&self) -> ProjectBrowserState {
        let mut state = self.state.clone();
        let tree_state = self.source_tree().state();
        state.expanded_source_locations = tree_state
            .expanded_keys
            .iter()
            .filter_map(|key| self.tree_locations.get(key).cloned())
            .collect();
        let source_scroll = self.source_tree_scroll.scroll_offset();
        let asset_scroll = self.asset_scroll.scroll_offset();
        state.source_scroll_offset = [source_scroll.x, source_scroll.y];
        state.asset_scroll_offset = [asset_scroll.x, asset_scroll.y];
        state
    }

    pub fn restore(&mut self, state: &ProjectBrowserState) {
        self.state = state.clone();
        self.repair_state_after_model_change();
        self.rebuild_source_tree_with_expansion(true);
        self.rebuild_asset_items();
        self.source_tree_scroll.set_scroll_offset(Vec2::new(
            state.source_scroll_offset[0],
            state.source_scroll_offset[1],
        ));
        self.asset_scroll.set_scroll_offset(Vec2::new(
            state.asset_scroll_offset[0],
            state.asset_scroll_offset[1],
        ));
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn current_location(&self) -> Option<&ProjectBrowserLocation> {
        self.state.current_location.as_ref()
    }

    pub fn selected_entry(&self) -> Option<&ProjectBrowserEntryRef> {
        self.state.selected_entry.as_ref()
    }

    pub fn selected_entries(&self) -> &[ProjectBrowserEntryRef] {
        &self.state.selected_entries
    }

    pub fn source(&self, source_id: &str) -> Option<&ProjectBrowserSource> {
        self.sources.get(source_id).map(|source| &source.source)
    }

    pub fn navigate_to(&mut self, location: ProjectBrowserLocation) -> bool {
        if !self.valid_location(&location)
            || self.state.current_location.as_ref() == Some(&location)
        {
            return false;
        }
        if let Some(current) = self.state.current_location.replace(location.clone()) {
            self.state.back_stack.push(current);
        }
        self.state.forward_stack.clear();
        self.state.selected_entry = None;
        self.state.selected_entries.clear();
        self.pending_delete = None;
        self.finish_rename();
        self.rebuild_source_tree();
        self.rebuild_asset_items();
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn go_back(&mut self) -> bool {
        let Some(previous) = self.state.back_stack.pop() else {
            return false;
        };
        if let Some(current) = self.state.current_location.replace(previous) {
            self.state.forward_stack.push(current);
        }
        self.state.selected_entry = None;
        self.state.selected_entries.clear();
        self.pending_delete = None;
        self.finish_rename();
        self.rebuild_source_tree();
        self.rebuild_asset_items();
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn go_forward(&mut self) -> bool {
        let Some(next) = self.state.forward_stack.pop() else {
            return false;
        };
        if let Some(current) = self.state.current_location.replace(next) {
            self.state.back_stack.push(current);
        }
        self.state.selected_entry = None;
        self.state.selected_entries.clear();
        self.pending_delete = None;
        self.finish_rename();
        self.rebuild_source_tree();
        self.rebuild_asset_items();
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn go_up(&mut self) -> bool {
        let Some(location) = self.state.current_location.clone() else {
            return false;
        };
        let Some(parent) = self
            .sources
            .get(&location.source_id)
            .and_then(|source| source.items.get(&location.entry_key))
            .and_then(|item| item.parent_key.clone())
        else {
            return false;
        };
        self.navigate_to(ProjectBrowserLocation {
            source_id: location.source_id,
            entry_key: parent,
        })
    }

    pub fn set_source_tree_visible(&mut self, visible: bool) {
        if self.state.source_tree_visible != visible {
            self.state.source_tree_visible = visible;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn set_asset_view_visible(&mut self, visible: bool) {
        if self.state.asset_view_visible != visible {
            self.state.asset_view_visible = visible;
            self.rebuild_source_tree();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn set_view_mode(&mut self, mode: ProjectBrowserViewMode) {
        if self.state.view_mode != mode {
            self.state.view_mode = mode;
            self.asset_view_mut().set_mode(mode);
            self.asset_scroll.invalidate_content_layout();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn set_maximized(&mut self, maximized: bool) {
        if self.state.maximized != maximized {
            self.state.maximized = maximized;
            self.dirty = true;
        }
    }

    pub fn is_maximized(&self) -> bool {
        self.state.maximized
    }

    pub fn source_tree_id(&self) -> WidgetId {
        self.source_tree().id()
    }

    pub fn asset_view_id(&self) -> WidgetId {
        self.asset_view().id()
    }

    pub fn visible_item_count(&self) -> usize {
        self.asset_view().items.len()
    }

    pub fn selected_keys(&self) -> Vec<String> {
        if self.state.selected_entries.is_empty() {
            self.state
                .selected_entry
                .as_ref()
                .map(|entry| vec![entry.entry_key.clone()])
                .unwrap_or_default()
        } else {
            self.state
                .selected_entries
                .iter()
                .map(|entry| entry.entry_key.clone())
                .collect()
        }
    }

    pub fn selected_creation_parent_key(&self) -> Option<String> {
        self.selected_item()
            .and_then(|(_, selected)| {
                if matches!(
                    selected.kind,
                    ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                ) {
                    Some(selected.key.clone())
                } else {
                    selected.parent_key.clone()
                }
            })
            .or_else(|| {
                self.state
                    .current_location
                    .as_ref()
                    .map(|location| location.entry_key.clone())
            })
    }

    pub fn begin_rename(&mut self, entry: ProjectBrowserEntryRef) -> bool {
        if !self.entry_can_mutate(&entry, |item| item.capabilities.rename) {
            return false;
        }
        let Some(label) = self
            .sources
            .get(&entry.source_id)
            .and_then(|source| source.items.get(&entry.entry_key))
            .map(|item| item.label.clone())
        else {
            return false;
        };
        self.rename_input.set_text(label);
        self.rename_input.set_placeholder("输入新名称");
        self.rename_target = Some(entry);
        self.rename_was_focused = false;
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn finish_rename(&mut self) {
        self.rename_target = None;
        self.rename_was_focused = false;
        self.rename_input.set_text(String::new());
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn cancel_rename(&mut self) {
        self.finish_rename();
    }

    pub fn rename_target(&self) -> Option<&ProjectBrowserEntryRef> {
        self.rename_target.as_ref()
    }

    pub fn rename_input_id(&self) -> WidgetId {
        self.rename_input.id()
    }

    pub fn begin_selected_rename_action(&mut self) -> Option<ProjectBrowserAction> {
        let entry = self.state.selected_entry.clone()?;
        let key = entry.entry_key.clone();
        self.begin_rename(entry.clone())
            .then(|| ProjectBrowserAction::Explorer {
                source_id: entry.source_id,
                action: ProjectExplorerAction::BeginRename { key },
            })
    }

    pub fn selected_duplicate_action(&self) -> Option<ProjectBrowserAction> {
        let (source, item) = self.selected_item()?;
        (source.source.capabilities.mutate
            && item.capabilities.duplicate
            && !matches!(item.kind, ProjectExplorerItemKind::Folder))
        .then(|| {
            self.wrap_explorer(ProjectExplorerAction::Duplicate {
                key: item.key.clone(),
            })
        })
    }

    pub fn request_selected_delete_action(&mut self) -> Option<ProjectBrowserAction> {
        let entry = self.state.selected_entry.clone()?;
        if !self.entry_can_mutate(&entry, |item| item.capabilities.delete) {
            return None;
        }
        let confirmed = self.pending_delete.as_ref() == Some(&entry);
        self.pending_delete = (!confirmed).then_some(entry.clone());
        self.dirty = true;
        Some(ProjectBrowserAction::Explorer {
            source_id: entry.source_id,
            action: if confirmed {
                ProjectExplorerAction::DeleteConfirmed {
                    key: entry.entry_key,
                }
            } else {
                ProjectExplorerAction::DeleteImpactRequested {
                    key: entry.entry_key,
                }
            },
        })
    }

    pub fn begin_drag(&mut self) -> bool {
        let entries = if self.state.selected_entries.is_empty() {
            self.state.selected_entry.clone().into_iter().collect()
        } else {
            self.state.selected_entries.clone()
        };
        let Some(source_id) = entries.first().map(|entry| entry.source_id.as_str()) else {
            self.drag_entries.clear();
            return false;
        };
        let Some(source) = self.sources.get(source_id) else {
            self.drag_entries.clear();
            return false;
        };
        let allowed = source.source.capabilities.browse
            && (source.source.capabilities.mutate || source.source.capabilities.instantiate)
            && entries
                .iter()
                .all(|entry| entry.source_id == source_id && self.valid_entry(entry));
        if !allowed {
            self.drag_entries.clear();
            return false;
        }
        self.drag_entries = entries;
        true
    }

    pub fn cancel_drag(&mut self) {
        self.drag_entries.clear();
    }

    pub fn drag_payload(&self) -> &[ProjectBrowserEntryRef] {
        &self.drag_entries
    }

    pub fn drag_source(&self) -> Option<&ProjectBrowserSource> {
        let source_id = &self.drag_entries.first()?.source_id;
        self.source(source_id)
    }

    pub fn drop_on(
        &mut self,
        destination_key: impl Into<String>,
        copy: bool,
    ) -> Option<ProjectBrowserAction> {
        let location = self.state.current_location.as_ref()?;
        let source = self.sources.get(&location.source_id)?;
        if !source.source.capabilities.browse
            || !source.source.capabilities.mutate
            || self.drag_entries.is_empty()
            || self
                .drag_entries
                .iter()
                .any(|entry| entry.source_id != location.source_id)
        {
            return None;
        }
        let destination_key = destination_key.into();
        let destination = source.items.get(&destination_key)?;
        if !matches!(
            destination.kind,
            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
        ) {
            return None;
        }
        if self.drag_entries.iter().any(|entry| {
            entry.entry_key == destination_key
                || is_descendant_of(&source.items, &destination_key, &entry.entry_key)
        }) {
            return None;
        }
        let keys = std::mem::take(&mut self.drag_entries)
            .into_iter()
            .map(|entry| entry.entry_key)
            .collect();
        Some(ProjectBrowserAction::Explorer {
            source_id: location.source_id.clone(),
            action: ProjectExplorerAction::DropEntries {
                keys,
                destination_key,
                copy,
            },
        })
    }

    pub fn import_files(
        &self,
        files: Vec<ProjectExplorerImportFile>,
    ) -> Option<ProjectBrowserAction> {
        let location = self.state.current_location.as_ref()?;
        let source = self.sources.get(&location.source_id)?;
        (source.source.capabilities.browse
            && source.source.capabilities.import
            && !files.is_empty())
        .then(|| ProjectBrowserAction::Explorer {
            source_id: location.source_id.clone(),
            action: ProjectExplorerAction::ImportFiles {
                destination_key: location.entry_key.clone(),
                files,
            },
        })
    }

    pub fn apply_style_patch(&mut self, patch: ProjectBrowserStylePatch) {
        self.style_patch.merge(patch);
        patch.apply_to(&mut self.style);
        let style = self.style;
        self.asset_view_mut().style = style;
        self.layout_dirty = true;
        self.dirty = true;
    }

    fn wrap_explorer(&self, action: ProjectExplorerAction) -> ProjectBrowserAction {
        ProjectBrowserAction::Explorer {
            source_id: self
                .state
                .selected_entry
                .as_ref()
                .map(|entry| entry.source_id.clone())
                .or_else(|| {
                    self.state
                        .current_location
                        .as_ref()
                        .map(|location| location.source_id.clone())
                })
                .unwrap_or_else(|| DEFAULT_SOURCE_ID.into()),
            action,
        }
    }

    pub fn actions_from_ui(&mut self, action: &UiAction) -> Vec<ProjectBrowserAction> {
        if action.source == self.rename_input.id() {
            if action.kind == UiActionKind::Cancelled {
                self.cancel_rename();
                return vec![ProjectBrowserAction::StateChanged];
            }
            if action.kind == UiActionKind::Submitted {
                let Some(target) = self.rename_target.clone() else {
                    return Vec::new();
                };
                let UiActionValue::Text(name) = &action.value else {
                    return Vec::new();
                };
                if name.trim().is_empty() {
                    return Vec::new();
                }
                return vec![
                    ProjectBrowserAction::Explorer {
                        source_id: target.source_id,
                        action: ProjectExplorerAction::CommitRename {
                            key: target.entry_key,
                            name: name.clone(),
                        },
                    },
                    ProjectBrowserAction::StateChanged,
                ];
            }
        }
        if action.source == self.context_menu.id() && action.kind == UiActionKind::SelectionChanged
        {
            let target = self.context_target.take();
            let selected = match &action.value {
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::StableId(id)),
                    ..
                } => Some(*id),
                _ => None,
            };
            self.context_menu.set_visible(false);
            let Some(target) = target else {
                return Vec::new();
            };
            self.state.selected_entry = Some(target.clone());
            self.state.selected_entries = vec![target.clone()];
            if selected == Some(self.context_rename) {
                let key = target.entry_key.clone();
                return self
                    .begin_rename(target.clone())
                    .then(|| {
                        vec![
                            ProjectBrowserAction::Explorer {
                                source_id: target.source_id,
                                action: ProjectExplorerAction::BeginRename { key },
                            },
                            ProjectBrowserAction::StateChanged,
                        ]
                    })
                    .unwrap_or_default();
            }
            if selected == Some(self.context_delete) {
                return self
                    .request_selected_delete_action()
                    .into_iter()
                    .chain(std::iter::once(ProjectBrowserAction::StateChanged))
                    .collect();
            }
            return Vec::new();
        }
        if action.source == self.source_tree().id() {
            let Some(ui_key) = selection_key(&action.value) else {
                return Vec::new();
            };
            let Some(entry) = self.tree_entries.get(&ui_key).cloned() else {
                return Vec::new();
            };
            let Some(source) = self.sources.get(&entry.source_id) else {
                return Vec::new();
            };
            if !source.source.capabilities.browse {
                return Vec::new();
            }
            let Some(item) = source.items.get(&entry.entry_key).cloned() else {
                return Vec::new();
            };
            if !item.capabilities.select {
                return Vec::new();
            }
            let location = matches!(
                item.kind,
                ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
            )
            .then(|| ProjectBrowserLocation {
                source_id: entry.source_id.clone(),
                entry_key: entry.entry_key.clone(),
            });
            match action.kind {
                UiActionKind::SelectionChanged => {
                    let changed = if let Some(location) = location {
                        self.navigate_to(location)
                    } else {
                        self.state.selected_entry = Some(entry.clone());
                        self.state.selected_entries = vec![entry.clone()];
                        self.reconcile_transient_targets_with_selection();
                        self.dirty = true;
                        true
                    };
                    let mut actions = vec![ProjectBrowserAction::Explorer {
                        source_id: entry.source_id,
                        action: ProjectExplorerAction::Select {
                            key: entry.entry_key,
                        },
                    }];
                    if changed {
                        actions.push(ProjectBrowserAction::StateChanged);
                    }
                    return actions;
                }
                UiActionKind::Activated if location.is_some() => {
                    let location = location.expect("location was checked");
                    let changed = self.navigate_to(location.clone());
                    let mut actions = vec![ProjectBrowserAction::Explorer {
                        source_id: location.source_id,
                        action: ProjectExplorerAction::Select {
                            key: location.entry_key,
                        },
                    }];
                    if changed {
                        actions.push(ProjectBrowserAction::StateChanged);
                    }
                    return actions;
                }
                UiActionKind::Activated if item.capabilities.open => {
                    self.state.selected_entry = Some(entry.clone());
                    self.state.selected_entries = vec![entry.clone()];
                    self.reconcile_transient_targets_with_selection();
                    return vec![
                        ProjectBrowserAction::Explorer {
                            source_id: entry.source_id,
                            action: ProjectExplorerAction::OpenPinned {
                                key: entry.entry_key,
                            },
                        },
                        ProjectBrowserAction::StateChanged,
                    ];
                }
                UiActionKind::ContextRequested if item.capabilities.context_menu => {
                    self.state.selected_entry = Some(entry.clone());
                    self.state.selected_entries = vec![entry.clone()];
                    self.reconcile_transient_targets_with_selection();
                    let position = self
                        .context_pointer
                        .take()
                        .unwrap_or(self.bounds.min + Vec2::new(24.0, 24.0));
                    self.open_context_menu(entry.clone(), position);
                    return vec![
                        ProjectBrowserAction::Explorer {
                            source_id: entry.source_id,
                            action: ProjectExplorerAction::ContextRequested {
                                key: entry.entry_key,
                            },
                        },
                        ProjectBrowserAction::StateChanged,
                    ];
                }
                UiActionKind::Expanded | UiActionKind::Collapsed => {
                    let Some(location) = location else {
                        return Vec::new();
                    };
                    let tree_state = self.source_tree().state();
                    self.state.expanded_source_locations = tree_state
                        .expanded_keys
                        .iter()
                        .filter_map(|key| self.tree_locations.get(key).cloned())
                        .collect();
                    return vec![
                        ProjectBrowserAction::Explorer {
                            source_id: location.source_id,
                            action: if action.kind == UiActionKind::Expanded {
                                ProjectExplorerAction::Expanded {
                                    key: location.entry_key,
                                }
                            } else {
                                ProjectExplorerAction::Collapsed {
                                    key: location.entry_key,
                                }
                            },
                        },
                        ProjectBrowserAction::StateChanged,
                    ];
                }
                _ => return Vec::new(),
            }
        }
        if action.source == self.asset_view().id() {
            let Some(key) = selection_key(&action.value) else {
                return Vec::new();
            };
            let Some(location) = self.state.current_location.clone() else {
                return Vec::new();
            };
            let Some(source) = self.sources.get(&location.source_id) else {
                return Vec::new();
            };
            if !source.source.capabilities.browse {
                return Vec::new();
            }
            let Some(item) = source.items.get(&key).cloned() else {
                return Vec::new();
            };
            if !item.capabilities.select {
                return Vec::new();
            }
            let primary = ProjectBrowserEntryRef {
                source_id: location.source_id.clone(),
                entry_key: key.clone(),
            };
            self.state.selected_entry = Some(primary.clone());
            self.state.selected_entries = self
                .asset_view()
                .selected_keys
                .iter()
                .map(|entry_key| ProjectBrowserEntryRef {
                    source_id: location.source_id.clone(),
                    entry_key: entry_key.clone(),
                })
                .collect();
            if !self.state.selected_entries.contains(&primary) {
                self.state.selected_entries.push(primary);
            }
            let selected_keys = self
                .state
                .selected_entries
                .iter()
                .map(|entry| entry.entry_key.clone())
                .collect::<Vec<_>>();
            self.asset_view_mut()
                .set_selected_keys(selected_keys, Some(&key));
            self.reconcile_transient_targets_with_selection();
            return match action.kind {
                UiActionKind::SelectionChanged => vec![
                    ProjectBrowserAction::Explorer {
                        source_id: location.source_id,
                        action: ProjectExplorerAction::Select { key },
                    },
                    ProjectBrowserAction::StateChanged,
                ],
                UiActionKind::Activated
                    if matches!(
                        item.kind,
                        ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                    ) =>
                {
                    let destination = ProjectBrowserLocation {
                        source_id: location.source_id.clone(),
                        entry_key: key.clone(),
                    };
                    let changed = self.navigate_to(destination);
                    let mut actions = vec![ProjectBrowserAction::Explorer {
                        source_id: location.source_id,
                        action: ProjectExplorerAction::Select { key },
                    }];
                    if changed {
                        actions.push(ProjectBrowserAction::StateChanged);
                    }
                    actions
                }
                UiActionKind::Activated if item.capabilities.open => vec![
                    ProjectBrowserAction::Explorer {
                        source_id: location.source_id,
                        action: ProjectExplorerAction::OpenPinned { key },
                    },
                    ProjectBrowserAction::StateChanged,
                ],
                UiActionKind::ContextRequested if item.capabilities.context_menu => {
                    let entry = ProjectBrowserEntryRef {
                        source_id: location.source_id.clone(),
                        entry_key: key.clone(),
                    };
                    let position = self
                        .context_pointer
                        .take()
                        .unwrap_or(self.bounds.min + Vec2::new(24.0, 24.0));
                    self.open_context_menu(entry, position);
                    vec![
                        ProjectBrowserAction::Explorer {
                            source_id: location.source_id,
                            action: ProjectExplorerAction::ContextRequested { key },
                        },
                        ProjectBrowserAction::StateChanged,
                    ]
                }
                _ => Vec::new(),
            };
        }
        if action.source == self.id {
            if action.kind == UiActionKind::SelectionChanged
                && let Some(key) = selection_key(&action.value)
                && let Some(location) = self.state.current_location.as_ref()
                && location.entry_key == key
            {
                return vec![
                    ProjectBrowserAction::Explorer {
                        source_id: location.source_id.clone(),
                        action: ProjectExplorerAction::Select { key },
                    },
                    ProjectBrowserAction::StateChanged,
                ];
            }
            if action.kind == UiActionKind::ViewChanged
                && let UiActionValue::Bool(maximized) = &action.value
            {
                return vec![ProjectBrowserAction::MaximizeRequested {
                    maximized: *maximized,
                }];
            }
            if action.kind == UiActionKind::Activated
                && matches!(&action.value, UiActionValue::Text(value) if value == "refresh")
            {
                return self
                    .state
                    .current_location
                    .as_ref()
                    .map(|location| ProjectBrowserAction::Explorer {
                        source_id: location.source_id.clone(),
                        action: ProjectExplorerAction::Refresh,
                    })
                    .into_iter()
                    .collect();
            }
            if action.kind == UiActionKind::ViewChanged {
                return vec![ProjectBrowserAction::StateChanged];
            }
        }
        Vec::new()
    }

    fn open_context_menu(&mut self, target: ProjectBrowserEntryRef, position: Vec2) {
        let (rename_enabled, delete_enabled) = self
            .sources
            .get(&target.source_id)
            .and_then(|source| {
                source.items.get(&target.entry_key).map(|item| {
                    (
                        source.source.capabilities.mutate && item.capabilities.rename,
                        source.source.capabilities.mutate && item.capabilities.delete,
                    )
                })
            })
            .unwrap_or((false, false));
        for item in self.context_menu.items_mut() {
            if item.id == self.context_rename {
                item.enabled = rename_enabled;
                item.label = "重命名".into();
            } else if item.id == self.context_delete {
                item.enabled = delete_enabled;
                item.label = if self.pending_delete.as_ref() == Some(&target) {
                    "确认删除"
                } else {
                    "删除"
                }
                .into();
            }
        }
        self.context_target = Some(target);
        let preferred = self.context_menu.preferred_size();
        let origin = Vec2::new(
            position.x.clamp(
                self.bounds.min.x,
                (self.bounds.max.x - preferred.x).max(self.bounds.min.x),
            ),
            position.y.clamp(
                self.bounds.min.y,
                (self.bounds.max.y - preferred.y).max(self.bounds.min.y),
            ),
        );
        self.context_menu.layout(origin, preferred);
        self.context_menu.set_visible(true);
        self.dirty = true;
    }

    fn current_breadcrumbs(&self) -> Vec<(ProjectBrowserLocation, String)> {
        let Some(location) = self.state.current_location.clone() else {
            return Vec::new();
        };
        let Some(source) = self.sources.get(&location.source_id) else {
            return Vec::new();
        };
        let mut current = Some(location.entry_key.clone());
        let mut reversed = Vec::new();
        let mut visited = BTreeSet::new();
        while let Some(key) = current {
            if !visited.insert(key.clone()) {
                break;
            }
            let Some(item) = source.items.get(&key) else {
                break;
            };
            reversed.push((
                ProjectBrowserLocation {
                    source_id: location.source_id.clone(),
                    entry_key: key.clone(),
                },
                if matches!(item.kind, ProjectExplorerItemKind::ProjectRoot) {
                    source.source.label.clone()
                } else {
                    item.label.clone()
                },
            ));
            current = item.parent_key.clone();
        }
        reversed.reverse();
        reversed
    }

    fn body_message(&self) -> Option<&str> {
        let source = self.source_for_current_location().or_else(|| {
            self.source_order
                .first()
                .and_then(|id| self.sources.get(id))
        })?;
        (!matches!(
            source.explorer_state,
            ProjectExplorerState::Ready | ProjectExplorerState::ReadOnly
        ) && !source.message.is_empty())
        .then_some(source.message.as_str())
    }

    fn toolbar_enabled(&self, index: usize) -> bool {
        match index {
            0 => !self.state.back_stack.is_empty(),
            1 => !self.state.forward_stack.is_empty(),
            2 => self
                .current_location_item()
                .is_some_and(|(_, item)| item.parent_key.is_some()),
            3 | 4 | 5 | 6 | 7 => true,
            8 => self.state.current_location.is_some(),
            _ => false,
        }
    }

    fn activate_toolbar(&mut self, index: usize) -> Option<UiAction> {
        if !self.toolbar_enabled(index) {
            return None;
        }
        match index {
            0 => {
                self.go_back();
                self.current_location_action()
            }
            1 => {
                self.go_forward();
                self.current_location_action()
            }
            2 => {
                self.go_up();
                self.current_location_action()
            }
            3 => {
                self.set_source_tree_visible(!self.state.source_tree_visible);
                Some(UiAction::new(self.id, UiActionKind::ViewChanged))
            }
            4 => {
                self.set_asset_view_visible(!self.state.asset_view_visible);
                Some(UiAction::new(self.id, UiActionKind::ViewChanged))
            }
            5 => {
                self.set_view_mode(ProjectBrowserViewMode::Tiles);
                Some(UiAction::new(self.id, UiActionKind::ViewChanged))
            }
            6 => {
                self.set_view_mode(ProjectBrowserViewMode::List);
                Some(UiAction::new(self.id, UiActionKind::ViewChanged))
            }
            7 => {
                self.set_maximized(!self.state.maximized);
                Some(
                    UiAction::new(self.id, UiActionKind::ViewChanged)
                        .with_value(UiActionValue::Bool(self.state.maximized)),
                )
            }
            8 => Some(
                UiAction::new(self.id, UiActionKind::Activated)
                    .with_value(UiActionValue::Text("refresh".into())),
            ),
            _ => None,
        }
    }

    fn current_location_action(&self) -> Option<UiAction> {
        let location = self.state.current_location.as_ref()?;
        Some(
            UiAction::new(self.id, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text(location.entry_key.clone())),
                },
            ),
        )
    }
}

impl Widget for ProjectBrowser {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(720.0, 300.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        let button = 26.0;
        let gap = 2.0;
        let y = origin.y + (self.style.header_height - button) * 0.5;
        for index in 0..3 {
            let x = origin.x + 6.0 + index as f32 * (button + gap);
            self.toolbar_bounds[index] = rect_xywh(x, y, button, button);
        }
        for offset in 0..6 {
            let index = 3 + offset;
            let x = self.bounds.max.x - 6.0 - (6 - offset) as f32 * (button + gap) + gap;
            self.toolbar_bounds[index] = rect_xywh(x, y, button, button);
        }

        self.breadcrumb_hits.clear();
        let left = self.toolbar_bounds[2].max.x + 8.0;
        let right = self.toolbar_bounds[3].min.x - 8.0;
        let available = (right - left).max(0.0);
        let crumbs = self.current_breadcrumbs();
        let mut x = left;
        for (index, (location, label)) in crumbs.iter().enumerate() {
            if index > 0 {
                x += 10.0;
            }
            let desired = (label.chars().count() as f32 * 6.5 + 12.0).clamp(42.0, 130.0);
            let width = desired.min((left + available - x).max(0.0));
            if width <= 4.0 {
                break;
            }
            self.breadcrumb_hits.push((
                rect_xywh(x, y, width, button),
                location.clone(),
                label.clone(),
            ));
            x += width;
        }

        let rename_height = if self.rename_target.is_some() {
            30.0
        } else {
            0.0
        };
        if self.rename_target.is_some() {
            self.rename_input.layout(
                Vec2::new(origin.x + 8.0, origin.y + self.style.header_height + 2.0),
                Vec2::new((max_size.x - 16.0).max(0.0), 26.0),
            );
        }
        let content = Rect::from_min_max(
            Vec2::new(
                origin.x,
                origin.y + self.style.header_height + rename_height,
            ),
            self.bounds.max,
        );
        match (
            self.state.source_tree_visible,
            self.state.asset_view_visible,
        ) {
            (true, true) => {
                let source_width = self
                    .style
                    .source_width
                    .min((content.width() * 0.45).max(0.0))
                    .max(0.0);
                self.source_bounds = Rect::from_min_max(
                    content.min,
                    Vec2::new(content.min.x + source_width, content.max.y),
                );
                self.asset_bounds = Rect::from_min_max(
                    Vec2::new(self.source_bounds.max.x + 1.0, content.min.y),
                    content.max,
                );
            }
            (true, false) => {
                self.source_bounds = content;
                self.asset_bounds = zero_at(content.max);
            }
            (false, true) => {
                self.source_bounds = zero_at(content.min);
                self.asset_bounds = content;
            }
            (false, false) => {
                self.source_bounds = zero_at(content.min);
                self.asset_bounds = zero_at(content.min);
            }
        }
        if self.state.source_tree_visible {
            self.source_tree_scroll
                .layout(self.source_bounds.min, self.source_bounds.size());
        }
        if self.state.asset_view_visible {
            self.asset_scroll
                .layout(self.asset_bounds.min, self.asset_bounds.size());
        }
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn update_frame(
        &mut self,
        _delta_seconds: f32,
        _motion_theme: eui::MotionTheme,
    ) -> WidgetUpdate {
        if self.rename_target.is_some() {
            if self.rename_was_focused && !self.rename_input.is_focused() {
                self.cancel_rename();
                return WidgetUpdate {
                    layout_requested: true,
                    ..WidgetUpdate::default()
                };
            }
            self.rename_was_focused |= self.rename_input.is_focused();
        }
        WidgetUpdate::default()
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: eui::MotionTheme,
    ) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        if let Some(pointer) = interaction.pointer {
            let toolbar = self
                .toolbar_bounds
                .iter()
                .position(|bounds| rect_contains(*bounds, pointer.position));
            let breadcrumb = self
                .breadcrumb_hits
                .iter()
                .position(|(bounds, _, _)| rect_contains(*bounds, pointer.position));
            if self.hovered_toolbar != toolbar || self.hovered_breadcrumb != breadcrumb {
                self.hovered_toolbar = toolbar;
                self.hovered_breadcrumb = breadcrumb;
                self.dirty = true;
            }
            if pointer.pressed {
                self.pressed_toolbar = toolbar;
                self.pressed_breadcrumb = breadcrumb;
            }
            if pointer.released {
                let pressed_toolbar = self.pressed_toolbar.take();
                let pressed_breadcrumb = self.pressed_breadcrumb.take();
                if pressed_toolbar == toolbar
                    && let Some(index) = toolbar
                    && let Some(action) = self.activate_toolbar(index)
                {
                    output.layout_requested = true;
                    output.actions.push(action);
                } else if pressed_breadcrumb == breadcrumb
                    && let Some(index) = breadcrumb
                    && let Some((_, location, _)) = self.breadcrumb_hits.get(index).cloned()
                    && self.navigate_to(location)
                {
                    output.layout_requested = true;
                    if let Some(action) = self.current_location_action() {
                        output.actions.push(action);
                    }
                }
            }
        }
        output
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Capture {
            if let UiEventKind::Pointer(pointer) = &event.kind
                && pointer.button == PointerButton::Secondary
                && pointer.kind == PointerEventKind::Down
            {
                self.context_pointer = Some(pointer.position);
            }
            if matches!(&event.kind, UiEventKind::Key(key) if key.key == UiKey::Escape)
                && self.rename_target.is_some()
            {
                self.cancel_rename();
                ctx.request_layout();
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        let header = Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                self.bounds.max.x,
                self.bounds.min.y + self.style.header_height,
            ),
        );
        renderer.draw_rect(header, Some(self.style.header_background), None);
        renderer.draw_rect(
            rect_xywh(header.min.x, header.max.y - 1.0, header.width(), 1.0),
            Some(self.style.border),
            None,
        );
        let glyphs = ["‹", "›", "↑", "T", "A", "G", "L", "□", "↻"];
        for (index, (bounds, glyph)) in self.toolbar_bounds.iter().copied().zip(glyphs).enumerate()
        {
            let active = match index {
                3 => self.state.source_tree_visible,
                4 => self.state.asset_view_visible,
                5 => self.state.view_mode == ProjectBrowserViewMode::Tiles,
                6 => self.state.view_mode == ProjectBrowserViewMode::List,
                7 => self.state.maximized,
                _ => false,
            };
            let fill = if self.pressed_toolbar == Some(index) {
                Some(self.style.field)
            } else if self.hovered_toolbar == Some(index) || active {
                Some(self.style.elevated)
            } else {
                None
            };
            renderer.draw_rounded_rect(bounds, CornerRadii::same(4.0), fill, None);
            renderer.draw_text(
                bounds.min + Vec2::new(7.0, 6.0),
                glyph,
                if self.toolbar_enabled(index) {
                    if active {
                        self.style.accent
                    } else {
                        self.style.muted
                    }
                } else {
                    self.style.border
                },
                11.0,
                Some((bounds.width() - 8.0).max(0.0)),
            );
        }
        for (index, (bounds, _, label)) in self.breadcrumb_hits.iter().enumerate() {
            if index > 0 {
                renderer.draw_text(
                    Vec2::new(bounds.min.x - 8.0, bounds.min.y + 6.0),
                    "›",
                    self.style.muted,
                    10.0,
                    Some(8.0),
                );
            }
            let fill = (self.hovered_breadcrumb == Some(index)).then_some(self.style.elevated);
            renderer.draw_rounded_rect(*bounds, CornerRadii::same(3.0), fill, None);
            renderer.draw_text(
                bounds.min + Vec2::new(6.0, 7.0),
                label,
                self.style.text,
                10.5,
                Some((bounds.width() - 12.0).max(0.0)),
            );
        }
        let rename_height = if self.rename_target.is_some() {
            renderer.render_widget(&self.rename_input);
            30.0
        } else {
            0.0
        };
        if !self.state.source_tree_visible && !self.state.asset_view_visible {
            renderer.draw_text(
                header.min + Vec2::new(14.0, self.style.header_height + rename_height + 20.0),
                "Source Tree 与 Asset View 均已隐藏",
                self.style.muted,
                11.0,
                Some((self.bounds.width() - 28.0).max(0.0)),
            );
            return;
        }
        if let Some(message) = self.body_message() {
            renderer.draw_text(
                Vec2::new(
                    self.bounds.min.x + 14.0,
                    self.bounds.min.y + self.style.header_height + rename_height + 20.0,
                ),
                message,
                self.style.muted,
                11.0,
                Some((self.bounds.width() - 28.0).max(0.0)),
            );
            return;
        }
        if self.state.source_tree_visible {
            renderer.draw_rect(self.source_bounds, Some(self.style.source_background), None);
            renderer.render_widget(&self.source_tree_scroll);
        }
        if self.state.asset_view_visible {
            renderer.render_widget(&self.asset_scroll);
        }
        if self.state.source_tree_visible && self.state.asset_view_visible {
            renderer.draw_rect(
                rect_xywh(
                    self.source_bounds.max.x,
                    self.source_bounds.min.y,
                    1.0,
                    self.source_bounds.height(),
                ),
                Some(self.style.border),
                None,
            );
        }
    }

    fn is_focusable(&self) -> bool {
        false
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Project Browser")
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

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.state.source_tree_visible {
            visitor(&self.source_tree_scroll);
        }
        if self.state.asset_view_visible {
            visitor(&self.asset_scroll);
        }
        visitor(&self.context_menu);
        if self.rename_target.is_some() {
            visitor(&self.rename_input);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.state.source_tree_visible {
            visitor(&mut self.source_tree_scroll);
        }
        if self.state.asset_view_visible {
            visitor(&mut self.asset_scroll);
        }
        visitor(&mut self.context_menu);
        if self.rename_target.is_some() {
            visitor(&mut self.rename_input);
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = ProjectBrowserStyle::from_theme(theme);
            self.style_patch.apply_to(&mut self.style);
            configure_tree_style(self.source_tree_mut(), theme);
            configure_scroll_style(&mut self.source_tree_scroll, theme);
            configure_scroll_style(&mut self.asset_scroll, theme);
            self.context_menu.apply_theme(theme);
            self.rename_input.apply_theme(theme);
            let style = self.style;
            self.asset_view_mut().style = style;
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

fn validated_source_data(
    source_model: ProjectBrowserSourceModel,
) -> Result<(String, SourceData), ProjectBrowserModelError> {
    if source_model.source.id.trim().is_empty() {
        return Err(ProjectBrowserModelError::EmptySourceId);
    }
    let source_id = source_model.source.id.clone();
    let project_origin = matches!(
        &source_model.source.origin,
        ProjectBrowserSourceOrigin::Project
    );
    if (source_id == DEFAULT_SOURCE_ID) != project_origin {
        return Err(ProjectBrowserModelError::InvalidProjectSourceIdentity(
            source_id,
        ));
    }
    let mut items = BTreeMap::new();
    for item in source_model.explorer.items {
        if item.key.trim().is_empty() {
            return Err(ProjectBrowserModelError::EmptyEntryKey);
        }
        let key = item.key.clone();
        if items.insert(key.clone(), item).is_some() {
            return Err(ProjectBrowserModelError::DuplicateEntry(key));
        }
    }
    for item in items.values() {
        if let Some(parent) = &item.parent_key
            && !items.contains_key(parent)
        {
            return Err(ProjectBrowserModelError::MissingParent(parent.clone()));
        }
    }
    validate_parent_cycles(&items)?;
    Ok((
        source_id,
        SourceData {
            source: source_model.source,
            explorer_state: source_model.explorer.state,
            message: source_model.explorer.message,
            items,
        },
    ))
}

fn is_descendant_of(
    items: &BTreeMap<String, ProjectExplorerItem>,
    candidate: &str,
    ancestor: &str,
) -> bool {
    let mut current = items
        .get(candidate)
        .and_then(|item| item.parent_key.as_deref());
    let mut visited = BTreeSet::new();
    while let Some(key) = current {
        if key == ancestor {
            return true;
        }
        if !visited.insert(key) {
            break;
        }
        current = items.get(key).and_then(|item| item.parent_key.as_deref());
    }
    false
}

fn tree_ui_key(source_id: &str, entry_key: &str) -> String {
    format!("{}:{source_id}{entry_key}", source_id.len())
}

fn validate_parent_cycles(
    items: &BTreeMap<String, ProjectExplorerItem>,
) -> Result<(), ProjectBrowserModelError> {
    let mut completed = BTreeSet::new();
    for start in items.keys() {
        if completed.contains(start) {
            continue;
        }
        let mut path = Vec::new();
        let mut visiting = BTreeSet::new();
        let mut current = Some(start.as_str());
        while let Some(key) = current {
            if completed.contains(key) {
                break;
            }
            if !visiting.insert(key.to_owned()) {
                return Err(ProjectBrowserModelError::Cycle(key.to_owned()));
            }
            path.push(key.to_owned());
            current = items.get(key).and_then(|item| item.parent_key.as_deref());
        }
        completed.extend(path);
    }
    Ok(())
}

fn build_source_node(
    source_id: &str,
    key: &str,
    source: &SourceData,
    children: &BTreeMap<Option<String>, Vec<String>>,
    locations: &mut BTreeMap<String, ProjectBrowserLocation>,
    entries: &mut BTreeMap<String, ProjectBrowserEntryRef>,
) -> TreeNode {
    let item = &source.items[key];
    let ui_key = tree_ui_key(source_id, key);
    entries.insert(
        ui_key.clone(),
        ProjectBrowserEntryRef {
            source_id: source_id.to_owned(),
            entry_key: key.to_owned(),
        },
    );
    if matches!(
        item.kind,
        ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
    ) {
        locations.insert(
            ui_key.clone(),
            ProjectBrowserLocation {
                source_id: source_id.to_owned(),
                entry_key: key.to_owned(),
            },
        );
    }
    let mut node = TreeNode::new(
        if matches!(item.kind, ProjectExplorerItemKind::ProjectRoot) {
            source.source.label.clone()
        } else {
            item.label.clone()
        },
    )
    .with_key(ui_key)
    .with_icon(TreeNodeIcon::glyph(match item.kind {
        ProjectExplorerItemKind::ProjectRoot => "▣",
        ProjectExplorerItemKind::Folder => "▱",
        _ => item_kind_glyph(&item.kind),
    }));
    node.enabled = source.source.capabilities.browse && item.capabilities.select;
    node.badge = item_badge(item.state).map(str::to_owned);
    for child in children
        .get(&Some(key.to_owned()))
        .cloned()
        .unwrap_or_default()
    {
        node.add_child(build_source_node(
            source_id, &child, source, children, locations, entries,
        ));
    }
    node
}

fn item_sort_key(item: &ProjectExplorerItem) -> (u8, String, &str) {
    let rank = match item.kind {
        ProjectExplorerItemKind::ProjectRoot => 0,
        ProjectExplorerItemKind::Folder => 1,
        _ => 2,
    };
    (rank, item.label.to_lowercase(), item.key.as_str())
}

fn item_kind_glyph(kind: &ProjectExplorerItemKind) -> &'static str {
    match kind {
        ProjectExplorerItemKind::ProjectRoot => "PRJ",
        ProjectExplorerItemKind::Folder => "DIR",
        ProjectExplorerItemKind::Blueprint => "B",
        ProjectExplorerItemKind::UiDocument => "U",
        ProjectExplorerItemKind::Scene => "S",
        ProjectExplorerItemKind::Prefab => "P",
        ProjectExplorerItemKind::Code => "</>",
        ProjectExplorerItemKind::Model => "3D",
        ProjectExplorerItemKind::Material => "M",
        ProjectExplorerItemKind::Texture | ProjectExplorerItemKind::Image => "I",
        ProjectExplorerItemKind::Font => "F",
        ProjectExplorerItemKind::Audio => "A",
        ProjectExplorerItemKind::Animation => "▶",
        ProjectExplorerItemKind::Document => "D",
        ProjectExplorerItemKind::Binary => "•",
        ProjectExplorerItemKind::Custom(_) => "C",
        ProjectExplorerItemKind::Loading => "…",
        ProjectExplorerItemKind::Error => "!",
    }
}

fn item_kind_label(kind: &ProjectExplorerItemKind) -> &'static str {
    match kind {
        ProjectExplorerItemKind::ProjectRoot => "Project",
        ProjectExplorerItemKind::Folder => "Folder",
        ProjectExplorerItemKind::Blueprint => "Blueprint",
        ProjectExplorerItemKind::UiDocument => "UI",
        ProjectExplorerItemKind::Scene => "Scene",
        ProjectExplorerItemKind::Prefab => "Prefab",
        ProjectExplorerItemKind::Code => "Code",
        ProjectExplorerItemKind::Model => "Model",
        ProjectExplorerItemKind::Material => "Material",
        ProjectExplorerItemKind::Texture => "Texture",
        ProjectExplorerItemKind::Image => "Image",
        ProjectExplorerItemKind::Font => "Font",
        ProjectExplorerItemKind::Audio => "Audio",
        ProjectExplorerItemKind::Animation => "Animation",
        ProjectExplorerItemKind::Document => "Document",
        ProjectExplorerItemKind::Binary => "Binary",
        ProjectExplorerItemKind::Custom(_) => "Custom",
        ProjectExplorerItemKind::Loading => "Loading",
        ProjectExplorerItemKind::Error => "Error",
    }
}

fn item_badge(state: ProjectExplorerItemState) -> Option<&'static str> {
    match state {
        ProjectExplorerItemState::Clean => None,
        ProjectExplorerItemState::Dirty => Some("●"),
        ProjectExplorerItemState::ReadOnly => Some("R"),
        ProjectExplorerItemState::Missing => Some("?"),
        ProjectExplorerItemState::Conflict | ProjectExplorerItemState::Error => Some("!"),
        ProjectExplorerItemState::Generated => Some("G"),
        ProjectExplorerItemState::Loading | ProjectExplorerItemState::Pending => Some("…"),
    }
}

fn selection_key(value: &UiActionValue) -> Option<String> {
    match value {
        UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } => Some(key.clone()),
        _ => None,
    }
}

fn configure_tree_style(tree: &mut TreeView, theme: &Theme) {
    let style = tree.style_mut();
    *style = TreeViewStyle::from_theme(theme);
    style.background = None;
    style.border_color = None;
    style.border_width = 0.0;
    style.corner_radii = CornerRadii::ZERO;
    style.focus_ring_width = 0.0;
    style.min_width = 0.0;
    style.indent = 8.0;
    style.row_height = 24.0;
}

fn configure_scroll_style(scroll: &mut ScrollView, theme: &Theme) {
    scroll.set_padding(Vec2::ZERO);
    scroll.set_allow_horizontal_scroll(false);
    scroll.set_allow_vertical_scroll(true);
    let style = scroll.style_mut();
    *style = PanelStyle::from_theme(theme);
    style.background = None;
    style.border_color = None;
    style.border_width = 0.0;
    style.corner_radii = CornerRadii::ZERO;
    style.shadow = None;
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn rect_xywh(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn zero_at(point: Vec2) -> Rect {
    Rect::from_min_max(point, point)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProjectExplorerCapabilities;
    use eui::{PointerState, UiInput, UiModifiers, UiScene};

    fn item(
        key: &str,
        parent_key: Option<&str>,
        label: &str,
        kind: ProjectExplorerItemKind,
    ) -> ProjectExplorerItem {
        ProjectExplorerItem {
            key: key.into(),
            parent_key: parent_key.map(str::to_owned),
            label: label.into(),
            secondary: None,
            tooltip: None,
            kind,
            state: ProjectExplorerItemState::Clean,
            capabilities: ProjectExplorerCapabilities {
                create: true,
                rename: true,
                duplicate: true,
                delete: true,
                ..ProjectExplorerCapabilities::default()
            },
        }
    }

    fn model() -> ProjectExplorerModel {
        ProjectExplorerModel {
            generation: 1,
            state: ProjectExplorerState::Ready,
            title: "PROJECT".into(),
            message: String::new(),
            items: vec![
                item(
                    "root",
                    None,
                    "Demo.cell",
                    ProjectExplorerItemKind::ProjectRoot,
                ),
                item(
                    "assets",
                    Some("root"),
                    "Assets",
                    ProjectExplorerItemKind::Folder,
                ),
                item(
                    "materials",
                    Some("assets"),
                    "Materials",
                    ProjectExplorerItemKind::Folder,
                ),
                item(
                    "robot",
                    Some("assets"),
                    "Robot.glb",
                    ProjectExplorerItemKind::Model,
                ),
                item(
                    "stone",
                    Some("materials"),
                    "Stone.cellmat",
                    ProjectExplorerItemKind::Material,
                ),
            ],
            can_undo: true,
            can_redo: false,
        }
    }

    fn labels(nodes: &[TreeNode], output: &mut Vec<String>) {
        for node in nodes {
            output.push(node.label.clone());
            labels(&node.children, output);
        }
    }

    fn click_asset(
        scene: &mut UiScene,
        browser_id: WidgetId,
        key: &str,
        modifiers: UiModifiers,
    ) -> Vec<ProjectBrowserAction> {
        let size = Vec2::new(900.0, 320.0);
        scene.update(size, UiInput::default());
        let position = scene
            .with_widget(browser_id, |widget| {
                let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
                let asset = browser.asset_view();
                let index = asset
                    .items
                    .iter()
                    .position(|item| item.key == key)
                    .expect("asset key must be visible");
                let bounds = asset.item_bounds(index).expect("asset bounds must exist");
                (bounds.min + bounds.max) * 0.5
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                modifiers,
                ..UiInput::default()
            },
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                modifiers,
                ..UiInput::default()
            },
        );
        let mut output = Vec::new();
        for action in frame.actions {
            let actions = scene
                .with_widget_mut(browser_id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ProjectBrowser>()
                        .unwrap()
                        .actions_from_ui(&action)
                })
                .unwrap();
            output.extend(actions);
        }
        output
    }

    fn model_with_three_assets() -> ProjectExplorerModel {
        let mut model = model();
        model.items.push(item(
            "audio",
            Some("assets"),
            "Audio.wav",
            ProjectExplorerItemKind::Audio,
        ));
        model.items.push(item(
            "texture",
            Some("assets"),
            "Texture.png",
            ProjectExplorerItemKind::Texture,
        ));
        model
    }

    #[test]
    fn source_tree_contains_only_directories_and_asset_view_only_direct_children() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        let mut tree_labels = Vec::new();
        labels(browser.source_tree().roots(), &mut tree_labels);
        assert_eq!(tree_labels, vec!["Demo.cell", "Assets", "Materials"]);

        assert!(browser.navigate_to(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "assets".into(),
        }));
        assert_eq!(
            browser
                .asset_view()
                .items
                .iter()
                .map(|item| item.key.as_str())
                .collect::<Vec<_>>(),
            vec!["materials", "robot"]
        );
    }

    #[test]
    fn source_tree_shows_resource_leaves_only_when_asset_view_is_hidden() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        browser.set_asset_view_visible(false);
        let mut tree_labels = Vec::new();
        labels(browser.source_tree().roots(), &mut tree_labels);
        assert_eq!(
            tree_labels,
            vec![
                "Demo.cell",
                "Assets",
                "Materials",
                "Stone.cellmat",
                "Robot.glb",
            ]
        );
        browser.set_asset_view_visible(true);
        tree_labels.clear();
        labels(browser.source_tree().roots(), &mut tree_labels);
        assert_eq!(tree_labels, vec!["Demo.cell", "Assets", "Materials"]);
    }

    #[test]
    fn selection_does_not_open_but_activation_opens_pinned() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        browser.navigate_to(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "assets".into(),
        });
        let select = UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged)
            .with_value(UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("robot".into())),
            });
        assert!(matches!(
            browser.actions_from_ui(&select).as_slice(),
            [ProjectBrowserAction::Explorer {
                action: ProjectExplorerAction::Select { key },
                ..
            }, ProjectBrowserAction::StateChanged] if key == "robot"
        ));

        let activate = UiAction::new(browser.asset_view_id(), UiActionKind::Activated).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("robot".into())),
            },
        );
        assert!(matches!(
            browser.actions_from_ui(&activate).as_slice(),
            [ProjectBrowserAction::Explorer {
                action: ProjectExplorerAction::OpenPinned { key },
                ..
            }, ProjectBrowserAction::StateChanged] if key == "robot"
        ));
    }

    #[test]
    fn command_control_and_shift_selection_round_trip_through_browser_state() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model_with_three_assets()).unwrap();
        assert!(browser.navigate_to(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "assets".into(),
        }));
        let browser_id = browser.id();
        let mut scene = UiScene::new(browser);
        click_asset(&mut scene, browser_id, "audio", UiModifiers::default());
        click_asset(
            &mut scene,
            browser_id,
            "robot",
            UiModifiers {
                control: true,
                ..UiModifiers::default()
            },
        );
        click_asset(
            &mut scene,
            browser_id,
            "texture",
            UiModifiers {
                command: true,
                ..UiModifiers::default()
            },
        );
        let state = scene
            .with_widget(browser_id, |widget| {
                let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
                assert_eq!(browser.selected_entries().len(), 3);
                browser.snapshot()
            })
            .unwrap();
        let mut restored = ProjectBrowser::new();
        restored.set_model(model_with_three_assets()).unwrap();
        restored.restore(&state);
        assert_eq!(restored.snapshot().selected_entries, state.selected_entries);
        assert_eq!(restored.asset_view().selected_keys.len(), 3);

        let mut ranged = ProjectBrowser::new();
        ranged.set_model(model_with_three_assets()).unwrap();
        ranged.navigate_to(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "assets".into(),
        });
        let ranged_id = ranged.id();
        let mut ranged_scene = UiScene::new(ranged);
        click_asset(
            &mut ranged_scene,
            ranged_id,
            "audio",
            UiModifiers::default(),
        );
        click_asset(
            &mut ranged_scene,
            ranged_id,
            "texture",
            UiModifiers {
                shift: true,
                ..UiModifiers::default()
            },
        );
        assert_eq!(
            ranged_scene.with_widget(ranged_id, |widget| widget
                .as_any()
                .downcast_ref::<ProjectBrowser>()
                .unwrap()
                .selected_entries()
                .len()),
            Some(3)
        );
    }

    #[test]
    fn restore_rejects_hidden_cross_source_and_cross_directory_selection() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        let mut state = browser.snapshot();
        state.current_location = Some(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "assets".into(),
        });
        state.selected_entry = Some(ProjectBrowserEntryRef {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "stone".into(),
        });
        state.selected_entries = vec![state.selected_entry.clone().unwrap()];
        browser.restore(&state);
        assert!(browser.selected_entry().is_none());
        assert!(browser.selected_entries().is_empty());
    }

    #[test]
    fn collapsed_tree_state_restores_as_intentionally_empty() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        let selected_key = browser.source_tree().state().selected_key;
        browser.source_tree_mut().restore_state(&TreeViewState {
            selected_key,
            expanded_keys: Vec::new(),
        });
        let state = browser.snapshot();
        assert!(state.expanded_source_locations.is_empty());

        let mut restored = ProjectBrowser::new();
        restored.set_model(model()).unwrap();
        restored.restore(&state);
        assert!(restored.source_tree().state().expanded_keys.is_empty());
    }

    #[test]
    fn navigation_history_and_snapshot_restore_keep_presentation_state() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        browser.navigate_to(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "assets".into(),
        });
        browser.navigate_to(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "materials".into(),
        });
        assert!(browser.go_back());
        assert_eq!(
            browser
                .current_location()
                .map(|location| location.entry_key.as_str()),
            Some("assets")
        );
        assert!(browser.go_forward());
        browser.set_source_tree_visible(false);
        browser.set_asset_view_visible(true);
        browser.set_view_mode(ProjectBrowserViewMode::List);
        browser.set_maximized(true);
        let state = browser.snapshot();

        let mut restored = ProjectBrowser::new();
        restored.set_model(model()).unwrap();
        restored.restore(&state);
        assert_eq!(restored.snapshot(), state);
        assert_eq!(restored.asset_view().mode, ProjectBrowserViewMode::List);
    }

    #[test]
    fn library_source_can_open_but_cannot_mutate_or_import() {
        let mut browser = ProjectBrowser::new();
        let mut library_model = model();
        library_model.title = "System Library".into();
        browser
            .set_sources(vec![ProjectBrowserSourceModel {
                source: ProjectBrowserSource {
                    id: "library:system".into(),
                    label: "System Library".into(),
                    origin: ProjectBrowserSourceOrigin::Library,
                    capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
                },
                explorer: library_model,
            }])
            .unwrap();
        browser.navigate_to(ProjectBrowserLocation {
            source_id: "library:system".into(),
            entry_key: "assets".into(),
        });
        let select = UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged)
            .with_value(UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("robot".into())),
            });
        browser.actions_from_ui(&select);
        assert!(browser.begin_selected_rename_action().is_none());
        assert!(browser.selected_duplicate_action().is_none());
        assert!(browser.request_selected_delete_action().is_none());
        assert!(
            browser
                .import_files(vec![ProjectExplorerImportFile {
                    name: "new.asset".into(),
                    bytes: vec![1],
                }])
                .is_none()
        );

        let activate = UiAction::new(browser.asset_view_id(), UiActionKind::Activated).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("robot".into())),
            },
        );
        assert!(matches!(
            browser.actions_from_ui(&activate).first(),
            Some(ProjectBrowserAction::Explorer {
                source_id,
                action: ProjectExplorerAction::OpenPinned { key },
            }) if source_id == "library:system" && key == "robot"
        ));
    }

    #[test]
    fn invalid_cycles_are_rejected_and_non_browsable_sources_cannot_be_entered() {
        let mut cyclic = model();
        cyclic
            .items
            .iter_mut()
            .find(|item| item.key == "root")
            .unwrap()
            .parent_key = Some("assets".into());
        assert_eq!(
            ProjectBrowser::new().set_model(cyclic),
            Err(ProjectBrowserModelError::Cycle("assets".into()))
        );

        let mut browser = ProjectBrowser::new();
        let mut capabilities = ProjectBrowserSourceCapabilities::read_only_library();
        capabilities.browse = false;
        browser
            .set_sources(vec![ProjectBrowserSourceModel {
                source: ProjectBrowserSource {
                    id: "library:hidden".into(),
                    label: "Hidden".into(),
                    origin: ProjectBrowserSourceOrigin::Library,
                    capabilities,
                },
                explorer: model(),
            }])
            .unwrap();
        assert!(browser.current_location().is_none());
        assert!(!browser.navigate_to(ProjectBrowserLocation {
            source_id: "library:hidden".into(),
            entry_key: "root".into(),
        }));
        assert_eq!(browser.visible_item_count(), 0);
    }

    #[test]
    fn reserved_project_identity_and_tree_keys_cannot_cross_sources() {
        let library_as_project = ProjectBrowserSourceModel {
            source: ProjectBrowserSource {
                id: DEFAULT_SOURCE_ID.into(),
                label: "Not Project".into(),
                origin: ProjectBrowserSourceOrigin::Library,
                capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
            },
            explorer: model(),
        };
        assert_eq!(
            ProjectBrowser::new().set_sources(vec![library_as_project]),
            Err(ProjectBrowserModelError::InvalidProjectSourceIdentity(
                DEFAULT_SOURCE_ID.into()
            ))
        );

        let project_with_custom_id = ProjectBrowserSourceModel {
            source: ProjectBrowserSource {
                id: "other".into(),
                label: "Project".into(),
                origin: ProjectBrowserSourceOrigin::Project,
                capabilities: ProjectBrowserSourceCapabilities::project(),
            },
            explorer: model(),
        };
        assert_eq!(
            ProjectBrowser::new().set_sources(vec![project_with_custom_id]),
            Err(ProjectBrowserModelError::InvalidProjectSourceIdentity(
                "other".into()
            ))
        );

        let root_model = |key: &str, label: &str| ProjectExplorerModel {
            items: vec![item(key, None, label, ProjectExplorerItemKind::ProjectRoot)],
            state: ProjectExplorerState::Ready,
            ..ProjectExplorerModel::default()
        };
        let mut browser = ProjectBrowser::new();
        browser
            .set_sources(vec![
                ProjectBrowserSourceModel {
                    source: ProjectBrowserSource {
                        id: "a".into(),
                        label: "One".into(),
                        origin: ProjectBrowserSourceOrigin::Custom("test".into()),
                        capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
                    },
                    explorer: root_model("b\u{1f}c", "One"),
                },
                ProjectBrowserSourceModel {
                    source: ProjectBrowserSource {
                        id: "a\u{1f}b".into(),
                        label: "Two".into(),
                        origin: ProjectBrowserSourceOrigin::Custom("test".into()),
                        capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
                    },
                    explorer: root_model("c", "Two"),
                },
            ])
            .unwrap();
        assert_eq!(browser.tree_entries.len(), 2);
        assert_eq!(
            browser
                .source_tree()
                .roots()
                .iter()
                .map(|root| root.key.as_str())
                .collect::<BTreeSet<_>>()
                .len(),
            2
        );
    }

    #[test]
    fn asset_activation_makes_the_activated_entry_primary_and_selected() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        let mut state = browser.snapshot();
        state.current_location = Some(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "assets".into(),
        });
        let materials = ProjectBrowserEntryRef {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "materials".into(),
        };
        state.selected_entry = Some(materials.clone());
        state.selected_entries = vec![materials.clone()];
        browser.restore(&state);

        let activate = UiAction::new(browser.asset_view_id(), UiActionKind::Activated).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("robot".into())),
            },
        );
        assert!(matches!(
            browser.actions_from_ui(&activate).first(),
            Some(ProjectBrowserAction::Explorer {
                action: ProjectExplorerAction::OpenPinned { key },
                ..
            }) if key == "robot"
        ));
        assert_eq!(
            browser
                .selected_entry()
                .map(|entry| entry.entry_key.as_str()),
            Some("robot")
        );
        assert!(browser.selected_entries().contains(&materials));
        assert!(
            browser
                .selected_entries()
                .iter()
                .any(|entry| entry.entry_key == "robot")
        );
        assert_eq!(browser.asset_view().selected_key.as_deref(), Some("robot"));
        assert_eq!(
            browser.asset_view().selected_keys,
            browser
                .selected_entries()
                .iter()
                .map(|entry| entry.entry_key.clone())
                .collect::<BTreeSet<_>>()
        );
    }

    #[test]
    fn project_updates_preserve_mounted_library_and_library_drag_is_not_an_internal_move() {
        let mut browser = ProjectBrowser::new();
        browser
            .set_sources(vec![ProjectBrowserSourceModel {
                source: ProjectBrowserSource {
                    id: "library:system".into(),
                    label: "System Library".into(),
                    origin: ProjectBrowserSourceOrigin::Library,
                    capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
                },
                explorer: model(),
            }])
            .unwrap();
        browser.set_model(model()).unwrap();
        assert!(browser.source(DEFAULT_SOURCE_ID).is_some());
        assert!(browser.source("library:system").is_some());

        browser.navigate_to(ProjectBrowserLocation {
            source_id: "library:system".into(),
            entry_key: "assets".into(),
        });
        let select = UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged)
            .with_value(UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("robot".into())),
            });
        browser.actions_from_ui(&select);
        assert!(browser.begin_drag());
        assert_eq!(browser.drag_payload()[0].source_id, "library:system");
        let source = browser.drag_source().unwrap();
        assert_eq!(source.origin, ProjectBrowserSourceOrigin::Library);
        assert!(!source.capabilities.mutate);
        assert!(source.capabilities.instantiate);
        assert!(browser.drop_on("materials", false).is_none());
        assert_eq!(browser.drag_payload()[0].source_id, "library:system");
    }

    #[test]
    fn rename_context_menu_and_two_stage_delete_emit_complete_actions() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        browser.navigate_to(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "assets".into(),
        });
        let select = UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged)
            .with_value(UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("robot".into())),
            });
        browser.actions_from_ui(&select);

        assert!(matches!(
            browser.begin_selected_rename_action(),
            Some(ProjectBrowserAction::Explorer {
                action: ProjectExplorerAction::BeginRename { ref key },
                ..
            }) if key == "robot"
        ));
        let submit = UiAction::new(browser.rename_input_id(), UiActionKind::Submitted)
            .with_value(UiActionValue::Text("Robot-v2.glb".into()));
        assert!(matches!(
            browser.actions_from_ui(&submit).first(),
            Some(ProjectBrowserAction::Explorer {
                action: ProjectExplorerAction::CommitRename { key, name },
                ..
            }) if key == "robot" && name == "Robot-v2.glb"
        ));
        assert!(browser.rename_target().is_some());
        browser.finish_rename();
        assert!(browser.rename_target().is_none());

        assert!(matches!(
            browser.request_selected_delete_action(),
            Some(ProjectBrowserAction::Explorer {
                action: ProjectExplorerAction::DeleteImpactRequested { .. },
                ..
            })
        ));
        assert!(matches!(
            browser.request_selected_delete_action(),
            Some(ProjectBrowserAction::Explorer {
                action: ProjectExplorerAction::DeleteConfirmed { .. },
                ..
            })
        ));

        browser.context_pointer = Some(Vec2::new(80.0, 80.0));
        let context = UiAction::new(browser.asset_view_id(), UiActionKind::ContextRequested)
            .with_value(UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("robot".into())),
            });
        browser.actions_from_ui(&context);
        assert!(browser.context_menu.is_visible());
        assert_eq!(
            browser
                .context_target
                .as_ref()
                .map(|entry| entry.entry_key.as_str()),
            Some("robot")
        );
    }

    #[test]
    fn maximize_action_preserves_widget_and_browser_state() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        let id = browser.id();
        let ui_action = browser.activate_toolbar(7).unwrap();
        assert_eq!(browser.id(), id);
        assert!(browser.is_maximized());
        assert_eq!(
            browser.actions_from_ui(&ui_action),
            vec![ProjectBrowserAction::MaximizeRequested { maximized: true }]
        );
    }

    #[test]
    fn current_location_is_creation_destination_without_an_asset_selection() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        browser.navigate_to(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "materials".into(),
        });
        assert_eq!(
            browser.selected_creation_parent_key().as_deref(),
            Some("materials")
        );
    }

    #[test]
    fn scene_routes_pointer_selection_to_the_asset_view() {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        browser.navigate_to(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "assets".into(),
        });
        let browser_id = browser.id();
        let asset_id = browser.asset_view_id();
        let mut scene = eui::UiScene::new(browser);
        let size = Vec2::new(900.0, 320.0);
        scene.update(size, eui::UiInput::default());
        let (center, asset_bounds, asset_viewport) = scene
            .with_widget(browser_id, |widget| {
                let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
                let bounds = browser
                    .asset_view()
                    .item_bounds(0)
                    .expect("first asset bounds must exist");
                (
                    (bounds.min + bounds.max) * 0.5,
                    browser.asset_view().bounds(),
                    browser.asset_scroll.viewport_rect(),
                )
            })
            .unwrap();
        assert!(rect_contains(asset_bounds, center));
        assert!(rect_contains(asset_viewport, center));
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: center,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..eui::UiInput::default()
            },
        );
        assert_eq!(scene.focused_widget(), Some(asset_id));
        let released = scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: center,
                    pressed: false,
                    released: true,
                }),
                ..eui::UiInput::default()
            },
        );
        assert!(
            released.actions.iter().any(|action| {
                action.source == asset_id && action.kind == UiActionKind::SelectionChanged
            }),
            "asset actions: {:?}",
            released.actions
        );
    }

    #[test]
    fn large_asset_views_compute_only_a_small_visible_range() {
        let style = ProjectBrowserStyle::default();
        let mut asset = ProjectAssetView::new(style);
        asset.set_mode(ProjectBrowserViewMode::List);
        asset.set_items(
            (0..100_000)
                .map(|index| {
                    item(
                        &format!("asset-{index}"),
                        Some("root"),
                        &format!("Asset {index}"),
                        ProjectExplorerItemKind::Image,
                    )
                })
                .collect(),
        );
        let content_height = asset
            .measure(LayoutConstraints::loose(Vec2::new(800.0, f32::MAX)))
            .y;
        asset.layout(Vec2::ZERO, Vec2::new(800.0, content_height));

        let clip = rect_xywh(0.0, 50_000.0, 800.0, 320.0);
        let visible = asset.visible_range(clip, 1);
        assert!(visible.start > 1_000);
        assert!(visible.end <= asset.items.len());
        assert!(visible.len() < 20, "visible range was {visible:?}");
        assert_eq!(asset.item_at(Vec2::new(20.0, 50_010.0)), Some(1786));
    }

    #[test]
    fn tile_hit_testing_rejects_spacing_between_virtual_items() {
        let mut asset = ProjectAssetView::new(ProjectBrowserStyle::default());
        asset.set_items(vec![
            item("one", Some("root"), "One", ProjectExplorerItemKind::Image),
            item("two", Some("root"), "Two", ProjectExplorerItemKind::Image),
        ]);
        asset.layout(Vec2::ZERO, Vec2::new(800.0, 300.0));
        let first = asset.item_bounds(0).unwrap();
        assert_eq!(asset.item_at((first.min + first.max) * 0.5), Some(0));
        assert_eq!(
            asset.item_at(Vec2::new(
                first.max.x + asset.style.gap * 0.5,
                first.min.y + 10.0
            )),
            None
        );
    }
}
