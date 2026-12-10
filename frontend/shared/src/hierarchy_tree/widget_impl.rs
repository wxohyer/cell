//! 层级树控件（Hierarchy）的 Drop、Widget 与 WidgetSurface trait 实现。

use super::*;

impl Drop for Hierarchy {
    fn drop(&mut self) {
        self.shared
            .borrow_mut()
            .views
            .retain(|(_, id, _, _)| *id != self.id);
    }
}
impl Widget for Hierarchy {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(250., 480.)
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(p, p + size));
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        if self.has_search_bar() {
            v(&self.search_input);
        }
        v(&self.scroll);
        v(&self.context_menu);
        v(&self.rename_input);
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        if self.has_search_bar() {
            v(&mut self.search_input);
        }
        v(&mut self.scroll);
        v(&mut self.context_menu);
        v(&mut self.rename_input);
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        let tree_style = TreeViewStyle::compact_from_theme(theme);
        if self.tree().style() != &tree_style {
            *self.tree_mut().style_mut() = tree_style;
        }
        *self.rename_input.style_mut() = rename_style(theme, &tree_style);
        *self.search_input.style_mut() = search_style(theme);
    }
    fn render(&self, r: &mut Renderer) {
        if self.has_search_bar() {
            r.render_widget(&self.search_input);
        }
        self.scroll.render(r);
        if let Some(target) = &self.target {
            r.push_clip(self.scroll.viewport_rect());
            let blue = Color32::from_rgb(76, 151, 240);
            match target.placement {
                HierarchyPlacement::Inside => r.draw_rect(
                    target.bounds,
                    Some(Color32::from_rgba_unmultiplied(76, 151, 240, 35)),
                    Some(eui::StrokeStyle::new(blue, 1.)),
                ),
                side => {
                    let y = if side == HierarchyPlacement::Before {
                        target.bounds.min.y
                    } else {
                        target.bounds.max.y
                    };
                    r.draw_polyline(
                        &[
                            Vec2::new(target.bounds.min.x, y),
                            Vec2::new(target.bounds.max.x, y),
                        ],
                        eui::StrokeStyle::new(blue, 2.),
                        false,
                    );
                }
            }
            r.pop_clip();
        }
        if self.rename_key.is_some() {
            r.push_clip(self.scroll.viewport_rect());
            r.render_widget(&self.rename_input);
            r.pop_clip();
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if matches!(&event.kind, eui::UiEventKind::Frame { .. }) {
            // ScrollView 的实际偏移可在本帧输入后改变，名称编辑器与搜索过滤需要随同更新。
            if self.sync_search_from_input() || self.rename_slot_changed() {
                ctx.request_layout();
                ctx.request_paint();
            }
            return;
        }
        if self.rename_focus_pending {
            self.rename_focus_pending = false;
            ctx.request_focus_for(self.rename_input.id());
        }
        if ctx.phase() == UiEventPhase::Capture
            && self.has_search_bar()
            && ctx.target() == self.search_input.id()
            && matches!(
                &event.kind,
                eui::UiEventKind::Key(eui::UiKeyEvent {
                    key: eui::UiKey::Escape,
                    ..
                })
            )
            && !self.search_query.is_empty()
        {
            self.search_input.set_text_silent("");
            self.apply_search_filter(String::new());
            ctx.request_layout();
            ctx.request_paint();
            ctx.stop_propagation();
            return;
        }
        if ctx.phase() == UiEventPhase::Capture
            && let Some(pointer) = editor_input::pointer(event)
            && pointer.phase == editor_input::PointerPhase::Begin
            && pointer.button == eui::PointerButton::Secondary
            && contains(self.scroll.viewport_rect(), pointer.position)
            && let Some(context) = self.context
        {
            let key = self
                .tree()
                .key_at(self.tree_point(pointer.position))
                .map(str::to_owned);
            if self.kind != HierarchyKind::Scene && key.is_none() {
                return;
            }
            if let Some(key) = &key {
                self.select_context_target(context, key);
            }
            self.context_menu_context = Some(context);
            self.context_keys = key
                .as_ref()
                .map_or_else(Vec::new, |_| self.tree().selected_keys());
            self.context_key = Some(key.unwrap_or_default());
            self.rebuild_context_menu(
                self.paste_targets
                    .contains(self.context_key.as_deref().unwrap()),
            );
            if !self.context_menu.open_at(pointer.position, self.bounds) {
                self.context_menu_context = None;
                self.context_keys.clear();
                self.context_key = None;
            }
            self.dirty = true;
            ctx.request_focus_for(self.tree().id());
            ctx.request_layout();
            ctx.request_paint();
        }
        if ctx.phase() == UiEventPhase::Bubble {
            if self.sync_search_from_input() {
                ctx.request_layout();
                ctx.request_paint();
            }
            return;
        }
        self.event_context = self.context;
        if let Some(pointer) = editor_input::pointer(event) {
            self.pointer(ctx, pointer);
        } else if (editor_input::is_key_event(event) && self.cancel_requested(event))
            || (editor_input::is_focus_out(event) && self.drag.as_ref().is_some_and(|d| d.active))
        {
            self.cancel();
            self.release_cancelled_drag(ctx);
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty || self.rename_slot_changed() {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for Hierarchy {
    fn arrange_in_slot(&mut self, r: Rect) {
        if self.bounds != r {
            self.cancel();
            self.bounds = r;
        }
        if self.has_search_bar() {
            let search_top = (r.min.y + 6.).min(r.max.y);
            let search_bottom = (r.min.y + 32.).min(r.max.y);
            let search_left = (r.min.x + 8.).min(r.max.x);
            let search_right = (r.max.x - 8.).max(search_left);
            self.search_input.arrange_in_slot(Rect::from_min_max(
                Vec2::new(search_left, search_top),
                Vec2::new(search_right, search_bottom),
            ));
            let scroll_top = (r.min.y + 36.).min(r.max.y);
            self.scroll
                .arrange_in_slot(Rect::from_min_max(Vec2::new(r.min.x, scroll_top), r.max));
        } else {
            self.scroll.arrange_in_slot(r);
        }
        self.layout_rename_input();
        self.layout_context_menu();
        self.dirty = true;
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
}
