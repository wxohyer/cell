use super::*;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone)]
pub struct ProjectAssetThumbnail {
    pub pixels: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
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
        }
    }

    pub(super) fn set_items(&mut self, mut items: Vec<ProjectExplorerItem>) {
        items.sort_by(|left, right| item_sort_key(left).cmp(&item_sort_key(right)));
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

    pub(super) fn set_thumbnail(
        &mut self,
        key: impl Into<String>,
        thumbnail: ProjectAssetThumbnail,
    ) {
        let key = key.into();
        let changed = self.thumbnails.get(&key).is_none_or(|current| {
            current.width != thumbnail.width
                || current.height != thumbnail.height
                || !Arc::ptr_eq(&current.pixels, &thumbnail.pixels)
        });
        if changed {
            self.thumbnails.insert(key, thumbnail);
            self.dirty = true;
        }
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

    fn thumbnail_bounds(&self, preview: Rect, thumbnail: &ProjectAssetThumbnail) -> Rect {
        let available = Rect::from_min_max(
            preview.min + Vec2::splat(5.0),
            preview.max - Vec2::splat(5.0),
        );
        let aspect = thumbnail.width as f32 / thumbnail.height.max(1) as f32;
        let mut size = available.size();
        if size.x / size.y.max(1.0) > aspect {
            size.x = size.y * aspect;
        } else {
            size.y = size.x / aspect.max(f32::EPSILON);
        }
        let center = (available.min + available.max) * 0.5;
        Rect::from_min_max(center - size * 0.5, center + size * 0.5)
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

/// Fit against actual glyph metrics so CJK and proportional names keep the suffix visible.
pub(super) fn fit_asset_label(
    renderer: &mut Renderer,
    text: &str,
    size: f32,
    width: f32,
) -> String {
    if width <= 0.0 {
        return String::new();
    }
    let measure = |renderer: &mut Renderer, value: &str| {
        renderer
            .layout_text(value, size, Vec2::ZERO, None)
            .bounds
            .width()
    };
    if measure(renderer, text) <= width {
        return text.to_owned();
    }
    if measure(renderer, "...") > width {
        return String::new();
    }
    let boundaries = text
        .char_indices()
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect::<Vec<_>>();
    let mut low = 0;
    let mut high = boundaries.len() - 1;
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        let candidate = format!("{}...", &text[..boundaries[mid]]);
        if measure(renderer, &candidate) <= width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    format!("{}...", &text[..boundaries[low]])
}

impl Widget for ProjectAssetView {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for index in self.visible_range(collector.clip(), 1) {
            let bounds = self
                .item_bounds(index)
                .expect("visible range only contains existing items");
            collector.request(
                &item_kind_icon(&self.items[index].kind),
                self.icon_bounds(bounds),
            );
        }
    }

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
                    renderer.draw_icon(
                        &item_kind_icon(&item.kind),
                        self.icon_bounds(bounds),
                        if selected {
                            self.style.accent
                        } else {
                            self.style.muted
                        },
                    );
                    if self.editing_key.as_deref() != Some(item.key.as_str()) {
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
                    renderer.draw_text(
                        Vec2::new(bounds.min.x + bounds.width() * 0.65, bounds.min.y + 7.0),
                        item_kind_label(&item.kind),
                        self.style.muted,
                        10.0,
                        Some((bounds.width() * 0.32).max(0.0)),
                    );
                }
                ProjectBrowserViewMode::Tiles => {
                    let preview = self.preview_bounds(bounds);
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
                    if let Some(thumbnail) = matches!(
                        item.kind,
                        ProjectExplorerItemKind::Image | ProjectExplorerItemKind::Texture
                    )
                    .then(|| self.thumbnails.get(&item.key))
                    .flatten()
                    {
                        renderer.draw_raster(
                            &thumbnail.pixels,
                            thumbnail.width,
                            thumbnail.height,
                            self.thumbnail_bounds(preview, thumbnail),
                            Color32::white(),
                        );
                    } else {
                        renderer.draw_icon(
                            &item_kind_icon(&item.kind),
                            self.icon_bounds(bounds),
                            if selected {
                                self.style.accent
                            } else {
                                self.style.muted
                            },
                        );
                    }
                    if self.editing_key.as_deref() != Some(item.key.as_str()) {
                        let label = fit_asset_label(
                            renderer,
                            &item.label,
                            10.5,
                            (bounds.width() - 12.0).max(0.0),
                        );
                        renderer.draw_text(
                            Vec2::new(bounds.min.x + 6.0, bounds.max.y - 19.0),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProjectExplorerCapabilities;
    use cell_graphics::paint_image::PaintImage;
    use eui::FontAtlas;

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
}
