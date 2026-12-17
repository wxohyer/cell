//! 文档项目挂载选择、目录校验、会话打开、初始化构建与权限校验辅助。

use super::*;

pub(in super::super) struct SelectedMount {
    head: DocumentStorageHead,
    image: BlobId,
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
    folders: &BTreeSet<AssetPath>,
) -> Result<()> {
    // The format allows 65,536 assets. Use one bounded read window at a
    // time, not one range allowance shared by every asset in the project.
    // The strict cursor, enforced total row limit and per-window budgets
    // also bound total work on malformed or unusually sparse directories.
    const WINDOW: usize = 128;
    let folder_paths: BTreeSet<_> = folders
        .iter()
        .map(|folder| folder.as_str().to_owned())
        .collect();
    let mut parents: BTreeSet<_> = folder_paths
        .iter()
        .filter_map(|path| path.rsplit_once('/').map(|(parent, _)| parent))
        .filter(|parent| !folder_paths.contains(*parent))
        .collect();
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
        let metadata = reader.read_records(&records, PAGE_LIMIT, &mut budget).await?;
        for (row, bytes) in rows.into_iter().zip(metadata) {
            if after.is_some_and(|last| row.asset <= last) {
                return Err(damaged("document directory asset cursor did not advance"));
            }
            after = Some(row.asset);
            let asset = decode_asset(project, row.asset, &bytes)?;
            let path = asset.path.as_str();
            let prefix = format!("{path}/");
            if folder_paths.contains(path)
                || folder_paths
                    .range(prefix.clone()..)
                    .next()
                    .is_some_and(|folder| folder.starts_with(&prefix))
            {
                return Err(damaged("document directory conflicts with a resource path"));
            }
            for (offset, _) in path.match_indices('/') {
                parents.remove(&path[..offset]);
            }
        }
        if !full {
            break;
        }
    }
    if !parents.is_empty() {
        return Err(damaged("document directory parent is missing"));
    }
    Ok(())
}

pub(in super::super) async fn select_mount<S: AsyncStorage>(storage: &S) -> Result<SelectedMount> {
    let context = OperationContext::default();
    // The bounded decoder rejects unsupported projects before taking a writer lease.
    let (head, image) = read_selected_head(storage, &context).await?;
    let reader = Reader::new(storage, head.project, &context);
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
    for (manifest, source) in [
        (
            &metadata.manifest,
            if head.author_directory == head.saved_directory {
                DocumentDirectorySource::Saved(head.saved_directory)
            } else {
                DocumentDirectorySource::Author(head.author_directory)
            },
        ),
        (
            saved_manifest.as_ref(),
            DocumentDirectorySource::Saved(head.saved_directory),
        ),
    ]
    .into_iter()
    .take(
        if head.author_directory == head.saved_directory
            && head.project_metadata == head.saved_project_metadata
        {
            1
        } else {
            2
        },
    ) {
        let folders = manifest.document_folder_paths().map_err(damaged)?;
        if !folders.is_empty() {
            validate_selected_folders(&reader, head.project, source, &folders).await?;
        }
        if manifest.entrypoints.is_empty() {
            reader
                .verify_directory_root(source, &mut read_budget)
                .await?;
        }
        for asset in manifest
            .entrypoints
            .values()
            .copied()
            .collect::<BTreeSet<_>>()
        {
            if reader
                .lookup(source, asset, &mut read_budget)
                .await?
                .is_none()
            {
                return Err(damaged("entrypoint is absent from its selected directory"));
            }
        }
    }
    Ok(SelectedMount {
        head,
        image,
        metadata,
        saved_manifest,
        settled_commands: BTreeSet::new(),
        result_index: Arc::new(result_index),
        principal,
    })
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
        settled_commands,
        result_index,
        principal,
    } = selected;
    if (mode == ProjectAccessMode::Writable) != writer.is_some() {
        return Err(invalid("document access does not match its writer lease"));
    }
    if read_selected_head(&storage, &OperationContext::default())
        .await?
        .1
        != image
    {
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
    let mut domain_budget = crate::reference_format::Budget::cold();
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

pub(super) fn initial_pages(
    adapter: Option<&Arc<dyn ProjectDomainAdapter>>,
    asset: &db::AssetImport,
    main: bool,
    kinds: &std::collections::BTreeMap<AssetId, AssetKind>,
    domain_budget: &mut crate::reference_format::Budget,
) -> Result<ProjectDocumentPages> {
    if let Some(adapter) = adapter {
        crate::domain_preparation::prepare_environment(adapter.as_ref(), domain_budget)?;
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
            let metadata = segment.append_page(&encode_asset(project, &record).unwrap()).unwrap();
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
        let mut folders = BTreeSet::from([AssetPath::new("content/folder").unwrap()]);
        validate_selected_folders(&reader, project, source, &folders).await.unwrap();
        folders.insert(AssetPath::new("content/asset-8192").unwrap());
        let err = validate_selected_folders(&reader, project, source, &folders).await.unwrap_err();
        assert_eq!(err.code, ProjectErrorCode::RecoveryRequired);
    });
}
