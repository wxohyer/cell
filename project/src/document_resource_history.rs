//! Project-scoped, in-memory catalog history. Never replay a prior document root
//! for a path edit: content may legitimately have changed in a different stack.
use super::*;

#[derive(Default, Clone)]
pub(in super::super) struct ResourceHistory {
    pub(super) trash: Vec<TrashBatch>,
    pub(super) steps: VecDeque<Arc<ResourceStep>>,
    cursor: usize,
    bytes: usize,
}

pub(super) struct ResourceStep {
    pub label: String,
    pub edit: ResourceEdit,
}
pub(super) enum ResourceEdit {
    Paths(PathDelta),
    Transfer(Transfer),
}
pub(super) struct PathDelta {
    pub capability: &'static str,
    pub paths: BTreeMap<AssetId, [(AssetPath, String); 2]>,
    pub folders: [BTreeSet<AssetPath>; 2],
    pub changes: [Vec<ProjectChange>; 2],
}

impl ResourceStep {
    pub(super) fn inserted(
        project: ProjectId,
        id: ProjectCommandId,
        mode: TransferMode,
        roots: Vec<AssetPath>,
        mut rows: Vec<DocumentDirectoryEntry>,
        segment: &mut DocumentSegment,
    ) -> Result<Self> {
        if roots.len() != rows.len() || rows.is_empty() {
            return Err(invalid("empty creation batch"));
        }
        let targets = rows
            .iter()
            .map(|row| ProjectEntryRef::Asset { id: row.asset })
            .collect();
        rows.sort_unstable_by_key(|row| row.asset);
        let label = if rows.len() == 1 {
            roots[0].as_str().to_owned()
        } else {
            format!("{} 项资源", rows.len())
        };
        let name = match mode {
            TransferMode::Create => "新建",
            TransferMode::Import => "导入",
            TransferMode::Copy => "复制",
            _ => unreachable!(),
        };
        Ok(Self {
            label: format!("{name} {label}"),
            edit: ResourceEdit::Transfer(Transfer {
                batch: TrashBatch {
                    hidden: false,
                    id,
                    targets,
                    count: rows.len(),
                    directory: append_directory(project, rows, segment)?,
                    roots,
                    folders: Default::default(),
                    label,
                },
                mode,
                destination: None,
            }),
        })
    }

    pub(super) fn folder(forward: Vec<ProjectChange>, name: String) -> Self {
        let [ProjectChange::EntryCreated { entry }] = forward.as_slice() else {
            unreachable!()
        };
        let ProjectEntryRef::Folder { path } = &entry.key else {
            unreachable!()
        };
        Self {
            label: format!("新建目录 {name}"),
            edit: ResourceEdit::Paths(PathDelta {
                paths: BTreeMap::new(),
                capability: "project.resource.create",
                folders: [BTreeSet::new(), BTreeSet::from([path.clone()])],
                changes: [
                    vec![ProjectChange::EntryRemoved {
                        target: entry.key.clone(),
                    }],
                    forward,
                ],
            }),
        }
    }

    fn charge(&self) -> usize {
        match &self.edit {
            ResourceEdit::Transfer(t) => t.charge() + self.label.len(),
            ResourceEdit::Paths(d) => {
                let paths = d
                    .paths
                    .values()
                    .flatten()
                    .map(|(p, n)| p.as_str().len() + n.len() + 256)
                    .sum::<usize>();
                let folders = d
                    .folders
                    .iter()
                    .flatten()
                    .map(|p| p.as_str().len() + 128)
                    .sum::<usize>();
                let diffs = d
                    .changes
                    .iter()
                    .flatten()
                    .map(|c| {
                        std::mem::size_of_val(c) + serde_json::to_vec(c).map_or(4096, |v| v.len())
                    })
                    .sum::<usize>();
                self.label.len() + paths + folders + diffs + 512
            }
        }
    }
}

impl ResourceHistory {
    pub(in super::super) fn mount(trash: Vec<TrashBatch>) -> Self {
        Self {
            trash,
            ..Self::default()
        }
    }

    pub(super) fn purge(&mut self, id: ProjectCommandId) {
        // An older create, import or restore may own the same identity in
        // another batch. Never leave a redo path to permanently purged data.
        self.steps.clear();
        self.cursor = 0;
        self.bytes = 0;
        self.trash.retain(|item| item.id != id);
    }

