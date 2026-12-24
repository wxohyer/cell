//! Inspector 对 Widget、OverlayWidget、ClipboardWidget 与语义表面接口的实现。

use super::*;

pub(super) fn inspector_rows(item: &CollapseItem) -> &VBox {
    item.content()
        .as_any()
        .downcast_ref::<VBox>()
        .expect("Inspector owns each row list")
}

pub(super) fn inspector_row_key(row: &dyn Widget) -> &str {
    row.as_any()
        .downcast_ref::<InspectorPropertyRow>()
        .expect("Inspector owns each row")
        .key()
}

impl Widget for Inspector {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.min_size
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.sync_composite_style();
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        let header_height = self.header.required_height(max_size.x).min(max_size.y);
        self.header
            .layout(origin, Vec2::new(max_size.x, header_height));
        let body_origin = origin + Vec2::new(0.0, header_height);
        let body_size = Vec2::new(max_size.x, (max_size.y - header_height).max(0.0));
        self.scroll.layout(body_origin, body_size);
        let available_bounds = self.bounds;
        self.for_each_row_mut(|row| row.set_available_bounds(available_bounds));
        self.empty.layout(
            body_origin + Vec2::new(self.style.padding.x, 20.0),
            Vec2::new((body_size.x - self.style.padding.x * 2.0).max(0.0), 80.0),
        );
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        renderer.render_widget(&self.header);
        renderer.render_widget(&self.scroll);
        if self.empty_visible {
            renderer.render_widget(&self.empty);
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty
            || self.header.invalidation().needs_layout()
            || self.scroll.invalidation().needs_layout()
        {
            WidgetInvalidation::Layout
        } else if self.dirty
            || self.header.is_dirty()
            || self.scroll.is_dirty()
            || (self.empty_visible && self.empty.is_dirty())
        {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.header.mark_clean();
        self.scroll.mark_clean();
        self.empty.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.header);
        visitor(&self.scroll);
        if self.empty_visible {
            visitor(&self.empty);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.header);
        visitor(&mut self.scroll);
        if self.empty_visible {
            visitor(&mut self.empty);
        }
    }


    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id || ctx.phase() != UiEventPhase::Bubble {
            return;
        }
        let before_layout = self.layout_dirty;
        let response = self.sync_routed_children(ctx.target(), event);
        self.emit_response(ctx, response);
        if self.layout_dirty && !before_layout {
            ctx.request_layout();
        } else if self.dirty {
            ctx.request_paint();
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        if self.theme_managed {
            self.style = InspectorStyle::from_theme(theme);
        }
        self.apply_composite_style();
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
            needs_frame: self.collapse().is_some_and(WidgetExt::needs_frame),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_clipboard(&self) -> Option<&dyn crate::widgets::widget::ClipboardWidget> {
        Some(self)
    }
    fn as_clipboard_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::ClipboardWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for Inspector {

    fn render_overlay(&self, renderer: &mut Renderer) {
        self.for_each_row(|row| row.render_overlay_content(renderer));
    }
}

impl crate::widgets::widget::ClipboardWidget for Inspector {

    fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        // 虚拟单选激活可直接到达保留式筛选控件，不经过输入冒泡；
        // 必须在下一次输入前同步当前所有者的模型。
        if source != self.header.filter_widget_id() || self.filter == self.header.filter() {
            return WidgetUpdate::default();
        }
        self.sync_header_state(HeaderUpdate {
            filter_changed: true,
            ..Default::default()
        });
        WidgetUpdate {
            layout_requested: true,
            ..Default::default()
        }
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Inspector {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Properties")
    }
}

impl crate::widgets::widget::WidgetSurface for Inspector {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.measure(input.constraints);
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.header);
        visitor(&self.scroll);
        visitor(&self.empty);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.header);
        visitor(&mut self.scroll);
        visitor(&mut self.empty);
    }
}

#[cfg(test)]
pub(super) fn inspector_event_action(
    source: WidgetId,
    event: InspectorEvent,
    categories: &[InspectorCategory],
) -> crate::UiAction {
    match event {
        InspectorEvent::ValueChanged { key, value } => {
            crate::UiAction::new(source, UiActionKind::ValueChanged).with_value(
                UiActionValue::Property {
                    key,
                    value: inspector_action_value(value),
                },
            )
        }
        InspectorEvent::CategoryToggled { key, expanded } => crate::UiAction::new(
            source,
            if expanded {
                UiActionKind::Expanded
            } else {
                UiActionKind::Collapsed
            },
        )
        .with_value(UiActionValue::Expansion {
            key,
            active_keys: categories
                .iter()
                .filter(|category| category.expanded)
                .map(|category| category.key.clone())
                .collect(),
        }),
        InspectorEvent::Submitted { key } => crate::UiAction::new(source, UiActionKind::Submitted)
            .with_value(UiActionValue::Text(key)),
    }
}

pub(super) fn inspector_action_value(value: InspectorValue) -> UiPropertyValue {
    match value {
        InspectorValue::Text(value) => UiPropertyValue::Text(value),
        InspectorValue::Number(value) => UiPropertyValue::Number(value),
        InspectorValue::Boolean(value) => UiPropertyValue::Boolean(value),
        InspectorValue::Vector2(value) => UiPropertyValue::Vector2(value),
        InspectorValue::Vector3(value) => UiPropertyValue::Vector3(value),
        InspectorValue::Choice { selected, options } => {
            UiPropertyValue::Choice { selected, options }
        }
        InspectorValue::ReadOnly(value) => UiPropertyValue::ReadOnly(value),
    }
}

