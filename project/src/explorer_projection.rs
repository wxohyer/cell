use std::collections::BTreeSet;

use db::{AssetPath, ProjectId, ProjectManifest, ResourceCatalog};
use serde::{Deserialize, Serialize};

use crate::{
    ProjectEntryKind, ProjectEntryRef, ProjectEntrySnapshot, ProjectEntryState,
    ProjectResourceState, ProjectRevision,
};

const DEFAULT_FOLDERS: &[&str] = &[
    "UI",
    "Blueprints",
    "Documents",
    "Scenes",
    "Prefabs",
    "Assets",
    "Assets/Images",
    "Assets/Fonts",
    "Assets/Models",
    "Assets/Materials",
    "Assets/Audio",
    "Assets/Textures",
    "Assets/Animations",
];

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectExplorerSnapshot {
    pub project_id: ProjectId,
    pub generation: u64,
    pub entries: Vec<ProjectEntrySnapshot>,
}

pub fn project_explorer_snapshot(
    manifest: &ProjectManifest,
    catalog: &ResourceCatalog,
    revision: ProjectRevision,
    read_only: bool,
) -> ProjectExplorerSnapshot {
    project_explorer_snapshot_with_folders(manifest, catalog, None, revision, read_only)
}

pub fn project_explorer_snapshot_from_resource_state(
    manifest: &ProjectManifest,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    read_only: bool,
) -> ProjectExplorerSnapshot {
    project_explorer_snapshot_with_folders(
        manifest,
        &state.catalog,
        Some(&state.folders),
        revision,
        read_only,
    )
}

fn project_explorer_snapshot_with_folders(
    manifest: &ProjectManifest,
    catalog: &ResourceCatalog,
    explicit_folders: Option<&BTreeSet<AssetPath>>,
    revision: ProjectRevision,
    read_only: bool,
) -> ProjectExplorerSnapshot {
    let root = ProjectEntryRef::Project {
        id: manifest.project_id,
    };
    let mut folder_paths = DEFAULT_FOLDERS
        .iter()
        .map(|path| (*path).to_owned())
        .collect::<BTreeSet<_>>();
    if let Some(explicit_folders) = explicit_folders {
        folder_paths.extend(explicit_folders.iter().map(|path| path.as_str().to_owned()));
    }
    for asset in catalog.assets.values() {
        let mut current = asset.path.as_str();
        while let Some((parent, _)) = current.rsplit_once('/') {
            folder_paths.insert(parent.to_owned());
            current = parent;
        }
    }

    let mut entries = vec![ProjectEntrySnapshot {
        key: root.clone(),
        parent: None,
        display_name: manifest.name.clone(),
        relative_path: None,
        kind: ProjectEntryKind::ProjectRoot,
        state: if read_only {
            ProjectEntryState::ReadOnly
        } else {
            ProjectEntryState::Clean
        },
    }];

    for path in folder_paths {
        let asset_path = AssetPath::new(path.clone())
            .expect("default and catalog parent paths are already validated");
        let parent = parent_path(&path)
            .map(|path| ProjectEntryRef::Folder {
                path: AssetPath::new(path).expect("parent path is already validated"),
            })
            .unwrap_or_else(|| root.clone());
        entries.push(ProjectEntrySnapshot {
            key: ProjectEntryRef::Folder {
                path: asset_path.clone(),
            },
            parent: Some(parent),
            display_name: leaf_name(&path).to_owned(),
            relative_path: Some(asset_path),
            kind: ProjectEntryKind::Folder,
            state: if read_only {
                ProjectEntryState::ReadOnly
            } else {
                ProjectEntryState::Clean
            },
        });
    }

    for asset in catalog.assets.values() {
        let parent = parent_path(asset.path.as_str())
            .map(|path| ProjectEntryRef::Folder {
                path: AssetPath::new(path).expect("asset parent path is already validated"),
            })
            .unwrap_or_else(|| root.clone());
        entries.push(ProjectEntrySnapshot {
            key: ProjectEntryRef::Asset { id: asset.id },
            parent: Some(parent),
            display_name: asset.display_name.clone(),
            relative_path: Some(asset.path.clone()),
            kind: ProjectEntryKind::Asset {
                asset_kind: asset.kind.clone(),
            },
            state: if read_only {
                ProjectEntryState::ReadOnly
            } else {
                ProjectEntryState::Clean
            },
        });
    }

    let sorted = crate::ProjectSnapshot::new(
        manifest.project_id,
        manifest.name.clone(),
        revision,
        if read_only {
            crate::ProjectSessionState::ReadOnly
        } else {
            crate::ProjectSessionState::Writable
        },
        crate::ProjectHistoryState::default(),
        entries,
    )
    .entries;
    ProjectExplorerSnapshot {
        project_id: manifest.project_id,
        generation: revision.value(),
        entries: sorted,
    }
}

