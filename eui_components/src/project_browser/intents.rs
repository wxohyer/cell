use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EntryGesture {
    SelectionChanged,
    Activated,
    ContextRequested,
    Expanded,
    Collapsed,
}

impl EntryGesture {
    fn from_ui(kind: UiActionKind) -> Option<Self> {
        match kind {
            UiActionKind::SelectionChanged => Some(Self::SelectionChanged),
            UiActionKind::Activated => Some(Self::Activated),
            UiActionKind::ContextRequested => Some(Self::ContextRequested),
            UiActionKind::Expanded => Some(Self::Expanded),
            UiActionKind::Collapsed => Some(Self::Collapsed),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ContextCommand {
    Create(ProjectBrowserAssetTemplate),
    CreateFolder,
    Import3d,
    ImportAudio,
    ImportEffect,
    ImportPackage,
    ExportPackage,
    RevealInFileManager,
    Rename,
    Delete,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum BrowserIntent {
    LocationContextRequested(ProjectBrowserLocation),
    CancelRename,
    SubmitRename {
        target: ProjectBrowserEntryRef,
        name: String,
    },
    ContextCommand {
        target: Option<ProjectBrowserEntryRef>,
        entries: Vec<ProjectBrowserEntryRef>,
        command: Option<ContextCommand>,
    },
    TreeEntry {
        entry: ProjectBrowserEntryRef,
        gesture: EntryGesture,
        expanded: Vec<ProjectBrowserLocation>,
    },
    AssetEntry {
        entry: ProjectBrowserEntryRef,
        gesture: EntryGesture,
        selected: Vec<ProjectBrowserEntryRef>,
    },
    NavigateBreadcrumb(ProjectBrowserLocation),
    LocationSelected(ProjectBrowserLocation),
    Maximize(bool),
    Refresh,
    SplitterResized(f32),
    StateChanged,
}

impl ProjectBrowser {
    /// Decode widget IDs and values without changing browser state.
    pub(super) fn intent_from_ui(&self, action: &UiAction) -> Option<BrowserIntent> {
        if action.source == self.id && action.kind == UiActionKind::ContextRequested {
            let location = self.model.state.current_location.as_ref()?;
            return (selection_key(&action.value)? == location.entry_key)
                .then(|| BrowserIntent::LocationContextRequested(location.clone()));
        }
        if action.source == self.panes.breadcrumb.id() && action.kind == UiActionKind::Activated {
            let key = selection_key(&action.value)?;
            // Resolve only against the current path, never a stale positional index.
            return self
                .current_breadcrumbs()
                .into_iter()
                .find_map(|(location, _)| {
                    (tree_ui_key(&location.source_id, &location.entry_key) == key)
                        .then_some(BrowserIntent::NavigateBreadcrumb(location))
                });
        }
        if action.source == self.rename.input.id() {
            return match (&action.kind, &action.value) {
                (UiActionKind::Cancelled, _) => Some(BrowserIntent::CancelRename),
                (UiActionKind::Submitted, UiActionValue::Text(name)) => {
                    Some(BrowserIntent::SubmitRename {
                        target: self.rename.target.clone()?,
                        name: name.clone(),
                    })
                }
                _ => None,
            };
        }
        if action.source == self.context.menu.id() && action.kind == UiActionKind::SelectionChanged
        {
            let selected = match &action.value {
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::StableId(id)),
                    ..
                } => Some(*id),
                _ => None,
            };
            let create = self
                .context.create_items
                .iter()
                .position(|id| Some(*id) == selected)
                .map(|index| ProjectBrowserAssetTemplate::ALL[index]);
            let command = if let Some(template) = create {
                Some(ContextCommand::Create(template))
            } else if selected == Some(self.context.create_folder) {
                Some(ContextCommand::CreateFolder)
            } else if selected == Some(self.context.import_3d) {
                Some(ContextCommand::Import3d)
            } else if selected == Some(self.context.import_audio) {
                Some(ContextCommand::ImportAudio)
            } else if selected == Some(self.context.import_effect) {
                Some(ContextCommand::ImportEffect)
            } else if selected == Some(self.context.import_package) {
                Some(ContextCommand::ImportPackage)
            } else if selected == Some(self.context.export_package) {
                Some(ContextCommand::ExportPackage)
            } else if selected == Some(self.context.reveal) {
                Some(ContextCommand::RevealInFileManager)
            } else if selected == Some(self.context.rename) {
                Some(ContextCommand::Rename)
            } else if selected == Some(self.context.delete) {
                Some(ContextCommand::Delete)
            } else {
                None
            };
            return Some(BrowserIntent::ContextCommand {
                target: self.context.target.clone(),
                entries: self.context.entries.clone(),
                command,
            });
        }
        if action.source == self.source_tree().id() {
            let entry = self
                .model.tree_entries
                .get(&selection_key(&action.value)?)?
                .clone();
            return Some(BrowserIntent::TreeEntry {
                entry,
                gesture: EntryGesture::from_ui(action.kind)?,
                expanded: self
                    .source_tree()
                    .state()
                    .expanded_keys
                    .iter()
                    .filter_map(|key| self.model.tree_locations.get(key).cloned())
                    .collect(),
            });
        }
        if action.source == self.asset_view().id() {
            let source_id = self.model.state.current_location.as_ref()?.source_id.clone();
            return Some(BrowserIntent::AssetEntry {
                entry: ProjectBrowserEntryRef {
                    source_id: source_id.clone(),
                    entry_key: selection_key(&action.value)?,
                },
                gesture: EntryGesture::from_ui(action.kind)?,
                selected: self
                    .asset_view()
                    .selected_keys
                    .iter()
                    .map(|entry_key| ProjectBrowserEntryRef {
                        source_id: source_id.clone(),
                        entry_key: entry_key.clone(),
                    })
                    .collect(),
            });
        }
        if action.source == self.panes.splitter.id()
            && action.kind == UiActionKind::Completed
            && let UiActionValue::Splitter { sizes, .. } = &action.value
            && let Some(&width) = sizes.first()
        {
            return Some(BrowserIntent::SplitterResized(width));
        }
        if action.source == self.id {
            return match (&action.kind, &action.value) {
                (UiActionKind::SelectionChanged, _) => {
                    let location = self.model.state.current_location.as_ref()?;
                    (location.entry_key == selection_key(&action.value)?)
                        .then(|| BrowserIntent::LocationSelected(location.clone()))
                }
                (UiActionKind::ViewChanged, UiActionValue::Bool(maximized)) => {
                    Some(BrowserIntent::Maximize(*maximized))
                }
                (UiActionKind::Activated, UiActionValue::Text(value)) if value == "refresh" => {
                    Some(BrowserIntent::Refresh)
                }
                (UiActionKind::ViewChanged, _) => Some(BrowserIntent::StateChanged),
                _ => None,
            };
        }
        None
    }
}
