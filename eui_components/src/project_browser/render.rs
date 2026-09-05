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
        let glyphs = ["‹", "›", "↑", "T", "A", "G", "L", "□", "↻"];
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
            renderer.draw_text(
                bounds.min + Vec2::new(7.0, 6.0),
                glyph,
                if self.toolbar_enabled(index) {
                    if active {
                        self.style.accent
                    } else {
                        self.style.muted
                    }
                } else {
                    self.style.border
                },
                11.0,
                Some((bounds.width() - 8.0).max(0.0)),
            );
        }
        for (index, (bounds, _, label)) in self.breadcrumb_hits.iter().enumerate() {
            if index > 0 {
                renderer.draw_text(
                    Vec2::new(bounds.min.x - 8.0, bounds.min.y + 6.0),
                    "›",
                    self.style.muted,
                    10.0,
                    Some(8.0),
                );
            }
            let fill = (self.hovered_breadcrumb == Some(index)).then_some(self.style.elevated);
            renderer.draw_rounded_rect(*bounds, CornerRadii::same(3.0), fill, None);
            renderer.draw_text(
                bounds.min + Vec2::new(6.0, 7.0),
                label,
                self.style.text,
                10.5,
                Some((bounds.width() - 12.0).max(0.0)),
            );
        }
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
