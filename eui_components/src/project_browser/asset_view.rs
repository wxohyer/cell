use super::*;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone)]
pub struct ProjectAssetThumbnail {
    pub pixels: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
}

impl ProjectAssetThumbnail {
    fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && (self.width as usize)
                .checked_mul(self.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                == Some(self.pixels.len())
    }
}

pub(super) struct ProjectAssetView {
    pub(super) id: WidgetId,
    pub(super) items: Vec<ProjectExplorerItem>,
    pub(super) mode: ProjectBrowserViewMode,
    pub(super) style: ProjectBrowserStyle,
    pub(super) bounds: Rect,
    pub(super) hovered: Option<usize>,
    pub(super) selected_key: Option<String>,
    pub(super) editing_key: Option<String>,
    pub(super) selected_keys: BTreeSet<String>,
    pub(super) selection_anchor: Option<usize>,
    pub(super) toggle_selection: bool,
    pub(super) range_selection: bool,
    pub(super) focused_index: Option<usize>,
    pub(super) pressed_index: Option<usize>,
    pub(super) last_click: Option<(String, Instant)>,
    pub(super) thumbnails: BTreeMap<String, ProjectAssetThumbnail>,
    pub(super) dirty: bool,
    pub(super) layout_dirty: bool,
    pub(super) dark_palette: Option<eui::ThemePalette>,
    semantic_context: String,
    semantic_epoch: Uuid,
    last_clip: std::cell::Cell<Option<Rect>>,
}

