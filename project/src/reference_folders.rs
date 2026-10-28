//! 有界完整目录集合；作品值仍只在原ProjectResourceState，旧seed计算不授存储信用。
use super::*;
use crate::ProjectEntryRef;
use crate::reference_format as refs;
use db::AssetPath;
use std::collections::BTreeSet;

pub const PROJECT_FOLDERS_MAX_COUNT: usize = 2048;
pub const PROJECT_FOLDERS_MAX_PATH_BYTES: usize = 1024;
pub const PROJECT_FOLDERS_MAX_TOTAL_PATH_BYTES: usize = 1024 * 1024;
pub const PROJECT_FOLDERS_MAX_DEPTH: usize = 512;
pub const PROJECT_FOLDERS_MAX_CREATE_NAME_BYTES: usize = 255;
pub const PROJECT_FOLDERS_OBJECT_BYTES: u64 = 8 * 1024 * 1024;
pub const PROJECT_FOLDERS_QUERY_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// 原Folder路径身份下的完整已删除纯目录子树，不包含资产墓碑载荷。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFolderTombstone {
    pub root: AssetPath,
    pub folders: Vec<AssetPath>,
}

pub(crate) struct DecodedFolderState {
    pub folders: BTreeSet<AssetPath>,
    pub tombstones: Vec<crate::ProjectResourceTombstone>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectFoldersSource {
    Author,
    SelectedSaved,
    Published,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectFoldersCoverage {
    FoldersOnly,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFoldersSourceQuery {
    pub project: db::ProjectId,
    pub expected_revision: ProjectRevision,
    pub expected_cursor: ProjectEditCursor,
    pub source: ProjectFoldersSource,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFoldersSourceView {
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub source: ProjectFoldersSource,
    pub source_token: db::BlobId,
    /// Some root可以仍在pending；此字段不宣称耐久。
    pub explicit_root: bool,
    pub seed_catalog_token: Option<db::BlobId>,
    /// path映射原ProjectEntryRef::Folder，没有新的FolderId。
    pub folders: Vec<AssetPath>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted_subtrees: Vec<ProjectFolderTombstone>,
    pub coverage: ProjectFoldersCoverage,
    pub read_only: bool,
    pub author_dirty_vs_selected: bool,
}

/// codec::decode的Folders专属pre-serde节点预留；覆盖所有read/mixed/declared入口。
pub(crate) fn reserve_decode_nodes(
    items: u64,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    let bytes = items
        .checked_mul(64)
        .ok_or_else(|| refs::budget("folder decode nodes"))?;
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)
}

pub(crate) fn reserve_folder_copy(
    value: &refs::Folders,
    copies: u64,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    let count = value.trash.iter().try_fold(value.paths.len(), |n, t| {
        n.checked_add(t.folders.len())
            .ok_or_else(|| refs::budget("folder count overflow"))
    })?;
    if count > PROJECT_FOLDERS_MAX_COUNT || value.trash.len() > PROJECT_FOLDERS_MAX_COUNT {
        return Err(refs::budget("folder count limit"));
    }
    let mut raw = 0u64;
    for path in value.paths.iter().chain(
        value
            .trash
            .iter()
            .flat_map(|t| std::iter::once(&t.root).chain(t.folders.iter())),
    ) {
        raw = raw
            .checked_add(path.as_str().len() as u64)
            .ok_or_else(|| refs::budget("folder clone path bytes"))?;
    }
    let upper = raw
        .checked_add(
            (count as u64)
                .checked_mul(512)
                .ok_or_else(|| refs::budget("folder clone nodes"))?,
        )
        .and_then(|n| n.checked_add(512))
        .and_then(|n| n.checked_mul(copies))
        .ok_or_else(|| refs::budget("folder clone upper"))?;
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)
}

/// 所有整state克隆都覆盖目录和墓碑，不能只为active集合付费。
pub(crate) fn reserve_state(
    state: &ProjectResourceState,
    copies: u64,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    reserve_state_folder_copy(&state.folders, copies, b)?;
    let count = state.tombstones.iter().try_fold(0u64, |n, t| {
        n.checked_add(t.folders.len() as u64)
            .ok_or_else(|| refs::budget("trash copy count"))
    })?;
    if count
        .checked_add(state.folders.len() as u64)
        .is_none_or(|n| n > PROJECT_FOLDERS_MAX_COUNT as u64)
        || state.tombstones.len() > PROJECT_FOLDERS_MAX_COUNT
    {
        return Err(refs::budget("folder/trash count limit"));
    }
    let raw = state.tombstones.iter().try_fold(0u64, |n, t| {
        let ProjectEntryRef::Folder { path } = &t.target else {
            return Err(refs::invalid("folder trash target"));
        };
        t.folders.iter().try_fold(
            n.checked_add(path.as_str().len() as u64)
                .ok_or_else(|| refs::budget("trash root bytes"))?,
            |n, p| {
                n.checked_add(p.as_str().len() as u64)
                    .ok_or_else(|| refs::budget("trash path bytes"))
            },
        )
    })?;
    let upper = raw
        .checked_add(
            count
                .checked_mul(512)
                .ok_or_else(|| refs::budget("trash copy nodes"))?,
        )
        .and_then(|n| n.checked_add((state.tombstones.len() as u64).checked_mul(512)?))
        .and_then(|n| n.checked_mul(copies))
        .ok_or_else(|| refs::budget("trash copy upper"))?;
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)
}

pub(crate) fn pure_folder_trash(state: &ProjectResourceState) -> bool {
    state.catalog.retired_assets.is_empty()
        && state.tombstones.iter().all(|t| {
            matches!(t.target, ProjectEntryRef::Folder { .. })
                && t.assets.is_empty()
                && t.dependencies.is_empty()
                && t.entrypoints.is_empty()
                && t.working_copies.is_empty()
        })
}

pub(crate) fn from_state(
    state: &ProjectResourceState,
    b: &mut refs::Budget,
) -> Result<refs::Folders, ProjectCommandError> {
    if !pure_folder_trash(state) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "folder bundle cannot contain asset/retired tombstones",
        ));
    }
    reserve_state(state, 1, b)?;
    let value = refs::Folders {
        paths: state.folders.iter().cloned().collect(),
        trash: state
            .tombstones
            .iter()
            .map(|t| {
                let ProjectEntryRef::Folder { path } = &t.target else {
                    unreachable!("profile checked");
                };
                ProjectFolderTombstone {
                    root: path.clone(),
                    folders: t.folders.clone(),
                }
            })
            .collect(),
    };
    validate(&value, &state.catalog, b)?;
    Ok(value)
}

