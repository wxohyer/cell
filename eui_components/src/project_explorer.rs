use std::collections::{BTreeMap, BTreeSet};

use crate::project_drag::{self, DragUpdate, ProjectDrag};
use eui::widgets::{PanelStyle, ScrollView};
use eui::{
    ContextMenu, EventContext, EventState, IconRef, IconRequestCollector,
    MenuItem as ContextMenuItem, MenuItemId, OverlayDescriptor, PointerButton, PointerEventKind,
    SemanticsRole, StrokeStyle, TextInput, TreeNode, TreeNodeIcon, TreeView, TreeViewState,
    TreeViewStyle, UiAction, UiActionKind, UiActionValue, UiEvent, UiEventKind, UiSelectionKey,
    Widget, WidgetId, WidgetInvalidation, WidgetSemantics, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectExplorerState {
    #[default]
    NoProject,
    Loading,
    Ready,
    ReadOnly,
    Error,
    Conflict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectExplorerItemKind {
    ProjectRoot,
    Folder,
    Blueprint,
    UiDocument,
    Scene,
    Prefab,
    Code,
    Model,
    Material,
    Texture,
    Image,
    Font,
    Audio,
    Animation,
    Document,
    Binary,
    Custom(String),
    Loading,
    Error,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectExplorerItemState {
    #[default]
    Clean,
    Dirty,
    ReadOnly,
    Missing,
    Conflict,
    Generated,
    Loading,
    Error,
    Pending,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectExplorerCapabilities {
    pub select: bool,
    pub open: bool,
    pub context_menu: bool,
    pub create: bool,
    pub rename: bool,
    pub duplicate: bool,
    pub delete: bool,
}

impl Default for ProjectExplorerCapabilities {
    fn default() -> Self {
        Self {
            select: true,
            open: true,
            context_menu: true,
            create: false,
            rename: false,
            duplicate: false,
            delete: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectExplorerItem {
    pub key: String,
    pub parent_key: Option<String>,
    pub label: String,
    pub secondary: Option<String>,
    pub tooltip: Option<String>,
    pub kind: ProjectExplorerItemKind,
    pub state: ProjectExplorerItemState,
    pub capabilities: ProjectExplorerCapabilities,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectExplorerModel {
    pub generation: u64,
    pub state: ProjectExplorerState,
    pub title: String,
    pub message: String,
    pub items: Vec<ProjectExplorerItem>,
    #[serde(default)]
    pub can_undo: bool,
    #[serde(default)]
    pub can_redo: bool,
}

impl Default for ProjectExplorerModel {
    fn default() -> Self {
        Self {
            generation: 0,
            state: ProjectExplorerState::NoProject,
            title: "EXPLORER".into(),
            message: "尚未打开项目".into(),
            items: Vec::new(),
            can_undo: false,
            can_redo: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProjectExplorerAction {
    Select {
        key: String,
    },
    OpenPreview {
        key: String,
    },
    OpenPinned {
        key: String,
    },
    ContextRequested {
        key: String,
    },
    CreateFolder {
        parent_key: String,
    },
    CreateAsset {
        parent_key: String,
    },
    BeginRename {
        key: String,
    },
    CommitRename {
        key: String,
        name: String,
    },
    Duplicate {
        key: String,
    },
    DeleteImpactRequested {
        key: String,
    },
    DeleteConfirmed {
        key: String,
    },
    Undo,
    Redo,
    DropEntries {
        keys: Vec<String>,
        destination_key: String,
        copy: bool,
    },
    /// An application-owned drop intent, never an Explorer move or copy command.
    DropOnTarget {
        keys: Vec<String>,
        target: String,
        /// Release position in UiScene logical coordinates, without tree scroll offsets.
        position: Vec2,
    },
    ImportFiles {
        destination_key: String,
        files: Vec<ProjectExplorerImportFile>,
    },
    Expanded {
        key: String,
    },
    Collapsed {
        key: String,
    },
    Refresh,
    CollapseAll,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectExplorerImportFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// An application-authorized destination outside the Explorer. Bounds use UiScene logical
/// coordinates; accepted keys refer to the current Explorer model, not domain objects.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectExplorerExternalDropTarget {
    pub key: String,
    pub bounds: Rect,
    pub accepted_keys: Vec<String>,
}

impl project_drag::DropTarget<String> for ProjectExplorerExternalDropTarget {
    fn id(&self) -> &str {
        &self.key
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn entries(&self) -> &[String] {
        &self.accepted_keys
    }
    fn entries_mut(&mut self) -> &mut Vec<String> {
        &mut self.accepted_keys
    }
}

#[derive(Clone, Debug, thiserror::Error, Eq, PartialEq)]
pub enum ProjectExplorerExternalDropTargetError {
    #[error("at most 32 external drop targets are supported")]
    TooManyTargets,
    #[error("external drop targets accept at most 65536 entry keys in total")]
    TooManyAcceptedKeys,
    #[error("external drop target keys must contain 1 to 256 bytes of non-blank text")]
    InvalidTargetKey,
    #[error("duplicate external drop target key: {0}")]
    DuplicateTargetKey(String),
    #[error("external drop target requires finite positive bounds: {0}")]
    InvalidBounds(String),
    #[error("external drop entry is absent from the current model: {0}")]
    UnknownEntry(String),
}

#[derive(Clone, Copy, Debug)]
pub struct ProjectExplorerStyle {
    pub preferred_width: f32,
    pub header_height: f32,
    pub background: Color32,
    pub header_background: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub accent: Color32,
    pub corner_radius: f32,
}

impl ProjectExplorerStyle {
    pub fn from_theme(theme: &eui::Theme) -> Self {
        Self {
            preferred_width: 260.0,
            header_height: 35.0,
            background: theme.palette.surface,
            header_background: theme.palette.surface,
            border: theme.palette.border,
            text: theme.palette.text,
            muted: theme.palette.muted,
            hover: theme.palette.elevated,
            pressed: theme.palette.field,
            accent: theme.palette.accent,
            corner_radius: theme.metrics.corner_radius,
        }
    }
}

impl Default for ProjectExplorerStyle {
    fn default() -> Self {
        Self::from_theme(&eui::Theme::default())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProjectExplorerStylePatch {
    pub preferred_width: Option<f32>,
    pub header_height: Option<f32>,
}

#[derive(Debug, thiserror::Error, Eq, PartialEq)]
pub enum ProjectExplorerModelError {
    #[error("project explorer item key cannot be empty")]
    EmptyKey,
    #[error("duplicate project explorer item key: {0}")]
    DuplicateKey(String),
    #[error("project explorer parent does not exist: {0}")]
    MissingParent(String),
    #[error("project explorer hierarchy contains a cycle at: {0}")]
    Cycle(String),
    #[error("project explorer selection does not exist: {0}")]
    InvalidSelection(String),
}

pub struct ProjectExplorer {
    id: WidgetId,
    model: ProjectExplorerModel,
    items: BTreeMap<String, ProjectExplorerItem>,
    tree_scroll: ScrollView,
    style: ProjectExplorerStyle,
    style_patch: ProjectExplorerStylePatch,
    bounds: Rect,
    toolbar_bounds: [Rect; 9],
    hovered_toolbar: Option<usize>,
    pressed_toolbar: Option<usize>,
    rename_input: TextInput,
    rename_target: Option<String>,
    rename_was_focused: bool,
    pending_delete: Option<String>,
    multi_selected_keys: BTreeSet<String>,
    drag: ProjectDrag<String, ProjectExplorerAction>,
    drag_target: Option<String>,
    external_drop_targets: Vec<ProjectExplorerExternalDropTarget>,
    external_drag_target: Option<String>,
    context_menu: ContextMenu,
    context_rename: MenuItemId,
    context_delete: MenuItemId,
    context_target: Option<String>,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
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

    fn tree(&self) -> &TreeView {
        self.tree_scroll
            .content()
            .and_then(|content| content.as_any().downcast_ref::<TreeView>())
            .expect("ProjectExplorer ScrollView content must remain a TreeView")
    }

    fn tree_mut(&mut self) -> &mut TreeView {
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

    fn selected_key(&self) -> Option<String> {
        self.tree().state().selected_key
    }

    fn selected_item(&self) -> Option<&ProjectExplorerItem> {
        self.selected_key().and_then(|key| self.items.get(&key))
    }

    fn creation_parent_key(&self) -> Option<String> {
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

    fn toolbar_enabled(&self, index: usize) -> bool {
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

    fn activate_toolbar(&mut self, index: usize) -> Option<&'static str> {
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

    fn collapse_all(&mut self) {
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

    fn tree_key_at_pointer(&self, position: Vec2) -> Option<String> {
        if !rect_contains(self.tree_scroll.viewport_rect(), position) {
            return None;
        }
        self.tree()
            .key_at(position + self.tree_scroll.scroll_offset())
            .map(str::to_owned)
    }

    fn select_tree_key(&mut self, key: &str) {
        let mut state = self.tree_state();
        state.selected_key = Some(key.to_owned());
        self.tree_mut().restore_state(&state);
        self.multi_selected_keys.clear();
    }

    fn open_context_menu(&mut self, key: String, position: Vec2) {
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

    fn valid_drop_target(&self, key: &str) -> bool {
        !self.drag.entries.is_empty()
            && !self.drag.entries.iter().any(|dragged| dragged == key)
            && self.items.get(key).is_some_and(|item| {
                matches!(
                    item.kind,
                    ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                )
            })
    }

    fn update_drag_targets(&mut self, position: Vec2) {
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

    fn drag_has_target(&self) -> bool {
        self.drag_target.is_some() || self.external_drag_target.is_some()
    }

    fn drag_preview_bounds(&self) -> Option<Rect> {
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

    fn body_message(&self) -> Option<&str> {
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

impl Widget for ProjectExplorer {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let rename_height = if self.rename_target.is_some() {
            30.0
        } else {
            0.0
        };
        Vec2::new(
            self.style.preferred_width,
            self.style.header_height + rename_height + self.tree().preferred_size().y,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        let button_size = 20.0;
        let y = origin.y + (self.style.header_height - button_size) * 0.5;
        let toolbar_start = self.bounds.max.x - button_size * 9.0 - 4.0;
        for (index, bounds) in self.toolbar_bounds.iter_mut().enumerate() {
            let x = toolbar_start + index as f32 * button_size;
            *bounds =
                Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + button_size, y + button_size));
        }
        let mut content_y = origin.y + self.style.header_height;
        if self.rename_target.is_some() {
            self.rename_input.layout(
                Vec2::new(origin.x + 8.0, content_y + 2.0),
                Vec2::new((max_size.x - 16.0).max(0.0), 26.0),
            );
            content_y += 30.0;
        }
        let tree_origin = Vec2::new(origin.x, content_y);
        self.tree_scroll.layout(
            tree_origin,
            Vec2::new(max_size.x, (self.bounds.max.y - content_y).max(0.0)),
        );
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }



    fn render(&self, renderer: &mut eui::Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        let header = Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                self.bounds.max.x,
                self.bounds.min.y + self.style.header_height,
            ),
        );
        renderer.draw_rect(header, Some(self.style.header_background), None);
        renderer.draw_text(
            header.min + Vec2::new(12.0, 11.0),
            &self.model.title,
            self.style.text,
            11.0,
            Some((header.width() - 190.0).max(0.0)),
        );
        for (index, (bounds, glyph)) in self
            .toolbar_bounds
            .iter()
            .copied()
            .zip(["F+", "A+", "R", "D", "X", "←", "→", "C", "↻"])
            .enumerate()
        {
            let enabled = self.toolbar_enabled(index);
            let background = if self.pressed_toolbar == Some(index) {
                Some(self.style.pressed)
            } else if self.hovered_toolbar == Some(index) {
                Some(self.style.hover)
            } else {
                None
            };
            renderer.draw_rounded_rect(
                bounds,
                CornerRadii::same(self.style.corner_radius),
                background,
                None,
            );
            renderer.draw_text(
                bounds.min + Vec2::new(6.0, 5.0),
                glyph,
                if enabled {
                    self.style.muted
                } else {
                    self.style.border
                },
                10.0,
                Some(bounds.width() - 4.0),
            );
        }
        if self.rename_target.is_some() {
            renderer.render_widget(&self.rename_input);
        }
        if let Some(message) = self.body_message() {
            renderer.draw_text(
                Vec2::new(
                    self.bounds.min.x + 14.0,
                    self.bounds.min.y
                        + self.style.header_height
                        + if self.rename_target.is_some() {
                            30.0
                        } else {
                            0.0
                        }
                        + 18.0,
                ),
                message,
                if self.model.state == ProjectExplorerState::Error {
                    self.style.accent
                } else {
                    self.style.muted
                },
                11.0,
                Some((self.bounds.width() - 28.0).max(0.0)),
            );
        } else {
            renderer.render_widget(&self.tree_scroll);
            if let Some(target) = self.drag_target.as_deref()
                && let Some(row) = self.tree().row_bounds_for_key(target)
            {
                let offset = self.tree_scroll.scroll_offset();
                let translated = Rect::from_min_max(row.min - offset, row.max - offset);
                let viewport = self.tree_scroll.viewport_rect();
                if rect_intersects(translated, viewport) {
                    let target_bounds = Rect::from_min_max(
                        Vec2::new(viewport.min.x, translated.min.y.max(viewport.min.y)),
                        Vec2::new(viewport.max.x, translated.max.y.min(viewport.max.y)),
                    );
                    let accent = self.style.accent;
                    renderer.draw_rounded_rect(
                        target_bounds,
                        CornerRadii::same(self.style.corner_radius),
                        Some(Color32::from_rgba_unmultiplied(
                            accent.r(),
                            accent.g(),
                            accent.b(),
                            38,
                        )),
                        Some(StrokeStyle::new(accent, 1.0)),
                    );
                }
            }
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == eui::UiEventPhase::Target
            && matches!(&event.kind, UiEventKind::Frame { .. })
        {
            if self.rename_target.is_some() {
                if self.rename_was_focused && !self.rename_input.is_focused() {
                    self.cancel_rename();
                    ctx.request_layout();
                } else {
                    self.rename_was_focused |= self.rename_input.is_focused();
                }
            }
            return;
        }
        if ctx.phase() == eui::UiEventPhase::Target
            && let Some(interaction) =
                EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let mut update = WidgetUpdate::default();
            if let Some(pointer) = interaction.pointer {
                let hovered = self
                    .toolbar_bounds
                    .iter()
                    .position(|bounds| rect_contains(*bounds, pointer.position));
                if self.hovered_toolbar != hovered {
                    self.hovered_toolbar = hovered;
                    self.dirty = true;
                }
                if pointer.pressed {
                    self.pressed_toolbar = hovered;
                    self.dirty = true;
                }
                if pointer.released {
                    let pressed = self.pressed_toolbar.take();
                    if pressed == hovered
                        && let Some(index) = pressed
                        && let Some(command) = self.activate_toolbar(index)
                    {
                        update.actions.push(
                            UiAction::new(self.id, UiActionKind::Activated)
                                .with_value(UiActionValue::Text(command.into())),
                        );
                        update.layout_requested |= index == 2 || index == 7;
                    }
                    self.dirty = true;
                }
            } else if self.hovered_toolbar.take().is_some() {
                self.dirty = true;
            }
            ctx.apply_widget_update(update);
        }
        if !project_drag::owns_event(ctx, self.id) {
            return;
        }
        let mut hit = None;
        let mut start_entries = None;
        if let UiEventKind::Pointer(pointer) = &event.kind {
            if pointer.button == PointerButton::Secondary
                && pointer.kind == PointerEventKind::Down
                && let Some(key) = self.tree_key_at_pointer(pointer.position)
            {
                self.open_context_menu(key, pointer.position);
                ctx.request_paint();
                return;
            }
            if pointer.kind == PointerEventKind::Down && ctx.target() == self.tree().id() {
                hit = self.tree_key_at_pointer(pointer.position);
            }
            if self.drag.should_start(pointer) {
                let key = self.drag.candidate.as_ref().unwrap().key.clone();
                if !self.selected_keys().contains(&key) {
                    self.select_tree_key(&key);
                }
                start_entries = Some(self.selected_keys());
            }
        }
        let valid = self
            .drag
            .entries
            .iter()
            .all(|key| self.items.contains_key(key))
            && self
                .drag
                .candidate
                .as_ref()
                .is_none_or(|candidate| self.items.contains_key(&candidate.key));
        match self.drag.event(ctx, event, hit, start_entries, valid) {
            DragUpdate::Started | DragUpdate::Moved => {
                self.tree_mut().cancel_pointer_interaction();
                let position = self.drag.candidate.as_ref().unwrap().position;
                self.update_drag_targets(position);
                self.dirty = true;
            }
            DragUpdate::Released { position, copy } => {
                self.update_drag_targets(position);
                let keys = std::mem::take(&mut self.drag.entries);
                let completed = if let Some(destination_key) = self.drag_target.take() {
                    Some((
                        ProjectExplorerAction::DropEntries {
                            keys,
                            destination_key,
                            copy,
                        },
                        UiActionKind::Moved,
                        "tree_drop",
                    ))
                } else {
                    self.external_drag_target.take().map(|target| {
                        (
                            ProjectExplorerAction::DropOnTarget {
                                keys,
                                target,
                                position,
                            },
                            UiActionKind::Custom,
                            "external_drop",
                        )
                    })
                };
                if let Some((action, kind, value)) = completed
                    && self.drag.queue(action)
                {
                    ctx.emit_action_value(kind, UiActionValue::Text(value.into()));
                }
                self.dirty = true;
            }
            DragUpdate::Cancelled => self.cancel_drag(),
            DragUpdate::None => {}
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.tree_scroll);
        visitor(&self.context_menu);
        if self.rename_target.is_some() {
            visitor(&self.rename_input);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.tree_scroll);
        visitor(&mut self.context_menu);
        if self.rename_target.is_some() {
            visitor(&mut self.rename_input);
        }
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        if self.theme_managed {
            let mut style = ProjectExplorerStyle::from_theme(theme);
            if let Some(value) = self.style_patch.preferred_width {
                style.preferred_width = value;
            }
            if let Some(value) = self.style_patch.header_height {
                style.header_height = value;
            }
            self.style = style;
            configure_tree_style(self.tree_mut(), theme);
            configure_scroll_style(&mut self.tree_scroll, theme);
            self.context_menu.apply_theme(theme);
            self.rename_input.apply_theme(theme);
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: eui::FocusPolicy::None,
            needs_frame: self.rename_target.is_some(),
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for ProjectExplorer {

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.drag_preview_bounds()
            .map(project_drag::preview_descriptor)
    }

    fn render_overlay(&self, renderer: &mut eui::Renderer) {
        let (Some(candidate), Some(bounds)) = (&self.drag.candidate, self.drag_preview_bounds())
        else {
            return;
        };
        let Some(item) = self.items.get(&candidate.key) else {
            return;
        };
        let accent = self.style.accent;
        renderer.draw_rounded_rect(
            bounds,
            CornerRadii::same(4.0),
            Some(self.style.hover),
            Some(StrokeStyle::new(
                if self.drag_has_target() {
                    accent
                } else {
                    self.style.border
                },
                1.0,
            )),
        );
        let icon_color = if self.drag_has_target() {
            accent
        } else {
            self.style.muted
        };
        if let Some(icon) = item_icon_ref(&item.kind) {
            renderer.draw_icon(&icon, drag_icon_bounds(bounds), icon_color);
        } else {
            renderer.draw_text(
                bounds.min + Vec2::new(8.0, 7.0),
                drag_icon_glyph(&item.kind),
                icon_color,
                11.0,
                Some(22.0),
            );
        }
        let mut trailing_width = 8.0;
        if candidate.copy {
            let badge = Rect::from_min_max(
                Vec2::new(bounds.max.x - 18.0, bounds.min.y + 6.0),
                Vec2::new(bounds.max.x - 6.0, bounds.min.y + 18.0),
            );
            renderer.draw_rounded_rect(badge, CornerRadii::same(6.0), Some(accent), None);
            renderer.draw_text(
                badge.min + Vec2::new(2.5, 0.5),
                "+",
                self.style.background,
                10.0,
                Some(9.0),
            );
            trailing_width += 18.0;
        }
        if self.drag.entries.len() > 1 {
            let right = bounds.max.x - trailing_width;
            let badge = Rect::from_min_max(
                Vec2::new(right - 18.0, bounds.min.y + 6.0),
                Vec2::new(right, bounds.min.y + 18.0),
            );
            renderer.draw_rounded_rect(
                badge,
                CornerRadii::same(6.0),
                Some(self.style.pressed),
                None,
            );
            renderer.draw_text(
                badge.min + Vec2::new(3.0, 1.0),
                &self.drag.entries.len().to_string(),
                self.style.text,
                9.0,
                Some(13.0),
            );
            trailing_width += 24.0;
        }
        renderer.draw_text(
            bounds.min + Vec2::new(28.0, 8.0),
            &item.label,
            self.style.text,
            11.0,
            Some((bounds.width() - 32.0 - trailing_width).max(0.0)),
        );
    }
}

impl eui::BoundedSemanticsWidget for ProjectExplorer {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Project Explorer")
    }
}

impl eui::WidgetSurface for ProjectExplorer {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if let (Some(candidate), Some(bounds)) = (&self.drag.candidate, self.drag_preview_bounds())
            && let Some(item) = self.items.get(&candidate.key)
            && let Some(icon) = item_icon_ref(&item.kind)
        {
            collector.request(&icon, drag_icon_bounds(bounds));
        }
    }
}

fn build_roots(
    items: &BTreeMap<String, ProjectExplorerItem>,
) -> Result<Vec<TreeNode>, ProjectExplorerModelError> {
    let mut children = BTreeMap::<Option<String>, Vec<String>>::new();
    for item in items.values() {
        children
            .entry(item.parent_key.clone())
            .or_default()
            .push(item.key.clone());
    }
    for keys in children.values_mut() {
        keys.sort_by(|left, right| item_sort_key(&items[left]).cmp(&item_sort_key(&items[right])));
    }
    let mut visiting = BTreeSet::new();
    let mut completed = BTreeSet::new();
    let mut roots = Vec::new();
    for key in children.get(&None).cloned().unwrap_or_default() {
        roots.push(build_node(
            &key,
            items,
            &children,
            &mut visiting,
            &mut completed,
        )?);
    }
    if completed.len() != items.len() {
        let unresolved = items
            .keys()
            .find(|key| !completed.contains(*key))
            .cloned()
            .unwrap_or_else(|| "unknown".into());
        return Err(ProjectExplorerModelError::Cycle(unresolved));
    }
    Ok(roots)
}

fn build_node(
    key: &str,
    items: &BTreeMap<String, ProjectExplorerItem>,
    children: &BTreeMap<Option<String>, Vec<String>>,
    visiting: &mut BTreeSet<String>,
    completed: &mut BTreeSet<String>,
) -> Result<TreeNode, ProjectExplorerModelError> {
    if !visiting.insert(key.to_owned()) {
        return Err(ProjectExplorerModelError::Cycle(key.to_owned()));
    }
    let item = &items[key];
    let mut node = TreeNode::new(item.label.clone())
        .with_key(item.key.clone())
        .with_icon(item_icon(&item.kind));
    if matches!(item.kind, ProjectExplorerItemKind::Folder) {
        node.expanded_icon = Some(TreeNodeIcon::Ref(IconRef::from_static(
            "cell/navigation/folder-open",
        )));
    }
    node.enabled = item.capabilities.select;
    node.secondary = item.secondary.clone();
    node.tooltip = item.tooltip.clone();
    node.badge = item_badge(item.state).map(str::to_owned);
    for child in children
        .get(&Some(key.to_owned()))
        .cloned()
        .unwrap_or_default()
    {
        node.add_child(build_node(&child, items, children, visiting, completed)?);
    }
    visiting.remove(key);
    completed.insert(key.to_owned());
    Ok(node)
}

fn item_sort_key(item: &ProjectExplorerItem) -> (u8, String, &str) {
    let rank = match item.kind {
        ProjectExplorerItemKind::ProjectRoot => 0,
        ProjectExplorerItemKind::Folder => 1,
        _ => 2,
    };
    (rank, item.label.to_lowercase(), item.key.as_str())
}

fn item_icon(kind: &ProjectExplorerItemKind) -> TreeNodeIcon {
    if let Some(icon) = item_icon_ref(kind) {
        return TreeNodeIcon::Ref(icon);
    }
    TreeNodeIcon::glyph(drag_icon_glyph(kind))
}

fn item_icon_ref(kind: &ProjectExplorerItemKind) -> Option<IconRef> {
    Some(IconRef::from_static(match kind {
        ProjectExplorerItemKind::ProjectRoot => "cell/resources/project-identity-thumbnail",
        ProjectExplorerItemKind::Folder => "cell/navigation/folder",
        ProjectExplorerItemKind::Blueprint => "cell/resources/blueprint-scene",
        ProjectExplorerItemKind::UiDocument => "cell/resources/ui-scene",
        ProjectExplorerItemKind::Scene => "cell/resources/scene-3d",
        ProjectExplorerItemKind::Model => "cell/resources/model",
        ProjectExplorerItemKind::Prefab => "cell/resources/prefab",
        _ => return None,
    }))
}

fn drag_icon_bounds(bounds: Rect) -> Rect {
    Rect::from_min_max(
        bounds.min + Vec2::new(8.0, 6.0),
        bounds.min + Vec2::new(24.0, 22.0),
    )
}

fn drag_icon_glyph(kind: &ProjectExplorerItemKind) -> &'static str {
    match kind {
        ProjectExplorerItemKind::ProjectRoot => "▣",
        ProjectExplorerItemKind::Folder
        | ProjectExplorerItemKind::Blueprint
        | ProjectExplorerItemKind::UiDocument
        | ProjectExplorerItemKind::Scene
        | ProjectExplorerItemKind::Model
        | ProjectExplorerItemKind::Prefab => "",
        ProjectExplorerItemKind::Code => "</>",
        ProjectExplorerItemKind::Material => "M",
        ProjectExplorerItemKind::Texture | ProjectExplorerItemKind::Image => "I",
        ProjectExplorerItemKind::Font => "F",
        ProjectExplorerItemKind::Audio => "A",
        ProjectExplorerItemKind::Animation => "▶",
        ProjectExplorerItemKind::Document => "D",
        ProjectExplorerItemKind::Binary => "•",
        ProjectExplorerItemKind::Custom(_) => "C",
        ProjectExplorerItemKind::Loading => "…",
        ProjectExplorerItemKind::Error => "!",
    }
}

fn item_badge(state: ProjectExplorerItemState) -> Option<&'static str> {
    match state {
        ProjectExplorerItemState::Clean => None,
        ProjectExplorerItemState::Dirty => Some("●"),
        ProjectExplorerItemState::ReadOnly => Some("R"),
        ProjectExplorerItemState::Missing => Some("?"),
        ProjectExplorerItemState::Conflict => Some("!"),
        ProjectExplorerItemState::Generated => Some("G"),
        ProjectExplorerItemState::Loading => Some("…"),
        ProjectExplorerItemState::Error => Some("!"),
        ProjectExplorerItemState::Pending => Some("…"),
    }
}

fn is_openable(kind: &ProjectExplorerItemKind) -> bool {
    !matches!(
        kind,
        ProjectExplorerItemKind::ProjectRoot
            | ProjectExplorerItemKind::Folder
            | ProjectExplorerItemKind::Loading
            | ProjectExplorerItemKind::Error
    )
}

fn selection_key(value: &UiActionValue) -> Option<String> {
    match value {
        UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } => Some(key.clone()),
        _ => None,
    }
}

fn finite_point(point: Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn rect_intersects(left: Rect, right: Rect) -> bool {
    left.max.x >= right.min.x
        && left.min.x <= right.max.x
        && left.max.y >= right.min.y
        && left.min.y <= right.max.y
}

fn configure_tree_style(tree: &mut TreeView, theme: &eui::Theme) {
    let style = tree.style_mut();
    *style = TreeViewStyle::compact_from_theme(theme);
    style.corner_radii = CornerRadii::ZERO;
    style.focus_ring_width = 0.0;
    style.min_width = 0.0;
}

fn configure_scroll_style(scroll: &mut ScrollView, theme: &eui::Theme) {
    scroll.set_padding(Vec2::ZERO);
    scroll.set_allow_horizontal_scroll(false);
    scroll.set_allow_vertical_scroll(true);
    let style = scroll.style_mut();
    *style = PanelStyle::from_theme(theme);
    style.background = None;
    style.border_color = None;
    style.border_width = 0.0;
    style.corner_radii = CornerRadii::ZERO;
    style.shadow = None;
    style.scrollbar.overlay = true;
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

#[cfg(test)]
mod tests {
    use eui::{OverlayWidget, WidgetSurface};
    use eui::{OverlayKind, OverlayPointerPolicy};
    use eui::{UiAction, UiActionKind, UiActionValue, UiSelectionKey};

    use super::*;

    fn ready_model() -> ProjectExplorerModel {
        ProjectExplorerModel {
            generation: 1,
            state: ProjectExplorerState::Ready,
            title: "EXPLORER".into(),
            message: String::new(),
            can_undo: false,
            can_redo: false,
            items: vec![
                ProjectExplorerItem {
                    key: "project".into(),
                    parent_key: None,
                    label: "Demo".into(),
                    secondary: None,
                    tooltip: Some("Demo.cell".into()),
                    kind: ProjectExplorerItemKind::ProjectRoot,
                    state: ProjectExplorerItemState::Clean,
                    capabilities: ProjectExplorerCapabilities::default(),
                },
                ProjectExplorerItem {
                    key: "folder:Blueprints".into(),
                    parent_key: Some("project".into()),
                    label: "Blueprints".into(),
                    secondary: None,
                    tooltip: None,
                    kind: ProjectExplorerItemKind::Folder,
                    state: ProjectExplorerItemState::Clean,
                    capabilities: ProjectExplorerCapabilities::default(),
                },
                ProjectExplorerItem {
                    key: "asset:player".into(),
                    parent_key: Some("folder:Blueprints".into()),
                    label: "Player".into(),
                    secondary: Some("Blueprint".into()),
                    tooltip: None,
                    kind: ProjectExplorerItemKind::Blueprint,
                    state: ProjectExplorerItemState::Dirty,
                    capabilities: ProjectExplorerCapabilities::default(),
                },
            ],
        }
    }

    #[test]
    fn explorer_scrollbar_drag_does_not_arm_resource_drag_or_relayout_rows() {
        for overlay in [false, true] {
            explorer_scrollbar_drag_does_not_arm_resource_drag_or_relayout_rows_for_mode(overlay);
        }
    }

    fn explorer_scrollbar_drag_does_not_arm_resource_drag_or_relayout_rows_for_mode(overlay: bool) {
        let mut model = ready_model();
        for index in 0..300 {
            let mut item = model.items[2].clone();
            item.key = format!("asset:{index:04}");
            item.label = format!("Resource {index:04}");
            item.parent_key = Some("project".into());
            model.items.push(item);
        }
        let mut explorer = ProjectExplorer::new();
        explorer.set_model(model).unwrap();
        explorer.restore_tree_state(&TreeViewState {
            selected_key: None,
            expanded_keys: vec!["project".into()],
        });
        let id = explorer.id();
        let mut scene = eui::UiScene::new(explorer);
        let size = Vec2::new(320., 360.);
        scene.update(size, eui::UiInput::default());
        // 初始主题装配会重建内部 ScrollView 样式，之后再配置本用例的轨道模式。
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let explorer = widget
                .as_any_mut()
                .downcast_mut::<ProjectExplorer>()
                .unwrap();
            explorer.tree_scroll.style_mut().scrollbar.overlay = overlay;
        });
        scene.update(size, eui::UiInput::default());
        scene.with_widget(id, |widget| {
            let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
            assert_eq!(
                explorer.tree_scroll.invalidation(),
                WidgetInvalidation::Clean
            );
            assert_eq!(explorer.tree().invalidation(), WidgetInvalidation::Clean);
            assert_eq!(
                explorer.context_menu.invalidation(),
                WidgetInvalidation::Clean
            );
        });
        let idle = scene.update(size, eui::UiInput::default());
        assert_eq!(
            idle.timings.layout_passes, 0,
            "paint must consume active child invalidation"
        );
        let start = scene
            .with_widget(id, |widget| {
                let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                let viewport = explorer.tree_scroll.viewport_rect();
                let scrollbar = explorer.tree_scroll.style().scrollbar;
                assert_eq!(scrollbar.overlay, overlay);
                assert!(explorer.tree_scroll.vertical_scroll_range() > 0.);
                Vec2::new(
                    if overlay {
                        viewport.max.x - scrollbar.padding - scrollbar.thickness * 0.5
                    } else {
                        viewport.max.x + scrollbar.padding + scrollbar.thickness * 0.5
                    },
                    viewport.min.y
                        + if overlay { scrollbar.padding } else { 0. }
                        + scrollbar.min_thumb_size * 0.5,
                )
            })
            .unwrap();
        // 先 hover 显示轨道，再验证命中的是实际滚动条，而不是资源树行。
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: start,
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert!(
            scene
                .with_widget(id, |widget| {
                    let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                    explorer.tree_scroll.captures_pointer_before_children(start)
                })
                .unwrap(),
            "overlay={overlay}: 测试必须命中滚动条轨道"
        );
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        let mut last_offset = 0.;
        for delta in [24., 72., 120., 180.] {
            let frame = scene.update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: start + Vec2::new(0., delta),
                        pressed: true,
                        released: false,
                    }),
                    ..Default::default()
                },
            );
            let offset = scene
                .with_widget(id, |widget| {
                    let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                    assert!(
                        explorer.drag.candidate.is_none(),
                        "scrollbar must not arm a resource drag (layout_passes={}, offset={})",
                        frame.timings.layout_passes,
                        explorer.tree_scroll.scroll_offset().y,
                    );
                    assert!(explorer.drag.entries.is_empty());
                    explorer.tree_scroll.scroll_offset().y
                })
                .unwrap();
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(
                offset > last_offset,
                "every thumb Move must advance the viewport"
            );
            last_offset = offset;
        }
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: start + Vec2::new(0., 180.),
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
        );
        assert_drag_cleared(&scene, id);
    }

    #[test]
    fn model_builds_hierarchy_and_preserves_state_by_key() {
        let mut explorer = ProjectExplorer::new();
        explorer.set_model(ready_model()).unwrap();
        let mut state = explorer.tree_state();
        state.selected_key = Some("asset:player".into());
        state.expanded_keys = vec!["folder:Blueprints".into(), "project".into()];
        explorer.restore_tree_state(&state);

        let mut updated = ready_model();
        updated.generation = 2;
        updated.items[2].label = "Player Controller".into();
        explorer.set_model(updated).unwrap();

        assert_eq!(explorer.tree_state(), state);
        assert_eq!(explorer.visible_item_count(), 3);
    }

    #[test]
    fn selection_maps_to_select_and_preview_while_activation_pins() {
        let mut explorer = ProjectExplorer::new();
        explorer.set_model(ready_model()).unwrap();
        let selection = UiAction::new(explorer.tree_id(), UiActionKind::SelectionChanged)
            .with_value(UiActionValue::Selection {
                index: 2,
                key: Some(UiSelectionKey::Text("asset:player".into())),
            });
        assert_eq!(
            explorer.actions_from_ui(&selection),
            vec![
                ProjectExplorerAction::Select {
                    key: "asset:player".into()
                },
                ProjectExplorerAction::OpenPreview {
                    key: "asset:player".into()
                }
            ]
        );

        let activation = UiAction::new(explorer.tree_id(), UiActionKind::Activated).with_value(
            UiActionValue::Selection {
                index: 2,
                key: Some(UiSelectionKey::Text("asset:player".into())),
            },
        );
        assert_eq!(
            explorer.actions_from_ui(&activation),
            vec![ProjectExplorerAction::OpenPinned {
                key: "asset:player".into()
            }]
        );
    }

    #[test]
    fn invalid_models_reject_missing_parents_and_cycles() {
        let mut explorer = ProjectExplorer::new();
        let mut model = ready_model();
        model.items[1].parent_key = Some("missing".into());
        assert_eq!(
            explorer.set_model(model),
            Err(ProjectExplorerModelError::MissingParent("missing".into()))
        );

        let mut model = ready_model();
        model.items[0].parent_key = Some("folder:Blueprints".into());
        assert!(matches!(
            explorer.set_model(model),
            Err(ProjectExplorerModelError::Cycle(_))
        ));
    }

    #[test]
    fn first_frame_and_large_model_are_visible() {
        let mut explorer = ProjectExplorer::new();
        let mut model = ready_model();
        for index in 0..10_000 {
            model.items.push(ProjectExplorerItem {
                key: format!("asset:{index}"),
                parent_key: Some("folder:Blueprints".into()),
                label: format!("Asset {index:05}"),
                secondary: None,
                tooltip: None,
                kind: ProjectExplorerItemKind::Binary,
                state: ProjectExplorerItemState::Clean,
                capabilities: ProjectExplorerCapabilities::default(),
            });
        }
        explorer.set_model(model).unwrap();
        explorer.restore_tree_state(&TreeViewState {
            selected_key: None,
            expanded_keys: vec!["project".into(), "folder:Blueprints".into()],
        });
        explorer.layout(Vec2::ZERO, Vec2::new(260.0, 240.0));
        let mut font = eui::FontAtlas::default();
        let mut renderer = eui::Renderer::new(&mut font, None);
        explorer.render(&mut renderer);
        let mesh = renderer.into_mesh();

        assert_eq!(explorer.visible_item_count(), 10_003);
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
        assert_eq!(explorer.tree_scroll.bounds().height(), 205.0);
        assert!(explorer.tree_scroll.vertical_scroll_range() > 0.0);
        assert_eq!(explorer.tree().style().border_color, None);
        assert_eq!(explorer.tree().style().border_width, 0.0);
    }

    #[test]
    fn secondary_click_opens_rename_delete_context_menu() {
        let mut model = ready_model();
        model.items[2].capabilities.rename = true;
        model.items[2].capabilities.delete = true;
        let mut explorer = ProjectExplorer::new();
        explorer.set_model(model).unwrap();
        explorer.restore_tree_state(&TreeViewState {
            selected_key: None,
            expanded_keys: vec!["project".into(), "folder:Blueprints".into()],
        });
        let explorer_id = explorer.id();
        let context_id = explorer.context_menu.id();
        let mut scene = eui::UiScene::new(explorer);
        let size = Vec2::new(260.0, 300.0);
        scene.update(size, eui::UiInput::default());
        let row = scene
            .with_widget(explorer_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectExplorer>()
                    .unwrap()
                    .tree()
                    .row_bounds_for_key("asset:player")
                    .unwrap()
            })
            .unwrap();
        let position = (row.min + row.max) * 0.5;
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                secondary_pointer_pressed: true,
                ..eui::UiInput::default()
            },
        );

        assert_eq!(scene.overlay_manager().entries().len(), 1);
        let menu = scene
            .with_widget(context_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ContextMenu>()
                    .unwrap()
                    .clone()
            })
            .unwrap();
        assert!(menu.is_visible());
        assert_eq!(
            menu.items()
                .iter()
                .map(|item| (item.label.as_str(), item.enabled))
                .collect::<Vec<_>>(),
            vec![("重命名", true), ("删除", true)]
        );

        let rename_action = UiAction::new(context_id, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::StableId(
                    scene
                        .with_widget(explorer_id, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<ProjectExplorer>()
                                .unwrap()
                                .context_rename
                        })
                        .unwrap(),
                )),
            },
        );
        let mapped = scene
            .with_widget_mut(explorer_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .unwrap()
                    .actions_from_ui(&rename_action)
            })
            .unwrap();
        assert_eq!(
            mapped,
            vec![ProjectExplorerAction::BeginRename {
                key: "asset:player".into()
            }]
        );
        assert_eq!(
            scene
                .with_widget(explorer_id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectExplorer>()
                        .unwrap()
                        .rename_target()
                        .map(str::to_owned)
                })
                .flatten(),
            Some("asset:player".into())
        );
    }

    #[test]
    fn pointer_drag_emits_transactional_tree_drop_action() {
        let mut model = ready_model();
        model.items[0].capabilities.create = true;
        model.items[1].capabilities.create = true;
        model.items[2].capabilities.duplicate = true;
        model.items.push(ProjectExplorerItem {
            key: "folder:UI".into(),
            parent_key: Some("project".into()),
            label: "UI".into(),
            secondary: None,
            tooltip: None,
            kind: ProjectExplorerItemKind::Folder,
            state: ProjectExplorerItemState::Clean,
            capabilities: ProjectExplorerCapabilities {
                create: true,
                ..ProjectExplorerCapabilities::default()
            },
        });
        let mut explorer = ProjectExplorer::new();
        explorer.set_model(model).unwrap();
        explorer.restore_tree_state(&TreeViewState {
            selected_key: Some("asset:player".into()),
            expanded_keys: vec!["project".into(), "folder:Blueprints".into()],
        });
        let explorer_id = explorer.id();
        let mut scene = eui::UiScene::new(explorer);
        let size = Vec2::new(260.0, 320.0);
        scene.update(size, eui::UiInput::default());
        let (source, target) = scene
            .with_widget(explorer_id, |widget| {
                let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                (
                    explorer.tree().row_bounds_for_key("asset:player").unwrap(),
                    explorer.tree().row_bounds_for_key("folder:UI").unwrap(),
                )
            })
            .unwrap();
        let source = (source.min + source.max) * 0.5;
        let target = (target.min + target.max) * 0.5;
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: source,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..eui::UiInput::default()
            },
        );
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                ..eui::UiInput::default()
            },
        );
        let preview = scene
            .overlay_manager()
            .entries()
            .iter()
            .find(|entry| entry.owner == explorer_id && entry.kind == OverlayKind::DragPreview)
            .cloned()
            .expect("active tree drag should register a global drag preview");
        assert_eq!(preview.pointer_policy, OverlayPointerPolicy::PassThrough);
        assert_eq!(preview.bounds.min, target + Vec2::new(12.0, 12.0));
        let preview_mesh = scene
            .with_widget(explorer_id, |widget| {
                let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                let mut requests = IconRequestCollector::new(preview.bounds, 2.0);
                explorer.collect_icon_requests(&mut requests);
                assert_eq!(requests.len(), 1, "drag preview prepares its scene icon");
                assert_eq!(drag_icon_bounds(preview.bounds).size(), Vec2::splat(16.0));
                let mut font = eui::FontAtlas::default();
                let mut renderer = eui::Renderer::new(&mut font, None);
                explorer.render_overlay(&mut renderer);
                renderer.into_mesh()
            })
            .unwrap();
        assert!(!preview_mesh.vertices.is_empty());
        assert!(!preview_mesh.glyphs.is_empty());
        let (drag_target, drag_label, drag_icon) = scene
            .with_widget(explorer_id, |widget| {
                let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                let candidate = explorer.drag.candidate.as_ref().unwrap();
                let item = explorer.items.get(&candidate.key).unwrap();
                (
                    explorer.drag_target.clone(),
                    item.label.clone(),
                    item_icon_ref(&item.kind),
                )
            })
            .unwrap();
        assert_eq!(drag_target.as_deref(), Some("folder:UI"));
        assert_eq!(drag_label, "Player");
        assert_eq!(
            drag_icon.as_ref().map(IconRef::as_str),
            Some("cell/resources/blueprint-scene")
        );
        let dropped = scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                ..eui::UiInput::default()
            },
        );
        assert!(
            scene.overlay_manager().entries().iter().all(|entry| {
                entry.owner != explorer_id || entry.kind != OverlayKind::DragPreview
            })
        );
        let action = dropped
            .actions
            .iter()
            .find(|action| action.source == explorer_id && action.kind == UiActionKind::Moved)
            .cloned()
            .expect("drag release should emit a ProjectExplorer move action");
        let mapped = scene
            .with_widget_mut(explorer_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .unwrap()
                    .actions_from_ui(&action)
            })
            .unwrap();
        assert_eq!(
            mapped,
            vec![ProjectExplorerAction::DropEntries {
                keys: vec!["asset:player".into()],
                destination_key: "folder:UI".into(),
                copy: false,
            }]
        );
    }

    fn external_target(
        key: &str,
        bounds: Rect,
        accepted: &[&str],
    ) -> ProjectExplorerExternalDropTarget {
        ProjectExplorerExternalDropTarget {
            key: key.into(),
            bounds,
            accepted_keys: accepted.iter().map(|key| (*key).into()).collect(),
        }
    }

    fn external_bounds() -> Rect {
        Rect::from_min_max(Vec2::new(340., 80.), Vec2::new(650., 300.))
    }

    fn external_drag_scene() -> (eui::UiScene, WidgetId, Vec2, Vec2) {
        let mut model = ready_model();
        let mut other = model.items[2].clone();
        other.key = "asset:other".into();
        other.label = "Other".into();
        model.items.push(other);
        let mut explorer = ProjectExplorer::new();
        explorer.set_model(model).unwrap();
        explorer.restore_tree_state(&TreeViewState {
            selected_key: Some("asset:player".into()),
            expanded_keys: vec!["project".into(), "folder:Blueprints".into()],
        });
        explorer
            .set_external_drop_targets(vec![external_target(
                "viewport",
                external_bounds(),
                &["asset:player"],
            )])
            .unwrap();
        let id = explorer.id();
        let frame = eui::Frame::none().with_inner_margin(eui::Margin::new(20., 420., 30., 50.));
        let mut scene = eui::UiScene::new(eui::FrameContainer::new(frame, Box::new(explorer)));
        let size = Vec2::new(700., 400.);
        scene.update(size, eui::UiInput::default());
        let source = scene
            .with_widget(id, |widget| {
                let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                assert_eq!(explorer.bounds.min, Vec2::new(20., 30.));
                assert_eq!(explorer.bounds.size(), Vec2::new(260., 320.));
                let row = explorer.tree().row_bounds_for_key("asset:player").unwrap();
                (row.min + row.max) * 0.5 - explorer.tree_scroll.scroll_offset()
            })
            .unwrap();
        (scene, id, size, source)
    }

    fn begin_routed_drag(scene: &mut eui::UiScene, size: Vec2, source: Vec2, position: Vec2) {
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: source,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
        );
    }

    fn end_routed_drag(scene: &mut eui::UiScene, size: Vec2, position: Vec2) -> eui::UiFrame {
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
        )
    }

    fn mapped_actions(
        scene: &mut eui::UiScene,
        id: WidgetId,
        frame: &eui::UiFrame,
    ) -> Vec<ProjectExplorerAction> {
        scene
            .with_widget_mut(id, |widget| {
                let explorer = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .unwrap();
                frame
                    .actions
                    .iter()
                    .flat_map(|action| explorer.actions_from_ui(action))
                    .collect()
            })
            .unwrap()
    }

    fn assert_drag_cleared(scene: &eui::UiScene, id: WidgetId) {
        scene
            .with_widget(id, |widget| {
                let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                assert!(explorer.drag.candidate.is_none());
                assert!(explorer.drag.entries.is_empty());
                assert!(!explorer.drag_has_target());
            })
            .unwrap();
        assert!(
            scene
                .overlay_manager()
                .entries()
                .iter()
                .all(|entry| { entry.owner != id || entry.kind != OverlayKind::DragPreview })
        );
    }

    #[test]
    fn pointer_external_drop_emits_one_custom_intent_in_scene_coordinates() {
        let (mut scene, id, size, source) = external_drag_scene();
        let target = Vec2::new(420., 180.);
        begin_routed_drag(&mut scene, size, source, target);
        scene
            .with_widget(id, |widget| {
                let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                assert!(explorer.drag_has_target());
                assert!(explorer.drag_target.is_none());
                assert_eq!(explorer.external_drag_target.as_deref(), Some("viewport"));
            })
            .unwrap();
        assert!(scene.overlay_manager().entries().iter().any(|entry| {
            entry.owner == id
                && entry.kind == OverlayKind::DragPreview
                && entry.bounds.min == target + Vec2::new(12., 12.)
        }));
        let frame = end_routed_drag(&mut scene, size, target);
        assert!(
            frame
                .actions
                .iter()
                .all(|action| action.source != id || action.kind != UiActionKind::Moved)
        );
        let custom = frame
            .actions
            .iter()
            .find(|action| action.source == id && action.kind == UiActionKind::Custom)
            .unwrap();
        assert_eq!(custom.value, UiActionValue::Text("external_drop".into()));
        assert_eq!(
            mapped_actions(&mut scene, id, &frame),
            vec![ProjectExplorerAction::DropOnTarget {
                keys: vec!["asset:player".into()],
                target: "viewport".into(),
                position: target,
            }]
        );
        assert!(mapped_actions(&mut scene, id, &frame).is_empty());
        assert_drag_cleared(&scene, id);
    }

    #[test]
    fn pointer_external_drop_uses_release_position_and_stable_overlap_priority() {
        let (mut scene, id, size, source) = external_drag_scene();
        let left = Rect::from_min_max(Vec2::new(340., 80.), Vec2::new(470., 300.));
        let right = Rect::from_min_max(Vec2::new(480., 80.), Vec2::new(650., 300.));
        scene
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .unwrap()
                    .set_external_drop_targets(vec![
                        external_target("left", left, &["asset:player"]),
                        external_target("right", right, &["asset:player"]),
                        external_target("overlap", right, &["asset:player"]),
                    ])
                    .unwrap();
            })
            .unwrap();
        begin_routed_drag(&mut scene, size, source, Vec2::new(400., 160.));
        let position = Vec2::new(550., 180.);
        let frame = end_routed_drag(&mut scene, size, position);
        assert_eq!(
            mapped_actions(&mut scene, id, &frame),
            vec![ProjectExplorerAction::DropOnTarget {
                keys: vec!["asset:player".into()],
                target: "right".into(),
                position,
            }]
        );
        assert_drag_cleared(&scene, id);

        begin_routed_drag(&mut scene, size, source, position);
        let frame = end_routed_drag(&mut scene, size, Vec2::new(680., 350.));
        assert!(mapped_actions(&mut scene, id, &frame).is_empty());
        assert_drag_cleared(&scene, id);
    }

    #[test]
    fn pointer_external_drop_requires_every_selected_key_and_fresh_authorization() {
        for invalidate in 0..4 {
            let (mut scene, id, size, source) = external_drag_scene();
            if invalidate == 0 {
                scene
                    .with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<ProjectExplorer>()
                            .unwrap()
                            .set_multi_selection(vec!["asset:player".into(), "asset:other".into()])
                            .unwrap();
                    })
                    .unwrap();
            }
            let position = Vec2::new(420., 180.);
            begin_routed_drag(&mut scene, size, source, position);
            scene
                .with_widget_mut(id, |widget| {
                    let explorer = widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .unwrap();
                    match invalidate {
                        0 => assert!(
                            !explorer.drag_has_target(),
                            "partial selection must be rejected"
                        ),
                        1 => explorer.set_external_drop_targets(Vec::new()).unwrap(),
                        2 | 3 => {
                            let mut model = explorer.model().clone();
                            model.generation += 1;
                            if invalidate == 3 {
                                model.items.retain(|item| item.key != "asset:player");
                            }
                            explorer.set_model(model).unwrap();
                            assert!(explorer.external_drop_targets.is_empty());
                        }
                        _ => unreachable!(),
                    }
                })
                .unwrap();
            let frame = end_routed_drag(&mut scene, size, position);
            assert!(mapped_actions(&mut scene, id, &frame).is_empty());
            assert_drag_cleared(&scene, id);
        }
    }

    #[test]
    fn cancelled_tree_drag_cannot_rearm_a_click_until_a_new_down() {
        for escape in [false, true] {
            let (mut scene, id, size, source) = external_drag_scene();
            begin_routed_drag(&mut scene, size, source, source + Vec2::new(10., 0.));
            scene
                .with_widget_mut(id, |widget| {
                    let explorer = widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .unwrap();
                    explorer.select_tree_key("asset:other");
                    if !escape {
                        explorer.cancel_drag();
                    }
                })
                .unwrap();
            let frame = scene.update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: source,
                        pressed: true,
                        released: false,
                    }),
                    cancel: escape,
                    ..Default::default()
                },
            );
            assert!(mapped_actions(&mut scene, id, &frame).is_empty());
            // A held-pointer Move after Escape must not establish a new child press.
            scene.update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: source,
                        pressed: true,
                        released: false,
                    }),
                    ..Default::default()
                },
            );
            let frame = end_routed_drag(&mut scene, size, source);
            assert!(mapped_actions(&mut scene, id, &frame).is_empty());
            scene
                .with_widget(id, |widget| {
                    let explorer = widget.as_any().downcast_ref::<ProjectExplorer>().unwrap();
                    assert_eq!(explorer.selected_key(), Some("asset:other".into()));
                })
                .unwrap();
            assert_drag_cleared(&scene, id);
        }
    }

    #[test]
    fn pointer_external_drop_cancel_releases_state_without_a_move() {
        for cancel in 0..3 {
            let (mut scene, id, size, source) = external_drag_scene();
            let position = Vec2::new(420., 180.);
            begin_routed_drag(&mut scene, size, source, position);
            let frame = match cancel {
                0 => scene.update(size, eui::UiInput::default()),
                1 => scene.update(
                    size,
                    eui::UiInput {
                        window_focused: Some(false),
                        ..Default::default()
                    },
                ),
                2 => {
                    scene
                        .with_widget_mut(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<ProjectExplorer>()
                                .unwrap()
                                .cancel_drag();
                        })
                        .unwrap();
                    end_routed_drag(&mut scene, size, position)
                }
                _ => unreachable!(),
            };
            assert!(mapped_actions(&mut scene, id, &frame).is_empty());
            assert_drag_cleared(&scene, id);
            let frame = end_routed_drag(&mut scene, size, position);
            assert!(mapped_actions(&mut scene, id, &frame).is_empty());
            scene.update(
                size,
                eui::UiInput {
                    window_focused: Some(true),
                    ..Default::default()
                },
            );
            begin_routed_drag(&mut scene, size, source, position);
            let frame = end_routed_drag(&mut scene, size, position);
            assert!(matches!(
                mapped_actions(&mut scene, id, &frame).as_slice(),
                [ProjectExplorerAction::DropOnTarget { .. }]
            ));
        }
    }

    #[test]
    fn pointer_internal_folder_drop_takes_precedence_over_external_overlap() {
        let (mut scene, id, size, source) = external_drag_scene();
        let folder = scene
            .with_widget_mut(id, |widget| {
                let explorer = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .unwrap();
                explorer
                    .set_external_drop_targets(vec![external_target(
                        "overlap",
                        Rect::from_min_max(Vec2::ZERO, size),
                        &["asset:player"],
                    )])
                    .unwrap();
                let row = explorer
                    .tree()
                    .row_bounds_for_key("folder:Blueprints")
                    .unwrap();
                (row.min + row.max) * 0.5
            })
            .unwrap();
        begin_routed_drag(&mut scene, size, source, folder);
        let frame = end_routed_drag(&mut scene, size, folder);
        assert_eq!(
            mapped_actions(&mut scene, id, &frame),
            vec![ProjectExplorerAction::DropEntries {
                keys: vec!["asset:player".into()],
                destination_key: "folder:Blueprints".into(),
                copy: false,
            }]
        );
        assert_drag_cleared(&scene, id);

        begin_routed_drag(&mut scene, size, source, source + Vec2::new(8., 0.));
        let frame = end_routed_drag(&mut scene, size, source);
        assert!(
            mapped_actions(&mut scene, id, &frame).is_empty(),
            "an asset row cannot become an external target"
        );
        assert_drag_cleared(&scene, id);
    }

    #[test]
    fn queued_pointer_drops_preserve_each_completed_intent_before_a_later_cancel() {
        let (scene, id, size, source) = external_drag_scene();
        let mut runtime = eui::UiRuntime::new(scene);
        let positions = [Vec2::new(400., 140.), Vec2::new(550., 240.)];
        for position in positions {
            runtime.pointer_moved(source);
            runtime.pointer_pressed();
            runtime.pointer_moved(position);
            runtime.pointer_released();
        }
        runtime.pointer_moved(source);
        runtime.pointer_pressed();
        runtime.pointer_moved(positions[0]);
        runtime.pointer_left();
        let frame = runtime.update(size);
        let drops: Vec<_> = mapped_actions(runtime.scene_mut(), id, &frame)
            .into_iter()
            .filter(|action| matches!(action, ProjectExplorerAction::DropOnTarget { .. }))
            .collect();
        assert_eq!(
            drops,
            positions
                .into_iter()
                .map(|position| ProjectExplorerAction::DropOnTarget {
                    keys: vec!["asset:player".into()],
                    target: "viewport".into(),
                    position,
                })
                .collect::<Vec<_>>()
        );
        assert!(
            mapped_actions(runtime.scene_mut(), id, &frame)
                .into_iter()
                .all(|action| !matches!(action, ProjectExplorerAction::DropOnTarget { .. }))
        );
        assert_drag_cleared(runtime.scene(), id);
    }

    #[test]
    fn external_drop_configuration_rejects_invalid_input_atomically() {
        let mut explorer = ProjectExplorer::new();
        explorer.set_model(ready_model()).unwrap();
        let valid = external_target("viewport", external_bounds(), &["asset:player"]);
        explorer
            .set_external_drop_targets(vec![valid.clone()])
            .unwrap();
        let invalid = [
            vec![external_target("", external_bounds(), &["asset:player"])],
            vec![valid.clone(), valid.clone()],
            vec![external_target(
                "bad",
                Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                &["asset:player"],
            )],
            vec![external_target(
                "bad",
                Rect::from_min_max(Vec2::ZERO, Vec2::new(f32::NAN, 1.)),
                &["asset:player"],
            )],
            vec![external_target("bad", external_bounds(), &["missing"])],
            vec![valid.clone(); 33],
            vec![ProjectExplorerExternalDropTarget {
                key: "too-many-keys".into(),
                bounds: external_bounds(),
                accepted_keys: vec!["asset:player".into(); 65_537],
            }],
        ];
        for targets in invalid {
            assert!(explorer.set_external_drop_targets(targets).is_err());
            assert_eq!(explorer.external_drop_targets, vec![valid.clone()]);
        }
    }

    #[test]
    fn writable_toolbar_maps_to_semantic_actions_and_rename_cancel_is_non_mutating() {
        let mut model = ready_model();
        model.can_undo = true;
        model.can_redo = true;
        model.items[0].capabilities.create = true;
        model.items[1].capabilities.create = true;
        model.items[1].capabilities.rename = true;
        model.items[1].capabilities.delete = true;
        model.items[2].capabilities.rename = true;
        model.items[2].capabilities.duplicate = true;
        model.items[2].capabilities.delete = true;
        let mut explorer = ProjectExplorer::new();
        explorer.set_model(model).unwrap();
        explorer.restore_tree_state(&TreeViewState {
            selected_key: Some("asset:player".into()),
            expanded_keys: vec!["project".into(), "folder:Blueprints".into()],
        });

        assert_eq!(explorer.activate_toolbar(2), Some("begin_rename"));
        assert_eq!(explorer.rename_target(), Some("asset:player"));
        let begin = UiAction::new(explorer.id(), UiActionKind::Activated)
            .with_value(UiActionValue::Text("begin_rename".into()));
        assert_eq!(
            explorer.actions_from_ui(&begin),
            vec![ProjectExplorerAction::BeginRename {
                key: "asset:player".into()
            }]
        );
        let submit = UiAction::new(explorer.rename_input.id(), UiActionKind::Submitted)
            .with_value(UiActionValue::Text("Hero".into()));
        assert_eq!(
            explorer.actions_from_ui(&submit),
            vec![ProjectExplorerAction::CommitRename {
                key: "asset:player".into(),
                name: "Hero".into(),
            }]
        );
        let tree_id = explorer.tree_id();
        let rename_id = explorer.rename_input_id();
        let mut scene = eui::UiScene::new(explorer);
        let size = Vec2::new(260.0, 320.0);
        scene.update(size, eui::UiInput::default());
        scene.request_focus(rename_id);
        scene.update(size, eui::UiInput::default());
        scene.request_focus(tree_id);
        scene.update(size, eui::UiInput::default());
        let explorer = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<ProjectExplorer>()
            .unwrap();
        assert_eq!(explorer.rename_target(), None);
        assert_eq!(explorer.model().items[2].label, "Player");

        assert_eq!(explorer.activate_toolbar(4), Some("delete_impact"));
        let impact = UiAction::new(explorer.id(), UiActionKind::Activated)
            .with_value(UiActionValue::Text("delete_impact".into()));
        assert_eq!(
            explorer.actions_from_ui(&impact),
            vec![ProjectExplorerAction::DeleteImpactRequested {
                key: "asset:player".into()
            }]
        );
        assert_eq!(explorer.activate_toolbar(4), Some("delete_confirmed"));
        let confirmed = UiAction::new(explorer.id(), UiActionKind::Activated)
            .with_value(UiActionValue::Text("delete_confirmed".into()));
        assert_eq!(
            explorer.actions_from_ui(&confirmed),
            vec![ProjectExplorerAction::DeleteConfirmed {
                key: "asset:player".into()
            }]
        );

        for (index, expected) in [
            (5, ProjectExplorerAction::Undo),
            (6, ProjectExplorerAction::Redo),
        ] {
            let command = explorer.activate_toolbar(index).unwrap();
            let action = UiAction::new(explorer.id(), UiActionKind::Activated)
                .with_value(UiActionValue::Text(command.into()));
            assert_eq!(explorer.actions_from_ui(&action), vec![expected]);
        }
    }

    #[test]
    fn multi_selection_drag_drop_and_external_import_emit_one_semantic_action() {
        let mut model = ready_model();
        model.items[0].capabilities.create = true;
        model.items[1].capabilities.create = true;
        model.items[2].capabilities.duplicate = true;
        model.items.push(ProjectExplorerItem {
            key: "asset:other".into(),
            parent_key: Some("folder:Blueprints".into()),
            label: "Other".into(),
            secondary: None,
            tooltip: None,
            kind: ProjectExplorerItemKind::Blueprint,
            state: ProjectExplorerItemState::Clean,
            capabilities: ProjectExplorerCapabilities {
                duplicate: true,
                ..ProjectExplorerCapabilities::default()
            },
        });
        let mut explorer = ProjectExplorer::new();
        explorer.set_model(model).unwrap();
        explorer
            .set_multi_selection(["asset:player".into(), "asset:other".into()])
            .unwrap();
        assert!(explorer.begin_drag());
        assert_eq!(
            explorer.drop_on("folder:Blueprints", true),
            Some(ProjectExplorerAction::DropEntries {
                keys: vec!["asset:other".into(), "asset:player".into()],
                destination_key: "folder:Blueprints".into(),
                copy: true,
            })
        );
        assert_eq!(
            explorer.import_files(
                "folder:Blueprints",
                vec![ProjectExplorerImportFile {
                    name: "Imported.prefab".into(),
                    bytes: vec![1, 2, 3],
                }]
            ),
            Some(ProjectExplorerAction::ImportFiles {
                destination_key: "folder:Blueprints".into(),
                files: vec![ProjectExplorerImportFile {
                    name: "Imported.prefab".into(),
                    bytes: vec![1, 2, 3],
                }],
            })
        );
    }
}
