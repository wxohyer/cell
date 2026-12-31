//! 可直接挂载的虚拟化列表（`VirtualList`）与虚拟化网格（`VirtualGrid`）控件。
//!
//! 复用 [`crate::virtual_viewport`] 完成 $O(1)$ / $O(\log N)$ 可见切片裁剪、滚动钳制与
//! 一维/二维键盘导航；绘制阶段仅遍历当前视口内的可见条目。

use eui::{
    BoundedSemanticsWidget, CursorIcon, EventContext, FocusPolicy, LayoutSupport, MeasureInput,
    PointerButton, PointerEventKind, Renderer, SemanticsBudget, SemanticsRole,
    SemanticsSnapshotError, StrokeStyle, Theme, UiActionKind, UiActionValue, UiEvent, UiEventKind,
    UiEventPhase, UiFocusEventKind, UiKey, UiSelectionKey, Widget, WidgetId, WidgetInvalidation,
    WidgetPolicy, WidgetSemantics, WidgetSurface,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::virtual_viewport::{VirtualGridViewport, VirtualListViewport, VirtualRowLayout};

fn multiply_alpha(color: Color32, factor: f32) -> Color32 {
    let [r, g, b, a] = color.to_rgba();
    Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * factor.clamp(0.0, 1.0)).round() as u8)
}

fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x
        && point.x <= rect.max.x
        && point.y >= rect.min.y
        && point.y <= rect.max.y
}

/// 虚拟列表/网格共享的条目描述（保持稳定 `key`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualItem {
    pub key: String,
    pub label: String,
    pub secondary: Option<String>,
    pub enabled: bool,
}

impl VirtualItem {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            secondary: None,
            enabled: true,
        }
    }

    pub fn with_secondary(mut self, secondary: impl Into<String>) -> Self {
        self.secondary = Some(secondary.into());
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// `VirtualList` 与 `VirtualGrid` 共享的主题化视觉样式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualWidgetStyle {
    pub background: Color32,
    pub border: Color32,
    pub row_hover: Color32,
    pub row_selected: Color32,
    pub accent: Color32,
    pub text: Color32,
    pub secondary_text: Color32,
    pub disabled_text: Color32,
    pub scrollbar_thumb: Color32,
    pub border_width: f32,
    pub corner_radius: f32,
    pub row_height: f32,
    pub row_gap: f32,
    pub cell_size: Vec2,
    pub cell_gap: Vec2,
    pub padding: Vec2,
    pub font_size: f32,
    pub secondary_font_size: f32,
}

impl VirtualWidgetStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        Self {
            background: p.field,
            border: p.border,
            row_hover: multiply_alpha(p.accent, 0.08),
            row_selected: multiply_alpha(p.accent, 0.16),
            accent: p.accent,
            text: p.text,
            secondary_text: p.muted,
            disabled_text: multiply_alpha(p.muted, 0.55),
            scrollbar_thumb: multiply_alpha(p.muted, 0.45),
            border_width: 1.0,
            corner_radius: m.corner_radius,
            row_height: m.control_height,
            row_gap: 2.0,
            cell_size: Vec2::new(112.0, 76.0),
            cell_gap: Vec2::new(8.0, 8.0),
            padding: Vec2::new(6.0, 6.0),
            font_size: 13.0,
            secondary_font_size: 11.0,
        }
    }
}

impl Default for VirtualWidgetStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn draw_scrollbar(
    renderer: &mut Renderer,
    bounds: Rect,
    scroll_offset: f32,
    max_scroll: f32,
    thumb_color: Color32,
) {
    if max_scroll <= 0.0 || bounds.height() <= 16.0 {
        return;
    }
    let track_h = bounds.height() - 4.0;
    let ratio = (bounds.height() / (bounds.height() + max_scroll)).clamp(0.08, 1.0);
    let thumb_h = (track_h * ratio).max(16.0).min(track_h);
    let progress = (scroll_offset / max_scroll).clamp(0.0, 1.0);
    let top = bounds.min.y + 2.0 + (track_h - thumb_h) * progress;
    let rect = Rect::from_min_max(
        Vec2::new(bounds.max.x - 6.0, top),
        Vec2::new(bounds.max.x - 2.0, top + thumb_h),
    );
    renderer.draw_rounded_rect(rect, CornerRadii::same(2.0), Some(thumb_color), None);
}

