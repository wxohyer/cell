//! Prepare one resolved resource transaction over the current author and Saved selections.
use super::resources::{
    CONTENT, MAX_AUXILIARY_ROLES, MAX_REFERENCE_COUNT, RAW_ROLE, encode_manifest, raw_key,
    valid_role,
};
use super::*;
use db::BlobReference;

impl ProjectDocumentResourceImport {
    /// Prepare raw image data for the same v3 resource transaction used by other assets.
    /// This does not grant authorization and never transforms the source bytes.
    pub fn raw_image(
        file: crate::ProjectImportFile,
        destination: &crate::ProjectEntryRef,
        asset: db::AssetId,
        revision: db::AssetRevisionId,
    ) -> Result<Self> {
        if !matches!(
            crate::transaction::imported_kind(&file.name),
            AssetKind::Image
        ) {
            return Err(unsupported(
                "raw image import requires a supported image extension",
            ));
        }
        Self::raw_preview_source(file, destination, asset, revision)
    }

    /// Resolve a preview source through the same extension registry as ImportFiles.
    /// Image, audio and Gaussian payloads can be published without a domain conversion.
    pub fn raw_preview_source(
        file: crate::ProjectImportFile,
        destination: &crate::ProjectEntryRef,
        asset: db::AssetId,
        revision: db::AssetRevisionId,
    ) -> Result<Self> {
        crate::transaction::validate_name(&file.name)?;
        let kind = crate::transaction::imported_kind(&file.name);
        let message = match &kind {
            AssetKind::Image => "Import image source",
            AssetKind::Audio => "Import audio source",
            AssetKind::Custom(name) if name == "gaussian-splat" => "Import Gaussian source",
            _ => return Err(unsupported("unsupported raw preview source extension")),
        };
        let path = match destination {
            crate::ProjectEntryRef::Project { .. } => db::AssetPath::new(&file.name),
            crate::ProjectEntryRef::Folder { path } => {
                db::AssetPath::new(format!("{}/{}", path.as_str(), file.name))
            }
            _ => return Err(invalid("preview import destination must be a folder")),
        }
        .map_err(|error| invalid(error.to_string()))?;
        Ok(Self {
            asset: db::AssetImport {
                id: asset,
                kind,
                path,
                display_name: file.name,
                tags: BTreeSet::new(),
                message: message.into(),
                bytes: file.bytes,
            },
            revision,
            blobs: Vec::new(),
        })
    }
}

fn validate_import_size(resources: &[ProjectDocumentResourceImport]) -> Result<()> {
    if resources.is_empty() {
        return Err(invalid("resolved resource import is empty"));
    }
    if resources.len() > PROJECT_DOCUMENT_IMPORT_MAX_ASSETS {
        return Err(budget("resolved resource count"));
    }
    let mut total = 0usize;
    for resource in resources {
        let asset = &resource.asset;
        if asset.display_name.trim().is_empty()
            || asset.display_name.len() > 1024
            || asset.message.len() > 1024
            || asset.tags.len() > 32
            || asset.tags.iter().any(|tag| !valid_role(tag))
            || matches!(&asset.kind, AssetKind::Custom(kind) if !valid_role(kind))
            || resource.blobs.len() > MAX_AUXILIARY_ROLES
        {
            return Err(invalid("resolved resource metadata or role count"));
        }
        let mut size = asset.bytes.len();
        let mut roles = BTreeSet::new();
        for blob in &resource.blobs {
            let role = blob.reference.role.as_str();
            if role == CONTENT || !valid_role(role) || !roles.insert(role) {
                return Err(invalid("invalid, duplicate or reserved resource role"));
            }
            if blob.reference.len != blob.bytes.len() as u64 {
                return Err(invalid(
                    "resolved resource blob length does not match its declaration",
                ));
            }
            size = size
                .checked_add(blob.bytes.len())
                .ok_or_else(|| budget("resolved resource bytes"))?;
        }
        if size > PROJECT_DOCUMENT_RESOURCE_MAX_BYTES {
            return Err(budget("resolved resource bytes"));
        }
        total += size;
        if total > PROJECT_DOCUMENT_IMPORT_MAX_BYTES {
            return Err(budget("resolved import bytes"));
        }
    }
    Ok(())
}

