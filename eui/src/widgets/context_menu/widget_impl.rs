//! ContextMenu Widget / OverlayWidget / BoundedSemanticsWidget / WidgetSurface 实现。

use super::*;

impl Widget for ContextMenu {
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

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.visible {
            return;
        }
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            let update = self.update_frame(*delta_seconds, ctx.motion_theme());
            ctx.apply_widget_update(update);
            return;
        }
        if !ctx.is_window_focused() {
            self.set_visible(false);
            ctx.emit_action(UiActionKind::Dismissed);
            ctx.request_layout();
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => {
                if pointer.button != PointerButton::Primary {
                    return;
                }
                match pointer.kind {
                    PointerEventKind::Down => {
                        self.pointer_armed = self.contains_visible_panel(pointer.position);
                        if self.pointer_armed {
                            ctx.capture_pointer();
                        } else if self
                            .trigger_bounds
                            .is_some_and(|b| rect_contains(b, pointer.position))
                        {
                            self.set_visible(false);
                            self.trigger_dismissed = true;
                            ctx.request_layout();
                            ctx.request_paint();
                            return;
                        }
                    }
                    PointerEventKind::Up => {
                        ctx.release_pointer();
                        if !std::mem::take(&mut self.pointer_armed) {
                            return;
                        }
                    }
                    PointerEventKind::Cancel | PointerEventKind::Leave => {
                        self.cancel_pending();
                        self.pointer_armed = false;
                        ctx.release_pointer();
                    }
                    _ => {}
                }
            }
            UiEventKind::Wheel(wheel) => {
                self.scroll_at(wheel.position, wheel.delta.y);
                if self.layout_dirty {
                    ctx.request_layout();
                }
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
            UiEventKind::Key(key) if !matches!(key.key, UiKey::Escape) => {
                if key.modifiers != crate::UiModifiers::default()
                    || !(ctx.is_focused()
                        || ctx.owns_overlay_keyboard()
                        || ctx.is_semantic_activation())
                {
                    return;
                }
                if matches!(key.key, UiKey::Enter | UiKey::Space) && key.repeat_count > 1 {
                    return;
                }
            }
            _ => {}
        }
        if let Some(interaction) = EventState::from_event(
            event,
            ctx.is_focused() || ctx.owns_overlay_keyboard(),
            ctx.is_focus_visible(),
        ) {
            let response = self.update_interaction(interaction);
            if response.selected.is_some() {
                self.last_selected = response.selected;
            }
            let update = self.event_update(response);
            ctx.apply_widget_update(update);
            if self.layout_dirty {
                ctx.request_layout();
            } else if self.dirty {
                ctx.request_paint();
            }
        }
        if matches!(&event.kind,UiEventKind::Key(k) if matches!(k.key,UiKey::Enter|UiKey::Space|UiKey::ArrowLeft|UiKey::ArrowRight|UiKey::ArrowUp|UiKey::ArrowDown|UiKey::Home|UiKey::End))
        {
            ctx.stop_propagation();
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.preferred_size_for(self.viewport.map(|v| v.width()))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if self.style_mut_pending {
            self.style_mut_pending = false;
            if self.style.validate().is_err() {
                self.set_visible(false);
                return;
            }
            self.apply_resolved_style(self.style);
        }
        if let Err(error) = validate_items(&self.items) {
            self.last_items_error = Some(error);
            self.set_visible(false);
            self.item_bounds.clear();
            return;
        }
        let preferred = self.preferred_size_for(Some(extent(max_size.x)));
        let size = Vec2::new(
            extent(preferred.x).min(extent(max_size.x)),
            extent(preferred.y).min(extent(max_size.y)),
        );
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.scroll_offset = self.scroll_offset.clamp(0., self.max_scroll());
        self.recompute_item_bounds();
        self.ensure_highlight_visible();
        self.place_submenu();
    }

    fn bounds(&self) -> Rect {
        self.visible_bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }
        let stroke = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));
        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            self.style.corner_radius,
            Some(self.style.background),
            stroke,
            self.style.shadow,
        );
        let ranges = column_ranges(&self.items);
        let grouped = ranges.len() > 1;
        let horizontal = self.is_horizontal_columns_for(&ranges, Some(self.bounds.width() + 0.5));
        let viewport = self.content_viewport();
        let divider_color = self
            .style
            .border_color
            .unwrap_or(self.style.disabled_text_color);
        renderer.push_clip(viewport);
        for (col_idx, range) in ranges.iter().enumerate() {
            let (check, icon, shortcut, arrow) = if horizontal {
                self.columns_for(&self.items[range.clone()])
            } else {
                self.columns_for(&self.items)
            };
            if horizontal
                && col_idx > 0
                && let Some(first_rect) = self.item_bounds.get(range.start)
            {
                let sep_x = first_rect.min.x - COLUMN_GAP * 0.5;
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(sep_x, viewport.min.y + 4.0),
                        Vec2::new(
                            sep_x + 1.0,
                            (viewport.max.y - 4.0).max(viewport.min.y + 4.0),
                        ),
                    ),
                    Some(divider_color),
                    None,
                );
            }
            for index in range.clone() {
                let item = &self.items[index];
                self.render_item(
                    renderer,
                    index,
                    item,
                    (check, icon, shortcut, arrow),
                    (grouped, divider_color, viewport),
                );
            }
            if !horizontal
                && range.end < self.items.len()
                && let Some(rect) = self.item_bounds.get(range.end).copied()
                && intersect(rect, viewport).is_some()
            {
                let y = (rect.min.y + rect.max.y) * 0.5;
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(rect.min.x + self.style.item_padding.x, y),
                        Vec2::new(
                            (rect.max.x - self.style.item_padding.x)
                                .max(rect.min.x + self.style.item_padding.x),
                            y + 1.,
                        ),
                    ),
                    Some(divider_color),
                    None,
                );
            }
        }
        renderer.pop_clip();
        if let Some((_, child)) = &self.submenu {
            child.render(renderer);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        if let Some((_, child)) = &mut self.submenu {
            child.mark_clean();
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(ContextMenuStyle::from_theme(theme));
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            focus_policy: if self.visible {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            activation_focus_policy: if self.capture_keyboard {
                crate::ActivationFocusPolicy::Preserve
            } else {
                crate::ActivationFocusPolicy::Default
            },
            visibility: {
                if self.visible {
                    super::super::widget::WidgetVisibility::Visible
                } else {
                    super::super::widget::WidgetVisibility::Collapsed
                }
            },
            needs_frame: {
                self.visible
                    && (self.hover_pending.is_some()
                        || self.grace_pending.is_some()
                        || self
                            .submenu
                            .as_ref()
                            .is_some_and(|(_, child)| child.needs_frame()))
            },
            layout_participation: {
                if self.global_overlay {
                    crate::LayoutParticipation::Overlay
                } else {
                    crate::LayoutParticipation::Flow
                }
            },
            hit_test_visible: self.is_visible(),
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
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for ContextMenu {
    fn prepare_overlay(&mut self, viewport: Rect) {
        if !self.fit_to_viewport(viewport) {
            self.set_visible(false);
            return;
        }
        self.place_submenu();
        if let Some((_, child)) = &mut self.submenu {
            child.prepare_overlay(viewport);
            self.dirty |= child.dirty;
            self.layout_dirty |= child.layout_dirty;
        }
    }

    fn overlay_escapes_parent_clip(&self) -> bool {
        true
    }

    fn captures_overlay_keyboard(&self) -> bool {
        self.visible && self.capture_keyboard
    }

    fn overlay_descriptor(&self) -> Option<super::super::overlay::OverlayDescriptor> {
        self.visible.then_some(super::super::overlay::OverlayDescriptor {
            kind: super::super::overlay::OverlayKind::ContextMenu,
            bounds: self.visible_bounds(),
            pointer_policy: super::super::overlay::OverlayPointerPolicy::BlockAll,
            dismiss_policy: super::super::overlay::OverlayDismissPolicy::POPUP,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }

    fn overlay_trigger_bounds(&self) -> Option<Rect> {
        self.trigger_bounds
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if !self.visible {
            return None;
        }
        self.set_visible(false);
        Some(WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Dismissed)))
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for ContextMenu {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Menu)
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        if !self.visible {
            return Vec::new();
        }
        self.items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                Some(crate::SemanticsNode {
                    id: crate::virtual_semantics_id(
                        self.id,
                        &format!("{}:{}", self.semantic_epoch, item.id),
                    ),
                    owner: self.id,
                    bounds: intersect(self.item_bounds(index)?, self.content_viewport())?,
                    enabled: item.enabled,
                    focused: item.is_actionable() && self.highlighted == Some(index),
                    clips_children: false,
                    semantics: WidgetSemantics {
                        role: match item.kind {
                            MenuItemKind::Checkbox { .. } => SemanticsRole::CheckBox,
                            MenuItemKind::Radio { .. } => SemanticsRole::RadioButton,
                            MenuItemKind::Separator => SemanticsRole::Separator,
                            MenuItemKind::GroupHeading => SemanticsRole::Text,
                            _ => SemanticsRole::MenuItem,
                        },
                        checked: item.checked().map(|checked| {
                            if checked {
                                super::super::CheckedState::True
                            } else {
                                super::super::CheckedState::False
                            }
                        }),
                        description: match &item.kind {
                            MenuItemKind::Radio { group, .. } => {
                                Some(format!("radio group: {group}"))
                            }
                            _ => item.shortcut.clone(),
                        },
                        label: Some(item.label.clone()),
                        selected: item
                            .is_actionable()
                            .then_some(self.highlighted == Some(index)),
                        expanded: (!item.children.is_empty()).then_some(
                            self.submenu
                                .as_ref()
                                .is_some_and(|(open, _)| *open == index),
                        ),
                        actions: if item.is_actionable() {
                            vec![
                                crate::SemanticsActionKind::Focus,
                                crate::SemanticsActionKind::Activate,
                            ]
                        } else {
                            Vec::new()
                        },
                        ..Default::default()
                    },
                    children: self
                        .submenu
                        .as_ref()
                        .filter(|(open, _)| *open == index)
                        .map_or_else(Vec::new, |(_, child)| child.semantics_children()),
                })
            })
            .collect()
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.visible || validate_items(&self.items).is_err() {
            return None;
        }
        if !matches!(
            action,
            crate::SemanticsAction::Focus | crate::SemanticsAction::Activate
        ) {
            return None;
        }
        self.hover_pending = None;
        self.grace_pending = None;
        self.last_pointer = None;
        if let Some((_, child)) = &mut self.submenu
            && let Some(update) = child.perform_semantics_action(target, action)
        {
            self.dirty |= child.dirty;
            self.layout_dirty |= child.layout_dirty;
            return Some(update);
        }
        let index = self.items.iter().position(|item| {
            item.is_actionable()
                && crate::virtual_semantics_id(
                    self.id,
                    &format!("{}:{}", self.semantic_epoch, item.id),
                ) == target
        })?;
        self.highlighted = Some(index);
        self.ensure_highlight_visible();
        if self
            .submenu
            .as_ref()
            .is_some_and(|(open, _)| *open != index)
        {
            self.submenu = None;
            self.layout_dirty = true;
        }
        self.dirty = true;
        let activate = *action == crate::SemanticsAction::Activate;
        let leaf = self.items[index].children.is_empty();
        if activate && !leaf {
            self.open_submenu(index, true);
        }
        let mut output = self.event_update(ContextMenuEvent {
            highlighted: Some(self.items[index].id),
            selected: (activate && leaf).then_some(self.items[index].id),
            ..Default::default()
        });
        output.focus_requested = true;
        Some(output)
    }
}

impl crate::widgets::widget::WidgetSurface for ContextMenu {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if !self.visible {
            return;
        }
        let viewport = self.content_viewport();
        let ranges = column_ranges(&self.items);
        let horizontal = self.is_horizontal_columns_for(&ranges, Some(self.bounds.width() + 0.5));
        for range in &ranges {
            let check_column = if horizontal {
                self.columns_for(&self.items[range.clone()]).0
            } else {
                self.columns_for(&self.items).0
            };
            for index in range.clone() {
                let item = &self.items[index];
                if let (Some(icon), Some(rect)) = (&item.icon, self.item_bounds.get(index))
                    && intersect(*rect, viewport).is_some()
                {
                    collector.request(
                        icon,
                        menu_icon_bounds(*rect, self.style.item_padding.x + check_column),
                    );
                }
            }
        }
        if let Some((_, child)) = &self.submenu {
            child.collect_icon_requests(collector);
        }
    }
}

pub(super) fn menu_icon_bounds(row: Rect, padding: f32) -> Rect {
    let origin = Vec2::new(row.min.x + padding, row.min.y + (row.height() - 16.0) * 0.5);
    Rect::from_min_max(origin, origin + Vec2::splat(16.0))
}

