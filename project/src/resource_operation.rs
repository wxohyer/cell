#![allow(dead_code)]
use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use db::{
    AssetId, AssetPath, AssetRecord, AssetRevision, AssetRevisionId, ResourceCatalog,
    ReversibleOperation,
};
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
pub struct RecoveryCopyMeta {
    pub domain: String,
    pub revision: u64,
    pub dirty: bool,
}

impl From<&ProjectWorkingCopy> for RecoveryCopyMeta {
    fn from(copy: &ProjectWorkingCopy) -> Self {
        Self {
            domain: copy.domain.clone(),
            revision: copy.revision,
            dirty: copy.dirty,
        }
    }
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
    pub(crate) fn has_dirty_author_copies(&self) -> bool {
        self.working_copies
            .values()
            .chain(
                self.tombstones
                    .iter()
                    .flat_map(|t| t.working_copies.values()),
            )
            .any(|copy| copy.dirty)
    }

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

    /// A successful history move changes current pointers, never erases published history.
    pub(crate) fn retain_published_history(
        &mut self,
        published: &Self,
    ) -> Result<(), ProjectResourceOperationError> {
        for (id, revision) in &published.catalog.revisions {
            if self
                .catalog
                .revisions
                .get(id)
                .is_some_and(|record| record != revision)
            {
                return Err(ProjectResourceOperationError::Invariant(format!(
                    "immutable revision {id} was changed"
                )));
            }
            self.catalog
                .revisions
                .entry(*id)
                .or_insert_with(|| revision.clone());
        }
        for (id, record) in published
            .catalog
            .assets
            .iter()
            .chain(&published.catalog.retired_assets)
        {
            if !self.catalog.assets.contains_key(id) {
                self.catalog
                    .retired_assets
                    .entry(*id)
                    .or_insert_with(|| record.clone());
            }
        }
        self.catalog
            .retired_assets
            .retain(|id, _| !self.catalog.assets.contains_key(id));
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

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectResourceTopologyState {
    pub catalog: ResourceCatalog,
    pub folders: BTreeSet<AssetPath>,
    pub tombstones: Vec<ProjectResourceTombstone>,
    pub entrypoints: BTreeMap<String, AssetId>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectResourceBodyTransition {
    pub owner: AssetId,
    pub before: Option<ProjectWorkingCopy>,
    pub after: Option<ProjectWorkingCopy>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ProjectResourceOperation {
    ApplyResourceTopology {
        before: Box<ProjectResourceTopologyState>,
        after: Box<ProjectResourceTopologyState>,
        bodies: Vec<ProjectResourceBodyTransition>,
    },
    SetCheckpoint {
        id: db::ProjectCheckpointId,
        before: Option<Box<db::ProjectCheckpoint>>,
        after: Option<Box<db::ProjectCheckpoint>>,
    },
    SetProjectMetadata {
        before_name: String,
        after_name: String,
        before: Option<db::ProjectSettingsMetadata>,
        after: Option<db::ProjectSettingsMetadata>,
    },
    SetFolder {
        path: AssetPath,
        before: bool,
        after: bool,
    },
    /// 目录根结构证明决定写能力；内部资产的suffix不能被任意跨父重写。
    SetFolderAssetPath {
        id: AssetId,
        before_root: AssetPath,
        after_root: AssetPath,
        before_path: AssetPath,
        after_path: AssetPath,
    },
    /// 窄路径操作保留之后Save发布的版本pin与时间。
    SetAssetPath {
        id: AssetId,
        before_path: AssetPath,
        after_path: AssetPath,
        before_display_name: String,
        after_display_name: String,
    },
    SetAsset {
        id: AssetId,
        before: Option<Box<AssetRecord>>,
        after: Option<Box<AssetRecord>>,
    },
    SetRetiredAsset {
        id: AssetId,
        before: Option<Box<AssetRecord>>,
        after: Option<Box<AssetRecord>>,
    },
    SetDependencies {
        before: Vec<db::DependencyEdge>,
        after: Vec<db::DependencyEdge>,
    },
    SetTombstone {
        target: ProjectEntryRef,
        before: Option<Box<ProjectResourceTombstone>>,
        after: Option<Box<ProjectResourceTombstone>>,
    },
    SetEntrypoint {
        role: String,
        before: Option<AssetId>,
        after: Option<AssetId>,
    },
    SetCatalogUpdatedAt {
        before: DateTime<Utc>,
        after: DateTime<Utc>,
    },
    SetWorkingCopy {
        asset: AssetId,
        before: Option<Box<ProjectWorkingCopy>>,
        after: Option<Box<ProjectWorkingCopy>>,
    },
    /// Session-local direct delta. Durable publication still serializes the final body.
    ApplyDomainDelta {
        asset: AssetId,
        schema: String,
        before: RecoveryCopyMeta,
        after: RecoveryCopyMeta,
        delta: serde_json::Value,
        reversed: bool,
    },
    SetRevisionRecord {
        id: AssetRevisionId,
        before: Option<Box<AssetRevision>>,
        after: Option<Box<AssetRevision>>,
    },
    InjectedFailure {
        message: String,
    },
}

impl ReversibleOperation<ProjectResourceState> for ProjectResourceOperation {
    type Error = ProjectResourceOperationError;

    fn apply(&mut self, target: &mut ProjectResourceState) -> Result<(), Self::Error> {
        self.transition(target, false)
    }

    fn revert(&mut self, target: &mut ProjectResourceState) -> Result<(), Self::Error> {
        self.transition(target, true)
    }

    fn estimated_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + match self {
                Self::SetProjectMetadata {
                    before_name,
                    after_name,
                    before,
                    after,
                } => {
                    before_name.len()
                        + after_name.len()
                        + before
                            .iter()
                            .chain(after)
                            .map(|m| {
                                m.author.len()
                                    + m.description.len()
                                    + m.version.len()
                                    + m.icon.len()
                            })
                            .sum::<usize>()
                }
                Self::SetCheckpoint { before, after, .. } => before
                    .iter()
                    .chain(after)
                    .map(|c| c.message.len() + c.revisions.len() * 64)
                    .sum(),
                Self::SetFolder { path, .. } => path.as_str().len(),
                Self::ApplyResourceTopology {
                    before,
                    after,
                    bodies,
                } => {
                    let meta = |v: &ProjectResourceTopologyState| {
                        v.catalog
                            .assets
                            .values()
                            .chain(v.catalog.retired_assets.values())
                            .map(estimate_asset)
                            .sum::<usize>()
                            .saturating_add(
                                v.catalog
                                    .revisions
                                    .values()
                                    .map(|r| {
                                        256 + r.message.len()
                                            + r.blobs
                                                .iter()
                                                .map(|b| b.role.len() + 96)
                                                .sum::<usize>()
                                    })
                                    .sum::<usize>(),
                            )
                            .saturating_add(
                                v.folders
                                    .iter()
                                    .map(|p| p.as_str().len() + 96)
                                    .sum::<usize>(),
                            )
                            .saturating_add(
                                v.tombstones.iter().map(estimate_tombstone).sum::<usize>(),
                            )
                    };
                    meta(before).saturating_add(meta(after)).saturating_add(
                        bodies
                            .iter()
                            .flat_map(|r| r.before.iter().chain(r.after.iter()))
                            .map(estimate_working_copy)
                            .sum::<usize>(),
                    )
                }
                Self::SetFolderAssetPath {
                    before_root,
                    after_root,
                    before_path,
                    after_path,
                    ..
                } => {
                    before_root.as_str().len()
                        + after_root.as_str().len()
                        + before_path.as_str().len()
                        + after_path.as_str().len()
                }
                Self::SetAssetPath {
                    before_path,
                    after_path,
                    before_display_name,
                    after_display_name,
                    ..
                } => {
                    before_path.as_str().len()
                        + after_path.as_str().len()
                        + before_display_name.len()
                        + after_display_name.len()
                }
                Self::SetAsset { before, after, .. }
                | Self::SetRetiredAsset { before, after, .. } => {
                    before.as_deref().map_or(0, estimate_asset)
                        + after.as_deref().map_or(0, estimate_asset)
                }
                Self::SetDependencies { before, after } => {
                    (before.len() + after.len()) * std::mem::size_of::<db::DependencyEdge>()
                        + before
                            .iter()
                            .chain(after)
                            .map(|edge| edge.role.len())
                            .sum::<usize>()
                }
                Self::SetTombstone { before, after, .. } => {
                    before.as_deref().map_or(0, estimate_tombstone)
                        + after.as_deref().map_or(0, estimate_tombstone)
                }
                Self::SetEntrypoint { role, .. } => role.len(),
                Self::SetCatalogUpdatedAt { .. } => std::mem::size_of::<DateTime<Utc>>() * 2,
                Self::SetWorkingCopy { before, after, .. } => {
                    before.as_deref().map_or(0, estimate_working_copy)
                        + after.as_deref().map_or(0, estimate_working_copy)
                }
                Self::ApplyDomainDelta {
                    schema,
                    before,
                    after,
                    delta,
                    ..
                } => {
                    schema.len()
                        + before.domain.len()
                        + after.domain.len()
                        + crate::change_set::history_json_len(delta)
                }
                Self::SetRevisionRecord { before, after, .. } => {
                    before.as_deref().map_or(0, estimate_revision)
                        + after.as_deref().map_or(0, estimate_revision)
                }
                Self::InjectedFailure { message } => message.len(),
            }
    }

    fn merge_key(&self) -> Option<&str> {
        matches!(self, Self::SetWorkingCopy { .. }).then_some("project.working_copy")
    }

    fn try_merge(&mut self, newer: &Self) -> bool {
        match (self, newer) {
            (
                Self::SetWorkingCopy { asset, after, .. },
                Self::SetWorkingCopy {
                    asset: newer_asset,
                    before: newer_before,
                    after: newer_after,
                },
            ) if asset == newer_asset && after == newer_before => {
                *after = newer_after.clone();
                true
            }
            _ => false,
        }
    }
}

impl ProjectResourceOperation {
    fn transition(
        &self,
        target: &mut ProjectResourceState,
        reverse: bool,
    ) -> Result<(), ProjectResourceOperationError> {
        match self {
            Self::SetCheckpoint { id, before, after } => {
                let (expected, replacement) = if reverse {
                    (after, before)
                } else {
                    (before, after)
                };
                if target.catalog.checkpoints.get(id) != expected.as_deref() {
                    return Err(ProjectResourceOperationError::StateMismatch(
                        "checkpoint changed".into(),
                    ));
                }
                match replacement {
                    Some(checkpoint) => {
                        target
                            .catalog
                            .checkpoints
                            .insert(*id, (**checkpoint).clone());
                    }
                    None => {
                        target.catalog.checkpoints.remove(id);
                    }
                }
                Ok(())
            }
            Self::SetProjectMetadata {
                before_name,
                after_name,
                before,
                after,
            } => {
                let (expected_name, replacement_name, expected, replacement) = if reverse {
                    (after_name, before_name, after, before)
                } else {
                    (before_name, after_name, before, after)
                };
                if &target.catalog.project_name != expected_name
                    || &target.catalog.project_metadata != expected
                {
                    return Err(ProjectResourceOperationError::StateMismatch(
                        "project settings changed".into(),
                    ));
                }
                target.catalog.project_name.clone_from(replacement_name);
                target.catalog.project_metadata.clone_from(replacement);
                Ok(())
            }
            Self::SetFolder {
                path,
                before,
                after,
            } => set_presence(
                &mut target.folders,
                path,
                if reverse { *after } else { *before },
                if reverse { *before } else { *after },
                "folder",
            ),
            Self::ApplyResourceTopology {
                before,
                after,
                bodies,
            } => {
                let (source, next) = if reverse {
                    (after.as_ref(), before.as_ref())
                } else {
                    (before.as_ref(), after.as_ref())
                };
                let same_business = |a: &ResourceCatalog, b: &ResourceCatalog| {
                    a.project_id == b.project_id
                        && a.dependencies == b.dependencies
                        && a.assets.len() == b.assets.len()
                        && a.assets.iter().all(|(id, a)| {
                            b.assets.get(id).is_some_and(|b| {
                                a.id == b.id
                                    && a.kind == b.kind
                                    && a.path == b.path
                                    && a.display_name == b.display_name
                                    && a.tags == b.tags
                                    && a.created_at == b.created_at
                            })
                        })
                };
                if !same_business(&target.catalog, &source.catalog)
                    || target.folders != source.folders
                    || target.tombstones != source.tombstones
                    || target.entrypoints != source.entrypoints
                {
                    return Err(ProjectResourceOperationError::StateMismatch(
                        "resource topology semantic source changed".into(),
                    ));
                }
                for body in bodies {
                    let expected = if reverse { &body.after } else { &body.before };
                    let actual = target.working_copies.get(&body.owner);
                    let equal = match (actual, expected) {
                        (None, None) => true,
                        (Some(a), Some(b)) => {
                            a.domain == b.domain && a.revision == b.revision
                            // 确切Image身份由reference原effect/source解释器校验；冷解码Arc不是持久身份。
                        }
                        _ => false,
                    };
                    if !equal {
                        return Err(ProjectResourceOperationError::StateMismatch(
                            "resource topology original body changed".into(),
                        ));
                    }
                }
                let mut known = target.catalog.retired_assets.clone();
                known.extend(target.catalog.assets.iter().map(|(k, v)| (*k, v.clone())));
                let mut active = BTreeMap::new();
                for (id, business) in &next.catalog.assets {
                    let mut record = known.get(id).cloned().unwrap_or_else(|| business.clone());
                    if record.id != business.id
                        || record.kind != business.kind
                        || record.created_at != business.created_at
                    {
                        return Err(ProjectResourceOperationError::StateMismatch(
                            "resource topology static identity changed".into(),
                        ));
                    }
                    record.path = business.path.clone();
                    record.display_name = business.display_name.clone();
                    record.tags = business.tags.clone();
                    active.insert(*id, record);
                }
                for (id, record) in &next.catalog.retired_assets {
                    known.entry(*id).or_insert_with(|| record.clone());
                }
                for id in active.keys() {
                    known.remove(id);
                }
                for (id, record) in source
                    .catalog
                    .revisions
                    .iter()
                    .chain(next.catalog.revisions.iter())
                {
                    if target
                        .catalog
                        .revisions
                        .get(id)
                        .is_some_and(|old| old != record)
                    {
                        return Err(ProjectResourceOperationError::StateMismatch(
                            "immutable resource revision changed".into(),
                        ));
                    }
                    target
                        .catalog
                        .revisions
                        .entry(*id)
                        .or_insert_with(|| record.clone());
                }
                target.catalog.dependencies = next.catalog.dependencies.clone();
                target.catalog.assets = active;
                target.catalog.retired_assets = known;
                target.catalog.updated_at = target.catalog.updated_at.max(next.catalog.updated_at);
                target.folders = next.folders.clone();
                target.tombstones = next.tombstones.clone();
                target.entrypoints = next.entrypoints.clone();
                for body in bodies {
                    let replacement = if reverse { &body.before } else { &body.after };
                    match replacement {
                        Some(copy) => {
                            target.working_copies.insert(body.owner, copy.clone());
                        }
                        None => {
                            target.working_copies.remove(&body.owner);
                        }
                    }
                }
                Ok(())
            }
            Self::SetFolderAssetPath {
                id,
                before_root,
                after_root,
                before_path,
                after_path,
            } => {
                let (source_root, target_root, source, target_path) = if reverse {
                    (after_root, before_root, after_path, before_path)
                } else {
                    (before_root, after_root, before_path, after_path)
                };
                let suffix = source
                    .as_str()
                    .strip_prefix(source_root.as_str())
                    .filter(|s| s.starts_with('/'))
                    .ok_or_else(|| {
                        ProjectResourceOperationError::StateMismatch(
                            "folder asset source prefix".into(),
                        )
                    })?;
                if target_path.as_str().strip_prefix(target_root.as_str()) != Some(suffix) {
                    return Err(ProjectResourceOperationError::StateMismatch(
                        "folder asset target suffix changed".into(),
                    ));
                }
                let asset = target.catalog.assets.get_mut(id).ok_or_else(|| {
                    ProjectResourceOperationError::StateMismatch("folder asset missing".into())
                })?;
                if asset.path != *source {
                    return Err(ProjectResourceOperationError::StateMismatch(
                        "folder asset original path changed".into(),
                    ));
                }
                asset.path.clone_from(target_path);
                Ok(())
            }
            Self::SetAssetPath {
                id,
                before_path,
                after_path,
                before_display_name,
                after_display_name,
            } => {
                let (path, name, next_path, next_name) = if reverse {
                    (
                        after_path,
                        after_display_name,
                        before_path,
                        before_display_name,
                    )
                } else {
                    (
                        before_path,
                        before_display_name,
                        after_path,
                        after_display_name,
                    )
                };
                let record = target.catalog.assets.get_mut(id).ok_or_else(|| {
                    ProjectResourceOperationError::StateMismatch(format!(
                        "asset {id} missing during path transition"
                    ))
                })?;
                if &record.path != path || &record.display_name != name {
                    return Err(ProjectResourceOperationError::StateMismatch(format!(
                        "asset {id} path changed"
                    )));
                }
                record.path.clone_from(next_path);
                record.display_name.clone_from(next_name);
                Ok(())
            }
            Self::SetAsset { id, before, after } => {
                let expected = if reverse { after } else { before };
                let replacement = if reverse { before } else { after };
                let actual = target.catalog.assets.get(id);
                if actual != expected.as_deref() {
                    return Err(ProjectResourceOperationError::StateMismatch(format!(
                        "asset {id} changed while applying a prepared transaction"
                    )));
                }
                match replacement {
                    Some(asset) => {
                        target.catalog.assets.insert(*id, (**asset).clone());
                    }
                    None => {
                        target.catalog.assets.remove(id);
                    }
                }
                Ok(())
            }
            Self::SetRetiredAsset { id, before, after } => {
                let (expected, replacement) = if reverse {
                    (after, before)
                } else {
                    (before, after)
                };
                if target.catalog.retired_assets.get(id) != expected.as_deref() {
                    return Err(ProjectResourceOperationError::StateMismatch(format!(
                        "retired asset {id} changed"
                    )));
                }
                match replacement {
                    Some(record) => {
                        target
                            .catalog
                            .retired_assets
                            .insert(*id, (**record).clone());
                    }
                    None => {
                        target.catalog.retired_assets.remove(id);
                    }
                }
                Ok(())
            }
            Self::SetDependencies { before, after } => {
                let (expected, replacement) = if reverse {
                    (after, before)
                } else {
                    (before, after)
                };
                if &target.catalog.dependencies != expected {
                    return Err(ProjectResourceOperationError::StateMismatch(
                        "dependencies changed".into(),
                    ));
                }
                target.catalog.dependencies.clone_from(replacement);
                Ok(())
            }
            Self::SetTombstone {
                target: entry,
                before,
                after,
            } => {
                let expected = if reverse { after } else { before };
                let replacement = if reverse { before } else { after };
                let position = target
                    .tombstones
                    .iter()
                    .position(|tombstone| &tombstone.target == entry);
                let actual = position.map(|index| &target.tombstones[index]);
                if actual != expected.as_deref() {
                    return Err(ProjectResourceOperationError::StateMismatch(format!(
                        "tombstone for {entry:?} changed while applying a prepared transaction"
                    )));
                }
                if let Some(index) = position {
                    target.tombstones.remove(index);
                }
                if let Some(tombstone) = replacement {
                    target.tombstones.push((**tombstone).clone());
                    target
                        .tombstones
                        .sort_by(|left, right| left.target.cmp(&right.target));
                }
                Ok(())
            }
            Self::SetEntrypoint {
                role,
                before,
                after,
            } => {
                let expected = if reverse { after } else { before };
                let replacement = if reverse { before } else { after };
                if target.entrypoints.get(role).copied() != *expected {
                    return Err(ProjectResourceOperationError::StateMismatch(format!(
                        "entrypoint {role} changed while applying a prepared transaction"
                    )));
                }
                match replacement {
                    Some(asset) => {
                        target.entrypoints.insert(role.clone(), *asset);
                    }
                    None => {
                        target.entrypoints.remove(role);
                    }
                }
                Ok(())
            }
            Self::SetCatalogUpdatedAt { before, after } => {
                // Timestamps are metadata, not concurrency tokens. Checkpoints and trusted
                // policy publications may advance them without invalidating resource Undo.
                let replacement = if reverse { before } else { after };
                target.catalog.updated_at = *replacement;
                Ok(())
            }
            Self::SetWorkingCopy {
                asset,
                before,
                after,
            } => {
                let expected = if reverse { after } else { before };
                let replacement = if reverse { before } else { after };
                if target.working_copies.get(asset) != expected.as_deref() {
                    return Err(ProjectResourceOperationError::StateMismatch(format!(
                        "working copy {asset} changed while applying a prepared transaction"
                    )));
                }
                match replacement {
                    Some(copy) => {
                        target.working_copies.insert(*asset, (**copy).clone());
                    }
                    None => {
                        target.working_copies.remove(asset);
                    }
                }
                Ok(())
            }
            Self::ApplyDomainDelta {
                asset,
                schema,
                before,
                after,
                delta,
                reversed,
            } => {
                let reverse = reverse ^ *reversed;
                let (expected, replacement) = if reverse {
                    (after, before)
                } else {
                    (before, after)
                };
                let copy = target.working_copies.get_mut(asset).ok_or_else(|| {
                    ProjectResourceOperationError::StateMismatch(
                        "incremental working copy missing".into(),
                    )
                })?;
                if RecoveryCopyMeta::from(&*copy) != *expected {
                    return Err(ProjectResourceOperationError::StateMismatch(
                        "incremental author metadata changed".into(),
                    ));
                }
                let state = copy
                    .bytes
                    .working_state()
                    .filter(|state| state.schema() == schema)
                    .ok_or_else(|| {
                        ProjectResourceOperationError::StateMismatch(
                            "incremental codec unavailable".into(),
                        )
                    })?;
                let next = state.transition(delta, reverse).map_err(|error| {
                    ProjectResourceOperationError::StateMismatch(error.to_string())
                })?;
                copy.bytes = crate::ProjectDocumentBytes::from_working_state(next);
                copy.domain.clone_from(&replacement.domain);
                copy.revision = replacement.revision;
                copy.dirty = replacement.dirty;
                Ok(())
            }
            Self::SetRevisionRecord { id, before, after } => {
                let expected = if reverse { after } else { before };
                let replacement = if reverse { before } else { after };
                // Permanent revisions retained after Undo can already exist on Redo.
                if replacement.is_some()
                    && target.catalog.revisions.get(id) == replacement.as_deref()
                {
                    return Ok(());
                }
                if target.catalog.revisions.get(id) != expected.as_deref() {
                    return Err(ProjectResourceOperationError::StateMismatch(format!(
                        "asset revision {id} changed while applying a prepared transaction"
                    )));
                }
                match replacement {
                    Some(revision) => {
                        target.catalog.revisions.insert(*id, (**revision).clone());
                    }
                    None => {
                        target.catalog.revisions.remove(id);
                    }
                }
                Ok(())
            }
            Self::InjectedFailure { message } => {
                Err(ProjectResourceOperationError::Injected(message.clone()))
            }
        }
    }
}

fn set_presence<T: Ord + Clone>(
    values: &mut BTreeSet<T>,
    value: &T,
    expected: bool,
    replacement: bool,
    kind: &str,
) -> Result<(), ProjectResourceOperationError> {
    if values.contains(value) != expected {
        return Err(ProjectResourceOperationError::StateMismatch(format!(
            "{kind} presence changed while applying a prepared transaction"
        )));
    }
    if replacement {
        values.insert(value.clone());
    } else {
        values.remove(value);
    }
    Ok(())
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

fn estimate_asset(asset: &AssetRecord) -> usize {
    std::mem::size_of::<AssetRecord>()
        + asset.path.as_str().len()
        + asset.display_name.len()
        + asset.tags.iter().map(String::len).sum::<usize>()
}

fn estimate_tombstone(tombstone: &ProjectResourceTombstone) -> usize {
    std::mem::size_of::<ProjectResourceTombstone>()
        + tombstone
            .folders
            .iter()
            .map(|path| path.as_str().len())
            .sum::<usize>()
        + tombstone.assets.len() * std::mem::size_of::<AssetId>()
        + tombstone
            .dependencies
            .iter()
            .map(|edge| std::mem::size_of::<db::DependencyEdge>() + edge.role.len())
            .sum::<usize>()
        + tombstone.entrypoints.keys().map(String::len).sum::<usize>()
        + tombstone
            .working_copies
            .values()
            .map(estimate_working_copy)
            .sum::<usize>()
}

fn estimate_working_copy(copy: &ProjectWorkingCopy) -> usize {
    std::mem::size_of::<ProjectWorkingCopy>() + copy.domain.len() + copy.bytes.len()
}

fn estimate_revision(revision: &AssetRevision) -> usize {
    std::mem::size_of::<AssetRevision>()
        + revision.message.len()
        + revision
            .blobs
            .iter()
            .map(|blob| blob.role.len())
            .sum::<usize>()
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
