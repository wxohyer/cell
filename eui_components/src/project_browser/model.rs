use super::*;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectBrowserViewMode {
    #[default]
    Tiles,
    List,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum ProjectBrowserSourceOrigin {
    Project,
    Library,
    Package,
    Custom(String),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProjectBrowserSourceCapabilities {
    pub browse: bool,
    pub mutate: bool,
    pub import: bool,
    pub instantiate: bool,
}

impl ProjectBrowserSourceCapabilities {
    pub const fn project() -> Self {
        Self {
            browse: true,
            mutate: true,
            import: true,
            instantiate: true,
        }
    }

    pub const fn read_only_library() -> Self {
        Self {
            browse: true,
            mutate: false,
            import: false,
            instantiate: true,
        }
    }

    pub const fn read_only_project() -> Self {
        Self {
            browse: true,
            mutate: false,
            import: false,
            instantiate: false,
        }
    }
}

impl Default for ProjectBrowserSourceCapabilities {
    fn default() -> Self {
        Self::project()
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProjectBrowserSource {
    pub id: String,
    pub label: String,
    pub origin: ProjectBrowserSourceOrigin,
    pub capabilities: ProjectBrowserSourceCapabilities,
}

impl ProjectBrowserSource {
    pub fn project(label: impl Into<String>) -> Self {
        Self {
            id: DEFAULT_SOURCE_ID.into(),
            label: label.into(),
            origin: ProjectBrowserSourceOrigin::Project,
            capabilities: ProjectBrowserSourceCapabilities::project(),
        }
    }

    pub fn read_only_project(label: impl Into<String>) -> Self {
        Self {
            id: DEFAULT_SOURCE_ID.into(),
            label: label.into(),
            origin: ProjectBrowserSourceOrigin::Project,
            capabilities: ProjectBrowserSourceCapabilities::read_only_project(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProjectBrowserSourceModel {
    pub source: ProjectBrowserSource,
    pub explorer: ProjectExplorerModel,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ProjectBrowserLocation {
    pub source_id: String,
    pub entry_key: String,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ProjectBrowserEntryRef {
    pub source_id: String,
    pub entry_key: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ProjectBrowserState {
    pub current_location: Option<ProjectBrowserLocation>,
    pub back_stack: Vec<ProjectBrowserLocation>,
    pub forward_stack: Vec<ProjectBrowserLocation>,
    pub selected_entry: Option<ProjectBrowserEntryRef>,
    #[serde(default)]
    pub selected_entries: Vec<ProjectBrowserEntryRef>,
    pub expanded_source_locations: Vec<ProjectBrowserLocation>,
    pub source_tree_visible: bool,
    pub asset_view_visible: bool,
    /// Optional user preference; None uses the width supplied by the browser style.
    #[serde(default)]
    pub source_width: Option<f32>,
    pub view_mode: ProjectBrowserViewMode,
    pub maximized: bool,
    pub source_scroll_offset: [f32; 2],
    pub asset_scroll_offset: [f32; 2],
}

impl Default for ProjectBrowserState {
    fn default() -> Self {
        Self {
            current_location: None,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            selected_entry: None,
            selected_entries: Vec::new(),
            expanded_source_locations: Vec::new(),
            source_tree_visible: true,
            asset_view_visible: true,
            source_width: None,
            view_mode: ProjectBrowserViewMode::Tiles,
            maximized: false,
            source_scroll_offset: [0.0, 0.0],
            asset_scroll_offset: [0.0, 0.0],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProjectBrowserAction {
    /// Read-only OS navigation, bound to the original source and host session.
    RevealInFileManager {
        target: ProjectBrowserEntryRef,
        source_root: String,
        source_generation: u64,
        host_generation: u64,
    },
    CreateAsset {
        destination: ProjectBrowserEntryRef,
        template: ProjectBrowserAssetTemplate,
    },
    Explorer {
        source_id: String,
        action: ProjectExplorerAction,
    },
    Import3d {
        destination: ProjectBrowserEntryRef,
    },
    ImportAudio {
        destination: ProjectBrowserEntryRef,
    },
    ImportEffect {
        destination: ProjectBrowserEntryRef,
    },
    ImportPackage {
        destination: ProjectBrowserEntryRef,
    },
    ExportPackage {
        entries: Vec<ProjectBrowserEntryRef>,
    },
    MaximizeRequested {
        maximized: bool,
    },
    StateChanged,
}

/// Resource creation intent; document defaults and persistence belong to the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ProjectBrowserAssetTemplate {
    Blueprint,
    Ui,
    Scene,
    Prefab,
    RenderRecipe,
    ParticleSystem,
}
impl ProjectBrowserAssetTemplate {
    pub const ALL: [Self; 6] = [
        Self::Blueprint,
        Self::Ui,
        Self::Scene,
        Self::Prefab,
        Self::RenderRecipe,
        Self::ParticleSystem,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Blueprint => "创建蓝图",
            Self::Ui => "创建 UI",
            Self::Scene => "创建场景",
            Self::Prefab => "创建预设件",
            Self::RenderRecipe => "创建渲染配方",
            Self::ParticleSystem => "创建特效",
        }
    }
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum ProjectBrowserModelError {
    #[error("project browser source id is empty")]
    EmptySourceId,
    #[error("duplicate project browser source: {0}")]
    DuplicateSource(String),
    #[error("project browser source has invalid reserved identity: {0}")]
    InvalidProjectSourceIdentity(String),
    #[error("project browser entry key is empty")]
    EmptyEntryKey,
    #[error("duplicate project browser entry: {0}")]
    DuplicateEntry(String),
    #[error("project browser entry has missing parent: {0}")]
    MissingParent(String),
    #[error("project browser hierarchy contains a cycle at: {0}")]
    Cycle(String),
    #[error("project browser location is invalid: {0}")]
    InvalidLocation(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectBrowserStyle {
    pub header_height: f32,
    pub source_width: f32,
    pub row_height: f32,
    pub tile_width: f32,
    pub tile_height: f32,
    pub gap: f32,
    pub padding: f32,
    pub background: Color32,
    pub header_background: Color32,
    pub source_background: Color32,
    pub field: Color32,
    pub elevated: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
}

impl ProjectBrowserStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            header_height: 36.0,
            source_width: 220.0,
            row_height: 28.0,
            tile_width: 104.0,
            tile_height: 108.0,
            gap: 8.0,
            padding: 8.0,
            background: match theme.mode {
                eui::ThemeMode::Light => theme.palette.field,
                eui::ThemeMode::Dark => theme.palette.canvas,
            },
            header_background: theme.palette.surface,
            source_background: theme.palette.surface,
            field: theme.palette.field,
            elevated: theme.palette.elevated,
            border: theme.palette.border,
            text: theme.palette.text,
            muted: theme.palette.muted,
            accent: theme.palette.accent,
        }
    }
}

impl Default for ProjectBrowserStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProjectBrowserStylePatch {
    pub header_height: Option<f32>,
    pub source_width: Option<f32>,
    pub tile_width: Option<f32>,
}

impl ProjectBrowserStylePatch {
    pub(super) fn apply_to(self, style: &mut ProjectBrowserStyle) {
        if let Some(value) = self.header_height {
            style.header_height = value.max(28.0);
        }
        if let Some(value) = self.source_width {
            style.source_width = value.max(140.0);
        }
        if let Some(value) = self.tile_width {
            style.tile_width = value.max(72.0);
            style.tile_height = (style.tile_width + 4.0).max(84.0);
        }
    }

    pub(super) fn merge(&mut self, newer: Self) {
        if newer.header_height.is_some() {
            self.header_height = newer.header_height;
        }
        if newer.source_width.is_some() {
            self.source_width = newer.source_width;
        }
        if newer.tile_width.is_some() {
            self.tile_width = newer.tile_width;
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
pub(super) struct SourceData {
    pub(super) source: ProjectBrowserSource,
    pub(super) generation: u64,
    pub(super) explorer_state: ProjectExplorerState,
    pub(super) message: String,
    pub(super) items: BTreeMap<String, ProjectExplorerItem>,
}
