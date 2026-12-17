use super::intents::{BrowserIntent, ContextCommand, EntryGesture};
use super::*;

impl ProjectBrowser {
    /// Apply a semantic input and return effects for the application boundary.
    /// Entry identities are revalidated here, never trusted merely because a widget emitted them.
    pub(super) fn reduce_intent(&mut self, intent: BrowserIntent) -> Vec<ProjectBrowserAction> {
        match intent {
            BrowserIntent::LocationContextRequested(location) => {
                if self.model.state.current_location.as_ref() != Some(&location) {
                    return Vec::new();
                }
                let target = ProjectBrowserEntryRef {
                    source_id: location.source_id,
                    entry_key: location.entry_key,
                };
                if !self.valid_entry(&target) || self.body_message().is_some() {
                    return Vec::new();
                }
                self.cancel_rename();
                self.panes.active_pane = BrowserPane::Assets;
                let position = self.context.pointer.take().unwrap_or(self.geometry.asset_bounds.min);
                self.open_context_menu(target, position);
                Vec::new()
            }
            BrowserIntent::CancelRename => {
                self.cancel_rename();
                vec![ProjectBrowserAction::StateChanged]
            }
            BrowserIntent::SubmitRename { target, name } => {
                if self.rename.target.as_ref() != Some(&target)
                    || !self.entry_can_mutate(&target, |item| item.capabilities.rename)
                    || name.trim().is_empty()
                {
                    return Vec::new();
                }
                vec![
                    ProjectBrowserAction::Explorer {
                        source_id: target.source_id,
                        action: ProjectExplorerAction::CommitRename {
                            key: target.entry_key,
                            name,
                        },
                    },
                    ProjectBrowserAction::StateChanged,
                ]
            }
            BrowserIntent::ContextCommand {
                target,
                entries,
                command,
            } => {
                self.context.target = None;
                self.context.entries.clear();
                self.context.menu.set_visible(false);
                let Some(target) = target.filter(|entry| self.valid_entry(entry)) else {
                    return Vec::new();
                };
                if command == Some(ContextCommand::ExportPackage) {
                    return if entries.contains(&target) && self.package_export_allowed(&entries) {
                        vec![ProjectBrowserAction::ExportPackage { entries }]
                    } else {
                        Vec::new()
                    };
                }
                if command == Some(ContextCommand::RevealInFileManager) {
                    return self.file_manager_action(&target).into_iter().collect();
                }
                if let Some(ContextCommand::Create(template)) = command
                    && self
                        .creation_disabled_reason(&target.source_id, template)
                        .is_some()
                {
                    return Vec::new();
                }
                self.model.state.selected_entry = Some(target.clone());
                self.model.state.selected_entries = vec![target.clone()];
                match command {
                    Some(ContextCommand::Create(template))
                        if self
                            .creation_disabled_reason(&target.source_id, template)
                            .is_none() =>
                    {
                        self.creation_destination(&target)
                            .map(|destination| ProjectBrowserAction::CreateAsset {
                                destination,
                                template,
                            })
                            .into_iter()
                            .collect()
                    }
                    Some(ContextCommand::CreateFolder) => self
                        .creation_destination(&target)
                        .map(|destination| ProjectBrowserAction::Explorer {
                            source_id: destination.source_id,
                            action: ProjectExplorerAction::CreateFolder {
                                parent_key: destination.entry_key,
                            },
                        })
                        .into_iter()
                        .collect(),
                    Some(ContextCommand::ImportPackage) => self
                        .file_import_destination(&target)
                        .map(|destination| ProjectBrowserAction::ImportPackage { destination })
                        .into_iter()
                        .collect(),
                    Some(ContextCommand::ImportAudio) => self
                        .file_import_destination(&target)
                        .map(|destination| ProjectBrowserAction::ImportAudio { destination })
                        .into_iter()
                        .collect(),
                    Some(ContextCommand::ImportEffect) => self
                        .file_import_destination(&target)
                        .map(|destination| ProjectBrowserAction::ImportEffect { destination })
                        .into_iter()
                        .collect(),
                    Some(ContextCommand::Import3d)
                        if self.entry_can_mutate(&target, |item| {
                            matches!(item.kind, ProjectExplorerItemKind::Folder)
                        }) && self
                            .model.sources
                            .get(&target.source_id)
                            .is_some_and(|source| source.source.capabilities.import) =>
                    {
                        vec![ProjectBrowserAction::Import3d {
                            destination: target,
                        }]
                    }
                    Some(ContextCommand::Rename) if self.begin_rename(target.clone()) => vec![
                        ProjectBrowserAction::Explorer {
                            source_id: target.source_id,
                            action: ProjectExplorerAction::BeginRename {
                                key: target.entry_key,
                            },
                        },
                        ProjectBrowserAction::StateChanged,
                    ],
                    Some(ContextCommand::Delete) => self
                        .request_selected_delete_action()
                        .into_iter()
                        .chain(std::iter::once(ProjectBrowserAction::StateChanged))
                        .collect(),
                    _ => Vec::new(),
                }
            }
            BrowserIntent::TreeEntry {
                entry,
                gesture,
                expanded,
            } => self.reduce_tree_entry(entry, gesture, expanded),
            BrowserIntent::AssetEntry {
                entry,
                gesture,
                selected,
            } => self.reduce_asset_entry(entry, gesture, selected),
            BrowserIntent::NavigateBreadcrumb(location) => {
                if !self
                    .current_breadcrumbs()
                    .iter()
                    .any(|(current, _)| current == &location)
                    || !self.navigate_to(location.clone())
                {
                    return Vec::new();
                }
                self.reduce_intent(BrowserIntent::LocationSelected(location))
            }
            BrowserIntent::LocationSelected(location) => {
                if self.model.state.current_location.as_ref() != Some(&location) {
                    return Vec::new();
                }
                vec![
                    ProjectBrowserAction::Explorer {
                        source_id: location.source_id,
                        action: ProjectExplorerAction::Select {
                            key: location.entry_key,
                        },
                    },
                    ProjectBrowserAction::StateChanged,
                ]
            }
            BrowserIntent::Maximize(maximized) => {
                vec![ProjectBrowserAction::MaximizeRequested { maximized }]
            }
            BrowserIntent::Refresh => self
                .model.state
                .current_location
                .as_ref()
                .map(|location| ProjectBrowserAction::Explorer {
                    source_id: location.source_id.clone(),
                    action: ProjectExplorerAction::Refresh,
                })
                .into_iter()
                .collect(),
            BrowserIntent::SplitterResized(width) => {
                if !self.model.state.source_tree_visible
                    || !self.model.state.asset_view_visible
                    || !width.is_finite()
                {
                    return Vec::new();
                }
                let changed = self
                    .model
                    .state
                    .source_width
                    .is_none_or(|previous| (previous - width).abs() > f32::EPSILON);
                self.model.state.source_width = Some(width);
                if changed {
                    self.dirty = true;
                    vec![ProjectBrowserAction::StateChanged]
                } else {
                    Vec::new()
                }
            }
            BrowserIntent::StateChanged => vec![ProjectBrowserAction::StateChanged],
        }
    }

