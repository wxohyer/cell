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

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ProjectBrowserQueryError {
    #[error("browser location was not found: {location:?}")]
    LocationNotFound { location: ProjectEntryRef },
    #[error("browser location must be a project root or folder: {location:?}")]
    InvalidLocation { location: ProjectEntryRef },
}

pub fn project_explorer_snapshot(
    manifest: &ProjectManifest,
    catalog: &ResourceCatalog,
    revision: ProjectRevision,
    read_only: bool,
) -> ProjectExplorerSnapshot {
    project_explorer_snapshot_with_folders(manifest, catalog, None, revision, read_only)
}

pub fn project_browser_snapshot(
    manifest: &ProjectManifest,
    catalog: &ResourceCatalog,
    revision: ProjectRevision,
    read_only: bool,
    location: Option<&ProjectEntryRef>,
) -> Result<ProjectExplorerSnapshot, ProjectBrowserQueryError> {
    project_browser_snapshot_with_folders(manifest, catalog, None, revision, read_only, location)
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

pub fn project_browser_snapshot_from_resource_state(
    manifest: &ProjectManifest,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    read_only: bool,
    location: Option<&ProjectEntryRef>,
) -> Result<ProjectExplorerSnapshot, ProjectBrowserQueryError> {
    project_browser_snapshot_with_folders(
        manifest,
        &state.catalog,
        Some(&state.folders),
        revision,
        read_only,
        location,
    )
}

pub fn project_browser_snapshot_from_explorer_snapshot(
    snapshot: &ProjectExplorerSnapshot,
    location: Option<&ProjectEntryRef>,
) -> Result<ProjectExplorerSnapshot, ProjectBrowserQueryError> {
    let root = ProjectEntryRef::Project {
        id: snapshot.project_id,
    };
    let location = resolve_snapshot_location(snapshot, location, &root)?;
    let entries = snapshot
        .entries
        .iter()
        .filter(|entry| {
            matches!(
                entry.kind,
                ProjectEntryKind::ProjectRoot | ProjectEntryKind::Folder
            ) || entry.parent.as_ref() == Some(&location)
        })
        .cloned()
        .collect();
    Ok(ProjectExplorerSnapshot {
        project_id: snapshot.project_id,
        generation: snapshot.generation,
        entries,
    })
}

fn project_explorer_snapshot_with_folders(
    manifest: &ProjectManifest,
    catalog: &ResourceCatalog,
    explicit_folders: Option<&BTreeSet<AssetPath>>,
    revision: ProjectRevision,
    read_only: bool,
) -> ProjectExplorerSnapshot {
    let folder_paths = folder_paths(catalog, explicit_folders);
    build_project_explorer_snapshot(
        manifest,
        catalog,
        revision,
        read_only,
        folder_paths,
        AssetSelection::All,
    )
}

fn project_browser_snapshot_with_folders(
    manifest: &ProjectManifest,
    catalog: &ResourceCatalog,
    explicit_folders: Option<&BTreeSet<AssetPath>>,
    revision: ProjectRevision,
    read_only: bool,
    location: Option<&ProjectEntryRef>,
) -> Result<ProjectExplorerSnapshot, ProjectBrowserQueryError> {
    let folder_paths = folder_paths(catalog, explicit_folders);
    let location = resolve_catalog_location(manifest.project_id, &folder_paths, location)?;
    Ok(build_project_explorer_snapshot(
        manifest,
        catalog,
        revision,
        read_only,
        folder_paths,
        AssetSelection::DirectChildren(location),
    ))
}

fn folder_paths(
    catalog: &ResourceCatalog,
    explicit_folders: Option<&BTreeSet<AssetPath>>,
) -> BTreeSet<String> {
    let mut folder_paths = DEFAULT_FOLDERS
        .iter()
        .map(|path| (*path).to_owned())
        .collect::<BTreeSet<_>>();
    if let Some(explicit_folders) = explicit_folders {
        folder_paths.extend(explicit_folders.iter().map(|path| path.as_str().to_owned()));
        return folder_paths;
    }
    for asset in catalog.assets.values() {
        let mut current = asset.path.as_str();
        while let Some((parent, _)) = current.rsplit_once('/') {
            if !folder_paths.contains(parent) {
                folder_paths.insert(parent.to_owned());
            }
            current = parent;
        }
    }
    folder_paths
}

#[derive(Clone, Copy)]
enum BrowserLocation<'a> {
    Root,
    Folder(&'a str),
}

enum AssetSelection<'a> {
    All,
    DirectChildren(BrowserLocation<'a>),
}

impl AssetSelection<'_> {
    fn includes(&self, path: &AssetPath) -> bool {
        match self {
            Self::All => true,
            Self::DirectChildren(BrowserLocation::Root) => parent_path(path.as_str()).is_none(),
            Self::DirectChildren(BrowserLocation::Folder(folder)) => {
                parent_path(path.as_str()) == Some(*folder)
            }
        }
    }

    fn capacity(&self, catalog: &ResourceCatalog) -> usize {
        match self {
            Self::All => catalog.assets.len(),
            Self::DirectChildren(_) => 0,
        }
    }
}

