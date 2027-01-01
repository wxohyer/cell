//! Menu 的 Widget、OverlayWidget、BoundedSemanticsWidget 与 WidgetSurface 实现。

use super::*;

impl Widget for Menu {

    fn handle_event(
        &mut self,
        ctx: &mut super::super::widget::EventContext<'_>,
        event: &super::super::widget::UiEvent,
    ) {
        use super::super::widget::{UiEventKind, UiEventPhase};
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            if self.advance_motion(*delta_seconds, ctx.motion_theme()) {
                ctx.request_paint();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Wheel(_) = &event.kind {
            if self.horizontal_popup.is_some() {
                ctx.stop_propagation();
            }
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            match pointer.kind {
                super::super::widget::PointerEventKind::Down => ctx.capture_pointer(),
                super::super::widget::PointerEventKind::Up | super::super::widget::PointerEventKind::Cancel => {
                    ctx.release_pointer()
                }
                _ => {}
            }
        }
        if ctx.owns_overlay_keyboard()
            && !matches!(
                event.kind,
                UiEventKind::Pointer(_) | UiEventKind::Focus(_) | UiEventKind::Wheel(_)
            )
        {
            ctx.stop_propagation();
            if let UiEventKind::Key(key) = &event.kind {
                let output = self.keyboard_event(key.key);
                ctx.apply_widget_update(output);
            }
            return;
        }
        if let UiEventKind::Key(key) = &event.kind {
            if ctx.is_focused() || ctx.is_semantic_activation() {
                ctx.stop_propagation();
                let output = self.keyboard_event(key.key);
                ctx.apply_widget_update(output);
            }
            return;
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let event = Menu::update_interaction(self, interaction);
            self.advance_motion(0.0, ctx.motion_theme());
            let output = self.event_update(event);
            ctx.apply_widget_update(output);
        }
    }

    fn invalidation(&self) -> crate::WidgetInvalidation {
        if self.layout_dirty {
            crate::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::WidgetInvalidation::Paint
        } else {
            crate::WidgetInvalidation::Clean
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.preferred_metrics()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_metrics();
        let width = if self.mode == MenuMode::Horizontal && max_size.x.is_finite() {
            preferred.x.min(max_size.x)
        } else if max_size.x.is_finite() {
            max_size.x.max(self.style.min_width)
        } else {
            preferred.x
        };
        let height = preferred.y.min(max_size.y.max(self.style.item_height));
        let bounds = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.rebuild_rows();
        self.sync_horizontal_popup();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let stroke = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));
        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            self.style.corner_radii,
            Some(self.style.background),
            stroke,
            self.style.shadow,
        );

