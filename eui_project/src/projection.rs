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
            AssetKind::Effect => ProjectExplorerItemKind::Custom("cell.effect".into()),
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
            AssetKind::Effect => "Effect",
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

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::ProjectEntrySnapshot;
    use db::{AssetId, AssetPath, ProjectId};

    fn sample_entry(
        key: ProjectEntryRef,
        parent: Option<ProjectEntryRef>,
        display_name: &str,
        relative_path: Option<&str>,
        kind: ProjectEntryKind,
        state: ProjectEntryState,
    ) -> ProjectEntrySnapshot {
        ProjectEntrySnapshot {
            key,
            parent,
            display_name: display_name.to_owned(),
            relative_path: relative_path.map(|p| AssetPath::new(p).unwrap()),
            kind,
            state,
        }
    }

    #[test]
    fn entry_key_formats_project_folder_and_asset() {
        let mut ids = SequenceIdGenerator::new(1);
        let project_id = ids.generate::<ProjectId>();
        let asset_id = ids.generate::<AssetId>();
        assert_eq!(
            entry_key(&ProjectEntryRef::Project { id: project_id }),
            project_id.to_string()
        );
        assert_eq!(
            entry_key(&ProjectEntryRef::Folder {
                path: AssetPath::new("scenes/intro").unwrap(),
            }),
            "folder:scenes/intro"
        );
        assert_eq!(
            entry_key(&ProjectEntryRef::Asset { id: asset_id }),
            asset_id.to_string()
        );
    }

    #[test]
    fn item_kind_and_secondary_label_map_builtin_and_custom_assets() {
        assert_eq!(
            item_kind(&ProjectEntryKind::Asset {
                asset_kind: AssetKind::Custom("ui".into()),
            }),
            ProjectExplorerItemKind::UiDocument
        );
        assert_eq!(
            item_kind(&ProjectEntryKind::Asset {
                asset_kind: AssetKind::Custom("code".into()),
            }),
            ProjectExplorerItemKind::Code
        );
        assert_eq!(
            item_kind(&ProjectEntryKind::Asset {
                asset_kind: AssetKind::Presentation,
            }),
            ProjectExplorerItemKind::Document
        );
        assert_eq!(
            secondary_label(&ProjectEntryKind::Asset {
                asset_kind: AssetKind::Custom("blueprint_function_package".into()),
            }),
            Some("函数包")
        );
        assert_eq!(
            secondary_label(&ProjectEntryKind::Asset {
                asset_kind: AssetKind::Custom("other".into()),
            }),
            Some("Custom")
        );
        assert_eq!(secondary_label(&ProjectEntryKind::Folder), None);
    }

    #[test]
    fn explorer_model_enforces_writable_vs_readonly_capabilities_matrix() {
        let mut ids = SequenceIdGenerator::new(10);
        let project_id = ids.generate::<ProjectId>();
        let root_ref = ProjectEntryRef::Project { id: project_id };
        let folder_ref = ProjectEntryRef::Folder {
            path: AssetPath::new("assets").unwrap(),
        };
        let writable_asset_ref = ProjectEntryRef::Asset {
            id: ids.generate::<AssetId>(),
        };
        let readonly_asset_ref = ProjectEntryRef::Asset {
            id: ids.generate::<AssetId>(),
        };

        let snapshot = ProjectExplorerSnapshot {
            project_id,
            generation: 7,
            entries: vec![
                sample_entry(
                    root_ref.clone(),
                    None,
                    "Demo",
                    None,
                    ProjectEntryKind::ProjectRoot,
                    ProjectEntryState::Clean,
                ),
                sample_entry(
                    folder_ref.clone(),
                    Some(root_ref.clone()),
                    "assets",
                    Some("assets"),
                    ProjectEntryKind::Folder,
                    ProjectEntryState::Clean,
                ),
                sample_entry(
                    writable_asset_ref.clone(),
                    Some(folder_ref.clone()),
                    "main.scene",
                    Some("assets/main.scene"),
                    ProjectEntryKind::Asset {
                        asset_kind: AssetKind::Scene,
                    },
                    ProjectEntryState::Dirty,
                ),
                sample_entry(
                    readonly_asset_ref.clone(),
                    Some(folder_ref.clone()),
                    "locked.doc",
                    Some("assets/locked.doc"),
                    ProjectEntryKind::Asset {
                        asset_kind: AssetKind::Document,
                    },
                    ProjectEntryState::ReadOnly,
                ),
            ],
        };

        let model = explorer_model(
            &snapshot,
            ProjectHistoryState {
                can_undo: true,
                can_redo: false,
                undo_len: 1,
                redo_len: 0,
            },
        );
        assert_eq!(model.generation, 7);
        assert!(model.can_undo);
        assert!(!model.can_redo);
        assert_eq!(model.items.len(), 4);

        let root = &model.items[0].capabilities;
        assert!(root.create && !root.rename && !root.delete && !root.duplicate && !root.open);

        let folder = &model.items[1].capabilities;
        assert!(folder.create && folder.rename && folder.delete && !folder.open && !folder.duplicate);

        let asset = &model.items[2].capabilities;
        assert!(!asset.create && asset.open && asset.rename && asset.duplicate && asset.delete);
        assert_eq!(model.items[2].state, ProjectExplorerItemState::Dirty);

        let ro = &model.items[3].capabilities;
        assert!(ro.open && !ro.create && !ro.rename && !ro.duplicate && !ro.delete);
        assert_eq!(model.items[3].state, ProjectExplorerItemState::ReadOnly);
    }
}
