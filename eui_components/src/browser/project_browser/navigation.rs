use super::*;

impl ProjectBrowser {
    pub fn snapshot(&self) -> ProjectBrowserState {
        let mut state = self.model.state.clone();
        let tree_state = self.source_tree().state();
        state.expanded_source_locations = tree_state
            .expanded_keys
            .iter()
            .filter_map(|key| self.model.tree_locations.get(key).cloned())
            .collect();
        let source_scroll = self.panes.source_tree_scroll().scroll_offset();
        let asset_scroll = self.panes.asset_scroll().scroll_offset();
        state.source_scroll_offset = [source_scroll.x, source_scroll.y];
        state.asset_scroll_offset = [asset_scroll.x, asset_scroll.y];
        state
    }

    pub fn restore(&mut self, state: &ProjectBrowserState) {
        self.finish_rename();
        self.model.state = state.clone();
        self.model.state.source_width = state
            .source_width
            .filter(|width| width.is_finite() && *width >= 0.0);
        self.repair_state_after_model_change();
        self.rebuild_source_tree_with_expansion(true);
        self.rebuild_asset_items();
        self.panes.source_tree_scroll_mut().set_scroll_offset(Vec2::new(
            state.source_scroll_offset[0],
            state.source_scroll_offset[1],
        ));
        self.panes.asset_scroll_mut().set_scroll_offset(Vec2::new(
            state.asset_scroll_offset[0],
            state.asset_scroll_offset[1],
        ));
        self.panes.source_width_dirty = true;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn current_location(&self) -> Option<&ProjectBrowserLocation> {
        self.model.state.current_location.as_ref()
    }

    pub fn selected_entry(&self) -> Option<&ProjectBrowserEntryRef> {
        self.model.state.selected_entry.as_ref()
    }

    pub fn selected_entries(&self) -> &[ProjectBrowserEntryRef] {
        &self.model.state.selected_entries
    }

    pub fn source(&self, source_id: &str) -> Option<&ProjectBrowserSource> {
        self.model.sources.get(source_id).map(|source| &source.source)
    }

    pub fn navigate_to(&mut self, location: ProjectBrowserLocation) -> bool {
        if !self.valid_location(&location)
            || self.model.state.current_location.as_ref() == Some(&location)
        {
            return false;
        }
        if let Some(current) = self.model.state.current_location.replace(location.clone()) {
            self.model.state.back_stack.push(current);
        }
        self.model.state.forward_stack.clear();
        self.model.state.selected_entry = None;
        self.model.state.selected_entries.clear();
        self.finish_rename();
        self.rebuild_source_tree();
        self.rebuild_asset_items();
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    /// Reveal a programmatically selected resource without opening its editor.
    pub fn reveal_selected_entry(&mut self) -> bool {
        let Some(key) = self
            .model.state
            .selected_entry
            .as_ref()
            .map(|entry| entry.entry_key.clone())
        else {
            return false;
        };
        let Some(index) = self
            .asset_view()
            .items
            .iter()
            .position(|item| item.key == key)
        else {
            return false;
        };
        let Some(bounds) = self.asset_view().item_bounds(index) else {
            return false;
        };
        let viewport = self.panes.asset_scroll().viewport_rect();
        if viewport.height() <= 0. || viewport.width() <= 0. {
            return false;
        }
        let offset = self.panes.asset_scroll().scroll_offset();
        let delta = if bounds.min.y - offset.y < viewport.min.y {
            bounds.min.y - offset.y - viewport.min.y
        } else if bounds.max.y - offset.y > viewport.max.y {
            bounds.max.y - offset.y - viewport.max.y
        } else {
            0.
        };
        self.panes.asset_scroll_mut().set_scroll_offset(offset + Vec2::new(0., delta));
        true
    }

    pub fn go_back(&mut self) -> bool {
        let Some(previous) = self.model.state.back_stack.pop() else {
            return false;
        };
        if let Some(current) = self.model.state.current_location.replace(previous) {
            self.model.state.forward_stack.push(current);
        }
        self.model.state.selected_entry = None;
        self.model.state.selected_entries.clear();
        self.finish_rename();
        self.rebuild_source_tree();
        self.rebuild_asset_items();
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn go_forward(&mut self) -> bool {
        let Some(next) = self.model.state.forward_stack.pop() else {
            return false;
        };
        if let Some(current) = self.model.state.current_location.replace(next) {
            self.model.state.back_stack.push(current);
        }
        self.model.state.selected_entry = None;
        self.model.state.selected_entries.clear();
        self.finish_rename();
        self.rebuild_source_tree();
        self.rebuild_asset_items();
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn go_up(&mut self) -> bool {
        let Some(location) = self.model.state.current_location.clone() else {
            return false;
        };
        let Some(parent) = self
            .model.sources
            .get(&location.source_id)
            .and_then(|source| source.items.get(&location.entry_key))
            .and_then(|item| item.parent_key.clone())
        else {
            return false;
        };
        self.navigate_to(ProjectBrowserLocation {
            source_id: location.source_id,
            entry_key: parent,
        })
    }

    pub fn set_source_tree_visible(&mut self, visible: bool) {
        if self.model.state.source_tree_visible != visible {
            self.model.state.source_tree_visible = visible;
            self.panes.source_width_dirty = true;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn set_asset_view_visible(&mut self, visible: bool) {
        if self.model.state.asset_view_visible != visible {
            self.model.state.asset_view_visible = visible;
            self.rebuild_source_tree();
            self.panes.source_width_dirty = true;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn set_view_mode(&mut self, mode: ProjectBrowserViewMode) {
        if self.model.state.view_mode != mode {
            self.model.state.view_mode = mode;
            self.asset_view_mut().set_mode(mode);
            self.panes.asset_scroll_mut().invalidate_content_layout();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn set_maximized(&mut self, maximized: bool) {
        if self.model.state.maximized != maximized {
            self.model.state.maximized = maximized;
            self.dirty = true;
        }
    }

    pub fn is_maximized(&self) -> bool {
        self.model.state.maximized
    }

    pub fn source_tree_id(&self) -> WidgetId {
        self.source_tree().id()
    }

    pub fn asset_view_id(&self) -> WidgetId {
        self.asset_view().id()
    }

    pub fn visible_item_count(&self) -> usize {
        self.asset_view().items.len()
    }

    pub fn selected_keys(&self) -> Vec<String> {
        if self.model.state.selected_entries.is_empty() {
            self.model.state
                .selected_entry
                .as_ref()
                .map(|entry| vec![entry.entry_key.clone()])
                .unwrap_or_default()
        } else {
            self.model.state
                .selected_entries
                .iter()
                .map(|entry| entry.entry_key.clone())
                .collect()
        }
    }

    pub fn selected_creation_parent_key(&self) -> Option<String> {
        self.selected_item()
            .and_then(|(_, selected)| {
                if matches!(
                    selected.kind,
                    ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                ) {
                    Some(selected.key.clone())
                } else {
                    selected.parent_key.clone()
                }
            })
            .or_else(|| {
                self.model.state
                    .current_location
                    .as_ref()
                    .map(|location| location.entry_key.clone())
            })
    }
}
