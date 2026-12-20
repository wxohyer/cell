use std::collections::BTreeSet;

use db::{AssetId, AssetPath, AssetRecord};

use crate::{
    ProjectChange, ProjectCommand, ProjectCommandError, ProjectEntryKind, ProjectEntryRef,
    ProjectEntrySnapshot, ProjectEntryState, ProjectErrorCode, ProjectResourceState,
    ProjectResourceTombstone,
};

#[allow(clippy::too_many_arguments)]
pub(crate) struct ProjectResourcePathCandidate {
    pub state: ProjectResourceState,
    pub forward: Vec<ProjectChange>,
    pub reverse: Vec<ProjectChange>,
    pub affected: BTreeSet<AssetId>,
}

/// 原Rename/Move共用候选；时钟只属于旧资源wrapper，不参与reference重放。
pub(crate) fn prepare_resource_path_candidate(
    state: &ProjectResourceState,
    command: &ProjectCommand,
) -> Result<ProjectResourcePathCandidate, ProjectCommandError> {
    // Validate cheap command invariants before cloning the full project state.
    match command {
        ProjectCommand::RenameEntry { name, .. } => validate_name(name)?,
        ProjectCommand::MoveEntries { targets, .. } | ProjectCommand::DeleteEntries { targets } => {
            validate_target_batch(targets)?
        }
        _ => {}
    }
    let mut after = state.clone();
    let mut forward = Vec::new();
    let mut reverse = Vec::new();
    let mut affected = BTreeSet::new();
    match command {
        ProjectCommand::RenameEntry { target, name } => {
            match target {
                ProjectEntryRef::Asset { id } => {
                    let asset = after
                        .catalog
                        .assets
                        .get(id)
                        .cloned()
                        .ok_or_else(|| not_found(format!("asset {id}")))?;
                    let parent = parent_path(asset.path.as_str());
                    let path = join_optional(parent, name)?;
                    ensure_available_except(&after, &path, Some(*id), None)?;
                    let mut renamed = asset.clone();
                    renamed.path = path;
                    renamed.display_name = name.clone();
                    after.catalog.assets.insert(*id, renamed);
                    affected.insert(*id);
                    forward.push(ProjectChange::EntryRenamed {
                        target: target.clone(),
                        before: asset.display_name.clone(),
                        after: name.clone(),
                    });
                    reverse.push(ProjectChange::EntryRenamed {
                        target: target.clone(),
                        before: name.clone(),
                        after: asset.display_name,
                    });
                }
                ProjectEntryRef::Folder { path } => {
                    if !after.folder_exists(path) {
                        return Err(not_found(format!("folder {}", path.as_str())));
                    }
                    let parent = parent_path(path.as_str());
                    let renamed = join_optional(parent, name)?;
                    ensure_available_except(&after, &renamed, None, Some(path))?;
                    if renamed == *path {
                        return Ok(ProjectResourcePathCandidate {
                            state: after,
                            forward,
                            reverse,
                            affected,
                        });
                    }
                    rewrite_folder_prefix(&mut after, path, &renamed, &mut affected)?;
                    forward.push(ProjectChange::EntryRenamed {
                        target: target.clone(),
                        before: leaf_name(path.as_str()).to_owned(),
                        after: name.clone(),
                    });
                    reverse.push(ProjectChange::EntryRenamed {
                        target: ProjectEntryRef::Folder {
                            path: renamed.clone(),
                        },
                        before: name.clone(),
                        after: leaf_name(path.as_str()).to_owned(),
                    });
                }
                ProjectEntryRef::Project { .. } => {
                    return Err(invalid(
                        "project root cannot be renamed by a resource command",
                    ));
                }
            }
            "project.resource.rename"
        }
        ProjectCommand::MoveEntries {
            targets,
            destination,
        } => {
            validate_target_batch(targets)?;
            let destination_path = destination_folder(&after, destination)?;
            for target in targets {
                match target {
                    ProjectEntryRef::Asset { id } => {
                        let asset = after
                            .catalog
                            .assets
                            .get(id)
                            .cloned()
                            .ok_or_else(|| not_found(format!("asset {id}")))?;
                        let path = join_optional(
                            destination_path.as_deref(),
                            leaf_name(asset.path.as_str()),
                        )?;
                        ensure_available_except(&after, &path, Some(*id), None)?;
                        let before_parent =
                            entry_parent(after.catalog.project_id, asset.path.as_str());
                        let mut moved = asset;
                        moved.path = path;
                        after.catalog.assets.insert(*id, moved);
                        affected.insert(*id);
                        forward.push(ProjectChange::EntryMoved {
                            target: target.clone(),
                            before_parent: Some(before_parent.clone()),
                            after_parent: Some(destination.clone()),
                        });
                        reverse.push(ProjectChange::EntryMoved {
                            target: target.clone(),
                            before_parent: Some(destination.clone()),
                            after_parent: Some(before_parent),
                        });
                    }
                    ProjectEntryRef::Folder { path } => {
                        if !after.folder_exists(path) {
                            return Err(not_found(format!("folder {}", path.as_str())));
                        }
                        if destination_path.as_deref().is_some_and(|destination| {
                            destination == path.as_str()
                                || destination.starts_with(&format!("{}/", path.as_str()))
                        }) {
                            return Err(invalid("folder cannot be moved into itself"));
                        }
                        let moved =
                            join_optional(destination_path.as_deref(), leaf_name(path.as_str()))?;
                        ensure_available_except(&after, &moved, None, Some(path))?;
                        if moved == *path {
                            continue;
                        }
                        let before_parent = entry_parent(after.catalog.project_id, path.as_str());
                        rewrite_folder_prefix(&mut after, path, &moved, &mut affected)?;
                        forward.push(ProjectChange::EntryMoved {
                            target: target.clone(),
                            before_parent: Some(before_parent.clone()),
                            after_parent: Some(destination.clone()),
                        });
                        reverse.push(ProjectChange::EntryMoved {
                            target: ProjectEntryRef::Folder { path: moved },
                            before_parent: Some(destination.clone()),
                            after_parent: Some(before_parent),
                        });
                    }
                    ProjectEntryRef::Project { .. } => {
                        return Err(invalid("project root cannot be moved"));
                    }
                }
            }
            "project.resource.move"
        }
        _ => {
            return Err(invalid(
                "path candidate requires RenameEntry or MoveEntries",
            ));
        }
    };
    after.validate().map_err(operation_error)?;
    Ok(ProjectResourcePathCandidate {
        state: after,
        forward,
        reverse,
        affected,
    })
}