fn resolve_catalog_location<'a>(
    project_id: ProjectId,
    folder_paths: &BTreeSet<String>,
    location: Option<&'a ProjectEntryRef>,
) -> Result<BrowserLocation<'a>, ProjectBrowserQueryError> {
    match location {
        None => Ok(BrowserLocation::Root),
        Some(ProjectEntryRef::Project { id }) if *id == project_id => Ok(BrowserLocation::Root),
        Some(location @ ProjectEntryRef::Project { .. }) => {
            Err(ProjectBrowserQueryError::LocationNotFound {
                location: location.clone(),
            })
        }
        Some(location @ ProjectEntryRef::Folder { path }) => {
            if folder_paths.contains(path.as_str()) {
                Ok(BrowserLocation::Folder(path.as_str()))
            } else {
                Err(ProjectBrowserQueryError::LocationNotFound {
                    location: location.clone(),
                })
            }
        }
        Some(location @ ProjectEntryRef::Asset { .. }) => {
            Err(ProjectBrowserQueryError::InvalidLocation {
                location: location.clone(),
            })
        }
    }
}

fn resolve_snapshot_location(
    snapshot: &ProjectExplorerSnapshot,
    location: Option<&ProjectEntryRef>,
    root: &ProjectEntryRef,
) -> Result<ProjectEntryRef, ProjectBrowserQueryError> {
    match location {
        None => Ok(root.clone()),
        Some(ProjectEntryRef::Project { id }) if *id == snapshot.project_id => Ok(root.clone()),
        Some(location @ ProjectEntryRef::Project { .. }) => {
            Err(ProjectBrowserQueryError::LocationNotFound {
                location: location.clone(),
            })
        }
        Some(location @ ProjectEntryRef::Folder { .. }) => snapshot
            .entries
            .iter()
            .any(|entry| entry.key == *location && entry.kind == ProjectEntryKind::Folder)
            .then(|| location.clone())
            .ok_or_else(|| ProjectBrowserQueryError::LocationNotFound {
                location: location.clone(),
            }),
        Some(location @ ProjectEntryRef::Asset { .. }) => {
            Err(ProjectBrowserQueryError::InvalidLocation {
                location: location.clone(),
            })
        }
    }
}

