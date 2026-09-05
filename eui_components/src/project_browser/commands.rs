use super::*;

impl ProjectBrowser {
    pub fn begin_rename(&mut self, entry: ProjectBrowserEntryRef) -> bool {
        if !self.entry_can_mutate(&entry, |item| item.capabilities.rename) {
            return false;
        }
        let Some(label) = self
            .sources
            .get(&entry.source_id)
            .and_then(|source| source.items.get(&entry.entry_key))
            .map(|item| item.label.clone())
        else {
            return false;
        };
        self.rename_input.set_text(label);
        self.rename_input.set_placeholder("输入新名称");
        self.rename_target = Some(entry);
        self.rename_was_focused = false;
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn finish_rename(&mut self) {
        self.rename_target = None;
        self.rename_was_focused = false;
        self.rename_input.set_text(String::new());
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn cancel_rename(&mut self) {
        self.finish_rename();
    }

    pub fn rename_target(&self) -> Option<&ProjectBrowserEntryRef> {
        self.rename_target.as_ref()
    }

    pub fn rename_input_id(&self) -> WidgetId {
        self.rename_input.id()
    }

    pub fn begin_selected_rename_action(&mut self) -> Option<ProjectBrowserAction> {
        let entry = self.state.selected_entry.clone()?;
        let key = entry.entry_key.clone();
        self.begin_rename(entry.clone())
            .then_some(ProjectBrowserAction::Explorer {
                source_id: entry.source_id,
                action: ProjectExplorerAction::BeginRename { key },
            })
    }

    pub fn selected_duplicate_action(&self) -> Option<ProjectBrowserAction> {
        let (source, item) = self.selected_item()?;
        (source.source.capabilities.mutate
            && item.capabilities.duplicate
            && !matches!(item.kind, ProjectExplorerItemKind::Folder))
        .then(|| {
            self.wrap_explorer(ProjectExplorerAction::Duplicate {
                key: item.key.clone(),
            })
        })
    }

    pub fn request_selected_delete_action(&mut self) -> Option<ProjectBrowserAction> {
        let entry = self.state.selected_entry.clone()?;
        if !self.entry_can_mutate(&entry, |item| item.capabilities.delete) {
            return None;
        }
        let confirmed = self.pending_delete.as_ref() == Some(&entry);
        self.pending_delete = (!confirmed).then_some(entry.clone());
        self.dirty = true;
        Some(ProjectBrowserAction::Explorer {
            source_id: entry.source_id,
            action: if confirmed {
                ProjectExplorerAction::DeleteConfirmed {
                    key: entry.entry_key,
                }
            } else {
                ProjectExplorerAction::DeleteImpactRequested {
                    key: entry.entry_key,
                }
            },
        })
    }

    pub fn begin_drag(&mut self) -> bool {
        let entries = if self.state.selected_entries.is_empty() {
            self.state.selected_entry.clone().into_iter().collect()
        } else {
            self.state.selected_entries.clone()
        };
        let Some(source_id) = entries.first().map(|entry| entry.source_id.as_str()) else {
            self.drag_entries.clear();
            return false;
        };
        let Some(source) = self.sources.get(source_id) else {
            self.drag_entries.clear();
            return false;
        };
        let allowed = source.source.capabilities.browse
            && (source.source.capabilities.mutate || source.source.capabilities.instantiate)
            && entries
                .iter()
                .all(|entry| entry.source_id == source_id && self.valid_entry(entry));
        if !allowed {
            self.drag_entries.clear();
            return false;
        }
        self.drag_entries = entries;
        true
    }

    pub fn cancel_drag(&mut self) {
        self.drag_entries.clear();
    }

    pub fn drag_payload(&self) -> &[ProjectBrowserEntryRef] {
        &self.drag_entries
    }

    pub fn drag_source(&self) -> Option<&ProjectBrowserSource> {
        let source_id = &self.drag_entries.first()?.source_id;
        self.source(source_id)
    }

    pub fn drop_on(
        &mut self,
        destination_key: impl Into<String>,
        copy: bool,
    ) -> Option<ProjectBrowserAction> {
        let location = self.state.current_location.as_ref()?;
        let source = self.sources.get(&location.source_id)?;
        if !source.source.capabilities.browse
            || !source.source.capabilities.mutate
            || self.drag_entries.is_empty()
            || self
                .drag_entries
                .iter()
                .any(|entry| entry.source_id != location.source_id)
        {
            return None;
        }
        let destination_key = destination_key.into();
        let destination = source.items.get(&destination_key)?;
        if !matches!(
            destination.kind,
            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
        ) {
            return None;
        }
        if self.drag_entries.iter().any(|entry| {
            entry.entry_key == destination_key
                || is_descendant_of(&source.items, &destination_key, &entry.entry_key)
        }) {
            return None;
        }
        let keys = std::mem::take(&mut self.drag_entries)
            .into_iter()
            .map(|entry| entry.entry_key)
            .collect();
        Some(ProjectBrowserAction::Explorer {
            source_id: location.source_id.clone(),
            action: ProjectExplorerAction::DropEntries {
                keys,
                destination_key,
                copy,
            },
        })
    }

    pub fn import_files(
        &self,
        files: Vec<ProjectExplorerImportFile>,
    ) -> Option<ProjectBrowserAction> {
        let location = self.state.current_location.as_ref()?;
        let source = self.sources.get(&location.source_id)?;
        (source.source.capabilities.browse
            && source.source.capabilities.import
            && !files.is_empty())
        .then(|| ProjectBrowserAction::Explorer {
            source_id: location.source_id.clone(),
            action: ProjectExplorerAction::ImportFiles {
                destination_key: location.entry_key.clone(),
                files,
            },
        })
    }

    pub(super) fn wrap_explorer(&self, action: ProjectExplorerAction) -> ProjectBrowserAction {
        ProjectBrowserAction::Explorer {
            source_id: self
                .state
                .selected_entry
                .as_ref()
                .map(|entry| entry.source_id.clone())
                .or_else(|| {
                    self.state
                        .current_location
                        .as_ref()
                        .map(|location| location.source_id.clone())
                })
                .unwrap_or_else(|| DEFAULT_SOURCE_ID.into()),
            action,
        }
    }

    pub fn actions_from_ui(&mut self, action: &UiAction) -> Vec<ProjectBrowserAction> {
        if action.source == self.rename_input.id() {
            if action.kind == UiActionKind::Cancelled {
                self.cancel_rename();
                return vec![ProjectBrowserAction::StateChanged];
            }
            if action.kind == UiActionKind::Submitted {
                let Some(target) = self.rename_target.clone() else {
                    return Vec::new();
                };
                let UiActionValue::Text(name) = &action.value else {
                    return Vec::new();
                };
                if name.trim().is_empty() {
                    return Vec::new();
                }
                return vec![
                    ProjectBrowserAction::Explorer {
                        source_id: target.source_id,
                        action: ProjectExplorerAction::CommitRename {
                            key: target.entry_key,
                            name: name.clone(),
                        },
                    },
                    ProjectBrowserAction::StateChanged,
                ];
            }
        }
        if action.source == self.context_menu.id() && action.kind == UiActionKind::SelectionChanged
        {
            let target = self.context_target.take();
            let selected = match &action.value {
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::StableId(id)),
                    ..
                } => Some(*id),
                _ => None,
            };
            self.context_menu.set_visible(false);
            let Some(target) = target else {
                return Vec::new();
            };
            self.state.selected_entry = Some(target.clone());
            self.state.selected_entries = vec![target.clone()];
            if selected == Some(self.context_rename) {
                let key = target.entry_key.clone();
                return if self.begin_rename(target.clone()) {
                    vec![
                        ProjectBrowserAction::Explorer {
                            source_id: target.source_id,
                            action: ProjectExplorerAction::BeginRename { key },
                        },
                        ProjectBrowserAction::StateChanged,
                    ]
                } else {
                    Vec::new()
                };
            }
            if selected == Some(self.context_delete) {
                return self
                    .request_selected_delete_action()
                    .into_iter()
                    .chain(std::iter::once(ProjectBrowserAction::StateChanged))
                    .collect();
            }
            return Vec::new();
        }
        if action.source == self.source_tree().id() {
            let Some(ui_key) = selection_key(&action.value) else {
                return Vec::new();
            };
            let Some(entry) = self.tree_entries.get(&ui_key).cloned() else {
                return Vec::new();
            };
            let Some(source) = self.sources.get(&entry.source_id) else {
                return Vec::new();
            };
            if !source.source.capabilities.browse {
                return Vec::new();
            }
            let Some(item) = source.items.get(&entry.entry_key).cloned() else {
                return Vec::new();
            };
            if !item.capabilities.select {
                return Vec::new();
            }
            let location = matches!(
                item.kind,
                ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
            )
            .then(|| ProjectBrowserLocation {
                source_id: entry.source_id.clone(),
                entry_key: entry.entry_key.clone(),
            });
            match action.kind {
                UiActionKind::SelectionChanged => {
                    let changed = if let Some(location) = location {
                        self.navigate_to(location)
                    } else {
                        self.state.selected_entry = Some(entry.clone());
                        self.state.selected_entries = vec![entry.clone()];
                        self.reconcile_transient_targets_with_selection();
                        self.dirty = true;
                        true
                    };
                    let mut actions = vec![ProjectBrowserAction::Explorer {
                        source_id: entry.source_id,
                        action: ProjectExplorerAction::Select {
                            key: entry.entry_key,
                        },
                    }];
                    if changed {
                        actions.push(ProjectBrowserAction::StateChanged);
                    }
                    return actions;
                }
                UiActionKind::Activated if location.is_some() => {
                    let location = location.expect("location was checked");
                    let changed = self.navigate_to(location.clone());
                    let mut actions = vec![ProjectBrowserAction::Explorer {
                        source_id: location.source_id,
                        action: ProjectExplorerAction::Select {
                            key: location.entry_key,
                        },
                    }];
                    if changed {
                        actions.push(ProjectBrowserAction::StateChanged);
                    }
                    return actions;
                }
                UiActionKind::Activated if item.capabilities.open => {
                    self.state.selected_entry = Some(entry.clone());
                    self.state.selected_entries = vec![entry.clone()];
                    self.reconcile_transient_targets_with_selection();
                    return vec![
                        ProjectBrowserAction::Explorer {
                            source_id: entry.source_id,
                            action: ProjectExplorerAction::OpenPinned {
                                key: entry.entry_key,
                            },
                        },
                        ProjectBrowserAction::StateChanged,
                    ];
                }
                UiActionKind::ContextRequested if item.capabilities.context_menu => {
                    self.state.selected_entry = Some(entry.clone());
                    self.state.selected_entries = vec![entry.clone()];
                    self.reconcile_transient_targets_with_selection();
                    let position = self
                        .context_pointer
                        .take()
                        .unwrap_or(self.bounds.min + Vec2::new(24.0, 24.0));
                    self.open_context_menu(entry.clone(), position);
                    return vec![
                        ProjectBrowserAction::Explorer {
                            source_id: entry.source_id,
                            action: ProjectExplorerAction::ContextRequested {
                                key: entry.entry_key,
                            },
                        },
                        ProjectBrowserAction::StateChanged,
                    ];
                }
                UiActionKind::Expanded | UiActionKind::Collapsed => {
                    let Some(location) = location else {
                        return Vec::new();
                    };
                    let tree_state = self.source_tree().state();
                    self.state.expanded_source_locations = tree_state
                        .expanded_keys
                        .iter()
                        .filter_map(|key| self.tree_locations.get(key).cloned())
                        .collect();
                    return vec![
                        ProjectBrowserAction::Explorer {
                            source_id: location.source_id,
                            action: if action.kind == UiActionKind::Expanded {
                                ProjectExplorerAction::Expanded {
                                    key: location.entry_key,
                                }
                            } else {
                                ProjectExplorerAction::Collapsed {
                                    key: location.entry_key,
                                }
                            },
                        },
                        ProjectBrowserAction::StateChanged,
                    ];
                }
                _ => return Vec::new(),
            }
        }
        if action.source == self.asset_view().id() {
            let Some(key) = selection_key(&action.value) else {
                return Vec::new();
            };
            let Some(location) = self.state.current_location.clone() else {
                return Vec::new();
            };
            let Some(source) = self.sources.get(&location.source_id) else {
                return Vec::new();
            };
            if !source.source.capabilities.browse {
                return Vec::new();
            }
            let Some(item) = source.items.get(&key).cloned() else {
                return Vec::new();
            };
            if !item.capabilities.select {
                return Vec::new();
            }
            let primary = ProjectBrowserEntryRef {
                source_id: location.source_id.clone(),
                entry_key: key.clone(),
            };
            self.state.selected_entry = Some(primary.clone());
            self.state.selected_entries = self
                .asset_view()
                .selected_keys
                .iter()
                .map(|entry_key| ProjectBrowserEntryRef {
                    source_id: location.source_id.clone(),
                    entry_key: entry_key.clone(),
                })
                .collect();
            if !self.state.selected_entries.contains(&primary) {
                self.state.selected_entries.push(primary);
            }
            let selected_keys = self
                .state
                .selected_entries
                .iter()
                .map(|entry| entry.entry_key.clone())
                .collect::<Vec<_>>();
            self.asset_view_mut()
                .set_selected_keys(selected_keys, Some(&key));
            if action.kind == UiActionKind::SelectionChanged {
                let view = self.asset_view();
                if let Some(bounds) = view
                    .items
                    .iter()
                    .position(|item| item.key == key)
                    .and_then(|index| view.item_bounds(index))
                {
                    let viewport = self.asset_scroll.viewport_rect();
                    let delta = if bounds.min.y < viewport.min.y {
                        bounds.min.y - viewport.min.y
                    } else if bounds.max.y > viewport.max.y {
                        bounds.max.y - viewport.max.y
                    } else {
                        0.0
                    };
                    if delta != 0.0 {
                        let offset = self.asset_scroll.scroll_offset();
                        self.asset_scroll
                            .set_scroll_offset(offset + Vec2::new(0.0, delta));
                        self.layout_dirty = true;
                    }
                }
            }
            self.reconcile_transient_targets_with_selection();
            return match action.kind {
                UiActionKind::SelectionChanged => vec![
                    ProjectBrowserAction::Explorer {
                        source_id: location.source_id,
                        action: ProjectExplorerAction::Select { key },
                    },
                    ProjectBrowserAction::StateChanged,
                ],
                UiActionKind::Activated
                    if matches!(
                        item.kind,
                        ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                    ) =>
                {
                    let destination = ProjectBrowserLocation {
                        source_id: location.source_id.clone(),
                        entry_key: key.clone(),
                    };
                    let changed = self.navigate_to(destination);
                    let mut actions = vec![ProjectBrowserAction::Explorer {
                        source_id: location.source_id,
                        action: ProjectExplorerAction::Select { key },
                    }];
                    if changed {
                        actions.push(ProjectBrowserAction::StateChanged);
                    }
                    actions
                }
                UiActionKind::Activated if item.capabilities.open => vec![
                    ProjectBrowserAction::Explorer {
                        source_id: location.source_id,
                        action: ProjectExplorerAction::OpenPinned { key },
                    },
                    ProjectBrowserAction::StateChanged,
                ],
                UiActionKind::ContextRequested if item.capabilities.context_menu => {
                    let entry = ProjectBrowserEntryRef {
                        source_id: location.source_id.clone(),
                        entry_key: key.clone(),
                    };
                    let position = self
                        .context_pointer
                        .take()
                        .unwrap_or(self.bounds.min + Vec2::new(24.0, 24.0));
                    self.open_context_menu(entry, position);
                    vec![
                        ProjectBrowserAction::Explorer {
                            source_id: location.source_id,
                            action: ProjectExplorerAction::ContextRequested { key },
                        },
                        ProjectBrowserAction::StateChanged,
                    ]
                }
                _ => Vec::new(),
            };
        }
        if action.source == self.id {
            if action.kind == UiActionKind::SelectionChanged
                && let Some(key) = selection_key(&action.value)
                && let Some(location) = self.state.current_location.as_ref()
                && location.entry_key == key
            {
                return vec![
                    ProjectBrowserAction::Explorer {
                        source_id: location.source_id.clone(),
                        action: ProjectExplorerAction::Select { key },
                    },
                    ProjectBrowserAction::StateChanged,
                ];
            }
            if action.kind == UiActionKind::ViewChanged
                && let UiActionValue::Bool(maximized) = &action.value
            {
                return vec![ProjectBrowserAction::MaximizeRequested {
                    maximized: *maximized,
                }];
            }
            if action.kind == UiActionKind::Activated
                && matches!(&action.value, UiActionValue::Text(value) if value == "refresh")
            {
                return self
                    .state
                    .current_location
                    .as_ref()
                    .map(|location| ProjectBrowserAction::Explorer {
                        source_id: location.source_id.clone(),
                        action: ProjectExplorerAction::Refresh,
                    })
                    .into_iter()
                    .collect();
            }
            if action.kind == UiActionKind::ViewChanged {
                return vec![ProjectBrowserAction::StateChanged];
            }
        }
        Vec::new()
    }

