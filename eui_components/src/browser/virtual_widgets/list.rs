use super::*;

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

