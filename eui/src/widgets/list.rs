//! 列表控件及列表项选择、激活事件。

use crate::geometry::rect_contains;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue,
    visual::{lerp_color, multiply_alpha},
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate, estimate_text_size,
    },
};
use crate::{
    ImageHandle,
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 列表项的唯一标识，基于 `Uuid` 生成。
pub type ListItemId = Uuid;

/// 列表中的单个条目，包含文本与启用状态。
#[derive(Clone, Debug)]
pub struct ListItem {
    pub id: ListItemId,
    pub key: String,
    pub label: String,
    pub secondary: Option<String>,
    pub thumbnail: Option<ImageHandle>,
    pub enabled: bool,
    pub menu: bool,
}

impl ListItem {
    /// 创建带新稳定 ID 的可用列表项，初始没有应用 key 与辅助说明。
    pub fn new(label: impl Into<String>) -> Self {
        let id = Uuid::new_v4();
        Self {
            id,
            key: id.to_string(),
            label: label.into(),
            secondary: None,
            thumbnail: None,
            enabled: true,
            menu: false,
        }
    }

    /// 为列表项附加应用稳定 key，不改变其内部 ID。
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = key.into();
        self
    }

    /// 为列表项附加第二行说明。
    pub fn with_secondary(mut self, secondary: impl Into<String>) -> Self {
        self.secondary = Some(secondary.into());
        self
    }

    /// 在条目文字前绘制已登记到场景图集的缩略图。
    pub fn with_thumbnail(mut self, thumbnail: ImageHandle) -> Self {
        self.thumbnail = Some(thumbnail);
        self
    }

    /// 设置列表项是否可交互。
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// 列表控件在一帧内产生的交互事件。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListViewEvent {
    pub selected: Option<ListItemId>,
    pub hovered: Option<ListItemId>,
    pub selection_changed: bool,
    pub hover_changed: bool,
    pub activated: Option<ListItemId>,
    pub highlighted: Option<ListItemId>,
    pub menu_requested: Option<ListItemId>,
}

#[derive(Clone, Debug, Default)]
struct RowMeasuredText {
    primary: super::visual::CachedMeasuredText,
    secondary: super::visual::CachedMeasuredText,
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
    secondary_origins: Vec<Option<Vec2>>,
    row_text_cache: std::cell::RefCell<Vec<RowMeasuredText>>,
    hovered: Option<usize>,
    selected: Option<usize>,
    pressed: bool,
    pressed_item: Option<ListItemId>,
    pressed_menu: bool,
    enabled: bool,
    focused: bool,
    focused_item: Option<ListItemId>,
    focus_visible: bool,
    motion: InteractionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for ListView {
    fn default() -> Self {
        Self::new()
    }
}

impl ListView {
    /// 创建采用默认主题的空列表，初始没有选中项。
    pub fn new() -> Self {
        Self::themed(ListViewStyle::from_theme(&Theme::default()), true)
    }

