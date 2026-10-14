//! Project snapshot to EUI Explorer projection shared by composition roots.
use cell_project::{
    ProjectEntryKind, ProjectEntryRef, ProjectEntryState, ProjectExplorerSnapshot,
    ProjectHistoryState,
};
use db::AssetKind;
use eui_components::{
    ProjectExplorerCapabilities, ProjectExplorerItem, ProjectExplorerItemKind,
    ProjectExplorerItemState, ProjectExplorerModel, ProjectExplorerState,
};

pub fn explorer_model(
    snapshot: &ProjectExplorerSnapshot,
    history: ProjectHistoryState,
) -> ProjectExplorerModel {
    ProjectExplorerModel {
        generation: snapshot.generation,
        state: ProjectExplorerState::Ready,
        title: "EXPLORER".into(),
        message: String::new(),
        can_undo: history.can_undo,
        can_redo: history.can_redo,
        items: snapshot
            .entries
            .iter()
            .map(|entry| {
                let root = matches!(entry.kind, ProjectEntryKind::ProjectRoot);
                let folder = matches!(entry.kind, ProjectEntryKind::Folder);
                let asset = matches!(entry.kind, ProjectEntryKind::Asset { .. });
                let writable = entry.state != ProjectEntryState::ReadOnly;
                ProjectExplorerItem {
                    key: entry_key(&entry.key),
                    parent_key: entry.parent.as_ref().map(entry_key),
                    label: entry.display_name.clone(),
                    secondary: secondary_label(&entry.kind).map(str::to_owned),
                    tooltip: entry
                        .relative_path
                        .as_ref()
                        .map(|path| path.as_str().to_owned()),
                    kind: item_kind(&entry.kind),
                    state: item_state(entry.state),
                    capabilities: ProjectExplorerCapabilities {
                        select: true,
                        open: asset,
                        context_menu: true,
                        create: writable && (root || folder),
                        rename: writable && (folder || asset),
                        duplicate: writable && asset,
                        delete: writable && (folder || asset),
                    },
                }
            })
            .collect(),
    }
}

pub fn entry_key(entry: &ProjectEntryRef) -> String {
    match entry {
        ProjectEntryRef::Project { id } => id.to_string(),
        ProjectEntryRef::Folder { path } => format!("folder:{}", path.as_str()),
        ProjectEntryRef::Asset { id } => id.to_string(),
    }
}

pub fn item_kind(kind: &ProjectEntryKind) -> ProjectExplorerItemKind {
    match kind {
        ProjectEntryKind::ProjectRoot => ProjectExplorerItemKind::ProjectRoot,
        ProjectEntryKind::Folder => ProjectExplorerItemKind::Folder,
        ProjectEntryKind::Loading => ProjectExplorerItemKind::Loading,
        ProjectEntryKind::Error => ProjectExplorerItemKind::Error,
        ProjectEntryKind::Asset { asset_kind } => match asset_kind {
            AssetKind::Document => ProjectExplorerItemKind::Document,
            AssetKind::Blueprint => ProjectExplorerItemKind::Blueprint,
            AssetKind::Scene => ProjectExplorerItemKind::Scene,
            AssetKind::Prefab => ProjectExplorerItemKind::Prefab,
            AssetKind::Model => ProjectExplorerItemKind::Model,
            AssetKind::Material => ProjectExplorerItemKind::Material,
            AssetKind::Texture => ProjectExplorerItemKind::Texture,
            AssetKind::Animation => ProjectExplorerItemKind::Animation,
            AssetKind::Audio => ProjectExplorerItemKind::Audio,
            AssetKind::Font => ProjectExplorerItemKind::Font,
            AssetKind::Image => ProjectExplorerItemKind::Image,
            AssetKind::Presentation => ProjectExplorerItemKind::Document,
            AssetKind::Binary => ProjectExplorerItemKind::Binary,
            AssetKind::Custom(value) if value == "ui" => ProjectExplorerItemKind::UiDocument,
            AssetKind::Custom(value) if value == "code" => ProjectExplorerItemKind::Code,
            AssetKind::Custom(value) => ProjectExplorerItemKind::Custom(value.clone()),
        },
    }
}

pub fn secondary_label(kind: &ProjectEntryKind) -> Option<&'static str> {
    match kind {
        ProjectEntryKind::Asset { asset_kind } => Some(match asset_kind {
            AssetKind::Document => "Document",
            AssetKind::Blueprint => "Blueprint",
            AssetKind::Scene => "Scene",
            AssetKind::Prefab => "Prefab",
            AssetKind::Model => "Model",
            AssetKind::Material => "Material",
            AssetKind::Texture => "Texture",
            AssetKind::Animation => "Animation",
            AssetKind::Audio => "Audio",
            AssetKind::Font => "Font",
            AssetKind::Image => "Image",
            AssetKind::Presentation => "Presentation",
            AssetKind::Binary => "Binary",
            AssetKind::Custom(name) if name == "blueprint_function_package" => "函数包",
            AssetKind::Custom(_) => "Custom",
        }),
        _ => None,
    }
}

pub fn item_state(state: ProjectEntryState) -> ProjectExplorerItemState {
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