pub(crate) fn reserve_state_folder_copy(
    paths: &BTreeSet<AssetPath>,
    copies: u64,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    b.work(
        (paths.len() as u64)
            .checked_mul(32)
            .ok_or_else(|| refs::budget("folder set scan"))?,
    )?;
    let raw = paths.iter().try_fold(0u64, |n, p| {
        n.checked_add(p.as_str().len() as u64)
            .ok_or_else(|| refs::budget("folder set bytes"))
    })?;
    let upper = raw
        .checked_add(
            (paths.len() as u64)
                .checked_mul(256)
                .ok_or_else(|| refs::budget("folder set nodes"))?,
        )
        .and_then(|n| n.checked_add(256))
        .and_then(|n| n.checked_mul(copies))
        .ok_or_else(|| refs::budget("folder set clone upper"))?;
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)
}
pub(crate) fn from_state_folders(
    paths: &BTreeSet<AssetPath>,
    b: &mut refs::Budget,
) -> Result<refs::Folders, ProjectCommandError> {
    reserve_state_folder_copy(paths, 1, b)?;
    Ok(refs::Folders {
        paths: paths.iter().cloned().collect(),
        trash: Vec::new(),
    })
}

pub(crate) fn validate(
    value: &refs::Folders,
    catalog: &db::ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<BTreeSet<AssetPath>, ProjectCommandError> {
    Ok(validate_state(value, catalog, b)?.folders)
}

pub(crate) fn validate_state(
    value: &refs::Folders,
    catalog: &db::ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<DecodedFolderState, ProjectCommandError> {
    reserve_folder_copy(value, 1, b)?;
    let mut total = 0usize;
    for path in value.paths.iter().chain(
        value
            .trash
            .iter()
            .flat_map(|t| std::iter::once(&t.root).chain(t.folders.iter())),
    ) {
        let text = path.as_str();
        b.work(text.len() as u64)?;
        total = total
            .checked_add(text.len())
            .ok_or_else(|| refs::budget("folder/trash bytes"))?;
        if text.len() > PROJECT_FOLDERS_MAX_PATH_BYTES
            || total > PROJECT_FOLDERS_MAX_TOTAL_PATH_BYTES
            || text.bytes().filter(|c| *c == b'/').count() + 1 > PROJECT_FOLDERS_MAX_DEPTH
        {
            return Err(refs::budget("folder/trash path profile"));
        }
    }
    refs::require(
        value.trash.windows(2).all(|p| p[0].root < p[1].root),
        "trash roots sorted unique",
    )?;
    for t in &value.trash {
        refs::require(
            t.folders.first() == Some(&t.root) && t.folders.windows(2).all(|p| p[0] < p[1]),
            "trash nonempty sorted complete root",
        )?;
        for path in t.folders.iter().skip(1) {
            let suffix = path.as_str().strip_prefix(t.root.as_str());
            refs::require(
                suffix.is_some_and(|s| s.starts_with('/')),
                "trash path outside root",
            )?;
            let (parent, _) = path
                .as_str()
                .rsplit_once('/')
                .ok_or_else(|| refs::invalid("trash child parent"))?;
            b.work(path.as_str().len() as u64 * 16)?;
            refs::require(
                t.folders
                    .binary_search_by(|p| p.as_str().cmp(parent))
                    .is_ok(),
                "trash internal parent missing",
            )?;
        }
    }
    let folders = validate_active(value, catalog, b)?;
    let tombstones = value
        .trash
        .iter()
        .map(|t| crate::ProjectResourceTombstone {
            target: ProjectEntryRef::Folder {
                path: t.root.clone(),
            },
            folders: t.folders.clone(),
            assets: Vec::new(),
            dependencies: Vec::new(),
            entrypoints: Default::default(),
            working_copies: Default::default(),
        })
        .collect();
    Ok(DecodedFolderState {
        folders,
        tombstones,
    })
}

fn validate_active(
    value: &refs::Folders,
    catalog: &db::ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<BTreeSet<AssetPath>, ProjectCommandError> {
    if value.paths.len() > PROJECT_FOLDERS_MAX_COUNT {
        return Err(refs::budget("folder count limit"));
    }
    let mut total = 0usize;
    for path in &value.paths {
        let text = path.as_str();
        b.work(text.len() as u64)?;
        total = total
            .checked_add(text.len())
            .ok_or_else(|| refs::budget("folder path bytes overflow"))?;
        if text.len() > PROJECT_FOLDERS_MAX_PATH_BYTES
            || total > PROJECT_FOLDERS_MAX_TOTAL_PATH_BYTES
            || text.bytes().filter(|c| *c == b'/').count() + 1 > PROJECT_FOLDERS_MAX_DEPTH
        {
            return Err(refs::budget("folder path profile limit"));
        }
    }
    b.work(
        (total as u64)
            .checked_mul(16)
            .ok_or_else(|| refs::budget("folder compare work"))?,
    )?;
    refs::require(
        value.paths.windows(2).all(|pair| pair[0] < pair[1]),
        "folders must be strictly sorted without duplicates",
    )?;
    reserve_folder_copy(value, 1, b)?;
    let set: BTreeSet<_> = value.paths.iter().cloned().collect();
    for path in &value.paths {
        if let Some((parent, _)) = path.as_str().rsplit_once('/') {
            refs::require(
                value
                    .paths
                    .binary_search_by(|path| path.as_str().cmp(parent))
                    .is_ok(),
                "folder parent missing",
            )?;
        }
        refs::require(
            catalog.asset_by_path(path).is_none(),
            "folder/asset path collision",
        )?;
    }
    for asset in catalog.assets.values() {
        if let Some((parent, _)) = asset.path.as_str().rsplit_once('/') {
            refs::require(
                value
                    .paths
                    .binary_search_by(|path| path.as_str().cmp(parent))
                    .is_ok(),
                "asset parent folder missing",
            )?;
        }
    }
    Ok(set)
}

pub(crate) fn seed(
    catalog: &db::ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<refs::Folders, ProjectCommandError> {
    refs::require(
        catalog.assets.len() <= 2,
        "legacy folder seed owner profile",
    )?;
    // 在原seed helper分配前按实际父前缀上界预留；重复路径也保守收费。
    let mut count = crate::resource_operation::STANDARD_FOLDERS.len() as u64;
    let mut bytes = crate::resource_operation::STANDARD_FOLDERS
        .iter()
        .map(|s| s.len() as u64)
        .sum::<u64>();
    for asset in catalog.assets.values() {
        b.work(asset.path.as_str().len() as u64)?;
        for (length, _) in asset.path.as_str().match_indices('/') {
            count = count
                .checked_add(1)
                .ok_or_else(|| refs::budget("seed folder count"))?;
            bytes = bytes
                .checked_add(length as u64)
                .ok_or_else(|| refs::budget("seed folder bytes"))?;
        }
    }
    let upper = bytes
        .checked_add(
            count
                .checked_mul(256)
                .ok_or_else(|| refs::budget("seed nodes"))?,
        )
        .and_then(|n| n.checked_mul(2))
        .ok_or_else(|| refs::budget("seed clone upper"))?;
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)?;
    let paths = crate::resource_operation::seed_folder_paths(catalog)
        .map_err(operation_error)?
        .into_iter()
        .collect();
    let value = refs::Folders {
        paths,
        trash: Vec::new(),
    };
    validate(&value, catalog, b)?;
    Ok(value)
}

/// 只计算typed canonical地址，绝不表示该对象已经存在于CAS。
pub(crate) fn computed_ref(
    project: db::ProjectId,
    value: &refs::Folders,
    b: &mut refs::Budget,
) -> Result<refs::ObjectRef, ProjectCommandError> {
    refs::ObjectBatch::default().put(project, refs::Role::Folders, value, b)
}

pub(crate) struct ResolvedFolders {
    pub value: refs::Folders,
    pub reference: refs::ObjectRef,
    pub explicit_root: bool,
    pub seed_catalog_token: Option<db::BlobId>,
}
pub(crate) async fn resolve_folders<S: AsyncStorage>(
    storage: &S,
    pending: &refs::ObjectBatch,
    project: db::ProjectId,
    reference: Option<&refs::ObjectRef>,
    catalog_reference: &refs::ObjectRef,
    catalog: &db::ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<ResolvedFolders, ProjectCommandError> {
    let (value, explicit_root, seed_catalog_token) = if let Some(reference) = reference {
        (
            refs::read_mixed(storage, pending, reference, project, refs::Role::Folders, b).await?,
            true,
            None,
        )
    } else {
        (seed(catalog, b)?, false, Some(catalog_reference.digest))
    };
    validate(&value, catalog, b)?;
    let actual = computed_ref(project, &value, b)?;
    if let Some(reference) = reference {
        refs::require(*reference == actual, "folder exact canonical source")?;
    }
    Ok(ResolvedFolders {
        value,
        reference: actual,
        explicit_root,
        seed_catalog_token,
    })
}

pub(crate) fn logical_id(
    project: db::ProjectId,
    request: &ProjectSessionEditRequest,
    before: &refs::ObjectRef,
    b: &mut refs::Budget,
) -> Result<db::ChangeSetId, ProjectCommandError> {
    let binding = refs::author_binding(request, b)?;
    Ok(
        cell_id::NamespacedIdGenerator::new(project.into_raw()).derive(format!(
            "reference-folders/1/{}/{}/{}",
            request.command.command_id, binding, before.digest
        )),
    )
}

/// 正式producer清单同时供接受、只读prepare与cold因果重建使用。
pub(crate) fn capability(command: &ProjectCommand) -> Option<&'static str> {
    match command {
        ProjectCommand::CreateFolder { .. } => Some("project.resource.create"),
        ProjectCommand::RenameEntry { .. } => Some("project.resource.rename"),
        ProjectCommand::MoveEntries { .. } => Some("project.resource.move"),
        ProjectCommand::DeleteEntries { .. } => Some("project.resource.delete"),
        ProjectCommand::RestoreEntries { .. } => Some("project.resource.restore"),
        _ => None,
    }
}

fn reserve_path_candidate(
    state: &ProjectResourceState,
    command: &ProjectCommand,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    let (count, prefix_bytes) = match command {
        ProjectCommand::RenameEntry { name, .. } => (1, name.len() as u64),
        ProjectCommand::MoveEntries {
            targets,
            destination,
        } => (
            targets.len() as u64,
            match destination {
                ProjectEntryRef::Folder { path } => path.as_str().len() as u64,
                _ => 0,
            },
        ),
        ProjectCommand::DeleteEntries { targets } | ProjectCommand::RestoreEntries { targets } => {
            (targets.len() as u64, 0)
        }
        _ => return Ok(()),
    };
    // 旧rewrite每个root扫描/复制完整集合；按整批上界在任何候选分配前计费。
    let copies = count
        .checked_mul(8)
        .and_then(|n| n.checked_add(4))
        .ok_or_else(|| refs::budget("folder rewrite copies"))?;
    reserve_state(state, copies, b)?;
    let upper = (state.folders.len() as u64)
        .checked_add(count)
        .and_then(|n| {
            n.checked_mul(prefix_bytes.checked_add(PROJECT_FOLDERS_MAX_PATH_BYTES as u64 + 512)?)
        })
        .and_then(|n| n.checked_mul(copies))
        .and_then(|n| n.checked_add(count.checked_mul(count)?.checked_mul(64)?))
        .ok_or_else(|| refs::budget("folder rewrite prefix/batch upper"))?;
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)
}

fn require_empty_subtrees(
    state: &ProjectResourceState,
    command: &ProjectCommand,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    let unsupported = || {
        ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "folder command requires pure empty folder subtrees without asset/retired tombstones",
        )
    };
    if !pure_folder_trash(state) {
        return Err(unsupported());
    }
    let targets = match command {
        ProjectCommand::RenameEntry { target, .. } => std::slice::from_ref(target),
        ProjectCommand::MoveEntries {
            targets,
            destination,
        } => {
            crate::transaction::validate_target_batch(targets)?;
            crate::transaction::destination_folder(state, destination)?;
            targets.as_slice()
        }
        ProjectCommand::DeleteEntries { targets } | ProjectCommand::RestoreEntries { targets } => {
            crate::transaction::validate_target_batch(targets)?;
            targets.as_slice()
        }
        _ => return Ok(()),
    };
    // 每个源必须在原作者集合存在；不允许上一项迁移产物被后一项重新解释成源。
    for target in targets {
        let ProjectEntryRef::Folder { path } = target else {
            return Err(unsupported());
        };
        if matches!(command, ProjectCommand::RestoreEntries { .. }) {
            if state.tombstone(target).is_none() {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::TargetNotFound,
                    format!("tombstone for {target:?}"),
                ));
            }
            continue;
        }
        if !state.folder_exists(path) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::TargetNotFound,
                format!("folder {}", path.as_str()),
            ));
        }
        for asset in state.catalog.assets.values() {
            b.work(asset.path.as_str().len() as u64 + path.as_str().len() as u64)?;
            if asset.path == *path
                || asset
                    .path
                    .as_str()
                    .strip_prefix(path.as_str())
                    .is_some_and(|suffix| suffix.starts_with('/'))
            {
                return Err(unsupported());
            }
        }
        if let ProjectCommand::MoveEntries {
            destination: ProjectEntryRef::Folder { path: destination },
            ..
        } = command
        {
            if destination == path
                || destination
                    .as_str()
                    .strip_prefix(path.as_str())
                    .is_some_and(|suffix| suffix.starts_with('/'))
            {
                return Err(refs::invalid("folder cannot be moved into itself"));
            }
        }
    }
    Ok(())
}