impl ProjectAssetView {
    pub(super) fn new(style: ProjectBrowserStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            items: Vec::new(),
            mode: ProjectBrowserViewMode::Tiles,
            style,
            bounds: zero_rect(),
            hovered: None,
            selected_key: None,
            editing_key: None,
            selected_keys: BTreeSet::new(),
            selection_anchor: None,
            toggle_selection: false,
            range_selection: false,
            focused_index: None,
            pressed_index: None,
            last_click: None,
            thumbnails: BTreeMap::new(),
            dirty: true,
            layout_dirty: true,
            dark_palette: None,
            semantic_context: String::new(),
            semantic_epoch: Uuid::new_v4(),
            last_clip: std::cell::Cell::new(None),
        }
    }

    fn asset_ink(&self, kind: &ProjectExplorerItemKind, selected: bool) -> math::Color32 {
        use ProjectExplorerItemKind::*;
        let Some(p) = self.dark_palette else {
            return if selected {
                self.style.accent
            } else {
                self.style.muted
            };
        };
        // Keep type cues stable during selection. Selection is shown by the tile.
        let ink = match kind {
            Blueprint | Code => p.accent,
            Scene | Prefab => p.success,
            Folder | ProjectRoot => p.warning,
            UiDocument | Font => eui::ThemePalette::blend(p.accent, p.danger, 0.48),
            Model | Material | Texture | Image => {
                eui::ThemePalette::blend(p.accent, p.success, 0.48)
            }
            Animation | Audio | Custom(_) => eui::ThemePalette::blend(p.warning, p.danger, 0.55),
            Error => p.danger,
            _ => p.muted,
        };
        eui::ThemePalette::blend(ink, p.text, if selected { 0.24 } else { 0.08 })
    }

    pub(super) fn set_items(&mut self, mut items: Vec<ProjectExplorerItem>) {
        items.sort_by(|left, right| item_sort_key(left).cmp(&item_sort_key(right)));
        if self.items != items {
            self.semantic_epoch = Uuid::new_v4();
        }
        let selected = self.selected_key.as_deref();
        if selected.is_some_and(|key| !items.iter().any(|item| item.key == key)) {
            self.selected_key = None;
        }
        self.selected_keys
            .retain(|key| items.iter().any(|item| &item.key == key));
        self.items = items;
        self.thumbnails
            .retain(|key, _| self.items.iter().any(|item| item.key == *key));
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

    pub(super) fn set_semantics_context(&mut self, context: String) -> bool {
        if self.semantic_context != context {
            self.semantic_context = context;
            self.semantic_epoch = Uuid::new_v4();
            self.dirty = true;
            return true;
        }
        false
    }

    fn semantic_item_id(&self, item: &ProjectExplorerItem) -> WidgetId {
        eui::virtual_semantics_id(
            self.id,
            &format!(
                "asset:{}:{:?}:{}",
                self.semantic_epoch, self.semantic_context, item.key
            ),
        )
    }

    fn can_activate(item: &ProjectExplorerItem) -> bool {
        item.capabilities.select
            && (item.capabilities.open
                || matches!(
                    item.kind,
                    ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                ))
    }

    pub(super) fn thumbnail_would_change(
        &self,
        key: &str,
        thumbnail: &ProjectAssetThumbnail,
    ) -> bool {
        if !thumbnail.is_valid() {
            return self.thumbnails.contains_key(key);
        }
        self.thumbnails.get(key).is_none_or(|current| {
            current.width != thumbnail.width
                || current.height != thumbnail.height
                || !Arc::ptr_eq(&current.pixels, &thumbnail.pixels)
        })
    }

    pub(super) fn set_thumbnail(
        &mut self,
        key: impl Into<String>,
        thumbnail: ProjectAssetThumbnail,
    ) {
        let key = key.into();
        if !self.thumbnail_would_change(&key, &thumbnail) {
            return;
        }
        if thumbnail.is_valid() {
            self.thumbnails.insert(key, thumbnail);
        } else {
            self.thumbnails.remove(&key);
        }
        self.dirty = true;
    }

    pub(super) fn thumbnails_would_be_removed(&self, entry_keys: &[String]) -> bool {
        let retained: BTreeSet<&str> = entry_keys.iter().map(String::as_str).collect();
        self.thumbnails
            .keys()
            .any(|key| !retained.contains(key.as_str()))
    }

    pub(super) fn retain_thumbnails(&mut self, entry_keys: &[String]) {
        let retained: BTreeSet<&str> = entry_keys.iter().map(String::as_str).collect();
        let previous_len = self.thumbnails.len();
        self.thumbnails
            .retain(|key, _| retained.contains(key.as_str()));
        self.dirty |= previous_len != self.thumbnails.len();
    }

    pub(super) fn set_mode(&mut self, mode: ProjectBrowserViewMode) {
        if self.mode != mode {
            self.mode = mode;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub(super) fn set_selected_key(&mut self, key: Option<&str>) {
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

    pub(super) fn set_selected_keys(
        &mut self,
        keys: impl IntoIterator<Item = String>,
        primary: Option<&str>,
    ) {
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

    pub(super) fn item_at(&self, position: Vec2) -> Option<usize> {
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

    pub(super) fn selection_value(&self, index: usize) -> UiActionValue {
        UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::Text(self.items[index].key.clone())),
        }
    }

    pub(super) fn emit_selection(&mut self, index: usize, output: &mut WidgetUpdate) {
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

    pub(super) fn emit_activation(&self, index: usize, output: &mut WidgetUpdate) {
        output.actions.push(
            UiAction::new(self.id, UiActionKind::Activated).with_value(self.selection_value(index)),
        );
    }

    pub(super) fn tile_columns(&self, width: f32) -> usize {
        let available = (width - self.style.padding * 2.0).max(self.style.tile_width);
        ((available + self.style.gap) / (self.style.tile_width + self.style.gap))
            .floor()
            .max(1.0) as usize
    }

    pub(super) fn item_bounds(&self, index: usize) -> Option<Rect> {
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

    fn preview_bounds(&self, bounds: Rect) -> Rect {
        Rect::from_min_max(
            bounds.min + Vec2::new(5.0, 5.0),
            Vec2::new(bounds.max.x - 5.0, bounds.max.y - 27.0),
        )
    }

    fn thumbnail_slot(&self, bounds: Rect) -> Rect {
        match self.mode {
            ProjectBrowserViewMode::List => {
                let size = 24.0_f32.min((bounds.height() - 4.0).max(0.0));
                rect_xywh(
                    bounds.min.x + 5.0,
                    (bounds.min.y + bounds.max.y - size) * 0.5,
                    size,
                    size,
                )
            }
            ProjectBrowserViewMode::Tiles => {
                let preview = self.preview_bounds(bounds);
                rect_xywh(
                    preview.min.x + 5.0,
                    preview.min.y + 5.0,
                    (preview.width() - 10.0).max(0.0),
                    (preview.height() - 10.0).max(0.0),
                )
            }
        }
    }

    fn thumbnail_bounds(&self, bounds: Rect, thumbnail: &ProjectAssetThumbnail) -> Rect {
        let available = self.thumbnail_slot(bounds);
        let scale = (available.width() / thumbnail.width as f32)
            .min(available.height() / thumbnail.height as f32);
        let size = Vec2::new(thumbnail.width as f32, thumbnail.height as f32) * scale;
        let center = (available.min + available.max) * 0.5;
        Rect::from_min_max(center - size * 0.5, center + size * 0.5)
    }

    fn thumbnail(&self, item: &ProjectExplorerItem) -> Option<&ProjectAssetThumbnail> {
        // The host decides which resource kinds can provide a preview. The generic asset
        // view always falls back to its own type icon when none is available.
        self.thumbnails.get(&item.key)
    }

    fn render_thumbnail(
        &self,
        renderer: &mut Renderer,
        bounds: Rect,
        thumbnail: &ProjectAssetThumbnail,
    ) {
        let image_bounds = self.thumbnail_bounds(bounds, thumbnail);
        if image_bounds.width() <= 0.0
            || image_bounds.height() <= 0.0
            || !renderer
                .clip_rect()
                .is_none_or(|clip| rect_intersects(image_bounds, clip))
        {
            return;
        }
        renderer.push_clip(self.thumbnail_slot(bounds));
        renderer.draw_rect(image_bounds, Some(self.style.header_background), None);
        // Keep the checkerboard bounded even when a host chooses unusually large tiles.
        let cell = (image_bounds.width().max(image_bounds.height()) / 24.0).max(4.0);
        let columns = (image_bounds.width() / cell).ceil() as usize;
        let rows = (image_bounds.height() / cell).ceil() as usize;
        for row in 0..rows {
            for column in 0..columns {
                if (row + column) % 2 == 0 {
                    let min = image_bounds.min + Vec2::new(column as f32, row as f32) * cell;
                    let max = Vec2::new(
                        (min.x + cell).min(image_bounds.max.x),
                        (min.y + cell).min(image_bounds.max.y),
                    );
                    let cell_bounds = Rect::from_min_max(min, max);
                    if renderer
                        .clip_rect()
                        .is_none_or(|clip| rect_intersects(cell_bounds, clip))
                    {
                        renderer.draw_rect(cell_bounds, Some(self.style.border), None);
                    }
                }
            }
        }
        renderer.draw_raster(
            &thumbnail.pixels,
            thumbnail.width,
            thumbnail.height,
            image_bounds,
            Color32::white(),
        );
        renderer.pop_clip();
    }

    pub(super) fn label_bounds(&self, index: usize) -> Option<Rect> {
        let bounds = self.item_bounds(index)?;
        Some(match self.mode {
            ProjectBrowserViewMode::List => rect_xywh(
                bounds.min.x + 34.0,
                bounds.min.y + 2.0,
                (bounds.width() * 0.62 - 34.0).max(0.0),
                (bounds.height() - 4.0).max(0.0),
            ),
            ProjectBrowserViewMode::Tiles => rect_xywh(
                bounds.min.x + 6.0,
                bounds.max.y - 24.0,
                (bounds.width() - 12.0).max(0.0),
                22.0,
            ),
        })
    }

    pub(super) fn icon_bounds(&self, bounds: Rect) -> Rect {
        match self.mode {
            ProjectBrowserViewMode::List => rect_xywh(
                bounds.min.x + 8.0,
                (bounds.min.y + bounds.max.y) * 0.5 - 8.0,
                16.0,
                16.0,
            ),
            ProjectBrowserViewMode::Tiles => {
                let preview = self.preview_bounds(bounds);
                let size = 48.0_f32
                    .min((preview.width() - 16.0).max(0.0))
                    .min((preview.height() - 16.0).max(0.0));
                let origin = (preview.min + preview.max) * 0.5 - Vec2::splat(size * 0.5);
                rect_xywh(origin.x, origin.y, size, size)
            }
        }
    }

    pub(super) fn visible_range(&self, clip: Rect, overscan_rows: usize) -> std::ops::Range<usize> {
        if self.items.is_empty()
            || clip.width() <= 0.0
            || clip.height() <= 0.0
            || clip.max.x <= self.bounds.min.x
            || clip.min.x >= self.bounds.max.x
            || clip.max.y <= self.bounds.min.y
            || clip.min.y >= self.bounds.max.y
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
        let end = last_row.saturating_mul(columns).min(self.items.len());
        start..end.max(start)
    }

    fn apply_event_state(&mut self, interaction: EventState) -> WidgetUpdate {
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
                if let Some(index) = next {
                    self.toggle_selection = false;
                    self.range_selection = false;
                    self.emit_selection(index, &mut output);
                }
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
}

/// Fit against actual glyph metrics so CJK and proportional names keep the suffix visible.
pub(super) fn fit_asset_label(
    renderer: &mut Renderer,
    text: &str,
    size: f32,
    width: f32,
) -> String {
    eui::widgets::widget::ellipsize_to_width(text, "...", width, |value| {
        renderer
            .layout_text(value, size, Vec2::ZERO, None)
            .bounds
            .width()
    })
}

fn rect_intersects(a: Rect, b: Rect) -> bool {
    a.max.x > b.min.x && a.min.x < b.max.x && a.max.y > b.min.y && a.min.y < b.max.y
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
                if !self.selected_keys.contains(&key) {
                    self.selected_keys.clear();
                    self.selected_keys.insert(key);
                }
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
            let update = self.apply_event_state(interaction);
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
        self.last_clip.set(Some(clip));
        for index in self.visible_range(clip, 0) {
            let item = &self.items[index];
            let bounds = self
                .item_bounds(index)
                .expect("visible range only contains existing items");
            if !rect_intersects(bounds, clip) {
                continue;
            }
            let selected = self.selected_keys.contains(&item.key);
            let hovered = self.hovered == Some(index);
            let focused = self.focused_index == Some(index);
            let fill = if selected {
                Some(
                    self.dark_palette
                        .map_or(self.style.field, |p| p.selection_surface()),
                )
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
                    if let Some(thumbnail) = self.thumbnail(item) {
                        self.render_thumbnail(renderer, bounds, thumbnail);
                    } else if rect_intersects(self.icon_bounds(bounds), clip) {
                        renderer.draw_icon(
                            &item_kind_icon(&item.kind),
                            self.icon_bounds(bounds),
                            self.asset_ink(&item.kind, selected),
                        );
                    }
                    if self.editing_key.as_deref() != Some(item.key.as_str())
                        && self
                            .label_bounds(index)
                            .is_some_and(|label| rect_intersects(label, clip))
                    {
                        let label = fit_asset_label(
                            renderer,
                            &item.label,
                            11.0,
                            (bounds.width() * 0.62 - 34.0).max(0.0),
                        );
                        renderer.draw_text(
                            bounds.min + Vec2::new(34.0, 7.0),
                            &label,
                            self.style.text,
                            11.0,
                            None,
                        );
                    }
                    if rect_intersects(
                        rect_xywh(
                            bounds.min.x + bounds.width() * 0.65,
                            bounds.min.y + 2.0,
                            bounds.width() * 0.32,
                            bounds.height() - 4.0,
                        ),
                        clip,
                    ) {
                        renderer.draw_text(
                            Vec2::new(bounds.min.x + bounds.width() * 0.65, bounds.min.y + 7.0),
                            item_kind_label(&item.kind),
                            self.style.muted,
                            10.0,
                            Some((bounds.width() * 0.32).max(0.0)),
                        );
                    }
                }
                ProjectBrowserViewMode::Tiles => {
                    let preview = self.preview_bounds(bounds);
                    renderer.draw_rounded_rect(
                        preview,
                        CornerRadii::same(4.0),
                        Some(if let Some(p) = self.dark_palette {
                            eui::ThemePalette::blend(
                                p.surface,
                                self.asset_ink(&item.kind, selected),
                                if hovered { 0.11 } else { 0.045 },
                            )
                        } else if matches!(item.kind, ProjectExplorerItemKind::Folder) {
                            self.style.header_background
                        } else {
                            self.style.elevated
                        }),
                        Some(StrokeStyle::new(self.style.border, 1.0)),
                    );
                    if let Some(thumbnail) = self.thumbnail(item) {
                        self.render_thumbnail(renderer, bounds, thumbnail);
                    } else if rect_intersects(self.icon_bounds(bounds), clip) {
                        renderer.draw_icon(
                            &item_kind_icon(&item.kind),
                            self.icon_bounds(bounds),
                            self.asset_ink(&item.kind, selected),
                        );
                    }
                    if self.editing_key.as_deref() != Some(item.key.as_str())
                        && self
                            .label_bounds(index)
                            .is_some_and(|label| rect_intersects(label, clip))
                    {
                        let label = fit_asset_label(
                            renderer,
                            &item.label,
                            10.5,
                            (bounds.width() - 12.0).max(0.0),
                        );
                        let text_bounds =
                            renderer.layout_text(&label, 10.5, Vec2::ZERO, None).bounds;
                        renderer.draw_text(
                            Vec2::new(
                                bounds.min.x + (bounds.width() - text_bounds.width()) * 0.5
                                    - text_bounds.min.x,
                                bounds.max.y - 19.0,
                            ),
                            &label,
                            self.style.text,
                            10.5,
                            None,
                        );
                    }
                }
            }
        }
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
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.dark_palette = (theme.mode == eui::ThemeMode::Dark).then_some(theme.palette);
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
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            focus_policy: if true { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            ..eui::WidgetPolicy::DEFAULT
        }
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

impl eui::BoundedSemanticsWidget for ProjectAssetView {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::List).with_label("Asset View")
    }

    fn semantics_children(&self) -> Vec<eui::SemanticsNode> {
        const VIRTUAL_SEMANTICS_THRESHOLD: usize = 128;
        let range = if self.items.len() <= VIRTUAL_SEMANTICS_THRESHOLD {
            0..self.items.len()
        } else if let Some(clip) = self.last_clip.get() {
            self.visible_range(clip, 1)
        } else {
            0..VIRTUAL_SEMANTICS_THRESHOLD
        };
        let mut indices: Vec<usize> = range.collect();
        if let Some(focused) = self.focused_index
            && focused < self.items.len()
            && !indices.contains(&focused)
        {
            indices.push(focused);
            indices.sort_unstable();
        }
        indices
            .into_iter()
            .filter_map(|index| {
                let item = self.items.get(index)?;
                let bounds = self.item_bounds(index)?;
                let mut actions = Vec::new();
                if item.capabilities.select {
                    actions.push(eui::SemanticsActionKind::Focus);
                    if Self::can_activate(item) {
                        actions.push(eui::SemanticsActionKind::Activate);
                    }
                    if item.capabilities.context_menu {
                        actions.push(eui::SemanticsActionKind::ShowContextMenu);
                    }
                }
                Some(eui::SemanticsNode {
                    id: self.semantic_item_id(item),
                    owner: self.id,
                    bounds,
                    enabled: item.capabilities.select,
                    focused: self.focused_index == Some(index),
                    clips_children: false,
                    semantics: WidgetSemantics {
                        role: SemanticsRole::ListItem,
                        label: Some(item.label.clone()),
                        description: Some(format!(
                            "{:?} · {:?}{}",
                            item.kind,
                            item.state,
                            item.secondary
                                .as_ref()
                                .map(|value| format!(" · {value}"))
                                .unwrap_or_default()
                        )),
                        selected: Some(self.selected_keys.contains(&item.key)),
                        actions,
                        ..Default::default()
                    },
                    children: Vec::new(),
                })
            })
            .collect()
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &eui::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        let index = self
            .items
            .iter()
            .position(|item| item.capabilities.select && self.semantic_item_id(item) == target)?;
        if !matches!(
            action,
            eui::SemanticsAction::Focus
                | eui::SemanticsAction::Activate
                | eui::SemanticsAction::ShowContextMenu
        ) || (*action == eui::SemanticsAction::Activate
            && !Self::can_activate(&self.items[index]))
            || (*action == eui::SemanticsAction::ShowContextMenu
                && !self.items[index].capabilities.context_menu)
        {
            return None;
        }
        let mut output = WidgetUpdate {
            focus_requested: true,
            ..Default::default()
        };
        self.toggle_selection = false;
        self.range_selection = false;
        self.emit_selection(index, &mut output);
        if *action == eui::SemanticsAction::Activate {
            self.emit_activation(index, &mut output);
        }
        if *action == eui::SemanticsAction::ShowContextMenu {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::ContextRequested)
                    .with_value(self.selection_value(index)),
            );
        }
        Some(output)
    }
}

impl eui::WidgetSurface for ProjectAssetView {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.measure(input.constraints);
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for index in self.visible_range(collector.clip(), 0) {
            if self.thumbnail(&self.items[index]).is_some() {
                continue;
            }
            let bounds = self
                .item_bounds(index)
                .expect("visible range only contains existing items");
            if !rect_intersects(bounds, collector.clip()) {
                continue;
            }
            collector.request(
                &item_kind_icon(&self.items[index].kind),
                self.icon_bounds(bounds),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use eui::{BoundedSemanticsWidget, WidgetExt, WidgetSurface};
    use super::*;
    use crate::ProjectExplorerCapabilities;
    use cell_graphics::paint_image::{PaintImage, RASTER_IMAGE_MODE};
    use eui::FontAtlas;

    fn image_item(key: &str) -> ProjectExplorerItem {
        ProjectExplorerItem {
            key: key.into(),
            parent_key: None,
            label: format!("{key}.png"),
            secondary: None,
            tooltip: None,
            kind: ProjectExplorerItemKind::Image,
            state: ProjectExplorerItemState::Clean,
            capabilities: ProjectExplorerCapabilities::default(),
        }
    }

    fn thumbnail() -> ProjectAssetThumbnail {
        ProjectAssetThumbnail {
            pixels: vec![255, 0, 0, 255, 0, 255, 0, 0].into(),
            width: 2,
            height: 1,
        }
    }

    #[test]
    fn asset_virtual_items_keep_geometry_and_identity_across_mode_and_sort_and_match_keyboard() {
        let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
        view.set_semantics_context("project:a:revision:1".into());
        view.set_items(vec![image_item("b"), image_item("a")]);
        view.layout(Vec2::new(10., 20.), Vec2::new(400., 250.));
        let nodes = view.semantics_children();
        assert_eq!(nodes[0].bounds, view.item_bounds(0).unwrap());
        assert_eq!(nodes[0].owner, view.id());
        let target = nodes[0].id;
        view.set_mode(ProjectBrowserViewMode::List);
        view.set_items(vec![image_item("a"), image_item("b")]);
        assert_eq!(view.semantics_children()[0].id, target);
        let semantic = view
            .perform_semantics_action(target, &eui::SemanticsAction::Activate)
            .unwrap();
        let keyboard = view.apply_event_state(EventState {
            focus: true,
            text_edit: Some(eui::TextEditState {
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(semantic.actions, keyboard.actions);
        let context = view
            .perform_semantics_action(target, &eui::SemanticsAction::ShowContextMenu)
            .unwrap();
        assert_eq!(
            context
                .actions
                .iter()
                .map(|action| action.kind)
                .collect::<Vec<_>>(),
            vec![
                UiActionKind::SelectionChanged,
                UiActionKind::ContextRequested
            ]
        );
        view.set_items(vec![image_item("b")]);
        assert!(
            view.perform_semantics_action(target, &eui::SemanticsAction::Activate)
                .is_none()
        );
    }

    #[test]
    fn actual_scroll_scene_reveals_virtual_asset_and_preserves_source_owner() {
        let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
        view.set_mode(ProjectBrowserViewMode::List);
        view.set_items(
            (0..8)
                .map(|index| image_item(&format!("a{index}")))
                .collect(),
        );
        let owner = view.id();
        let scroll = ScrollView::with_content(Box::new(view));
        let mut runtime = eui::UiRuntime::new(eui::UiScene::new(scroll));
        let size = Vec2::new(280., 120.);
        runtime.update(size);
        let tree = runtime.scene().semantics_tree().unwrap();
        let node = tree.find(owner).unwrap().children[7].clone();
        assert!(node.bounds.min.y >= 120.);
        assert_eq!(node.owner, owner);
        runtime.perform_semantics_action(eui::SemanticsActionRequest {
            target: node.id,
            action: eui::SemanticsAction::Focus,
        });
        let frame = runtime.update(size);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.kind == UiActionKind::SelectionChanged)
                .count(),
            1
        );
        let tree = runtime.scene().semantics_tree().unwrap();
        let visible = tree.find(node.id).unwrap();
        assert!(visible.bounds.min.y >= 0.);
        assert!(visible.bounds.max.y <= 120.);
        assert_eq!(visible.owner, owner);
        assert_eq!(runtime.scene().focused_widget(), Some(owner));
    }

    #[test]
    fn browser_project_switch_with_identical_asset_keys_expires_virtual_targets() {
        fn model(root: &str) -> ProjectExplorerModel {
            let mut project = image_item(root);
            project.label = "Same project label".into();
            project.kind = ProjectExplorerItemKind::ProjectRoot;
            let mut folder = image_item("folder:UI");
            folder.kind = ProjectExplorerItemKind::Folder;
            folder.parent_key = Some(root.into());
            let mut asset = image_item("same-asset-id");
            asset.parent_key = Some("folder:UI".into());
            ProjectExplorerModel {
                generation: 1,
                state: ProjectExplorerState::Ready,
                items: vec![project, folder, asset],
                ..Default::default()
            }
        }
        let mut browser = ProjectBrowser::new();
        browser.set_model(model("project:A")).unwrap();
        assert!(browser.navigate_to(ProjectBrowserLocation {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "folder:UI".into()
        }));
        browser.layout(Vec2::ZERO, Vec2::new(800., 300.));
        let target = browser.asset_view().semantics_children()[0].id;
        browser.set_model(model("project:B")).unwrap();
        browser.layout(Vec2::ZERO, Vec2::new(800., 300.));
        assert_ne!(browser.asset_view().semantics_children()[0].id, target);
        assert!(
            browser
                .asset_view_mut()
                .perform_semantics_action(target, &eui::SemanticsAction::Activate)
                .is_none()
        );
        let target = browser.asset_view().semantics_children()[0].id;
        let mut next = model("project:B");
        next.generation = 2;
        browser.set_model(next).unwrap();
        assert!(
            browser
                .asset_view_mut()
                .perform_semantics_action(target, &eui::SemanticsAction::Activate)
                .is_none()
        );
    }

    #[test]
    fn image_tiles_paint_the_supplied_raster_thumbnail() {
        let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
        view.set_items(vec![ProjectExplorerItem {
            key: "image".into(),
            parent_key: None,
            label: "checker.png".into(),
            secondary: None,
            tooltip: None,
            kind: ProjectExplorerItemKind::Image,
            state: ProjectExplorerItemState::Clean,
            capabilities: ProjectExplorerCapabilities::default(),
        }]);
        view.set_thumbnail(
            "image",
            ProjectAssetThumbnail {
                pixels: vec![255, 0, 0, 255, 0, 255, 0, 255].into(),
                width: 2,
                height: 1,
            },
        );
        view.layout(Vec2::ZERO, Vec2::new(180.0, 150.0));
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        view.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(mesh.paint_images.iter().any(|image| {
            matches!(
                image,
                PaintImage::Raster {
                    width: 2,
                    height: 1,
                    ..
                }
            )
        }));
    }

    #[test]
    fn list_images_and_textures_paint_shared_rgba_in_place_of_type_icons() {
        for kind in [
            ProjectExplorerItemKind::Image,
            ProjectExplorerItemKind::Texture,
            ProjectExplorerItemKind::Material,
            ProjectExplorerItemKind::Model,
        ] {
            let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
            let mut item = image_item("image");
            item.kind = kind;
            view.set_items(vec![item]);
            view.set_mode(ProjectBrowserViewMode::List);
            let thumbnail = thumbnail();
            view.set_thumbnail("image", thumbnail.clone());
            view.layout(Vec2::new(10.0, 20.0), Vec2::new(400.0, 100.0));
            let mut font = FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            view.render(&mut renderer);
            let mesh = renderer.into_mesh();
            assert!(matches!(
                mesh.paint_images.as_slice(),
                [PaintImage::Raster { pixels, width: 2, height: 1 }]
                    if Arc::ptr_eq(pixels, &thumbnail.pixels)
            ));
            let mut icons = IconRequestCollector::new(view.bounds, 1.0);
            view.collect_icon_requests(&mut icons);
            assert!(icons.is_empty());
            let image_bounds = view.thumbnail_bounds(view.item_bounds(0).unwrap(), &thumbnail);
            assert!(image_bounds.max.x < view.label_bounds(0).unwrap().min.x);
        }
    }

    #[test]
    fn thumbnail_checkerboard_preserves_alpha_aspect_and_ancestor_clipping() {
        for mode in [ProjectBrowserViewMode::Tiles, ProjectBrowserViewMode::List] {
            for (width, height) in [(4, 1), (1, 4)] {
                let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
                view.set_items(vec![image_item("image")]);
                view.set_mode(mode);
                view.layout(Vec2::new(10.0, 20.0), Vec2::new(400.0, 160.0));
                let thumbnail = ProjectAssetThumbnail {
                    pixels: vec![0; width as usize * height as usize * 4].into(),
                    width,
                    height,
                };
                let item = view.item_bounds(0).unwrap();
                let slot = view.thumbnail_slot(item);
                let image = view.thumbnail_bounds(item, &thumbnail);
                assert!(
                    (image.width() / image.height() - width as f32 / height as f32).abs() < 0.0001
                );
                assert!(image.min.x >= slot.min.x && image.max.x <= slot.max.x);
                assert!(image.min.y >= slot.min.y && image.max.y <= slot.max.y);
                let clip = Rect::from_min_max(slot.min + Vec2::splat(1.0), slot.max);
                let mut font = FontAtlas::default();
                let mut renderer = Renderer::new(&mut font, None);
                renderer.push_clip(clip);
                view.render_thumbnail(&mut renderer, item, &thumbnail);
                assert_eq!(
                    renderer.clip_rect(),
                    Some(clip),
                    "thumbnail must restore its parent's clip"
                );
                let mesh = renderer.into_mesh();
                let raster_start = mesh
                    .vertices
                    .iter()
                    .position(|vertex| vertex.mode == RASTER_IMAGE_MODE)
                    .unwrap();
                let background = &mesh.vertices[..raster_start];
                assert!(
                    background
                        .iter()
                        .any(|vertex| vertex.color == view.style.header_background)
                );
                assert!(
                    background
                        .iter()
                        .any(|vertex| vertex.color == view.style.border)
                );
                assert!(
                    mesh.vertices
                        .iter()
                        .all(|vertex| vertex.clip_min == clip.min && vertex.clip_max == clip.max)
                );
                let raster = &mesh.vertices[raster_start..];
                assert_eq!(raster.len(), 4);
                assert_eq!(raster[0].pos, image.min);
                assert_eq!(raster[2].pos, image.max);
                assert!(
                    matches!(mesh.paint_images.as_slice(), [PaintImage::Raster { pixels, .. }] if pixels.iter().all(|channel| *channel == 0))
                );
            }
        }
    }

    #[test]
    fn thumbnail_cache_snapshot_releases_stale_arcs_and_restores_fallback_icons() {
        let mut browser = ProjectBrowser::new();
        browser
            .asset_view_mut()
            .set_items(vec![image_item("image")]);
        browser
            .asset_view_mut()
            .layout(Vec2::ZERO, Vec2::new(160.0, 140.0));
        let thumbnail = thumbnail();
        browser.set_image_thumbnail("image", thumbnail.pixels.clone(), 2, 1);
        browser.set_image_thumbnail("stale", thumbnail.pixels.clone(), 2, 1);
        assert_eq!(Arc::strong_count(&thumbnail.pixels), 3);
        browser.retain_image_thumbnails(&["image".into()]);
        assert_eq!(Arc::strong_count(&thumbnail.pixels), 2);
        browser.asset_view_mut().mark_clean();
        browser.retain_image_thumbnails(&[]);
        assert_eq!(Arc::strong_count(&thumbnail.pixels), 1);
        let view = browser.asset_view();
        assert!(view.is_dirty());
        let mut icons = IconRequestCollector::new(view.bounds, 1.0);
        view.collect_icon_requests(&mut icons);
        assert_eq!(icons.len(), 1);
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        view.render(&mut renderer);
        assert!(renderer.into_mesh().paint_images.is_empty());
    }

    #[test]
    fn malformed_replacement_clears_previous_thumbnail_instead_of_painting_stale_pixels() {
        for (width, height, pixels) in [
            (0, 1, vec![]),
            (2, 1, vec![0; 7]),
            (u32::MAX, u32::MAX, vec![]),
        ] {
            let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
            view.set_thumbnail("image", thumbnail());
            view.mark_clean();
            view.set_thumbnail(
                "image",
                ProjectAssetThumbnail {
                    pixels: pixels.into(),
                    width,
                    height,
                },
            );
            assert!(view.thumbnails.is_empty());
            assert!(view.is_dirty());
        }
    }

    #[test]
    fn visible_asset_entries_follow_scroll_and_hide_without_scanning_the_directory() {
        let mut items = vec![ProjectExplorerItem {
            kind: ProjectExplorerItemKind::ProjectRoot,
            ..image_item("root")
        }];
        items.extend((0..10_000).map(|index| ProjectExplorerItem {
            parent_key: Some("root".into()),
            ..image_item(&format!("image-{index:05}"))
        }));
        let mut browser = ProjectBrowser::new();
        browser
            .set_model(ProjectExplorerModel {
                can_undo: false,
                can_redo: false,
                generation: 1,
                state: ProjectExplorerState::Ready,
                title: "Images".into(),
                message: String::new(),
                items,
            })
            .unwrap();
        assert!(
            browser.visible_asset_entries().is_empty(),
            "unlaid-out views have no visible entries"
        );
        for mode in [ProjectBrowserViewMode::Tiles, ProjectBrowserViewMode::List] {
            browser.set_view_mode(mode);
            browser.layout(Vec2::new(40.0, 60.0), Vec2::new(800.0, 320.0));
            browser.panes.asset_scroll_mut().set_scroll_offset(Vec2::ZERO);
            let first = browser.visible_asset_entries();
            assert!(!first.is_empty() && first.len() < 30);
            assert_eq!(first[0].entry_key, "image-00000");
            assert!(
                first
                    .iter()
                    .all(|entry| entry.source_id == DEFAULT_SOURCE_ID)
            );
            browser
                .panes.asset_scroll_mut().set_scroll_offset(Vec2::new(0.0, 5_000.0));
            let scrolled = browser.visible_asset_entries();
            assert!(!scrolled.is_empty() && scrolled.len() < 30);
            assert!(!scrolled.iter().any(|entry| first.contains(entry)));
            let clip = browser.panes.asset_scroll().viewport_rect();
            let offset = browser.panes.asset_scroll().scroll_offset();
            let range = browser
                .asset_view()
                .visible_range(Rect::from_min_max(clip.min + offset, clip.max + offset), 1);
            assert_eq!(scrolled.len(), range.len());
            assert_eq!(
                scrolled[0].entry_key,
                browser.asset_view().items[range.start].key
            );
        }
        browser.set_asset_view_visible(false);
        assert!(browser.visible_asset_entries().is_empty());
        browser.set_asset_view_visible(true);
        browser.layout(Vec2::ZERO, Vec2::new(800.0, browser.style.style.header_height));
        assert!(browser.visible_asset_entries().is_empty());
    }
}
