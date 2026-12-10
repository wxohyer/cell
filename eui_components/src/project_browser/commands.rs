use super::*;

impl ProjectBrowser {
    pub fn creation_availability_matches(
        &self,
        source_id: &str,
        values: &[(ProjectBrowserAssetTemplate, Option<String>)],
    ) -> bool {
        self.model.creation_availability
            .get(source_id)
            .is_some_and(|current| {
                current.len() == values.len()
                    && values
                        .iter()
                        .all(|(key, value)| current.get(key) == Some(value))
            })
    }
    /// Host 提供当前来源的逐模板能力；不写入浏览器偏好，不参与作品授权。
    pub fn set_creation_availability(
        &mut self,
        source_id: &str,
        values: Vec<(ProjectBrowserAssetTemplate, Option<String>)>,
    ) {
        let next: BTreeMap<_, _> = values.into_iter().collect();
        if self.model.creation_availability.get(source_id) == Some(&next) {
            return;
        }
        self.model.creation_availability
            .insert(source_id.to_owned(), next);
        if self
            .context.target
            .as_ref()
            .is_some_and(|target| target.source_id == source_id)
        {
            self.context.menu.set_visible(false);
            self.context.target = None;
            self.context.entries.clear();
        }
        self.dirty = true;
    }
    pub(super) fn creation_disabled_reason(
        &self,
        source_id: &str,
        template: ProjectBrowserAssetTemplate,
    ) -> Option<&str> {
        self.model.creation_availability
            .get(source_id)
            .and_then(|states| {
                states
                    .get(&template)
                    .map_or(Some("尚未支持此资源"), |reason| reason.as_deref())
            })
    }
    /// A host supplies the platform label and session epoch, never a path.
    /// The capability is transient, outside serialized browser preferences.
    pub fn set_file_manager_host(
        &mut self,
        source_id: &str,
        label: Option<&str>,
        host_generation: u64,
    ) {
        let next = label.map(|label| (label.to_owned(), host_generation));
        if self.model.file_manager_hosts.get(source_id) == next.as_ref() {
            return;
        }
        if let Some(next) = next {
            self.model.file_manager_hosts.insert(source_id.to_owned(), next);
        } else {
            self.model.file_manager_hosts.remove(source_id);
        }
        if self
            .context.target
            .as_ref()
            .is_some_and(|target| target.source_id == source_id)
        {
            self.context.target = None;
            self.context.entries.clear();
            self.context.menu.set_visible(false);
        }
        self.dirty = true;
    }

    pub(super) fn file_manager_action(
        &self,
        target: &ProjectBrowserEntryRef,
    ) -> Option<ProjectBrowserAction> {
        let (_, host_generation) = self.model.file_manager_hosts.get(&target.source_id)?;
        let source = self.model.sources.get(&target.source_id)?;
        let item = source.items.get(&target.entry_key)?;
        if !source.source.capabilities.browse
            || !item.capabilities.select
            || !item.capabilities.context_menu
            || matches!(
                item.kind,
                ProjectExplorerItemKind::Loading | ProjectExplorerItemKind::Error
            )
        {
            return None;
        }
        let root = source
            .items
            .values()
            .find(|item| item.parent_key.is_none())?;
        Some(ProjectBrowserAction::RevealInFileManager {
            target: target.clone(),
            source_root: root.key.clone(),
            source_generation: source.generation,
            host_generation: *host_generation,
        })
    }

