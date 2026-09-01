use std::collections::{BTreeMap, BTreeSet};

use eui::{
    EventState, SemanticsRole, TextInput, TreeNode, TreeNodeIcon, TreeView, TreeViewState,
    UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId, WidgetInvalidation,
    WidgetSemantics, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, SvgIcon, Vec2};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const PROJECT_ICON_SVG: &str = r##"<svg viewBox="0 0 24 24"><path d="M5 4 H19 A2 2 0 0 1 21 6 V18 A2 2 0 0 1 19 20 H5 A2 2 0 0 1 3 18 V6 A2 2 0 0 1 5 4 Z M3 16 H21 M6 13 L9 10 L12 13 L14 11 L18 16 M18 8 A1.5 1.5 0 1 0 15 8 A1.5 1.5 0 1 0 18 8 M6 18 H13" fill="none" stroke="#000" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;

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

#[derive(Clone, Debug, Eq, PartialEq)]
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
    tree: TreeView,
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
    drag_keys: Vec<String>,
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
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            model: ProjectExplorerModel::default(),
            items: BTreeMap::new(),
            tree: TreeView::new(),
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
            drag_keys: Vec::new(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn model(&self) -> &ProjectExplorerModel {
        &self.model
    }

    pub fn tree_id(&self) -> WidgetId {
        self.tree.id()
    }

    pub fn tree_state(&self) -> TreeViewState {
        self.tree.state()
    }

    pub fn restore_tree_state(&mut self, state: &TreeViewState) {
        self.tree.restore_state(state);
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_model(
        &mut self,
        model: ProjectExplorerModel,
    ) -> Result<(), ProjectExplorerModelError> {
        let previous_state = self.tree.state();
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
        self.tree.set_roots(roots);
        if preserve_state {
            self.tree.restore_state(&previous_state);
        }
        self.items = items;
        self.model = model;
        self.multi_selected_keys
            .retain(|key| self.items.contains_key(key));
        self.drag_keys.retain(|key| self.items.contains_key(key));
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

    pub fn actions_from_ui(&self, action: &UiAction) -> Vec<ProjectExplorerAction> {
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
        if action.source != self.tree.id() {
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
        let keys = self.selected_keys();
        if keys.is_empty() {
            return false;
        }
        self.drag_keys = keys;
        true
    }

    pub fn cancel_drag(&mut self) {
        self.drag_keys.clear();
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
        ) || self.drag_keys.is_empty()
        {
            return None;
        }
        let keys = std::mem::take(&mut self.drag_keys);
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
        self.tree.state().selected_key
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
        collapse(self.tree.roots_mut());
        self.layout_dirty = true;
        self.dirty = true;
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
            self.style.header_height + rename_height + self.tree.preferred_size().y,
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
        self.tree.layout(
            tree_origin,
            Vec2::new(max_size.x, (self.bounds.max.y - content_y).max(0.0)),
        );
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn update_frame(
        &mut self,
        _delta_seconds: f32,
        _motion_theme: eui::MotionTheme,
    ) -> WidgetUpdate {
        if self.rename_target.is_some() {
            if self.rename_was_focused && !self.rename_input.is_focused() {
                self.cancel_rename();
                return WidgetUpdate {
                    layout_requested: true,
                    ..WidgetUpdate::default()
                };
            }
            self.rename_was_focused |= self.rename_input.is_focused();
        }
        WidgetUpdate::default()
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
            renderer.render_widget(&self.tree);
        }
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: eui::MotionTheme,
    ) -> WidgetUpdate {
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
        update
    }

    fn is_focusable(&self) -> bool {
        false
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Project Explorer")
    }

    fn is_dirty(&self) -> bool {
        self.dirty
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
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.tree);
        if self.rename_target.is_some() {
            visitor(&self.rename_input);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.tree);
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
            self.tree.apply_theme(theme);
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
    if matches!(kind, ProjectExplorerItemKind::ProjectRoot) {
        return TreeNodeIcon::svg_stroke(
            std::sync::Arc::new(
                SvgIcon::parse(PROJECT_ICON_SVG).expect("built-in project icon must remain valid"),
            ),
            1.75,
        );
    }
    TreeNodeIcon::glyph(match kind {
        ProjectExplorerItemKind::ProjectRoot => unreachable!(),
        ProjectExplorerItemKind::Folder => "▱",
        ProjectExplorerItemKind::Blueprint => "B",
        ProjectExplorerItemKind::UiDocument => "U",
        ProjectExplorerItemKind::Scene => "S",
        ProjectExplorerItemKind::Prefab => "P",
        ProjectExplorerItemKind::Code => "</>",
        ProjectExplorerItemKind::Model => "3D",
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
    })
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

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

#[cfg(test)]
mod tests {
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
        explorer.layout(Vec2::ZERO, Vec2::new(260.0, 700.0));
        let mut font = eui::FontAtlas::default();
        let mut renderer = eui::Renderer::new(&mut font, None);
        explorer.render(&mut renderer);
        let mesh = renderer.into_mesh();

        assert_eq!(explorer.visible_item_count(), 10_003);
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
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
        explorer.rename_input.apply_event_state(
            EventState {
                focus: true,
                ..EventState::default()
            },
            0.0,
            eui::MotionTheme::default(),
        );
        explorer.update_frame(0.0, eui::MotionTheme::default());
        explorer.rename_input.apply_event_state(
            EventState::default(),
            0.0,
            eui::MotionTheme::default(),
        );
        explorer.update_frame(0.0, eui::MotionTheme::default());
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