/// 原Delete/Restore唯一纯候选；Catalog与资产时钟仍由旧wrapper管理。
pub(crate) fn prepare_resource_lifecycle_candidate(
    state: &ProjectResourceState,
    command: &ProjectCommand,
) -> Result<ProjectResourcePathCandidate, ProjectCommandError> {
    let mut after = state.clone();
    let mut forward = Vec::new();
    let mut reverse = Vec::new();
    let mut affected = BTreeSet::new();
    let mut blockers = BTreeSet::new();
    match command {
        ProjectCommand::DeleteEntries { targets } => {
            validate_target_batch(targets)?;
            let mut tombstones = Vec::with_capacity(targets.len());
            for target in targets {
                if after.tombstone(target).is_some() {
                    return Err(invalid(format!("target {target:?} is already deleted")));
                }
                let tombstone = collect_tombstone(&after, target)?;
                tombstones.push(tombstone);
            }
            let mut selected_assets = BTreeSet::new();
            let mut selected_folders = BTreeSet::new();
            for tombstone in &tombstones {
                if tombstone
                    .assets
                    .iter()
                    .any(|asset| !selected_assets.insert(*asset))
                    || tombstone
                        .folders
                        .iter()
                        .any(|folder| !selected_folders.insert(folder.clone()))
                {
                    return Err(invalid(
                        "overlapping entries cannot be deleted in one command",
                    ));
                }
            }
            let deleted_ids = tombstones
                .iter()
                .flat_map(|tombstone| tombstone.assets.iter().copied())
                .collect::<BTreeSet<_>>();
            for dependency in &after.catalog.dependencies {
                if deleted_ids.contains(&dependency.target)
                    && !deleted_ids.contains(&dependency.source)
                    && after.catalog.assets.contains_key(&dependency.source)
                {
                    blockers.insert(dependency.source);
                }
            }
            if !blockers.is_empty() {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    format!(
                        "delete would break dependencies from {} active assets",
                        blockers.len()
                    ),
                ));
            }
            after
                .catalog
                .dependencies
                .retain(|edge| !deleted_ids.contains(&edge.source));
            affected.extend(deleted_ids);
            for tombstone in tombstones {
                for asset in &tombstone.assets {
                    let record = after
                        .catalog
                        .assets
                        .remove(asset)
                        .ok_or_else(|| not_found(format!("asset {asset}")))?;
                    after.catalog.retired_assets.insert(*asset, record);
                }
                for folder in &tombstone.folders {
                    after.folders.remove(folder);
                }
                for role in tombstone.entrypoints.keys() {
                    after.entrypoints.remove(role);
                }
                for asset in tombstone.working_copies.keys() {
                    after.working_copies.remove(asset);
                }
                after.tombstones.push(tombstone.clone());
                forward.push(ProjectChange::EntryRemoved {
                    target: tombstone.target.clone(),
                });
                for entry in tombstone_entries(&after.catalog, &tombstone)? {
                    reverse.push(ProjectChange::EntryCreated {
                        entry: Box::new(entry),
                    });
                }
            }
            after
                .tombstones
                .sort_by(|left, right| left.target.cmp(&right.target));
            "project.resource.delete"
        }
        ProjectCommand::RestoreEntries { targets } => {
            validate_target_batch(targets)?;
            for target in targets {
                let tombstone = after
                    .tombstone(target)
                    .cloned()
                    .ok_or_else(|| not_found(format!("tombstone for {target:?}")))?;
                for folder in &tombstone.folders {
                    if !after.path_is_available(folder) {
                        return Err(path_conflict(folder));
                    }
                }
                for id in &tombstone.assets {
                    let asset = after
                        .catalog
                        .retired_assets
                        .get(id)
                        .ok_or_else(|| not_found(format!("retired asset {id}")))?;
                    if !after.path_is_available(&asset.path)
                        || after.catalog.assets.contains_key(&asset.id)
                    {
                        return Err(path_conflict(&asset.path));
                    }
                }
                for (role, asset) in &tombstone.entrypoints {
                    if after.entrypoints.contains_key(role) {
                        return Err(invalid(format!(
                            "entrypoint role {role} is already assigned"
                        )));
                    }
                    after.entrypoints.insert(role.clone(), *asset);
                }
                for (asset, copy) in &tombstone.working_copies {
                    after.working_copies.insert(*asset, copy.clone());
                }
                for folder in &tombstone.folders {
                    after.folders.insert(folder.clone());
                }
                for id in &tombstone.assets {
                    let asset = after
                        .catalog
                        .retired_assets
                        .remove(id)
                        .ok_or_else(|| not_found(format!("retired asset {id}")))?;
                    after.catalog.assets.insert(*id, asset);
                    affected.insert(*id);
                }
                after
                    .catalog
                    .dependencies
                    .extend(tombstone.dependencies.iter().cloned());
                after
                    .tombstones
                    .retain(|candidate| &candidate.target != target);
                for entry in tombstone_entries(&after.catalog, &tombstone)? {
                    forward.push(ProjectChange::EntryCreated {
                        entry: Box::new(entry),
                    });
                }
                reverse.push(ProjectChange::EntryRemoved {
                    target: target.clone(),
                });
            }
            "project.resource.restore"
        }
        _ => {
            return Err(invalid(
                "lifecycle candidate requires DeleteEntries or RestoreEntries",
            ));
        }
    };
    after.validate().map_err(operation_error)?;
    Ok(ProjectResourcePathCandidate {
        state: after,
        forward,
        reverse,
        affected,
    })
}

