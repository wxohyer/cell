use super::*;

impl ProjectBrowser {
    pub fn upsert_source(
        &mut self,
        source_model: ProjectBrowserSourceModel,
    ) -> Result<(), ProjectBrowserModelError> {
        let (source_id, data) = validated_source_data(source_model)?;
        let is_new = !self.sources.contains_key(&source_id);
        if is_new {
            if source_id == DEFAULT_SOURCE_ID {
                self.source_order.insert(0, source_id.clone());
            } else {
                self.source_order.push(source_id.clone());
            }
        }
        let include_assets = !self.state.asset_view_visible;
        let current_parent = self
            .state
            .current_location
            .as_ref()
            .filter(|location| location.source_id == source_id)
            .map(|location| location.entry_key.as_str());
        let (tree_changed, assets_changed, presentation_changed) = self
            .sources
            .get(&source_id)
            .map(|previous| {
                (
                    !tree_projection_matches(previous, &data, include_assets),
                    current_parent
                        .is_some_and(|parent| !direct_children_match(previous, &data, parent)),
                    previous.source != data.source
                        || previous.explorer_state != data.explorer_state
                        || previous.message != data.message,
                )
            })
            .unwrap_or((true, true, true));
        if self.sources.get(&source_id) == Some(&data) {
            return Ok(());
        }
        let previous_location = self.state.current_location.clone();
        self.cancel_drag();
        self.drop_targets.clear();
        self.sources.insert(source_id, data);
        self.repair_state_after_model_change();
        self.refresh_asset_semantics_context();
        let location_changed = previous_location != self.state.current_location;
        if tree_changed {
            self.rebuild_source_tree();
        }
        if assets_changed || is_new || location_changed || presentation_changed {
            self.rebuild_asset_items();
        }
        if tree_changed || assets_changed || location_changed {
            self.layout_dirty = true;
        }
        if tree_changed || assets_changed || presentation_changed {
            self.dirty = true;
        }
        Ok(())
    }

    pub fn set_sources(
        &mut self,
        sources: Vec<ProjectBrowserSourceModel>,
    ) -> Result<(), ProjectBrowserModelError> {
        let mut next = BTreeMap::new();
        let mut order = Vec::with_capacity(sources.len());
        for source_model in sources {
            let (source_id, data) = validated_source_data(source_model)?;
            if next.contains_key(&source_id) {
                return Err(ProjectBrowserModelError::DuplicateSource(source_id));
            }
            order.push(source_id.clone());
            next.insert(source_id, data);
        }
        if self.sources == next && self.source_order == order {
            return Ok(());
        }
        self.cancel_drag();
        self.drop_targets.clear();
        self.sources = next;
        self.source_order = order;
        self.repair_state_after_model_change();
        self.refresh_asset_semantics_context();
        self.rebuild_source_tree();
        self.rebuild_asset_items();
        self.layout_dirty = true;
        self.dirty = true;
        Ok(())
    }