pub(crate) fn change(
    state: &ProjectResourceState,
    command: &ProjectCommand,
    id: db::ChangeSetId,
    label: &str,
    b: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let capability = capability(command).ok_or_else(|| {
        ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "folder profile command unsupported",
        )
    })?;
    let before = from_state(state, b)?;
    validate(&before, &state.catalog, b)?;
    reserve_path_candidate(state, command, b)?;
    require_empty_subtrees(state, command, b)?;
    reserve_folder_copy(&before, 3, b)?;
    super::reference_settings::reserve_catalog_copy(&state.catalog, 2, b)?;
    let (candidate, forward, reverse) = match command {
        ProjectCommand::CreateFolder { parent, name } => {
            let candidate =
                crate::transaction::prepare_create_folder_candidate(state, parent, name)?;
            (candidate.state, candidate.forward, candidate.reverse)
        }
        ProjectCommand::DeleteEntries { .. } | ProjectCommand::RestoreEntries { .. } => {
            let candidate =
                crate::transaction::prepare_resource_lifecycle_candidate(state, command)?;
            refs::require(
                candidate.affected.is_empty(),
                "folder lifecycle changed assets",
            )?;
            (candidate.state, candidate.forward, candidate.reverse)
        }
        _ => {
            let candidate = crate::transaction::prepare_resource_path_candidate(state, command)?;
            refs::require(
                candidate.affected.is_empty(),
                "empty folder candidate changed assets",
            )?;
            (candidate.state, candidate.forward, candidate.reverse)
        }
    };
    if !matches!(
        command,
        ProjectCommand::DeleteEntries { .. } | ProjectCommand::RestoreEntries { .. }
    ) {
        refs::require(
            candidate.tombstones == state.tombstones,
            "non-lifecycle folder command changed trash",
        )?;
    }
    let after = from_state(&candidate, b)?;
    validate(&after, &state.catalog, b)?;
    refs::require(
        candidate.catalog == state.catalog
            && candidate.entrypoints == state.entrypoints
            && candidate.working_copies == state.working_copies,
        "Folders candidate changed non-folder state",
    )?;
    Ok(ProjectChangeSet::from_states(
        id,
        label,
        None,
        state,
        &candidate,
        forward,
        reverse,
        capability,
        crate::ProjectDependencyImpact::default(),
    )
    .with_project_view_requirement(&state.catalog))
}

