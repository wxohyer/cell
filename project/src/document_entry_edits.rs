//! Catalog-only edits. Reuse the resource transaction reducers for target,
//! collision and subtree semantics; never rebuild a domain body to change a path.
use super::*;
use crate::{ProjectResourceState, transaction};

pub(super) struct EntryEdit {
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
        segment: &mut DocumentSegment,
        budget: &mut DocumentStorageReadBudget,
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<EntryEdit> {
        let project = self.project();
        let deleting = matches!(command, ProjectCommand::DeleteEntries { .. });
        if let ProjectCommand::DeleteEntries { targets } = command && targets.len() > 256 {
            return Err(super::super::budget("too many resource targets"));
        }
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
        let mut candidate = if deleting {
            transaction::prepare_resource_lifecycle_candidate(&state, command)?
        } else {
            transaction::prepare_resource_path_candidate(&state, command)?
        };
        let mut entries = EntryUpdates::new();
        let capability = if deleting { "project.resource.delete" } else { "project.resource.rename" };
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
            ProjectCommand::DeleteEntries { .. } => folders.retain(|p| candidate.state.folders.contains(p)),
            _ => {}
        }
        let manifest = if folders != explicit {
            let mut updated = manifest.clone();
            updated.set_document_folder_paths(folders).map_err(invalid)?;
            Some(updated)
        } else { None };
        if manifest.is_none() && entries.is_empty() { candidate.forward.clear(); }
        Ok(EntryEdit { directory, entries, manifest, changes: candidate.forward })
    }
}
