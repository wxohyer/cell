mod widget;
#[cfg(test)]
mod tests;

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

pub(in crate::browser::project_browser) struct ProjectAssetView {
    pub(in crate::browser::project_browser) id: WidgetId,
    pub(in crate::browser::project_browser) items: Vec<ProjectExplorerItem>,
    pub(in crate::browser::project_browser) mode: ProjectBrowserViewMode,
    pub(in crate::browser::project_browser) style: ProjectBrowserStyle,
    pub(in crate::browser::project_browser) bounds: Rect,
    pub(in crate::browser::project_browser) hovered: Option<usize>,
    pub(in crate::browser::project_browser) selected_key: Option<String>,
    pub(in crate::browser::project_browser) editing_key: Option<String>,
    pub(in crate::browser::project_browser) selected_keys: BTreeSet<String>,
    pub(in crate::browser::project_browser) selection_anchor: Option<usize>,
    pub(in crate::browser::project_browser) toggle_selection: bool,
    pub(in crate::browser::project_browser) range_selection: bool,
    pub(in crate::browser::project_browser) focused_index: Option<usize>,
    pub(in crate::browser::project_browser) pressed_index: Option<usize>,
    pub(in crate::browser::project_browser) last_click: Option<(String, Instant)>,
    pub(in crate::browser::project_browser) thumbnails: BTreeMap<String, ProjectAssetThumbnail>,
    pub(in crate::browser::project_browser) dirty: bool,
    pub(in crate::browser::project_browser) layout_dirty: bool,
    pub(in crate::browser::project_browser) dark_palette: Option<eui::ThemePalette>,
    semantic_context: String,
    semantic_epoch: Uuid,
    last_clip: std::cell::Cell<Option<Rect>>,
}

impl ProjectAssetView {
    pub(in crate::browser::project_browser) fn new(style: ProjectBrowserStyle) -> Self {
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

    pub(in crate::browser::project_browser) fn set_items(&mut self, mut items: Vec<ProjectExplorerItem>) {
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

    pub(in crate::browser::project_browser) fn set_semantics_context(&mut self, context: String) -> bool {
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

    pub(in crate::browser::project_browser) fn thumbnail_would_change(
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

    pub(in crate::browser::project_browser) fn set_thumbnail(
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

    pub(in crate::browser::project_browser) fn thumbnails_would_be_removed(&self, entry_keys: &[String]) -> bool {
        let retained: BTreeSet<&str> = entry_keys.iter().map(String::as_str).collect();
        self.thumbnails
            .keys()
            .any(|key| !retained.contains(key.as_str()))
    }

    pub(in crate::browser::project_browser) fn retain_thumbnails(&mut self, entry_keys: &[String]) {
        let retained: BTreeSet<&str> = entry_keys.iter().map(String::as_str).collect();
        let previous_len = self.thumbnails.len();
        self.thumbnails
            .retain(|key, _| retained.contains(key.as_str()));
        self.dirty |= previous_len != self.thumbnails.len();
    }

    pub(in crate::browser::project_browser) fn set_mode(&mut self, mode: ProjectBrowserViewMode) {
        if self.mode != mode {
            self.mode = mode;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub(in crate::browser::project_browser) fn set_selected_key(&mut self, key: Option<&str>) {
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

    pub(in crate::browser::project_browser) fn set_selected_keys(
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

    pub(in crate::browser::project_browser) fn item_at(&self, position: Vec2) -> Option<usize> {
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

    pub(in crate::browser::project_browser) fn selection_value(&self, index: usize) -> UiActionValue {
        UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::Text(self.items[index].key.clone())),
        }
    }

    pub(in crate::browser::project_browser) fn emit_selection(&mut self, index: usize, output: &mut WidgetUpdate) {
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

    pub(in crate::browser::project_browser) fn emit_activation(&self, index: usize, output: &mut WidgetUpdate) {
        output.actions.push(
            UiAction::new(self.id, UiActionKind::Activated).with_value(self.selection_value(index)),
        );
    }

    pub(in crate::browser::project_browser) fn tile_columns(&self, width: f32) -> usize {
        let available = (width - self.style.padding * 2.0).max(self.style.tile_width);
        ((available + self.style.gap) / (self.style.tile_width + self.style.gap))
            .floor()
            .max(1.0) as usize
    }

    pub(in crate::browser::project_browser) fn item_bounds(&self, index: usize) -> Option<Rect> {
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

    pub(in crate::browser::project_browser) fn label_bounds(&self, index: usize) -> Option<Rect> {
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

    pub(in crate::browser::project_browser) fn icon_bounds(&self, bounds: Rect) -> Rect {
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

    pub(in crate::browser::project_browser) fn visible_range(&self, clip: Rect, overscan_rows: usize) -> std::ops::Range<usize> {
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
pub(in crate::browser::project_browser) fn fit_asset_label(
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

