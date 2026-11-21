//! Storage-neutral document project authority and its bounded publication lane.
use super::*;
use crate::document_storage::{
    DOCUMENT_PAGE_MAX_BYTES as PAGE_LIMIT, DocumentDirectorySource, DocumentStorageReadBudget,
    DocumentStorageReader,
    control::{DocumentPublication, DocumentStorageHead, read_selected_head},
    damaged,
    pages::{
        DocumentDirectoryChild, DocumentDirectoryEntry, DocumentDirectoryPage, DocumentRootPage,
        page_buffer, page_payload, push_record, read_field, read_record, validate_page_ref,
    },
    recovery::{Checkpoint, verify_committed_tail},
    segment::DocumentSegment,
    storage_read_error,
};
use crate::publication::{PROJECT_HEAD_PATH, ProjectPublisher};
use crate::{
    ProjectChange, ProjectDiff, ProjectDomainAdapter, ProjectHistoryState,
    ProjectReferenceWriterGuard, ProjectSessionErrorCode,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::{AuthorizationRequest, PolicySet, PrincipalContext};
use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath};
use db::{AssetKind, BlobId, DocumentStorageBootstrap, DocumentStorageRecordRef as Record};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

#[path = "document_session_pages.rs"]
mod pages;
use pages::*;

const OPEN_BYTES: u64 = 48 << 20;
const OPEN_RANGES: u32 = 2048;
const MAX_INITIAL_ASSETS: usize = 4096;
const MAX_INITIAL_BYTES: usize = 128 << 20;
const MAX_COMMAND_BYTES: usize = 1 << 20;

pub(super) type Result<T> = std::result::Result<T, ProjectCommandError>;
type PortResult<T> = std::result::Result<T, ProjectSessionPortError>;
type Reader<'a, S> = DocumentStorageReader<'a, S>;

pub(super) struct Session<S> {
    publisher: ProjectPublisher<S>,
    writer: Option<ProjectReferenceWriterGuard>,
    mode: ProjectAccessMode,
    metadata: ProjectMetadata,
    principal: PrincipalContext,
    session: ProjectEditSessionId,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    state: Mutex<State>,
    publishing: AtomicBool,
}

struct State {
    author: DocumentStorageHead,
    durable: DocumentStorageHead,
    durable_image: BlobId,
    opened: Option<Arc<Opened>>,
    saved_preview: Option<Arc<Opened>>,
    pending: Option<Arc<Publication>>,
    settled_commands: BTreeSet<ProjectCommandId>,
    publication_uncertain: bool,
}

#[derive(Clone)]
struct Opened {
    source: DocumentDirectoryEntry,
    asset: AssetRecord,
    adapter: Arc<dyn ProjectDomainAdapter>,
    locations: Vec<GroupLocation>,
    pages: ProjectDocumentPages,
    working: Arc<dyn ProjectDomainWorkingState>,
    dependencies: Vec<AuthorizationRequirement>,
    dirty: bool,
}

struct Publication {
    plan: DocumentPublication,
    saving: bool,
    command: ProjectCommandId,
}

pub(super) struct Prepared {
    baseline: ProjectDocumentBaseline,
    change: PreparedChange,
}

enum PreparedChange {
    Edit {
        publication: Arc<Publication>,
        opened: Arc<Opened>,
    },
    Save(Arc<Publication>),
    Noop,
}

struct Publishing<'a>(&'a AtomicBool);
impl Drop for Publishing<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn budget(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, message)
}

fn conflict(message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::RevisionConflict,
        "document session",
        message,
    )
}

fn busy() -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::Busy,
        "document publication",
        "previous document publication is pending",
    )
}

fn port(operation: &'static str, error: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command(operation, error.code, error.message)
}

pub(super) struct SelectedMount {
    head: DocumentStorageHead,
    image: BlobId,
    metadata: ProjectMetadata,
    principal: PrincipalContext,
}

impl SelectedMount {
    pub(super) fn project(&self) -> ProjectId {
        self.head.project
    }
}

