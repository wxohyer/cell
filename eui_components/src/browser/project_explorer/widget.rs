use crate::project_drag::{self, DragUpdate};
use eui::{
    EventContext, EventState, IconRequestCollector, OverlayDescriptor, PointerButton,
    PointerEventKind, SemanticsRole, StrokeStyle, UiAction, UiActionKind, UiActionValue, UiEvent,
    UiEventKind, Widget, WidgetId, WidgetInvalidation, WidgetSemantics, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};

use super::helpers::{
    configure_scroll_style, configure_tree_style, drag_icon_bounds, drag_icon_glyph,
    item_icon_ref, rect_contains, rect_intersects,
};
use super::{ProjectExplorer, ProjectExplorerAction, ProjectExplorerState, ProjectExplorerStyle};

impl Widget for ProjectExplorer {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let rename_height = if self.rename_target.is_some() {
            30.0
        } else {
            0.0
        };
        Vec2::new(
            self.style.preferred_width,
            self.style.header_height + rename_height + self.tree().preferred_size().y,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        let button_size = 20.0;
        let y = origin.y + (self.style.header_height - button_size) * 0.5;
        let toolbar_start = self.bounds.max.x - button_size * 9.0 - 4.0;
        for (index, bounds) in self.toolbar_bounds.iter_mut().enumerate() {
            let x = toolbar_start + index as f32 * button_size;
            *bounds =
                Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + button_size, y + button_size));
        }
        let mut content_y = origin.y + self.style.header_height;
        if self.rename_target.is_some() {
            self.rename_input.layout(
                Vec2::new(origin.x + 8.0, content_y + 2.0),
                Vec2::new((max_size.x - 16.0).max(0.0), 26.0),
            );
            content_y += 30.0;
        }
        let tree_origin = Vec2::new(origin.x, content_y);
        self.tree_scroll.layout(
            tree_origin,
            Vec2::new(max_size.x, (self.bounds.max.y - content_y).max(0.0)),
        );
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }



    fn render(&self, renderer: &mut eui::Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        let header = Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                self.bounds.max.x,
                self.bounds.min.y + self.style.header_height,
            ),
        );
        renderer.draw_rect(header, Some(self.style.header_background), None);
        renderer.draw_text(
            header.min + Vec2::new(12.0, 11.0),
            &self.model.title,
            self.style.text,
            11.0,
            Some((header.width() - 190.0).max(0.0)),
        );
        for (index, (bounds, glyph)) in self
            .toolbar_bounds
            .iter()
            .copied()
            .zip(["F+", "A+", "R", "D", "X", "←", "→", "C", "↻"])
            .enumerate()
        {
            let enabled = self.toolbar_enabled(index);
            let background = if self.pressed_toolbar == Some(index) {
                Some(self.style.pressed)
            } else if self.hovered_toolbar == Some(index) {
                Some(self.style.hover)
            } else {
                None
            };
            renderer.draw_rounded_rect(
                bounds,
                CornerRadii::same(self.style.corner_radius),
                background,
                None,
            );
            renderer.draw_text(
                bounds.min + Vec2::new(6.0, 5.0),
                glyph,
                if enabled {
                    self.style.muted
                } else {
                    self.style.border
                },
                10.0,
                Some(bounds.width() - 4.0),
            );
        }
        if self.rename_target.is_some() {
            renderer.render_widget(&self.rename_input);
        }
        if let Some(message) = self.body_message() {
            renderer.draw_text(
                Vec2::new(
                    self.bounds.min.x + 14.0,
                    self.bounds.min.y
                        + self.style.header_height
                        + if self.rename_target.is_some() {
                            30.0
                        } else {
                            0.0
                        }
                        + 18.0,
                ),
                message,
                if self.model.state == ProjectExplorerState::Error {
                    self.style.accent
                } else {
                    self.style.muted
                },
                11.0,
                Some((self.bounds.width() - 28.0).max(0.0)),
            );
        } else {
            renderer.render_widget(&self.tree_scroll);
            if let Some(target) = self.drag_target.as_deref()
                && let Some(row) = self.tree().row_bounds_for_key(target)
            {
                let offset = self.tree_scroll.scroll_offset();
                let translated = Rect::from_min_max(row.min - offset, row.max - offset);
                let viewport = self.tree_scroll.viewport_rect();
                if rect_intersects(translated, viewport) {
                    let target_bounds = Rect::from_min_max(
                        Vec2::new(viewport.min.x, translated.min.y.max(viewport.min.y)),
                        Vec2::new(viewport.max.x, translated.max.y.min(viewport.max.y)),
                    );
                    let accent = self.style.accent;
                    renderer.draw_rounded_rect(
                        target_bounds,
                        CornerRadii::same(self.style.corner_radius),
                        Some(Color32::from_rgba_unmultiplied(
                            accent.r(),
                            accent.g(),
                            accent.b(),
                            38,
                        )),
                        Some(StrokeStyle::new(accent, 1.0)),
                    );
                }
            }
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == eui::UiEventPhase::Target
            && matches!(&event.kind, UiEventKind::Frame { .. })
        {
            if self.rename_target.is_some() {
                if self.rename_was_focused && !self.rename_input.is_focused() {
                    self.cancel_rename();
                    ctx.request_layout();
                } else {
                    self.rename_was_focused |= self.rename_input.is_focused();
                }
            }
            return;
        }
        if ctx.phase() == eui::UiEventPhase::Target
            && let Some(interaction) =
                EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let mut update = WidgetUpdate::default();
            if let Some(pointer) = interaction.pointer {
                let hovered = self
                    .toolbar_bounds
                    .iter()
                    .position(|bounds| rect_contains(*bounds, pointer.position));
                if self.hovered_toolbar != hovered {
                    self.hovered_toolbar = hovered;
                    self.dirty = true;
                }
                if pointer.pressed {
                    self.pressed_toolbar = hovered;
                    self.dirty = true;
                }
                if pointer.released {
                    let pressed = self.pressed_toolbar.take();
                    if pressed == hovered
                        && let Some(index) = pressed
                        && let Some(command) = self.activate_toolbar(index)
                    {
                        update.actions.push(
                            UiAction::new(self.id, UiActionKind::Activated)
                                .with_value(UiActionValue::Text(command.into())),
                        );
                        update.layout_requested |= index == 2 || index == 7;
                    }
                    self.dirty = true;
                }
            } else if self.hovered_toolbar.take().is_some() {
                self.dirty = true;
            }
            ctx.apply_widget_update(update);
        }
        if !project_drag::owns_event(ctx, self.id) {
            return;
        }
        let mut hit = None;
        let mut start_entries = None;
        if let UiEventKind::Pointer(pointer) = &event.kind {
            if pointer.button == PointerButton::Secondary
                && pointer.kind == PointerEventKind::Down
                && let Some(key) = self.tree_key_at_pointer(pointer.position)
            {
                self.open_context_menu(key, pointer.position);
                ctx.request_paint();
                return;
            }
            if pointer.kind == PointerEventKind::Down && ctx.target() == self.tree().id() {
                hit = self.tree_key_at_pointer(pointer.position);
            }
            if self.drag.should_start(pointer)
                && let Some(candidate) = self.drag.candidate.as_ref()
            {
                let key = candidate.key.clone();
                if !self.selected_keys().contains(&key) {
                    self.select_tree_key(&key);
                }
                start_entries = Some(self.selected_keys());
            }
        }
        let valid = self
            .drag
            .entries
            .iter()
            .all(|key| self.items.contains_key(key))
            && self
                .drag
                .candidate
                .as_ref()
                .is_none_or(|candidate| self.items.contains_key(&candidate.key));
        match self.drag.event(ctx, event, hit, start_entries, valid) {
            DragUpdate::Started | DragUpdate::Moved => {
                self.tree_mut().cancel_pointer_interaction();
                if let Some(candidate) = self.drag.candidate.as_ref() {
                    let position = candidate.position;
                    self.update_drag_targets(position);
                }
                self.dirty = true;
            }
            DragUpdate::Released { position, copy } => {
                self.update_drag_targets(position);
                let keys = std::mem::take(&mut self.drag.entries);
                let completed = if let Some(destination_key) = self.drag_target.take() {
                    Some((
                        ProjectExplorerAction::DropEntries {
                            keys,
                            destination_key,
                            copy,
                        },
                        UiActionKind::Moved,
                        "tree_drop",
                    ))
                } else {
                    self.external_drag_target.take().map(|target| {
                        (
                            ProjectExplorerAction::DropOnTarget {
                                keys,
                                target,
                                position,
                            },
                            UiActionKind::Custom,
                            "external_drop",
                        )
                    })
                };
                if let Some((action, kind, value)) = completed
                    && self.drag.queue(action)
                {
                    ctx.emit_action_value(kind, UiActionValue::Text(value.into()));
                }
                self.dirty = true;
            }
            DragUpdate::Cancelled => self.cancel_drag(),
            DragUpdate::None => {}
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
        self.layout_dirty = false;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.tree_scroll);
        visitor(&self.context_menu);
        if self.rename_target.is_some() {
            visitor(&self.rename_input);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.tree_scroll);
        visitor(&mut self.context_menu);
        if self.rename_target.is_some() {
            visitor(&mut self.rename_input);
        }
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        if self.theme_managed {
            let mut style = ProjectExplorerStyle::from_theme(theme);
            if let Some(value) = self.style_patch.preferred_width {
                style.preferred_width = value;
            }
            if let Some(value) = self.style_patch.header_height {
                style.header_height = value;
            }
            self.style = style;
            configure_tree_style(self.tree_mut(), theme);
            configure_scroll_style(&mut self.tree_scroll, theme);
            self.context_menu.apply_theme(theme);
            self.rename_input.apply_theme(theme);
            self.layout_dirty = true;
            self.dirty = true;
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
            focus_policy: eui::FocusPolicy::None,
            needs_frame: self.rename_target.is_some(),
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

impl eui::OverlayWidget for ProjectExplorer {

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.drag_preview_bounds()
            .map(project_drag::preview_descriptor)
    }

    fn render_overlay(&self, renderer: &mut eui::Renderer) {
        let (Some(candidate), Some(bounds)) = (&self.drag.candidate, self.drag_preview_bounds())
        else {
            return;
        };
        let Some(item) = self.items.get(&candidate.key) else {
            return;
        };
        let accent = self.style.accent;
        renderer.draw_rounded_rect(
            bounds,
            CornerRadii::same(4.0),
            Some(self.style.hover),
            Some(StrokeStyle::new(
                if self.drag_has_target() {
                    accent
                } else {
                    self.style.border
                },
                1.0,
            )),
        );
        let icon_color = if self.drag_has_target() {
            accent
        } else {
            self.style.muted
        };
        if let Some(icon) = item_icon_ref(&item.kind) {
            renderer.draw_icon(&icon, drag_icon_bounds(bounds), icon_color);
        } else {
            renderer.draw_text(
                bounds.min + Vec2::new(8.0, 7.0),
                drag_icon_glyph(&item.kind),
                icon_color,
                11.0,
                Some(22.0),
            );
        }
        let mut trailing_width = 8.0;
        if candidate.copy {
            let badge = Rect::from_min_max(
                Vec2::new(bounds.max.x - 18.0, bounds.min.y + 6.0),
                Vec2::new(bounds.max.x - 6.0, bounds.min.y + 18.0),
            );
            renderer.draw_rounded_rect(badge, CornerRadii::same(6.0), Some(accent), None);
            renderer.draw_text(
                badge.min + Vec2::new(2.5, 0.5),
                "+",
                self.style.background,
                10.0,
                Some(9.0),
            );
            trailing_width += 18.0;
        }
        if self.drag.entries.len() > 1 {
            let right = bounds.max.x - trailing_width;
            let badge = Rect::from_min_max(
                Vec2::new(right - 18.0, bounds.min.y + 6.0),
                Vec2::new(right, bounds.min.y + 18.0),
            );
            renderer.draw_rounded_rect(
                badge,
                CornerRadii::same(6.0),
                Some(self.style.pressed),
                None,
            );
            renderer.draw_text(
                badge.min + Vec2::new(3.0, 1.0),
                &self.drag.entries.len().to_string(),
                self.style.text,
                9.0,
                Some(13.0),
            );
            trailing_width += 24.0;
        }
        renderer.draw_text(
            bounds.min + Vec2::new(28.0, 8.0),
            &item.label,
            self.style.text,
            11.0,
            Some((bounds.width() - 32.0 - trailing_width).max(0.0)),
        );
    }
}

impl eui::BoundedSemanticsWidget for ProjectExplorer {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Project Explorer")
    }
}

impl eui::WidgetSurface for ProjectExplorer {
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
        if let (Some(candidate), Some(bounds)) = (&self.drag.candidate, self.drag_preview_bounds())
            && let Some(item) = self.items.get(&candidate.key)
            && let Some(icon) = item_icon_ref(&item.kind)
        {
            collector.request(&icon, drag_icon_bounds(bounds));
        }
    }
}

