//! Project trash. The immutable, ordinary directory below each batch owns the
//! original descriptor, root, index and all content/auxiliary roles. Neither
//! the history nor the recycle bin stores a second copy of large payloads.
use super::*;
use crate::transaction;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct TrashBatch {
    // Derived from this mount's immutable policy; never trust a persisted flag.
    #[serde(skip)]
    pub hidden: bool,
    pub id: ProjectCommandId,
    pub directory: Record,
    pub roots: Vec<AssetPath>,
    pub targets: Vec<ProjectEntryRef>,
    pub folders: BTreeSet<AssetPath>,
    pub label: String,
    pub count: usize,
}

pub(in super::super) fn validate_trash(items: &[TrashBatch]) -> Result<()> {
    if items.len() > 100 {
        return Err(super::super::budget("回收站已满，请先清理或恢复资源"));
    }
    let mut ids = BTreeSet::new();
    for item in items {
        if !ids.insert(item.id)
            || item.roots.len() != item.targets.len()
            || item.targets.len() > 256
            || item.count > DIRECTORY_MAX_ASSETS
            || item.folders.len() > 1024
            || item.label.is_empty()
        {
            return Err(damaged("invalid resource trash batch"));
        }
        transaction::validate_target_batch(&item.targets)?;
        for (root, target) in item.roots.iter().zip(&item.targets) {
            match target {
                ProjectEntryRef::Asset { .. } => {}
                ProjectEntryRef::Folder { path } if path == root => {}
                _ => return Err(damaged("invalid trash root")),
            }
        }
        item.directory
            .validate(PAGE_LIMIT + crate::document_storage::segment::MAX_FRAME_OVERHEAD as u32)
            .map_err(|e| damaged(e.to_string()))?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TransferMode {
    Delete,
    Restore,
    Create,
    Import,
    Copy,
}
pub(super) struct Transfer {
    pub batch: TrashBatch,
    pub mode: TransferMode,
    pub destination: Option<ProjectEntryRef>,
}
impl Transfer {
    pub(super) fn charge(&self) -> usize {
        serde_json::to_vec(&self.batch).map_or(PAGE_LIMIT as usize, |v| v.len()) * 3 + 1024
    }
}

fn conflict_path(path: &AssetPath) -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::PathConflict,
        format!("{} 已被占用，请选择其他恢复目录", path.as_str()),
    )
}
fn in_root(path: &AssetPath, root: &AssetPath) -> bool {
    path == root || nested(path.as_str(), root.as_str())
}
fn rebound(path: &AssetPath, source: &AssetPath, destination: &AssetPath) -> Result<AssetPath> {
    if path == source {
        return Ok(destination.clone());
    }
    if !nested(path.as_str(), source.as_str()) {
        return Err(damaged("trash path outside batch"));
    }
    AssetPath::new(format!(
        "{}{}",
        destination.as_str(),
        &path.as_str()[source.as_str().len()..]
    ))
    .map_err(|e| invalid(e.to_string()))
}

