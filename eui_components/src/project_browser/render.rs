use super::*;

impl ProjectBrowser {
    pub(super) fn render_browser(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.geometry.bounds, Some(self.style.style.background), None);
        let header = Rect::from_min_max(
            self.geometry.bounds.min,
            Vec2::new(
                self.geometry.bounds.max.x,
                self.geometry.bounds.min.y + self.style.style.header_height,
            ),
        );
        renderer.draw_rect(header, Some(self.style.style.header_background), None);
        renderer.draw_rect(
            rect_xywh(header.min.x, header.max.y - 1.0, header.width(), 1.0),
            Some(self.style.style.border),
            None,
        );
        for (index, bounds) in self.geometry.toolbar_bounds.iter().copied().enumerate() {
            let active = match index {
                3 => self.model.state.source_tree_visible,
                4 => self.model.state.asset_view_visible,
                5 => self.model.state.view_mode == ProjectBrowserViewMode::Tiles,
                6 => self.model.state.view_mode == ProjectBrowserViewMode::List,
                7 => self.model.state.maximized,
                _ => false,
            };
            let fill = if self.gesture.pressed_toolbar() == Some(index) {
                Some(self.style.style.field)
            } else if self.panes.hovered_toolbar == Some(index) || active {
                Some(self.style.style.elevated)
            } else {
                None
            };
            renderer.draw_rounded_rect(bounds, CornerRadii::same(4.0), fill, None);
            let color = if self.toolbar_enabled(index) {
                if active {
                    self.style.style.accent
                } else {
                    self.style.style.muted
                }
            } else {
                self.style.style.border
            };
            if let Some(icon) = toolbar_icon(index) {
                renderer.draw_icon(&icon, toolbar_icon_bounds(bounds), color);
            }
        }
        renderer.render_widget(&self.panes.breadcrumb);
        if !self.model.state.source_tree_visible && !self.model.state.asset_view_visible {
            renderer.draw_text(
                header.min + Vec2::new(14.0, self.style.style.header_height + 20.0),
                "Source Tree 与 Asset View 均已隐藏",
                self.style.style.muted,
                11.0,
                Some((self.geometry.bounds.width() - 28.0).max(0.0)),
            );
            return;
        }
        if let Some(message) = self.body_message() {
            renderer.draw_text(
                Vec2::new(
                    self.geometry.bounds.min.x + 14.0,
                    self.geometry.bounds.min.y + self.style.style.header_height + 20.0,
                ),
                message,
                self.style.style.muted,
                11.0,
                Some((self.geometry.bounds.width() - 28.0).max(0.0)),
            );
            return;
        }
        if self.model.state.source_tree_visible {
            renderer.draw_rect(self.geometry.source_bounds, Some(self.style.style.source_background), None);
            renderer.render_widget(&self.panes.source_tree_scroll);
        }
        if self.model.state.asset_view_visible {
            renderer.render_widget(&self.panes.asset_scroll);
        }
        if self.model.state.source_tree_visible && self.model.state.asset_view_visible {
            renderer.draw_rect(
                rect_xywh(
                    (self.geometry.splitter_bounds.min.x + self.geometry.splitter_bounds.max.x) * 0.5,
                    self.geometry.source_bounds.min.y,
                    1.0,
                    self.geometry.source_bounds.height(),
                ),
                Some(if self.panes.splitter_hovered || self.gesture.is_dragging_splitter() {
                    self.style.style.accent
                } else {
                    self.style.style.border
                }),
                None,
            );
        }
        if self.rename.target.is_some() {
            renderer.render_widget(&self.rename.input);
        }
        if let Some(bounds) = self
            .drag_state.internal_target
            .as_ref()
            .and_then(|entry| self.entry_bounds(entry))
        {
            renderer.draw_rounded_rect(
                bounds,
                CornerRadii::same(4.0),
                None,
                Some(StrokeStyle::new(self.style.style.accent, 1.0)),
            );
        }
    }

    pub(super) fn render_drag_overlay(&self, renderer: &mut Renderer) {
        let Some((item, bounds, copy)) = self.drag_preview() else {
            return;
        };
        let color = if self.drag_has_target() {
            self.style.style.accent
        } else {
            self.style.style.muted
        };
        renderer.draw_rounded_rect(
            bounds,
            CornerRadii::same(4.0),
            Some(self.style.style.elevated),
            Some(StrokeStyle::new(
                if self.drag_has_target() {
                    self.style.style.accent
                } else {
                    self.style.style.border
                },
                1.0,
            )),
        );
        renderer.draw_icon(&item_kind_icon(&item.kind), drag_icon_bounds(bounds), color);
        let mut suffix = String::new();
        if self.drag_state.drag.entries.len() > 1 {
            suffix.push_str(&format!(" ×{}", self.drag_state.drag.entries.len()));
        }
        if copy {
            suffix.push_str(" +");
        }
        let suffix_width = if suffix.is_empty() {
            0.0
        } else {
            suffix.chars().count() as f32 * 7.0 + 8.0
        };
        renderer.draw_text(
            bounds.min + Vec2::new(30.0, 7.0),
            &item.label,
            self.style.style.text,
            11.0,
            Some((bounds.width() - 38.0 - suffix_width).max(0.0)),
        );
        if !suffix.is_empty() {
            renderer.draw_text(
                Vec2::new(bounds.max.x - suffix_width, bounds.min.y + 7.0),
                &suffix,
                color,
                11.0,
                Some(suffix_width),
            );
        }
    }
}

pub(super) fn drag_icon_bounds(bounds: Rect) -> Rect {
    rect_xywh(bounds.min.x + 8.0, bounds.min.y + 6.0, 16.0, 16.0)
}

pub(super) fn toolbar_icon(index: usize) -> Option<IconRef> {
    Some(IconRef::from_static(match index {
        0 => "cell/navigation/back",
        1 => "cell/navigation/forward",
        2 => "cell/navigation/up",
        8 => "cell/navigation/refresh",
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
