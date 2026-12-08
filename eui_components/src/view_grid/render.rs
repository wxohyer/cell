use eui::OverlayWidget;
use super::WorkbenchViewGrid;
use eui::{
    IconRef, IconRequestCollector, OverlayDescriptor, OverlayDismissPolicy, OverlayKind,
    OverlayPointerPolicy, Renderer, StrokeStyle, TabId, TabPage,
};
use math::{CornerRadii, Rect, Vec2};

impl WorkbenchViewGrid {
    pub(super) fn view_title_for_tab(&self, group: &str, tab: TabId) -> Option<&str> {
        let index = self.group_index(group)?;
        self.model.groups[index]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == tab)
            .map(TabPage::title)
    }

    pub(super) fn view_icon_for_tab(&self, group: &str, tab: TabId) -> Option<&IconRef> {
        self.model.groups[self.group_index(group)?]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == tab)
            .and_then(TabPage::icon)
    }

    pub(super) fn collect_icon_requests_grid(&self, collector: &mut IconRequestCollector) {
        if let (Some(drag), Some(descriptor)) =
            (self.gesture.active_view_drag(), self.overlay_descriptor())
            && let Some(icon) = self.view_icon_for_tab(&drag.group, drag.tab)
        {
            collector.request(
                icon,
                Rect::from_min_max(
                    descriptor.bounds.min + Vec2::new(7.0, 7.0),
                    descriptor.bounds.min + Vec2::new(23.0, 23.0),
                ),
            );
        }
    }

    pub(super) fn render_grid(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.geometry.bounds, Some(self.style.background), None);
        for group in &self.model.groups {
            if group.bounds.width() > 0.0 && group.bounds.height() > 0.0 {
                renderer.render_widget(&group.tabs);
            }
        }
        let active_split = self
            .gesture
            .active_split_drag()
            .map(|drag| drag.split_id);
        for splitter in &self.geometry.splitters {
            let color = if active_split == Some(splitter.split_id) {
                self.style.splitter_active
            } else if self.hovered_splitter == Some(splitter.split_id) {
                self.style.splitter_hover
            } else {
                self.style.border
            };
            renderer.draw_rect(splitter.visual, Some(color), None);
        }
        if let Some(target) = &self.geometry.drop_target {
            renderer.draw_rect(
                target.bounds,
                Some(self.style.drop_background),
                Some(StrokeStyle::new(self.style.drop_border, 2.0)),
            );
        }
    }

    pub(super) fn overlay_descriptor_grid(&self) -> Option<OverlayDescriptor> {
        let drag = self.gesture.active_view_drag()?;
        let title = self
            .view_title_for_tab(&drag.group, drag.tab)
            .unwrap_or("View");
        let width = (title.chars().count() as f32 * 7.0 + 42.0).clamp(120.0, 280.0);
        Some(OverlayDescriptor {
            kind: OverlayKind::DragPreview,
            bounds: Rect::from_min_max(
                drag.position + Vec2::new(14.0, 14.0),
                drag.position + Vec2::new(14.0 + width, 44.0),
            ),
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        })
    }

    pub(super) fn render_overlay_grid(&self, renderer: &mut Renderer) {
        let (Some(drag), Some(descriptor)) =
            (self.gesture.active_view_drag(), self.overlay_descriptor())
        else {
            return;
        };
        let title = self
            .view_title_for_tab(&drag.group, drag.tab)
            .unwrap_or("View");
        let ghost = descriptor.bounds;
        renderer.draw_rounded_rect(
            ghost,
            CornerRadii::same(5.0),
            Some(self.style.tabs.active_tab_color),
            Some(StrokeStyle::new(self.style.drop_border, 1.0)),
        );
        if let Some(icon) = self.view_icon_for_tab(&drag.group, drag.tab) {
            renderer.draw_icon(
                icon,
                Rect::from_min_max(
                    ghost.min + Vec2::new(7.0, 7.0),
                    ghost.min + Vec2::new(23.0, 23.0),
                ),
                self.style.tabs.active_text_color,
            );
        } else {
            let icon = Rect::from_min_max(
                ghost.min + Vec2::new(9.0, 9.0),
                ghost.min + Vec2::new(20.0, 20.0),
            );
            renderer.draw_rect(
                icon,
                None,
                Some(StrokeStyle::new(self.style.tabs.active_text_color, 1.0)),
            );
        }
        renderer.draw_text(
            ghost.min + Vec2::new(27.0, 9.0),
            title,
            self.style.tabs.active_text_color,
            self.style.tabs.font_size,
            Some((ghost.width() - 34.0).max(0.0)),
        );
    }
}
