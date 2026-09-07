use super::*;

impl ProjectBrowser {
    pub(super) fn render_browser(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        let header = Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                self.bounds.max.x,
                self.bounds.min.y + self.style.header_height,
            ),
        );
        renderer.draw_rect(header, Some(self.style.header_background), None);
        renderer.draw_rect(
            rect_xywh(header.min.x, header.max.y - 1.0, header.width(), 1.0),
            Some(self.style.border),
            None,
        );
        let glyphs = ["‹", "›", "↑", "", "", "", "", "", "↻"];
        for (index, (bounds, glyph)) in self.toolbar_bounds.iter().copied().zip(glyphs).enumerate()
        {
            let active = match index {
                3 => self.state.source_tree_visible,
                4 => self.state.asset_view_visible,
                5 => self.state.view_mode == ProjectBrowserViewMode::Tiles,
                6 => self.state.view_mode == ProjectBrowserViewMode::List,
                7 => self.state.maximized,
                _ => false,
            };
            let fill = if self.pressed_toolbar == Some(index) {
                Some(self.style.field)
            } else if self.hovered_toolbar == Some(index) || active {
                Some(self.style.elevated)
            } else {
                None
            };
            renderer.draw_rounded_rect(bounds, CornerRadii::same(4.0), fill, None);
            let color = if self.toolbar_enabled(index) {
                if active {
                    self.style.accent
                } else {
                    self.style.muted
                }
            } else {
                self.style.border
            };
            if let Some(icon) = toolbar_icon(index) {
                renderer.draw_icon(&icon, toolbar_icon_bounds(bounds), color);
            } else {
                renderer.draw_text(
                    bounds.min + Vec2::new(7.0, 6.0),
                    glyph,
                    color,
                    11.0,
                    Some((bounds.width() - 8.0).max(0.0)),
                );
            }
        }
        renderer.render_widget(&self.breadcrumb);
        let rename_height = if self.rename_target.is_some() {
            renderer.render_widget(&self.rename_input);
            30.0
        } else {
            0.0
        };
        if !self.state.source_tree_visible && !self.state.asset_view_visible {
            renderer.draw_text(
                header.min + Vec2::new(14.0, self.style.header_height + rename_height + 20.0),
                "Source Tree 与 Asset View 均已隐藏",
                self.style.muted,
                11.0,
                Some((self.bounds.width() - 28.0).max(0.0)),
            );
            return;
        }
        if let Some(message) = self.body_message() {
            renderer.draw_text(
                Vec2::new(
                    self.bounds.min.x + 14.0,
                    self.bounds.min.y + self.style.header_height + rename_height + 20.0,
                ),
                message,
                self.style.muted,
                11.0,
                Some((self.bounds.width() - 28.0).max(0.0)),
            );
            return;
        }
        if self.state.source_tree_visible {
            renderer.draw_rect(self.source_bounds, Some(self.style.source_background), None);
            renderer.render_widget(&self.source_tree_scroll);
        }
        if self.state.asset_view_visible {
            renderer.render_widget(&self.asset_scroll);
        }
        if self.state.source_tree_visible && self.state.asset_view_visible {
            renderer.draw_rect(
                rect_xywh(
                    self.source_bounds.max.x,
                    self.source_bounds.min.y,
                    1.0,
                    self.source_bounds.height(),
                ),
                Some(self.style.border),
                None,
            );
        }
    }
}

pub(super) fn toolbar_icon(index: usize) -> Option<IconRef> {
    Some(IconRef::from_static(match index {
        3 => "cell/navigation/sidebar-left",
        4 => "cell/navigation/panel-bottom",
        5 => "cell/navigation/layout-grid",
        6 => "cell/editor/details",
        7 => "cell/navigation/fullscreen",
        _ => return None,
    }))
}

pub(super) fn toolbar_icon_bounds(bounds: Rect) -> Rect {
    let origin = (bounds.min + bounds.max) * 0.5 - Vec2::splat(8.0);
    rect_xywh(origin.x, origin.y, 16.0, 16.0)
}