    pub(super) fn repair_state_after_model_change(&mut self) {
        if self
            .state
            .current_location
            .as_ref()
            .is_some_and(|location| self.valid_location(location))
        {
            // Preserve the current location across snapshot generations.
        } else {
            self.state.current_location = self.first_root_location();
            self.state.back_stack.clear();
            self.state.forward_stack.clear();
        }
        let valid_locations = self
            .sources
            .iter()
            .filter(|(_, source)| source.source.capabilities.browse)
            .flat_map(|(source_id, source)| {
                source
                    .items
                    .values()
                    .filter(|item| {
                        matches!(
                            item.kind,
                            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                        )
                    })
                    .map(move |item| ProjectBrowserLocation {
                        source_id: source_id.clone(),
                        entry_key: item.key.clone(),
                    })
            })
            .collect::<BTreeSet<_>>();
        self.state
            .back_stack
            .retain(|location| valid_locations.contains(location));
        self.state
            .forward_stack
            .retain(|location| valid_locations.contains(location));
        let sources = &self.sources;
        let current_location = self.state.current_location.clone();
        let asset_view_visible = self.state.asset_view_visible;
        let selection_source = if asset_view_visible {
            current_location
                .as_ref()
                .map(|location| location.source_id.clone())
        } else {
            self.state
                .selected_entry
                .as_ref()
                .map(|entry| entry.source_id.clone())
                .or_else(|| {
                    self.state
                        .selected_entries
                        .first()
                        .map(|entry| entry.source_id.clone())
                })
                .or_else(|| {
                    current_location
                        .as_ref()
                        .map(|location| location.source_id.clone())
                })
        };
        let selection_is_visible = |entry: &ProjectBrowserEntryRef| {
            selection_source.as_deref() == Some(entry.source_id.as_str())
                && sources.get(&entry.source_id).is_some_and(|source| {
                    source.source.capabilities.browse
                        && source.items.get(&entry.entry_key).is_some_and(|item| {
                            item.capabilities.select
                                && (!asset_view_visible
                                    || current_location.as_ref().is_some_and(|location| {
                                        item.parent_key.as_deref()
                                            == Some(location.entry_key.as_str())
                                    }))
                        })
                })
        };
        if self
            .state
            .selected_entry
            .as_ref()
            .is_some_and(|entry| !selection_is_visible(entry))
        {
            self.state.selected_entry = None;
        }
        self.state.selected_entries.retain(selection_is_visible);
        if self.state.selected_entries.is_empty() {
            if let Some(selected) = self.state.selected_entry.clone() {
                self.state.selected_entries.push(selected);
            }
        } else if self
            .state
            .selected_entry
            .as_ref()
            .is_none_or(|entry| !self.state.selected_entries.contains(entry))
        {
            self.state.selected_entry = self.state.selected_entries.first().cloned();
        }
        let rename_valid = self
            .rename_target
            .as_ref()
            .is_none_or(|entry| self.entry_can_mutate(entry, |item| item.capabilities.rename));
        if !rename_valid {
            self.finish_rename();
        }
        if self
            .pending_delete
            .as_ref()
            .is_some_and(|entry| !self.entry_can_mutate(entry, |item| item.capabilities.delete))
        {
            self.pending_delete = None;
        }
        if self
            .drag
            .entries
            .iter()
            .any(|entry| !self.drag_entry_valid(entry))
        {
            // Never turn an all-or-nothing drag into a partial action after a model refresh.
            self.cancel_drag();
        }
    }

    pub(super) fn first_root_location(&self) -> Option<ProjectBrowserLocation> {
        self.source_order.iter().find_map(|source_id| {
            let source = self.sources.get(source_id)?;
            if !source.source.capabilities.browse {
                return None;
            }
            source
                .items
                .values()
                .find(|item| matches!(item.kind, ProjectExplorerItemKind::ProjectRoot))
                .map(|item| ProjectBrowserLocation {
                    source_id: source_id.clone(),
                    entry_key: item.key.clone(),
                })
        })
    }

    pub(super) fn valid_location(&self, location: &ProjectBrowserLocation) -> bool {
        self.sources.get(&location.source_id).is_some_and(|source| {
            source.source.capabilities.browse
                && source.items.get(&location.entry_key).is_some_and(|item| {
                    item.capabilities.select
                        && matches!(
                            item.kind,
                            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                        )
                })
        })
    }

    pub(super) fn valid_entry(&self, entry: &ProjectBrowserEntryRef) -> bool {
        self.sources.get(&entry.source_id).is_some_and(|source| {
            source.source.capabilities.browse
                && source
                    .items
                    .get(&entry.entry_key)
                    .is_some_and(|item| item.capabilities.select)
        })
    }

