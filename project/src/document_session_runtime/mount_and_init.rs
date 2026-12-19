//! 文档项目挂载选择、目录校验、会话打开、初始化构建与权限校验辅助。

use super::*;

pub(in super::super) struct SelectedMount {
    head: DocumentStorageHead,
    image: BlobId,
    recovery_head: Option<usize>,
    metadata: ProjectMetadata,
    saved_manifest: Arc<ProjectManifest>,
    settled_commands: BTreeSet<ProjectCommandId>,
    result_index: Arc<ResultIndex>,
    principal: PrincipalContext,
}

impl SelectedMount {
    pub(in super::super) fn project(&self) -> ProjectId {
        self.head.project
    }
}

async fn validate_selected_folders<S: AsyncStorage>(
    reader: &Reader<'_, S>,
    project: ProjectId,
    source: DocumentDirectorySource,
    folder_sets: &[BTreeSet<AssetPath>],
) -> Result<usize> {
    // One bounded walking window with independent logical budgets. A shared
    // immutable directory can be validated against both folder projections in
    // a single pass even if unrelated project settings differ.
    const WINDOW: usize = 128;
    struct FolderCheck<'a> {
        paths: BTreeSet<&'a str>,
        parents: BTreeSet<&'a str>,
    }
    let mut checks = folder_sets
        .iter()
        .filter(|folders| !folders.is_empty())
        .map(|folders| {
            let paths = folders
                .iter()
                .map(AssetPath::as_str)
                .collect::<BTreeSet<_>>();
            let parents = paths
                .iter()
                .filter_map(|path| path.rsplit_once('/').map(|(p, _)| p))
                .filter(|parent| !paths.contains(parent))
                .collect();
            FolderCheck { paths, parents }
        })
        .collect::<Vec<_>>();
    if checks.is_empty() {
        return Ok(0);
    }
    let mut after = None;
    let mut seen = 0usize;
    loop {
        let mut budget = DocumentStorageReadBudget::new(64 << 20, 2048);
        let rows = reader
            .directory_entries(source, after, WINDOW, &mut budget)
            .await?;
        if rows.is_empty() {
            break;
        }
        seen += rows.len();
        if seen > crate::document_storage::DIRECTORY_MAX_ASSETS {
            return Err(damaged("document directory exceeds format asset limit"));
        }
        let full = rows.len() == WINDOW;
        let records: Vec<_> = rows.iter().map(|row| row.metadata).collect();
        let metadata = reader
            .read_records(&records, PAGE_LIMIT, &mut budget)
            .await?;
        for (row, bytes) in rows.into_iter().zip(metadata) {
            if after.is_some_and(|last| row.asset <= last) {
                return Err(damaged("document directory asset cursor did not advance"));
            }
            after = Some(row.asset);
            let asset = decode_asset(project, row.asset, &bytes)?;
            let path = asset.path.as_str();
            let prefix = format!("{path}/");
            for check in &mut checks {
                if check.paths.contains(path)
                    || check
                        .paths
                        .range(prefix.as_str()..)
                        .next()
                        .is_some_and(|folder| folder.starts_with(&prefix))
                {
                    return Err(damaged("document directory conflicts with a resource path"));
                }
                for (offset, _) in path.match_indices('/') {
                    check.parents.remove(&path[..offset]);
                }
            }
        }
        if !full {
            break;
        }
    }
    if checks.iter().any(|check| !check.parents.is_empty()) {
        return Err(damaged("document directory parent is missing"));
    }
    Ok(seen)
}

pub(in super::super) async fn select_mount<S: AsyncStorage>(storage: &S) -> Result<SelectedMount> {
    let context = OperationContext::default();
    // The bounded decoder rejects unsupported projects before taking a writer lease.
    let (head, image) = read_selected_head(storage, &context).await?;
    select_head(storage, head, image, None, &context).await
}

