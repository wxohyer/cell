//! Catalog-only edits. Reuse the resource transaction reducers for target,
//! collision and subtree semantics; never rebuild a domain body to change a path.
use super::*;
use crate::{ProjectResourceState, transaction};

pub(super) struct EntryEdit {
    pub history: Option<ResourceStep>,
    pub trash: Option<(TrashBatch, bool)>,
    pub flush: bool,
    pub directory: Record,
    pub changes: Vec<ProjectChange>,
    pub entries: EntryUpdates,
    pub manifest: Option<ProjectManifest>,
}

impl<S: AsyncStorage> Session<S> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn prepare_entry_edit(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        manifest: &ProjectManifest,
        command: &ProjectCommand,
        command_id: ProjectCommandId,
        segment: &mut DocumentSegment,
        budget: &mut DocumentStorageReadBudget,
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<EntryEdit> {
        let project = self.project();
        let (capability, deleting) = match command {
            ProjectCommand::RenameEntry { .. } => ("project.resource.rename", false),
            ProjectCommand::MoveEntries { targets, .. } | ProjectCommand::DeleteEntries { targets } => {
                if targets.len() > 256 {
                    return Err(super::super::budget("too many resource targets"));
                }
                if matches!(command, ProjectCommand::DeleteEntries { .. }) {
                    ("project.resource.delete", true)
                } else {
                    ("project.resource.move", false)
                }
            }
            _ => return Err(invalid("unsupported directory edit")),
        };
        let mut rows = reader.directory_entries(
            DocumentDirectorySource::Author(head.author_directory), None, DIRECTORY_MAX_ASSETS + 1, budget,
        ).await?;
        if rows.len() > DIRECTORY_MAX_ASSETS { return Err(super::super::budget("document directory asset limit")); }
        let explicit = manifest.document_folder_paths().map_err(invalid)?;
        let mut catalog = db::ResourceCatalog::new(project, &manifest.name);
        let mut folders = explicit.clone();
        let mut markers = BTreeMap::new();
        // Only path ancestors participate in this projection, not legacy
        // standard folders. Bound the expansion independently of record count.
        let mut remaining = PROJECT_DIRECTORY_BYTES as usize;
        let mut add_parents = |path: &AssetPath| -> Result<()> {
            let mut path = path.as_str();
            while let Some((parent, _)) = path.rsplit_once('/') {
                let folder = AssetPath::new(parent).map_err(|e| invalid(e.to_string()))?;
                if !folders.insert(folder) { break; }
                remaining = remaining.checked_sub(parent.len() + 64).ok_or_else(|| super::super::budget("directory ancestors"))?;
                path = parent;
            }
            Ok(())
        };
        // Explicit rows are not necessarily prefix-complete.
        for folder in &explicit { add_parents(folder)?; }
        for batch in rows.chunks(LIST_LIMIT) {
            let records: Vec<_> = batch.iter().map(|row| row.metadata).collect();
            let bytes = reader.read_records(&records, PAGE_LIMIT, budget).await?;
            for (row, bytes) in batch.iter().zip(bytes) {
                let (record, marker) = decode_asset_with_manifest(project, row.asset, &bytes)?;
                if let Some(raw) = marker {
                    if row.saved_revision != Some(raw) { return Err(damaged("raw asset metadata revision")); }
                    markers.insert(row.asset, raw);
                }
                add_parents(&record.path)?;
                catalog.assets.insert(row.asset, record);
            }
        }
        let state = ProjectResourceState {
            catalog, folders, entrypoints: manifest.entrypoints.clone(),
            tombstones: Vec::new(), working_copies: BTreeMap::new(),
        };
        if let ProjectCommand::MoveEntries { targets, destination } = command {
            let folders = targets.iter().filter_map(|target| match target {
                ProjectEntryRef::Folder { path } => Some(path.as_str()),
                _ => None,
            }).collect::<Vec<_>>();
            let in_moving_folder = |path: &str| folders.iter().any(|root| {
                path == *root || path.strip_prefix(*root).is_some_and(|suffix| suffix.starts_with('/'))
            });
            if matches!(destination, ProjectEntryRef::Folder { path } if in_moving_folder(path.as_str())) {
                return Err(invalid("folder cannot be moved into itself"));
            }
            if targets.iter().any(|target| match target {
                ProjectEntryRef::Asset { id } => state.catalog.assets.get(id)
                    .is_some_and(|asset| in_moving_folder(asset.path.as_str())),
                _ => false,
            }) {
                return Err(invalid("不能同时移动目录和该目录内的资源，请只选目录"));
            }
        }
        let mut candidate = if deleting {
            transaction::prepare_resource_lifecycle_candidate(&state, command)?
        } else {
            transaction::prepare_resource_path_candidate(&state, command)?
        };
        let mut entries = EntryUpdates::new();
        for &id in &candidate.affected {
            for cap in ["asset.view", capability] {
                let required = requirement(project, Some(id), cap)?;
                authorize(&self.metadata.policies, &self.principal, &required)?;
                requirements.insert(required);
            }
        }
        if deleting && !candidate.affected.is_empty() {
            if manifest.entrypoints.values().any(|id| candidate.affected.contains(id)) {
                return Err(invalid("不能删除项目入口，请先修改项目设置中的入口"));
            }
            self.verify_resource_removal(reader, head, &candidate.affected, budget).await?;
        }
        let archive = if let ProjectCommand::DeleteEntries { targets } = command {
            let removed: Vec<_> = rows
                .iter()
                .filter(|row| candidate.affected.contains(&row.asset))
                .copied()
                .collect();
            let mut payloads = RecoveryBudget::new();
            let mut refs = Vec::new();
            for row in &removed {
                let saved = reader
                    .lookup(
                        DocumentDirectorySource::Saved(head.saved_directory),
                        row.asset,
                        budget,
                    )
                    .await?;
                if saved.is_some_and(|s| s.root != row.root)
                    || (saved.is_none() && row.author_revision > 1)
                {
                    return Err(invalid(format!(
                        "{} 有未保存编辑，请先保存",
                        state.catalog.assets[&row.asset].path.as_str()
                    )));
                }
                // Check recoverability, exact retained pins and all roles *before*
                // accepting a deletion. A rejected batch has no effect on Author.
                let record = &state.catalog.assets[&row.asset];
                let deps = self
                    .validate_archived_row(
                        reader,
                        *row,
                        record,
                        markers.get(&row.asset).copied(),
                        &mut payloads,
                    )
                    .await?;
                if refs.len() + deps.len() > resources::MAX_REFERENCE_COUNT {
                    return Err(super::super::budget("trash reference count"));
                }
                refs.extend(deps);
            }
            for r in refs {
                let required = requirement(project, Some(r.asset), "asset.view")?;
                authorize(&self.metadata.policies, &self.principal, &required)?;
                requirements.insert(required);
                let dep = state
                    .catalog
                    .assets
                    .get(&r.asset)
                    .ok_or_else(|| invalid("缺少依赖，无法保证完整恢复"))?;
                let pin = rows
                    .binary_search_by_key(&r.asset, |row| row.asset)
                    .ok()
                    .and_then(|i| rows[i].saved_revision);
                if r.expected_kind
                    .as_ref()
                    .is_some_and(|kind| kind != &dep.kind)
                    || r.pinned_revision.is_some_and(|p| Some(p) != pin)
                {
                    return Err(invalid("依赖版本已变化，请先保存并修复引用"));
                }
            }
            let roots = targets
                .iter()
                .map(|target| match target {
                    ProjectEntryRef::Asset { id } => Ok(state.catalog.assets[id].path.clone()),
                    ProjectEntryRef::Folder { path } => Ok(path.clone()),
                    _ => Err(invalid("不能删除项目根目录")),
                })
                .collect::<Result<Vec<_>>>()?;
            let label = if roots.len() == 1 {
                roots[0].as_str().to_owned()
            } else {
                format!("{} 等 {} 项", roots[0].as_str(), roots.len())
            };
            let batch = TrashBatch {
                hidden: false,
                id: command_id,
                label,
                roots,
                folders: explicit
                    .difference(&candidate.state.folders)
                    .cloned()
                    .collect(),
                count: removed.len(),
                directory: append_directory(project, removed, segment)?,
                targets: targets.clone(),
            };
            Some(batch)
        } else {
            None
        };
        let mut directory = head.author_directory;
        for row in &mut rows {
            if !candidate.affected.contains(&row.asset) { continue; }
            let Some(record) = candidate.state.catalog.assets.remove(&row.asset) else {
                entries.insert(row.asset, None);
                continue;
            };
            if record == state.catalog.assets[&row.asset] { continue; }
            let bytes = match markers.get(&row.asset) {
                Some(&raw) => encode_raw_asset(project, record.clone(), raw)?,
                None => encode_asset(project, &record)?,
            };
            let before = *row;
            row.metadata = segment.append_page(&bytes)?;
            entries.insert(row.asset, Some((row.metadata, record)));
            if candidate.affected.len() == 1 {
                directory = reader.replace_author_entry(head.author_directory, before, *row, segment, budget).await?;
            }
        }
        if !entries.is_empty() && (deleting || candidate.affected.len() > 1) {
            rows.retain(|r| !matches!(entries.get(&r.asset), Some(None)));
            directory = append_directory(project, rows, segment)?;
        }
        // Do not make implicit folders permanent by writing all derived parents.
        let mut folders = explicit.clone();
        match command {
            ProjectCommand::RenameEntry { target: ProjectEntryRef::Folder { path }, name } => {
                let parent = path.as_str().rsplit_once('/').map(|(p, _)| p);
                let destination = transaction::join_optional(parent, name)?;
                folders = folders.into_iter().map(|old| {
                    match old.as_str().strip_prefix(path.as_str()) {
                        Some(suffix) if suffix.is_empty() || suffix.starts_with('/') =>
                            AssetPath::new(format!("{}{suffix}", destination.as_str())).map_err(|e| invalid(e.to_string())),
                        _ => Ok(old),
                    }
                }).collect::<Result<_>>()?;
            }
            ProjectCommand::MoveEntries { .. } => {
                // Folder keys are paths. Rewrite the original explicit paths using the
                // accepted root moves (not inferred ancestors or loaded UI rows).
                let prefix_moves = candidate.forward.iter().filter_map(|change| {
                    match change {
                        ProjectChange::EntryMoved {
                            target: ProjectEntryRef::Folder { path },
                            after_parent: Some(parent),
                            ..
                        } => Some((path, parent)),
                        _ => None,
                    }
                }).map(|(path, parent)| {
                    let parent = transaction::destination_folder(&state, parent)?;
                    let leaf = path.as_str().rsplit('/').next().expect("non-empty path");
                    let moved = transaction::join_optional(parent.as_deref(), leaf)?;
                    Ok((path, moved))
                }).collect::<Result<Vec<_>>>()?;
                folders = folders.into_iter().map(|old| {
                    if let Some((after, suffix)) = prefix_moves.iter().find_map(|(before, after)| {
                        old.as_str().strip_prefix(before.as_str())
                            .filter(|suffix| suffix.is_empty() || suffix.starts_with('/'))
                            .map(|suffix| (after, suffix))
                    }) {
                        AssetPath::new(format!("{}{suffix}", after.as_str()))
                            .map_err(|e| invalid(e.to_string()))
                    } else {
                        Ok(old)
                    }
                }).collect::<Result<_>>()?;
                candidate.forward.retain(|change| match change {
                    ProjectChange::EntryMoved { target: ProjectEntryRef::Asset { id }, .. } => {
                        entries.contains_key(id)
                    }
                    _ => true,
                });
            }
            ProjectCommand::DeleteEntries { .. } => folders.retain(|p| candidate.state.folders.contains(p)),
            _ => {}
        }
        if !folders.is_empty() {
            preserve_folder_parents(
                &mut folders,
                state
                    .catalog
                    .assets
                    .iter()
                    .filter_map(|(id, record)| match entries.get(id) {
                        None => Some(&record.path),
                        Some(Some((_, changed))) => Some(&changed.path),
                        Some(None) => None,
                    }),
            )?;
        }
        let history = if let Some(batch) = &archive {
            Some(ResourceStep {
                label: format!("删除 {}", batch.label),
                edit: ResourceEdit::Transfer(Transfer {
                    batch: batch.clone(),
                    destination: None,
                    mode: TransferMode::Delete,
                }),
            })
        } else if !deleting && (!entries.is_empty() || folders != explicit) {
            let mut paths = BTreeMap::new();
            for (&id, update) in &entries {
                let Some((_, new)) = update else {
                    return Err(invalid("missing changed path"));
                };
                let old = &state.catalog.assets[&id];
                paths.insert(
                    id,
                    [
                        (old.path.clone(), old.display_name.clone()),
                        (new.path.clone(), new.display_name.clone()),
                    ],
                );
            }
            let reverse = candidate.reverse.into_iter().filter(|change| {
                !matches!(change, ProjectChange::EntryMoved {target:ProjectEntryRef::Asset{id},..} if !entries.contains_key(id))
            }).collect();
            let label = match command {
                ProjectCommand::RenameEntry { name, .. } => format!("重命名为 {name}"),
                ProjectCommand::MoveEntries { destination, .. } => {
                    let target = match destination {
                        ProjectEntryRef::Folder { path } => path.as_str(),
                        _ => "/",
                    };
                    let name = match candidate.forward.as_slice() {
                        [
                            ProjectChange::EntryMoved {
                                target: ProjectEntryRef::Asset { id },
                                ..
                            },
                        ] => state.catalog.assets[id].display_name.clone(),
                        [
                            ProjectChange::EntryMoved {
                                target: ProjectEntryRef::Folder { path },
                                ..
                            },
                        ] => path.as_str().to_owned(),
                        changes => format!("{} 项", changes.len()),
                    };
                    format!("移动 {name} 到 {target}")
                }
                _ => unreachable!(),
            };
            Some(ResourceStep {
                label,
                edit: ResourceEdit::Paths(PathDelta {
                    capability,
                    paths,
                    folders: [
                        explicit.difference(&folders).cloned().collect(),
                        folders.difference(&explicit).cloned().collect(),
                    ],
                    changes: [reverse, candidate.forward.clone()],
                }),
            })
        } else {
            None
        };
        let manifest = if folders != explicit {
            let mut updated = manifest.clone();
            updated.set_document_folder_paths(folders).map_err(invalid)?;
            Some(updated)
        } else {
            None
        };
        if manifest.is_none() && entries.is_empty() {
            candidate.forward.clear();
        }
        Ok(EntryEdit {
            history,
            trash: archive.map(|b| (b, true)),
            flush: false,
            directory,
            entries,
            manifest,
            changes: candidate.forward,
        })
    }
}