pub(super) async fn select_mount<S: AsyncStorage>(
    storage: &S,
    host: &str,
) -> Result<SelectedMount> {
    let context = OperationContext::default();
    // The bounded decoder rejects unsupported projects before taking a writer lease.
    let (head, image) = read_selected_head(storage, &context).await?;
    let reader = Reader::new(storage, head.project, &context);
    let mut read_budget = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
    verify_committed_tail(&reader, &head, &mut read_budget).await?;
    let bytes = reader
        .read_record(head.project_metadata, PAGE_LIMIT, &mut read_budget)
        .await?;
    let metadata = ProjectMetadata::decode(head.project, &bytes)?;
    let principal = crate::host::local_principal(head.project, host);
    let scope = requirement(head.project, None, "project.view")?;
    authorize(&metadata.policies, &principal, &scope)?;
    Ok(SelectedMount {
        head,
        image,
        metadata,
        principal,
    })
}

pub(super) async fn open_session<S: AsyncStorage>(
    storage: S,
    mode: ProjectAccessMode,
    selected: SelectedMount,
    writer: Option<ProjectReferenceWriterGuard>,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
) -> Result<Session<S>> {
    let SelectedMount {
        head,
        image,
        metadata,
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
    Ok(Session {
        publisher: ProjectPublisher::new(storage),
        writer,
        mode,
        metadata,
        principal,
        domains,
        session: SystemIdGenerator.generate(),
        state: Mutex::new(State {
            author: head.clone(),
            durable: head,
            durable_image: image,
            opened: None,
            saved_preview: None,
            pending: None,
            settled_commands: BTreeSet::new(),
            publication_uncertain: false,
        }),
        publishing: AtomicBool::new(false),
    })
}

pub(super) fn validate_initial(initial: &ProjectDocumentInitialState) -> Result<()> {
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

pub(super) async fn initialize<S: AsyncStorage>(
    publisher: &ProjectPublisher<S>,
    manifest: ProjectManifest,
    initial: ProjectDocumentInitialState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    policies: PolicySet,
) -> Result<()> {
    let project = manifest.project_id;
    let context = OperationContext::default();
    let command = SystemIdGenerator.generate();
    let metadata = ProjectMetadata { manifest, policies };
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

fn initial_pages(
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

fn requirement(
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

fn authorize(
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

impl<S: AsyncStorage> Session<S> {
    fn project(&self) -> ProjectId {
        self.metadata.manifest.project_id
    }

    fn lock(&self) -> PortResult<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::FaultedSession,
                "document session",
                "author state lock poisoned",
            )
        })
    }

    fn check(&self, scope: &AuthorizationRequirement) -> PortResult<()> {
        authorize(&self.metadata.policies, &self.principal, scope)
            .map_err(|error| port("authorize document", error))
    }

    fn check_asset(&self, asset: AssetId, capability: &str) -> PortResult<()> {
        let scope = requirement(self.project(), Some(asset), capability)
            .map_err(|error| port("authorize document", error))?;
        self.check(&scope)
    }

    fn writer(&self) -> PortResult<&ProjectReferenceWriterGuard> {
        let guard = self.writer.as_ref().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::ReadOnly,
                "document command",
                "the session is read only",
            )
        })?;
        guard
            .check(self.project())
            .map_err(|error| port("check document writer", error))?;
        Ok(guard)
    }

    fn baseline(
        &self,
        project_sequence: u64,
        asset: AssetId,
        document_revision: u64,
        saved: bool,
    ) -> ProjectDocumentBaseline {
        ProjectDocumentBaseline {
            project: self.project(),
            asset,
            session: self.session,
            project_revision: ProjectRevision::new(project_sequence),
            document_revision,
            saved,
        }
    }

    fn check_baseline(&self, baseline: ProjectDocumentBaseline, state: &State) -> PortResult<()> {
        let opened = if baseline.saved {
            state.saved_preview.as_ref()
        } else {
            state.opened.as_ref()
        };
        if baseline.project != self.project()
            || baseline.session != self.session
            || baseline.project_revision.value() != state.author.sequence
            || opened.is_none_or(|opened| {
                opened.asset.id != baseline.asset
                    || opened.source.author_revision != baseline.document_revision
            })
        {
            return Err(conflict("the document session or author revision changed"));
        }
        Ok(())
    }

    fn snapshot(&self, opened: &Opened, sequence: u64, saved: bool) -> ProjectDocumentSnapshot {
        ProjectDocumentSnapshot {
            asset: opened.asset.clone(),
            baseline: self.baseline(
                sequence,
                opened.asset.id,
                opened.source.author_revision,
                saved,
            ),
            working: Arc::clone(&opened.working),
            dirty: opened.dirty,
        }
    }

    async fn verify_image(&self, expected: BlobId, context: &OperationContext) -> PortResult<()> {
        let (_, actual) = read_selected_head(self.publisher.storage(), context)
            .await
            .map_err(|error| port("verify document HEAD", error))?;
        if actual != expected {
            return Err(conflict("the on-disk document HEAD changed"));
        }
        Ok(())
    }

    async fn open_selected(
        &self,
        asset: AssetId,
        saved: bool,
    ) -> PortResult<ProjectDocumentSnapshot> {
        self.authorize_project_view()?;
        self.check_asset(asset, "asset.view")?;
        let context = OperationContext::default();
        let (head, image, cached, preview) = {
            let state = self.lock()?;
            let cached = state
                .opened
                .as_ref()
                .filter(|doc| !saved && doc.asset.id == asset)
                .cloned();
            if cached.is_none() && state.pending.is_some() {
                return Err(busy());
            }
            let preview = state
                .saved_preview
                .as_ref()
                .filter(|doc| {
                    doc.asset.id == asset
                        && (saved
                            || (state.author.author_directory == state.author.saved_directory
                                && state.author.project_metadata
                                    == state.author.saved_project_metadata))
                })
                .cloned();
            (state.author.clone(), state.durable_image, cached, preview)
        };
        if let Some(cached) = cached {
            for dependency in &cached.dependencies {
                self.check(dependency)?;
            }
            let state = self.lock()?;
            if state.author != head
                || !state
                    .opened
                    .as_ref()
                    .is_some_and(|opened| Arc::ptr_eq(opened, &cached))
            {
                return Err(conflict("document changed during view authorization"));
            }
            return Ok(self.snapshot(&cached, head.sequence, false));
        }
        self.verify_image(image, &context).await?;
        let opened = if let Some(preview) = preview {
            // A clean author root may reuse the same verified Saved body after
            // the exact on-disk generation and current permission checks.
            for dependency in &preview.dependencies {
                self.check(dependency)?;
            }
            preview
        } else {
            let reader = Reader::new(self.publisher.storage(), self.project(), &context);
            let mut limit = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
            Arc::new(
                self.read_document(&reader, &head, asset, saved, &mut limit)
                    .await
                    .map_err(|error| port("open selected document", error))?,
            )
        };
        self.verify_image(image, &context).await?;
        let snapshot = self.snapshot(&opened, head.sequence, saved);
        let mut state = self.lock()?;
        if state.author != head || state.durable_image != image {
            return Err(conflict("document state changed during open"));
        }
        if saved {
            state.saved_preview = Some(opened);
        } else {
            state.opened = Some(opened);
            state.saved_preview = None;
        }
        Ok(snapshot)
    }

    async fn read_document(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        asset: AssetId,
        saved: bool,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<Opened> {
        let saved_entry = reader
            .lookup(
                DocumentDirectorySource::Saved(head.saved_directory),
                asset,
                limit,
            )
            .await?;
        let entry = if saved || head.author_directory == head.saved_directory {
            saved_entry
        } else {
            reader
                .lookup(
                    DocumentDirectorySource::Author(head.author_directory),
                    asset,
                    limit,
                )
                .await?
        }
        .ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::TargetNotFound,
                "document is absent from the selected directory",
            )
        })?;
        let bytes = reader
            .read_record(entry.metadata, PAGE_LIMIT, limit)
            .await?;
        let mut metadata = decode_asset(self.project(), asset, &bytes)?;
        metadata.current_revision = saved_entry.and_then(|entry| entry.saved_revision);
        let adapter = self
            .domains
            .iter()
            .find(|adapter| adapter.supports(&metadata.kind))
            .cloned()
            .ok_or_else(|| unsupported("no domain adapter for the selected document"))?;
        let root = reader.read_document_root(entry, limit).await?;
        let (locations, pages) =
            read_groups(reader, self.project(), asset, root.first_page, limit).await?;
        let mut domain_budget = crate::reference_format::Budget::cold();
        crate::domain_preparation::prepare_environment(adapter.as_ref(), &mut domain_budget)?;
        let supplied = limit.usage().requested_bytes;
        domain_budget.work(supplied)?;
        domain_budget.resident(supplied)?;
        let working = adapter.open_document_pages(asset, &metadata.kind, &pages)?;
        let dependencies = self
            .check_dependencies(reader, head, &working, limit)
            .await?;
        Ok(Opened {
            source: entry,
            asset: metadata,
            adapter,
            locations,
            pages,
            working,
            dependencies,
            dirty: !saved && saved_entry.is_none_or(|saved| saved.root != entry.root),
        })
    }

    fn query_selected(
        &self,
        baseline: ProjectDocumentBaseline,
        query: &crate::ProjectDomainQuery,
        projection: Option<&crate::ProjectDomainProjection>,
    ) -> PortResult<crate::domain_query::DomainQueryResult> {
        self.authorize_document_view(baseline)?;
        let opened = {
            let state = self.lock()?;
            self.check_baseline(baseline, &state)?;
            if baseline.saved {
                return Err(conflict(
                    "saved preview has no resident author query source",
                ));
            }
            state
                .opened
                .clone()
                .ok_or_else(|| conflict("query document has no resident author source"))?
        };
        let result = crate::domain_query::query_selected_document(
            opened.adapter.as_ref(),
            opened.working.as_ref(),
            baseline,
            opened.source.root.digest,
            opened.dirty,
            self.authorize_document_edit(baseline).is_err(),
            query,
            projection,
        )
        .map_err(|error| port("query selected document", error))?;
        self.authorize_document_view(baseline)?;
        Ok(result)
    }

    async fn check_dependencies(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        working: &Arc<dyn ProjectDomainWorkingState>,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<AuthorizationRequirement>> {
        let mut seen = BTreeSet::new();
        for reference in working.referenced_assets() {
            let scope = requirement(self.project(), Some(reference.asset), "asset.view")?;
            authorize(&self.metadata.policies, &self.principal, &scope)?;
            let entry = reader
                .lookup(
                    DocumentDirectorySource::Saved(head.saved_directory),
                    reference.asset,
                    limit,
                )
                .await?
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::TargetNotFound,
                        "a selected document dependency is absent",
                    )
                })?;
            if reference.pinned_revision.is_some()
                && reference.pinned_revision != entry.saved_revision
            {
                return Err(unsupported(
                    "the selected dependency revision has no retained descriptor",
                ));
            }
            let bytes = reader
                .read_record(entry.metadata, PAGE_LIMIT, limit)
                .await?;
            let record = decode_asset(self.project(), reference.asset, &bytes)?;
            if reference
                .expected_kind
                .as_ref()
                .is_some_and(|kind| *kind != record.kind)
            {
                return Err(invalid("document dependency kind mismatch"));
            }
            seen.insert(scope);
        }
        Ok(seen.into_iter().collect())
    }

    async fn prepare(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> PortResult<ProjectDocumentPreparedCommand> {
        self.authorize_document_edit(baseline)?;
        let (opened, head, image) = {
            let state = self.lock()?;
            self.check_baseline(baseline, &state)?;
            if state.pending.is_some() {
                return Err(busy());
            }
            check_command(&state, command_id)?;
            let opened = state
                .opened
                .clone()
                .ok_or_else(|| conflict("open the document before preparation"))?;
            (opened, state.author.clone(), state.durable_image)
        };
        let context = OperationContext::default();
        self.verify_image(image, &context).await?;
        let binding_bytes = serde_json::to_vec(&(command_id, baseline, &self.principal, &command))
            .map_err(|error| port("encode document command", invalid(error.to_string())))?;
        if binding_bytes.len() > MAX_COMMAND_BYTES {
            return Err(port(
                "encode document command",
                budget("document command is too large"),
            ));
        }
        let binding = BlobId::for_bytes(&binding_bytes);
        let mut requirements = BTreeSet::from_iter(opened.dependencies.iter().cloned());
        let changes = command_requirements(self.project(), baseline.asset, &command)
            .map_err(|error| port("authorize document command", error))?;
        for required in changes {
            self.check(&required)?;
            requirements.insert(required);
        }
        let command = EditPreparation {
            context: &context,
            baseline,
            command,
            command_id,
            binding,
            head,
            image,
            opened,
        };
        let (change, changes) = self
            .prepare_change(command)
            .await
            .map_err(|error| port("prepare document command", error))?;
        Ok(ProjectDocumentPreparedCommand {
            preview: ProjectCommandPreview {
                command_id,
                expected_revision: baseline.project_revision,
                affected_assets: if changes.is_empty() {
                    Vec::new()
                } else {
                    vec![baseline.asset]
                },
                changes,
                semantic_mapping: Vec::new(),
                imported_assets: Default::default(),
            },
            requirements: requirements.into_iter().collect(),
            body: Prepared { change, baseline },
        })
    }

    async fn prepare_change(
        &self,
        input: EditPreparation<'_>,
    ) -> Result<(PreparedChange, Vec<ProjectChange>)> {
        let EditPreparation {
            context,
            baseline,
            command,
            command_id,
            binding,
            head,
            image,
            opened,
        } = input;
        let mut next = Checkpoint::selected(&head);
        let mut segment = DocumentSegment::new(self.project(), SystemIdGenerator.generate(), 0);
        let (edit, changes) = match command {
            ProjectCommand::ApplySemanticAction { asset, request } => {
                if request.dry_run {
                    return Err(invalid("use command preparation for a document dry run"));
                }
                if request
                    .expected_revision
                    .is_some_and(|revision| revision != baseline.document_revision)
                {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        "semantic request revision differs from the document baseline",
                    ));
                }
                crate::validate_domain_request(
                    &opened.adapter.document_operation_schema()?,
                    &request,
                )?;
                let change = opened.adapter.prepare_document_page_edit(
                    asset,
                    baseline.document_revision,
                    &opened.working,
                    &opened.pages,
                    &request,
                )?;
                let Some((index, group)) = change.replacement else {
                    if !Arc::ptr_eq(&opened.working, &change.candidate)
                        || !change.result.diff.changes.is_empty()
                        || !change.result.reverse_diff.changes.is_empty()
                    {
                        return Err(invalid("invalid paged no-op proof"));
                    }
                    return Ok((PreparedChange::Noop, Vec::new()));
                };
                if change.result.diff.changes.is_empty()
                    || change.result.reverse_diff.changes.is_empty()
                    || change.candidate.schema() != opened.working.schema()
                    || change.candidate.referenced_assets() != opened.working.referenced_assets()
                {
                    return Err(unsupported(
                        "paged edit must preserve the dependency set and produce complete changes",
                    ));
                }
                let mut locations = opened.locations.clone();
                let selected = locations
                    .get_mut(index)
                    .filter(|source| source.same_keys(&group))
                    .ok_or_else(|| invalid("paged replacement changes the group key"))?;
                *selected = GroupLocation::append(&group, &mut segment)?;
                let first_page = append_index(self.project(), asset, &locations, &mut segment)?;
                let author_revision = baseline
                    .document_revision
                    .checked_add(1)
                    .ok_or_else(|| invalid("document revision exhausted"))?;
                let root = segment.append_page(
                    &DocumentRootPage {
                        asset,
                        author_revision,
                        first_page,
                    }
                    .encode(self.project())?,
                )?;
                let source = DocumentDirectoryEntry {
                    author_revision,
                    // The id identifies this immutable root when it becomes Saved.
                    saved_revision: Some(SystemIdGenerator.generate()),
                    root,
                    ..opened.source
                };
                let reader = Reader::new(self.publisher.storage(), self.project(), context);
                let mut budget = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
                next.author = reader
                    .replace_author_entry(
                        head.author_directory,
                        opened.source,
                        source,
                        &mut segment,
                        &mut budget,
                    )
                    .await?;
                let mut groups = opened.pages.groups.clone();
                groups[index] = group;
                let projected = Arc::new(Opened {
                    source,
                    asset: opened.asset.clone(),
                    adapter: Arc::clone(&opened.adapter),
                    locations,
                    pages: ProjectDocumentPages { groups },
                    working: change.candidate,
                    dependencies: opened.dependencies.clone(),
                    dirty: true,
                });
                let changes = vec![
                    ProjectChange::Semantic {
                        asset,
                        diff: change.result.diff,
                        before_author_revision: Some(baseline.document_revision),
                        after_author_revision: Some(author_revision),
                    },
                    ProjectChange::WorkingCopyChanged { asset, dirty: true },
                ];
                (Some(projected), changes)
            }
            ProjectCommand::SaveAll => {
                if head.author_directory == head.saved_directory
                    && head.project_metadata == head.saved_project_metadata
                {
                    return Ok((PreparedChange::Noop, Vec::new()));
                }
                let reader = Reader::new(self.publisher.storage(), self.project(), context);
                let mut budget = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
                if !opened.dirty
                    || head.project_metadata != head.saved_project_metadata
                    || !reader
                        .author_change_isolated(
                            head.author_directory,
                            head.saved_directory,
                            opened.source,
                            &mut budget,
                        )
                        .await?
                {
                    return Err(unsupported(
                        "save requires all unsaved changes to belong to the selected document",
                    ));
                }
                next.saved = next.author;
                next.saved_metadata = next.metadata;
                next.saved_through = next
                    .sequence
                    .checked_add(1)
                    .ok_or_else(|| invalid("document sequence exhausted"))?;
                let changes = vec![
                    ProjectChange::ResourceSavedSelectionChanged {
                        before: head.saved_directory.digest,
                        after: next.saved.digest,
                    },
                    ProjectChange::AssetRevisionChanged {
                        asset: baseline.asset,
                        before: opened.asset.current_revision,
                        after: opened.source.saved_revision,
                    },
                    ProjectChange::WorkingCopyChanged {
                        asset: baseline.asset,
                        dirty: false,
                    },
                ];
                (None, changes)
            }
            _ => return Err(unsupported("operation has no document-addressed producer")),
        };
        next.sequence = next
            .sequence
            .checked_add(1)
            .ok_or_else(|| invalid("document sequence exhausted"))?;
        let plan = DocumentPublication::prepare(&head, image, next, command_id, binding, segment)?;
        let publication = Arc::new(Publication {
            plan,
            command: command_id,
            saving: edit.is_none(),
        });
        let prepared = match edit {
            Some(opened) => PreparedChange::Edit {
                publication,
                opened,
            },
            None => PreparedChange::Save(publication),
        };
        Ok((prepared, changes))
    }

    async fn apply(
        &self,
        prepared: ProjectDocumentPreparedCommand,
    ) -> PortResult<ProjectDocumentCommandReceipt> {
        let ProjectDocumentPreparedCommand {
            preview,
            requirements,
            body: Prepared { baseline, change },
        } = prepared;
        self.authorize_document_edit(baseline)?;
        for required in &requirements {
            self.check(required)?;
        }
        let image = self.lock()?.durable_image;
        self.verify_image(image, &OperationContext::default())
            .await?;
        let (save, result_baseline) = {
            let mut state = self.lock()?;
            self.check_baseline(baseline, &state)?;
            check_command(&state, preview.command_id)?;
            let result = match change {
                PreparedChange::Noop if state.pending.is_none() => (false, baseline),
                PreparedChange::Edit {
                    publication,
                    opened,
                } if state.pending.is_none() => {
                    state.author = publication.plan.target().clone();
                    let accepted = self.baseline(
                        state.author.sequence,
                        baseline.asset,
                        opened.source.author_revision,
                        false,
                    );
                    state.opened = Some(opened);
                    state.pending = Some(publication);
                    (false, accepted)
                }
                PreparedChange::Save(publication) if state.pending.is_none() => {
                    let committed = self.baseline(
                        publication.plan.target().sequence,
                        baseline.asset,
                        baseline.document_revision,
                        false,
                    );
                    state.pending = Some(publication);
                    (true, committed)
                }
                _ => return Err(busy()),
            };
            state.settled_commands.insert(preview.command_id);
            result
        };
        if save {
            self.flush().await?;
        }
        let history = ProjectHistoryState::default();
        let status = if save {
            crate::ProjectCommandStatus::Applied
        } else if preview.changes.is_empty() {
            crate::ProjectCommandStatus::Validated
        } else {
            crate::ProjectCommandStatus::AcceptedInSession
        };
        Ok(ProjectDocumentCommandReceipt {
            baseline: result_baseline,
            result: ProjectCommandResult {
                command_id: preview.command_id,
                status,
                revision: result_baseline.project_revision,
                diff: ProjectDiff {
                    from_revision: baseline.project_revision,
                    to_revision: result_baseline.project_revision,
                    changes: preview.changes,
                    history,
                },
                history,
                diagnostics: Vec::new(),
            },
        })
    }

    async fn flush(&self) -> PortResult<u64> {
        let writer = self.writer()?;
        if self
            .publishing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(busy());
        }
        let _lane = Publishing(&self.publishing);
        let pending = {
            let mut state = self.lock()?;
            let Some(pending) = state.pending.clone() else {
                return Ok(state.durable.sequence);
            };
            state.publication_uncertain = true;
            pending
        };
        let context = OperationContext::default();
        let image = pending
            .plan
            .install(&self.publisher, writer, &context)
            .await
            .map_err(|error| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RecoveryRequired,
                    "publish original document command",
                    format!("{}: {error}", pending.command),
                )
            })?;
        let mut state = self.lock()?;
        state.durable = pending.plan.target().clone();
        state.durable_image = image;
        if pending.saving {
            state.author = state.durable.clone();
            // HEAD selects the same immutable root; keep the accepted working
            // tree and its page bytes while updating its exact saved identity.
            if let Some(opened) = state.opened.as_mut() {
                let opened = Arc::make_mut(opened);
                opened.asset.current_revision = opened.source.saved_revision;
                opened.dirty = false;
            }
        }
        state.pending = None;
        state.saved_preview = None;
        state.publication_uncertain = false;
        Ok(state.durable.sequence)
    }
}

