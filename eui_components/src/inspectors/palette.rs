//! 编辑器组件库 / 节点库面板共用的搜索框、滚动容器、分组样式与响应式卡片/列表容器。

use std::any::Any;
use std::cell::Cell;

use eui::widgets::ScrollView;
use eui::{
    CollapseStyle, LayoutConstraints, Renderer, TextInput, Theme, Widget, WidgetId,
    WidgetInvalidation,
};
use math::{Color32, Rect, Vec2};

/// 构造组件库 / 节点库统一的搜索输入框（主题管理，预留左侧搜索图标内边距）。
pub fn palette_search_input(placeholder: &str, min_height: f32, allow_clear: bool) -> TextInput {
    fn style_compact(_: &Theme, style: &mut eui::TextInputStyle) {
        style.font_size = 12.0;
        style.min_size = Vec2::new(120.0, 28.0);
        style.padding = Vec2::new(26.0, 5.0);
    }
    fn style_regular(_: &Theme, style: &mut eui::TextInputStyle) {
        style.font_size = 12.0;
        style.min_size = Vec2::new(120.0, 30.0);
        style.padding = Vec2::new(26.0, 5.0);
    }
    let mut search = TextInput::new();
    search.set_placeholder(placeholder);
    search.set_allow_clear(allow_clear);
    if min_height <= 28.0 {
        search.set_theme_style(style_compact);
    } else {
        search.set_theme_style(style_regular);
    }
    search
}

/// 构造组件库 / 节点库统一的无边框纵向滚动容器（叠加滚动条、无内边距）。
pub fn palette_scroll_view() -> ScrollView {
    let mut scroll = ScrollView::new();
    scroll.set_theme_style(|_, style| {
        style.background = None;
        style.border_color = None;
        style.border_width = 0.0;
        style.shadow = None;
        style.scrollbar.overlay = true;
    });
    scroll.set_padding(Vec2::ZERO);
    scroll.set_allow_horizontal_scroll(false);
    scroll
}

/// 构造组件库 / 节点库统一的透明折叠分组样式。
pub fn palette_collapse_style(
    theme: &Theme,
    min_width: f32,
    header_padding: Vec2,
    body_padding: Vec2,
) -> CollapseStyle {
    let transparent = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
    let mut style = CollapseStyle::from_theme(theme);
    style.min_width = min_width.max(120.0);
    style.header_height = 32.0;
    style.header_padding = header_padding;
    style.body_padding = body_padding;
    style.font_size = 11.0;
    style.extra_font_size = 11.0;
    style.border_width = 0.0;
    style.background = transparent;
    style.body_background = transparent;
    style.header_background = transparent;
    style.header_hover_background = theme.palette.field;
    style
}

/// 纵向变高条目容器：按各子项 `preferred_size().y` 顺序排列，供节点库等列表分组使用。
pub struct PaletteList<W: Widget + 'static> {
    id: WidgetId,
    bounds: Rect,
    items: Vec<W>,
    min_width: f32,
    dirty: bool,
}

impl<W: Widget + 'static> PaletteList<W> {
    pub fn new(items: Vec<W>) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            items,
            min_width: 160.0,
            dirty: true,
        }
    }

    pub fn items(&self) -> &[W] {
        &self.items
    }
}

