//! 蓝图画布 `View` 的 `BoundedSemanticsWidget` 与 `WidgetSurface` 协议实现。

use super::*;

impl eui::BoundedSemanticsWidget for View {
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: match self.kind {
                Kind::Hierarchy => eui::SemanticsRole::Tree,
                _ => eui::SemanticsRole::Group,
            },
            label: Some(
                match self.kind {
                    Kind::Canvas => "Blueprint 画布",
                    Kind::Hierarchy => "Blueprint Hierarchy",
                }
                .into(),
            ),
            description: self
                .state
                .borrow()
                .current_operation_error()
                .map(str::to_owned),
            read_only: {
                let s = self.state.borrow();
                s.read_only || s.busy || s.author.context.is_none()
            },
            ..Default::default()
        }
    }
}

impl eui::WidgetSurface for View {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.sync_graph_navigation();
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.sync_organization_controls();
        self.arrange_field();
        if self.inline_editor.event_once_menu.is_visible() && !self.event_once_menu_valid() {
            self.close_event_once_menu();
        }
        self.cancel_stale_variable_access_menu();
    }
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        if matches!(self.kind, Kind::Canvas)
            && let Some(d) = &self.state.borrow().author.document
            && d.nodes
                .iter()
                .any(|n| n.template == blueprint_editor::NodeTemplate::BeginPlay)
        {
            let (_, scale) = self.transform(d);
            let size = Vec2::splat(16. * scale);
            let min = self.bounds.min;
            collector.request(
                &cell_icons::builtin::editor::NODE,
                Rect::from_min_max(min, min + size),
            );
        }
        if let Some(point) = self.state.borrow().viewport.disconnect_cursor {
            collector.request(
                &cell_icons::builtin::editor::PIN_DISCONNECT,
                disconnect_icon_rect(point),
            );
        }
        for (icon, rect, _) in self.icons(&self.state.borrow()) {
            collector.request(&icon, rect);
        }
    }
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.node_search);
        if matches!(self.kind, Kind::Canvas) {
            self.visit_organization_properties(visitor);
            self.org.organization_controls.visit(visitor);
            visitor(&self.org.organization_menu);
            visitor(&self.variable_access_menu);
            visitor(&self.inline_editor.field_input);
            visitor(&self.inline_editor.field_select);
            visitor(&self.inline_editor.field_checkbox);
            visitor(&self.inline_editor.event_once_menu);
        }
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.node_search);
        if matches!(self.kind, Kind::Canvas) {
            self.visit_organization_properties_mut(visitor);
            self.org.organization_controls.visit_mut(visitor);
            visitor(&mut self.org.organization_menu);
            visitor(&mut self.variable_access_menu);
            visitor(&mut self.inline_editor.field_input);
            visitor(&mut self.inline_editor.field_select);
            visitor(&mut self.inline_editor.field_checkbox);
            visitor(&mut self.inline_editor.event_once_menu);
        }
    }
}