        for row in &self.rows {
            if row.kind == RowKind::Divider {
                let center_y = (row.bounds.min.y + row.bounds.max.y) * 0.5;
                renderer.draw_polyline(
                    &[
                        Vec2::new(row.bounds.min.x, center_y),
                        Vec2::new(row.bounds.max.x, center_y),
                    ],
                    StrokeStyle::new(self.style.divider_color, 1.0),
                    false,
                );
                continue;
            }

            let key = row.key.as_deref();
            let selected = key.is_some() && key == self.selected_key.as_deref();
            let hovered = key.is_some() && key == self.hovered_key.as_deref() && row.enabled;
            let fading_hover = self.hovered_key.is_none()
                && key.is_some()
                && key == self.last_hovered_key.as_deref()
                && row.enabled;
            let hover_t = if hovered || fading_hover {
                self.hover_motion.hover()
            } else {
                0.0
            };
            let fill = if selected {
                Some(self.style.selected_background)
            } else if hover_t > 0.0 {
                Some(super::super::visual::lerp_color(
                    Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                    self.style.hover_background,
                    hover_t,
                ))
            } else {
                None
            };
            if let Some(fill) = fill {
                renderer.draw_rounded_rect(
                    row.bounds,
                    self.style.item_corner_radii,
                    Some(fill),
                    None,
                );
            }

            let text_color = if row.kind == RowKind::Group {
                self.style.group_text_color
            } else if !row.enabled {
                self.style.disabled_text_color
            } else if row.danger {
                if hover_t > 0.0 {
                    super::super::visual::lerp_color(
                        self.style.danger_text_color,
                        self.style.danger_hover_color,
                        hover_t,
                    )
                } else {
                    self.style.danger_text_color
                }
            } else if selected {
                self.style.selected_text_color
            } else if hover_t > 0.0 {
                super::super::visual::lerp_color(
                    self.style.text_color,
                    self.style.hover_text_color,
                    hover_t,
                )
            } else {
                self.style.text_color
            };

            let mut text_x = row.bounds.min.x
                + self.style.item_padding.x
                + row.depth as f32 * self.style.inline_indent;
            if let Some(icon) = &row.icon_ref {
                renderer.draw_icon(icon, menu_icon_bounds(row, &self.style), text_color);
                text_x += MENU_ICON_SIZE + self.style.icon_gap;
            } else if let Some(icon) = &row.icon {
                renderer.draw_text(
                    Vec2::new(text_x, text_origin_y(row.bounds, self.style.font_size)),
                    icon,
                    text_color,
                    self.style.font_size,
                    None,
                );
                text_x += estimate_text_size(icon, self.style.font_size).x + self.style.icon_gap;
            }
            renderer.draw_text(
                Vec2::new(text_x, text_origin_y(row.bounds, self.style.font_size)),
                &row.label,
                text_color,
                self.style.font_size,
                None,
            );

            if let Some(extra) = &row.extra {
                let width = estimate_text_size(extra, self.style.extra_font_size).x;
                renderer.draw_text(
                    Vec2::new(
                        row.bounds.max.x - self.style.item_padding.x - width,
                        text_origin_y(row.bounds, self.style.extra_font_size),
                    ),
                    extra,
                    self.style.extra_text_color,
                    self.style.extra_font_size,
                    None,
                );
            }

            if row.kind == RowKind::SubMenu && self.mode != MenuMode::Horizontal {
                draw_chevron(renderer, row.bounds, row.open, &self.style);
            }
            if selected {
                draw_active_bar(renderer, row.bounds, self.mode, &self.style);
            }
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        if let Some(popup) = &mut self.horizontal_popup {
            popup.mark_clean();
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = MenuStyle::from_theme(theme);
            self.sync_horizontal_popup();
            self.dirty = true;
            self.layout_dirty = true;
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
            focus_policy: crate::widgets::widget::FocusPolicy::Strong,
            activation_focus_policy: self.activation_focus_policy,
            needs_frame: self.hover_motion.is_active()
                || self
                    .horizontal_popup
                    .as_ref()
                    .is_some_and(|popup| popup.hover_motion.is_active()),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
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

impl crate::widgets::widget::OverlayWidget for Menu {
    fn captures_overlay_keyboard(&self) -> bool {
        self.activation_focus_policy == crate::ActivationFocusPolicy::Preserve
            && self.horizontal_popup.is_some()
    }

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let popup = self.horizontal_popup.as_ref()?;
        Some(OverlayDescriptor::popup(
            OverlayKind::CustomPopup,
            Rect::from_min_max(
                Vec2::new(
                    self.bounds.min.x.min(popup.bounds().min.x),
                    self.bounds.min.y.min(popup.bounds().min.y),
                ),
                Vec2::new(
                    self.bounds.max.x.max(popup.bounds().max.x),
                    self.bounds.max.y.max(popup.bounds().max.y),
                ),
            ),
        ))
    }

    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        let owner = self.close_horizontal_popup()?;
        Some(
            WidgetUpdate {
                layout_requested: true,
                ..WidgetUpdate::default()
            }
            .with_action(
                UiAction::new(self.id, UiActionKind::Collapsed)
                    .with_value(UiActionValue::Text(owner)),
            ),
        )
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        if self.available_bounds != viewport {
            self.available_bounds = viewport;
            self.sync_horizontal_popup();
        }
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        if let Some(popup) = &self.horizontal_popup {
            renderer.render_widget(popup.as_ref());
        }
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Menu {
    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        let mut rows = self.semantic_rows(self.id);
        if let (Some(key), Some(popup)) = (&self.horizontal_popup_owner, &self.horizontal_popup)
            && let Some(header) = rows
                .iter_mut()
                .find(|node| node.id == crate::virtual_semantics_id(self.id, key))
        {
            header.children.extend(popup.semantic_rows(self.id));
        }
        rows
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        let popup_row =
            self.horizontal_popup
                .as_ref()
                .and_then(|popup| {
                    popup.rows.iter().find(|row| {
                        row.enabled
                            && row.key.as_deref().is_some_and(|key| {
                                crate::virtual_semantics_id(self.id, key) == target
                            })
                    })
                })
                .cloned();
        if let Some(row) = popup_row {
            let key = row.key?;
            if *action == crate::SemanticsAction::Focus {
                self.horizontal_popup.as_mut()?.hovered_key = Some(key);
                self.dirty = true;
                return Some(WidgetUpdate::default());
            }
            let activate = *action == crate::SemanticsAction::Activate
                || row.kind == RowKind::SubMenu
                    && matches!(
                        action,
                        crate::SemanticsAction::Expand | crate::SemanticsAction::Collapse
                    )
                    && row.open != (*action == crate::SemanticsAction::Expand);
            if activate {
                let mut event = MenuEvent::default();
                self.horizontal_popup
                    .as_mut()?
                    .activate_key(&key, &mut event);
                if let Some((key, open)) = &event.open_changed
                    && let Some(submenu) = find_submenu_mut(&mut self.entries, key)
                {
                    submenu.open = *open;
                }
                if let Some(clicked) = event.clicked.clone() {
                    if self.selectable && self.selected_key.as_deref() != Some(&clicked) {
                        self.selected_key = Some(clicked.clone());
                        event.selected = Some(clicked);
                        event.selection_changed = true;
                    }
                    self.close_horizontal_popup();
                }
                let mut output = self.event_update(event);
                output.layout_requested = true;
                return Some(output);
            }
            return None;
        }
        let row = self
            .rows
            .iter()
            .find(|row| {
                row.enabled
                    && row
                        .key
                        .as_deref()
                        .is_some_and(|key| crate::virtual_semantics_id(self.id, key) == target)
            })?
            .clone();
        let key = row.key?;
        let mut event = MenuEvent::default();
        match action {
            crate::SemanticsAction::Focus => {
                self.hovered_key = Some(key);
                self.dirty = true;
            }
            crate::SemanticsAction::Activate => self.activate_key(&key, &mut event),
            crate::SemanticsAction::Expand | crate::SemanticsAction::Collapse
                if row.kind == RowKind::SubMenu =>
            {
                if row.open != (*action == crate::SemanticsAction::Expand) {
                    self.activate_key(&key, &mut event);
                }
            }
            _ => return None,
        }
        Some(self.event_update(event))
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Menu,
            value: self.selected_key().map(str::to_owned),
            ..WidgetSemantics::default()
        }
    }
}

impl crate::widgets::widget::WidgetSurface for Menu {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_metrics();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for row in &self.rows {
            if let Some(icon) = &row.icon_ref {
                collector.request(icon, menu_icon_bounds(row, &self.style));
            }
        }
        // 水平弹层在普通子树之外绘制，
        // Scene 为活动浮层所有者提供视口裁剪。
        if let Some(popup) = &self.horizontal_popup {
            popup.collect_icon_requests(collector);
        }
    }
}
