use eui_components::ProjectExplorerModel;
#[cfg(not(target_arch = "wasm32"))]
use eui_components::{
    ProjectExplorerCapabilities, ProjectExplorerItem, ProjectExplorerItemKind,
    ProjectExplorerItemState, ProjectExplorerState,
};

#[cfg(not(target_arch = "wasm32"))]
use cell_project::{
    DesktopProjectSession, DesktopProjectSessionRegistry, ProjectAccessMode, ProjectEntryKind,
    ProjectEntryRef, ProjectEntryState, ProjectExplorerSnapshot,
};
#[cfg(not(target_arch = "wasm32"))]
use db::AssetKind;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

pub struct ProjectController {
    model: ProjectExplorerModel,
    #[cfg(not(target_arch = "wasm32"))]
    _session: Option<Arc<DesktopProjectSession>>,
}

impl ProjectController {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Ok(path) = std::env::var("CELL_PROJECT_PATH") {
                let registry = DesktopProjectSessionRegistry::new();
                return match pollster::block_on(registry.open(path, ProjectAccessMode::ReadOnly)) {
                    Ok(session) => Self {
                        model: explorer_model(session.explorer_snapshot()),
                        _session: Some(session),
                    },
                    Err(error) => Self {
                        model: ProjectExplorerModel {
                            state: ProjectExplorerState::Error,
                            message: error.to_string(),
                            ..ProjectExplorerModel::default()
                        },
                        _session: None,
                    },
                };
            }
            Self {
                model: ProjectExplorerModel::default(),
                _session: None,
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                model: ProjectExplorerModel::default(),
            }
        }
    }

    pub fn model(&self) -> &ProjectExplorerModel {
        &self.model
    }
}

impl Default for ProjectController {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn explorer_model(snapshot: &ProjectExplorerSnapshot) -> ProjectExplorerModel {
    ProjectExplorerModel {
        generation: snapshot.generation,
        state: ProjectExplorerState::ReadOnly,
        title: "EXPLORER".into(),
        message: String::new(),
        items: snapshot
            .entries
            .iter()
            .map(|entry| ProjectExplorerItem {
                key: entry_key(&entry.key),
                parent_key: entry.parent.as_ref().map(entry_key),
                label: entry.display_name.clone(),
                secondary: secondary_label(&entry.kind).map(str::to_owned),
                tooltip: entry
                    .relative_path
                    .as_ref()
                    .map(|path| path.as_str().to_owned()),
                kind: item_kind(&entry.kind),
                state: if matches!(entry.kind, ProjectEntryKind::ProjectRoot) {
                    item_state(entry.state)
                } else if entry.state == ProjectEntryState::ReadOnly {
                    ProjectExplorerItemState::Clean
                } else {
                    item_state(entry.state)
                },
                capabilities: ProjectExplorerCapabilities {
                    create: false,
                    rename: false,
                    duplicate: false,
                    delete: false,
                    ..ProjectExplorerCapabilities::default()
                },
            })
            .collect(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn entry_key(entry: &ProjectEntryRef) -> String {
    match entry {
        ProjectEntryRef::Project { id } => id.to_string(),
        ProjectEntryRef::Folder { path } => format!("folder:{}", path.as_str()),
        ProjectEntryRef::Asset { id } => id.to_string(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn item_kind(kind: &ProjectEntryKind) -> ProjectExplorerItemKind {
    match kind {
        ProjectEntryKind::ProjectRoot => ProjectExplorerItemKind::ProjectRoot,
        ProjectEntryKind::Folder => ProjectExplorerItemKind::Folder,
        ProjectEntryKind::Loading => ProjectExplorerItemKind::Loading,
        ProjectEntryKind::Error => ProjectExplorerItemKind::Error,
        ProjectEntryKind::Asset { asset_kind } => match asset_kind {
            AssetKind::Document => ProjectExplorerItemKind::Document,
            AssetKind::Blueprint => ProjectExplorerItemKind::Blueprint,
            AssetKind::Scene => ProjectExplorerItemKind::Scene,
            AssetKind::Model => ProjectExplorerItemKind::Model,
            AssetKind::Material => ProjectExplorerItemKind::Material,
            AssetKind::Texture => ProjectExplorerItemKind::Texture,
            AssetKind::Font => ProjectExplorerItemKind::Font,
            AssetKind::Image => ProjectExplorerItemKind::Image,
            AssetKind::Presentation => ProjectExplorerItemKind::Document,
            AssetKind::Binary => ProjectExplorerItemKind::Binary,
            AssetKind::Custom(kind) if kind == "ui" => ProjectExplorerItemKind::UiDocument,
            AssetKind::Custom(kind) if kind == "code" => ProjectExplorerItemKind::Code,
            AssetKind::Custom(kind) => ProjectExplorerItemKind::Custom(kind.clone()),
        },
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn secondary_label(kind: &ProjectEntryKind) -> Option<&'static str> {
    match kind {
        ProjectEntryKind::Asset { asset_kind } => Some(match asset_kind {
            AssetKind::Document => "Document",
            AssetKind::Blueprint => "Blueprint",
            AssetKind::Scene => "Scene",
            AssetKind::Model => "Model",
            AssetKind::Material => "Material",
            AssetKind::Texture => "Texture",
            AssetKind::Font => "Font",
            AssetKind::Image => "Image",
            AssetKind::Presentation => "Presentation",
            AssetKind::Binary => "Binary",
            AssetKind::Custom(_) => "Custom",
        }),
        _ => None,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn item_state(state: ProjectEntryState) -> ProjectExplorerItemState {
    match state {
        ProjectEntryState::Clean => ProjectExplorerItemState::Clean,
        ProjectEntryState::Dirty => ProjectExplorerItemState::Dirty,
        ProjectEntryState::ReadOnly => ProjectExplorerItemState::ReadOnly,
        ProjectEntryState::Missing => ProjectExplorerItemState::Missing,
        ProjectEntryState::Conflict => ProjectExplorerItemState::Conflict,
        ProjectEntryState::Generated => ProjectExplorerItemState::Generated,
        ProjectEntryState::Loading => ProjectExplorerItemState::Loading,
        ProjectEntryState::Error => ProjectExplorerItemState::Error,
    }
}
