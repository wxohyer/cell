//! 原资产路径reducer的reference接入；路径投影不拥有正文、版本或持久身份。
use super::*;
use crate::reference_format as refs;
use db::{AssetId, AssetPath, BlobId, ResourceCatalog};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectAssetPathsSource {
    Author,
    SelectedSaved,
    Published,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectAssetPathsCoverage {
    AssetPathsOnly,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAssetPathsSourceQuery {
    pub project: db::ProjectId,
    pub expected_revision: ProjectRevision,
    pub expected_cursor: ProjectEditCursor,
    pub source: ProjectAssetPathsSource,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAssetPathRecord {
    pub asset: AssetId,
    pub path: AssetPath,
    pub display_name: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAssetPathsSourceView {
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub source: ProjectAssetPathsSource,
    pub source_token: BlobId,
    pub catalog_token: BlobId,
    pub explicit_root: bool,
    pub records: Vec<ProjectAssetPathRecord>,
    pub coverage: ProjectAssetPathsCoverage,
    pub read_only: bool,
    pub author_dirty_vs_selected: bool,
}

pub(crate) fn same_paths(a: &ResourceCatalog, b: &ResourceCatalog) -> bool {
    a.project_id == b.project_id
        && a.assets.len() == b.assets.len()
        && a.assets.iter().all(|(id, record)| {
            b.assets.get(id).is_some_and(|other| {
                record.id == *id
                    && other.id == *id
                    && record.path == other.path
                    && record.display_name == other.display_name
            })
        })
}

/// 来源可有不同保存pin/settings，但项目及完整静态资产身份必须一致。
pub(crate) fn require_static_assets(
    a: &ResourceCatalog,
    b: &ResourceCatalog,
) -> Result<(), ProjectCommandError> {
    refs::require(
        a.project_id == b.project_id
            && a.assets.len() <= refs::MAX_ACTIVE_AUTHORS
            && a.assets.len() == b.assets.len()
            && a.dependencies.is_empty()
            && b.dependencies.is_empty()
            && a.assets.iter().all(|(id, old)| {
                b.assets.get(id).is_some_and(|next| {
                    old.id == *id
                        && next.id == *id
                        && old.kind == next.kind
                        && old.tags == next.tags
                        && old.created_at == next.created_at
                })
            }),
        "asset path static identity/owner topology changed",
    )
}

fn records(
    catalog: &ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<Vec<ProjectAssetPathRecord>, ProjectCommandError> {
    refs::require(
        catalog.assets.len() <= refs::MAX_ACTIVE_AUTHORS,
        "asset path owner bound",
    )?;
    super::reference_settings::reserve_catalog_copy(catalog, 1, b)?;
    Ok(catalog
        .assets
        .iter()
        .map(|(id, asset)| ProjectAssetPathRecord {
            asset: *id,
            path: asset.path.clone(),
            display_name: asset.display_name.clone(),
        })
        .collect())
}

/// 仅编码真实有序typed投影；Catalog hash变化不等于路径变脏。
pub(crate) fn path_token(
    catalog: &ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<BlobId, ProjectCommandError> {
    let paths = records(catalog, b)?;
    let encoded = refs::encode(&paths, refs::DATA_BYTES, b)?;
    b.work(encoded.len() as u64)?;
    Ok(BlobId::for_bytes(&encoded))
}

pub(crate) fn project_catalog_paths(
    source: &ResourceCatalog,
    paths: &ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<Arc<ResourceCatalog>, ProjectCommandError> {
    require_static_assets(source, paths)?;
    super::reference_settings::reserve_catalog_copy(source, 1, b)?;
    super::reference_settings::reserve_catalog_copy(paths, 1, b)?;
    let mut projected = source.clone();
    for (id, asset) in &mut projected.assets {
        asset.path.clone_from(&paths.assets[id].path);
        asset
            .display_name
            .clone_from(&paths.assets[id].display_name);
    }
    db::validate_catalog(&projected).map_err(|e| refs::invalid(e.to_string()))?;
    Ok(Arc::new(projected))
}

pub(crate) fn logical_id(
    project: db::ProjectId,
    request: &ProjectSessionEditRequest,
    before_catalog: &refs::ObjectRef,
    b: &mut refs::Budget,
) -> Result<db::ChangeSetId, ProjectCommandError> {
    let binding = refs::author_binding(request, b)?;
    Ok(
        cell_id::NamespacedIdGenerator::new(project.into_raw()).derive(format!(
            "reference-asset-paths/1/{}/{}/{}",
            request.command.command_id, binding, before_catalog.digest
        )),
    )
}

pub(crate) fn is_joint_path_command(
    state: &ProjectResourceState,
    command: &ProjectCommand,
) -> bool {
    if is_asset_path_command(command) {
        return true;
    }
    let targets: Vec<_> = match command {
        ProjectCommand::RenameEntry { target, .. } => vec![target],
        ProjectCommand::MoveEntries { targets, .. } => targets.iter().collect(),
        _ => return false,
    };
    targets.iter().any(|target| {
        if let crate::ProjectEntryRef::Folder { path } = target {
            state.catalog.assets.values().any(|a| {
                a.path
                    .as_str()
                    .strip_prefix(path.as_str())
                    .is_some_and(|s| s.starts_with('/'))
            })
        } else {
            false
        }
    })
}

pub(crate) fn is_asset_path_command(command: &ProjectCommand) -> bool {
    match command {
        ProjectCommand::RenameEntry {
            target: crate::ProjectEntryRef::Asset { .. },
            ..
        } => true,
        ProjectCommand::MoveEntries { targets, .. } => targets
            .iter()
            .any(|t| matches!(t, crate::ProjectEntryRef::Asset { .. })),
        _ => false,
    }
}

pub(crate) fn change(
    state: &ProjectResourceState,
    command: &ProjectCommand,
    id: db::ChangeSetId,
    label: &str,
    b: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let capability = match command {
        ProjectCommand::RenameEntry {
            target: crate::ProjectEntryRef::Asset { id },
            ..
        } => {
            if !state.catalog.assets.contains_key(id) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::TargetNotFound,
                    "asset rename source missing",
                ));
            }
            "project.resource.rename"
        }
        ProjectCommand::MoveEntries {
            targets,
            destination,
        } => {
            crate::transaction::validate_target_batch(targets)?;
            crate::transaction::destination_folder(state, destination)?;
            for target in targets {
                let crate::ProjectEntryRef::Asset { id } = target else {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "mixed asset/folder moves are outside asset path profile",
                    ));
                };
                if !state.catalog.assets.contains_key(id) {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::TargetNotFound,
                        "asset move original source missing",
                    ));
                }
            }
            "project.resource.move"
        }
        _ => {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "asset path command unsupported",
            ));
        }
    };
    refs::require(
        state.catalog.assets.len() <= refs::MAX_ACTIVE_AUTHORS
            && state.catalog.dependencies.is_empty(),
        "asset path owner profile",
    )?;
    super::reference_folders::reserve_state(state, 4, b)?;
    super::reference_settings::reserve_catalog_copy(&state.catalog, 4, b)?;
    let candidate = crate::transaction::prepare_resource_path_candidate(state, command)?;
    require_static_assets(&state.catalog, &candidate.state.catalog)?;
    let changed: std::collections::BTreeSet<_> = state
        .catalog
        .assets
        .iter()
        .filter_map(|(id, old)| {
            let new = &candidate.state.catalog.assets[id];
            (old.path != new.path || old.display_name != new.display_name).then_some(*id)
        })
        .collect();
    let keep = |c: &ProjectChange| match c {
        ProjectChange::EntryRenamed {
            target: crate::ProjectEntryRef::Asset { id },
            ..
        }
        | ProjectChange::EntryMoved {
            target: crate::ProjectEntryRef::Asset { id },
            ..
        } => changed.contains(id),
        _ => false,
    };
    let forward = candidate.forward.into_iter().filter(&keep).collect();
    let reverse = candidate.reverse.into_iter().filter(&keep).collect();
    let targets: Vec<_> = match command {
        ProjectCommand::RenameEntry { target, .. } => vec![target],
        ProjectCommand::MoveEntries { targets, .. } => targets.iter().collect(),
        _ => unreachable!(),
    };
    // 整批原targets均参与读取和原写能力检查；即使未变化目标没有operation也不能豁免。
    let requirements = targets
        .into_iter()
        .filter_map(|target| {
            if let crate::ProjectEntryRef::Asset { id } = target {
                Some(*id)
            } else {
                None
            }
        })
        .flat_map(|id| {
            [
                crate::AuthorizationRequirement::asset(&state.catalog, capability, id),
                crate::AuthorizationRequirement::asset(&state.catalog, "asset.view", id),
            ]
        })
        .collect();
    Ok(ProjectChangeSet::from_asset_path_states(
        id,
        label,
        state,
        &candidate.state,
        forward,
        reverse,
        capability,
    )?
    .with_project_view_requirement(&state.catalog)
    .with_additional_requirements(requirements))
}

