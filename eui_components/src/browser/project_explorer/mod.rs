pub(crate) mod helpers;
mod types;
mod widget;

#[cfg(test)]
mod tests;

pub use types::*;

use std::collections::{BTreeMap, BTreeSet};

use crate::project_drag::{self, ProjectDrag};
use eui::widgets::ScrollView;
use eui::{
    ContextMenu, MenuItem as ContextMenuItem, MenuItemId, TextInput, TreeNode, TreeView,
    TreeViewState, UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId,
};
use math::{Rect, Vec2};
use uuid::Uuid;

use helpers::{
    build_roots, configure_scroll_style, configure_tree_style, finite_point, is_openable,
    rect_contains, selection_key, zero_rect,
};

pub struct ProjectExplorer {
    pub(super) id: WidgetId,
    pub(super) model: ProjectExplorerModel,
    pub(super) items: BTreeMap<String, ProjectExplorerItem>,
    pub(super) tree_scroll: ScrollView,
    pub(super) style: ProjectExplorerStyle,
    pub(super) style_patch: ProjectExplorerStylePatch,
    pub(super) bounds: Rect,
    pub(super) toolbar_bounds: [Rect; 9],
    pub(super) hovered_toolbar: Option<usize>,
    pub(super) pressed_toolbar: Option<usize>,
    pub(super) rename_input: TextInput,
    pub(super) rename_target: Option<String>,
    pub(super) rename_was_focused: bool,
    pub(super) pending_delete: Option<String>,
    pub(super) multi_selected_keys: BTreeSet<String>,
    pub(super) drag: ProjectDrag<String, ProjectExplorerAction>,
    pub(super) drag_target: Option<String>,
    pub(super) external_drop_targets: Vec<ProjectExplorerExternalDropTarget>,
    pub(super) external_drag_target: Option<String>,
    pub(super) context_menu: ContextMenu,
    pub(super) context_rename: MenuItemId,
    pub(super) context_delete: MenuItemId,
    pub(super) context_target: Option<String>,
    pub(super) theme_managed: bool,
    pub(super) dirty: bool,
    pub(super) layout_dirty: bool,
}

impl Default for ProjectExplorer {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectExplorer {
    pub(crate) fn declarative_patch_state(&self) -> (ProjectExplorerStylePatch, bool) {
        (self.style_patch, !self.theme_managed)
    }