fn parent_path(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

fn leaf_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, leaf)| leaf)
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use chrono::Utc;
    use db::{AssetKind, AssetRecord, ResourceCatalog};

    use super::*;

    #[test]
    fn projection_flattens_content_and_uses_asset_ids() {
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let asset = ids.generate();
        let manifest = ProjectManifest::new(project, "Demo");
        let mut catalog = ResourceCatalog::new(project, "Demo");
        catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: AssetKind::Blueprint,
                path: AssetPath::new("Blueprints/Player.blueprint").unwrap(),
                display_name: "Player".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            },
        );

        let snapshot =
            project_explorer_snapshot(&manifest, &catalog, ProjectRevision::new(4), true);

        assert_eq!(snapshot.generation, 4);
        assert!(snapshot.entries.iter().any(|entry| {
            matches!(entry.key, ProjectEntryRef::Project { id } if id == project)
                && entry.relative_path.is_none()
        }));
        assert!(snapshot.entries.iter().any(|entry| {
            matches!(entry.key, ProjectEntryRef::Asset { id } if id == asset)
                && entry.state == ProjectEntryState::ReadOnly
        }));
        assert!(!snapshot.entries.iter().any(|entry| {
            entry
                .relative_path
                .as_ref()
                .is_some_and(|path| path.as_str().starts_with("Content/"))
        }));
    }

    #[test]
    fn projection_handles_ten_thousand_catalog_entries_without_loading_bodies() {
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let manifest = ProjectManifest::new(project, "Large");
        let mut catalog = ResourceCatalog::new(project, "Large");
        let now = Utc::now();
        for index in 0..10_000 {
            let id = ids.generate();
            catalog.assets.insert(
                id,
                AssetRecord {
                    id,
                    kind: AssetKind::Image,
                    path: AssetPath::new(format!("Assets/Images/Image{index:05}.png")).unwrap(),
                    display_name: format!("Image{index:05}"),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }

        let snapshot =
            project_explorer_snapshot(&manifest, &catalog, ProjectRevision::INITIAL, true);

        assert_eq!(
            snapshot
                .entries
                .iter()
                .filter(|entry| matches!(entry.kind, ProjectEntryKind::Asset { .. }))
                .count(),
            10_000
        );
        assert_eq!(snapshot.generation, 0);
    }

    #[test]
    fn resource_state_projection_includes_empty_explicit_folders() {
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let manifest = ProjectManifest::new(project, "Folders");
        let catalog = ResourceCatalog::new(project, "Folders");
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state
            .folders
            .insert(AssetPath::new("Documents/Empty").unwrap());

        let snapshot = project_explorer_snapshot_from_resource_state(
            &manifest,
            &state,
            ProjectRevision::new(3),
            false,
        );

        assert!(snapshot.entries.iter().any(|entry| {
            entry
                .relative_path
                .as_ref()
                .is_some_and(|path| path.as_str() == "Documents/Empty")
                && entry.kind == ProjectEntryKind::Folder
        }));
    }
}