#[cfg(not(target_arch = "wasm32"))]
pub(in super::super) async fn select_recovery_mount<S: AsyncStorage>(
    storage: &S,
) -> Result<SelectedMount> {
    let context = OperationContext::default();
    let current = match read_selected_head(storage, &context).await {
        Ok((head, _)) => Some(head.sequence),
        Err(error) if error.code == ProjectErrorCode::RecoveryRequired => None,
        Err(error) => return Err(error),
    };
    let mut candidates = Vec::new();
    let mut failure = None;
    for slot in 0..RECOVERY_HEAD_SLOTS.len() {
        match read_recovery_head(storage, slot, &context).await {
            Ok(Some((head, image))) if current.is_none_or(|seq| head.sequence < seq) => {
                candidates.push((slot, head, image));
            }
            Ok(_) => {}
            Err(error) if error.code == ProjectErrorCode::RecoveryRequired => failure = Some(error),
            Err(error) => return Err(error),
        }
    }
    candidates.sort_unstable_by_key(|(_, head, _)| std::cmp::Reverse(head.generation));
    for (slot, head, image) in candidates {
        let selected: Result<SelectedMount> = async {
            let selected = select_head(storage, head, image, Some(slot), &context).await?;
            let reader = Reader::new(storage, selected.head.project, &context);
            // A normal mount checks control pages; recovery must also authenticate
            // every retained payload it will expose. Do not silently skip bounds.
            let mut budget = DocumentStorageReadBudget::new(512 << 20, 131_072);
            gc_roots::RootCache::verifying()
                .collect(&reader, &selected.head, &mut budget)
                .await?;
            Ok(selected)
        }
        .await;
        match selected {
            Ok(selected) => return Ok(selected),
            Err(error) if error.code == ProjectErrorCode::RecoveryRequired => failure = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(failure.unwrap_or_else(|| damaged("no previous document recovery point is retained")))
}

async fn select_head<S: AsyncStorage>(
    storage: &S,
    head: DocumentStorageHead,
    image: BlobId,
    recovery_head: Option<usize>,
    context: &OperationContext,
) -> Result<SelectedMount> {
    let reader = Reader::new(storage, head.project, context);
    let mut read_budget = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
    let committed_commands = verify_committed_tail(&reader, &head, &mut read_budget).await?;
    let bytes = reader
        .read_record(head.project_metadata, PAGE_LIMIT, &mut read_budget)
        .await?;
    let mut metadata = ProjectMetadata::decode(head.project, &bytes)?;
    let principal =
        crate::host::local_principal(head.project, crate::host::DOCUMENT_OWNER_NAMESPACE);
    let scope = requirement(head.project, None, "project.view")?;
    authorize(&metadata.policies, &principal, &scope)?;
    // Policies are immutable during a mount. Gate the whole summary, including
    // names and counts, if any descendant is hidden. The local-owner path has
    // no narrower denies and needs only the root validation.
    let view = requirement(head.project, None, "asset.view")?;
    let uniform = authorize(&metadata.policies, &principal, &view).is_ok()
        && !metadata
            .policies
            .rules()
            .any(|r| r.effect == cell_permission::Effect::Deny && r.capability == view.capability);
    let mut acl_budget = DocumentStorageReadBudget::new(64 << 20, 8192);
    for batch in &mut metadata.trash {
        let directory = DocumentDirectorySource::Author(batch.directory);
        reader
            .verify_directory_root(directory, &mut read_budget)
            .await?;
        if !uniform {
            let rows = reader
                .directory_entries(
                    directory,
                    None,
                    crate::document_storage::DIRECTORY_MAX_ASSETS + 1,
                    &mut acl_budget,
                )
                .await;
            batch.hidden = !rows.is_ok_and(|rows| {
                rows.len() == batch.count
                    && rows.iter().all(|row| {
                        requirement(head.project, Some(row.asset), "asset.view")
                            .and_then(|r| authorize(&metadata.policies, &principal, &r))
                            .is_ok()
                    })
            });
        }
    }
    let result_index = read_result_index(&reader, head.result_root, &mut read_budget).await?;
    if result_index.through() != head.sequence
        || committed_commands.iter().any(|(id, (sequence, binding))| {
            result_index.find(*id).is_none_or(|(found, slot)| {
                found != *sequence || slot.binding != *binding || slot.record.is_none()
            })
        })
    {
        return Err(damaged(
            "document result index does not cover the selected command sequence",
        ));
    }

    let saved_manifest = if head.project_metadata == head.saved_project_metadata {
        Arc::new(metadata.manifest.clone())
    } else {
        let bytes = reader
            .read_record(head.saved_project_metadata, PAGE_LIMIT, &mut read_budget)
            .await?;
        let saved = ProjectMetadata::decode(head.project, &bytes)?;
        if saved.policies != metadata.policies {
            return Err(damaged(
                "document project authority differs between Author and Saved",
            ));
        }
        Arc::new(saved.manifest)
    };
    if head.author_directory == head.saved_directory {
        let manifests = [&metadata.manifest, saved_manifest.as_ref()];
        let selected = if head.project_metadata == head.saved_project_metadata {
            &manifests[..1]
        } else {
            &manifests[..]
        };
        validate_selected_manifests(
            &reader,
            head.project,
            DocumentDirectorySource::Saved(head.saved_directory),
            selected,
            &mut read_budget,
        )
        .await?;
    } else {
        for (manifest, source) in [
            (
                &metadata.manifest,
                DocumentDirectorySource::Author(head.author_directory),
            ),
            (
                saved_manifest.as_ref(),
                DocumentDirectorySource::Saved(head.saved_directory),
            ),
        ] {
            validate_selected_manifests(
                &reader,
                head.project,
                source,
                &[manifest],
                &mut read_budget,
            )
            .await?;
        }
    }
    Ok(SelectedMount {
        head,
        image,
        metadata,
        saved_manifest,
        recovery_head,
        settled_commands: BTreeSet::new(),
        result_index: Arc::new(result_index),
        principal,
    })
}

async fn validate_selected_manifests<S: AsyncStorage>(
    reader: &Reader<'_, S>,
    project: ProjectId,
    source: DocumentDirectorySource,
    manifests: &[&ProjectManifest],
    read_budget: &mut DocumentStorageReadBudget,
) -> Result<()> {
    let mut folders = Vec::new();
    let mut entrypoints = BTreeSet::new();
    for manifest in manifests {
        let paths = manifest.document_folder_paths().map_err(damaged)?;
        if !folders.contains(&paths) {
            folders.push(paths);
        }
        entrypoints.extend(manifest.entrypoints.values().copied());
    }
    validate_selected_folders(reader, project, source, &folders).await?;
    if entrypoints.is_empty() {
        reader.verify_directory_root(source, read_budget).await?;
    }
    for asset in entrypoints {
        if reader.lookup(source, asset, read_budget).await?.is_none() {
            return Err(damaged("entrypoint is absent from its selected directory"));
        }
    }
    Ok(())
}

pub(in super::super) async fn open_session<S: AsyncStorage>(
    storage: S,
    mode: ProjectAccessMode,
    selected: SelectedMount,
    writer: Option<ProjectReferenceWriterGuard>,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
) -> Result<Session<S>> {
    let SelectedMount {
        head,
        image,
        mut metadata,
        saved_manifest,
        recovery_head,
        settled_commands,
        result_index,
        principal,
    } = selected;
    if (mode == ProjectAccessMode::Writable) != writer.is_some() {
        return Err(invalid("document access does not match its writer lease"));
    }
    if recovery_head.is_some() && mode != ProjectAccessMode::ReadOnly {
        return Err(invalid("a previous document recovery point is read only"));
    }
    let context = OperationContext::default();
    let current_image = if let Some(slot) = recovery_head {
        read_recovery_head(&storage, slot, &context)
            .await?
            .map(|(_, digest)| digest)
    } else {
        Some(read_selected_head(&storage, &context).await?.1)
    };
    if current_image != Some(image) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::RevisionConflict,
            "project HEAD changed during mount",
        ));
    }
    let author_manifest = if head.project_metadata == head.saved_project_metadata {
        Arc::clone(&saved_manifest)
    } else {
        Arc::new(metadata.manifest.clone())
    };
    metadata.manifest.entrypoints.retain(|_, asset| {
        requirement(head.project, Some(*asset), "asset.view")
            .and_then(|scope| authorize(&metadata.policies, &principal, &scope))
            .is_ok()
    });
    let resource_history =
        project_commands::ResourceHistory::mount(std::mem::take(&mut metadata.trash));
    Ok(Session {
        publisher: ProjectPublisher::new(storage),
        writer,
        mode,
        metadata,
        principal,
        recovery_head,
        domains,
        session: SystemIdGenerator.generate(),
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        maintenance: None,
        state: Arc::new(Mutex::new(State {
            author: head.clone(),
            durable: head,
            author_manifest,
            saved_manifest,
            durable_image: image,
            resource_history,
            pending_catalog: None,
            opened: BTreeMap::new(),
            next_view: 1,
            saved_preview: None,
            pending: None,
            pending_entries: Default::default(),
            settled_commands,
            result_index,
            publication_uncertain: false,
        })),
        raw_layout_cache: Mutex::new(None),
        publishing: Arc::new(AtomicBool::new(false)),
    })
}