    pub fn new() -> Self {
        let theme = eui::Theme::default();
        let mut tree = TreeView::new();
        configure_tree_style(&mut tree, &theme);
        let mut tree_scroll = ScrollView::with_content(Box::new(tree));
        configure_scroll_style(&mut tree_scroll, &theme);
        let mut context_menu = ContextMenu::themed();
        let context_rename = context_menu.add_item(ContextMenuItem::new("重命名"));
        let context_delete = context_menu.add_item(ContextMenuItem::new("删除"));
        Self {
            id: Uuid::new_v4(),
            model: ProjectExplorerModel::default(),
            items: BTreeMap::new(),
            tree_scroll,
            style: ProjectExplorerStyle::default(),
            style_patch: ProjectExplorerStylePatch::default(),
            bounds: zero_rect(),
            toolbar_bounds: [zero_rect(); 9],
            hovered_toolbar: None,
            pressed_toolbar: None,
            rename_input: TextInput::new(),
            rename_target: None,
            rename_was_focused: false,
            pending_delete: None,
            multi_selected_keys: BTreeSet::new(),
            drag: ProjectDrag::default(),
            drag_target: None,
            external_drop_targets: Vec::new(),
            external_drag_target: None,
            context_menu,
            context_rename,
            context_delete,
            context_target: None,
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub(super) fn tree(&self) -> &TreeView {
        self.tree_scroll
            .content()
            .and_then(|content| content.as_any().downcast_ref::<TreeView>())
            .expect("ProjectExplorer ScrollView content must remain a TreeView")
    }

    pub(super) fn tree_mut(&mut self) -> &mut TreeView {
        self.tree_scroll
            .content_mut()
            .and_then(|content| content.as_any_mut().downcast_mut::<TreeView>())
            .expect("ProjectExplorer ScrollView content must remain a TreeView")
    }

    pub fn model(&self) -> &ProjectExplorerModel {
        &self.model
    }

    pub fn tree_id(&self) -> WidgetId {
        self.tree().id()
    }

    pub fn tree_state(&self) -> TreeViewState {
        self.tree().state()
    }

    pub fn restore_tree_state(&mut self, state: &TreeViewState) {
        self.tree_mut().restore_state(state);
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_model(
        &mut self,
        model: ProjectExplorerModel,
    ) -> Result<(), ProjectExplorerModelError> {
        let previous_state = self.tree().state();
        let preserve_state = !self.items.is_empty();
        let mut items = BTreeMap::new();
        for item in &model.items {
            if item.key.is_empty() {
                return Err(ProjectExplorerModelError::EmptyKey);
            }
            if items.insert(item.key.clone(), item.clone()).is_some() {
                return Err(ProjectExplorerModelError::DuplicateKey(item.key.clone()));
            }
        }
        for item in items.values() {
            if let Some(parent) = &item.parent_key
                && !items.contains_key(parent)
            {
                return Err(ProjectExplorerModelError::MissingParent(parent.clone()));
            }
        }
        let roots = build_roots(&items)?;
        self.tree_mut().set_roots(roots);
        if preserve_state {
            self.tree_mut().restore_state(&previous_state);
        }
        self.items = items;
        self.model = model;
        self.multi_selected_keys
            .retain(|key| self.items.contains_key(key));
        if self
            .drag
            .entries
            .iter()
            .any(|key| !self.items.contains_key(key))
        {
            // Never turn a multi-entry drag into a partial drop after a model refresh.
            self.cancel_drag();
        }
        // Eligibility belongs to the application and must be renewed for this model, even if a
        // stable entry key remains present with different capabilities or presentation data.
        self.external_drop_targets.clear();
        self.external_drag_target = None;
        self.drag_target = None;
        if self
            .rename_target
            .as_ref()
            .is_some_and(|key| !self.items.contains_key(key))
        {
            self.cancel_rename();
        }
        if self
            .pending_delete
            .as_ref()
            .is_some_and(|key| !self.items.contains_key(key))
        {
            self.pending_delete = None;
        }
        self.layout_dirty = true;
        self.dirty = true;
        Ok(())
    }

    /// Replaces external drop authorization atomically. The first registered eligible target
    /// wins overlaps, and targets never accept points inside this Explorer's bounds. A successful
    /// `set_model` clears this list; the application must provide fresh eligibility afterward.
    /// Invalid configuration preserves the previous list. An empty list disables external drops.
    pub fn set_external_drop_targets(
        &mut self,
        mut targets: Vec<ProjectExplorerExternalDropTarget>,
    ) -> Result<(), ProjectExplorerExternalDropTargetError> {
        project_drag::validate_targets(&mut targets, |key| self.items.contains_key(key)).map_err(
            |error| match error {
                project_drag::DropTargetError::TooManyTargets => {
                    ProjectExplorerExternalDropTargetError::TooManyTargets
                }
                project_drag::DropTargetError::TooManyAcceptedEntries => {
                    ProjectExplorerExternalDropTargetError::TooManyAcceptedKeys
                }
                project_drag::DropTargetError::InvalidId => {
                    ProjectExplorerExternalDropTargetError::InvalidTargetKey
                }
                project_drag::DropTargetError::DuplicateId(id) => {
                    ProjectExplorerExternalDropTargetError::DuplicateTargetKey(id)
                }
                project_drag::DropTargetError::InvalidBounds(id) => {
                    ProjectExplorerExternalDropTargetError::InvalidBounds(id)
                }
                project_drag::DropTargetError::UnknownEntry(key) => {
                    ProjectExplorerExternalDropTargetError::UnknownEntry(key)
                }
            },
        )?;
        if self.external_drop_targets != targets {
            self.external_drop_targets = targets;
            if let Some(position) = self
                .drag
                .candidate
                .as_ref()
                .filter(|candidate| candidate.active)
                .map(|candidate| candidate.position)
            {
                self.update_drag_targets(position);
            } else {
                self.external_drag_target = None;
            }
            self.dirty = true;
        }
        Ok(())
    }

    pub fn apply_style_patch(&mut self, patch: ProjectExplorerStylePatch) {
        if let Some(value) = patch.preferred_width {
            self.style.preferred_width = value.max(120.0);
            self.style_patch.preferred_width = Some(value.max(120.0));
        }
        if let Some(value) = patch.header_height {
            self.style.header_height = value.max(24.0);
            self.style_patch.header_height = Some(value.max(24.0));
        }
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn actions_from_ui(&mut self, action: &UiAction) -> Vec<ProjectExplorerAction> {
        if action.source == self.id {
            let index = self.drag.pending.iter().position(|pending| {
                matches!((pending, action.kind, &action.value),
                    (ProjectExplorerAction::DropEntries { .. }, UiActionKind::Moved,
                        UiActionValue::Text(value)) if value == "tree_drop")
                    || matches!((pending, action.kind, &action.value),
                    (ProjectExplorerAction::DropOnTarget { .. }, UiActionKind::Custom,
                        UiActionValue::Text(value)) if value == "external_drop")
            });
            if let Some(index) = index {
                return self.drag.pending.remove(index).into_iter().collect();
            }
        }
        if action.source == self.rename_input.id() && action.kind == UiActionKind::Submitted {
            let Some(key) = self.rename_target.clone() else {
                return Vec::new();
            };
            let UiActionValue::Text(name) = &action.value else {
                return Vec::new();
            };
            if name.trim().is_empty() {
                return Vec::new();
            }
            return vec![ProjectExplorerAction::CommitRename {
                key,
                name: name.clone(),
            }];
        }
        if action.source == self.context_menu.id() && action.kind == UiActionKind::SelectionChanged
        {
            let Some(target) = self.context_target.clone() else {
                return Vec::new();
            };
            let selected = match &action.value {
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::StableId(id)),
                    ..
                } => Some(*id),
                _ => None,
            };
            self.context_menu.set_visible(false);
            self.context_target = None;
            if selected == Some(self.context_rename) {
                return self
                    .begin_rename(target.clone())
                    .then_some(ProjectExplorerAction::BeginRename { key: target })
                    .into_iter()
                    .collect();
            }
            if selected == Some(self.context_delete) {
                return self.request_selected_delete_action().into_iter().collect();
            }
            return Vec::new();
        }
        if action.source == self.id && action.kind == UiActionKind::Activated {
            return match &action.value {
                UiActionValue::Text(command) if command == "create_folder" => self
                    .creation_parent_key()
                    .map(|parent_key| ProjectExplorerAction::CreateFolder { parent_key })
                    .into_iter()
                    .collect(),
                UiActionValue::Text(command) if command == "create_asset" => self
                    .creation_parent_key()
                    .map(|parent_key| ProjectExplorerAction::CreateAsset { parent_key })
                    .into_iter()
                    .collect(),
                UiActionValue::Text(command) if command == "begin_rename" => self
                    .rename_target
                    .clone()
                    .map(|key| ProjectExplorerAction::BeginRename { key })
                    .into_iter()
                    .collect(),
                UiActionValue::Text(command) if command == "duplicate" => self
                    .selected_key()
                    .map(|key| ProjectExplorerAction::Duplicate { key })
                    .into_iter()
                    .collect(),
                UiActionValue::Text(command) if command == "delete_impact" => self
                    .pending_delete
                    .clone()
                    .map(|key| ProjectExplorerAction::DeleteImpactRequested { key })
                    .into_iter()
                    .collect(),
                UiActionValue::Text(command) if command == "delete_confirmed" => self
                    .selected_key()
                    .map(|key| ProjectExplorerAction::DeleteConfirmed { key })
                    .into_iter()
                    .collect(),
                UiActionValue::Text(command) if command == "undo" => {
                    vec![ProjectExplorerAction::Undo]
                }
                UiActionValue::Text(command) if command == "redo" => {
                    vec![ProjectExplorerAction::Redo]
                }
                UiActionValue::Text(command) if command == "refresh" => {
                    vec![ProjectExplorerAction::Refresh]
                }
                UiActionValue::Text(command) if command == "collapse_all" => {
                    vec![ProjectExplorerAction::CollapseAll]
                }
                _ => Vec::new(),
            };
        }
        if action.source != self.tree().id() {
            return Vec::new();
        }
        let Some(key) = selection_key(&action.value) else {
            return Vec::new();
        };
        let Some(item) = self.items.get(&key) else {
            return Vec::new();
        };
        match action.kind {
            UiActionKind::SelectionChanged if item.capabilities.select => {
                let mut actions = vec![ProjectExplorerAction::Select { key: key.clone() }];
                if item.capabilities.open && is_openable(&item.kind) {
                    actions.push(ProjectExplorerAction::OpenPreview { key });
                }
                actions
            }
            UiActionKind::Activated if item.capabilities.open && is_openable(&item.kind) => {
                vec![ProjectExplorerAction::OpenPinned { key }]
            }
            UiActionKind::ContextRequested if item.capabilities.context_menu => {
                vec![ProjectExplorerAction::ContextRequested { key }]
            }
            UiActionKind::Expanded => vec![ProjectExplorerAction::Expanded { key }],
            UiActionKind::Collapsed => vec![ProjectExplorerAction::Collapsed { key }],
            _ => Vec::new(),
        }
    }

    pub fn visible_item_count(&self) -> usize {
        self.model.items.len()
    }

    pub fn begin_rename(&mut self, key: impl Into<String>) -> bool {
        let key = key.into();
        let Some(item) = self.items.get(&key) else {
            return false;
        };
        if !item.capabilities.rename {
            return false;
        }
        self.rename_input.set_text(item.label.clone());
        self.rename_input.set_placeholder("输入新名称");
        self.rename_target = Some(key);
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

    pub fn rename_target(&self) -> Option<&str> {
        self.rename_target.as_deref()
    }

    pub fn rename_input_id(&self) -> WidgetId {
        self.rename_input.id()
    }

    pub fn begin_selected_rename_action(&mut self) -> Option<ProjectExplorerAction> {
        let key = self.selected_key()?;
        self.begin_rename(key.clone())
            .then_some(ProjectExplorerAction::BeginRename { key })
    }

    pub fn selected_duplicate_action(&self) -> Option<ProjectExplorerAction> {
        let item = self.selected_item()?;
        (item.capabilities.duplicate && !matches!(item.kind, ProjectExplorerItemKind::Folder)).then(
            || ProjectExplorerAction::Duplicate {
                key: item.key.clone(),
            },
        )
    }

    pub fn request_selected_delete_action(&mut self) -> Option<ProjectExplorerAction> {
        let item = self.selected_item()?;
        if !item.capabilities.delete {
            return None;
        }
        let key = item.key.clone();
        if self.pending_delete.as_deref() == Some(key.as_str()) {
            self.pending_delete = None;
            Some(ProjectExplorerAction::DeleteConfirmed { key })
        } else {
            self.pending_delete = Some(key.clone());
            Some(ProjectExplorerAction::DeleteImpactRequested { key })
        }
    }

    pub fn set_multi_selection(
        &mut self,
        keys: impl IntoIterator<Item = String>,
    ) -> Result<(), ProjectExplorerModelError> {
        let selected = keys.into_iter().collect::<BTreeSet<_>>();
        if let Some(missing) = selected.iter().find(|key| !self.items.contains_key(*key)) {
            return Err(ProjectExplorerModelError::InvalidSelection(missing.clone()));
        }
        self.multi_selected_keys = selected;
        self.dirty = true;
        Ok(())
    }

    pub fn selected_keys(&self) -> Vec<String> {
        if self.multi_selected_keys.is_empty() {
            self.selected_key().into_iter().collect()
        } else {
            self.multi_selected_keys.iter().cloned().collect()
        }
    }

    /// Returns the selected folder, or the selected item's parent, as the
    /// destination for application-owned create and paste commands.
    pub fn selected_creation_parent_key(&self) -> Option<String> {
        self.creation_parent_key()
    }

    pub fn begin_drag(&mut self) -> bool {
        self.drag.begin(self.selected_keys())
    }

    /// Cancels the active gesture. Already completed intents remain available to `actions_from_ui`.
    pub fn cancel_drag(&mut self) {
        self.drag.cancel();
        self.tree_mut().cancel_pointer_interaction();
        self.drag_target = None;
        self.external_drag_target = None;
        self.dirty = true;
    }

    pub fn drop_on(
        &mut self,
        destination_key: impl Into<String>,
        copy: bool,
    ) -> Option<ProjectExplorerAction> {
        let destination_key = destination_key.into();
        let destination = self.items.get(&destination_key)?;
        if !matches!(
            destination.kind,
            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
        ) || self.drag.entries.is_empty()
        {
            return None;
        }
        let keys = std::mem::take(&mut self.drag.entries);
        Some(ProjectExplorerAction::DropEntries {
            keys,
            destination_key,
            copy,
        })
    }

    pub fn import_files(
        &self,
        destination_key: impl Into<String>,
        files: Vec<ProjectExplorerImportFile>,
    ) -> Option<ProjectExplorerAction> {
        let destination_key = destination_key.into();
        let destination = self.items.get(&destination_key)?;
        (destination.capabilities.create
            && matches!(
                destination.kind,
                ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
            )
            && !files.is_empty())
        .then_some(ProjectExplorerAction::ImportFiles {
            destination_key,
            files,
        })
    }

    pub(super) fn selected_key(&self) -> Option<String> {
        self.tree().state().selected_key
    }

    pub(super) fn selected_item(&self) -> Option<&ProjectExplorerItem> {
        self.selected_key().and_then(|key| self.items.get(&key))
    }

    pub(super) fn creation_parent_key(&self) -> Option<String> {
        let selected = self.selected_item();
        if let Some(item) = selected {
            return match item.kind {
                ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                    if item.capabilities.create =>
                {
                    Some(item.key.clone())
                }
                _ => item.parent_key.clone(),
            };
        }
        self.model
            .items
            .iter()
            .find(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
            .map(|item| item.key.clone())
    }

    pub(super) fn toolbar_enabled(&self, index: usize) -> bool {
        let selected = self.selected_item();
        match index {
            0 | 1 => self
                .creation_parent_key()
                .and_then(|key| self.items.get(&key))
                .is_some_and(|item| item.capabilities.create),
            2 => selected.is_some_and(|item| item.capabilities.rename),
            3 => selected.is_some_and(|item| {
                item.capabilities.duplicate && !matches!(item.kind, ProjectExplorerItemKind::Folder)
            }),
            4 => selected.is_some_and(|item| item.capabilities.delete),
            5 => self.model.can_undo,
            6 => self.model.can_redo,
            7 | 8 => !self.model.items.is_empty(),
            _ => false,
        }
    }

    pub(super) fn activate_toolbar(&mut self, index: usize) -> Option<&'static str> {
        if !self.toolbar_enabled(index) {
            return None;
        }
        match index {
            0 => Some("create_folder"),
            1 => Some("create_asset"),
            2 => {
                let key = self.selected_key()?;
                self.begin_rename(key);
                Some("begin_rename")
            }
            3 => Some("duplicate"),
            4 => {
                let key = self.selected_key()?;
                if self.pending_delete.as_deref() == Some(key.as_str()) {
                    self.pending_delete = None;
                    Some("delete_confirmed")
                } else {
                    self.pending_delete = Some(key);
                    Some("delete_impact")
                }
            }
            5 => Some("undo"),
            6 => Some("redo"),
            7 => {
                self.collapse_all();
                Some("collapse_all")
            }
            8 => Some("refresh"),
            _ => None,
        }
    }

    pub(super) fn collapse_all(&mut self) {
        fn collapse(nodes: &mut [TreeNode]) {
            for node in nodes {
                node.expanded = false;
                collapse(&mut node.children);
            }
        }
        collapse(self.tree_mut().roots_mut());
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub(super) fn tree_key_at_pointer(&self, position: Vec2) -> Option<String> {
        if !rect_contains(self.tree_scroll.viewport_rect(), position) {
            return None;
        }
        self.tree()
            .key_at(position + self.tree_scroll.scroll_offset())
            .map(str::to_owned)
    }

    pub(super) fn select_tree_key(&mut self, key: &str) {
        let mut state = self.tree_state();
        state.selected_key = Some(key.to_owned());
        self.tree_mut().restore_state(&state);
        self.multi_selected_keys.clear();
    }

    pub(super) fn open_context_menu(&mut self, key: String, position: Vec2) {
        self.select_tree_key(&key);
        let item = self.items.get(&key);
        let rename_enabled = item.is_some_and(|item| item.capabilities.rename);
        let delete_enabled = item.is_some_and(|item| item.capabilities.delete);
        let rename = self.context_rename;
        let delete = self.context_delete;
        let pending_delete = self.pending_delete.as_deref() == Some(key.as_str());
        let rename_result = self.context_menu.update_item(rename, |item| {
            item.enabled = rename_enabled;
            item.label = "重命名".into();
        });
        let delete_result = self.context_menu.update_item(delete, |item| {
            item.enabled = delete_enabled;
            item.label = if pending_delete {
                "确认删除"
            } else {
                "删除"
            }
            .into();
        });
        if rename_result.is_ok()
            && delete_result.is_ok()
            && self.context_menu.open_at(position, self.bounds)
        {
            self.context_target = Some(key);
        } else {
            self.context_menu.set_visible(false);
            self.context_target = None;
        }
        self.dirty = true;
    }

    pub(super) fn valid_drop_target(&self, key: &str) -> bool {
        !self.drag.entries.is_empty()
            && !self.drag.entries.iter().any(|dragged| dragged == key)
            && self.items.get(key).is_some_and(|item| {
                matches!(
                    item.kind,
                    ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                )
            })
    }

    pub(super) fn update_drag_targets(&mut self, position: Vec2) {
        self.drag_target = None;
        self.external_drag_target = None;
        if !finite_point(position)
            || self.drag.entries.is_empty()
            || self
                .drag
                .entries
                .iter()
                .any(|key| !self.items.contains_key(key))
        {
            return;
        }
        self.drag_target = self
            .tree_key_at_pointer(position)
            .filter(|key| self.valid_drop_target(key));
        if self.drag_target.is_none() {
            self.external_drag_target = project_drag::external_target(
                &self.external_drop_targets,
                &self.drag.entries,
                position,
                self.bounds,
            )
            .map(str::to_owned);
        }
    }

    pub(super) fn drag_has_target(&self) -> bool {
        self.drag_target.is_some() || self.external_drag_target.is_some()
    }

    pub(super) fn drag_preview_bounds(&self) -> Option<Rect> {
        let candidate = self
            .drag
            .candidate
            .as_ref()
            .filter(|candidate| candidate.active)?;
        let item = self.items.get(&candidate.key)?;
        Some(project_drag::preview_bounds(
            &item.label,
            self.drag.entries.len(),
            candidate.copy,
            candidate.position,
        ))
    }

    pub(super) fn body_message(&self) -> Option<&str> {
        if self.model.items.is_empty()
            || matches!(
                self.model.state,
                ProjectExplorerState::NoProject
                    | ProjectExplorerState::Loading
                    | ProjectExplorerState::Error
            )
        {
            Some(self.model.message.as_str())
        } else {
            None
        }
    }
}

