use crate::project_drag;
use math::{Color32, Rect, Vec2};
use serde::{Deserialize, Serialize};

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