struct EditPreparation<'a> {
    context: &'a OperationContext,
    baseline: ProjectDocumentBaseline,
    command: ProjectCommand,
    command_id: ProjectCommandId,
    binding: BlobId,
    head: DocumentStorageHead,
    image: BlobId,
    opened: Arc<Opened>,
}

fn command_requirements(
    project: ProjectId,
    asset: AssetId,
    command: &ProjectCommand,
) -> Result<Vec<AuthorizationRequirement>> {
    let mut requirements = vec![
        requirement(project, None, "project.view")?,
        requirement(project, Some(asset), "asset.view")?,
    ];
    match command {
        ProjectCommand::ApplySemanticAction { asset: target, .. } if *target == asset => {
            requirements.push(requirement(project, Some(asset), "project.domain.edit")?);
        }
        ProjectCommand::ApplySemanticAction { .. } => {
            return Err(invalid("command asset differs from the selected document"));
        }
        ProjectCommand::SaveAll => {
            requirements.push(requirement(project, None, "project.domain.commit")?);
            requirements.push(requirement(project, Some(asset), "project.domain.commit")?);
        }
        _ => return Err(unsupported("operation has no document-addressed producer")),
    }
    Ok(requirements)
}

fn check_command(state: &State, id: ProjectCommandId) -> PortResult<()> {
    if state
        .pending
        .as_ref()
        .is_some_and(|pending| pending.command == id)
    {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::RecoveryRequired,
            "document command",
            "the original command is awaiting publication",
        ));
    }
    if state.settled_commands.contains(&id) {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::ResultDetailsExpired,
            "document command",
            "the original command is already settled",
        ));
    }
    if state.settled_commands.len() >= 4096 {
        return Err(port(
            "document command",
            budget("document session command identity budget exceeded"),
        ));
    }
    Ok(())
}

