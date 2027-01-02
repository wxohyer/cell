use super::*;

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