pub(super) struct FoldersStage {
    pub change: ProjectChangeSet,
    pub folders: refs::ObjectRef,
    pub selected_folders: refs::ObjectRef,
    pub objects: refs::ObjectBatch,
    pub noop: bool,
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn stage_reference_folders(
        &self,
        request: &ProjectSessionEditRequest,
        b: &mut refs::Budget,
    ) -> Result<FoldersStage, ProjectCommandError> {
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("folders authority absent"))?;
        self.authorize(&request.command.principal, "project.view")?;
        let required = capability(&request.command.command)
            .ok_or_else(|| refs::invalid("folder producer command"))?;
        self.authorize(&request.command.principal, required)?;
        let before = from_state(&self.state, b)?;
        validate(&before, &self.state.catalog, b)?;
        let mut objects = refs::ObjectBatch::default();
        let before_ref = computed_ref(runtime.project, &before, b)?;
        refs::require(
            before_ref == runtime.folders_ref,
            "folder author source mismatch",
        )?;
        if runtime.folders.is_none() {
            let expected = seed(runtime.catalog_value.as_ref(), b)?;
            refs::require(
                expected == before && runtime.selected_folders.is_none(),
                "legacy folder seed changed",
            )?;
        }
        let mut change = change(
            &self.state,
            &request.command.command,
            logical_id(runtime.project, request, &before_ref, b)?,
            &request.command.label,
            b,
        )?;
        self.authorize_change_set(&request.command.principal, &change, false)?;
        if change.operations().is_empty() {
            refs::require(
                change.forward_changes().is_empty() && change.reverse_changes().is_empty(),
                "Folders no-op diff",
            )?;
            return Ok(FoldersStage {
                change,
                folders: runtime.folders_ref.clone(),
                selected_folders: runtime.selected_folders_ref.clone(),
                objects,
                noop: true,
            });
        }
        // 首次旧None实际演化须携真实seed bytes；no-op不改变None形状。
        let stored_before = objects.put(runtime.project, refs::Role::Folders, &before, b)?;
        refs::require(
            stored_before == before_ref,
            "Folders materialized original source",
        )?;
        use db::ReversibleOperation;
        let mut candidate = self.state.clone();
        let mut apply = change.clone();
        apply.apply(&mut candidate).map_err(operation_error)?;
        let after = from_state(&candidate, b)?;
        let after_ref = objects.put(runtime.project, refs::Role::Folders, &after, b)?;
        let forward_diff = objects.put(
            runtime.project,
            refs::Role::Diff,
            &change.forward_changes(),
            b,
        )?;
        let reverse_diff = objects.put(
            runtime.project,
            refs::Role::Diff,
            &change.reverse_changes(),
            b,
        )?;
        let before_catalog = objects.put(
            runtime.project,
            refs::Role::Catalog,
            runtime.catalog_value.as_ref(),
            b,
        )?;
        refs::require(
            before_catalog == runtime.catalog,
            "folder effect raw Catalog source mismatch",
        )?;
        let effect = refs::Effect::Folders {
            before_catalog,
            before: before_ref,
            after: after_ref.clone(),
            forward_diff,
            reverse_diff,
        };
        let producer = crate::entry_origin::EntryProducer::from_validated_request(
            runtime.project,
            &request.command,
            crate::entry_origin::ProducerKind::SessionCommand,
            Some(request.expected.into()),
        );
        change = change.with_fresh_entry_producer(producer)?;
        let original = objects.put(
            runtime.project,
            refs::Role::Request,
            &refs::RequestDataBorrowed::Author { value: request },
            b,
        )?;
        let effect_ref = objects.put(runtime.project, refs::Role::Effect, &effect, b)?;
        let wire = refs::Entry {
            logical_id: change.id,
            label: change.label.clone(),
            origin: refs::Origin::Single {
                request: original.clone(),
            },
            effect: effect_ref,
            forward_requirements: change.authorization_requirements(false).to_vec(),
            reverse_requirements: change.authorization_requirements(true).to_vec(),
            charge: change.estimated_bytes() as u64,
        };
        let reference = objects.put(runtime.project, refs::Role::HistoryEntry, &wire, b)?;
        objects.ledger_entry(&reference, &wire, &effect);
        Ok(FoldersStage {
            change: change.with_reference_entry(refs::StoredEntry {
                reference,
                effect,
                request: original,
            }),
            folders: after_ref,
            selected_folders: runtime.selected_folders_ref.clone(),
            objects,
            noop: false,
        })
    }

    pub async fn query_project_folders_source(
        &self,
        principal: &PrincipalContext,
        query: &ProjectFoldersSourceQuery,
    ) -> Result<ProjectFoldersSourceView, ProjectCommandError> {
        self.authorize(principal, "project.view")?;
        if query.project != self.state.catalog.project_id {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "folder source belongs to another project",
            ));
        }
        if query.expected_revision != self.revision || query.expected_cursor != self.edit_cursor() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "folder source changed",
            ));
        }
        self.read_authority_receipt().await.map_err(|e| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, e.to_string())
        })?;
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("folder authority absent"))?;
        let mut b = refs::Budget::cold();
        let resolved = match query.source {
            ProjectFoldersSource::Author | ProjectFoldersSource::SelectedSaved => {
                resolve_folders(
                    &self.storage,
                    &runtime.pending,
                    runtime.project,
                    if query.source == ProjectFoldersSource::Author {
                        runtime.folders.as_ref()
                    } else {
                        runtime.selected_folders.as_ref()
                    },
                    if query.source == ProjectFoldersSource::Author {
                        &runtime.catalog
                    } else {
                        &runtime.selected_asset_catalog_ref
                    },
                    if query.source == ProjectFoldersSource::Author {
                        runtime.catalog_value.as_ref()
                    } else {
                        runtime.selected_asset_catalog_value.as_ref()
                    },
                    &mut b,
                )
                .await?
            }
            ProjectFoldersSource::Published => {
                let published: refs::PublishedCommit = refs::read_mixed(
                    &self.storage,
                    &runtime.pending,
                    &runtime.head.head.root_view.published_commit,
                    runtime.project,
                    refs::Role::PublishedCommit,
                    &mut b,
                )
                .await?;
                let catalog = refs::read_mixed(
                    &self.storage,
                    &runtime.pending,
                    &published.catalog,
                    runtime.project,
                    refs::Role::Catalog,
                    &mut b,
                )
                .await?;
                resolve_folders(
                    &self.storage,
                    &runtime.pending,
                    runtime.project,
                    published.folders.as_ref(),
                    &published.catalog,
                    &catalog,
                    &mut b,
                )
                .await?
            }
        };
        let view = ProjectFoldersSourceView {
            project: query.project,
            revision: self.revision,
            cursor: self.edit_cursor(),
            source: query.source,
            source_token: resolved.reference.digest,
            explicit_root: resolved.explicit_root,
            seed_catalog_token: resolved.seed_catalog_token,
            folders: resolved.value.paths,
            deleted_subtrees: resolved.value.trash,
            coverage: ProjectFoldersCoverage::FoldersOnly,
            read_only: query.source != ProjectFoldersSource::Author
                || self.access_mode != ProjectAccessMode::Writable,
            author_dirty_vs_selected: runtime.folders_ref != runtime.selected_folders_ref,
        };
        refs::encode(&view, PROJECT_FOLDERS_QUERY_MAX_BYTES, &mut b)?;
        self.read_authority_receipt().await.map_err(|e| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, e.to_string())
        })?;
        if query.expected_revision != self.revision || query.expected_cursor != self.edit_cursor() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "folder source changed during query",
            ));
        }
        Ok(view)
    }
}