impl<S: AsyncStorage> ProjectDocumentSessionPort for Session<S> {
    fn manifest(&self) -> &ProjectManifest {
        &self.metadata.manifest
    }

    fn access_mode(&self) -> ProjectAccessMode {
        self.mode
    }

    fn current_revision(&self) -> PortResult<ProjectRevision> {
        Ok(ProjectRevision::new(self.lock()?.author.sequence))
    }

    fn state(&self) -> PortResult<ProjectDocumentSessionState> {
        let state = self.lock()?;
        Ok(ProjectDocumentSessionState {
            author: state.author.sequence,
            recovery_synced: state.durable.sequence,
            saved_through: state.durable.saved_through,
            dirty: state.author.author_directory != state.durable.saved_directory
                || state.author.project_metadata != state.durable.saved_project_metadata,
            save_in_flight: state.pending.as_ref().is_some_and(|pending| pending.saving),
            publication_uncertain: state.publication_uncertain
                && !self.publishing.load(Ordering::Acquire),
        })
    }

    fn authorize_project_view(&self) -> PortResult<()> {
        let required = requirement(self.project(), None, "project.view")
            .map_err(|error| port("authorize project view", error))?;
        self.check(&required)
    }

    fn authorize_document_view(&self, baseline: ProjectDocumentBaseline) -> PortResult<()> {
        self.authorize_project_view()?;
        self.check_asset(baseline.asset, "asset.view")?;
        let state = self.lock()?;
        self.check_baseline(baseline, &state)?;
        let opened = if baseline.saved {
            state.saved_preview.as_ref()
        } else {
            state.opened.as_ref()
        };
        if let Some(opened) = opened {
            for dependency in &opened.dependencies {
                self.check(dependency)?;
            }
        }
        Ok(())
    }