pub(in super::super) fn validate_initial(initial: &ProjectDocumentInitialState) -> Result<()> {
    if initial.assets.len() > MAX_INITIAL_ASSETS {
        return Err(budget("initial document count"));
    }
    let mut assets = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let mut total = 0usize;
    for asset in &initial.assets {
        total = total
            .checked_add(asset.bytes.len())
            .ok_or_else(|| budget("initial asset bytes"))?;
        if total > MAX_INITIAL_BYTES {
            return Err(budget("initial asset bytes"));
        }
        if !assets.insert(asset.id)
            || !paths.insert(&asset.path)
            || asset.display_name.trim().is_empty()
        {
            return Err(invalid("initial asset identity, path or display name"));
        }
    }
    if initial.main.is_some_and(|main| !assets.contains(&main)) {
        return Err(invalid("main document is absent from the initial project"));
    }
    Ok(())
}

pub(in super::super) async fn initialize<S: AsyncStorage>(
    publisher: &ProjectPublisher<S>,
    manifest: ProjectManifest,
    initial: ProjectDocumentInitialState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    policies: PolicySet,
    command: ProjectCommandId,
) -> Result<()> {
    let project = manifest.project_id;
    let context = OperationContext::default();
    let metadata = ProjectMetadata {
        manifest,
        policies,
        trash: Vec::new(),
    };
    let mut entries = Vec::new();
    let mut domain_budget = crate::budget::ColdDomainBudget::new();
    let initial_kinds = initial
        .assets
        .iter()
        .map(|asset| (asset.id, asset.kind.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    for (ordinal, asset) in initial.assets.into_iter().enumerate() {
        let mut segment = DocumentSegment::new(project, command, ordinal as u32 + 1);
        let adapter = domains.iter().find(|adapter| adapter.supports(&asset.kind));
        let pages = initial_pages(
            adapter,
            &asset,
            initial.main == Some(asset.id),
            &initial_kinds,
            &mut domain_budget,
        )?;
        let locations = pages
            .groups
            .iter()
            .map(|group| GroupLocation::append(group, &mut segment))
            .collect::<Result<Vec<_>>>()?;
        let first_page = append_index(project, asset.id, &locations, &mut segment)?;
        let author_revision = 1;
        let root = segment.append_page(
            &DocumentRootPage {
                asset: asset.id,
                author_revision,
                first_page,
            }
            .encode(project)?,
        )?;
        let record = AssetRecord {
            id: asset.id,
            kind: asset.kind,
            path: asset.path,
            display_name: asset.display_name,
            tags: asset.tags,
            current_revision: None,
            created_at: metadata.manifest.created_at,
            updated_at: metadata.manifest.updated_at,
        };
        let metadata = segment.append_page(&encode_asset(project, &record)?)?;
        segment
            .stage(publisher, &context)
            .await
            .map_err(|e| damaged(e.to_string()))?;
        entries.push(DocumentDirectoryEntry {
            asset: asset.id,
            author_revision,
            saved_revision: Some(SystemIdGenerator.generate()),
            metadata,
            root,
        });
    }
    entries.sort_unstable_by_key(|entry| entry.asset);
    let mut segment = DocumentSegment::new(project, command, 0);
    let root = append_directory(project, entries, &mut segment)?;
    let metadata = segment.append_page(&metadata.encode()?)?;
    let initial = Checkpoint {
        sequence: 0,
        saved_through: 0,
        author: root,
        saved: root,
        metadata,
        saved_metadata: metadata,
        result_root: None,
    };
    let checkpoint = segment.append_page(&initial.encode(project)?)?;
    let head = DocumentStorageHead::at_checkpoint(project, 1, initial, checkpoint)?;
    segment
        .stage(publisher, &context)
        .await
        .map_err(|e| damaged(e.to_string()))?;
    publisher
        .storage()
        .write_atomic_async(
            &VirtualPath::new(StorageScheme::Project, PROJECT_HEAD_PATH)
                .map_err(storage_read_error)?,
            &head.bytes()?,
            &context,
        )
        .await
        .map_err(storage_read_error)?;
    publisher
        .storage()
        .write_atomic_async(
            &VirtualPath::new(StorageScheme::Project, "project.json")
                .map_err(storage_read_error)?,
            &DocumentStorageBootstrap { project }
                .encode()
                .map_err(|e| damaged(e.to_string()))?,
            &context,
        )
        .await
        .map_err(storage_read_error)?;
    Ok(())
}

struct SnapshotSegments {
    project: ProjectId,
    namespace: ProjectCommandId,
    segments: Vec<DocumentSegment>,
}

impl SnapshotSegments {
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
            .expect("snapshot segment selected")
            .append_page(bytes)
    }
}

fn collect_valid_explicit_folders(
    requested: &BTreeSet<db::AssetPath>,
    asset_paths: &BTreeSet<String>,
) -> BTreeSet<db::AssetPath> {
    let mut folders = BTreeSet::new();
    let conflicts_with_asset = |candidate: &str| -> bool {
        if asset_paths.contains(candidate) {
            return true;
        }
        if candidate
            .match_indices('/')
            .any(|(offset, _)| asset_paths.contains(&candidate[..offset]))
        {
            return true;
        }
        false
    };
    for folder in requested {
        let s = folder.as_str();
        if conflicts_with_asset(s) {
            continue;
        }
        // Include ancestor folder prefixes so document directory validation always succeeds.
        for (offset, _) in s.match_indices('/') {
            let parent = &s[..offset];
            if !conflicts_with_asset(parent)
                && let Ok(parent_path) = db::AssetPath::new(parent)
            {
                folders.insert(parent_path);
            }
        }
        folders.insert(folder.clone());
    }
    folders
}

pub(in super::super) fn validate_snapshot(snapshot: &ProjectDocumentSnapshotState) -> Result<()> {
    if snapshot.assets.len() > MAX_INITIAL_ASSETS {
        return Err(budget("snapshot document count"));
    }
    let mut assets = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let mut revisions = BTreeSet::new();
    for item in &snapshot.assets {
        let asset = &item.asset;
        if !assets.insert(asset.id)
            || !paths.insert(&asset.path)
            || asset.display_name.trim().is_empty()
            || item.saved_revision.is_some_and(|rev| !revisions.insert(rev))
        {
            return Err(invalid("snapshot asset identity, path, revision or display name"));
        }
        let mut roles = BTreeSet::new();
        for blob in &item.blobs {
            let role = blob.reference.role.as_str();
            if role == super::resources::CONTENT
                || !super::resources::valid_role(role)
                || !roles.insert(role)
            {
                return Err(invalid("invalid, duplicate or reserved snapshot blob role"));
            }
            if blob.reference.len != blob.bytes.len() as u64 {
                return Err(invalid("snapshot blob length does not match declaration"));
            }
        }
    }
    Ok(())
}

pub(in super::super) async fn initialize_snapshot<S: AsyncStorage>(
    publisher: &ProjectPublisher<S>,
    project: ProjectId,
    name: &str,
    snapshot: ProjectDocumentSnapshotState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    policies: PolicySet,
    command: ProjectCommandId,
) -> Result<()> {
    validate_snapshot(&snapshot)?;
    let now = chrono::Utc::now();
    let asset_ids: BTreeSet<AssetId> = snapshot.assets.iter().map(|item| item.asset.id).collect();
    let asset_paths: BTreeSet<String> = snapshot
        .assets
        .iter()
        .map(|item| item.asset.path.as_str().to_owned())
        .collect();

    let mut manifest = snapshot.source_manifest;
    manifest.project_id = project;
    manifest.name = name.trim().to_owned();
    manifest.format = db::DOCUMENT_STORAGE_FORMAT.into();
    manifest.format_version = db::DOCUMENT_STORAGE_VERSION;
    manifest.created_at = now;
    manifest.updated_at = now;
    manifest.entrypoints.retain(|_, asset| asset_ids.contains(asset));
    let mut requested_folders = manifest.document_folder_paths().unwrap_or_default();
    requested_folders.extend(snapshot.explicit_folders);
    let valid_folders = collect_valid_explicit_folders(&requested_folders, &asset_paths);
    manifest
        .set_document_folder_paths(valid_folders)
        .map_err(invalid)?;

    let context = OperationContext::default();
    let metadata = ProjectMetadata {
        manifest,
        policies,
        trash: Vec::new(),
    };
    let mut chunks = SnapshotSegments {
        project,
        namespace: command,
        segments: Vec::new(),
    };
    let mut entries = Vec::with_capacity(snapshot.assets.len());
    let mut domain_budget = crate::budget::ColdDomainBudget::new();

    for item in snapshot.assets {
        let mut asset = item.asset;
        asset.kind = canonicalize_latest_asset_kind(asset.kind);
        let adapter = domains.iter().find(|adapter| adapter.supports(&asset.kind));
        let use_domain_pages = adapter
            .is_some_and(|adapter| adapter.supports_document_pages_for_kind(&asset.kind))
            && item.blobs.is_empty();

        let record = AssetRecord {
            id: asset.id,
            kind: asset.kind.clone(),
            path: asset.path.clone(),
            display_name: asset.display_name.clone(),
            tags: asset.tags.clone(),
            current_revision: None,
            created_at: now,
            updated_at: now,
        };

        let (groups, encoded_metadata, saved_revision) = if use_domain_pages {
            let adapter = adapter.expect("checked adapter");
            domain_budget.prepare_environment(adapter.as_ref())?;
            let pages = adapter.encode_document_pages(asset.id, &asset.kind, &asset.bytes)?;
            let mut locations = Vec::with_capacity(pages.groups.len());
            for group in &pages.groups {
                if group.first > group.last
                    || group.chunks.is_empty()
                    || group.chunks.len() > u16::MAX as usize
                {
                    return Err(invalid("invalid document page group"));
                }
                let group_chunks = group
                    .chunks
                    .iter()
                    .map(|bytes| chunks.append(bytes))
                    .collect::<Result<Vec<_>>>()?;
                locations.push(GroupLocation {
                    role: group.role,
                    first: group.first,
                    last: group.last,
                    chunks: group_chunks,
                });
            }
            let saved_rev = item
                .saved_revision
                .unwrap_or_else(|| SystemIdGenerator.generate());
            (
                locations,
                encode_asset(project, &record)?,
                saved_rev,
            )
        } else {
            let saved_rev: db::AssetRevisionId = item
                .saved_revision
                .unwrap_or_else(|| SystemIdGenerator.generate());
            let content_ref = db::BlobReference {
                role: super::resources::CONTENT.into(),
                blob: BlobId::for_bytes(&asset.bytes),
                len: asset.bytes.len() as u64,
            };
            let mut blobs = item.blobs;
            blobs.sort_unstable_by(|left, right| left.reference.role.cmp(&right.reference.role));
            let sources = std::iter::once((content_ref, asset.bytes))
                .chain(blobs.into_iter().map(|blob| (blob.reference, blob.bytes)));
            let mut groups = Vec::new();
            let mut raw_manifest = Vec::new();
            for (ordinal, (reference, bytes)) in sources.enumerate() {
                if !bytes.is_empty() {
                    let key = super::resources::raw_key(ordinal + 1);
                    let locations = bytes
                        .chunks(PAGE_LIMIT as usize)
                        .map(|slice| chunks.append(slice))
                        .collect::<Result<Vec<_>>>()?;
                    groups.push(GroupLocation {
                        role: super::resources::RAW_ROLE,
                        first: key,
                        last: key,
                        chunks: locations,
                    });
                }
                raw_manifest.push(reference);
            }
            let index = super::resources::encode_manifest(&raw_manifest);
            let locations = index
                .chunks(PAGE_LIMIT as usize)
                .map(|slice| chunks.append(slice))
                .collect::<Result<Vec<_>>>()?;
            groups.insert(
                0,
                GroupLocation {
                    role: super::resources::RAW_ROLE,
                    first: super::resources::raw_key(0),
                    last: super::resources::raw_key(0),
                    chunks: locations,
                },
            );
            (
                groups,
                encode_raw_asset(project, record, saved_rev)?,
                saved_rev,
            )
        };

        let mut index_segment = DocumentSegment::new(
            project,
            command,
            chunks.segments.len() as u32 + 1,
        );
        let first_page = append_index(project, asset.id, &groups, &mut index_segment)?;
        let author_revision = 1;
        let root = index_segment.append_page(
            &DocumentRootPage {
                asset: asset.id,
                author_revision,
                first_page,
            }
            .encode(project)?,
        )?;
        let metadata_ref = index_segment.append_page(&encoded_metadata)?;
        chunks.segments.push(index_segment);
        entries.push(DocumentDirectoryEntry {
            asset: asset.id,
            author_revision,
            saved_revision: Some(saved_revision),
            metadata: metadata_ref,
            root,
        });
    }

    for segment in chunks.segments {
        segment
            .stage(publisher, &context)
            .await
            .map_err(|e| damaged(e.to_string()))?;
    }

    entries.sort_unstable_by_key(|entry| entry.asset);
    let mut segment = DocumentSegment::new(project, command, 0);
    let root = append_directory(project, entries, &mut segment)?;
    let metadata_ref = segment.append_page(&metadata.encode()?)?;
    let initial = Checkpoint {
        sequence: 0,
        saved_through: 0,
        author: root,
        saved: root,
        metadata: metadata_ref,
        saved_metadata: metadata_ref,
        result_root: None,
    };
    let checkpoint = segment.append_page(&initial.encode(project)?)?;
    let head = DocumentStorageHead::at_checkpoint(project, 1, initial, checkpoint)?;
    segment
        .stage(publisher, &context)
        .await
        .map_err(|e| damaged(e.to_string()))?;
    publisher
        .storage()
        .write_atomic_async(
            &VirtualPath::new(StorageScheme::Project, PROJECT_HEAD_PATH)
                .map_err(storage_read_error)?,
            &head.bytes()?,
            &context,
        )
        .await
        .map_err(storage_read_error)?;
    publisher
        .storage()
        .write_atomic_async(
            &VirtualPath::new(StorageScheme::Project, "project.json")
                .map_err(storage_read_error)?,
            &DocumentStorageBootstrap { project }
                .encode()
                .map_err(|e| damaged(e.to_string()))?,
            &context,
        )
        .await
        .map_err(storage_read_error)?;
    Ok(())
}

pub(super) fn initial_pages(
    adapter: Option<&Arc<dyn ProjectDomainAdapter>>,
    asset: &db::AssetImport,
    main: bool,
    kinds: &std::collections::BTreeMap<AssetId, AssetKind>,
    domain_budget: &mut crate::budget::ColdDomainBudget,
) -> Result<ProjectDocumentPages> {
    if let Some(adapter) = adapter {
        domain_budget.prepare_environment(adapter.as_ref())?;
        domain_budget.work(asset.bytes.len() as u64)?;
        match adapter.encode_document_pages(asset.id, &asset.kind, &asset.bytes) {
            Ok(pages) => {
                let working = adapter.open_document_pages(asset.id, &asset.kind, &pages)?;
                for reference in working.referenced_assets() {
                    let kind = kinds
                        .get(&reference.asset)
                        .ok_or_else(|| invalid("initial document dependency is absent"))?;
                    if reference
                        .expected_kind
                        .as_ref()
                        .is_some_and(|expected| expected != kind)
                        || reference.pinned_revision.is_some()
                    {
                        return Err(invalid("initial document dependency kind or revision"));
                    }
                }
                return Ok(pages);
            }
            Err(error) if error.code == ProjectErrorCode::Unsupported && !main => {
                adapter.validate_document(&asset.bytes)?
            }
            Err(error) => return Err(error),
        }
    } else if main {
        return Err(unsupported("main document has no registered adapter"));
    }
    // Store validated or opaque initial resources without advertising a paged
    // author producer. Their bytes are never opened by a selected unrelated UI.
    let chunks = asset
        .bytes
        .chunks(PAGE_LIMIT as usize)
        .map(<[u8]>::to_vec)
        .collect::<Vec<_>>();
    let groups = if chunks.is_empty() {
        Vec::new()
    } else {
        vec![ProjectDocumentPageGroup {
            role: 0,
            first: [0; 16],
            last: [0; 16],
            chunks: chunks.into(),
        }]
    };
    Ok(ProjectDocumentPages { groups })
}

pub(super) fn requirement(
    project: ProjectId,
    asset: Option<AssetId>,
    capability: &str,
) -> Result<AuthorizationRequirement> {
    let scope = match asset {
        Some(asset) => db::asset_scope_for(project, asset),
        None => db::project_scope_for(project),
    }
    .map_err(|e| invalid(e.to_string()))?;
    Ok(AuthorizationRequirement {
        scope,
        capability: capability.parse().expect("static capability"),
    })
}

pub(super) fn authorize(
    policies: &PolicySet,
    principal: &PrincipalContext,
    required: &AuthorizationRequirement,
) -> Result<()> {
    let decision = policies.authorize(AuthorizationRequest::new(
        principal,
        &required.capability,
        &required.scope,
    ));
    if !decision.is_allowed() {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::PermissionDenied,
            format!(
                "permission denied for {} on {}",
                required.capability, required.scope
            ),
        ));
    }
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn folder_scan_reaches_assets_beyond_the_old_global_range_limit() {
    pollster::block_on(async {
        let project: ProjectId = SystemIdGenerator.generate();
        let publisher = ProjectPublisher::new(cell_storage::MemoryStorage::default());
        let mut segment = DocumentSegment::new(project, SystemIdGenerator.generate(), 0);
        let mut ids: Vec<AssetId> = (0..8193).map(|_| SystemIdGenerator.generate()).collect();
        ids.sort_unstable();
        let now = chrono::Utc::now();
        let mut entries = Vec::with_capacity(ids.len());
        for (index, id) in ids.into_iter().enumerate() {
            let record = AssetRecord {
                id,
                kind: AssetKind::Document,
                path: AssetPath::new(format!("content/asset-{index}")).unwrap(),
                display_name: format!("item-{index}"),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            };
            let metadata = segment
                .append_page(&encode_asset(project, &record).unwrap())
                .unwrap();
            // Folder validation never follows resource body references.
            entries.push(DocumentDirectoryEntry {
                asset: id,
                author_revision: 1,
                saved_revision: None,
                metadata,
                root: metadata,
            });
        }
        let root = append_directory(project, entries, &mut segment).unwrap();
        let context = OperationContext::default();
        segment.stage(&publisher, &context).await.unwrap();
        let reader = Reader::new(publisher.storage(), project, &context);
        let source = DocumentDirectorySource::Author(root);
        let folders = BTreeSet::from([AssetPath::new("content/folder").unwrap()]);
        let mut second = BTreeSet::from([AssetPath::new("content/other").unwrap()]);
        assert_eq!(
            validate_selected_folders(&reader, project, source, &[folders.clone(), second.clone()])
                .await
                .unwrap(),
            8193,
            "both folder projections must use exactly one traversal"
        );
        second.insert(AssetPath::new("content/asset-8192").unwrap());
        let err = validate_selected_folders(&reader, project, source, &[folders, second])
            .await
            .unwrap_err();
        assert_eq!(err.code, ProjectErrorCode::RecoveryRequired);
    });
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn sparse_metadata_import_exceeds_old_range_limit_without_rewriting_the_directory() {
    pollster::block_on(async {
        const EXISTING: usize = 8193;
        let project: ProjectId = SystemIdGenerator.generate();
        let publisher = ProjectPublisher::new(cell_storage::MemoryStorage::default());
        let namespace = crate::host::DOCUMENT_OWNER_NAMESPACE;
        let principal = crate::host::local_principal(project, namespace);
        let mut policies = PolicySet::new();
        crate::host::bootstrap_local_policy(project, &mut policies, &principal, namespace).unwrap();
        let mut manifest = ProjectManifest::new(project, "Sparse metadata");
        manifest.format = db::DOCUMENT_STORAGE_FORMAT.into();
        manifest.format_version = db::DOCUMENT_STORAGE_VERSION;
        let asset = |name: String| db::AssetImport {
            id: SystemIdGenerator.generate(),
            kind: AssetKind::Binary,
            path: AssetPath::new(name.as_str()).unwrap(),
            display_name: name,
            tags: Default::default(),
            message: String::new(),
            bytes: vec![17],
        };
        let initial = ProjectDocumentInitialState {
            main: None,
            assets: (0..EXISTING)
                .map(|i| asset(format!("Assets/item-{i}.bin")))
                .collect(),
        };
        // initialize places each entry in a different segment; even perfect
        // coalescing cannot turn these into fewer than EXISTING range reads.
        initialize(
            &publisher,
            manifest,
            initial,
            &[],
            policies,
            SystemIdGenerator.generate(),
        )
        .await
        .unwrap();
        let selected = select_mount(publisher.storage()).await.unwrap();
        let head = selected.head.clone();
        let session = open_session(
            publisher.into_storage(),
            ProjectAccessMode::ReadOnly,
            selected,
            None,
            Vec::new(),
        )
        .await
        .unwrap();
        let context = OperationContext::default();
        let reader = Reader::new(session.publisher.storage(), project, &context);
        let principal_command = SystemIdGenerator.generate();
        let mut delta = DocumentSegment::new(project, principal_command, 0);
        let mut next = Checkpoint::selected(&head);
        let mut reads = DocumentStorageReadBudget::new(64 << 20, 8192);
        let imported = asset("Assets/one-more.bin".to_owned());
        let expected = imported.id;
        let revision = SystemIdGenerator.generate();
        let (_, raw, inserted) = session
            .prepare_resource_import(
                &reader,
                &head,
                &mut next,
                vec![ProjectDocumentResourceImport {
                    asset: imported,
                    revision,
                    blobs: Vec::new(),
                }],
                &BTreeSet::new(),
                principal_command,
                &mut delta,
                &mut reads,
                &mut BTreeSet::new(),
            )
            .await
            .unwrap();
        assert_eq!(inserted.len(), 1);
        assert_eq!(next.author, next.saved);
        assert!(
            delta.inventory_entry().1 < (64 << 10),
            "writing one new row must not rebuild an 8K-entry directory"
        );
        assert!(
            reads.usage().range_attempts >= EXISTING as u32
                && reads.usage().range_attempts < (EXISTING + 1024) as u32,
            "sparse ranges remain observable and shared Author/Saved metadata is read once"
        );
        assert!(reads.usage().requested_bytes > EXISTING as u64);
        for segment in raw.into_iter().chain([delta]) {
            segment.stage(&session.publisher, &context).await.unwrap();
        }
        let selected = reader
            .lookup(
                DocumentDirectorySource::Saved(next.saved),
                expected,
                &mut reads,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(selected.saved_revision, Some(revision));
    });
}
