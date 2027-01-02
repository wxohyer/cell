use eui::WidgetSurface;

use super::*;

pub(super) const SOURCE_MIN_WIDTH: f32 = 120.0;
pub(super) const ASSET_MIN_WIDTH: f32 = 160.0;

impl ProjectBrowser {
    pub(super) fn source_width_limits(&self) -> (f32, f32) {
        let available = self.geometry.bounds.width().max(0.0);
        let min = SOURCE_MIN_WIDTH.min(available);
        let max = (available - ASSET_MIN_WIDTH).max(min).min(available);
        (min, max)
    }

    pub(super) fn layout_browser(&mut self, origin: Vec2, max_size: Vec2) {
        let bounds = Rect::from_min_max(origin, origin + max_size);
        if self.geometry.bounds != bounds {
            // Pointer coordinates belong to the geometry at Down. A moved or resized
            // browser requires a new gesture, while completed intents remain queued.
            self.cancel_drag();
        }
        self.geometry.bounds = bounds;
        let button = 26.0;
        let gap = 2.0;
        let y = origin.y + (self.style.style.header_height - button) * 0.5;
        for (index, slot) in self.geometry.toolbar_bounds.iter_mut().enumerate().take(3) {
            let x = origin.x + 6.0 + index as f32 * (button + gap);
            *slot = rect_xywh(x, y, button, button);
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
        let source_visible = self.model.state.source_tree_visible;
        let asset_visible = self.model.state.asset_view_visible;
        if !source_visible && !asset_visible {
            self.geometry.source_bounds = zero_at(content.min);
            self.geometry.asset_bounds = zero_at(content.min);
        } else {
            let _ = self
                .panes
                .splitter
                .set_panel_collapsed(0, !source_visible);
            let _ = self.panes.splitter.set_panel_collapsed(1, !asset_visible);
            self.panes.splitter.arrange_in_slot(content);
            if source_visible
                && asset_visible
                && self.panes.source_width_dirty
                && !self.panes.splitter.is_dragging()
            {
                let total = content.width().max(0.0);
                if total > 0.0 {
                    let (min_width, max_width) = self.source_width_limits();
                    let desired = self
                        .model
                        .state
                        .source_width
                        .filter(|width| width.is_finite())
                        .unwrap_or(self.style.style.source_width)
                        .clamp(min_width, max_width);
                    let _ = self
                        .panes
                        .splitter
                        .set_sizes(&[desired, (total - desired).max(0.0)]);
                    self.panes.splitter.arrange_in_slot(content);
                    self.panes.source_width_dirty = false;
                }
            }
            self.geometry.source_bounds = if source_visible {
                self.panes
                    .splitter
                    .panel(0)
                    .map(|panel| panel.bounds())
                    .unwrap_or_else(|| zero_at(content.min))
            } else {
                zero_at(content.min)
            };
            self.geometry.asset_bounds = if asset_visible {
                self.panes
                    .splitter
                    .panel(1)
                    .map(|panel| panel.bounds())
                    .unwrap_or_else(|| zero_at(content.max))
            } else {
                zero_at(content.max)
            };
        }
        self.layout_inline_rename();
        self.layout_dirty = false;
        self.dirty = true;
    }
}
