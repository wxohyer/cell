use eui::{
    EventContext, EventState, IconRequestCollector, OverlayDescriptor, OverlayDismissPolicy,
    OverlayDismissReason, OverlayKind, OverlayPointerPolicy, PointerButton, PointerEventKind,
    Renderer, SemanticsRole, StrokeStyle, UiAction, UiActionKind, UiEvent, UiEventKind,
    UiEventPhase, Widget, WidgetId, WidgetInvalidation, WidgetSemantics, WidgetUpdate,
};
use math::{CornerRadii, Rect, Vec2};

use super::*;

impl Widget for ActivityBar {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            self.style.width,
            self.items.len() as f32 * self.style.item_height,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.width.min(max_size.x).max(0.0),
            max_size.y.max(0.0),
        );
        let next = Rect::from_min_max(origin, origin + size);
        if self.bounds != next {
            self.bounds = next;
            self.layout_dirty = true;
            self.dirty = true;
        }
        if self.layout_dirty {
            self.recompute_item_geometry();
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
        {
            if pointer.button == PointerButton::Secondary {
                if pointer.kind == PointerEventKind::Up
                    && let Some(index) = self.item_at(pointer.position)
                {
                    let key = self.items[index].key.clone();
                    self.open_context_menu(&key);
                    ctx.request_paint();
                }
                return;
            }
            if pointer.button == PointerButton::Primary {
                let was_dragging = self.drag.is_some();
                if pointer.kind == PointerEventKind::Down {
                    self.update_activity_drag(pointer.kind, pointer.position);
                } else if self.drag_candidate.is_some() || self.drag.is_some() {
                    let moved = self.update_activity_drag(pointer.kind, pointer.position);
                    let completed_drag = moved.is_some();
                    if let Some(action) = moved {
                        ctx.emit_action_value(action.kind, action.value);
                        ctx.request_layout();
                    } else {
                        ctx.request_paint();
                    }
                    match pointer.kind {
                        PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                        PointerEventKind::Move if self.drag.is_some() => ctx.capture_pointer(),
                        PointerEventKind::Enter
                        | PointerEventKind::Leave
                        | PointerEventKind::Move
                        | PointerEventKind::Down => {}
                    }
                    if completed_drag
                        || was_dragging
                        || self.drag.is_some()
                        || matches!(
                            pointer.kind,
                            PointerEventKind::Move | PointerEventKind::Cancel
                        )
                    {
                        ctx.stop_propagation();
                        return;
                    }
                }
            }
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state(interaction);
            ctx.apply_widget_update(update);
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        for (index, bounds) in self.item_bounds.iter().enumerate() {
            let Some(bounds) = *bounds else {
                continue;
            };
            let active = self.active_key.as_deref() == Some(self.items[index].key.as_str());
            let pressed = self.pressed == Some(index);
            let hovered = self.hovered == Some(index);
            if self.inset_highlights {
                let tint = if pressed {
                    0.26
                } else if hovered {
                    0.19
                } else {
                    0.13
                };
                let fill = if active || pressed {
                    Some(eui::ThemePalette::blend(
                        self.style.background,
                        self.style.indicator,
                        tint,
                    ))
                } else {
                    hovered.then_some(self.style.hover_background)
                };
                if fill.is_some() {
                    let inset = Vec2::splat(6.0_f32.min(bounds.width().min(bounds.height()) * 0.2));
                    renderer.draw_rounded_rect(
                        Rect::from_min_max(bounds.min + inset, bounds.max - inset),
                        CornerRadii::same(8.0),
                        fill,
                        None,
                    );
                }
            } else if pressed {
                renderer.draw_rect(bounds, Some(self.style.pressed_background), None);
            } else if hovered {
                renderer.draw_rect(bounds, Some(self.style.hover_background), None);
            }
            if active {
                let inset = if self.inset_highlights {
                    bounds.height() * 0.25
                } else {
                    0.
                };
                renderer.draw_rect(
                    Rect::from_min_max(
                        bounds.min + Vec2::new(0., inset),
                        Vec2::new(
                            bounds.min.x + self.style.indicator_width,
                            bounds.max.y - inset,
                        ),
                    ),
                    Some(self.style.indicator),
                    None,
                );
            }
            if self.focus_visible && self.focused == Some(index) {
                renderer.draw_rect(
                    Rect::from_min_max(
                        bounds.min + Vec2::splat(2.0),
                        bounds.max - Vec2::splat(2.0),
                    ),
                    None,
                    Some(StrokeStyle::new(self.style.focus, 1.0)),
                );
            }
            let color = if !self.items[index].enabled {
                self.style.disabled_foreground
            } else if active || self.hovered == Some(index) {
                self.style.active_foreground
            } else {
                self.style.inactive_foreground
            };
            self.render_icon(renderer, index, bounds, color);
            self.render_badge(renderer, index, bounds);
        }
        if let Some(bounds) = self.overflow_bounds {
            if self.overflow_pressed {
                renderer.draw_rect(bounds, Some(self.style.pressed_background), None);
            }
            renderer.draw_text(
                bounds.min + Vec2::new(13.0, 10.0),
                "…",
                self.style.inactive_foreground,
                24.0,
                None,
            );
        }
        if let Some(target) = self.drop_target {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(self.bounds.min.x + 5.0, target.marker_y - 1.0),
                    Vec2::new(self.bounds.max.x - 5.0, target.marker_y + 1.0),
                ),
                Some(self.style.focus),
                None,
            );
        }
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

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        if self.theme_managed {
            self.inset_highlights = theme.mode == eui::ThemeMode::Dark;
            let mut style = ActivityBarStyle::from_theme(theme);
            self.style_patch.apply_to(&mut style);
            self.apply_resolved_style(style);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            focus_policy: if true { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for ActivityBar {

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        if let Some(bounds) = self.drag_ghost_bounds() {
            return Some(OverlayDescriptor {
                kind: OverlayKind::DragPreview,
                bounds,
                pointer_policy: OverlayPointerPolicy::PassThrough,
                dismiss_policy: OverlayDismissPolicy::MANUAL,
                focus_scope: false,
                portal: false,
                creates_stacking_context: false,
            });
        }
        if self.popup.is_some() {
            return Some(OverlayDescriptor {
                kind: OverlayKind::ContextMenu,
                bounds: self.popup_bounds,
                pointer_policy: OverlayPointerPolicy::BlockAll,
                dismiss_policy: OverlayDismissPolicy::POPUP,
                focus_scope: false,
                portal: true,
                creates_stacking_context: false,
            });
        }
        self.tooltip_bounds().map(|bounds| OverlayDescriptor {
            kind: OverlayKind::CustomTransient,
            bounds,
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }

    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        self.popup.take()?;
        self.hovered_popup_row = None;
        self.dirty = true;
        Some(WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Dismissed)))
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        if self.viewport != viewport {
            self.viewport = viewport;
            self.recompute_popup_geometry();
            self.dirty = true;
        }
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        if let (Some(drag), Some(ghost)) = (&self.drag, self.drag_ghost_bounds()) {
            renderer.draw_rounded_rect(
                ghost,
                CornerRadii::same(5.0),
                Some(self.style.popup_background),
                Some(StrokeStyle::new(self.style.focus, 1.0)),
            );
            let icon_slot = Rect::from_min_max(
                ghost.min + Vec2::new(4.0, 3.0),
                ghost.min + Vec2::new(34.0, 33.0),
            );
            self.render_icon(
                renderer,
                drag.index,
                icon_slot,
                self.style.active_foreground,
            );
            renderer.draw_text(
                ghost.min + Vec2::new(38.0, 11.0),
                &drag.label,
                self.style.popup_text,
                11.0,
                Some((ghost.width() - 46.0).max(0.0)),
            );
            return;
        }
        if self.popup.is_some() {
            renderer.draw_rounded_rect(
                self.popup_bounds,
                CornerRadii::same(5.0),
                Some(self.style.popup_background),
                Some(StrokeStyle::new(self.style.popup_border, 1.0)),
            );
            for (index, (bounds, label)) in
                self.popup_rows.iter().zip(self.popup_labels()).enumerate()
            {
                if self.hovered_popup_row == Some(index) {
                    renderer.draw_rounded_rect(
                        *bounds,
                        CornerRadii::same(3.0),
                        Some(self.style.popup_hover),
                        None,
                    );
                }
                renderer.draw_text(
                    bounds.min + Vec2::new(8.0, 8.0),
                    &label,
                    self.style.popup_text,
                    12.0,
                    Some((bounds.width() - 16.0).max(0.0)),
                );
            }
            return;
        }
        let Some(bounds) = self.tooltip_bounds() else {
            return;
        };
        let Some(index) = self.hovered else {
            return;
        };
        let item = &self.items[index];
        renderer.draw_rounded_rect(
            bounds,
            CornerRadii::same(4.0),
            Some(self.style.popup_background),
            Some(StrokeStyle::new(self.style.popup_border, 1.0)),
        );
        let label = item
            .keybinding
            .as_deref()
            .map(|keybinding| format!("{} ({keybinding})", item.label))
            .unwrap_or_else(|| item.label.clone());
        renderer.draw_text(
            bounds.min + Vec2::new(10.0, 8.0),
            &label,
            self.style.popup_text,
            12.0,
            Some((bounds.width() - 20.0).max(0.0)),
        );
    }
}

impl eui::BoundedSemanticsWidget for ActivityBar {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::TabList,
            label: Some("Activity Bar".to_owned()),
            value: self.active_key.clone(),
            expanded: Some(self.sidebar_visible),
            ..WidgetSemantics::default()
        }
    }
}

impl eui::WidgetSurface for ActivityBar {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for (item, bounds) in self.items.iter().zip(&self.item_bounds) {
            if let Some(bounds) = bounds {
                item.icon
                    .collect_icon_request(collector, *bounds, self.style.icon_size);
            }
        }
        if let (Some(drag), Some(ghost)) = (&self.drag, self.drag_ghost_bounds()) {
            let slot = Rect::from_min_max(
                ghost.min + Vec2::new(4.0, 3.0),
                ghost.min + Vec2::new(34.0, 33.0),
            );
            self.items[drag.index]
                .icon
                .collect_icon_request(collector, slot, self.style.icon_size);
        }
    }
}

