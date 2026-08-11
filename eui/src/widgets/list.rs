//! 列表控件及列表项选择、激活事件。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::renderer::{Renderer, StrokeStyle};

/// 列表项的唯一标识，基于 `Uuid` 生成。
pub type ListItemId = Uuid;

/// 列表中的单个条目，包含文本与启用状态。
#[derive(Clone, Debug)]
pub struct ListItem {
    pub id: ListItemId,
    pub label: String,
    pub enabled: bool,
}

impl ListItem {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            label: label.into(),
            enabled: true,
        }
    }
}

/// 列表控件在一帧内产生的交互事件。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListViewEvent {
    pub selected: Option<ListItemId>,
    pub hovered: Option<ListItemId>,
    pub selection_changed: bool,
    pub hover_changed: bool,
}

/// 垂直排列的列表控件，支持选择、高亮与禁用项。
#[derive(Clone, Debug)]
pub struct ListView {
    id: WidgetId,
    items: Vec<ListItem>,
    style: ListViewStyle,
    bounds: Rect,
    item_bounds: Vec<Rect>,
    text_origins: Vec<Vec2>,
    hovered: Option<usize>,
    selected: Option<usize>,
    dirty: bool,
}

impl ListView {
    pub fn new() -> Self {
        Self::with_style(ListViewStyle::default())
    }

    pub fn with_style(style: ListViewStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            items: Vec::new(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            item_bounds: Vec::new(),
            text_origins: Vec::new(),
            hovered: None,
            selected: None,
            dirty: true,
        }
    }

    pub fn from_items(items: impl IntoIterator<Item = ListItem>) -> Self {
        let mut view = Self::new();
        for item in items {
            view.add_item(item);
        }
        view
    }

