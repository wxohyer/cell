use eui::WidgetSurface;
use super::*;

impl ProjectBrowser {
    pub(super) fn rename_pane_for_entry(&self, entry: &ProjectBrowserEntryRef) -> BrowserPane {
        let in_tree = self.model.state.source_tree_visible
            && self
                .model.tree_entries
                .contains_key(&tree_ui_key(&entry.source_id, &entry.entry_key));
        let in_assets = self.model.state.asset_view_visible
            && self
                .model.state
                .current_location
                .as_ref()
                .is_some_and(|location| location.source_id == entry.source_id)
            && self
                .asset_view()
                .items
                .iter()
                .any(|item| item.key == entry.entry_key);
        if in_tree && (self.panes.active_pane == BrowserPane::SourceTree || !in_assets) {
            BrowserPane::SourceTree
        } else {
            BrowserPane::Assets
        }
    }

    pub(super) fn sync_rename_label_visibility(&mut self) {
        let Some(entry) = self.rename.target.clone() else {
            return;
        };
        match self.rename.pane {
            BrowserPane::SourceTree => self
                .source_tree_mut()
                .set_inline_edit_key(Some(&tree_ui_key(&entry.source_id, &entry.entry_key))),
            BrowserPane::Assets => {
                let assets = self.asset_view_mut();
                assets.editing_key = Some(entry.entry_key);
                assets.dirty = true;
            }
        }
    }

    fn rename_slot(&self) -> Option<(Rect, Vec2, Rect, f32)> {
        let entry = self.rename.target.as_ref()?;
        if self.body_message().is_some() {
            return None;
        }
        match self.rename.pane {
            BrowserPane::SourceTree if self.model.state.source_tree_visible => Some((
                self.source_tree()
                    .label_bounds_for_key(&tree_ui_key(&entry.source_id, &entry.entry_key))?,
                self.panes.source_tree_scroll().scroll_offset(),
                self.panes.source_tree_scroll().viewport_rect(),
                self.source_tree().style().font_size,
            )),
            BrowserPane::Assets if self.model.state.asset_view_visible => {
                if self.model.state.current_location.as_ref()?.source_id != entry.source_id {
                    return None;
                }
                let view = self.asset_view();
                let index = view
                    .items
                    .iter()
                    .position(|item| item.key == entry.entry_key)?;
                Some((
                    view.label_bounds(index)?,
                    self.panes.asset_scroll().scroll_offset(),
                    self.panes.asset_scroll().viewport_rect(),
                    if view.mode == ProjectBrowserViewMode::List {
                        11.0
                    } else {
                        10.5
                    },
                ))
            }
            _ => None,
        }
    }

    pub(super) fn reveal_rename_target(&mut self) {
        let Some((slot, offset, viewport, _)) = self.rename_slot() else {
            return;
        };
        if viewport.height() <= 0.0 {
            return;
        }
        let top = slot.min.y - offset.y;
        let bottom = slot.max.y - offset.y;
        let delta = if top < viewport.min.y {
            top - viewport.min.y
        } else if bottom > viewport.max.y {
            bottom - viewport.max.y
        } else {
            0.0
        };
        let scroll = match self.rename.pane {
            BrowserPane::SourceTree => self.panes.source_tree_scroll_mut(),
            BrowserPane::Assets => self.panes.asset_scroll_mut(),
        };
        scroll.set_scroll_offset(offset + Vec2::new(0.0, delta));
    }

    pub(super) fn inline_rename_geometry(&self) -> Option<(Rect, f32)> {
        let (slot, offset, viewport, font_size) = self.rename_slot()?;
        let min = slot.min - offset;
        let max = slot.max - offset;
        // A direct child must not receive input over the header or another pane.
        // Cancel when the name leaves its viewport instead of moving it to a different row.
        if min.y < viewport.min.y || max.y > viewport.max.y {
            return None;
        }
        let rect = Rect::from_min_max(
            Vec2::new((min.x - 2.0).max(viewport.min.x), min.y),
            Vec2::new(max.x.min(viewport.max.x), max.y),
        );
        (rect.width() >= 8.0 && rect.height() > 0.0).then_some((rect, font_size))
    }

    pub(super) fn layout_inline_rename(&mut self) {
        if self.rename.target.is_none() || self.geometry.bounds.width() <= 0.0 {
            return;
        }
        let Some((bounds, font_size)) = self.inline_rename_geometry() else {
            self.cancel_rename();
            return;
        };
        let style = self.rename.input.style_mut();
        style.font_size = font_size;
        style.padding = Vec2::new(2.0, 1.0);
        style.min_size = Vec2::ZERO;
        style.corner_radii = CornerRadii::same(2.0);
        style.focus_ring_width = 0.0;
        self.rename.input.arrange_in_slot(bounds);
    }
}