fn collect_tombstone(
    state: &ProjectResourceState,
    target: &ProjectEntryRef,
) -> Result<ProjectResourceTombstone, ProjectCommandError> {
    let (folders, assets) = match target {
        ProjectEntryRef::Asset { id } => (
            Vec::new(),
            vec![
                state
                    .catalog
                    .assets
                    .get(id)
                    .cloned()
                    .ok_or_else(|| not_found(format!("asset {id}")))?,
            ],
        ),
        ProjectEntryRef::Folder { path } => {
            if !state.folder_exists(path) {
                return Err(not_found(format!("folder {}", path.as_str())));
            }
            let prefix = format!("{}/", path.as_str());
            let folders = state
                .folders
                .iter()
                .filter(|candidate| {
                    candidate.as_str() == path.as_str() || candidate.as_str().starts_with(&prefix)
                })
                .cloned()
                .collect::<Vec<_>>();
            let assets = state
                .catalog
                .assets
                .values()
                .filter(|asset| asset.path.as_str().starts_with(&prefix))
                .cloned()
                .collect::<Vec<_>>();
            (folders, assets)
        }
        ProjectEntryRef::Project { .. } => {
            return Err(invalid("project root cannot be deleted"));
        }
    };
    let ids = assets.iter().map(|asset| asset.id).collect::<BTreeSet<_>>();
    let entrypoints = state
        .entrypoints
        .iter()
        .filter(|(_, asset)| ids.contains(asset))
        .map(|(role, asset)| (role.clone(), *asset))
        .collect();
    let working_copies = ids
        .iter()
        .filter_map(|asset| {
            state
                .working_copies
                .get(asset)
                .cloned()
                .map(|copy| (*asset, copy))
        })
        .collect();
    Ok(ProjectResourceTombstone {
        target: target.clone(),
        folders,
        dependencies: state
            .catalog
            .dependencies
            .iter()
            .filter(|edge| ids.contains(&edge.source))
            .cloned()
            .collect(),
        assets: assets.iter().map(|asset| asset.id).collect(),
        entrypoints,
        working_copies,
    })
}