fn selection_value(items: &[VirtualItem], index: usize) -> UiActionValue {
    UiActionValue::Selection {
        index,
        key: items
            .get(index)
            .map(|item| UiSelectionKey::Text(item.key.clone())),
    }
}

fn next_enabled(items: &[VirtualItem], start: usize, forward: bool) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let start = start.min(items.len() - 1);
    if forward {
        (start..items.len()).find(|&i| items[i].enabled)
    } else {
        (0..=start).rev().find(|&i| items[i].enabled)
    }
}

/// 大数据量一维虚拟列表控件（仅绘制当前视口内可见行）。
pub struct VirtualList {
    id: WidgetId,
    bounds: Rect,
    items: Vec<VirtualItem>,
    viewport: VirtualListViewport,
    selected: Option<usize>,
    hovered: Option<usize>,
    focused: bool,
    enabled: bool,
    style: VirtualWidgetStyle,
    theme_managed: bool,
    dirty: bool,
    overscan: usize,
    variable_heights: Option<Vec<f32>>,
}

impl VirtualList {
    pub fn new(items: Vec<VirtualItem>) -> Self {
        let style = VirtualWidgetStyle::default();
        let layout = VirtualRowLayout::fixed(items.len(), style.row_height, style.row_gap);
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            items,
            viewport: VirtualListViewport::new(layout),
            selected: None,
            hovered: None,
            focused: false,
            enabled: true,
            style,
            theme_managed: true,
            dirty: true,
            overscan: 2,
            variable_heights: None,
        }
    }

    pub fn items(&self) -> &[VirtualItem] {
        &self.items
    }

    pub fn set_items(&mut self, items: Vec<VirtualItem>) {
        let selected_key = self
            .selected
            .and_then(|i| self.items.get(i))
            .map(|item| item.key.clone());
        self.items = items;
        self.variable_heights = None;
        self.rebuild_layout();
        self.selected =
            selected_key.and_then(|key| self.items.iter().position(|item| item.key == key));
        self.hovered = None;
        self.dirty = true;
    }

    /// 设置可变行高列表（长度须与 `items` 一致，否则回退固定行高）。
    pub fn set_variable_heights(&mut self, heights: Option<Vec<f32>>) {
        self.variable_heights = heights.filter(|h| h.len() == self.items.len());
        self.rebuild_layout();
        self.dirty = true;
    }

    fn rebuild_layout(&mut self) {
        let layout = if let Some(heights) = &self.variable_heights {
            VirtualRowLayout::variable(heights, self.style.row_gap)
        } else {
            VirtualRowLayout::fixed(self.items.len(), self.style.row_height, self.style.row_gap)
        };
        self.viewport.set_layout(layout);
    }

    fn content_bounds(&self) -> Rect {
        let min = self.bounds.min + self.style.padding;
        let max = Vec2::new(
            (self.bounds.max.x - self.style.padding.x).max(min.x),
            (self.bounds.max.y - self.style.padding.y).max(min.y),
        );
        Rect::from_min_max(min, max)
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn set_selected(&mut self, index: Option<usize>) {
        let next = index.filter(|&i| i < self.items.len());
        if self.selected != next {
            self.selected = next;
            self.viewport.set_active(next);
            self.dirty = true;
        }
    }

    pub fn scroll_offset(&self) -> f32 {
        self.viewport.scroll_offset()
    }

    pub fn visible_range(&self) -> std::ops::Range<usize> {
        self.viewport.visible_range(self.overscan)
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.hovered = None;
                self.focused = false;
            }
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &VirtualWidgetStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut VirtualWidgetStyle {
        self.theme_managed = false;
        self.dirty = true;
        &mut self.style
    }
}