pub(crate) fn change_with_request(
    state: &ProjectResourceState,
    request: &ProjectSessionEditRequest,
    id: db::ChangeSetId,
    b: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    if is_asset_path_command(&request.command.command) {
        return change(
            state,
            &request.command.command,
            id,
            &request.command.label,
            b,
        );
    }
    let roots =
        super::reference_resource_paths::folder_root_mappings(state, &request.command.command)?;
    let proposal = super::reference_resource_paths::prepare_reference_resource_paths(
        state,
        &request.command,
        id,
        b,
    )?;
    proposal.narrow_resource_paths(&state.catalog, &roots)
}

pub(super) struct AssetPathsStage {
    pub change: ProjectChangeSet,
    pub folders: refs::ObjectRef,
    pub folders_value: Arc<refs::Folders>,
    pub catalog: refs::ObjectRef,
    pub catalog_value: Arc<ResourceCatalog>,

    pub selected_resource_catalog: refs::ObjectRef,
    pub selected_resource_catalog_value: Arc<ResourceCatalog>,
    pub objects: refs::ObjectBatch,
    pub noop: bool,
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn stage_reference_asset_paths(
        &self,
        request: &ProjectSessionEditRequest,
        b: &mut refs::Budget,
    ) -> Result<AssetPathsStage, ProjectCommandError> {
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("asset path authority missing"))?;
        self.authorize(&request.command.principal, "project.view")?;
        if !is_asset_path_command(&request.command.command) {
            for required in super::reference_resource_paths::resource_path_requirements(
                &self.state,
                &request.command.command,
                b,
            )? {
                self.authorize_requirement(&request.command.principal, &required)?;
            }
        }
        let mut change = change_with_request(
            &self.state,
            request,
            logical_id(runtime.project, request, &runtime.catalog, b)?,
            b,
        )?;
        self.authorize_change_set(&request.command.principal, &change, false)?;
        let mut objects = refs::ObjectBatch::default();
        if change.operations().is_empty() {
            refs::require(
                change.forward_changes().is_empty() && change.reverse_changes().is_empty(),
                "asset path noop diff",
            )?;
            return Ok(AssetPathsStage {
                folders: runtime.folders_ref.clone(),
                folders_value: runtime.folders_value.clone(),
                change,
                catalog: runtime.catalog.clone(),
                catalog_value: runtime.catalog_value.clone(),
                selected_resource_catalog: runtime.selected_resource_catalog.clone(),
                selected_resource_catalog_value: runtime.selected_resource_catalog_value.clone(),
                objects,
                noop: true,
            });
        }
        let before = objects.put(
            runtime.project,
            refs::Role::Catalog,
            runtime.catalog_value.as_ref(),
            b,
        )?;
        refs::require(
            before == runtime.catalog
                && same_paths(runtime.catalog_value.as_ref(), &self.state.catalog),
            "asset path bound raw Catalog/source mismatch",
        )?;
        let mut candidate = self.state.clone();
        use db::ReversibleOperation;
        change
            .clone()
            .apply(&mut candidate)
            .map_err(operation_error)?;
        let catalog_value =
            project_catalog_paths(runtime.catalog_value.as_ref(), &candidate.catalog, b)?;
        let catalog = objects.put(
            runtime.project,
            refs::Role::Catalog,
            catalog_value.as_ref(),
            b,
        )?;
        let before_folder_value = super::reference_folders::from_state(&self.state, b)?;
        let before_folders = objects.put(
            runtime.project,
            refs::Role::Folders,
            &before_folder_value,
            b,
        )?;
        refs::require(
            before_folders == runtime.folders_ref,
            "asset path original folders source mismatch",
        )?;
        let next_folders_value = super::reference_folders::from_state(&candidate, b)?;
        let next_folders =
            objects.put(runtime.project, refs::Role::Folders, &next_folders_value, b)?;
        let next_folders_value = Arc::new(next_folders_value);
        let effect = refs::Effect::AssetPaths {
            before_archive: runtime.archive.clone(),
            before_settings: runtime.settings.clone(),
            after_folders: next_folders.clone(),
            before_folders,
            before_catalog: before,
            after_catalog: catalog.clone(),
            forward_diff: objects.put(
                runtime.project,
                refs::Role::Diff,
                &change.forward_changes(),
                b,
            )?,
            reverse_diff: objects.put(
                runtime.project,
                refs::Role::Diff,
                &change.reverse_changes(),
                b,
            )?,
        };
        change = change.with_fresh_entry_producer(
            crate::entry_origin::EntryProducer::from_validated_request(
                runtime.project,
                &request.command,
                crate::entry_origin::ProducerKind::SessionCommand,
                Some(request.expected.into()),
            ),
        )?;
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
        let stored = objects.put(runtime.project, refs::Role::HistoryEntry, &wire, b)?;
        objects.ledger_entry(&stored, &wire, &effect);
        Ok(AssetPathsStage {
            folders: next_folders.clone(),
            folders_value: next_folders_value.clone(),
            change: change
                .with_reference_entry(refs::StoredEntry {
                    reference: stored,
                    effect,
                    request: original,
                })
                .with_asset_path_catalogs(
                    (runtime.catalog.clone(), runtime.catalog_value.clone()),
                    (catalog.clone(), catalog_value.clone()),
                    b,
                )?
                .with_resource_folders(
                    (runtime.folders_ref.clone(), runtime.folders_value.clone()),
                    (next_folders, next_folders_value),
                    b,
                )?,
            catalog,
            catalog_value,

            selected_resource_catalog: runtime.selected_resource_catalog.clone(),
            selected_resource_catalog_value: runtime.selected_resource_catalog_value.clone(),
            objects,
            noop: false,
        })
    }

    pub async fn query_project_asset_paths_source(
        &self,
        principal: &PrincipalContext,
        query: &ProjectAssetPathsSourceQuery,
    ) -> Result<ProjectAssetPathsSourceView, ProjectCommandError> {
        self.authorize(principal, "project.view")?;
        if query.project != self.state.catalog.project_id {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "asset paths source belongs to another project",
            ));
        }
        if query.expected_revision != self.revision || query.expected_cursor != self.edit_cursor() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "asset paths source changed",
            ));
        }
        self.read_authority_receipt().await.map_err(|e| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, e.to_string())
        })?;
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("asset paths reference authority missing"))?;
        let mut b = refs::Budget::cold();
        let (catalog_ref, explicit_root) = match query.source {
            ProjectAssetPathsSource::Author => (runtime.catalog.clone(), true),
            ProjectAssetPathsSource::SelectedSaved => {
                (runtime.selected_resource_catalog.clone(), true)
            }
            ProjectAssetPathsSource::Published => {
                let publication: refs::PublishedCommit = refs::read_mixed(
                    &self.storage,
                    &runtime.pending,
                    &runtime.head.head.root_view.published_commit,
                    runtime.project,
                    refs::Role::PublishedCommit,
                    &mut b,
                )
                .await?;
                (publication.catalog, true)
            }
        };
        let catalog: ResourceCatalog = refs::read_mixed(
            &self.storage,
            &runtime.pending,
            &catalog_ref,
            runtime.project,
            refs::Role::Catalog,
            &mut b,
        )
        .await?;
        db::validate_catalog(&catalog).map_err(|e| refs::invalid(e.to_string()))?;
        refs::require(
            catalog.project_id == self.state.catalog.project_id
                && catalog.assets.len() <= refs::MAX_ACTIVE_AUTHORS
                && catalog.assets.iter().all(|(id, asset)| {
                    self.state
                        .catalog
                        .assets
                        .get(id)
                        .or_else(|| self.state.catalog.retired_assets.get(id))
                        .is_some_and(|known| {
                            known.id == asset.id
                                && known.kind == asset.kind
                                && known.created_at == asset.created_at
                        })
                }),
            "source path known inventory",
        )?;
        for id in catalog.assets.keys() {
            self.authorize_requirement(
                principal,
                &crate::AuthorizationRequirement::asset(&self.state.catalog, "asset.view", *id),
            )?;
        }
        let view = ProjectAssetPathsSourceView {
            project: query.project,
            revision: self.revision,
            cursor: self.edit_cursor(),
            source: query.source,
            source_token: path_token(&catalog, &mut b)?,
            catalog_token: catalog_ref.digest,
            explicit_root,
            records: records(&catalog, &mut b)?,
            coverage: ProjectAssetPathsCoverage::AssetPathsOnly,
            read_only: query.source != ProjectAssetPathsSource::Author
                || self.access_mode != ProjectAccessMode::Writable,
            author_dirty_vs_selected: !same_paths(
                &self.state.catalog,
                runtime.selected_resource_catalog_value.as_ref(),
            ),
        };
        refs::encode(&view, refs::DATA_BYTES, &mut b)?;
        self.read_authority_receipt().await.map_err(|e| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, e.to_string())
        })?;
        Ok(view)
    }
}