/// Bind every verified role and the canonical descriptor without expanding byte arrays to JSON.
pub(super) fn import_request_binding(
    resources: &[ProjectDocumentResourceImport],
) -> Result<BlobId> {
    validate_import_size(resources)?;
    let mut entries = Vec::with_capacity(resources.len());
    for resource in resources {
        let asset = &resource.asset;
        for blob in &resource.blobs {
            if BlobId::for_bytes(&blob.bytes) != blob.reference.blob {
                return Err(invalid(
                    "resolved resource blob digest does not match its declaration",
                ));
            }
        }
        let entry = (
            asset.id,
            &asset.kind,
            &asset.path,
            &asset.display_name,
            &asset.tags,
            &asset.message,
            resource.revision,
            BlobId::for_bytes(&asset.bytes),
            asset.bytes.len(),
            resource
                .blobs
                .iter()
                .map(|blob| &blob.reference)
                .collect::<Vec<_>>(),
        );
        let metadata = serde_json::to_vec(&entry).map_err(|error| invalid(error.to_string()))?;
        if metadata.len() > MAX_COMMAND_BYTES {
            return Err(budget("resolved resource request metadata"));
        }
        entries.push(BlobId::for_bytes(&metadata));
    }
    let binding = serde_json::to_vec(&entries).map_err(|error| invalid(error.to_string()))?;
    Ok(BlobId::for_bytes(&binding))
}

struct ResourceSegments {
    project: ProjectId,
    namespace: ProjectCommandId,
    segments: Vec<DocumentSegment>,
}

impl ResourceSegments {
    fn append(&mut self, bytes: &[u8]) -> Result<Record> {
        if self
            .segments
            .last()
            .is_none_or(|segment| segment.available() < bytes.len())
        {
            self.segments.push(DocumentSegment::new(
                self.project,
                self.namespace,
                self.segments.len() as u32 + 1,
            ));
        }
        self.segments
            .last_mut()
            .expect("resource segment selected")
            .append_page(bytes)
    }
}