impl<W: Widget + 'static> Widget for PaletteList<W> {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            self.min_width,
            self.items.iter().map(|item| item.preferred_size().y).sum(),
        )
    }

    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        let mut y = 0.0;
        for item in &mut self.items {
            let height = item.preferred_size().y;
            item.layout(origin + Vec2::new(0.0, y), Vec2::new(size.x, height));
            y += height;
        }
        self.dirty = true;
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for item in &self.items {
            visitor(item);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for item in &mut self.items {
            visitor(item);
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for item in &mut self.items {
            item.mark_clean();
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn render(&self, renderer: &mut Renderer) {
        for item in &self.items {
            renderer.render_widget(item);
        }
    }
}

/// 响应式 1~2 列卡片网格容器，供组件库等卡片分组使用。
pub struct PaletteCardGrid<W: Widget + 'static> {
    id: WidgetId,
    bounds: Rect,
    items: Vec<W>,
    min_card_width: f32,
    card_gap: f32,
    row_pitch: f32,
    card_height: f32,
    columns: usize,
    dirty: bool,
    rendered: Cell<bool>,
}

impl<W: Widget + 'static> PaletteCardGrid<W> {
    pub fn new(
        items: Vec<W>,
        min_card_width: f32,
        card_gap: f32,
        row_pitch: f32,
        card_height: f32,
    ) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            items,
            min_card_width,
            card_gap,
            row_pitch,
            card_height,
            columns: 2,
            dirty: true,
            rendered: Cell::new(false),
        }
    }

    pub fn items(&self) -> &[W] {
        &self.items
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn was_rendered(&self) -> bool {
        self.rendered.get()
    }

    /// 供外层容器（如 `Collapse`）在读取首选高度前按可用宽度更新列数。
    pub fn update_columns_for_width(&mut self, width: f32) {
        self.columns = self.columns_for_width(width);
    }

    fn columns_for_width(&self, width: f32) -> usize {
        if self.items.len() > 1 && width >= self.min_card_width * 2.0 + self.card_gap {
            2
        } else {
            1
        }
    }
}

impl<W: Widget + 'static> Widget for PaletteCardGrid<W> {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            self.min_card_width * 2.0 + self.card_gap,
            self.items.len().div_ceil(self.columns) as f32 * self.row_pitch,
        )
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        Vec2::new(
            constraints
                .max
                .x
                .min(self.min_card_width * 2.0 + self.card_gap),
            self.items
                .len()
                .div_ceil(self.columns_for_width(constraints.max.x)) as f32
                * self.row_pitch,
        )
    }

    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.rendered.set(false);
        self.bounds = Rect::from_min_max(origin, origin + size);
        self.columns = self.columns_for_width(size.x);
        let width = (size.x - self.card_gap * (self.columns - 1) as f32) / self.columns as f32;
        for (index, item) in self.items.iter_mut().enumerate() {
            item.layout(
                origin
                    + Vec2::new(
                        (index % self.columns) as f32 * (width + self.card_gap),
                        (index / self.columns) as f32 * self.row_pitch,
                    ),
                Vec2::new(width, self.card_height),
            );
        }
        self.dirty = true;
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for item in &self.items {
            visitor(item);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for item in &mut self.items {
            visitor(item);
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        if self.rendered.replace(false) {
            self.dirty = false;
            for item in &mut self.items {
                item.mark_clean();
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn render(&self, renderer: &mut Renderer) {
        self.rendered.set(true);
        for item in &self.items {
            renderer.render_widget(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::Label;

    #[test]
    fn card_grid_switches_between_one_and_two_columns_by_width() {
        let mut grid = PaletteCardGrid::new(
            vec![Label::new("A"), Label::new("B"), Label::new("C")],
            112.0,
            4.0,
            48.0,
            40.0,
        );
        grid.layout(Vec2::ZERO, Vec2::new(260.0, 200.0));
        assert_eq!(grid.columns, 2);
        assert_eq!(grid.items()[0].bounds().min.y, grid.items()[1].bounds().min.y);
        assert!(grid.items()[2].bounds().min.y > grid.items()[0].bounds().min.y);

        grid.layout(Vec2::ZERO, Vec2::new(180.0, 200.0));
        assert_eq!(grid.columns, 1);
        assert!(grid.items()[1].bounds().min.y > grid.items()[0].bounds().min.y);
    }

    #[test]
    fn palette_list_stacks_items_by_preferred_height() {
        let mut list = PaletteList::new(vec![Label::new("First"), Label::new("Second")]);
        let h0 = list.items()[0].preferred_size().y;
        list.layout(Vec2::new(10.0, 20.0), Vec2::new(200.0, 120.0));
        assert_eq!(list.items()[0].bounds().min, Vec2::new(10.0, 20.0));
        assert!((list.items()[1].bounds().min.y - (20.0 + h0)).abs() < 1e-3);
    }
}