    pub(super) fn entry_can_mutate(
        &self,
        entry: &ProjectBrowserEntryRef,
        capability: impl FnOnce(&ProjectExplorerItem) -> bool,
    ) -> bool {
        self.sources.get(&entry.source_id).is_some_and(|source| {
            source.source.capabilities.browse
                && source.source.capabilities.mutate
                && source.items.get(&entry.entry_key).is_some_and(capability)
        })
    }

    pub(super) fn reconcile_transient_targets_with_selection(&mut self) {
        if self
            .pending_delete
            .as_ref()
            .is_some_and(|entry| !self.state.selected_entries.contains(entry))
        {
            self.pending_delete = None;
        }
        if self
            .rename_target
            .as_ref()
            .is_some_and(|entry| self.state.selected_entry.as_ref() != Some(entry))
        {
            self.finish_rename();
        }
    }

    pub(super) fn source_for_current_location(&self) -> Option<&SourceData> {
        let location = self.state.current_location.as_ref()?;
        self.sources.get(&location.source_id)
    }

    pub(super) fn selected_item(&self) -> Option<(&SourceData, &ProjectExplorerItem)> {
        let selected = self.state.selected_entry.as_ref()?;
        let source = self.sources.get(&selected.source_id)?;
        Some((source, source.items.get(&selected.entry_key)?))
    }

    pub(super) fn current_location_item(&self) -> Option<(&SourceData, &ProjectExplorerItem)> {
        let location = self.state.current_location.as_ref()?;
        let source = self.sources.get(&location.source_id)?;
        Some((source, source.items.get(&location.entry_key)?))
    }

    pub(super) fn rebuild_source_tree(&mut self) {
        self.rebuild_source_tree_with_expansion(false);
    }

    pub(super) fn rebuild_source_tree_with_expansion(&mut self, restore_exactly: bool) {
        let first_populated_build = self.source_tree().roots().is_empty();
        let previous = self.source_tree().state();
        let mut tree_locations = BTreeMap::new();
        let mut tree_entries = BTreeMap::new();
        let mut roots = Vec::new();
        let include_assets = !self.state.asset_view_visible;
        for source_id in &self.source_order {
            let Some(source) = self.sources.get(source_id) else {
                continue;
            };
            let visible_keys = source
                .items
                .values()
                .filter(|item| {
                    include_assets
                        || matches!(
                            item.kind,
                            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                        )
                })
                .filter(|item| {
                    matches!(
                        item.kind,
                        ProjectExplorerItemKind::ProjectRoot
                            | ProjectExplorerItemKind::Folder
                            | ProjectExplorerItemKind::Blueprint
                            | ProjectExplorerItemKind::UiDocument
                            | ProjectExplorerItemKind::Scene
                            | ProjectExplorerItemKind::Prefab
                            | ProjectExplorerItemKind::Code
                            | ProjectExplorerItemKind::Model
                            | ProjectExplorerItemKind::Material
                            | ProjectExplorerItemKind::Texture
                            | ProjectExplorerItemKind::Image
                            | ProjectExplorerItemKind::Font
                            | ProjectExplorerItemKind::Audio
                            | ProjectExplorerItemKind::Animation
                            | ProjectExplorerItemKind::Document
                            | ProjectExplorerItemKind::Binary
                            | ProjectExplorerItemKind::Custom(_)
                    )
                })
                .map(|item| item.key.clone())
                .collect::<BTreeSet<_>>();
            let mut children = BTreeMap::<Option<String>, Vec<String>>::new();
            for key in &visible_keys {
                let item = &source.items[key];
                let parent = item
                    .parent_key
                    .as_ref()
                    .filter(|parent| visible_keys.contains(*parent))
                    .cloned();
                children.entry(parent).or_default().push(key.clone());
            }
            for keys in children.values_mut() {
                keys.sort_by(|left, right| {
                    item_sort_key(&source.items[left]).cmp(&item_sort_key(&source.items[right]))
                });
            }
            for root_key in children.get(&None).cloned().unwrap_or_default() {
                roots.push(build_source_node(
                    source_id,
                    &root_key,
                    source,
                    &children,
                    &mut tree_locations,
                    &mut tree_entries,
                ));
            }
        }
        self.tree_locations = tree_locations;
        self.tree_entries = tree_entries;
        let default_expanded_keys = roots
            .iter()
            .map(|root| root.key.clone())
            .collect::<Vec<_>>();
        let selected_key = self
            .state
            .selected_entry
            .as_ref()
            .filter(|_| include_assets)
            .and_then(|entry| self.ui_key_for_entry(entry))
            .or_else(|| {
                self.state
                    .current_location
                    .as_ref()
                    .and_then(|location| self.ui_key_for_location(location))
            });
        let expanded_keys = if restore_exactly {
            self.state
                .expanded_source_locations
                .iter()
                .filter_map(|location| self.ui_key_for_location(location))
                .collect()
        } else if self.state.expanded_source_locations.is_empty() {
            if first_populated_build {
                default_expanded_keys
            } else {
                previous.expanded_keys
            }
        } else {
            self.state
                .expanded_source_locations
                .iter()
                .filter_map(|location| self.ui_key_for_location(location))
                .collect()
        };
        let tree = self.source_tree_mut();
        tree.set_roots(roots);
        tree.restore_state(&TreeViewState {
            selected_key,
            expanded_keys,
        });
    }