    pub(super) fn open_context_menu(&mut self, target: ProjectBrowserEntryRef, position: Vec2) {
        let (rename_enabled, delete_enabled) = self
            .sources
            .get(&target.source_id)
            .and_then(|source| {
                source.items.get(&target.entry_key).map(|item| {
                    (
                        source.source.capabilities.mutate && item.capabilities.rename,
                        source.source.capabilities.mutate && item.capabilities.delete,
                    )
                })
            })
            .unwrap_or((false, false));
        for item in self.context_menu.items_mut() {
            if item.id == self.context_rename {
                item.enabled = rename_enabled;
                item.label = "重命名".into();
            } else if item.id == self.context_delete {
                item.enabled = delete_enabled;
                item.label = if self.pending_delete.as_ref() == Some(&target) {
                    "确认删除"
                } else {
                    "删除"
                }
                .into();
            }
        }
        self.context_target = Some(target);
        let preferred = self.context_menu.preferred_size();
        let origin = Vec2::new(
            position.x.clamp(
                self.bounds.min.x,
                (self.bounds.max.x - preferred.x).max(self.bounds.min.x),
            ),
            position.y.clamp(
                self.bounds.min.y,
                (self.bounds.max.y - preferred.y).max(self.bounds.min.y),
            ),
        );
        self.context_menu.layout(origin, preferred);
        self.context_menu.set_visible(true);
        self.dirty = true;
    }
}