fn rewrite_folder_prefix(
    state: &mut ProjectResourceState,
    before: &AssetPath,
    after: &AssetPath,
    affected: &mut BTreeSet<AssetId>,
) -> Result<(), ProjectCommandError> {
    let prefix = format!("{}/", before.as_str());
    let moving_folders = state
        .folders
        .iter()
        .filter(|path| path.as_str() == before.as_str() || path.as_str().starts_with(&prefix))
        .cloned()
        .collect::<BTreeSet<_>>();
    let is_outside_folder =
        |path: &AssetPath| state.folders.contains(path) && !moving_folders.contains(path);
    let mut rewritten_folders = Vec::with_capacity(moving_folders.len());
    for folder in &moving_folders {
        let suffix = folder
            .as_str()
            .strip_prefix(before.as_str())
            .ok_or_else(|| invalid("folder path missing expected prefix"))?;
        let rewritten =
            AssetPath::new(format!("{}{}", after.as_str(), suffix)).map_err(operation_error)?;
        if is_outside_folder(&rewritten) {
            return Err(path_conflict(&rewritten));
        }
        rewritten_folders.push(rewritten);
    }
    let mut outside_asset_paths = BTreeSet::new();
    let mut rewritten_assets = Vec::new();
    for asset in state.catalog.assets.values() {
        if let Some(suffix) = asset.path.as_str().strip_prefix(&prefix) {
            let rewritten = AssetPath::new(format!("{}/{}", after.as_str(), suffix))
                .map_err(operation_error)?;
            if is_outside_folder(&rewritten) {
                return Err(path_conflict(&rewritten));
            }
            rewritten_assets.push((asset.id, rewritten));
        } else {
            outside_asset_paths.insert(&asset.path);
        }
    }
    for (_, rewritten) in &rewritten_assets {
        if outside_asset_paths.contains(rewritten) {
            return Err(path_conflict(rewritten));
        }
    }
    for folder in &moving_folders {
        state.folders.remove(folder);
    }
    for folder in rewritten_folders {
        state.folders.insert(folder);
    }
    for (id, rewritten) in rewritten_assets {
        if let Some(asset) = state.catalog.assets.get_mut(&id) {
            asset.path = rewritten;
            affected.insert(id);
        }
    }
    Ok(())
}

