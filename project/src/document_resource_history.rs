//! Project-scoped, in-memory catalog history. Never replay a prior document root
//! for a path edit: content may legitimately have changed in a different stack.
use super::*;

#[derive(Default, Clone)]
pub(in super::super) struct ResourceHistory {
    steps: VecDeque<Arc<ResourceStep>>,
    cursor: usize,
    bytes: usize,
}

pub(super) struct ResourceStep {
    pub label: String,
    pub edit: ResourceEdit,
}
pub(super) enum ResourceEdit {
    Paths(PathDelta),
}
pub(super) struct PathDelta {
    pub capability: &'static str,
    pub paths: BTreeMap<AssetId, [(AssetPath, String); 2]>,
    pub folders: [BTreeSet<AssetPath>; 2],
    pub changes: [Vec<ProjectChange>; 2],
}

impl ResourceStep {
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
        validate_paths(&current, &folders)?;
        let mut updated = manifest.clone();
        updated
            .set_document_folder_paths(folders)
            .map_err(invalid)?;
        Ok(entry_edits::EntryEdit {
            history: None,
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