fn build_project_explorer_snapshot(
    manifest: &ProjectManifest,
    catalog: &ResourceCatalog,
    revision: ProjectRevision,
    read_only: bool,
    folder_paths: BTreeSet<String>,
    asset_selection: AssetSelection<'_>,
) -> ProjectExplorerSnapshot {
    let root = ProjectEntryRef::Project {
        id: manifest.project_id,
    };
    let state = if read_only {
        ProjectEntryState::ReadOnly
    } else {
        ProjectEntryState::Clean
    };

    let mut entries =
        Vec::with_capacity(1 + folder_paths.len() + asset_selection.capacity(catalog));
    entries.push(ProjectEntrySnapshot {
        key: root.clone(),
        parent: None,
        display_name: catalog.project_name.clone(),
        relative_path: None,
        kind: ProjectEntryKind::ProjectRoot,
        state,
    });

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
            state,
        });
    }

    for asset in catalog.assets.values() {
        if !asset_selection.includes(&asset.path) {
            continue;
        }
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
            state,
        });
    }

    let sorted = crate::ProjectSnapshot::new(
        manifest.project_id,
        catalog.project_name.clone(),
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

    fn insert_asset(
        catalog: &mut ResourceCatalog,
        ids: &mut SequenceIdGenerator,
        path: impl Into<String>,
    ) -> db::AssetId {
        let id = ids.generate();
        let path = AssetPath::new(path).unwrap();
        let display_name = leaf_name(path.as_str()).to_owned();
        let now = Utc::now();
        catalog.assets.insert(
            id,
            AssetRecord {
                id,
                kind: AssetKind::Image,
                path,
                display_name,
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        id
    }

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

    #[test]
    fn browser_resource_state_accepts_an_empty_explicit_folder() {
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let manifest = ProjectManifest::new(project, "Empty Folder");
        let catalog = ResourceCatalog::new(project, "Empty Folder");
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let path = AssetPath::new("Documents/Empty").unwrap();
        state.folders.insert(path.clone());
        let location = ProjectEntryRef::Folder { path };

        let snapshot = project_browser_snapshot_from_resource_state(
            &manifest,
            &state,
            ProjectRevision::new(5),
            false,
            Some(&location),
        )
        .unwrap();

        assert!(snapshot.entries.iter().any(|entry| entry.key == location));
        assert!(
            !snapshot
                .entries
                .iter()
                .any(|entry| matches!(entry.kind, ProjectEntryKind::Asset { .. }))
        );
    }

    #[test]
    fn browser_root_keeps_all_folders_and_only_root_assets() {
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let manifest = ProjectManifest::new(project, "Root");
        let mut catalog = ResourceCatalog::new(project, "Root");
        let root_asset = insert_asset(&mut catalog, &mut ids, "README.cell");
        let nested_asset = insert_asset(&mut catalog, &mut ids, "Documents/Guide.cell");

        let snapshot =
            project_browser_snapshot(&manifest, &catalog, ProjectRevision::new(7), false, None)
                .unwrap();
        let keyed_snapshot = project_browser_snapshot(
            &manifest,
            &catalog,
            ProjectRevision::new(7),
            false,
            Some(&ProjectEntryRef::Project { id: project }),
        )
        .unwrap();

        assert_eq!(snapshot.generation, 7);
        assert_eq!(keyed_snapshot, snapshot);
        assert!(snapshot.entries.iter().any(|entry| {
            matches!(entry.key, ProjectEntryRef::Project { id } if id == project)
        }));
        assert!(snapshot.entries.iter().any(|entry| {
            matches!(&entry.key, ProjectEntryRef::Folder { path } if path.as_str() == "Documents")
        }));
        assert!(snapshot.entries.iter().any(|entry| {
            matches!(entry.key, ProjectEntryRef::Asset { id } if id == root_asset)
        }));
        assert!(!snapshot.entries.iter().any(|entry| {
            matches!(entry.key, ProjectEntryRef::Asset { id } if id == nested_asset)
        }));
    }

    #[test]
    fn browser_nested_location_matches_cached_snapshot_filtering() {
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let manifest = ProjectManifest::new(project, "Nested");
        let mut catalog = ResourceCatalog::new(project, "Nested");
        let direct = insert_asset(&mut catalog, &mut ids, "Documents/Guide.cell");
        let deeper = insert_asset(&mut catalog, &mut ids, "Documents/Notes/Deep.cell");
        let root_asset = insert_asset(&mut catalog, &mut ids, "README.cell");
        let location = ProjectEntryRef::Folder {
            path: AssetPath::new("Documents").unwrap(),
        };

        let scoped = project_browser_snapshot(
            &manifest,
            &catalog,
            ProjectRevision::new(2),
            true,
            Some(&location),
        )
        .unwrap();
        let cached = project_explorer_snapshot(&manifest, &catalog, ProjectRevision::new(2), true);
        let filtered =
            project_browser_snapshot_from_explorer_snapshot(&cached, Some(&location)).unwrap();

        assert_eq!(filtered, scoped);
        assert!(
            scoped.entries.iter().any(|entry| {
                matches!(entry.key, ProjectEntryRef::Asset { id } if id == direct)
            })
        );
        assert!(!scoped.entries.iter().any(|entry| {
            matches!(entry.key, ProjectEntryRef::Asset { id } if id == deeper || id == root_asset)
        }));
        assert!(scoped.entries.iter().any(|entry| {
            matches!(&entry.key, ProjectEntryRef::Folder { path } if path.as_str() == "Documents/Notes")
        }));
    }

    #[test]
    fn browser_rejects_stale_and_asset_locations() {
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let other_project = ids.generate();
        let asset = ids.generate();
        let manifest = ProjectManifest::new(project, "Invalid");
        let catalog = ResourceCatalog::new(project, "Invalid");
        let stale_folder = ProjectEntryRef::Folder {
            path: AssetPath::new("Missing/Folder").unwrap(),
        };

        assert_eq!(
            project_browser_snapshot(
                &manifest,
                &catalog,
                ProjectRevision::INITIAL,
                false,
                Some(&ProjectEntryRef::Project { id: other_project }),
            ),
            Err(ProjectBrowserQueryError::LocationNotFound {
                location: ProjectEntryRef::Project { id: other_project },
            })
        );
        assert_eq!(
            project_browser_snapshot(
                &manifest,
                &catalog,
                ProjectRevision::INITIAL,
                false,
                Some(&stale_folder),
            ),
            Err(ProjectBrowserQueryError::LocationNotFound {
                location: stale_folder,
            })
        );
        assert_eq!(
            project_browser_snapshot(
                &manifest,
                &catalog,
                ProjectRevision::INITIAL,
                false,
                Some(&ProjectEntryRef::Asset { id: asset }),
            ),
            Err(ProjectBrowserQueryError::InvalidLocation {
                location: ProjectEntryRef::Asset { id: asset },
            })
        );
    }

    #[test]
    fn browser_query_over_one_hundred_thousand_assets_materializes_only_direct_children() {
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let manifest = ProjectManifest::new(project, "Large Browser");
        let mut catalog = ResourceCatalog::new(project, "Large Browser");
        let now = Utc::now();
        for index in 0..100_000 {
            let id = ids.generate();
            let bucket = index % 100;
            catalog.assets.insert(
                id,
                AssetRecord {
                    id,
                    kind: AssetKind::Image,
                    path: AssetPath::new(format!("Assets/Batch{bucket:03}/Image{index:06}.png"))
                        .unwrap(),
                    display_name: format!("Image{index:06}"),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let location = ProjectEntryRef::Folder {
            path: AssetPath::new("Assets/Batch042").unwrap(),
        };

        let snapshot = project_browser_snapshot(
            &manifest,
            &catalog,
            ProjectRevision::new(11),
            false,
            Some(&location),
        )
        .unwrap();
        let assets = snapshot
            .entries
            .iter()
            .filter(|entry| matches!(entry.kind, ProjectEntryKind::Asset { .. }))
            .collect::<Vec<_>>();

        assert_eq!(assets.len(), 1_000);
        assert!(assets.iter().all(|entry| {
            entry
                .relative_path
                .as_ref()
                .is_some_and(|path| path.as_str().starts_with("Assets/Batch042/"))
        }));
        assert!(snapshot.entries.len() < 2_000);
        assert_eq!(snapshot.generation, 11);
    }
}