    fn authorize_document_edit(&self, baseline: ProjectDocumentBaseline) -> PortResult<()> {
        if baseline.saved {
            return Err(conflict("saved preview cannot authorize an author command"));
        }
        self.writer()?;
        self.authorize_document_view(baseline)?;
        self.check_asset(baseline.asset, "project.domain.edit")
    }

    fn recheck_saved_document(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            if !baseline.saved {
                return Err(conflict("document baseline is not a saved preview"));
            }
            self.authorize_document_view(baseline)?;
            let expected = self.lock()?.durable_image;
            self.verify_image(expected, &OperationContext::default())
                .await
        })
    }

    fn current_open_document(&self, asset: AssetId) -> PortResult<ProjectDocumentSnapshot> {
        self.authorize_project_view()?;
        self.check_asset(asset, "asset.view")?;
        let state = self.lock()?;
        let opened = state
            .opened
            .as_ref()
            .filter(|doc| doc.asset.id == asset)
            .ok_or_else(|| conflict("document has no resident author projection"))?;
        for dependency in &opened.dependencies {
            self.check(dependency)?;
        }
        Ok(self.snapshot(opened, state.author.sequence, false))
    }

    fn open_document(&self, asset: AssetId) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot> {
        Box::pin(self.open_selected(asset, false))
    }

    fn open_saved_document(
        &self,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot> {
        Box::pin(self.open_selected(asset, true))
    }

    fn query_document(
        &self,
        baseline: ProjectDocumentBaseline,
        query: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView> {
        Box::pin(async move {
            match self.query_selected(baseline, &query, None)? {
                crate::domain_query::DomainQueryResult::Full(view) => Ok(view),
                crate::domain_query::DomainQueryResult::Projected(_) => {
                    unreachable!("full query selected")
                }
            }
        })
    }

    fn query_projected_document(
        &self,
        baseline: ProjectDocumentBaseline,
        query: crate::ProjectDomainQuery,
        projection: crate::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainProjectedView> {
        Box::pin(async move {
            match self.query_selected(baseline, &query, Some(&projection))? {
                crate::domain_query::DomainQueryResult::Projected(view) => Ok(view),
                crate::domain_query::DomainQueryResult::Full(_) => {
                    unreachable!("projected query selected")
                }
            }
        })
    }

    fn prepare_document_command(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, ProjectDocumentPreparedCommand> {
        Box::pin(self.prepare(baseline, command_id, command))
    }

    fn apply_prepared_document_command(
        &self,
        plan: ProjectDocumentPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandReceipt> {
        Box::pin(self.apply(plan))
    }

    fn flush_document_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        Box::pin(self.flush())
    }

    fn save_document_project(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandReceipt> {
        Box::pin(async move {
            self.flush().await?;
            let plan = self
                .prepare(baseline, command_id, ProjectCommand::SaveAll)
                .await?;
            self.apply(plan).await
        })
    }
}