    pub(super) fn rebuild_asset_items(&mut self) {
        self.refresh_asset_semantics_context();
        let Some(location) = self.state.current_location.clone() else {
            self.asset_view_mut().set_items(Vec::new());
            return;
        };
        let items = self
            .sources
            .get(&location.source_id)
            .filter(|source| source.source.capabilities.browse)
            .map(|source| {
                source
                    .items
                    .values()
                    .filter(|item| item.parent_key.as_deref() == Some(location.entry_key.as_str()))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let selected_key = self
            .state
            .selected_entry
            .as_ref()
            .filter(|entry| entry.source_id == location.source_id)
            .map(|entry| entry.entry_key.clone());
        let mode = self.state.view_mode;
        let selected_keys = self
            .state
            .selected_entries
            .iter()
            .filter(|entry| entry.source_id == location.source_id)
            .map(|entry| entry.entry_key.clone())
            .collect::<Vec<_>>();
        let asset = self.asset_view_mut();
        asset.set_items(items);
        asset.set_mode(mode);
        if selected_keys.is_empty() {
            asset.set_selected_key(selected_key.as_deref());
        } else {
            asset.set_selected_keys(selected_keys, selected_key.as_deref());
        }
    }

    fn refresh_asset_semantics_context(&mut self) {
        let context = self
            .state
            .current_location
            .as_ref()
            .and_then(|location| {
                self.sources.get(&location.source_id).map(|source| {
                    let roots = source
                        .items
                        .values()
                        .filter(|item| item.parent_key.is_none())
                        .map(|item| item.key.as_str())
                        .collect::<Vec<_>>();
                    format!(
                        "source:{:?}:roots:{roots:?}:generation:{}",
                        source.source.id, source.generation
                    )
                })
            })
            .unwrap_or_else(|| "unbound".into());
        if self.asset_view_mut().set_semantics_context(context) {
            self.context_menu.set_visible(false);
            self.context_target = None;
            self.context_entries.clear();
        }
    }

    pub(super) fn ui_key_for_location(&self, location: &ProjectBrowserLocation) -> Option<String> {
        self.tree_locations
            .iter()
            .find_map(|(key, candidate)| (candidate == location).then_some(key.clone()))
    }

    pub(super) fn ui_key_for_entry(&self, entry: &ProjectBrowserEntryRef) -> Option<String> {
        self.tree_entries
            .iter()
            .find_map(|(key, candidate)| (candidate == entry).then_some(key.clone()))
    }
}
