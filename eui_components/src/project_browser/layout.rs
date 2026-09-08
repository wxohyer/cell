use super::*;

impl ProjectBrowser {
    pub(super) fn layout_browser(&mut self, origin: Vec2, max_size: Vec2) {
        let bounds = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != bounds {
            // Pointer coordinates belong to the geometry at Down. A moved or resized
            // browser requires a new gesture, while completed intents remain queued.
            self.cancel_drag();
        }
        self.bounds = bounds;
        let button = 26.0;
        let gap = 2.0;
        let y = origin.y + (self.style.header_height - button) * 0.5;
        for index in 0..3 {
            let x = origin.x + 6.0 + index as f32 * (button + gap);
            self.toolbar_bounds[index] = rect_xywh(x, y, button, button);
        }
        for offset in 0..6 {
            let index = 3 + offset;
            let x = self.bounds.max.x - 6.0 - (6 - offset) as f32 * (button + gap) + gap;
            self.toolbar_bounds[index] = rect_xywh(x, y, button, button);
        }

        let left = self.toolbar_bounds[2].max.x + 8.0;
        let right = self.toolbar_bounds[3].min.x - 8.0;
        self.breadcrumb.set_items(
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
        self.breadcrumb.layout(
            Vec2::new(left, y),
            Vec2::new((right - left).max(0.0), button),
        );

        let rename_height = if self.rename_target.is_some() {
            30.0
        } else {
            0.0
        };
        if self.rename_target.is_some() {
            self.rename_input.layout(
                Vec2::new(origin.x + 8.0, origin.y + self.style.header_height + 2.0),
                Vec2::new((max_size.x - 16.0).max(0.0), 26.0),
            );
        }
        let content = Rect::from_min_max(
            Vec2::new(
                origin.x,
                origin.y + self.style.header_height + rename_height,
            ),
            self.bounds.max,
        );
        match (
            self.state.source_tree_visible,
            self.state.asset_view_visible,
        ) {
            (true, true) => {
                let source_width = self
                    .style
                    .source_width
                    .min((content.width() * 0.45).max(0.0))
                    .max(0.0);
                self.source_bounds = Rect::from_min_max(
                    content.min,
                    Vec2::new(content.min.x + source_width, content.max.y),
                );
                self.asset_bounds = Rect::from_min_max(
                    Vec2::new(self.source_bounds.max.x + 1.0, content.min.y),
                    content.max,
                );
            }
            (true, false) => {
                self.source_bounds = content;
                self.asset_bounds = zero_at(content.max);
            }
            (false, true) => {
                self.source_bounds = zero_at(content.min);
                self.asset_bounds = content;
            }
            (false, false) => {
                self.source_bounds = zero_at(content.min);
                self.asset_bounds = zero_at(content.min);
            }
        }
        if self.state.source_tree_visible {
            self.source_tree_scroll
                .layout(self.source_bounds.min, self.source_bounds.size());
        }
        if self.state.asset_view_visible {
            self.asset_scroll
                .layout(self.asset_bounds.min, self.asset_bounds.size());
        }
        self.layout_dirty = false;
        self.dirty = true;
    }
}