impl<S: AsyncStorage> Session<S> {
    pub(super) async fn prepare_resource_import(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        next: &mut Checkpoint,
        resources: Vec<ProjectDocumentResourceImport>,
        folders: &BTreeSet<AssetPath>,
        segment_namespace: ProjectCommandId,
        segment: &mut DocumentSegment,
        read_budget: &mut DocumentStorageReadBudget,
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<(
        Vec<ProjectChange>,
        Vec<DocumentSegment>,
        Vec<DocumentDirectoryEntry>,
    )> {
        // Request binding already checked lengths, limits and digests before any staging.
        let max_assets = crate::document_storage::DIRECTORY_MAX_ASSETS;
        let clean_directory = head.author_directory == head.saved_directory;
        let author_source = if clean_directory {
            DocumentDirectorySource::Saved(head.saved_directory)
        } else {
            DocumentDirectorySource::Author(head.author_directory)
        };
        let mut author = reader
            .directory_entries(author_source, None, max_assets, read_budget)
            .await?;
        let mut saved = if clean_directory {
            author.clone()
        } else {
            reader
                .directory_entries(
                    DocumentDirectorySource::Saved(head.saved_directory),
                    None,
                    max_assets,
                    read_budget,
                )
                .await?
        };
        if author.len() + resources.len() > max_assets || saved.len() + resources.len() > max_assets
        {
            return Err(budget("document directory asset limit"));
        }
        let mut paths = BTreeSet::new();
        let mut existing = BTreeMap::new();
        let mut asset_ids = BTreeSet::new();
        let mut revision_ids = BTreeSet::new();
        // The format bounds each selection to 65,536 rows. Keep only record
        // references in the worklist, share immutable metadata across roots,
        // and decode a window at a time in physical offset order. This permits
        // coalescing without reading unselected gaps or ignoring any digest.
        let mut metadata_records = BTreeMap::new();
        for entry in author.iter().chain(&saved) {
            asset_ids.insert(entry.asset);
            revision_ids.extend(entry.saved_revision);
            let key = (
                entry.metadata.segment,
                entry.metadata.offset,
                entry.metadata.length,
                entry.metadata.digest,
                entry.asset,
            );
            metadata_records.insert(key, entry.metadata);
        }
        let mut work = metadata_records.into_iter();
        loop {
            let window = work.by_ref().take(128).collect::<Vec<_>>();
            if window.is_empty() {
                break;
            }
            let records = window.iter().map(|(_, record)| *record).collect::<Vec<_>>();
            let bytes = reader
                .read_directory_metadata_window(&records, read_budget)
                .await?;
            for (((_, _, _, _, id), metadata), bytes) in window.into_iter().zip(bytes) {
                let record = decode_asset(self.project(), id, &bytes)?;
                paths.insert(record.path.as_str().to_owned());
                // Do not revive a resource that was removed from Author, and
                // use the exact Saved kind/revision, not the current draft.
                if author.binary_search_by_key(&id, |row| row.asset).is_ok()
                    && let Ok(index) = saved.binary_search_by_key(&id, |row| row.asset)
                    && saved[index].metadata == metadata
                {
                    existing.insert(id, (record.kind, saved[index].saved_revision));
                }
            }
        }
        let folder_paths: BTreeSet<_> = folders
            .iter()
            .map(|path| path.as_str().to_owned())
            .collect();
        let mut new_paths = BTreeSet::new();
        for resource in &resources {
            let asset = &resource.asset;
            if !asset_ids.insert(asset.id) || !revision_ids.insert(resource.revision) {
                return Err(invalid(
                    "resolved resource uses an existing or duplicate identity",
                ));
            }
            if folder_paths.contains(asset.path.as_str())
                || paths.contains(asset.path.as_str())
                || !new_paths.insert(asset.path.as_str().to_owned())
            {
                return Err(path_conflict());
            }
            existing.insert(asset.id, (asset.kind.clone(), Some(resource.revision)));
        }
        for path in &new_paths {
            let prefix = format!("{path}/");
            if folder_paths
                .range(prefix.clone()..)
                .next()
                .is_some_and(|folder| folder.starts_with(&prefix))
            {
                return Err(path_conflict());
            }
            for base in [&paths, &new_paths] {
                if path
                    .match_indices('/')
                    .any(|(offset, _)| base.contains(&path[..offset]))
                {
                    return Err(path_conflict());
                }
                if base
                    .range(prefix.clone()..)
                    .next()
                    .is_some_and(|child| child.starts_with(&prefix))
                {
                    return Err(path_conflict());
                }
            }
        }

        let project = self.project();
        let now = chrono::Utc::now();
        let mut chunks = ResourceSegments {
            project,
            namespace: segment_namespace,
            segments: Vec::new(),
        };
        let mut changes = Vec::new();
        let mut domain_budget = crate::reference_format::Budget::cold();
        let mut references_left = MAX_REFERENCE_COUNT;
        let mut inserted = Vec::with_capacity(resources.len());
        for resource in resources {
            let asset = resource.asset;
            let view = requirement(project, Some(asset.id), "asset.view")?;
            authorize(&self.metadata.policies, &self.principal, &view)?;
            requirements.insert(view);
            let kind = &asset.kind;
            if *kind == AssetKind::Image {
                crate::transaction::validate_svg_source(asset.path.as_str(), &asset.bytes)?;
            }
            let mut adapters = self.domains.iter().filter(|adapter| adapter.supports(kind));
            let adapter = adapters.next();
            if adapters.next().is_some() {
                return Err(unsupported("resolved resource domain adapter is ambiguous"));
            }
            let blobs = resource
                .blobs
                .iter()
                .map(|blob| blob.reference.clone())
                .collect::<Vec<_>>();
            let mut domain_pages = None;
            if let Some(adapter) = adapter {
                crate::domain_preparation::prepare_environment(
                    adapter.as_ref(),
                    &mut domain_budget,
                )?;
                domain_budget.work(asset.bytes.len() as u64)?;
                domain_budget.resident(asset.bytes.len() as u64)?;
                adapter.validate_resolved_import_manifest(kind, &asset.bytes, &blobs)?;
                let binding = crate::ImportDocumentContext {
                    destination_project: Some(project),
                    identity: crate::ImportAssetIdentity {
                        asset: asset.id,
                        revision: Some(resource.revision),
                    },
                    kind,
                    blobs: &blobs,
                    bindings: &BTreeMap::new(),
                };
                let mut validation =
                    adapter.begin_import_blob_validation(kind, &asset.bytes, &binding)?;
                for blob in &resource.blobs {
                    domain_budget.work(blob.bytes.len() as u64)?;
                    if let Some(validation) = &mut validation {
                        validation.push(&blob.reference, &blob.bytes)?;
                    } else {
                        adapter.validate_import_blob(
                            kind,
                            &asset.bytes,
                            &blob.reference.role,
                            &blob.bytes,
                        )?;
                    }
                }
                if let Some(validation) = validation {
                    validation.finish()?;
                }
                let references = if adapter.supports_document_pages_for_kind(kind) {
                    if !blobs.is_empty() {
                        return Err(unsupported(
                            "paged author documents do not accept auxiliary roles",
                        ));
                    }
                    let pages = adapter.encode_document_pages(asset.id, kind, &asset.bytes)?;
                    let working = adapter.open_document_pages(asset.id, kind, &pages)?;
                    domain_pages = Some(pages);
                    working.referenced_assets().to_vec()
                } else {
                    adapter.referenced_assets(&asset.bytes)?
                };
                references_left = references_left
                    .checked_sub(references.len())
                    .ok_or_else(|| budget("resolved import dependency count"))?;
                for reference in references {
                    let required = requirement(project, Some(reference.asset), "asset.view")?;
                    authorize(&self.metadata.policies, &self.principal, &required)?;
                    let Some((kind, saved_revision)) = existing.get(&reference.asset) else {
                        return Err(ProjectCommandError::new(
                            ProjectErrorCode::TargetNotFound,
                            "resolved resource dependency is absent from Saved",
                        ));
                    };
                    if reference
                        .expected_kind
                        .as_ref()
                        .is_some_and(|expected| expected != kind)
                        || reference
                            .pinned_revision
                            .is_some_and(|pin| Some(pin) != *saved_revision)
                    {
                        return Err(invalid("resolved resource dependency kind or revision"));
                    }
                    requirements.insert(required);
                }
            }
            let record = AssetRecord {
                id: asset.id,
                kind: asset.kind,
                path: asset.path,
                display_name: asset.display_name,
                tags: asset.tags,
                current_revision: None,
                created_at: now,
                updated_at: now,
            };
            let (groups, metadata) = if let Some(pages) = domain_pages {
                let groups = pages
                    .groups
                    .iter()
                    .map(|group| {
                        let chunks = group
                            .chunks
                            .iter()
                            .map(|bytes| chunks.append(bytes))
                            .collect::<Result<_>>()?;
                        Ok(GroupLocation {
                            role: group.role,
                            first: group.first,
                            last: group.last,
                            chunks,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                (groups, encode_asset(project, &record)?)
            } else {
                let content = BlobReference {
                    role: CONTENT.into(),
                    blob: BlobId::for_bytes(&asset.bytes),
                    len: asset.bytes.len() as u64,
                };
                let mut blobs = resource.blobs;
                blobs
                    .sort_unstable_by(|left, right| left.reference.role.cmp(&right.reference.role));
                let sources = std::iter::once((content, asset.bytes))
                    .chain(blobs.into_iter().map(|blob| (blob.reference, blob.bytes)));
                let mut groups = Vec::new();
                let mut manifest = Vec::new();
                for (ordinal, (reference, bytes)) in sources.enumerate() {
                    if !bytes.is_empty() {
                        let key = raw_key(ordinal + 1);
                        let locations = bytes
                            .chunks(PAGE_LIMIT as usize)
                            .map(|bytes| chunks.append(bytes))
                            .collect::<Result<_>>()?;
                        groups.push(GroupLocation {
                            role: RAW_ROLE,
                            first: key,
                            last: key,
                            chunks: locations,
                        });
                    }
                    manifest.push(reference);
                }
                let index = encode_manifest(&manifest);
                let locations = index
                    .chunks(PAGE_LIMIT as usize)
                    .map(|bytes| chunks.append(bytes))
                    .collect::<Result<_>>()?;
                groups.insert(
                    0,
                    GroupLocation {
                        role: RAW_ROLE,
                        first: raw_key(0),
                        last: raw_key(0),
                        chunks: locations,
                    },
                );
                (
                    groups,
                    encode_raw_asset(project, record.clone(), resource.revision)?,
                )
            };
            let first_page = append_index(project, asset.id, &groups, segment)?;
            let author_revision = 1;
            let root = segment.append_page(
                &DocumentRootPage {
                    asset: asset.id,
                    author_revision,
                    first_page,
                }
                .encode(project)?,
            )?;
            let metadata = segment.append_page(&metadata)?;
            let entry = DocumentDirectoryEntry {
                asset: asset.id,
                author_revision,
                saved_revision: Some(resource.revision),
                metadata,
                root,
            };
            inserted.push(entry);
            let mut record = record;
            record.current_revision = Some(resource.revision);
            changes.push(ProjectChange::EntryCreated {
                entry: Box::new(crate::transaction::asset_snapshot(project, &record)),
            });
            changes.push(ProjectChange::AssetRevisionChanged {
                asset: asset.id,
                before: None,
                after: Some(resource.revision),
            });
        }
        if let [entry] = inserted.as_slice() {
            // A one-resource import changes just the insertion paths. The old
            // routine rebuilt both complete trees even when one leaf changed.
            next.author = reader
                .insert_directory_entry(head.author_directory, *entry, segment, read_budget)
                .await?;
            next.saved = if clean_directory {
                next.author
            } else {
                reader
                    .insert_directory_entry(head.saved_directory, *entry, segment, read_budget)
                    .await?
            };
        } else {
            author.extend(inserted.iter().copied());
            author.sort_unstable_by_key(|entry| entry.asset);
            next.author = append_directory(project, author, segment)?;
            next.saved = if clean_directory {
                next.author
            } else {
                saved.extend(inserted.iter().copied());
                saved.sort_unstable_by_key(|entry| entry.asset);
                append_directory(project, saved, segment)?
            };
        }
        if clean_directory && head.project_metadata == head.saved_project_metadata {
            next.saved_through = next
                .sequence
                .checked_add(1)
                .ok_or_else(|| invalid("document sequence exhausted"))?;
        }
        Ok((changes, chunks.segments, inserted))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn prepare_replace_raw_content(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        next: &mut Checkpoint,
        asset: AssetId,
        role: &str,
        bytes: Vec<u8>,
        segment_namespace: ProjectCommandId,
        segment: &mut DocumentSegment,
        read_budget: &mut DocumentStorageReadBudget,
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<(Vec<ProjectChange>, Vec<DocumentSegment>)> {
        if role != CONTENT {
            return Err(unsupported(
                "multi-blob replacement requires a complete candidate graph",
            ));
        }
        for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
            let required = requirement(self.project(), Some(asset), capability)?;
            authorize(&self.metadata.policies, &self.principal, &required)?;
            requirements.insert(required);
        }
        let author_entry = reader
            .lookup(
                DocumentDirectorySource::Author(head.author_directory),
                asset,
                read_budget,
            )
            .await?
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::TargetNotFound,
                    "replacement asset is missing",
                )
            })?;
        let meta_bytes = reader
            .read_record(author_entry.metadata, PAGE_LIMIT, read_budget)
            .await?;
        let (mut record, raw_revision) =
            decode_asset_with_manifest(self.project(), asset, &meta_bytes)?;
        let Some(old_raw_revision) = raw_revision else {
            return Err(unsupported(
                "paged author documents do not support raw content replacement",
            ));
        };
        let adapter = self
            .domains
            .iter()
            .find(|adapter| adapter.supports(&record.kind));
        if adapter.is_none() && crate::transaction::import_requires_adapter(record.path.as_str()) {
            return Err(unsupported(
                "canonical content replacement requires its domain adapter",
            ));
        }
        crate::transaction::validate_svg_source(record.path.as_str(), &bytes)?;
        let groups = self
            .resource_locations(reader, author_entry, read_budget)
            .await?;
        let existing_manifest = self
            .read_raw_manifest(reader, &groups, read_budget)
            .await?;
        if let Some(adapter) = adapter {
            let preserve_blobs =
                adapter.supports_preserved_blob_commit(&record.kind) && existing_manifest.len() > 1;
            if preserve_blobs {
                let mut domain_budget = crate::reference_format::Budget::cold();
                crate::domain_preparation::prepare_environment(
                    adapter.as_ref(),
                    &mut domain_budget,
                )?;
                domain_budget.work(bytes.len() as u64)?;
                domain_budget.resident(bytes.len() as u64)?;
                adapter.validate_resolved_import_manifest(
                    &record.kind,
                    &bytes,
                    &existing_manifest[1..],
                )?;
            } else {
                adapter.validate_content_only_commit(&record.kind, &bytes)?;
            }
            let references = adapter.referenced_assets(&bytes)?;
            if references.len() > MAX_REFERENCE_COUNT {
                return Err(budget("document dependency count"));
            }
            self.check_asset_references(reader, head, &references, true, read_budget)
                .await?;
            if head.author_directory != head.saved_directory {
                self.check_asset_references(reader, head, &references, false, read_budget).await?;
            }
        }
        let aux_len = existing_manifest[1..]
            .iter()
            .try_fold(0u64, |sum, blob| sum.checked_add(blob.len))
            .ok_or_else(|| budget("resolved resource bytes"))?;
        let total_len = (bytes.len() as u64)
            .checked_add(aux_len)
            .ok_or_else(|| budget("resolved resource bytes"))?;
        if total_len > PROJECT_DOCUMENT_RESOURCE_MAX_BYTES as u64 {
            return Err(budget("resolved resource bytes"));
        }
        let new_content_ref = BlobReference {
            role: CONTENT.into(),
            blob: BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        };
        let mut new_manifest = Vec::with_capacity(existing_manifest.len());
        new_manifest.push(new_content_ref);
        new_manifest.extend_from_slice(&existing_manifest[1..]);

        let mut chunks = ResourceSegments {
            project: self.project(),
            namespace: segment_namespace,
            segments: Vec::new(),
        };
        let index = encode_manifest(&new_manifest);
        let index_locations = index
            .chunks(PAGE_LIMIT as usize)
            .map(|chunk| chunks.append(chunk))
            .collect::<Result<Vec<_>>>()?;
        let mut new_groups = Vec::with_capacity(groups.len() + 1);
        new_groups.push(GroupLocation {
            role: RAW_ROLE,
            first: raw_key(0),
            last: raw_key(0),
            chunks: index_locations,
        });
        if !bytes.is_empty() {
            let content_key = raw_key(1);
            let content_locations = bytes
                .chunks(PAGE_LIMIT as usize)
                .map(|chunk| chunks.append(chunk))
                .collect::<Result<Vec<_>>>()?;
            new_groups.push(GroupLocation {
                role: RAW_ROLE,
                first: content_key,
                last: content_key,
                chunks: content_locations,
            });
        }
        let content_key = raw_key(1);
        for group in groups.into_iter().skip(1) {
            if group.first != content_key {
                new_groups.push(group);
            }
        }

        let first_page = append_index(self.project(), asset, &new_groups, segment)?;
        let author_revision = author_entry
            .author_revision
            .checked_add(1)
            .ok_or_else(|| invalid("author revision overflow"))?;
        let root = segment.append_page(
            &DocumentRootPage {
                asset,
                author_revision,
                first_page,
            }
            .encode(self.project())?,
        )?;
        let new_revision: db::AssetRevisionId = SystemIdGenerator.generate();
        record.updated_at = chrono::Utc::now();
        let metadata = segment.append_page(&encode_raw_asset(self.project(), record, new_revision)?)?;
        let after_entry = DocumentDirectoryEntry {
            asset,
            author_revision,
            saved_revision: Some(new_revision),
            metadata,
            root,
        };
        next.author = reader
            .replace_author_entry(
                head.author_directory,
                author_entry,
                after_entry,
                segment,
                read_budget,
            )
            .await?;
        if head.author_directory == head.saved_directory {
            next.saved = next.author;
            if head.project_metadata == head.saved_project_metadata {
                next.saved_through = next
                    .sequence
                    .checked_add(1)
                    .ok_or_else(|| invalid("document sequence exhausted"))?;
            }
        } else {
            let saved_entry = reader
                .lookup(
                    DocumentDirectorySource::Saved(head.saved_directory),
                    asset,
                    read_budget,
                )
                .await?
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::TargetNotFound,
                        "saved replacement asset is missing",
                    )
                })?;
            if saved_entry.metadata != author_entry.metadata {
                return Err(invalid("资源名称或路径尚未保存，请先保存项目再替换内容"));
            }
            next.saved = reader
                .replace_author_entry(
                    head.saved_directory,
                    saved_entry,
                    after_entry,
                    segment,
                    read_budget,
                )
                .await?;
        }
        Ok((
            vec![ProjectChange::AssetRevisionChanged {
                asset,
                before: Some(old_raw_revision),
                after: Some(new_revision),
            }],
            chunks.segments,
        ))
    }
}

fn path_conflict() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::PathConflict,
        "resolved resource path conflicts with the document directory",
    )
}
