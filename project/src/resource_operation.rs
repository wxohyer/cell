use std::collections::{BTreeMap, BTreeSet};

use db::{AssetId, AssetPath, ResourceCatalog};
use serde::{Deserialize, Serialize};

use crate::ProjectEntryRef;

pub(crate) const STANDARD_FOLDERS: &[&str] = &[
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
pub struct ProjectResourceTombstone {
    pub target: ProjectEntryRef,
    pub folders: Vec<AssetPath>,
    pub assets: Vec<AssetId>,
    #[serde(default)]
    pub dependencies: Vec<db::DependencyEdge>,
    pub entrypoints: BTreeMap<String, AssetId>,
    #[serde(default)]
    pub working_copies: BTreeMap<AssetId, ProjectWorkingCopy>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectResourceState {
    pub catalog: ResourceCatalog,
    pub folders: BTreeSet<AssetPath>,
    pub tombstones: Vec<ProjectResourceTombstone>,
    pub entrypoints: BTreeMap<String, AssetId>,
    #[serde(default)]
    pub working_copies: BTreeMap<AssetId, ProjectWorkingCopy>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectWorkingCopy {
    pub domain: String,
    pub revision: u64,
    pub bytes: crate::ProjectDocumentBytes,
    pub dirty: bool,
}

/// 仅在初始化时补齐标准目录和资产的父目录。
fn seed_folder_paths(
    catalog: &ResourceCatalog,
) -> Result<BTreeSet<AssetPath>, ProjectResourceOperationError> {
    let mut folders = STANDARD_FOLDERS
        .iter()
        .map(|path| AssetPath::new(*path))
        .collect::<Result<BTreeSet<_>, _>>()?;
    for asset in catalog.assets.values() {
        insert_parent_paths(&mut folders, asset.path.as_str())?;
    }
    Ok(folders)
}

impl ProjectResourceState {
    pub fn new(
        catalog: ResourceCatalog,
        entrypoints: BTreeMap<String, AssetId>,
    ) -> Result<Self, ProjectResourceOperationError> {
        let folders = seed_folder_paths(&catalog)?;
        let state = Self {
            catalog,
            folders,
            tombstones: Vec::new(),
            entrypoints,
            working_copies: BTreeMap::new(),
        };
        state.validate()?;
        Ok(state)
    }

    pub fn validate(&self) -> Result<(), ProjectResourceOperationError> {
        db::validate_catalog(&self.catalog)
            .map_err(|error| ProjectResourceOperationError::Invariant(error.to_string()))?;
        let mut paths = BTreeSet::new();
        for asset in self.catalog.assets.values() {
            if !paths.insert(asset.path.clone()) {
                return Err(ProjectResourceOperationError::Invariant(format!(
                    "duplicate active asset path {}",
                    asset.path.as_str()
                )));
            }
            if let Some(parent) = parent_path(asset.path.as_str()) {
                let parent = AssetPath::new(parent)?;
                if !self.folders.contains(&parent) {
                    return Err(ProjectResourceOperationError::Invariant(format!(
                        "asset {} has missing parent folder {}",
                        asset.id,
                        parent.as_str()
                    )));
                }
            }
        }
        for folder in &self.folders {
            if let Some(parent) = parent_path(folder.as_str()) {
                let parent = AssetPath::new(parent)?;
                if !self.folders.contains(&parent) {
                    return Err(ProjectResourceOperationError::Invariant(format!(
                        "folder {} has missing parent {}",
                        folder.as_str(),
                        parent.as_str()
                    )));
                }
            }
            if paths.contains(folder) {
                return Err(ProjectResourceOperationError::Invariant(format!(
                    "folder and asset share path {}",
                    folder.as_str()
                )));
            }
        }
        for (role, asset) in &self.entrypoints {
            if !valid_entrypoint_role(role) {
                return Err(ProjectResourceOperationError::Invariant(format!(
                    "invalid entrypoint role {role}"
                )));
            }
            if !self.catalog.assets.contains_key(asset) {
                return Err(ProjectResourceOperationError::Invariant(format!(
                    "entrypoint {role} refers to missing asset {asset}"
                )));
            }
        }
        for (asset, copy) in &self.working_copies {
            let record = self.catalog.assets.get(asset).ok_or_else(|| {
                ProjectResourceOperationError::Invariant(format!(
                    "working copy refers to missing asset {asset}"
                ))
            })?;
            if !copy.dirty
                && let Some(revision) = record.current_revision
            {
                let primary = self.catalog.revisions[&revision]
                    .blobs
                    .iter()
                    .find(|blob| blob.role == "content");
                if primary.is_none_or(|blob| {
                    blob.blob != db::BlobId::for_bytes(&copy.bytes)
                        || blob.len != copy.bytes.len() as u64
                }) {
                    return Err(ProjectResourceOperationError::Invariant(format!(
                        "clean working copy differs from saved revision for {asset}"
                    )));
                }
            }
        }
        let mut tombstones = BTreeSet::new();
        let mut retired = BTreeSet::new();
        for tombstone in &self.tombstones {
            for id in &tombstone.assets {
                if !self.catalog.retired_assets.contains_key(id) || !retired.insert(*id) {
                    return Err(ProjectResourceOperationError::Invariant(format!(
                        "invalid or repeated tombstone asset {id}"
                    )));
                }
            }
            if tombstone
                .working_copies
                .keys()
                .chain(tombstone.entrypoints.values())
                .any(|id| !tombstone.assets.contains(id))
            {
                return Err(ProjectResourceOperationError::Invariant(
                    "tombstone data references another identity".into(),
                ));
            }
            if !tombstones.insert(tombstone.target.clone()) {
                return Err(ProjectResourceOperationError::Invariant(format!(
                    "duplicate tombstone for {:?}",
                    tombstone.target
                )));
            }
        }
        Ok(())
    }


    pub fn tombstone(&self, target: &ProjectEntryRef) -> Option<&ProjectResourceTombstone> {
        self.tombstones
            .iter()
            .find(|tombstone| &tombstone.target == target)
    }

    pub fn folder_exists(&self, path: &AssetPath) -> bool {
        self.folders.contains(path)
    }

    pub fn path_is_available(&self, path: &AssetPath) -> bool {
        !self.folders.contains(path) && self.catalog.asset_by_path(path).is_none()
    }
}

fn insert_parent_paths(
    folders: &mut BTreeSet<AssetPath>,
    path: &str,
) -> Result<(), ProjectResourceOperationError> {
    let mut current = path;
    while let Some((parent, _)) = current.rsplit_once('/') {
        folders.insert(AssetPath::new(parent)?);
        current = parent;
    }
    Ok(())
}

fn parent_path(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

fn valid_entrypoint_role(role: &str) -> bool {
    !role.is_empty()
        && role.len() <= 128
        && role
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || matches!(value, b'-' | b'_' | b'.'))
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectResourceOperationError {
    #[error(transparent)]
    Resource(#[from] db::ResourceError),
    #[error("prepared project resource state mismatch: {0}")]
    StateMismatch(String),
    #[error("project resource invariant failed: {0}")]
    Invariant(String),
    #[error("injected project resource operation failure: {0}")]
    Injected(String),
}

#[cfg(test)]
mod shared_copy_tests {
    use super::ProjectWorkingCopy;

    #[test]
    fn cloned_draft_shares_bytes_without_changing_stored_json() {
        let copy = ProjectWorkingCopy {
            domain: "test.bytes".into(),
            revision: 4,
            bytes: vec![1, 2, 3].into(),
            dirty: true,
        };
        let cloned = copy.clone();
        assert!(copy.bytes.ptr_eq(&cloned.bytes));
        let stored = serde_json::to_value(&copy).unwrap();
        assert_eq!(stored["bytes"], serde_json::json!([1, 2, 3]));
        assert_eq!(
            serde_json::from_value::<ProjectWorkingCopy>(stored).unwrap(),
            copy
        );
    }
}