pub(crate) fn destination_folder(
    state: &ProjectResourceState,
    target: &ProjectEntryRef,
) -> Result<Option<String>, ProjectCommandError> {
    match target {
        ProjectEntryRef::Project { id } if *id == state.catalog.project_id => Ok(None),
        ProjectEntryRef::Folder { path } if state.folder_exists(path) => {
            Ok(Some(path.as_str().to_owned()))
        }
        ProjectEntryRef::Project { .. } => Err(not_found("project root")),
        ProjectEntryRef::Folder { path } => Err(not_found(format!("folder {}", path.as_str()))),
        ProjectEntryRef::Asset { .. } => Err(invalid("destination must be a folder or project")),
    }
}

pub(crate) fn validate_target_batch(
    targets: &[ProjectEntryRef],
) -> Result<(), ProjectCommandError> {
    if targets.is_empty() {
        return Err(invalid("at least one target is required"));
    }
    let unique = targets.iter().cloned().collect::<BTreeSet<_>>();
    if unique.len() != targets.len() {
        return Err(invalid("duplicate target selection"));
    }
    let folders = targets
        .iter()
        .filter_map(|target| match target {
            ProjectEntryRef::Folder { path } => Some(path.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    if folders.iter().enumerate().any(|(index, left)| {
        folders.iter().skip(index + 1).any(|right| {
            left.starts_with(&format!("{right}/")) || right.starts_with(&format!("{left}/"))
        })
    }) {
        return Err(invalid("nested folders cannot be selected in one command"));
    }
    Ok(())
}

fn ensure_available_except(
    state: &ProjectResourceState,
    path: &AssetPath,
    asset: Option<AssetId>,
    folder: Option<&AssetPath>,
) -> Result<(), ProjectCommandError> {
    if state
        .catalog
        .asset_by_path(path)
        .is_some_and(|existing| Some(existing.id) != asset)
        || (state.folder_exists(path) && folder != Some(path))
    {
        Err(path_conflict(path))
    } else {
        Ok(())
    }
}

pub(crate) fn next_available_copy_path(
    destination: Option<&str>,
    source: &AssetPath,
    available: impl Fn(&AssetPath) -> bool,
) -> Result<AssetPath, ProjectCommandError> {
    let leaf = leaf_name(source.as_str());
    let (stem, extension) = leaf
        .rsplit_once('.')
        .map_or((leaf, ""), |(stem, extension)| (stem, extension));
    for index in 1..=10_000 {
        let suffix = if index == 1 {
            " Copy".to_owned()
        } else {
            format!(" Copy {index}")
        };
        let leaf = if extension.is_empty() {
            format!("{stem}{suffix}")
        } else {
            format!("{stem}{suffix}.{extension}")
        };
        let candidate = join_optional(destination, &leaf)?;
        if available(&candidate) {
            return Ok(candidate);
        }
    }
    Err(invalid("could not allocate a duplicate asset name"))
}

pub(crate) fn import_requires_adapter(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        matches!(
            extension.to_ascii_lowercase().as_str(),
            "cellmodel"
                | "cellmaterial"
                | "celltexture"
                | "cellimport"
                | "cellrenderrecipe"
                | "blueprint_library"
        )
    })
}

/// A generic image remains raw original content. SVG is qualified before a
/// Project Command can publish its candidate, including content replacement.
pub(crate) fn validate_svg_source(name: &str, bytes: &[u8]) -> Result<(), ProjectCommandError> {
    use cell_graphics::svg::{MAX_SOURCE_BYTES, SvgDocument, SvgError, has_svg_extension};
    if !has_svg_extension(name) {
        return Ok(());
    }
    SvgDocument::parse(bytes, SvgDocument::normalization_cost(MAX_SOURCE_BYTES))
        .map(|_| ())
        .map_err(|error| {
            let code = match &error {
                SvgError::Budget(_) => ProjectErrorCode::BudgetExceeded,
                SvgError::Unsupported(_) => ProjectErrorCode::Unsupported,
                SvgError::Invalid(_) => ProjectErrorCode::InvalidRequest,
            };
            ProjectCommandError::new(code, format!("{name}: {error}"))
        })
}

pub(crate) fn imported_kind(name: &str) -> db::AssetKind {
    match name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("bp") => db::AssetKind::Blueprint,
        Some("blueprint_library") => db::AssetKind::Custom("blueprint_library".into()),
        Some("scene") => db::AssetKind::Scene,
        Some("prefab") => db::AssetKind::Prefab,
        Some("fx" | "celleffect") => db::AssetKind::Effect,
        Some("eui") => db::AssetKind::Custom("ui".into()),
        Some("cellimport") => db::AssetKind::Custom("cell.import_record".into()),
        Some("cellrenderrecipe") => db::AssetKind::Custom("cell.render_recipe".into()),
        Some("material" | "cellmaterial") => db::AssetKind::Material,
        // Source image files stay generic Image assets. `Texture` is reserved for Cell's
        // authored texture format and its renderer-specific metadata.
        Some(
            "png" | "jpg" | "jpeg" | "bmp" | "tga" | "webp" | "gif" | "tif" | "tiff" | "hdr"
            | "exr" | "dds" | "ktx" | "ktx2" | "svg",
        ) => db::AssetKind::Image,
        Some("celltexture") => db::AssetKind::Texture,
        Some("gltf" | "glb" | "fbx" | "cellmodel") => db::AssetKind::Model,
        Some("ply" | "splat" | "ksplat") => db::AssetKind::Custom("gaussian-splat".into()),
        Some("anim" | "animation") => db::AssetKind::Animation,
        Some("wav" | "mp3" | "ogg") => db::AssetKind::Audio,
        _ => db::AssetKind::Binary,
    }
}