impl Widget for VirtualList {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if !self.enabled {
            return;
        }
        match &event.kind {
            UiEventKind::Focus(focus) => {
                self.focused = focus.kind == UiFocusEventKind::In;
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Wheel(wheel) => {
                if self.viewport.scroll_by(-wheel.delta.y) {
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Pointer(pointer) => {
                let inner = self.content_bounds();
                let hit = contains(inner, pointer.position).then(|| {
                    let y = pointer.position.y - inner.min.y + self.viewport.scroll_offset();
                    self.viewport.layout().row_at(y)
                }).flatten();
                match pointer.kind {
                    PointerEventKind::Leave | PointerEventKind::Cancel => {
                        if self.hovered.take().is_some() {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Enter | PointerEventKind::Move => {
                        if self.hovered != hit {
                            self.hovered = hit;
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        if hit.is_some_and(|i| self.items[i].enabled) {
                            ctx.set_cursor_icon(CursorIcon::Pointer);
                        }
                    }
                    PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                        ctx.request_focus();
                        if let Some(index) = hit.filter(|&i| self.items[i].enabled) {
                            let changed = self.selected != Some(index);
                            self.selected = Some(index);
                            self.viewport.set_active(Some(index));
                            if changed {
                                ctx.emit_action_value(
                                    UiActionKind::SelectionChanged,
                                    selection_value(&self.items, index),
                                );
                            }
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }
            UiEventKind::Key(key) if ctx.is_focused() => {
                if key.modifiers.control || key.modifiers.alt || key.modifiers.command {
                    return;
                }
                match key.key {
                    UiKey::Enter | UiKey::Space => {
                        if let Some(index) = self
                            .viewport
                            .active()
                            .or(self.selected)
                            .filter(|&i| i < self.items.len() && self.items[i].enabled)
                        {
                            self.selected = Some(index);
                            ctx.emit_action_value(
                                UiActionKind::Activated,
                                selection_value(&self.items, index),
                            );
                            ctx.stop_propagation();
                        }
                    }
                    nav @ (UiKey::ArrowUp
                    | UiKey::ArrowDown
                    | UiKey::Home
                    | UiKey::End
                    | UiKey::PageUp
                    | UiKey::PageDown) => {
                        let forward = matches!(nav, UiKey::ArrowDown | UiKey::PageDown | UiKey::Home);
                        let raw = if self.viewport.active().is_none()
                            && matches!(nav, UiKey::ArrowDown | UiKey::ArrowUp)
                            && !self.items.is_empty()
                        {
                            Some(if nav == UiKey::ArrowDown {
                                0
                            } else {
                                self.items.len() - 1
                            })
                        } else {
                            self.viewport.navigate(nav)
                        };
                        if let Some(raw) = raw
                            && let Some(index) = next_enabled(&self.items, raw, forward)
                                .or_else(|| next_enabled(&self.items, raw, !forward))
                        {
                            self.viewport.set_active(Some(index));
                            let changed = self.selected != Some(index);
                            self.selected = Some(index);
                            if changed {
                                ctx.emit_action_value(
                                    UiActionKind::SelectionChanged,
                                    selection_value(&self.items, index),
                                );
                            }
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(260.0, 220.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            self.preferred_size().x
        };
        let height = if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            self.preferred_size().y
        };
        let next = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != next {
            self.bounds = next;
            self.viewport
                .set_viewport_height(self.content_bounds().height());
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        let radii = CornerRadii::same(self.style.corner_radius);
        renderer.draw_rounded_rect_aa(
            self.bounds,
            radii,
            Some(self.style.background),
            Some(StrokeStyle::new(
                if self.focused {
                    self.style.accent
                } else {
                    self.style.border
                },
                self.style.border_width,
            )),
        );
        let inner = self.content_bounds();
        renderer.push_clip(inner);
        let scroll = self.viewport.scroll_offset();
        for index in self.viewport.visible_range(self.overscan) {
            let Some((top, bottom)) = self.viewport.layout().item_span(index) else {
                continue;
            };
            let item = &self.items[index];
            let rect = Rect::from_min_max(
                Vec2::new(inner.min.x, inner.min.y + top - scroll),
                Vec2::new(inner.max.x, inner.min.y + bottom - scroll),
            );
            let bg = if self.selected == Some(index) {
                Some(self.style.row_selected)
            } else if self.hovered == Some(index) && item.enabled {
                Some(self.style.row_hover)
            } else {
                None
            };
            if let Some(fill) = bg {
                renderer.draw_rounded_rect(rect, CornerRadii::same(4.0), Some(fill), None);
            }
            let text_y = rect.min.y + ((rect.height() - self.style.font_size) * 0.5).max(0.0);
            let text_color = if item.enabled && self.enabled {
                self.style.text
            } else {
                self.style.disabled_text
            };
            renderer.draw_text(
                Vec2::new(rect.min.x + 10.0, text_y),
                &item.label,
                text_color,
                self.style.font_size,
                None,
            );
        }
        renderer.pop_clip();
        draw_scrollbar(
            renderer,
            self.bounds,
            self.viewport.scroll_offset(),
            self.viewport.max_scroll_offset(),
            self.style.scrollbar_thumb,
        );
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let next = VirtualWidgetStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.rebuild_layout();
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            focus_policy: if self.enabled {
                FocusPolicy::Strong
            } else {
                FocusPolicy::None
            },
            enabled: self.enabled,
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl WidgetSurface for VirtualList {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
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
        if self.bounds != rect {
            self.bounds = rect;
            self.viewport
                .set_viewport_height(self.content_bounds().height());
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for VirtualList {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::List,
            value: self
                .selected
                .and_then(|i| self.items.get(i))
                .map(|item| item.label.clone()),
            value_min: Some(0.0),
            value_max: Some(self.items.len() as f64),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut SemanticsBudget,
    ) -> Result<WidgetSemantics, SemanticsSnapshotError> {
        let value = self
            .selected
            .and_then(|i| self.items.get(i))
            .map(|item| budget.copy_text(&item.label))
            .transpose()?;
        Ok(WidgetSemantics {
            role: SemanticsRole::List,
            value,
            value_min: Some(0.0),
            value_max: Some(self.items.len() as f64),
            ..WidgetSemantics::default()
        })
    }
}

/// 大数据量二维虚拟网格控件（自适应列数，仅绘制当前视口内可见单元）。
pub struct VirtualGrid {
    id: WidgetId,
    bounds: Rect,
    items: Vec<VirtualItem>,
    viewport: VirtualGridViewport,
    selected: Option<usize>,
    hovered: Option<usize>,
    focused: bool,
    enabled: bool,
    style: VirtualWidgetStyle,
    theme_managed: bool,
    dirty: bool,
    overscan_rows: usize,
}

impl VirtualGrid {
    pub fn new(items: Vec<VirtualItem>) -> Self {
        let style = VirtualWidgetStyle::default();
        let viewport = VirtualGridViewport::new(items.len(), style.cell_size, style.cell_gap);
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            items,
            viewport,
            selected: None,
            hovered: None,
            focused: false,
            enabled: true,
            style,
            theme_managed: true,
            dirty: true,
            overscan_rows: 1,
        }
    }

    pub fn set_items(&mut self, items: Vec<VirtualItem>) {
        let selected_key = self
            .selected
            .and_then(|i| self.items.get(i))
            .map(|item| item.key.clone());
        self.items = items;
        self.viewport.set_item_count(self.items.len());
        self.selected =
            selected_key.and_then(|key| self.items.iter().position(|item| item.key == key));
        self.hovered = None;
        self.dirty = true;
    }

    fn content_bounds(&self) -> Rect {
        let min = self.bounds.min + self.style.padding;
        let max = Vec2::new(
            (self.bounds.max.x - self.style.padding.x).max(min.x),
            (self.bounds.max.y - self.style.padding.y).max(min.y),
        );
        Rect::from_min_max(min, max)
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn visible_items(&self) -> std::ops::Range<usize> {
        self.viewport
            .visible_items(self.content_bounds().size(), self.overscan_rows)
    }

    pub fn scroll_offset(&self) -> f32 {
        self.viewport.scroll_offset()
    }

    pub fn set_cell_size(&mut self, cell_size: Vec2) {
        self.style.cell_size = cell_size;
        self.viewport =
            VirtualGridViewport::new(self.items.len(), self.style.cell_size, self.style.cell_gap);
        self.dirty = true;
    }

    pub fn style(&self) -> &VirtualWidgetStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut VirtualWidgetStyle {
        self.theme_managed = false;
        self.dirty = true;
        &mut self.style
    }
}

impl Widget for VirtualGrid {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        let inner = self.content_bounds();
        let view_size = inner.size();
        match &event.kind {
            UiEventKind::Focus(focus) => {
                self.focused = focus.kind == UiFocusEventKind::In;
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Wheel(wheel) => {
                if self
                    .viewport
                    .set_scroll_offset(self.viewport.scroll_offset() - wheel.delta.y, view_size)
                {
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Pointer(pointer) => {
                let hit = contains(inner, pointer.position)
                    .then(|| {
                        let local = pointer.position - inner.min
                            + Vec2::new(0.0, self.viewport.scroll_offset());
                        self.viewport.item_at(local, view_size.x)
                    })
                    .flatten();
                match pointer.kind {
                    PointerEventKind::Leave | PointerEventKind::Cancel => {
                        if self.hovered.take().is_some() {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Enter | PointerEventKind::Move => {
                        if self.hovered != hit {
                            self.hovered = hit;
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        if hit.is_some_and(|i| self.items[i].enabled) {
                            ctx.set_cursor_icon(CursorIcon::Pointer);
                        }
                    }
                    PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                        ctx.request_focus();
                        if let Some(index) = hit.filter(|&i| self.items[i].enabled) {
                            let changed = self.selected != Some(index);
                            self.selected = Some(index);
                            if changed {
                                ctx.emit_action_value(
                                    UiActionKind::SelectionChanged,
                                    selection_value(&self.items, index),
                                );
                            }
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }
            UiEventKind::Key(key) if ctx.is_focused() => {
                if key.modifiers.control || key.modifiers.alt || key.modifiers.command {
                    return;
                }
                match key.key {
                    UiKey::Enter | UiKey::Space => {
                        if let Some(index) = self
                            .viewport
                            .active()
                            .or(self.selected)
                            .filter(|&i| i < self.items.len() && self.items[i].enabled)
                        {
                            self.selected = Some(index);
                            ctx.emit_action_value(
                                UiActionKind::Activated,
                                selection_value(&self.items, index),
                            );
                            ctx.stop_propagation();
                        }
                    }
                    nav @ (UiKey::ArrowLeft
                    | UiKey::ArrowRight
                    | UiKey::ArrowUp
                    | UiKey::ArrowDown
                    | UiKey::Home
                    | UiKey::End
                    | UiKey::PageUp
                    | UiKey::PageDown) => {
                        if let Some(index) = self.viewport.navigate(nav, view_size) {
                            let changed = self.selected != Some(index);
                            self.selected = Some(index);
                            if changed {
                                ctx.emit_action_value(
                                    UiActionKind::SelectionChanged,
                                    selection_value(&self.items, index),
                                );
                            }
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(380.0, 220.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            self.preferred_size().x
        };
        let height = if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            self.preferred_size().y
        };
        let next = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        let radii = CornerRadii::same(self.style.corner_radius);
        renderer.draw_rounded_rect_aa(
            self.bounds,
            radii,
            Some(self.style.background),
            Some(StrokeStyle::new(
                if self.focused {
                    self.style.accent
                } else {
                    self.style.border
                },
                self.style.border_width,
            )),
        );
        let inner = self.content_bounds();
        let view_size = inner.size();
        let scroll = self.viewport.scroll_offset();
        renderer.push_clip(inner);
        for index in self.viewport.visible_items(view_size, self.overscan_rows) {
            let Some(cell) = self.viewport.cell_rect(index, view_size.x) else {
                continue;
            };
            let item = &self.items[index];
            let rect = Rect::from_min_max(
                inner.min + cell.min - Vec2::new(0.0, scroll),
                inner.min + cell.max - Vec2::new(0.0, scroll),
            );
            let bg = if self.selected == Some(index) {
                self.style.row_selected
            } else if self.hovered == Some(index) && item.enabled {
                self.style.row_hover
            } else {
                self.style.background
            };
            let border = if self.selected == Some(index) {
                self.style.accent
            } else {
                self.style.border
            };
            renderer.draw_rounded_rect_aa(
                rect,
                CornerRadii::same(4.0),
                Some(bg),
                Some(StrokeStyle::new(border, 1.0)),
            );
            let text_color = if item.enabled && self.enabled {
                self.style.text
            } else {
                self.style.disabled_text
            };
            let text_y = rect.min.y + ((rect.height() - self.style.font_size) * 0.5).max(0.0);
            renderer.draw_text(
                Vec2::new(rect.min.x + 8.0, text_y),
                &item.label,
                text_color,
                self.style.font_size,
                None,
            );
        }
        renderer.pop_clip();
        draw_scrollbar(
            renderer,
            self.bounds,
            self.viewport.scroll_offset(),
            self.viewport.max_scroll_offset(view_size),
            self.style.scrollbar_thumb,
        );
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let next = VirtualWidgetStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.viewport = VirtualGridViewport::new(
                    self.items.len(),
                    self.style.cell_size,
                    self.style.cell_gap,
                );
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            focus_policy: if self.enabled {
                FocusPolicy::Strong
            } else {
                FocusPolicy::None
            },
            enabled: self.enabled,
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl WidgetSurface for VirtualGrid {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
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
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for VirtualGrid {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::List,
            value: self
                .selected
                .and_then(|i| self.items.get(i))
                .map(|item| item.label.clone()),
            value_min: Some(0.0),
            value_max: Some(self.items.len() as f64),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut SemanticsBudget,
    ) -> Result<WidgetSemantics, SemanticsSnapshotError> {
        let value = self
            .selected
            .and_then(|i| self.items.get(i))
            .map(|item| budget.copy_text(&item.label))
            .transpose()?;
        Ok(WidgetSemantics {
            role: SemanticsRole::List,
            value,
            value_min: Some(0.0),
            value_max: Some(self.items.len() as f64),
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputKey};

    fn key(runtime: &mut UiRuntime, size: Vec2, k: UiInputKey) -> eui::UiFrame {
        let mut input = UiInputCollector::default();
        input.key_input(k.clone(), true, false);
        input.key_input(k, false, false);
        runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.0))
    }

    #[test]
    fn virtual_list_culls_large_data_and_supports_keyboard_and_wheel() {
        let items = (0..10_000)
            .map(|i| VirtualItem::new(format!("k-{i}"), format!("Row {i}")).with_enabled(i != 1))
            .collect();
        let list = VirtualList::new(items);
        let id = list.id();
        let size = Vec2::new(300.0, 200.0);
        let mut runtime = UiRuntime::new(UiScene::new(list));
        runtime.update(size);
        let visible = runtime
            .scene()
            .with_widget(id, |w| w.as_any().downcast_ref::<VirtualList>().unwrap().visible_range())
            .unwrap();
        assert!(visible.len() < 20);

        runtime.focus_widget(id);
        runtime.update(size);
        key(&mut runtime, size, UiInputKey::ArrowDown);
        assert_eq!(
            runtime
                .scene()
                .with_widget(id, |w| w.as_any().downcast_ref::<VirtualList>().unwrap().selected())
                .unwrap(),
            Some(0)
        );
        // Skipping disabled row 1 lands on row 2.
        key(&mut runtime, size, UiInputKey::ArrowDown);
        assert_eq!(
            runtime
                .scene()
                .with_widget(id, |w| w.as_any().downcast_ref::<VirtualList>().unwrap().selected())
                .unwrap(),
            Some(2)
        );
        let activated = key(&mut runtime, size, UiInputKey::Enter);
        assert!(
            activated
                .actions
                .iter()
                .any(|a| a.source == id && a.kind == UiActionKind::Activated)
        );
    }

    #[test]
    fn virtual_grid_renders_only_visible_cells_and_navigates_in_2d() {
        let items = (0..500)
            .map(|i| VirtualItem::new(format!("g-{i}"), format!("Item {i}")))
            .collect();
        let grid = VirtualGrid::new(items);
        let id = grid.id();
        let size = Vec2::new(380.0, 220.0);
        let mut runtime = UiRuntime::new(UiScene::new(grid));
        runtime.update(size);
        let visible = runtime
            .scene()
            .with_widget(id, |w| w.as_any().downcast_ref::<VirtualGrid>().unwrap().visible_items())
            .unwrap();
        assert!(visible.len() < 30);

        runtime.focus_widget(id);
        runtime.update(size);
        key(&mut runtime, size, UiInputKey::ArrowRight);
        key(&mut runtime, size, UiInputKey::ArrowDown);
        let selected = runtime
            .scene()
            .with_widget(id, |w| w.as_any().downcast_ref::<VirtualGrid>().unwrap().selected())
            .unwrap();
        assert_eq!(selected, Some(4));
        let activated = key(&mut runtime, size, UiInputKey::Space);
        assert!(
            activated
                .actions
                .iter()
                .any(|a| a.source == id && a.kind == UiActionKind::Activated)
        );
    }
}