    pub fn add_item(&mut self, item: ListItem) -> ListItemId {
        let id = item.id;
        self.items.push(item);
        self.item_bounds
            .resize(self.items.len(), Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        self.text_origins
            .resize(self.items.len(), Vec2::new(0.0, 0.0));
        self.dirty = true;
        id
    }

    pub fn clear_items(&mut self) {
        self.items.clear();
        self.item_bounds.clear();
        self.text_origins.clear();
        self.hovered = None;
        self.selected = None;
        self.dirty = true;
    }

    pub fn items(&self) -> &[ListItem] {
        &self.items
    }

    pub fn items_mut(&mut self) -> &mut [ListItem] {
        self.dirty = true;
        &mut self.items
    }

    pub fn selected(&self) -> Option<ListItemId> {
        self.selected.map(|index| self.items[index].id)
    }

    pub fn set_selected(&mut self, id: Option<ListItemId>) {
        let new_index = id.and_then(|target| self.items.iter().position(|item| item.id == target));
        if self.selected != new_index {
            self.selected = new_index;
            self.dirty = true;
        }
    }

    pub fn hovered(&self) -> Option<ListItemId> {
        self.hovered.map(|index| self.items[index].id)
    }

    pub fn style(&self) -> &ListViewStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ListViewStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> ListViewEvent {
        let mut event = ListViewEvent::default();
        let mut hovered_changed = false;
        let mut selection_changed = false;

        if let Some(pointer) = interaction.pointer {
            if rect_contains(self.bounds, pointer.position) {
                let new_hover = self
                    .item_bounds
                    .iter()
                    .position(|rect| rect_contains(*rect, pointer.position));
                if self.hovered != new_hover {
                    self.hovered = new_hover;
                    self.dirty = true;
                    hovered_changed = true;
                }

                if pointer.released {
                    if let Some(index) = self.hovered {
                        if self
                            .items
                            .get(index)
                            .map(|item| item.enabled)
                            .unwrap_or(false)
                        {
                            if self.selected != Some(index) {
                                self.selected = Some(index);
                                self.dirty = true;
                                selection_changed = true;
                            }
                        }
                    }
                }
            } else if self.hovered.is_some() {
                self.hovered = None;
                self.dirty = true;
                hovered_changed = true;
            }
        } else if self.hovered.is_some() {
            self.hovered = None;
            self.dirty = true;
            hovered_changed = true;
        }

        if interaction.activate && interaction.focus {
            if let Some(index) = self.selected.or(self.hovered) {
                if self
                    .items
                    .get(index)
                    .map(|item| item.enabled)
                    .unwrap_or(false)
                {
                    if self.selected != Some(index) {
                        self.selected = Some(index);
                        self.dirty = true;
                        selection_changed = true;
                    }
                }
            }
        }

        if hovered_changed {
            event.hovered = self.hovered.map(|index| self.items[index].id);
        }
        if selection_changed {
            event.selected = self.selected.map(|index| self.items[index].id);
        }
        event.hover_changed = hovered_changed;
        event.selection_changed = selection_changed;
        event
    }

    fn preferred_width(&self) -> f32 {
        let mut max_width = self.style.min_width;
        for item in &self.items {
            let text_width = estimate_text_size(&item.label, self.style.font_size).x;
            let total = text_width + self.style.text_padding.x * 2.0;
            max_width = max_width.max(total);
        }
        max_width + self.style.padding.x * 2.0
    }

    fn preferred_height(&self) -> f32 {
        if self.items.is_empty() {
            return self.style.padding.y * 2.0 + self.style.row_height;
        }
        let rows = self.items.len() as f32;
        let spacing = (self.items.len().saturating_sub(1) as f32) * self.style.row_spacing;
        rows * self.style.row_height + spacing + self.style.padding.y * 2.0
    }

    fn recompute_item_geometry(&mut self) {
        self.item_bounds.clear();
        self.text_origins.clear();
        if self.items.is_empty() {
            return;
        }
        let mut cursor_y = self.bounds.min.y + self.style.padding.y;
        let text_offset = Vec2::new(
            self.style.text_padding.x,
            (self.style.row_height - self.style.font_size) * 0.5 + self.style.text_padding.y,
        );
        for _ in &self.items {
            let item_rect = Rect::from_min_max(
                Vec2::new(self.bounds.min.x + self.style.padding.x, cursor_y),
                Vec2::new(
                    self.bounds.max.x - self.style.padding.x,
                    cursor_y + self.style.row_height,
                ),
            );
            self.item_bounds.push(item_rect);
            self.text_origins.push(Vec2::new(
                item_rect.min.x + text_offset.x,
                item_rect.min.y + text_offset.y,
            ));
            cursor_y = item_rect.max.y + self.style.row_spacing;
        }
        self.dirty = true;
    }
}

impl Widget for ListView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(self.preferred_width(), self.preferred_height())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = max_size.x.max(self.preferred_width());
        let height = self.preferred_height();
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.recompute_item_geometry();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if let Some(bg) = self.style.background {
            let stroke = self
                .style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width));
            renderer.draw_rounded_rect(self.bounds, self.style.corner_radii, Some(bg), stroke);
        } else if let Some(color) = self.style.border_color {
            renderer.draw_rounded_rect(
                self.bounds,
                self.style.corner_radii,
                None,
                Some(StrokeStyle::new(color, self.style.border_width)),
            );
        }

        for (index, item) in self.items.iter().enumerate() {
            if let Some(rect) = self.item_bounds.get(index).copied() {
                let highlight = if self.selected == Some(index) {
                    Some(self.style.selected_color)
                } else if self.hovered == Some(index) {
                    Some(self.style.hover_color)
                } else {
                    None
                };
                if let Some(color) = highlight {
                    renderer.draw_rect(rect, Some(color), None);
                }
                let origin = self.text_origins.get(index).copied().unwrap_or(rect.min);
                let text_color = if item.enabled {
                    self.style.text_color
                } else {
                    self.style.disabled_text_color
                };
                renderer.draw_text(origin, &item.label, text_color, self.style.font_size, None);
            }
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// 列表控件的外观配置，包括配色、尺寸与间距。
#[derive(Clone, Copy, Debug)]
pub struct ListViewStyle {
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub padding: Vec2,
    pub row_height: f32,
    pub row_spacing: f32,
    pub text_padding: Vec2,
    pub font_size: f32,
    pub text_color: Color32,
    pub disabled_text_color: Color32,
    pub hover_color: Color32,
    pub selected_color: Color32,
    pub min_width: f32,
}

impl Default for ListViewStyle {
    fn default() -> Self {
        Self {
            background: Some(Color32::from_rgb(40, 40, 46)),
            border_color: Some(Color32::from_rgb(70, 70, 78)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(8.0),
            padding: Vec2::new(8.0, 8.0),
            row_height: 28.0,
            row_spacing: 4.0,
            text_padding: Vec2::new(8.0, 0.0),
            font_size: 16.0,
            text_color: Color32::from_rgb(220, 220, 230),
            disabled_text_color: Color32::from_rgb(140, 140, 150),
            hover_color: Color32::from_rgba_unmultiplied(90, 120, 200, 80),
            selected_color: Color32::from_rgba_unmultiplied(90, 140, 220, 120),
            min_width: 160.0,
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