fn tombstone_entries(
    catalog: &db::ResourceCatalog,
    tombstone: &ProjectResourceTombstone,
) -> Result<Vec<ProjectEntrySnapshot>, ProjectCommandError> {
    let project_id = catalog.project_id;
    let mut entries = tombstone
        .folders
        .iter()
        .cloned()
        .map(|path| folder_snapshot(project_id, path))
        .collect::<Vec<_>>();
    for id in &tombstone.assets {
        let record = catalog
            .assets
            .get(id)
            .or_else(|| catalog.retired_assets.get(id))
            .ok_or_else(|| not_found(format!("asset identity {id}")))?;
        entries.push(asset_snapshot(project_id, record));
    }
    Ok(entries)
}

pub(crate) fn folder_snapshot(project_id: db::ProjectId, path: AssetPath) -> ProjectEntrySnapshot {
    ProjectEntrySnapshot {
        key: ProjectEntryRef::Folder { path: path.clone() },
        parent: Some(entry_parent(project_id, path.as_str())),
        display_name: leaf_name(path.as_str()).to_owned(),
        relative_path: Some(path),
        kind: ProjectEntryKind::Folder,
        state: ProjectEntryState::Clean,
    }
}

pub(crate) fn asset_snapshot(
    project_id: db::ProjectId,
    asset: &AssetRecord,
) -> ProjectEntrySnapshot {
    ProjectEntrySnapshot {
        key: ProjectEntryRef::Asset { id: asset.id },
        parent: Some(entry_parent(project_id, asset.path.as_str())),
        display_name: asset.display_name.clone(),
        relative_path: Some(asset.path.clone()),
        kind: ProjectEntryKind::Asset {
            asset_kind: asset.kind.clone(),
        },
        state: ProjectEntryState::Clean,
    }
}

