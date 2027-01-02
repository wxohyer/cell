use super::WorkbenchViewGrid;
use super::layout::ViewDropVisual;
use eui::OverlayWidget;
use eui::{
    IconRef, IconRequestCollector, OverlayDescriptor, OverlayDismissPolicy, OverlayKind,
    OverlayPointerPolicy, Renderer, StrokeStyle, TabId, TabPage,
};
use math::{Color32, CornerRadii, Rect, Vec2};

const DRAG_GHOST_ICON_SIZE: f32 = 16.0;
const DRAG_GHOST_ICON_GAP: f32 = 6.0;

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

    fn drag_ghost_icon_rect(&self, ghost: Rect) -> Rect {
        let pad_x = self.style.tabs.tab_padding.x.max(8.0);
        let y0 = ghost.min.y + (ghost.height() - DRAG_GHOST_ICON_SIZE).max(0.0) * 0.5;
        Rect::from_min_max(
            Vec2::new(ghost.min.x + pad_x, y0),
            Vec2::new(
                ghost.min.x + pad_x + DRAG_GHOST_ICON_SIZE,
                y0 + DRAG_GHOST_ICON_SIZE,
            ),
        )
    }

    pub(super) fn collect_icon_requests_grid(&self, collector: &mut IconRequestCollector) {
        if let (Some(drag), Some(descriptor)) =
            (self.gesture.active_view_drag(), self.overlay_descriptor())
            && let Some(icon) = self.view_icon_for_tab(&drag.group, drag.tab)
        {
            collector.request(icon, self.drag_ghost_icon_rect(descriptor.bounds));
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
            match target.visual {
                ViewDropVisual::TabInsertion { x, y_min, y_max } => {
                    let accent = self.style.drop_border;
                    let halo = Color32::from_rgba_unmultiplied(
                        accent.r(),
                        accent.g(),
                        accent.b(),
                        46,
                    );
                    renderer.draw_rounded_rect_aa(
                        Rect::from_min_max(Vec2::new(x - 3.0, y_min), Vec2::new(x + 3.0, y_max)),
                        CornerRadii::same(2.0),
                        Some(halo),
                        None,
                    );
                    renderer.draw_rounded_rect_aa(
                        Rect::from_min_max(
                            Vec2::new(x - 1.0, y_min + 1.0),
                            Vec2::new(x + 1.0, (y_max - 1.0).max(y_min + 2.0)),
                        ),
                        CornerRadii::same(1.0),
                        Some(accent),
                        None,
                    );
                    // Crisp top & bottom caps for VS Code-like tab insertion legibility.
                    renderer.draw_rounded_rect_aa(
                        Rect::from_min_max(
                            Vec2::new(x - 3.0, y_min),
                            Vec2::new(x + 3.0, (y_min + 2.0).min(y_max)),
                        ),
                        CornerRadii::same(1.0),
                        Some(accent),
                        None,
                    );
                    renderer.draw_rounded_rect_aa(
                        Rect::from_min_max(
                            Vec2::new(x - 3.0, (y_max - 2.0).max(y_min)),
                            Vec2::new(x + 3.0, y_max),
                        ),
                        CornerRadii::same(1.0),
                        Some(accent),
                        None,
                    );
                }
                ViewDropVisual::SplitRegion(rect) => {
                    renderer.draw_rect(
                        rect,
                        Some(self.style.drop_background),
                        Some(StrokeStyle::new(self.style.drop_border, 2.0)),
                    );
                }
            }
        }
    }

    pub(super) fn overlay_descriptor_grid(&self) -> Option<OverlayDescriptor> {
        let drag = self.gesture.active_view_drag()?;
        let title = self
            .view_title_for_tab(&drag.group, drag.tab)
            .unwrap_or("View");
        let width = if drag.tab_size.x > 1.0 {
            drag.tab_size.x.clamp(88.0, 280.0)
        } else {
            (title.chars().count() as f32 * 7.0 + 42.0).clamp(110.0, 260.0)
        };
        let height = if drag.tab_size.y > 1.0 {
            drag.tab_size.y.clamp(24.0, 40.0)
        } else {
            (self.style.tabs.tab_bar_height - self.style.tabs.tab_vertical_inset).clamp(24.0, 40.0)
        };
        let grab_x = drag.grab_offset.x.clamp(8.0, (width - 8.0).max(8.0));
        let grab_y = drag.grab_offset.y.clamp(6.0, (height - 6.0).max(6.0));
        let min = drag.position - Vec2::new(grab_x, grab_y) + Vec2::new(0.0, -2.0);
        Some(OverlayDescriptor {
            kind: OverlayKind::DragPreview,
            bounds: Rect::from_min_max(min, min + Vec2::new(width, height)),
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
        let radius = CornerRadii::same(7.0);
        // Subtle elevation shadow beneath lifted tab pill.
        let shadow = Rect::from_min_max(
            ghost.min + Vec2::new(0.0, 4.0),
            ghost.max + Vec2::new(0.0, 4.0),
        );
        renderer.draw_rounded_rect_aa(
            shadow,
            radius,
            Some(Color32::from_rgba_unmultiplied(0, 0, 0, 64)),
            None,
        );
        let fill = Color32::from_rgba_unmultiplied(
            self.style.tabs.active_tab_color.r(),
            self.style.tabs.active_tab_color.g(),
            self.style.tabs.active_tab_color.b(),
            236,
        );
        let border_color = if drag.copy {
            self.style.drop_border
        } else {
            self.style.tabs.active_border_color
        };
        renderer.draw_rounded_rect_aa(
            ghost,
            radius,
            Some(fill),
            Some(StrokeStyle::new(border_color, 1.0)),
        );
        let pad_x = self.style.tabs.tab_padding.x.max(8.0);
        let mut text_x = ghost.min.x + pad_x;
        if let Some(icon) = self.view_icon_for_tab(&drag.group, drag.tab) {
            renderer.draw_icon(
                icon,
                self.drag_ghost_icon_rect(ghost),
                self.style.tabs.active_text_color,
            );
            text_x += DRAG_GHOST_ICON_SIZE + DRAG_GHOST_ICON_GAP;
        }
        let copy_badge_space = if drag.copy { 22.0 } else { 0.0 };
        let text_max_width = (ghost.max.x - pad_x - copy_badge_space - text_x).max(0.0);
        let text_y = ghost.min.y + (ghost.height() - self.style.tabs.font_size).max(0.0) * 0.48;
        renderer.draw_text(
            Vec2::new(text_x, text_y),
            title,
            self.style.tabs.active_text_color,
            self.style.tabs.font_size,
            Some(text_max_width),
        );
        if drag.copy {
            let badge_size = 16.0;
            let badge_min = Vec2::new(
                ghost.max.x - pad_x * 0.6 - badge_size,
                ghost.min.y + (ghost.height() - badge_size) * 0.5,
            );
            let badge_rect = Rect::from_min_max(badge_min, badge_min + Vec2::splat(badge_size));
            renderer.draw_rounded_rect_aa(
                badge_rect,
                CornerRadii::same(4.0),
                Some(self.style.drop_border),
                None,
            );
            let cx = (badge_rect.min.x + badge_rect.max.x) * 0.5;
            let cy = (badge_rect.min.y + badge_rect.max.y) * 0.5;
            let stroke = StrokeStyle::new(Color32::from_rgb(255, 255, 255), 1.4);
            renderer.draw_polyline_aa(
                &[Vec2::new(cx - 3.5, cy), Vec2::new(cx + 3.5, cy)],
                stroke,
            );
            renderer.draw_polyline_aa(
                &[Vec2::new(cx, cy - 3.5), Vec2::new(cx, cy + 3.5)],
                stroke,
            );
        }
    }
}
