//! 蓝图画布 `View` 的 `Widget` 事件响应、布局与渲染协议实现。

use super::*;

mod input;
mod paint;
mod pointer;
mod press;
mod release;

impl Widget for View {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.sync_debug_motion(theme.motion);
        let colors = crate::blueprint_theme::CanvasColors::from_theme(theme);
        if self.colors() != colors {
            self.dirty = true;
            self.render_caches.canvas_cache.get_mut().key = None;
            self.render_caches.pan_gpu.get_mut().invalidate();
            self.render_caches.cache_presented.set(false);
            self.render_caches.gpu_presented.set(false);
        }
        self.theme = *theme;
        crate::blueprint_theme::theme_input(&mut self.inline_editor.field_input, theme);
        self.inline_editor.field_select.apply_theme(theme);
        self.inline_editor.field_checkbox.apply_theme(theme);
        self.inline_editor.event_once_menu.apply_theme(theme);
        self.node_search.apply_theme(theme);
        self.variable_access_menu.apply_theme(theme);
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(280., 400.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.organization_layout_pending()
            || (self.variable_access_menu.is_visible() && !self.variable_access_menu_valid())
        {
            return eui::WidgetInvalidation::Layout;
        }
        let dirty = self.dirty
            || self.painted.get() != self.state.borrow().epoch
            || (matches!(self.kind, Kind::Canvas) && {
                let state = self.state.borrow();
                self.painted_debug.get() != state.debug_surface.debug.epoch
                    || self.painted_pin_effects.get() != state.pin_effects.epoch
            })
            || (self.inline_editor.event_once_menu.is_visible() && !self.event_once_menu_valid());
        if !dirty {
            return eui::WidgetInvalidation::Clean;
        }
        if matches!(self.kind, Kind::Canvas) && self.inline_editor.field.is_none() {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Layout
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        // 只有 render 确认实际绘制的代际；清理较早 Web 帧不能丢失迟到作者回执。
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        self.paint_surface(r);
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.node_search.visible() {
            visitor(&self.node_search);
        }
        if matches!(self.kind, Kind::Canvas) {
            self.visit_organization_properties(visitor);
            self.org.organization_controls.visit(visitor);
            if self.variable_access_menu.is_visible() && self.variable_access_menu_valid() {
                visitor(&self.variable_access_menu);
            }
            if self.org.organization_menu.is_visible() && self.organization_menu_valid() {
                visitor(&self.org.organization_menu);
            }
        }
        if self.inline_editor.event_once_menu.is_visible() && self.event_once_menu_valid() {
            visitor(&self.inline_editor.event_once_menu);
        }
        if self.inline_editor.field.is_some() {
            if self
                .inline_editor
                .field
                .is_some_and(|field| self.field_uses_select(field))
            {
                visitor(&self.inline_editor.field_select);
            } else if self
                .inline_editor
                .field
                .is_some_and(|field| self.field_uses_checkbox(field))
            {
                visitor(&self.inline_editor.field_checkbox);
            } else {
                visitor(&self.inline_editor.field_input);
            }
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.node_search.visible() {
            visitor(&mut self.node_search);
        }
        if matches!(self.kind, Kind::Canvas) {
            self.visit_organization_properties_mut(visitor);
            self.org.organization_controls.visit_mut(visitor);
            if self.variable_access_menu.is_visible() && self.variable_access_menu_valid() {
                visitor(&mut self.variable_access_menu);
            }
            if self.org.organization_menu.is_visible() && self.organization_menu_valid() {
                visitor(&mut self.org.organization_menu);
            }
        }
        if self.inline_editor.event_once_menu.is_visible() && self.event_once_menu_valid() {
            visitor(&mut self.inline_editor.event_once_menu);
        }
        if self.inline_editor.field.is_some() {
            if self
                .inline_editor
                .field
                .is_some_and(|field| self.field_uses_select(field))
            {
                visitor(&mut self.inline_editor.field_select);
            } else if self
                .inline_editor
                .field
                .is_some_and(|field| self.field_uses_checkbox(field))
            {
                visitor(&mut self.inline_editor.field_checkbox);
            } else {
                visitor(&mut self.inline_editor.field_input);
            }
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        if let eui::UiEventKind::Frame { delta_seconds } = event.kind {
            let update = self.update_frame(delta_seconds, ctx.motion_theme());
            ctx.apply_widget_update(update);
            return;
        }
        self.route_input(ctx, event);
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: eui::FocusPolicy::Strong,
            escape_cancels_pointer_capture: self.interaction.marquee.is_some()
                || self.interaction.pin_effects_drag.is_some()
                || matches!(
                    self.interaction.gesture,
                    Some(Gesture::Node { .. } | Gesture::Wire { .. })
                )
                || self
                    .interaction
                    .deferred_drag
                    .as_ref()
                    .is_some_and(|drag| !drag.released),
            layout_support: eui::layout::LayoutSupport::Slot,
            needs_frame: {
                self.node_search.visible()
                    || (matches!(self.kind, Kind::Canvas)
                        && self.state.borrow().pin_effects.dissolve.active())
                    || self.interaction.released_fusion.is_some()
                    || !self.interaction.retracting_wires.is_empty()
                    || !self.interaction.debug_wire_pulses.is_empty()
                    || self.vfx.is_active()
                    || self.has_unseen_debug_transitions()
                    || self.hover.pin_hover.needs_frame()
                    || self.debug_flow_active()
                    || (matches!(self.kind, Kind::Canvas)
                        && self
                            .state
                            .borrow()
                            .viewport
                            .requested_zoom
                            .is_some_and(|request| request.geometry.widget == self.id))
            },
            ..eui::WidgetPolicy::DEFAULT
        }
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