fn entry_parent(project_id: db::ProjectId, path: &str) -> ProjectEntryRef {
    parent_path(path).map_or(ProjectEntryRef::Project { id: project_id }, |parent| {
        ProjectEntryRef::Folder {
            path: AssetPath::new(parent).expect("validated asset path has a valid parent"),
        }
    })
}

pub(crate) fn validate_name(name: &str) -> Result<(), ProjectCommandError> {
    if name.is_empty()
        || name.trim() != name
        || name.len() > 255
        || name.contains(['/', '\\', '\0'])
        || matches!(name, "." | "..")
    {
        Err(invalid(format!("invalid entry name {name:?}")))
    } else {
        Ok(())
    }
}

pub(crate) fn validate_entrypoint_role(role: &str) -> Result<(), ProjectCommandError> {
    if !role.is_empty()
        && role.len() <= 128
        && role
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || matches!(value, b'-' | b'_' | b'.'))
    {
        Ok(())
    } else {
        Err(invalid(format!("invalid entrypoint role {role:?}")))
    }
}

pub(crate) fn join_optional(
    parent: Option<&str>,
    leaf: &str,
) -> Result<AssetPath, ProjectCommandError> {
    let value = parent.map_or_else(|| leaf.to_owned(), |parent| format!("{parent}/{leaf}"));
    AssetPath::new(value).map_err(operation_error)
}

fn parent_path(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

fn leaf_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, leaf)| leaf)
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn not_found(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::TargetNotFound, message)
}

fn path_conflict(path: &AssetPath) -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::PathConflict,
        format!("path {} is already in use", path.as_str()),
    )
}

fn operation_error(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
}

#[cfg(test)]
mod blueprint_extension_tests {
    use super::*;

    #[test]
    fn blueprint_file_extension_is_bp_and_does_not_change_library_kind() {
        assert_eq!(imported_kind("Logic.bp"), db::AssetKind::Blueprint);
        assert_eq!(imported_kind("Logic.BP"), db::AssetKind::Blueprint);
        assert_eq!(imported_kind("Logic.blueprint"), db::AssetKind::Binary);
        assert_eq!(
            imported_kind("Shared.blueprint_library"),
            db::AssetKind::Custom("blueprint_library".into())
        );
    }
}

#[cfg(test)]
mod gaussian_source_classification_tests {
    #[test]
    fn canonical_render_recipe_sources_require_a_registered_domain_adapter() {
        for name in ["Studio.cellrenderrecipe", "Studio.CELLRENDERRECIPE"] {
            assert_eq!(
                super::imported_kind(name),
                db::AssetKind::Custom("cell.render_recipe".into())
            );
            assert!(super::import_requires_adapter(name));
        }
        assert_eq!(super::imported_kind("Studio.recipe"), db::AssetKind::Binary);
        assert!(!super::import_requires_adapter("Studio.recipe"));
    }
    #[test]
    fn raw_gaussian_sources_use_extensible_kind_without_claiming_mesh_geometry() {
        for name in ["cloud.ply", "cloud.SPLAT", "cloud.ksplat", "cloud.KSPLAT"] {
            assert_eq!(
                super::imported_kind(name),
                db::AssetKind::Custom("gaussian-splat".into())
            );
        }
        assert_eq!(super::imported_kind("cloud.bin"), db::AssetKind::Binary);
        assert_eq!(super::imported_kind("model.glb"), db::AssetKind::Model);
    }
}
