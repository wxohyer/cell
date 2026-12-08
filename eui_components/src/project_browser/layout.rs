use super::*;

impl ProjectBrowser {
    pub(super) fn layout_browser(&mut self, origin: Vec2, max_size: Vec2) {
        let bounds = Rect::from_min_max(origin, origin + max_size);
        if self.geometry.bounds != bounds {
            // Pointer coordinates belong to the geometry at Down. A moved or resized
            // browser requires a new gesture, while completed intents remain queued.
            self.cancel_drag();
            self.cancel_splitter_drag();
        }
        self.geometry.bounds = bounds;
        let button = 26.0;
        let gap = 2.0;
        let y = origin.y + (self.style.style.header_height - button) * 0.5;
        for index in 0..3 {
            let x = origin.x + 6.0 + index as f32 * (button + gap);
            self.geometry.toolbar_bounds[index] = rect_xywh(x, y, button, button);
        }
        for offset in 0..6 {
            let index = 3 + offset;
            let x = self.geometry.bounds.max.x - 6.0 - (6 - offset) as f32 * (button + gap) + gap;
            self.geometry.toolbar_bounds[index] = rect_xywh(x, y, button, button);
        }

        let left = self.geometry.toolbar_bounds[2].max.x + 8.0;
        let right = self.geometry.toolbar_bounds[3].min.x - 8.0;
        self.panes.breadcrumb.set_items(
            self.current_breadcrumbs()
                .into_iter()
                .map(|(location, label)| {
                    BreadcrumbItem::new(
                        UiSelectionKey::Text(tree_ui_key(&location.source_id, &location.entry_key)),
                        label,
                    )
                })
                .collect(),
        );
        self.panes.breadcrumb.layout(
            Vec2::new(left, y),
            Vec2::new((right - left).max(0.0), button),
        );

        let content = Rect::from_min_max(
            Vec2::new(
                origin.x,
                (origin.y + self.style.style.header_height).min(self.geometry.bounds.max.y),
            ),
            self.geometry.bounds.max,
        );
        self.geometry.splitter_bounds = zero_at(content.min);
        match (
            self.model.state.source_tree_visible,
            self.model.state.asset_view_visible,
        ) {
            (true, true) => {
                let (min_width, max_width) = self.source_width_limits();
                let source_width = self
                    .model.state
                    .source_width
                    .filter(|width| width.is_finite())
                    .unwrap_or(self.style.style.source_width)
                    .clamp(min_width, max_width);
                self.geometry.source_bounds = Rect::from_min_max(
                    content.min,
                    Vec2::new(content.min.x + source_width, content.max.y),
                );
                self.geometry.splitter_bounds = rect_xywh(
                    self.geometry.source_bounds.max.x,
                    content.min.y,
                    resizing::SPLITTER_WIDTH.min(content.width().max(0.0)),
                    content.height(),
                );
                self.geometry.asset_bounds = Rect::from_min_max(
                    Vec2::new(self.geometry.splitter_bounds.max.x, content.min.y),
                    content.max,
                );
            }
            (true, false) => {
                self.geometry.source_bounds = content;
                self.geometry.asset_bounds = zero_at(content.max);
            }
            (false, true) => {
                self.geometry.source_bounds = zero_at(content.min);
                self.geometry.asset_bounds = content;
            }
            (false, false) => {
                self.geometry.source_bounds = zero_at(content.min);
                self.geometry.asset_bounds = zero_at(content.min);
            }
        }
        if !self.model.state.source_tree_visible || !self.model.state.asset_view_visible {
            self.cancel_splitter_drag();
        }
        if self.model.state.source_tree_visible {
            self.panes.source_tree_scroll
                .layout(self.geometry.source_bounds.min, self.geometry.source_bounds.size());
        }
        if self.model.state.asset_view_visible {
            self.panes.asset_scroll
                .layout(self.geometry.asset_bounds.min, self.geometry.asset_bounds.size());
        }
        self.layout_inline_rename();
        self.layout_dirty = false;
        self.dirty = true;
    }
}