    // Reusing a trashed identity would allow a new import to hijack references
    // and make a subsequent exact restore impossible. Only check immutable
    // directory rows; never open a payload or a document to reserve IDs.
    pub(super) async fn reserve_ids<S: AsyncStorage>(
        &self,
        reader: &Reader<'_, S>,
        rows: &[DocumentDirectoryEntry],
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<()> {
        if self.trash.is_empty() {
            return Ok(());
        }
        let ids = rows.iter().map(|row| row.asset).collect::<BTreeSet<_>>();
        let revisions = rows
            .iter()
            .filter_map(|row| row.saved_revision)
            .collect::<BTreeSet<_>>();
        for t in &self.trash {
            let old = reader
                .directory_entries(
                    DocumentDirectorySource::Author(t.directory),
                    None,
                    DIRECTORY_MAX_ASSETS + 1,
                    budget,
                )
                .await?;
            if old.len() != t.count
                || old.iter().any(|r| {
                    ids.contains(&r.asset)
                        || r.saved_revision.is_some_and(|pin| revisions.contains(&pin))
                })
            {
                return Err(invalid("资源或版本标识仍由项目回收站保留"));
            }
        }
        Ok(())
    }

    pub(in super::super) fn list_trash(&self) -> Vec<ProjectTrashItem> {
        self.trash
            .iter()
            .rev()
            .filter(|t| !t.hidden)
            .map(|t| ProjectTrashItem {
                id: t.id,
                label: t.label.clone(),
                asset_count: t.count,
            })
            .collect()
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(in super::super) fn retained(&self) -> Vec<Record> {
        self.steps
            .iter()
            .filter_map(|step| match &step.edit {
                ResourceEdit::Transfer(t) => Some(t.batch.directory),
                _ => None,
            })
            .collect()
    }

    pub(in super::super) fn describe(&self) -> ProjectResourceHistory {
        ProjectResourceHistory {
            state: ProjectHistoryState {
                can_undo: self.cursor > 0,
                can_redo: self.cursor < self.steps.len(),
                undo_len: self.cursor,
                redo_len: self.steps.len() - self.cursor,
            },
            undo: self
                .cursor
                .checked_sub(1)
                .map(|i| self.steps[i].label.clone()),
            redo: self.steps.get(self.cursor).map(|s| s.label.clone()),
        }
    }
    pub(super) fn replay(&mut self, undo: bool) -> Result<Arc<ResourceStep>> {
        let i = if undo {
            self.cursor.checked_sub(1)
        } else {
            Some(self.cursor)
        };
        let step = i
            .and_then(|i| self.steps.get(i))
            .cloned()
            .ok_or_else(|| invalid("没有可执行的资源历史"))?;
        if undo {
            self.cursor -= 1;
        } else {
            self.cursor += 1;
        }
        Ok(step)
    }
    pub(super) fn push(&mut self, step: ResourceStep) -> Result<()> {
        let charge = step.charge();
        if charge > HISTORY_BYTES {
            return Err(super::super::budget("project history size limit"));
        }
        while self.cursor < self.steps.len() {
            self.bytes -= self.steps.pop_back().unwrap().charge();
        }
        while self.steps.len() >= HISTORY_STEPS || self.bytes + charge > HISTORY_BYTES {
            self.bytes -= self.steps.pop_front().unwrap().charge();
        }
        self.steps.push_back(Arc::new(step));
        self.bytes += charge;
        self.cursor = self.steps.len();
        Ok(())
    }
}

impl<S: AsyncStorage> Session<S> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn replay_resource(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        manifest: &ProjectManifest,
        step: &ResourceStep,
        undo: bool,
        segment: &mut DocumentSegment,
        budget: &mut DocumentStorageReadBudget,
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<entry_edits::EntryEdit> {
        let delta = match &step.edit {
            ResourceEdit::Transfer(t) => {
                return self
                    .transfer_resources(
                        reader,
                        head,
                        manifest,
                        t,
                        undo,
                        segment,
                        budget,
                        requirements,
                    )
                    .await;
            }
            ResourceEdit::Paths(d) => d,
        };
        let from = usize::from(undo);
        let to = 1 - from;
        let capability = if delta.capability == "project.resource.create" && undo {
            "project.resource.delete"
        } else {
            delta.capability
        };
        let project = self.project();
        let mut require = |asset, cap| -> Result<()> {
            let req = requirement(project, asset, cap)?;
            authorize(&self.metadata.policies, &self.principal, &req)?;
            requirements.insert(req);
            Ok(())
        };
        require(None, capability)?;
        let mut folders = manifest.document_folder_paths().map_err(invalid)?;
        for path in &delta.folders[from] {
            if !folders.remove(path) {
                return Err(invalid("目录已发生变化"));
            }
        }
        for path in &delta.folders[to] {
            if !folders.insert(path.clone()) {
                return Err(invalid("目标目录已被占用"));
            }
        }
        let mut rows = reader
            .directory_entries(
                DocumentDirectorySource::Author(head.author_directory),
                None,
                DIRECTORY_MAX_ASSETS,
                budget,
            )
            .await?;
        let mut entries = EntryUpdates::new();
        let mut current = BTreeSet::new();
        for batch in rows.chunks_mut(LIST_LIMIT) {
            let bytes = reader
                .read_records(
                    &batch.iter().map(|r| r.metadata).collect::<Vec<_>>(),
                    PAGE_LIMIT,
                    budget,
                )
                .await?;
            for (row, bytes) in batch.iter_mut().zip(bytes) {
                let (mut record, raw) = decode_asset_with_manifest(project, row.asset, &bytes)?;
                if let Some(pair) = delta.paths.get(&row.asset) {
                    require(Some(row.asset), "asset.view")?;
                    require(Some(row.asset), capability)?;
                    if (record.path.clone(), record.display_name.clone()) != pair[from] {
                        return Err(invalid("资源位置已变化，不能覆盖"));
                    }
                    (record.path, record.display_name) = pair[to].clone();
                    let bytes = match raw {
                        Some(pin) => encode_raw_asset(project, record.clone(), pin)?,
                        None => encode_asset(project, &record)?,
                    };
                    row.metadata = segment.append_page(&bytes)?;
                    entries.insert(row.asset, Some((row.metadata, record.clone())));
                }
                if !current.insert(record.path.clone()) {
                    return Err(invalid("目标路径已被占用"));
                }
            }
        }
        if entries.len() != delta.paths.len() {
            return Err(invalid("资源已被移除"));
        }
        if undo && delta.capability == "project.resource.create" {
            for path in &delta.folders[from] {
                if current
                    .iter()
                    .chain(&folders)
                    .any(|p| nested(p.as_str(), path.as_str()))
                {
                    return Err(invalid("目录已包含其他项目，不能撤销创建"));
                }
            }
        }
        validate_paths(&current, &folders)?;
        let mut updated = manifest.clone();
        updated
            .set_document_folder_paths(folders)
            .map_err(invalid)?;
        Ok(entry_edits::EntryEdit {
            history: None,
            trash: None,
            flush: false,
            directory: if entries.is_empty() {
                head.author_directory
            } else {
                append_directory(project, rows, segment)?
            },
            manifest: (!delta.folders.iter().all(BTreeSet::is_empty)).then_some(updated),
            changes: delta.changes[to].clone(),
            entries,
        })
    }
}

pub(super) fn validate_paths(
    assets: &BTreeSet<AssetPath>,
    folders: &BTreeSet<AssetPath>,
) -> Result<()> {
    for path in assets.iter().chain(folders) {
        if folders.contains(path) && assets.contains(path) {
            return Err(invalid("目录与资源重名"));
        }
        let mut child = path.as_str();
        while let Some((parent, _)) = child.rsplit_once('/') {
            if assets.contains(&AssetPath::new(parent).map_err(|e| invalid(e.to_string()))?) {
                return Err(invalid("上级路径已被资源占用"));
            }
            child = parent;
        }
    }
    Ok(())
}

// If the last file providing an implicit parent disappears, an explicit
// empty child still needs a parent at the next cold mount. Materialize only
// those orphaned anchors, never every derived directory in the project.
pub(super) fn preserve_folder_parents<'a>(
    folders: &mut BTreeSet<AssetPath>,
    assets: impl Iterator<Item = &'a AssetPath>,
) -> Result<()> {
    let paths = assets.map(|a| a.as_str()).collect::<BTreeSet<_>>();
    for folder in folders.clone() {
        let mut child = folder.as_str();
        while let Some((parent, _)) = child.rsplit_once('/') {
            let p = AssetPath::new(parent).map_err(|e| invalid(e.to_string()))?;
            let prefix = format!("{parent}/");
            if folders.contains(&p)
                || paths
                    .range(prefix.as_str()..)
                    .next()
                    .is_some_and(|first| first.starts_with(&prefix))
            {
                break;
            }
            if folders.len() >= 1024 {
                return Err(super::super::budget("document directory metadata limit"));
            }
            folders.insert(p);
            child = parent;
        }
    }
    Ok(())
}