    pub fn begin_rename(&mut self, entry: ProjectBrowserEntryRef) -> bool {
        if !self.entry_can_mutate(&entry, |item| item.capabilities.rename) {
            return false;
        }
        if self.rename.target.as_ref() == Some(&entry) {
            return true;
        }
        let Some(label) = self
            .model.sources
            .get(&entry.source_id)
            .and_then(|source| source.items.get(&entry.entry_key))
            .map(|item| item.label.clone())
        else {
            return false;
        };
        self.finish_rename();
        self.cancel_drag();
        self.rename.pane = self.rename_pane_for_entry(&entry);
        self.rename.input.set_text(label);
        self.rename.input.select_all();
        self.rename.input.set_placeholder("输入新名称");
        self.rename.target = Some(entry);
        self.sync_rename_label_visibility();
        self.reveal_rename_target();
        self.rename.was_focused = false;
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn finish_rename(&mut self) {
        self.rename.target = None;
        self.source_tree_mut().set_inline_edit_key(None);
        let assets = self.asset_view_mut();
        if assets.editing_key.take().is_some() {
            assets.dirty = true;
        }
        self.rename.was_focused = false;
        self.rename.input.set_text(String::new());
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn cancel_rename(&mut self) {
        self.finish_rename();
    }

    pub fn rename_target(&self) -> Option<&ProjectBrowserEntryRef> {
        self.rename.target.as_ref()
    }

    pub fn rename_input_id(&self) -> WidgetId {
        self.rename.input.id()
    }

    pub fn begin_selected_rename_action(&mut self) -> Option<ProjectBrowserAction> {
        let entry = self.model.state.selected_entry.clone()?;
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
        let entry = self.model.state.selected_entry.clone()?;
        if !self.entry_can_mutate(&entry, |item| item.capabilities.delete) {
            return None;
        }
        Some(ProjectBrowserAction::Explorer {
            source_id: entry.source_id,
            action: ProjectExplorerAction::DeleteConfirmed {
                key: entry.entry_key,
            },
        })
    }

    pub fn begin_drag(&mut self) -> bool {
        if self.model.state.selected_entries.len() > crate::project_drag::MAX_DRAG_ENTRIES {
            self.cancel_drag();
            return false;
        }
        let entries = if self.model.state.selected_entries.is_empty() {
            self.model.state.selected_entry.clone().into_iter().collect()
        } else {
            self.model.state.selected_entries.clone()
        };
        let Some(source_id) = entries.first().map(|entry| entry.source_id.as_str()) else {
            self.drag_state.drag.entries.clear();
            return false;
        };
        let Some(source) = self.model.sources.get(source_id) else {
            self.drag_state.drag.entries.clear();
            return false;
        };
        let allowed = source.source.capabilities.browse
            && (source.source.capabilities.mutate || source.source.capabilities.instantiate)
            && entries
                .iter()
                .all(|entry| entry.source_id == source_id && self.valid_entry(entry));
        if !allowed {
            self.drag_state.drag.entries.clear();
            return false;
        }
        self.drag_state.drag.begin(entries)
    }

    pub fn cancel_drag(&mut self) {
        self.drag_state.drag.cancel();
        self.source_tree_mut().cancel_pointer_interaction();
        self.asset_view_mut().pressed_index = None;
        self.asset_view_mut().last_click = None;
        self.drag_state.internal_target = None;
        self.drag_state.external_target = None;
        self.dirty = true;
    }

    pub fn drag_payload(&self) -> &[ProjectBrowserEntryRef] {
        &self.drag_state.drag.entries
    }

    pub fn drag_source(&self) -> Option<&ProjectBrowserSource> {
        let source_id = &self.drag_state.drag.entries.first()?.source_id;
        self.source(source_id)
    }

    pub fn drop_on(
        &mut self,
        destination_key: impl Into<String>,
        copy: bool,
    ) -> Option<ProjectBrowserAction> {
        let location = self.model.state.current_location.as_ref()?;
        let source = self.model.sources.get(&location.source_id)?;
        if !source.source.capabilities.browse
            || !source.source.capabilities.mutate
            || self.drag_state.drag.entries.is_empty()
            || self
                .drag_state.drag
                .entries
                .iter()
                .any(|entry| !self.drag_entry_valid(entry))
            || self
                .drag_state.drag
                .entries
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
        if self.drag_state.drag.entries.iter().any(|entry| {
            entry.entry_key == destination_key
                || is_descendant_of(&source.items, &destination_key, &entry.entry_key)
        }) {
            return None;
        }
        let keys = std::mem::take(&mut self.drag_state.drag.entries)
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
        let location = self.model.state.current_location.as_ref()?;
        let source = self.model.sources.get(&location.source_id)?;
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
                .model.state
                .selected_entry
                .as_ref()
                .map(|entry| entry.source_id.clone())
                .or_else(|| {
                    self.model.state
                        .current_location
                        .as_ref()
                        .map(|location| location.source_id.clone())
                })
                .unwrap_or_else(|| DEFAULT_SOURCE_ID.into()),
            action,
        }
    }

    pub fn actions_from_ui(&mut self, action: &UiAction) -> Vec<ProjectBrowserAction> {
        if action.source == self.id {
            let index = self.drag_state.drag.pending.iter().position(|pending| {
                matches!((pending, action.kind, &action.value),
                    (ProjectBrowserAction::Explorer { action: ProjectExplorerAction::DropEntries { .. }, .. }, UiActionKind::Moved,
                        UiActionValue::Text(value)) if value == "browser_drop")
                    || matches!((pending, action.kind, &action.value),
                    (ProjectBrowserAction::Explorer { action: ProjectExplorerAction::DropOnTarget { .. }, .. }, UiActionKind::Custom,
                        UiActionValue::Text(value)) if value == "browser_external_drop")
            });
            if let Some(index) = index {
                return self.drag_state.drag.pending.remove(index).into_iter().collect();
            }
        }
        self.intent_from_ui(action)
            .map(|intent| self.reduce_intent(intent))
            .unwrap_or_default()
    }

    pub(super) fn package_import_destination(
        &self,
        target: &ProjectBrowserEntryRef,
    ) -> Option<ProjectBrowserEntryRef> {
        let source = self.model.sources.get(&target.source_id)?;
        if !source.source.capabilities.browse
            || !source.source.capabilities.mutate
            || !source.source.capabilities.import
        {
            return None;
        }
        let item = source.items.get(&target.entry_key)?;
        if !item.capabilities.select || !item.capabilities.context_menu {
            return None;
        }
        let key = match item.kind {
            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder => &item.key,
            ProjectExplorerItemKind::Loading | ProjectExplorerItemKind::Error => return None,
            _ => item.parent_key.as_ref()?,
        };
        let destination = source.items.get(key)?;
        matches!(
            destination.kind,
            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
        )
        .then(|| ProjectBrowserEntryRef {
            source_id: target.source_id.clone(),
            entry_key: key.clone(),
        })
    }

    pub(super) fn creation_destination(
        &self,
        target: &ProjectBrowserEntryRef,
    ) -> Option<ProjectBrowserEntryRef> {
        let source = self.model.sources.get(&target.source_id)?;
        if !source.source.capabilities.browse || !source.source.capabilities.mutate {
            return None;
        }
        let item = source.items.get(&target.entry_key)?;
        if !item.capabilities.select || !item.capabilities.context_menu {
            return None;
        }
        let key = match item.kind {
            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder => &item.key,
            ProjectExplorerItemKind::Loading | ProjectExplorerItemKind::Error => return None,
            _ => item.parent_key.as_ref()?,
        };
        let destination = source.items.get(key)?;
        (destination.capabilities.select
            && destination.capabilities.create
            && matches!(
                destination.kind,
                ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
            ))
        .then(|| ProjectBrowserEntryRef {
            source_id: target.source_id.clone(),
            entry_key: key.clone(),
        })
    }

    pub(super) fn package_export_allowed(&self, entries: &[ProjectBrowserEntryRef]) -> bool {
        let Some(first) = entries.first() else {
            return false;
        };
        if entries.len() > crate::project_drag::MAX_DRAG_ENTRIES {
            return false;
        }
        let Some(source) = self.model.sources.get(&first.source_id) else {
            return false;
        };
        source.source.capabilities.browse
            && entries.iter().all(|entry| {
                entry.source_id == first.source_id
                    && source.items.get(&entry.entry_key).is_some_and(|item| {
                        item.capabilities.select
                            && item.capabilities.context_menu
                            && !matches!(
                                item.kind,
                                ProjectExplorerItemKind::Loading | ProjectExplorerItemKind::Error
                            )
                    })
            })
    }

    pub(super) fn open_context_menu(&mut self, target: ProjectBrowserEntryRef, position: Vec2) {
        self.context.entries = if self.model.state.selected_entries.contains(&target) {
            self.model.state.selected_entries.clone()
        } else {
            vec![target.clone()]
        };
        let package_import_enabled = self.package_import_destination(&target).is_some();
        let create_enabled = self.creation_destination(&target).is_some();
        let package_export_enabled = self.package_export_allowed(&self.context.entries);
        let (import_enabled, rename_enabled, delete_enabled) = self
            .model.sources
            .get(&target.source_id)
            .and_then(|source| {
                source.items.get(&target.entry_key).map(|item| {
                    (
                        source.source.capabilities.browse
                            && source.source.capabilities.mutate
                            && source.source.capabilities.import
                            && matches!(item.kind, ProjectExplorerItemKind::Folder),
                        source.source.capabilities.mutate && item.capabilities.rename,
                        source.source.capabilities.mutate && item.capabilities.delete,
                    )
                })
            })
            .unwrap_or((false, false, false));
        // Only directories offer a 3D import action. Preserve the menu item identity so an
        // action cannot be mistaken for another entry when the menu is rebuilt.
        let mut import_item = ContextMenuItem::new("导入 3D 资源…");
        import_item.id = self.context.import_3d;
        let mut effect_import_item = ContextMenuItem::new("导入特效…");
        effect_import_item.id = self.context.import_effect;
        effect_import_item.enabled = package_import_enabled;
        let mut package_import_item = ContextMenuItem::new("导入资源包…");
        package_import_item.id = self.context.import_package;
        package_import_item.enabled = package_import_enabled;
        let mut package_export_item = ContextMenuItem::new("导出资源包…");
        package_export_item.id = self.context.export_package;
        package_export_item.enabled = package_export_enabled;
        let mut rename_item = ContextMenuItem::new("重命名");
        rename_item.id = self.context.rename;
        let mut delete_item = ContextMenuItem::new("删除");
        delete_item.id = self.context.delete;
        let mut menu_items = Vec::new();
        let children = ProjectBrowserAssetTemplate::ALL
            .into_iter()
            .zip(self.context.create_items)
            .map(|(template, id)| {
                let reason = self.creation_disabled_reason(&target.source_id, template);
                let mut item = ContextMenuItem::new(reason.map_or_else(
                    || template.label().into(),
                    |reason| format!("{}（{}）", template.label(), reason),
                ));
                let icon = match template {
                    ProjectBrowserAssetTemplate::Blueprint => {
                        item_kind_icon(&ProjectExplorerItemKind::Blueprint)
                    }
                    ProjectBrowserAssetTemplate::Ui => {
                        item_kind_icon(&ProjectExplorerItemKind::UiDocument)
                    }
                    ProjectBrowserAssetTemplate::Scene => {
                        item_kind_icon(&ProjectExplorerItemKind::Scene)
                    }
                    ProjectBrowserAssetTemplate::Prefab => {
                        item_kind_icon(&ProjectExplorerItemKind::Prefab)
                    }
                    ProjectBrowserAssetTemplate::RenderRecipe => {
                        IconRef::from_static("cell/resources/mesh-box")
                    }
                    ProjectBrowserAssetTemplate::ParticleSystem => {
                        IconRef::from_static("cell/resources/particle-effect")
                    }
                };
                item.id = id;
                item.enabled = create_enabled && reason.is_none();
                item.with_icon_ref(icon)
            });
        let mut folder = ContextMenuItem::new("创建目录")
            .with_icon_ref(item_kind_icon(&ProjectExplorerItemKind::Folder));
        folder.id = self.context.create_folder;
        folder.enabled = create_enabled;
        let children = children.chain(std::iter::once(folder));
        let mut create = ContextMenuItem::new("创建").with_children(children);
        create.id = self.context.create;
        create.enabled = create_enabled;
        menu_items.push(create);
        if import_enabled {
            menu_items.push(import_item);
        }
        menu_items.push(effect_import_item);
        menu_items.push(package_import_item);
        menu_items.push(package_export_item);
        if self.file_manager_action(&target).is_some() {
            let (label, _) = &self.model.file_manager_hosts[&target.source_id];
            let mut reveal = ContextMenuItem::new(label.clone());
            reveal.id = self.context.reveal;
            menu_items.push(reveal);
        }
        menu_items.push(rename_item);
        menu_items.push(delete_item);
        for item in &mut menu_items {
            if item.id == self.context.import_3d {
                item.enabled = import_enabled;
            } else if item.id == self.context.rename {
                item.enabled = rename_enabled;
            } else if item.id == self.context.delete {
                item.enabled = delete_enabled;
            }
        }
        // 先验证同一棵候选树，再开启新的菜单会话；失败不保留可执行的旧目标。
        let valid = self.context.menu.set_items(menu_items).is_ok();
        if valid && self.context.menu.open_at(position, self.geometry.bounds) {
            self.context.target = Some(target);
        } else {
            self.context.menu.set_visible(false);
            self.context.target = None;
            self.context.entries.clear();
        }
        self.dirty = true;
    }
}