impl<S: AsyncStorage> Session<S> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn prepare_trash_command(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        manifest: &ProjectManifest,
        command: &ProjectCommand,
        history: &mut ResourceHistory,
        segment: &mut DocumentSegment,
        budget: &mut DocumentStorageReadBudget,
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<entry_edits::EntryEdit> {
        let (id, destination) = match command {
            ProjectCommand::RestoreResourceBatch { batch, destination } => {
                (*batch, destination.clone())
            }
            ProjectCommand::PurgeResourceBatch { batch } => (*batch, None),
            ProjectCommand::RestoreEntries { targets } => {
                transaction::validate_target_batch(targets)?;
                let mut matches = history.trash.iter().filter(|b| {
                    !b.hidden
                        && b.targets.len() == targets.len()
                        && b.targets.iter().all(|t| targets.contains(t))
                });
                let id = matches
                    .next()
                    .ok_or_else(|| invalid("请选择完整的回收站批次"))?
                    .id;
                if matches.next().is_some() {
                    return Err(invalid("存在同名批次，请通过批次身份还原"));
                }
                (id, None)
            }
            _ => unreachable!(),
        };
        let batch = history
            .trash
            .iter()
            // Fail as if absent even for a known batch ID. A path-conflict
            // diagnostic must not reveal hidden names before per-row checks.
            .find(|b| !b.hidden && b.id == id)
            .cloned()
            .ok_or_else(|| invalid("回收站批次已失效"))?;
        if matches!(command, ProjectCommand::PurgeResourceBatch { .. }) {
            let archived = reader
                .directory_entries(
                    DocumentDirectorySource::Author(batch.directory),
                    None,
                    DIRECTORY_MAX_ASSETS + 1,
                    budget,
                )
                .await?;
            if archived.len() != batch.count {
                return Err(damaged("trash row count"));
            }
            for row in archived {
                for cap in ["asset.view", "project.resource.delete"] {
                    let req = requirement(self.project(), Some(row.asset), cap)?;
                    authorize(&self.metadata.policies, &self.principal, &req)?;
                    requirements.insert(req);
                }
            }
            history.purge(id);
            return Ok(entry_edits::EntryEdit {
                history: None,
                trash: None,
                flush: true,
                directory: head.author_directory,
                changes: vec![ProjectChange::ResourceTrashPurged { batch: id }],
                entries: EntryUpdates::new(),
                manifest: None,
            });
        }
        let transfer = Transfer {
            batch,
            destination,
            mode: TransferMode::Restore,
        };
        let mut edit = self
            .transfer_resources(
                reader,
                head,
                manifest,
                &transfer,
                false,
                segment,
                budget,
                requirements,
            )
            .await?;
        edit.history = Some(ResourceStep {
            label: format!("恢复 {}", transfer.batch.label),
            edit: ResourceEdit::Transfer(transfer),
        });
        Ok(edit)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn transfer_resources(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        manifest: &ProjectManifest,
        t: &Transfer,
        undo: bool,
        segment: &mut DocumentSegment,
        budget: &mut DocumentStorageReadBudget,
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<entry_edits::EntryEdit> {
        let project = self.project();
        let add = (t.mode == TransferMode::Delete) == undo;
        let cap = match (add, t.mode) {
            (true, TransferMode::Import | TransferMode::Copy) => "project.resource.import",
            (true, TransferMode::Create) => "project.resource.create",
            (true, _) => "project.resource.restore",
            (false, _) => "project.resource.delete",
        };
        let mut require = |id, cap| -> Result<()> {
            let req = requirement(project, id, cap)?;
            authorize(&self.metadata.policies, &self.principal, &req)?;
            requirements.insert(req);
            Ok(())
        };
        require(None, cap)?;
        if add && t.mode == TransferMode::Copy {
            require(None, "project.resource.create")?;
            require(None, "project.resource.duplicate")?;
        }
        let batch = &t.batch;
        let archived = reader
            .directory_entries(
                DocumentDirectorySource::Author(batch.directory),
                None,
                DIRECTORY_MAX_ASSETS + 1,
                budget,
            )
            .await?;
        if archived.len() != batch.count {
            return Err(damaged("trash batch row count mismatch"));
        }
        let mut rows = reader
            .directory_entries(
                DocumentDirectorySource::Author(head.author_directory),
                None,
                DIRECTORY_MAX_ASSETS + 1,
                budget,
            )
            .await?;
        if rows.len() > DIRECTORY_MAX_ASSETS
            || (add && rows.len() + batch.count > DIRECTORY_MAX_ASSETS)
        {
            return Err(super::super::budget("directory asset count"));
        }
        let mut active = BTreeMap::new();
        let mut current = BTreeSet::new();
        for chunk in rows.chunks(LIST_LIMIT) {
            let refs = chunk.iter().map(|row| row.metadata).collect::<Vec<_>>();
            for (row, bytes) in chunk
                .iter()
                .zip(reader.read_records(&refs, PAGE_LIMIT, budget).await?)
            {
                let record = decode_asset(project, row.asset, &bytes)?;
                current.insert(record.path.clone());
                active.insert(row.asset, (*row, record));
            }
        }
        let old_folders = manifest.document_folder_paths().map_err(invalid)?;
        let mut folders = old_folders.clone();
        let exists = |dir: &AssetPath| {
            folders.contains(dir)
                || current
                    .iter()
                    .chain(&folders)
                    .any(|p| nested(p.as_str(), dir.as_str()))
        };
        let mut roots = Vec::new();
        for source in &batch.roots {
            let path = match &t.destination {
                None => source.clone(),
                Some(destination) => {
                    let parent = match destination {
                        ProjectEntryRef::Project { id } if *id == project => None,
                        ProjectEntryRef::Folder { path } if exists(path) => Some(path.as_str()),
                        _ => return Err(invalid("请选择现有的项目目录")),
                    };
                    transaction::join_optional(parent, source.as_str().rsplit('/').next().unwrap())?
                }
            };
            if add && (exists(&path) || current.contains(&path) || roots.contains(&path)) {
                return Err(conflict_path(&path));
            }
            roots.push(path);
        }
        let locate = |path: &AssetPath| -> Result<AssetPath> {
            let idx = batch
                .roots
                .iter()
                .position(|p| in_root(path, p))
                .ok_or_else(|| damaged("trash row outside selected roots"))?;
            rebound(path, &batch.roots[idx], &roots[idx])
        };
        let mut changes = Vec::new();
        let mut entries = EntryUpdates::new();
        for old in &batch.folders {
            let path = locate(old)?;
            if add {
                if !folders.insert(path.clone()) {
                    return Err(conflict_path(&path));
                }
                changes.push(ProjectChange::EntryCreated {
                    entry: Box::new(transaction::folder_snapshot(project, path)),
                });
            } else if !folders.remove(&path) {
                return Err(invalid("待移除的目录已发生变化"));
            }
        }
        let mut refs = Vec::new();
        let mut payloads = RecoveryBudget::new();
        for mut row in archived {
            let id = row.asset;
            require(Some(id), "asset.view")?;
            require(Some(id), cap)?;
            let bytes = reader.read_record(row.metadata, PAGE_LIMIT, budget).await?;
            let (mut record, raw) = decode_asset_with_manifest(project, id, &bytes)?;
            let path = locate(&record.path)?;
            if add {
                if active.contains_key(&id) || !current.insert(path.clone()) {
                    return Err(conflict_path(&path));
                }
                let row_refs = self
                    .validate_archived_row(reader, row, &record, raw, &mut payloads)
                    .await?;
                if refs.len() + row_refs.len() > resources::MAX_REFERENCE_COUNT {
                    return Err(super::super::budget("trash reference count"));
                }
                refs.extend(row_refs);
                if record.path != path {
                    record.path = path;
                    let bytes = match raw {
                        Some(revision) => encode_raw_asset(project, record.clone(), revision)?,
                        None => encode_asset(project, &record)?,
                    };
                    row.metadata = segment.append_page(&bytes)?;
                }
                changes.push(ProjectChange::EntryCreated {
                    entry: Box::new(transaction::asset_snapshot(project, &record)),
                });
                entries.insert(id, Some((row.metadata, record.clone())));
                active.insert(id, (row, record));
                rows.push(row);
            } else {
                let (live, value) = active.get(&id).ok_or_else(|| invalid("资源已移除"))?;
                if live.author_revision != row.author_revision
                    || live.saved_revision != row.saved_revision
                    || value.path != path
                    || value.kind != record.kind
                    || value.display_name != record.display_name
                {
                    return Err(invalid(format!(
                        "{} 已编辑或已变化，不能覆盖后续修改",
                        value.path.as_str()
                    )));
                }
                entries.insert(id, None);
            }
        }
        if add {
            for reference in refs {
                require(Some(reference.asset), "asset.view")?;
                let Some((row, record)) = active.get(&reference.asset) else {
                    return Err(invalid(format!(
                        "缺少依赖 {}，请先恢复对应批次",
                        reference.asset
                    )));
                };
                if reference
                    .expected_kind
                    .as_ref()
                    .is_some_and(|kind| kind != &record.kind)
                    || reference
                        .pinned_revision
                        .is_some_and(|pin| Some(pin) != row.saved_revision)
                {
                    return Err(invalid(format!(
                        "依赖 {} 类型或版本已改变，无法精确恢复",
                        record.path.as_str()
                    )));
                }
            }
            validate_paths(&current, &folders)?;
            rows.sort_by_key(|row| row.asset);
        } else {
            let ids: BTreeSet<_> = entries.keys().copied().collect();
            if manifest.entrypoints.values().any(|id| ids.contains(id)) {
                return Err(invalid("不能移除项目入口"));
            }
            if !ids.is_empty() {
                self.verify_resource_removal(reader, head, &ids, budget)
                    .await?;
            }
            rows.retain(|row| !ids.contains(&row.asset));
            for (target, path) in batch.targets.iter().zip(&roots) {
                let target = match target {
                    ProjectEntryRef::Asset { id } => ProjectEntryRef::Asset { id: *id },
                    ProjectEntryRef::Folder { .. } => {
                        if folders.iter().any(|p| in_root(p, path))
                            || rows.iter().any(|r| in_root(&active[&r.asset].1.path, path))
                        {
                            return Err(invalid("目录中已有其他资源，不能撤销"));
                        }
                        ProjectEntryRef::Folder { path: path.clone() }
                    }
                    _ => return Err(invalid("项目根不能移除")),
                };
                changes.push(ProjectChange::EntryRemoved { target });
            }
        }
        if !folders.is_empty() {
            preserve_folder_parents(
                &mut folders,
                rows.iter().map(|row| &active[&row.asset].1.path),
            )?;
        }
        let changed_folders = old_folders != folders;
        let mut updated = manifest.clone();
        updated
            .set_document_folder_paths(folders)
            .map_err(invalid)?;
        Ok(entry_edits::EntryEdit {
            history: None,
            // Undoing creation is not a user deletion. Its immutable rows
            // belong to the in-session redo stack, never to persisted trash.
            trash: matches!(t.mode, TransferMode::Delete | TransferMode::Restore)
                .then(|| (batch.clone(), !add)),
            flush: add,
            directory: if entries.is_empty() {
                head.author_directory
            } else {
                append_directory(project, rows, segment)?
            },
            manifest: changed_folders.then_some(updated),
            entries,
            changes,
        })
    }

    pub(super) async fn validate_archived_row(
        &self,
        reader: &Reader<'_, S>,
        row: DocumentDirectoryEntry,
        asset: &AssetRecord,
        raw: Option<db::AssetRevisionId>,
        payloads: &mut RecoveryBudget,
    ) -> Result<Vec<crate::ProjectDomainAssetReference>> {
        let adapter = self.domains.iter().find(|a| a.supports(&asset.kind));
        if let Some(pin) = raw {
            if row.saved_revision != Some(pin) {
                return Err(damaged("archived asset revision"));
            }
            let groups = self
                .resource_locations(reader, row, &mut payloads.reads)
                .await?;
            let manifest = self
                .read_raw_manifest(reader, &groups, &mut payloads.reads)
                .await?;
            let bytes = manifest
                .iter()
                .try_fold(0u64, |total, b| total.checked_add(b.len))
                .ok_or_else(|| damaged("recovery payload length"))?;
            payloads.charge(bytes)?;
            let mut chunks = groups.iter().skip(1);
            let mut refs = Vec::new();
            for (i, blob) in manifest.iter().enumerate() {
                let handles = if blob.len == 0 {
                    &[][..]
                } else {
                    &chunks
                        .next()
                        .ok_or_else(|| damaged("missing archived payload"))?
                        .chunks[..]
                };
                if i == 0
                    && let Some(adapter) = adapter
                {
                    let bytes = resources::collect_payload(
                        reader,
                        handles,
                        Some(blob),
                        PROJECT_DOCUMENT_RESOURCE_MAX_BYTES as u64,
                        &mut payloads.reads,
                    )
                    .await?;
                    adapter.validate_resolved_import_manifest(
                        &asset.kind,
                        &bytes,
                        &manifest[1..],
                    )?;
                    refs = adapter.referenced_assets(&bytes)?;
                } else {
                    // Verify opaque bytes and private roles in bounded windows,
                    // rather than holding another complete image of a large model.
                    use sha2::{Digest, Sha256};
                    let mut hash = Sha256::new();
                    let mut left = blob.len;
                    for window in handles.chunks(16) {
                        for page in reader
                            .read_records(window, PAGE_LIMIT, &mut payloads.reads)
                            .await?
                        {
                            left = left
                                .checked_sub(page.len() as u64)
                                .ok_or_else(|| damaged("recovery role overflow"))?;
                            hash.update(page);
                        }
                    }
                    if left != 0 || BlobId::from_bytes(hash.finalize().into()) != blob.blob {
                        return Err(damaged("recovery role length or hash changed"));
                    }
                }
            }
            return Ok(refs);
        }
        let root = reader.read_document_root(row, &mut payloads.reads).await?;
        let (_, pages) = read_groups(
            reader,
            self.project(),
            row.asset,
            root.first_page,
            &mut payloads.reads,
        )
        .await?;
        payloads.charge(
            pages
                .groups
                .iter()
                .flat_map(|g| g.chunks.iter())
                .map(|p| p.len() as u64)
                .sum(),
        )?;
        let Some(adapter) = adapter else {
            return Ok(Vec::new());
        };
        let mut domain_budget = crate::reference_format::Budget::cold();
        crate::domain_preparation::prepare_environment(adapter.as_ref(), &mut domain_budget)?;
        if adapter.supports_document_pages_for_kind(&asset.kind) {
            Ok(adapter
                .open_document_pages(row.asset, &asset.kind, &pages)?
                .referenced_assets()
                .to_vec())
        } else {
            let bytes = pages
                .groups
                .iter()
                .flat_map(|g| g.chunks.iter())
                .flatten()
                .copied()
                .collect::<Vec<_>>();
            adapter.referenced_assets(&bytes)
        }
    }
}

// One transaction-wide budget, shared by every row and role. Logical bytes
// are charged independently of the compressed physical pages on disk.
pub(super) struct RecoveryBudget {
    reads: DocumentStorageReadBudget,
    left: u64,
}
impl RecoveryBudget {
    pub(super) fn new() -> Self {
        Self {
            reads: Self::reads(),
            left: PROJECT_DOCUMENT_IMPORT_MAX_BYTES as u64,
        }
    }
    pub(super) fn reads() -> DocumentStorageReadBudget {
        DocumentStorageReadBudget::new(
            PROJECT_DOCUMENT_IMPORT_MAX_BYTES as u64 + PROJECT_DIRECTORY_BYTES,
            PROJECT_DIRECTORY_RANGES
                + (PROJECT_DOCUMENT_IMPORT_MAX_ASSETS * PROJECT_DOCUMENT_MAX_GROUPS) as u32,
        )
    }
    fn charge(&mut self, bytes: u64) -> Result<()> {
        if bytes > PROJECT_DOCUMENT_RESOURCE_MAX_BYTES as u64 || bytes > self.left {
            return Err(super::super::budget(
                "资源超过单次可恢复上限，请分批处理（每批不超过 128 MiB）",
            ));
        }
        self.left -= bytes;
        Ok(())
    }
}
#[test]
fn recovery_budget_accepts_a_full_import_but_not_an_unbounded_folder() {
    let mut budget = RecoveryBudget::new();
    budget.charge(48 << 20).unwrap();
    budget.charge(48 << 20).unwrap();
    budget.charge(32 << 20).unwrap();
    assert!(budget.charge(1).is_err());
    assert!(RecoveryBudget::new().charge((48 << 20) + 1).is_err());
}