    fn reduce_tree_entry(
        &mut self,
        entry: ProjectBrowserEntryRef,
        gesture: EntryGesture,
        expanded: Vec<ProjectBrowserLocation>,
    ) -> Vec<ProjectBrowserAction> {
        let Some(source) = self.model.sources.get(&entry.source_id) else {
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
        self.panes.active_pane = BrowserPane::SourceTree;
        match gesture {
            EntryGesture::SelectionChanged => {
                let changed = if let Some(location) = location {
                    self.navigate_to(location)
                } else {
                    self.model.state.selected_entry = Some(entry.clone());
                    self.model.state.selected_entries = vec![entry.clone()];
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
                actions
            }
            EntryGesture::Activated if location.is_some() => {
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
                actions
            }
            EntryGesture::Activated if item.capabilities.open => {
                self.model.state.selected_entry = Some(entry.clone());
                self.model.state.selected_entries = vec![entry.clone()];
                self.reconcile_transient_targets_with_selection();
                vec![
                    ProjectBrowserAction::Explorer {
                        source_id: entry.source_id,
                        action: ProjectExplorerAction::OpenPinned {
                            key: entry.entry_key,
                        },
                    },
                    ProjectBrowserAction::StateChanged,
                ]
            }
            EntryGesture::ContextRequested if item.capabilities.context_menu => {
                self.model.state.selected_entry = Some(entry.clone());
                self.model.state.selected_entries = vec![entry.clone()];
                self.reconcile_transient_targets_with_selection();
                let position = self
                    .context.pointer
                    .take()
                    .unwrap_or(self.geometry.bounds.min + Vec2::new(24.0, 24.0));
                self.open_context_menu(entry.clone(), position);
                vec![
                    ProjectBrowserAction::Explorer {
                        source_id: entry.source_id,
                        action: ProjectExplorerAction::ContextRequested {
                            key: entry.entry_key,
                        },
                    },
                    ProjectBrowserAction::StateChanged,
                ]
            }
            EntryGesture::Expanded | EntryGesture::Collapsed => {
                let Some(location) = location else {
                    return Vec::new();
                };
                self.model.state.expanded_source_locations = expanded;
                vec![
                    ProjectBrowserAction::Explorer {
                        source_id: location.source_id,
                        action: if gesture == EntryGesture::Expanded {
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
                ]
            }
            _ => Vec::new(),
        }
    }

    fn reduce_asset_entry(
        &mut self,
        entry: ProjectBrowserEntryRef,
        gesture: EntryGesture,
        selected: Vec<ProjectBrowserEntryRef>,
    ) -> Vec<ProjectBrowserAction> {
        let Some(location) = self.model.state.current_location.clone() else {
            return Vec::new();
        };
        if entry.source_id != location.source_id {
            return Vec::new();
        }
        let key = entry.entry_key;
        let selected = selected
            .into_iter()
            .filter(|candidate| {
                candidate.source_id == location.source_id && self.valid_entry(candidate)
            })
            .collect();
        let Some(source) = self.model.sources.get(&location.source_id) else {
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
        self.panes.active_pane = BrowserPane::Assets;
        self.model.state.selected_entry = Some(primary.clone());
        self.model.state.selected_entries = selected;
        if !self.model.state.selected_entries.contains(&primary) {
            self.model.state.selected_entries.push(primary);
        }
        let selected_keys = self
            .model.state
            .selected_entries
            .iter()
            .map(|entry| entry.entry_key.clone())
            .collect::<Vec<_>>();
        self.asset_view_mut()
            .set_selected_keys(selected_keys, Some(&key));
        if gesture == EntryGesture::SelectionChanged {
            let view = self.asset_view();
            if let Some(bounds) = view
                .items
                .iter()
                .position(|item| item.key == key)
                .and_then(|index| view.item_bounds(index))
            {
                let viewport = self.panes.asset_scroll().viewport_rect();
                let offset = self.panes.asset_scroll().scroll_offset();
                // ScrollView keeps item layout in content coordinates and translates it
                // for display. Compare the displayed item with the visible viewport.
                let top = bounds.min.y - offset.y;
                let bottom = bounds.max.y - offset.y;
                let delta = if top < viewport.min.y {
                    top - viewport.min.y
                } else if bottom > viewport.max.y {
                    bottom - viewport.max.y
                } else {
                    0.0
                };
                if delta != 0.0 {
                    self.panes.asset_scroll_mut()
                        .set_scroll_offset(offset + Vec2::new(0.0, delta));
                    self.layout_dirty = true;
                }
            }
        }
        self.reconcile_transient_targets_with_selection();
        match gesture {
            EntryGesture::SelectionChanged => vec![
                ProjectBrowserAction::Explorer {
                    source_id: location.source_id,
                    action: ProjectExplorerAction::Select { key },
                },
                ProjectBrowserAction::StateChanged,
            ],
            EntryGesture::Activated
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
            EntryGesture::Activated if item.capabilities.open => vec![
                ProjectBrowserAction::Explorer {
                    source_id: location.source_id,
                    action: ProjectExplorerAction::OpenPinned { key },
                },
                ProjectBrowserAction::StateChanged,
            ],
            EntryGesture::ContextRequested if item.capabilities.context_menu => {
                let entry = ProjectBrowserEntryRef {
                    source_id: location.source_id.clone(),
                    entry_key: key.clone(),
                };
                let position = self
                    .context.pointer
                    .take()
                    .unwrap_or(self.geometry.bounds.min + Vec2::new(24.0, 24.0));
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
        }
    }
}