    /// 以显式视觉样式创建空列表，不自动跟随主题。
    pub fn with_style(style: ListViewStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: ListViewStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            items: Vec::new(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            item_bounds: Vec::new(),
            text_origins: Vec::new(),
            secondary_origins: Vec::new(),
            row_text_cache: std::cell::RefCell::new(Vec::new()),
            hovered: None,
            selected: None,
            pressed: false,
            pressed_item: None,
            pressed_menu: false,
            enabled: true,
            focused: false,
            focused_item: None,
            focus_visible: false,
            motion: InteractionMotion::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 按输入顺序创建默认主题列表并追加全部条目。
    pub fn from_items(items: impl IntoIterator<Item = ListItem>) -> Self {
        let mut view = Self::new();
        for item in items {
            view.add_item(item);
        }
        view
    }

    /// 追加条目并返回稳定 ID，随后请求布局与绘制。
    pub fn add_item(&mut self, item: ListItem) -> ListItemId {
        let id = item.id;
        self.items.push(item);
        self.item_bounds
            .resize(self.items.len(), Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        self.text_origins
            .resize(self.items.len(), Vec2::new(0.0, 0.0));
        self.secondary_origins.resize(self.items.len(), None);
        self.layout_dirty = true;
        self.dirty = true;
        id
    }

    /// 返回指定菜单按钮的布局范围。
    pub fn item_menu_bounds(&self, index: usize) -> Option<Rect> {
        if !self.items.get(index)?.menu {
            return None;
        }
        let row = *self.item_bounds.get(index)?;
        let center = Vec2::new(row.max.x - 16., (row.min.y + row.max.y) * 0.5);
        Some(Rect::from_min_max(
            center - Vec2::splat(12.),
            center + Vec2::splat(12.),
        ))
    }

    /// 清空列表、条目几何、选择与悬停状态，并请求布局。
    pub fn clear_items(&mut self) {
        self.items.clear();
        self.item_bounds.clear();
        self.text_origins.clear();
        self.secondary_origins.clear();
        self.hovered = None;
        self.selected = None;
        self.focused_item = None;
        self.pressed_item = None;
        self.pressed = false;
        self.layout_dirty = true;
        self.dirty = true;
    }

    /// 返回当前保留条目，顺序与布局一致。
    pub fn items(&self) -> &[ListItem] {
        &self.items
    }

    /// 可变访问条目并预先请求布局与绘制。
    pub fn items_mut(&mut self) -> &mut [ListItem] {
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.items
    }

    pub fn selected(&self) -> Option<ListItemId> {
        self.selected.map(|index| self.items[index].id)
    }

    /// 按稳定 ID 静默设置选择；未知 ID 或 None 清空选择，变化仅请求绘制。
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

    /// 静默设置整组可用性；禁用时取消按压和焦点候选，保留已确认选择。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.pressed = false;
            self.pressed_item = None;
            self.hovered = None;
            self.focused = false;
            self.focus_visible = false;
            self.focused_item = None;
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 键盘条目焦点与已确认选择独立；方向键只移动此身份，Enter/Space 才确认。
    pub fn focused_item(&self) -> Option<ListItemId> {
        self.focus_index().map(|index| self.items[index].id)
    }

    fn focus_index(&self) -> Option<usize> {
        self.focused_item.and_then(|id| {
            self.items
                .iter()
                .position(|item| item.id == id && item.enabled)
        })
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &ListViewStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut ListViewStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        if self.motion.update(
            self.hovered.is_some(),
            self.pressed,
            self.focus_visible,
            delta_seconds,
            theme,
        ) {
            self.dirty = true;
        }
    }

    /// 按指针输入推进列表高亮、按压和滚动，返回本次条目事件。
    pub fn update_interaction(&mut self, interaction: EventState) -> ListViewEvent {
        let mut event = ListViewEvent::default();
        if !self.enabled {
            return event;
        }
        let focused = interaction.focus;
        if self.focused != focused || self.focus_visible != interaction.focus_visible {
            self.focused = focused;
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }
        if !focused && interaction.pointer.is_none() {
            self.pressed = false;
            self.pressed_item = None;
        } else if self.focus_index().is_none() {
            self.focused_item = self
                .selected
                .and_then(|i| self.items.get(i))
                .filter(|item| item.enabled)
                .or_else(|| self.items.iter().find(|item| item.enabled))
                .map(|item| item.id);
        }
        let previous_hover = self.hovered;
        if let Some(pointer) = interaction.pointer {
            self.hovered = rect_contains(self.bounds, pointer.position)
                .then(|| {
                    self.item_bounds
                        .iter()
                        .position(|rect| rect_contains(*rect, pointer.position))
                })
                .flatten();
            let over_menu = self
                .hovered
                .and_then(|index| self.item_menu_bounds(index))
                .is_some_and(|bounds| rect_contains(bounds, pointer.position));
            if pointer.pressed && !self.pressed {
                self.pressed_menu = over_menu;
                self.pressed = true;
                self.pressed_item = self
                    .hovered
                    .and_then(|i| self.items.get(i))
                    .filter(|item| item.enabled)
                    .map(|item| item.id);
                if self.pressed_item.is_some() {
                    self.focused_item = self.pressed_item;
                }
            }
            if pointer.released {
                if let Some(index) = self.hovered.filter(|&i| {
                    self.items[i].enabled && self.pressed_item == Some(self.items[i].id)
                }) {
                    if self.pressed_menu && over_menu {
                        event.menu_requested = Some(self.items[index].id);
                    } else if !self.pressed_menu && !over_menu && self.selected != Some(index) {
                        self.selected = Some(index);
                        event.selected = Some(self.items[index].id);
                        event.selection_changed = true;
                    }
                }
                self.pressed = false;
                self.pressed_item = None;
            }
        } else {
            self.hovered = None;
            self.pressed = false;
            self.pressed_item = None;
        }
        if previous_hover != self.hovered {
            event.hover_changed = true;
            event.hovered = self.hovered.map(|i| self.items[i].id);
            self.dirty = true;
        }
        if focused {
            if let Some(edit) = &interaction.text_edit {
                let choices = self
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(|(i, item)| item.enabled.then_some(i))
                    .collect::<Vec<_>>();
                let current = self
                    .focus_index()
                    .and_then(|i| choices.iter().position(|choice| *choice == i));
                let next = if edit.move_to_start {
                    choices.first().copied()
                } else if edit.move_to_end {
                    choices.last().copied()
                } else if edit.move_down > 0 {
                    choices
                        .get(current.map_or(0, |i| {
                            i.saturating_add(edit.move_down)
                                .min(choices.len().saturating_sub(1))
                        }))
                        .copied()
                } else if edit.move_up > 0 {
                    choices
                        .get(current.map_or(choices.len().saturating_sub(1), |i| {
                            i.saturating_sub(edit.move_up)
                        }))
                        .copied()
                } else {
                    None
                };
                if let Some(index) = next {
                    self.focused_item = Some(self.items[index].id);
                    event.highlighted = self.focused_item;
                    self.dirty = true;
                }
            }
            if (interaction.activate
                || interaction
                    .text_edit
                    .as_ref()
                    .is_some_and(|edit| edit.submit))
                && let Some(index) = self.focus_index()
            {
                event.activated = Some(self.items[index].id);
                if self.selected != Some(index) {
                    self.selected = Some(index);
                    event.selection_changed = true;
                    event.selected = event.activated;
                }
                self.dirty = true;
            }
        }
        if event.selection_changed {
            self.dirty = true;
        }
        event
    }

    fn preferred_width(&self) -> f32 {
        let mut max_width = self.style.min_width;
        for item in &self.items {
            let text_width = estimate_text_size(&item.label, self.style.font_size).x;
            let secondary_width = item
                .secondary
                .as_deref()
                .map(|text| estimate_text_size(text, self.style.secondary_font_size).x)
                .unwrap_or(0.0);
            let secondary_gap = if secondary_width > 0.0 {
                self.style.secondary_gap
            } else {
                0.0
            };
            let total = text_width
                + secondary_width
                + secondary_gap
                + self.style.text_padding.x * 2.0
                + self.thumbnail_offset(item);
            max_width = max_width.max(total);
        }
        max_width + self.style.padding.x * 2.0
    }

    fn thumbnail_size(&self) -> Vec2 {
        let height = (self.style.row_height - 8.0).clamp(0.0, 38.0);
        Vec2::new(height * (52.0 / 38.0), height)
    }

    fn thumbnail_offset(&self, item: &ListItem) -> f32 {
        item.thumbnail
            .map_or(0.0, |_| self.thumbnail_size().x + 9.0)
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
        self.secondary_origins.clear();
        if self.items.is_empty() {
            return;
        }
        let mut cursor_y = self.bounds.min.y + self.style.padding.y;
        let text_offset = Vec2::new(
            self.style.text_padding.x,
            (self.style.row_height - self.style.font_size) * 0.5 + self.style.text_padding.y,
        );
        for item in &self.items {
            let item_rect = Rect::from_min_max(
                Vec2::new(self.bounds.min.x + self.style.padding.x, cursor_y),
                Vec2::new(
                    self.bounds.max.x - self.style.padding.x,
                    cursor_y + self.style.row_height,
                ),
            );
            self.item_bounds.push(item_rect);
            self.text_origins.push(Vec2::new(
                item_rect.min.x + text_offset.x + self.thumbnail_offset(item),
                item_rect.min.y + text_offset.y,
            ));
            self.secondary_origins
                .push(item.secondary.as_deref().map(|text| {
                    let text_width = estimate_text_size(text, self.style.secondary_font_size).x;
                    Vec2::new(
                        item_rect.max.x - self.style.text_padding.x - text_width,
                        item_rect.min.y
                            + (self.style.row_height - self.style.secondary_font_size) * 0.5
                            + self.style.text_padding.y,
                    )
                }));
            cursor_y = item_rect.max.y + self.style.row_spacing;
        }
        self.dirty = true;
        self.layout_dirty = false;
    }
}

impl Widget for ListView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(
        &mut self,
        ctx: &mut super::widget::EventContext<'_>,
        event: &super::widget::UiEvent,
    ) {
        use super::widget::{PointerButton, PointerEventKind, UiEventKind, UiEventPhase, UiKey};
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            self.advance_motion(*delta_seconds, ctx.motion_theme());
            return;
        }
        if matches!(&event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel)
            || matches!(&event.kind, UiEventKind::Key(key) if key.key == UiKey::Escape)
        {
            self.pressed = false;
            self.pressed_item = None;
            self.hovered = None;
            self.dirty = true;
            ctx.release_pointer();
            ctx.request_paint();
            return;
        }
        if !self.enabled || ctx.phase() != UiEventPhase::Target {
            return;
        }
        let handled_key = if let UiEventKind::Key(key) = &event.kind {
            if key.modifiers.shift
                || key.modifiers.control
                || key.modifiers.alt
                || key.modifiers.command
            {
                return;
            }
            if ctx.is_focused()
                && self.items.iter().any(|item| item.enabled)
                && matches!(key.key, UiKey::PageUp | UiKey::PageDown)
            {
                const PAGE_STEP: usize = 10;
                let choices = self
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(|(i, item)| item.enabled.then_some(i))
                    .collect::<Vec<_>>();
                let current = self
                    .focus_index()
                    .and_then(|i| choices.iter().position(|choice| *choice == i));
                let step = PAGE_STEP.saturating_mul(key.repeat_count.max(1) as usize);
                let next = if key.key == UiKey::PageDown {
                    choices
                        .get(current.map_or(0, |i| {
                            i.saturating_add(step).min(choices.len().saturating_sub(1))
                        }))
                        .copied()
                } else {
                    choices
                        .get(current.map_or(choices.len().saturating_sub(1), |i| {
                            i.saturating_sub(step)
                        }))
                        .copied()
                };
                if let Some(index) = next {
                    let id = self.items[index].id;
                    self.focused_item = Some(id);
                    self.dirty = true;
                    let update = self.event_update(ListViewEvent {
                        highlighted: Some(id),
                        ..ListViewEvent::default()
                    });
                    ctx.apply_widget_update(update);
                    ctx.request_paint();
                }
                ctx.stop_propagation();
                return;
            }
            ctx.is_focused()
                && self.items.iter().any(|item| item.enabled)
                && matches!(
                    key.key,
                    UiKey::ArrowUp
                        | UiKey::ArrowDown
                        | UiKey::Home
                        | UiKey::End
                        | UiKey::Enter
                        | UiKey::Space
                )
        } else {
            false
        };
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
        {
            if pointer.kind == PointerEventKind::Down {
                ctx.capture_pointer();
            }
            if pointer.kind == PointerEventKind::Up {
                ctx.release_pointer();
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let output = self.apply_event_state_impl(interaction, 0., ctx.motion_theme());
            ctx.apply_widget_update(output);
            if handled_key {
                ctx.stop_propagation();
            }
        }
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(self.preferred_width(), self.preferred_height())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = max_size.x.max(self.preferred_width());
        let height = self.preferred_height();
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        let bounds_changed = self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max;
        if bounds_changed {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        if bounds_changed || self.layout_dirty || self.item_bounds.len() != self.items.len() {
            self.recompute_item_geometry();
        }
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.motion.focus() > 0.0 {
            let focus_bounds = self
                .focus_index()
                .and_then(|index| self.item_bounds.get(index))
                .copied()
                .unwrap_or(self.bounds);
            crate::widgets::visual::draw_focus_ring(
                renderer,
                focus_bounds,
                self.style.corner_radii,
                self.style.focus_ring_color,
                self.style.focus_ring_width,
                self.style.focus_ring_gap,
                self.motion.focus(),
            );
        }
        if let Some(bg) = self.style.background {
            let stroke = self
                .style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width));
            renderer.draw_rounded_rect_aa(self.bounds, self.style.corner_radii, Some(bg), stroke);
        } else if let Some(color) = self.style.border_color {
            renderer.draw_rounded_rect_aa(
                self.bounds,
                self.style.corner_radii,
                None,
                Some(StrokeStyle::new(color, self.style.border_width)),
            );
        }

        let mut row_cache = self.row_text_cache.borrow_mut();
        if row_cache.len() != self.items.len() {
            row_cache.resize_with(self.items.len(), RowMeasuredText::default);
        }
        let default_request = crate::FontRequest::default();
        let default_options = crate::font::TextLayoutOptions::default();
        let cull = !renderer.is_recording_widgets();
        let cull_margin = Vec2::splat(32.0);
        // `item_bounds` 严格按 Y 单调递增，用二分定位可见切片把每帧遍历从 O(N) 降为 O(log N + 可见行)。
        let (start_index, end_index) = if cull
            && let Some(clip) = renderer.clip_rect()
            && self.item_bounds.len() == self.items.len()
        {
            let start = self
                .item_bounds
                .partition_point(|rect| rect.max.y + cull_margin.y < clip.min.y);
            let end = self
                .item_bounds
                .partition_point(|rect| rect.min.y - cull_margin.y <= clip.max.y);
            (start, end)
        } else {
            (0, self.items.len())
        };
        let clip_items = self.bounds.max.x > self.bounds.min.x
            && self.bounds.max.y > self.bounds.min.y;
        if clip_items {
            renderer.push_clip(self.bounds);
        }
        for (offset, item) in self.items[start_index..end_index].iter().enumerate() {
            let index = start_index + offset;
            if let Some(rect) = self.item_bounds.get(index).copied() {
                if cull
                    && !renderer.is_rect_visible(Rect::from_min_max(
                        rect.min - cull_margin,
                        rect.max + cull_margin,
                    ))
                {
                    continue;
                }
                let mut highlight = if self.selected == Some(index) {
                    Some(self.style.selected_color)
                } else if self.hovered == Some(index) {
                    Some(lerp_color(
                        Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                        self.style.hover_color,
                        self.motion.hover(),
                    ))
                } else {
                    None
                };
                if self.hovered == Some(index) && self.motion.press() > 0.0 {
                    highlight = Some(lerp_color(
                        highlight.unwrap_or(self.style.hover_color),
                        self.style.pressed_color,
                        self.motion.press(),
                    ));
                }
                if let Some(color) = highlight {
                    renderer.draw_rounded_rect_aa(
                        rect,
                        CornerRadii::same(self.style.row_corner_radius),
                        Some(color),
                        None,
                    );
                }
                if self.selected == Some(index) {
                    let indicator = Rect::from_min_max(
                        rect.min,
                        Vec2::new(
                            rect.min.x + self.style.selection_indicator_width,
                            rect.max.y,
                        ),
                    );
                    renderer.draw_rounded_rect_aa(
                        indicator,
                        CornerRadii::same(self.style.selection_indicator_width * 0.5),
                        Some(self.style.selection_indicator_color),
                        None,
                    );
                }
                if let Some(info) = item
                    .thumbnail
                    .and_then(|handle| renderer.image_info(handle))
                {
                    let size = self.thumbnail_size();
                    let origin = Vec2::new(
                        rect.min.x + self.style.text_padding.x,
                        rect.min.y + (rect.size().y - size.y) * 0.5,
                    );
                    renderer.draw_image_quad(
                        Rect::from_min_max(origin, origin + size),
                        info.uv_min,
                        info.uv_max,
                        Color32::from_rgb(255, 255, 255),
                    );
                }
                if let Some(menu) = self.item_menu_bounds(index) {
                    for offset in [-5., 0., 5.] {
                        let center = (menu.min + menu.max) * 0.5 + Vec2::new(offset, 0.);
                        renderer.draw_rounded_rect_aa(
                            Rect::from_min_max(
                                center - Vec2::splat(1.5),
                                center + Vec2::splat(1.5),
                            ),
                            CornerRadii::same(1.5),
                            Some(self.style.secondary_text_color),
                            None,
                        );
                    }
                }
                let origin = self.text_origins.get(index).copied().unwrap_or(rect.min);
                let text_color = if self.enabled && item.enabled {
                    self.style.text_color
                } else {
                    self.style.disabled_text_color
                };
                let menu = self.item_menu_bounds(index);
                if let Some(menu) = menu {
                    renderer.push_clip(Rect::from_min_max(
                        rect.min,
                        Vec2::new(menu.min.x, rect.max.y),
                    ));
                }
                if !item.label.is_empty()
                    && let Ok(measured) = row_cache[index].primary.get_or_measure(
                        renderer,
                        &item.label,
                        self.style.font_size,
                        default_options,
                        &default_request,
                    )
                {
                    let _ = renderer.draw_measured_text(&measured, origin, text_color);
                }
                if menu.is_some() {
                    renderer.pop_clip();
                }
                if !item.menu
                    && let (Some(text), Some(origin)) =
                        (item.secondary.as_deref(), self.secondary_origins[index])
                    && !text.is_empty()
                    && let Ok(measured) = row_cache[index].secondary.get_or_measure(
                        renderer,
                        text,
                        self.style.secondary_font_size,
                        default_options,
                        &default_request,
                    )
                {
                    let _ = renderer.draw_measured_text(
                        &measured,
                        origin,
                        if item.enabled {
                            self.style.secondary_text_color
                        } else {
                            self.style.disabled_text_color
                        },
                    );
                }
            }
        }
        if clip_items {
            renderer.pop_clip();
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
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

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(ListViewStyle::from_theme(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            focus_policy: if self.enabled && self.items.iter().any(|item| item.enabled) {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            needs_frame: self.motion.is_active(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for ListView {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let pref = self.preferred_size();
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                pref.x.min(input.constraints.max.x.max(0.0))
            } else {
                pref.x
            },
            if input.constraints.max.y.is_finite() {
                pref.y.min(input.constraints.max.y.max(0.0))
            } else {
                pref.y
            },
        )
    }

    fn arrange(&mut self, rect: Rect) {
        let bounds_changed = self.bounds != rect;
        if bounds_changed {
            self.bounds = rect;
            self.dirty = true;
        }
        if bounds_changed || self.layout_dirty || self.item_bounds.len() != self.items.len() {
            self.recompute_item_geometry();
        }
        self.layout_dirty = false;
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for ListView {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::List,
            selected: Some(self.selected.is_some()),
            ..WidgetSemantics::default()
        }
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                Some(crate::SemanticsNode {
                    id: item.id,
                    owner: self.id,
                    clips_children: false,
                    bounds: *self.item_bounds.get(index)?,
                    enabled: self.enabled && item.enabled,
                    focused: self.focused && self.focused_item == Some(item.id),
                    semantics: WidgetSemantics {
                        role: SemanticsRole::ListItem,
                        label: Some(item.label.clone()),
                        description: item.secondary.clone(),
                        selected: Some(self.selected == Some(index)),
                        actions: if self.enabled && item.enabled {
                            let mut actions = vec![
                                crate::SemanticsActionKind::Focus,
                                crate::SemanticsActionKind::Activate,
                            ];
                            if item.menu {
                                actions.push(crate::SemanticsActionKind::ShowContextMenu);
                            }
                            actions
                        } else {
                            Vec::new()
                        },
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
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.enabled {
            return None;
        }
        let index = self
            .items
            .iter()
            .position(|item| item.id == target && item.enabled)?;
        if *action == crate::SemanticsAction::ShowContextMenu && self.items[index].menu {
            return Some(self.event_update(ListViewEvent {
                menu_requested: Some(target),
                ..Default::default()
            }));
        }
        if !matches!(
            action,
            crate::SemanticsAction::Focus | crate::SemanticsAction::Activate
        ) {
            return None;
        }
        self.focused = true;
        self.focused_item = Some(target);
        self.dirty = true;
        if *action == crate::SemanticsAction::Focus {
            return Some(WidgetUpdate::default());
        }
        let mut event = ListViewEvent {
            activated: Some(target),
            ..Default::default()
        };
        if self.selected != Some(index) {
            self.selected = Some(index);
            event.selection_changed = true;
            event.selected = Some(target);
        }
        Some(self.event_update(event))
    }
}

/// 列表控件的外观配置，包括配色、尺寸与间距。
#[derive(Clone, Copy, Debug, PartialEq)]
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
    pub pressed_color: Color32,
    pub secondary_text_color: Color32,
    pub secondary_font_size: f32,
    pub secondary_gap: f32,
    pub row_corner_radius: f32,
    pub selection_indicator_color: Color32,
    pub selection_indicator_width: f32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub min_width: f32,
}

impl ListView {
    fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = ListView::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        self.event_update(event)
    }

    fn event_update(&self, event: ListViewEvent) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        for (kind, id, emit) in [
            (
                UiActionKind::ContextRequested,
                event.menu_requested,
                event.menu_requested.is_some(),
            ),
            (
                UiActionKind::Highlighted,
                event.hovered,
                event.hover_changed,
            ),
            (
                UiActionKind::Highlighted,
                event.highlighted,
                event.highlighted.is_some(),
            ),
            (
                UiActionKind::SelectionChanged,
                event.selected,
                event.selection_changed,
            ),
            (
                UiActionKind::Activated,
                event.activated,
                event.activated.is_some(),
            ),
        ] {
            if emit {
                let value = id
                    .and_then(|id| {
                        self.items
                            .iter()
                            .position(|item| item.id == id)
                            .map(|index| UiActionValue::Item {
                                index,
                                id,
                                key: Some(self.items[index].key.clone()),
                            })
                    })
                    .unwrap_or(UiActionValue::None);
                output
                    .actions
                    .push(UiAction::new(self.id, kind).with_value(value));
            }
        }
        output
    }
}

impl ListViewStyle {
    /// 从主题解析列表的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            background: Some(palette.field),
            border_color: Some(palette.border),
            border_width: 1.0,
            corner_radii: CornerRadii::same(metrics.corner_radius),
            padding: Vec2::new(6.0, 6.0),
            row_height: metrics.control_height,
            row_spacing: 0.0,
            text_padding: Vec2::new(12.0, 0.0),
            font_size: 14.0,
            text_color: palette.text,
            disabled_text_color: multiply_alpha(palette.muted, 0.55),
            hover_color: multiply_alpha(palette.accent, 0.08),
            selected_color: multiply_alpha(palette.accent, 0.12),
            pressed_color: multiply_alpha(palette.accent, 0.18),
            secondary_text_color: palette.muted,
            secondary_font_size: 12.0,
            secondary_gap: 16.0,
            row_corner_radius: 5.0,
            selection_indicator_color: palette.accent,
            selection_indicator_width: 3.0,
            focus_ring_color: palette.accent,
            focus_ring_width: metrics.focus_ring_width,
            focus_ring_gap: metrics.focus_ring_gap,
            min_width: 160.0,
        }
    }
}

impl Default for ListViewStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl ListView {
    fn apply_resolved_style(&mut self, style: ListViewStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: ListViewStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl ListViewStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.padding == other.padding
            && self.row_height == other.row_height
            && self.row_spacing == other.row_spacing
            && self.text_padding == other.text_padding
            && self.font_size == other.font_size
            && self.secondary_font_size == other.secondary_font_size
            && self.secondary_gap == other.secondary_gap
            && self.row_corner_radius == other.row_corner_radius
            && self.selection_indicator_width == other.selection_indicator_width
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
            && self.min_width == other.min_width
    }
}

impl ListView {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::PointerState;
    use crate::widgets::widget::WidgetExt;

    #[test]
    fn list_uses_theme_metrics_secondary_text_and_full_width_rows() {
        let mut list = ListView::new();
        let selected = list.add_item(
            ListItem::new("Print String")
                .with_key("print")
                .with_secondary("工具"),
        );
        list.add_item(ListItem::new("Disabled").with_enabled(false));
        list.layout(Vec2::ZERO, Vec2::new(320.0, 200.0));

        assert_eq!(list.style().row_height, 32.0);
        assert_eq!(
            list.item_bounds[0].min.x,
            list.bounds.min.x + list.style.padding.x
        );
        assert!(list.secondary_origins[0].is_some());

        let center = Vec2::new(40.0, 20.0);
        list.update_interaction(EventState {
            pointer: Some(PointerState {
                position: center,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let event = list.update_interaction(EventState {
            pointer: Some(PointerState {
                position: center,
                pressed: false,
                released: true,
            }),
            ..EventState::default()
        });
        assert_eq!(event.selected, Some(selected));
        assert_eq!(list.selected(), Some(selected));
    }

    #[test]
    fn managed_list_follows_theme_and_focus_motion_is_paint_only() {
        let mut list = ListView::new();
        list.add_item(ListItem::new("Item"));
        list.layout(Vec2::ZERO, Vec2::new(200.0, 80.0));
        list.mark_clean();
        list.apply_theme(&Theme::light());
        assert_eq!(list.style().background, Some(Theme::light().palette.field));
        list.layout(Vec2::ZERO, Vec2::new(200.0, 80.0));
        list.mark_clean();
        list.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            ..EventState::default()
        });
        list.advance_motion(0.06, MotionTheme::default());
        assert_eq!(list.invalidation(), WidgetInvalidation::Paint);
        assert!(list.needs_frame());
    }

    #[test]
    fn list_view_culls_offscreen_rows_against_active_clip() {
        let mut list = ListView::new();
        let mut last_id = Uuid::nil();
        for i in 0..40 {
            last_id = list.add_item(ListItem::new(format!("Row {i}")));
        }
        list.layout(Vec2::ZERO, Vec2::new(240.0, 1600.0));
        list.set_selected(Some(last_id));

        let mut atlas = crate::FontAtlas::default();
        let mut full_renderer = Renderer::new(&mut atlas, None);
        list.render(&mut full_renderer);
        let full_mesh = full_renderer.into_mesh();

        let mut clipped_renderer = Renderer::new(&mut atlas, None);
        clipped_renderer.push_clip(Rect::from_min_max(Vec2::ZERO, Vec2::new(240.0, 100.0)));
        list.render(&mut clipped_renderer);
        clipped_renderer.pop_clip();
        let clipped_mesh = clipped_renderer.into_mesh();

        assert!(clipped_mesh.glyphs.len() < full_mesh.glyphs.len());
        assert!(clipped_mesh.vertices.len() < full_mesh.vertices.len());
    }
}
