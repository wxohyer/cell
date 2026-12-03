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
    results::{ResultIndex, read_result_index},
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
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "document_session_gc_native.rs"]
pub(super) mod gc_native;
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "document_session_gc_roots.rs"]
mod gc_roots;
#[path = "document_session_pages.rs"]
mod pages;
use pages::*;

#[path = "document_project_commands.rs"]
mod project_commands;
pub(crate) use project_commands::PreparedProjectDocumentCommand;
#[path = "document_session_resource_import.rs"]
mod resource_import;
#[path = "document_session_resources.rs"]
mod resources;
#[path = "document_session_results.rs"]
mod results;
#[cfg(not(target_arch = "wasm32"))]
#[path = "document_session_upgrade.rs"]
pub(crate) mod upgrade;

const OPEN_BYTES: u64 = 48 << 20;
const OPEN_RANGES: u32 = 2048;
const MAX_INITIAL_ASSETS: usize = 65536;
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
    state: Arc<Mutex<State>>,
    raw_layout_cache: Mutex<Option<resources::CachedRawLayout>>,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    maintenance: Option<gc_native::Maintenance>,
    publishing: Arc<AtomicBool>,
}

struct State {
    author: DocumentStorageHead,
    durable: DocumentStorageHead,
    author_manifest: Arc<ProjectManifest>,
    saved_manifest: Arc<ProjectManifest>,
    durable_image: BlobId,
    opened: BTreeMap<AssetId, DocumentViews>,
    next_view: u64,
    saved_preview: Option<Arc<Opened>>,
    pending: Option<Arc<Publication>>,
    settled_commands: BTreeSet<ProjectCommandId>,
    result_index: Arc<ResultIndex>,
    publication_uncertain: bool,
}

#[derive(Clone)]
struct Opened {
    source: DocumentDirectoryEntry,
    asset: AssetRecord,
    adapter: Arc<dyn ProjectDomainAdapter>,
    body: EditablePages,
    working: Arc<dyn ProjectDomainWorkingState>,
    dependencies: Vec<AuthorizationRequirement>,
    dirty: bool,
}

#[derive(Clone)]
enum EditablePages {
    Stored(Arc<PageBody>),
    // Imported content is projected to domain pages on open. Its durable root
    // stays intact until the first effective author command is published.
    Imported(ProjectDocumentPages),
}

impl EditablePages {
    fn pages(&self) -> &ProjectDocumentPages {
        match self {
            Self::Stored(body) => &body.pages,
            Self::Imported(pages) => pages,
        }
    }

    fn for_edit(
        &self,
        project: ProjectId,
        asset: AssetId,
        segment: &mut DocumentSegment,
    ) -> Result<Arc<PageBody>> {
        match self {
            Self::Stored(body) => Ok(Arc::clone(body)),
            Self::Imported(pages) => {
                let locations = pages
                    .groups
                    .iter()
                    .map(|group| GroupLocation::append(group, segment))
                    .collect::<Result<Vec<_>>>()?;
                let index = append_index(project, asset, &locations, segment)?;
                Ok(Arc::new(PageBody {
                    index,
                    locations,
                    pages: pages.clone(),
                }))
            }
        }
    }
}

struct DocumentViews {
    opened: Arc<Opened>,
    views: BTreeSet<u64>,
    default_view: Option<u64>,
    history: DocumentHistory,
}

const HISTORY_STEPS: usize = 100;
const HISTORY_BYTES: usize = 128 << 20;

#[derive(Default, Clone)]
struct DocumentHistory {
    steps: VecDeque<Arc<HistoryStep>>,
    cursor: usize,
    retained: HistoryCharge,
}

struct HistoryStep {
    before: Arc<PageBody>,
    after: Arc<PageBody>,
    forward: Box<[u8]>,
    reverse: Box<[u8]>,
    charge: HistoryCharge,
}

#[derive(Default, Clone, Copy)]
struct HistoryCharge {
    memory: usize,
    pinned: usize,
}
impl HistoryCharge {
    fn admits(self, more: Self) -> bool {
        self.memory.saturating_add(more.memory) <= HISTORY_BYTES
            && self.pinned.saturating_add(more.pinned) <= HISTORY_BYTES
    }
    fn release(&mut self, charge: Self) {
        self.memory -= charge.memory;
        self.pinned -= charge.pinned;
    }
}

enum HistoryChange {
    Push(Arc<HistoryStep>),
    Undo,
    Redo,
}

impl DocumentHistory {
    fn state(&self) -> ProjectHistoryState {
        ProjectHistoryState {
            can_undo: self.cursor > 0,
            can_redo: self.cursor < self.steps.len(),
            undo_len: self.cursor,
            redo_len: self.steps.len() - self.cursor,
        }
    }

    fn select(&self, undo: bool) -> Result<Arc<HistoryStep>> {
        let index = if undo {
            self.cursor.checked_sub(1)
        } else {
            Some(self.cursor)
        };
        index
            .and_then(|i| self.steps.get(i))
            .cloned()
            .ok_or_else(|| {
                invalid(if undo {
                    "document has no undo entry"
                } else {
                    "document has no redo entry"
                })
            })
    }

    fn apply(&mut self, change: HistoryChange) {
        match change {
            HistoryChange::Undo => self.cursor -= 1,
            HistoryChange::Redo => self.cursor += 1,
            HistoryChange::Push(step) => {
                while self.steps.len() > self.cursor {
                    self.retained.release(self.steps.pop_back().unwrap().charge);
                }
                while self.steps.len() == HISTORY_STEPS || !self.retained.admits(step.charge) {
                    self.retained
                        .release(self.steps.pop_front().unwrap().charge);
                }
                self.retained.memory += step.charge.memory;
                self.retained.pinned += step.charge.pinned;
                self.steps.push_back(step);
                self.cursor = self.steps.len();
            }
        }
    }
}

struct Publication {
    relocating: bool,
    plan: DocumentPublication,
    created: Option<Arc<Opened>>,
    saving: bool,
    command: ProjectCommandId,
    ticket: Option<ProjectDocumentCommandTicket>,
    result_index: Arc<ResultIndex>,
}

pub(super) struct Prepared {
    baseline: ProjectDocumentBaseline,
    ticket: ProjectDocumentCommandTicket,
    change: PreparedChange,
}

struct FrozenMutation {
    head: DocumentStorageHead,
    image: BlobId,
    next: Checkpoint,
    segment: DocumentSegment,
}

enum PreparedChange {
    Edit {
        frozen: FrozenMutation,
        opened: Arc<Opened>,
        history: HistoryChange,
    },
    Save(FrozenMutation),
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
    saved_manifest: Arc<ProjectManifest>,
    settled_commands: BTreeSet<ProjectCommandId>,
    result_index: Arc<ResultIndex>,
    principal: PrincipalContext,
}

impl SelectedMount {
    pub(super) fn project(&self) -> ProjectId {
        self.head.project
    }
}

async fn validate_selected_folders<S: AsyncStorage>(
    reader: &Reader<'_, S>,
    project: ProjectId,
    source: DocumentDirectorySource,
    folders: &BTreeSet<AssetPath>,
) -> Result<()> {
    let mut budget = DocumentStorageReadBudget::new(64 << 20, 8192);
    let rows = reader
        .directory_entries(
            source,
            None,
            crate::document_storage::DIRECTORY_MAX_ASSETS,
            &mut budget,
        )
        .await?;
    let mut parents: BTreeSet<_> = folders
        .iter()
        .filter_map(|folder| folder.as_str().rsplit_once('/').map(|(parent, _)| parent))
        .filter(|parent| !folders.iter().any(|folder| folder.as_str() == *parent))
        .collect();
    let folder_paths: BTreeSet<_> = folders
        .iter()
        .map(|folder| folder.as_str().to_owned())
        .collect();
    for row in rows {
        let bytes = reader
            .read_record(row.metadata, PAGE_LIMIT, &mut budget)
            .await?;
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
    if !parents.is_empty() {
        return Err(damaged("document directory parent is missing"));
    }
    Ok(())
}

pub(super) async fn select_mount<S: AsyncStorage>(storage: &S) -> Result<SelectedMount> {
    let context = OperationContext::default();
    // The bounded decoder rejects unsupported projects before taking a writer lease.
    let (head, image) = read_selected_head(storage, &context).await?;
    let reader = Reader::new(storage, head.project, &context);
    let mut read_budget = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
    let committed_commands = verify_committed_tail(&reader, &head, &mut read_budget).await?;
    let bytes = reader
        .read_record(head.project_metadata, PAGE_LIMIT, &mut read_budget)
        .await?;
    let metadata = ProjectMetadata::decode(head.project, &bytes)?;
    let principal =
        crate::host::local_principal(head.project, crate::host::DOCUMENT_OWNER_NAMESPACE);
    let scope = requirement(head.project, None, "project.view")?;
    authorize(&metadata.policies, &principal, &scope)?;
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
            opened: BTreeMap::new(),
            next_view: 1,
            saved_preview: None,
            pending: None,
            settled_commands,
            result_index,
            publication_uncertain: false,
        })),
        raw_layout_cache: Mutex::new(None),
        publishing: Arc::new(AtomicBool::new(false)),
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
    command: ProjectCommandId,
) -> Result<()> {
    let project = manifest.project_id;
    let context = OperationContext::default();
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
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(super) fn install_native_maintenance(
        &mut self,
        root: &std::path::Path,
        pin: Arc<gc_native::ReaderLease>,
        identity: &cell_storage::DesktopProjectMountIdentity,
    ) -> Result<()> {
        self.maintenance = Some(gc_native::Maintenance::new(
            root,
            pin,
            self.writer.clone(),
            Arc::clone(&self.state),
            Arc::clone(&self.publishing),
            identity,
        )?);
        Ok(())
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn read_generation(&self) -> PortResult<Option<Arc<gc_native::ReaderLease>>> {
        self.maintenance
            .as_ref()
            .map(gc_native::Maintenance::read_pin)
            .transpose()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn read_generation(&self) -> PortResult<()> {
        Ok(())
    }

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

    fn check_baseline(&self, baseline: ProjectDocumentBaseline, state: &State) -> PortResult<()> {
        let valid = if baseline.saved {
            baseline.project_revision.value() == state.durable.saved_through
                && state.saved_preview.as_ref().is_some_and(|doc| {
                    doc.asset.id == baseline.asset
                        && doc.source.author_revision == baseline.document_revision
                })
        } else {
            state.opened.get(&baseline.asset).is_some_and(|doc| {
                doc.views.contains(&baseline.view)
                    && doc.opened.source.author_revision == baseline.document_revision
            })
        };
        if baseline.project != self.project() || baseline.session != self.session || !valid {
            return Err(conflict("the document view or author revision changed"));
        }
        Ok(())
    }

    fn snapshot(&self, opened: &Opened, sequence: u64, view: u64) -> ProjectDocumentSnapshot {
        ProjectDocumentSnapshot {
            asset: opened.asset.clone(),
            baseline: ProjectDocumentBaseline {
                project: self.project(),
                asset: opened.asset.id,
                session: self.session,
                project_revision: ProjectRevision::new(sequence),
                document_revision: opened.source.author_revision,
                view,
                saved: view == 0,
            },
            working: Arc::clone(&opened.working),
            dirty: opened.dirty,
        }
    }

    fn attach_view(
        &self,
        state: &mut State,
        opened: Arc<Opened>,
        additional: bool,
    ) -> PortResult<ProjectDocumentSnapshot> {
        let views = state
            .opened
            .entry(opened.asset.id)
            .or_insert_with(|| DocumentViews {
                opened,
                views: BTreeSet::new(),
                default_view: None,
                history: DocumentHistory::default(),
            });
        let view = if let Some(view) = views.default_view.filter(|_| !additional) {
            view
        } else {
            let view = state.next_view;
            state.next_view = view
                .checked_add(1)
                .ok_or_else(|| conflict("document view identity exhausted"))?;
            views.views.insert(view);
            if !additional {
                views.default_view = Some(view);
            }
            view
        };
        Ok(self.snapshot(&views.opened, state.author.sequence, view))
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

    async fn verify_view_image(
        &self,
        expected: BlobId,
        context: &OperationContext,
    ) -> PortResult<()> {
        // A Native read-only snapshot owns its original physical generation.
        // Adoption as a current Saved preview still uses recheck_saved_document.
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if self.mode == ProjectAccessMode::ReadOnly && self.maintenance.is_some() {
            return Ok(());
        }
        self.verify_image(expected, context).await
    }

    async fn open_selected(
        &self,
        asset: AssetId,
        saved: bool,
        additional: bool,
    ) -> PortResult<ProjectDocumentSnapshot> {
        self.authorize_project_view()?;
        self.check_asset(asset, "asset.view")?;
        let context = OperationContext::default();
        let _generation = self.read_generation()?;
        let (head, image, cached, preview) = {
            let state = self.lock()?;
            if state.pending.as_ref().is_some_and(|p| p.relocating) {
                return Err(busy());
            }
            let cached = state
                .opened
                .get(&asset)
                .filter(|_| !saved)
                .map(|doc| Arc::clone(&doc.opened))
                .or_else(|| {
                    (!saved)
                        .then(|| pending_created(&state, asset))
                        .flatten()
                        .cloned()
                });
            if !saved && cached.is_none() && state.pending.is_some() {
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
            let head = if saved { &state.durable } else { &state.author };
            (head.clone(), state.durable_image, cached, preview)
        };
        if let Some(cached) = cached {
            for dependency in &cached.dependencies {
                self.check(dependency)?;
            }
            let mut state = self.lock()?;
            if state.author != head
                || !state
                    .opened
                    .get(&asset)
                    .map(|doc| &doc.opened)
                    .or_else(|| pending_created(&state, asset))
                    .is_some_and(|doc| Arc::ptr_eq(doc, &cached))
            {
                return Err(conflict("document changed during view authorization"));
            }
            return self.attach_view(&mut state, cached, additional);
        }
        self.verify_view_image(image, &context).await?;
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
                self.read_document(&reader, &head, asset, saved, None, &mut limit)
                    .await
                    .map_err(|error| port("open selected document", error))?,
            )
        };
        self.verify_view_image(image, &context).await?;
        let mut state = self.lock()?;
        if (if saved { &state.durable } else { &state.author }) != &head
            || state.durable_image != image
        {
            return Err(conflict("document state changed during open"));
        }
        if state
            .pending
            .as_ref()
            .is_some_and(|p| !saved || p.relocating)
        {
            return Err(busy());
        }
        if saved {
            let snapshot = self.snapshot(&opened, state.durable.saved_through, 0);
            state.saved_preview = Some(opened);
            Ok(snapshot)
        } else {
            self.attach_view(&mut state, opened, additional)
        }
    }

    async fn read_document(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        asset: AssetId,
        saved: bool,
        pin: Option<db::AssetRevisionId>,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<Opened> {
        let saved_entry = reader
            .lookup(
                DocumentDirectorySource::Saved(head.saved_directory),
                asset,
                limit,
            )
            .await?;
        if pin.is_some_and(|pin| saved_entry.and_then(|entry| entry.saved_revision) != Some(pin)) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::TargetNotFound,
                "requested Saved revision is not retained by this document",
            ));
        }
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
        let (mut metadata, raw) = decode_asset_with_manifest(self.project(), asset, &bytes)?;
        metadata.current_revision = saved_entry.and_then(|entry| entry.saved_revision);
        let adapter = self
            .domains
            .iter()
            .find(|adapter| adapter.supports(&metadata.kind))
            .cloned()
            .ok_or_else(|| unsupported("no domain adapter for the selected document"))?;
        let mut domain_budget = crate::reference_format::Budget::cold();
        crate::domain_preparation::prepare_environment(adapter.as_ref(), &mut domain_budget)?;
        let body = if let Some(revision) = raw {
            if !adapter.supports_document_project_creation() {
                return Err(unsupported("immutable resource has no paged editor"));
            }
            if metadata.current_revision != Some(revision) || entry.saved_revision != Some(revision)
            {
                return Err(damaged("raw resource author and Saved revision differ"));
            }
            let content = self
                .read_imported_document_content(reader, entry, limit)
                .await?;
            domain_budget.work(content.len() as u64)?;
            domain_budget.resident(content.len() as u64)?;
            adapter.validate_resolved_import_manifest(&metadata.kind, &content, &[])?;
            EditablePages::Imported(adapter.encode_document_pages(
                asset,
                &metadata.kind,
                &content,
            )?)
        } else {
            let root = reader.read_document_root(entry, limit).await?;
            let (locations, pages) =
                read_groups(reader, self.project(), asset, root.first_page, limit).await?;
            EditablePages::Stored(Arc::new(PageBody {
                index: root.first_page,
                locations,
                pages,
            }))
        };
        let supplied = limit.usage().requested_bytes;
        domain_budget.work(supplied)?;
        domain_budget.resident(supplied)?;
        let working = adapter.open_document_pages(asset, &metadata.kind, body.pages())?;
        let dependencies = self
            .check_dependencies(reader, head, &working, saved, limit)
            .await?;
        Ok(Opened {
            source: entry,
            asset: metadata,
            adapter,
            body,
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
        let (opened, baseline) = {
            let state = self.lock()?;
            self.check_baseline(baseline, &state)?;
            if baseline.saved {
                (
                    Arc::clone(
                        state
                            .saved_preview
                            .as_ref()
                            .expect("validated Saved preview"),
                    ),
                    baseline,
                )
            } else {
                (
                    Arc::clone(&state.opened[&baseline.asset].opened),
                    ProjectDocumentBaseline {
                        project_revision: ProjectRevision::new(state.author.sequence),
                        ..baseline
                    },
                )
            }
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
        saved: bool,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<AuthorizationRequirement>> {
        self.check_asset_references(reader, head, working.referenced_assets(), saved, limit)
            .await
    }

    async fn check_asset_references(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        references: &[crate::ProjectDomainAssetReference],
        saved: bool,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<AuthorizationRequirement>> {
        let mut seen = BTreeSet::new();
        for reference in references {
            let scope = requirement(self.project(), Some(reference.asset), "asset.view")?;
            authorize(&self.metadata.policies, &self.principal, &scope)?;
            let directory = if saved || reference.pinned_revision.is_some() {
                DocumentDirectorySource::Saved(head.saved_directory)
            } else {
                DocumentDirectorySource::Author(head.author_directory)
            };
            let entry = reader
                .lookup(directory, reference.asset, limit)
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
        let _generation = self.read_generation()?;
        let (opened, head, image, replay) = {
            let state = self.lock()?;
            self.check_baseline(baseline, &state)?;
            if state.pending.is_some() {
                return Err(busy());
            }
            check_command(&state, command_id)?;
            let opened = state
                .opened
                .get(&baseline.asset)
                .map(|doc| Arc::clone(&doc.opened))
                .ok_or_else(|| conflict("open the document before preparation"))?;
            let replay = if matches!(command, ProjectCommand::Undo | ProjectCommand::Redo) {
                Some(
                    state.opened[&baseline.asset]
                        .history
                        .select(matches!(command, ProjectCommand::Undo))
                        .map_err(|error| port("prepare document history", error))?,
                )
            } else {
                None
            };
            (opened, state.author.clone(), state.durable_image, replay)
        };
        let context = OperationContext::default();
        self.verify_image(image, &context).await?;
        let ticket = self.make_result_ticket(
            baseline.project_revision,
            Some((baseline.asset, baseline.document_revision)),
            command_id,
            &command,
        )?;
        let mut requirements = BTreeSet::from_iter(opened.dependencies.iter().cloned());
        let changes = command_requirements(self.project(), baseline.asset, &command)
            .map_err(|error| port("authorize document command", error))?;
        for required in changes {
            self.check(&required)?;
            requirements.insert(required);
        }
        let source_revision = ProjectRevision::new(head.sequence);
        let command = EditPreparation {
            context: &context,
            baseline,
            command,
            command_id,
            head,
            image,
            opened,
            replay,
        };
        let (change, changes) = self
            .prepare_change(command, &mut requirements)
            .await
            .map_err(|error| port("prepare document command", error))?;
        Ok(ProjectDocumentPreparedCommand {
            preview: ProjectCommandPreview {
                command_id,
                expected_revision: source_revision,
                affected_assets: changes
                    .iter()
                    .filter_map(|change| match change {
                        ProjectChange::WorkingCopyChanged { asset, .. } => Some(*asset),
                        _ => None,
                    })
                    .collect(),
                changes,
                semantic_mapping: Vec::new(),
                imported_assets: Default::default(),
            },
            requirements: requirements.into_iter().collect(),
            body: Prepared {
                change,
                baseline,
                ticket,
            },
        })
    }

    async fn prepare_change(
        &self,
        input: EditPreparation<'_>,
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<(PreparedChange, Vec<ProjectChange>)> {
        let EditPreparation {
            context,
            baseline,
            command,
            command_id,
            head,
            image,
            opened,
            replay,
        } = input;
        let mut next = Checkpoint::selected(&head);
        let mut segment = DocumentSegment::new(self.project(), SystemIdGenerator.generate(), 0);
        let (edit, changes) = match command {
            ProjectCommand::ApplySemanticAction { .. }
            | ProjectCommand::Undo
            | ProjectCommand::Redo => {
                let asset = baseline.asset;
                let (body, working, diff, history) = match command {
                    ProjectCommand::ApplySemanticAction { request, .. } => {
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
                        let domain_context = crate::ProjectDomainPrepareContext::new(
                            self.project(),
                            asset,
                            command_id,
                            crate::ProjectEditCursor {
                                session: self.session,
                                seq: head.sequence,
                            },
                        );
                        let change = opened.adapter.prepare_document_page_changes(
                            asset,
                            baseline.document_revision,
                            &opened.working,
                            opened.body.pages(),
                            &request,
                            &domain_context,
                        )?;
                        if change.splices.is_empty() {
                            if !Arc::ptr_eq(&opened.working, &change.candidate)
                                || !change.result.diff.changes.is_empty()
                                || !change.result.reverse_diff.changes.is_empty()
                            {
                                return Err(invalid("invalid paged no-op proof"));
                            }
                            return Ok((PreparedChange::Noop, Vec::new()));
                        }
                        if change.result.diff.changes.is_empty()
                            || change.result.reverse_diff.changes.is_empty()
                            || change.candidate.schema() != opened.working.schema()
                        {
                            return Err(invalid(
                                "paged edit requires a compatible candidate and complete changes",
                            ));
                        }
                        if matches!(opened.body, EditablePages::Imported(_)) {
                            let revision = opened.asset.current_revision.ok_or_else(|| {
                                damaged("imported document has no Saved revision")
                            })?;
                            let reader =
                                Reader::new(self.publisher.storage(), self.project(), context);
                            let mut limit = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
                            self.verify_import_replacements(
                                &reader,
                                &head,
                                &BTreeSet::from([(asset, revision)]),
                                &mut limit,
                            )
                            .await?;
                        }
                        let before = opened.body.for_edit(self.project(), asset, &mut segment)?;
                        let (body, mut charge) =
                            before.splice(self.project(), asset, change.splices, &mut segment)?;
                        if body.index.digest == before.index.digest {
                            return Err(invalid(
                                "semantic change leaves the document page index unchanged",
                            ));
                        }
                        let body = Arc::new(body);
                        let diff = change.result.diff;
                        let forward = serde_json::to_vec(&diff)
                            .map_err(|e| invalid(e.to_string()))?
                            .into_boxed_slice();
                        let reverse = serde_json::to_vec(&change.result.reverse_diff)
                            .map_err(|e| invalid(e.to_string()))?
                            .into_boxed_slice();
                        charge.memory = charge
                            .memory
                            .saturating_add(forward.len())
                            .saturating_add(reverse.len())
                            .saturating_add(std::mem::size_of::<HistoryStep>());
                        if !HistoryCharge::default().admits(charge) {
                            return Err(budget(
                                "document history entry exceeds retained byte budget",
                            ));
                        }
                        let step = HistoryStep {
                            before,
                            after: Arc::clone(&body),
                            forward,
                            reverse,
                            charge,
                        };
                        (
                            body,
                            change.candidate,
                            diff,
                            HistoryChange::Push(Arc::new(step)),
                        )
                    }
                    _ => {
                        let step =
                            replay.ok_or_else(|| invalid("missing document history entry"))?;
                        let (expected, target, diff, history) =
                            if matches!(command, ProjectCommand::Undo) {
                                (
                                    &step.after,
                                    &step.before,
                                    &step.reverse,
                                    HistoryChange::Undo,
                                )
                            } else {
                                (
                                    &step.before,
                                    &step.after,
                                    &step.forward,
                                    HistoryChange::Redo,
                                )
                            };
                        if !matches!(&opened.body, EditablePages::Stored(body) if body.index == expected.index)
                        {
                            return Err(ProjectCommandError::new(
                                ProjectErrorCode::RevisionConflict,
                                "history source page changed",
                            ));
                        }
                        let working = opened.adapter.open_document_pages(
                            asset,
                            &opened.asset.kind,
                            &target.pages,
                        )?;
                        let diff =
                            serde_json::from_slice(diff).map_err(|e| invalid(e.to_string()))?;
                        (Arc::clone(target), working, diff, history)
                    }
                };
                let first_page = body.index;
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
                let metadata = if matches!(opened.body, EditablePages::Imported(_)) {
                    let mut record = opened.asset.clone();
                    record.current_revision = None;
                    segment.append_page(&encode_asset(self.project(), &record)?)?
                } else {
                    opened.source.metadata
                };
                let source = DocumentDirectoryEntry {
                    metadata,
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
                let dependencies = if working.referenced_assets()
                    == opened.working.referenced_assets()
                {
                    opened.dependencies.clone()
                } else {
                    if working
                        .referenced_assets()
                        .iter()
                        .any(|reference| reference.pinned_revision.is_some())
                    {
                        return Err(unsupported(
                            "editing retained exact dependency revisions requires a version index",
                        ));
                    }
                    self.check_dependencies(&reader, &head, &working, false, &mut budget)
                        .await?
                };
                requirements.extend(dependencies.iter().cloned());
                let projected = Arc::new(Opened {
                    source,
                    asset: opened.asset.clone(),
                    adapter: Arc::clone(&opened.adapter),
                    body: EditablePages::Stored(body),
                    working,
                    dependencies,
                    dirty: true,
                });
                let changes = vec![
                    ProjectChange::Semantic {
                        asset,
                        diff,
                        before_author_revision: Some(baseline.document_revision),
                        after_author_revision: Some(author_revision),
                    },
                    ProjectChange::WorkingCopyChanged { asset, dirty: true },
                ];
                (Some((projected, history)), changes)
            }
            ProjectCommand::SaveAll => {
                if baseline.project_revision.value() != head.sequence {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        "SaveAll requires the current project baseline",
                    ));
                }
                let reader = Reader::new(self.publisher.storage(), self.project(), context);
                let changes = self
                    .prepare_project_save(&reader, &head, &mut next, requirements)
                    .await?;
                if changes.is_empty() {
                    return Ok((PreparedChange::Noop, changes));
                }
                (None, changes)
            }
            _ => return Err(unsupported("operation has no document-addressed producer")),
        };
        next.sequence = next
            .sequence
            .checked_add(1)
            .ok_or_else(|| invalid("document sequence exhausted"))?;
        let frozen = FrozenMutation {
            head,
            image,
            next,
            segment,
        };
        let prepared = match edit {
            Some((opened, history)) => PreparedChange::Edit {
                frozen,
                opened,
                history,
            },
            None => PreparedChange::Save(frozen),
        };
        Ok((prepared, changes))
    }

    async fn apply(
        &self,
        prepared: ProjectDocumentPreparedCommand,
    ) -> PortResult<ProjectDocumentCommandReceipt> {
        let _generation = self.read_generation()?;
        let ProjectDocumentPreparedCommand {
            preview,
            requirements,
            body:
                Prepared {
                    baseline,
                    ticket,
                    change,
                },
        } = prepared;
        self.authorize_document_edit(baseline)?;
        for required in &requirements {
            self.check(required)?;
        }
        let image = self.lock()?.durable_image;
        self.verify_image(image, &OperationContext::default())
            .await?;
        let (save, receipt) = {
            let mut state = self.lock()?;
            self.check_baseline(baseline, &state)?;
            check_command(&state, preview.command_id)?;
            if state.pending.is_some() {
                return Err(busy());
            }
            if state.author.sequence != preview.expected_revision.value()
                || state.durable_image != image
            {
                return Err(conflict(
                    "project directory changed since command preparation",
                ));
            }
            let mut result_baseline = ProjectDocumentBaseline {
                project_revision: preview.expected_revision,
                ..baseline
            };
            let doc = &state.opened[&baseline.asset];
            let mut opened_update = None;
            let (frozen, history) = match change {
                PreparedChange::Noop => (None, doc.history.state()),
                PreparedChange::Edit {
                    frozen,
                    opened,
                    history,
                } => {
                    let mut next_history = doc.history.clone();
                    next_history.apply(history);
                    let history = next_history.state();
                    result_baseline.document_revision = opened.source.author_revision;
                    opened_update = Some((opened, next_history));
                    (Some(frozen), history)
                }
                PreparedChange::Save(frozen) => (Some(frozen), doc.history.state()),
            };
            let save = frozen.is_some() && opened_update.is_none();
            if let Some(frozen) = &frozen {
                result_baseline.project_revision = ProjectRevision::new(frozen.next.sequence);
            }
            let status = if save {
                crate::ProjectCommandStatus::Applied
            } else if frozen.is_some() {
                crate::ProjectCommandStatus::AcceptedInSession
            } else {
                crate::ProjectCommandStatus::Validated
            };
            let result = ProjectCommandResult {
                command_id: preview.command_id,
                status,
                revision: result_baseline.project_revision,
                diff: ProjectDiff {
                    from_revision: preview.expected_revision,
                    to_revision: result_baseline.project_revision,
                    changes: preview.changes,
                    history,
                },
                history,
                diagnostics: Vec::new(),
            };
            if let Some(frozen) = frozen {
                if frozen.image != image || frozen.head != state.author {
                    return Err(conflict("document publication source changed"));
                }
                let publication = frozen
                    .prepare_publication(&state.result_index, ticket, requirements, &result, None)
                    .map_err(|error| port("retain document command result", error))?;
                if let Some((opened, history)) = opened_update {
                    state.author = publication.plan.target().clone();
                    let doc = state
                        .opened
                        .get_mut(&baseline.asset)
                        .expect("validated view");
                    doc.opened = opened;
                    doc.history = history;
                }
                state.pending = Some(publication);
            } else {
                state.settled_commands.insert(preview.command_id);
            }
            (
                save,
                ProjectDocumentCommandReceipt {
                    baseline: result_baseline,
                    result,
                },
            )
        };
        if save {
            self.flush().await?;
        }
        Ok(receipt)
    }

    async fn flush(&self) -> PortResult<u64> {
        let _generation = self.read_generation()?;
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
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(maintenance) = &self.maintenance {
            for (segment, _) in pending.plan.inventory_entries() {
                maintenance.wait_for_segment(segment)?;
            }
        }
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
        state.author = state.durable.clone();
        state.result_index = Arc::clone(&pending.result_index);
        state.settled_commands.clear();
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(maintenance) = &self.maintenance {
            maintenance.published(state.durable.generation, pending.plan.inventory_entries());
        }
        if pending.saving
            && state.durable.author_directory == state.durable.saved_directory
            && state.durable.project_metadata == state.durable.saved_project_metadata
        {
            state.saved_manifest = Arc::clone(&state.author_manifest);
            // HEAD selects the same immutable root; keep the accepted working
            // tree and its page bytes while updating its exact saved identity.
            for doc in state.opened.values_mut().filter(|doc| doc.opened.dirty) {
                let opened = Arc::make_mut(&mut doc.opened);
                opened.asset.current_revision = opened.source.saved_revision;
                opened.dirty = false;
            }
        }
        state.pending = None;
        state.saved_preview = None;
        state.publication_uncertain = false;
        let sequence = state.durable.sequence;
        drop(state);
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if pending.saving
            && let Some(maintenance) = &self.maintenance
        {
            maintenance.schedule();
        }
        Ok(sequence)
    }
}

struct EditPreparation<'a> {
    context: &'a OperationContext,
    baseline: ProjectDocumentBaseline,
    command: ProjectCommand,
    command_id: ProjectCommandId,
    head: DocumentStorageHead,
    image: BlobId,
    opened: Arc<Opened>,
    replay: Option<Arc<HistoryStep>>,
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
        ProjectCommand::Undo | ProjectCommand::Redo => {
            requirements.push(requirement(project, Some(asset), "project.domain.edit")?);
        }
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
    if let Some((_, slot)) = state.result_index.find(id) {
        return Err(ProjectSessionPortError::new(
            if slot.record.is_some() {
                ProjectSessionErrorCode::RevisionConflict
            } else {
                ProjectSessionErrorCode::ResultDetailsExpired
            },
            "document command",
            "the original command is settled; query its original result ticket",
        ));
    }
    if state.settled_commands.contains(&id) {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::ResultDetailsExpired,
            "document command",
            "the original no-op is already settled",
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

fn pending_created(state: &State, asset: AssetId) -> Option<&Arc<Opened>> {
    state
        .pending
        .as_ref()?
        .created
        .as_ref()
        .filter(|doc| doc.asset.id == asset)
}

impl<S: AsyncStorage> ProjectDocumentSessionPort for Session<S> {
    fn maintain_document_storage(
        &self,
    ) -> ProjectSessionFuture<'_, ProjectDocumentMaintenanceReceipt> {
        Box::pin(async {
            self.writer()?;
            let required = requirement(self.project(), None, "project.checkpoint")
                .map_err(|e| port("document maintenance", e))?;
            self.check(&required)?;
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if let Some(maintenance) = &self.maintenance {
                return maintenance.run();
            }
            Err(port(
                "document maintenance",
                unsupported("backend lacks document reader generation leases"),
            ))
        })
    }

    fn edit_session_id(&self) -> ProjectEditSessionId {
        self.session
    }

    fn registered_domain_names(&self) -> Vec<String> {
        self.domains
            .iter()
            .map(|adapter| adapter.domain().to_string())
            .collect()
    }

    fn manifest(&self) -> &ProjectManifest {
        &self.metadata.manifest
    }

    fn project_manifest(&self, source: ProjectDocumentSource) -> PortResult<ProjectManifest> {
        self.selected_manifest(source)
    }

    fn list_project_documents(
        &self,
        source: ProjectDocumentSource,
        after: Option<AssetId>,
        limit: usize,
    ) -> ProjectSessionFuture<'_, ProjectDocumentList> {
        Box::pin(self.list_documents(source, after, limit))
    }

    fn read_project_document_metadata(
        &self,
        source: ProjectDocumentSource,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, AssetRecord> {
        Box::pin(self.read_document_metadata(source, asset))
    }

    fn authorize_document_creation(&self, kind: &AssetKind) -> PortResult<()> {
        self.check_document_creation(kind)
    }

    fn prepare_project_command(
        &self,
        expected_revision: ProjectRevision,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
        Box::pin(self.prepare_project(expected_revision, command_id, command))
    }

    fn apply_prepared_project_command(
        &self,
        plan: ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(self.apply_project(plan))
    }

    fn execute_project_command(
        &self,
        expected_revision: ProjectRevision,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, crate::ProjectCommandResult> {
        Box::pin(async move {
            let plan = self
                .prepare_project(expected_revision, command_id, command)
                .await?;
            self.apply_project(plan).await
        })
    }

    fn project_command_result_ticket(
        &self,
        expected_revision: ProjectRevision,
        command_id: ProjectCommandId,
        command: &ProjectCommand,
    ) -> PortResult<ProjectDocumentCommandTicket> {
        self.authorize_project_view()?;
        let document = if let ProjectCommand::ApplySemanticAction { asset, request } = command {
            Some((
                *asset,
                request.expected_revision.ok_or_else(|| {
                    port(
                        "bind document command result",
                        invalid("original document revision is required"),
                    )
                })?,
            ))
        } else {
            None
        };
        self.make_result_ticket(expected_revision, document, command_id, command)
    }

    fn document_command_result_ticket(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
        command: &ProjectCommand,
    ) -> PortResult<ProjectDocumentCommandTicket> {
        self.authorize_document_edit(baseline)?;
        self.make_result_ticket(
            baseline.project_revision,
            Some((baseline.asset, baseline.document_revision)),
            command_id,
            command,
        )
    }

    fn query_command_result(
        &self,
        ticket: ProjectDocumentCommandTicket,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandOutcome> {
        Box::pin(self.query_result(ticket))
    }

    fn acknowledge_command_result(
        &self,
        confirmation: ProjectDocumentResultConfirmation,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandAcknowledgement> {
        Box::pin(self.acknowledge_result(results::ResultObservation::Confirmation(confirmation)))
    }

    fn acknowledge_observed_command_result(
        &self,
        result: ProjectCommandResult,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandAcknowledgement> {
        Box::pin(self.acknowledge_result(results::ResultObservation::Result(result)))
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

    fn authorize_asset_view(&self, asset: AssetId) -> PortResult<()> {
        self.authorize_project_view()?;
        self.check_asset(asset, "asset.view")
    }

    fn read_execution_document(
        &self,
        request: crate::ProjectAuthorDocumentRequest,
        pin: Option<db::AssetRevisionId>,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectAuthorDocument> {
        Box::pin(async move {
            const OP: &str = "read document execution source";
            if request.project != self.project() {
                return Err(conflict("execution source belongs to another project"));
            }
            let asset = request.asset;
            self.authorize_asset_view(asset)?;
            let _generation = self.read_generation()?;
            let (head, image, cached) = {
                let state = self.lock()?;
                if state.author.sequence != request.expected_project_revision.value() {
                    return Err(conflict(
                        "author revision changed before execution source read",
                    ));
                }
                if state.pending.as_ref().is_some_and(|p| p.relocating) {
                    return Err(busy());
                }
                let cached = if pin.is_none() {
                    state
                        .opened
                        .get(&asset)
                        .map(|doc| &doc.opened)
                        .or_else(|| pending_created(&state, asset))
                        .cloned()
                } else {
                    None
                };
                if pin.is_none() && cached.is_none() && state.pending.is_some() {
                    return Err(busy());
                }
                (state.author.clone(), state.durable_image, cached)
            };
            let opened = if let Some(opened) = cached {
                opened
            } else {
                self.verify_view_image(image, &context).await?;
                let reader = Reader::new(self.publisher.storage(), self.project(), &context);
                let mut limit = DocumentStorageReadBudget::new(
                    OPEN_BYTES + u64::from(PAGE_LIMIT) * 16,
                    OPEN_RANGES,
                );
                if let Some(raw) = self
                    .read_raw_execution_source(&reader, &head, &request, pin, &mut limit)
                    .await
                    .map_err(|error| port(OP, error))?
                {
                    self.verify_view_image(image, &context).await?;
                    self.authorize_asset_view(asset)?;
                    if self.lock()?.author != head {
                        return Err(conflict(
                            "author source changed during execution source read",
                        ));
                    }
                    return Ok(raw);
                }
                let opened = self
                    .read_document(&reader, &head, asset, pin.is_some(), pin, &mut limit)
                    .await
                    .map_err(|error| port(OP, error))?;
                self.verify_view_image(image, &context).await?;
                Arc::new(opened)
            };
            self.authorize_asset_view(asset)?;
            for dependency in &opened.dependencies {
                self.check(dependency)?;
            }
            let bytes =
                crate::ProjectDocumentBytes::from_working_state(Arc::clone(&opened.working));
            let size = bytes.size_upper_bound() as u64;
            if size > request.max_bytes {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::BudgetExceeded,
                    OP,
                    "document exceeds execution read budget",
                ));
            }
            context
                .check(size)
                .map_err(|error| port(OP, storage_read_error(error)))?;
            if self.lock()?.author != head {
                return Err(conflict(
                    "author source changed during execution source read",
                ));
            }
            Ok(crate::ProjectAuthorDocument {
                project: request.project,
                project_revision: request.expected_project_revision,
                asset,
                saved_revision: opened.asset.current_revision,
                references: opened.working.referenced_assets().to_vec(),
                document: crate::ProjectWorkingCopy {
                    domain: opened.adapter.domain().to_string(),
                    revision: opened.source.author_revision,
                    bytes,
                    dirty: opened.dirty,
                },
            })
        })
    }

    fn raw_document_blob_manifest(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: db::AssetRevisionId,
        expected: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, Option<Vec<db::BlobReference>>> {
        Box::pin(self.exact_blob_manifest(project, asset, revision, expected, context))
    }

    fn read_document_blob(
        &self,
        request: crate::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob> {
        Box::pin(self.exact_blob(request, context))
    }

    fn authorize_document_view(&self, baseline: ProjectDocumentBaseline) -> PortResult<()> {
        self.authorize_project_view()?;
        self.check_asset(baseline.asset, "asset.view")?;
        let state = self.lock()?;
        self.check_baseline(baseline, &state)?;
        let opened = if baseline.saved {
            state.saved_preview.as_ref()
        } else {
            state.opened.get(&baseline.asset).map(|doc| &doc.opened)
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

    fn current_document_view(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> PortResult<ProjectDocumentSnapshot> {
        self.authorize_project_view()?;
        self.check_asset(baseline.asset, "asset.view")?;
        let state = self.lock()?;
        let doc = state
            .opened
            .get(&baseline.asset)
            .filter(|doc| {
                baseline.project == self.project()
                    && baseline.session == self.session
                    && !baseline.saved
                    && doc.views.contains(&baseline.view)
            })
            .ok_or_else(|| conflict("document view closed or belongs to another session"))?;
        for dep in &doc.opened.dependencies {
            self.check(dep)?;
        }
        Ok(self.snapshot(&doc.opened, state.author.sequence, baseline.view))
    }

    fn current_open_document(&self, asset: AssetId) -> PortResult<ProjectDocumentSnapshot> {
        self.authorize_project_view()?;
        self.check_asset(asset, "asset.view")?;
        let state = self.lock()?;
        let doc = state
            .opened
            .get(&asset)
            .ok_or_else(|| conflict("document has no resident author projection"))?;
        for dependency in &doc.opened.dependencies {
            self.check(dependency)?;
        }
        Ok(self.snapshot(
            &doc.opened,
            state.author.sequence,
            doc.default_view
                .unwrap_or_else(|| *doc.views.first().unwrap()),
        ))
    }

    fn document_history(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> PortResult<ProjectHistoryState> {
        self.authorize_document_view(baseline)?;
        let state = self.lock()?;
        self.check_baseline(baseline, &state)?;
        if baseline.saved {
            return Err(conflict("Saved preview has no edit history"));
        }
        Ok(state.opened[&baseline.asset].history.state())
    }

    fn open_document(&self, asset: AssetId) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot> {
        Box::pin(self.open_selected(asset, false, false))
    }

    fn open_document_view(
        &self,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot> {
        Box::pin(self.open_selected(asset, false, true))
    }

    fn try_close_document_view(&self, baseline: ProjectDocumentBaseline) -> PortResult<()> {
        let mut state = self.lock()?;
        if baseline.project != self.project() || baseline.session != self.session || baseline.saved
        {
            return Err(conflict("foreign document view"));
        }
        let pending = state.pending.is_some();
        let doc = state
            .opened
            .get_mut(&baseline.asset)
            .filter(|doc| doc.views.contains(&baseline.view))
            .ok_or_else(|| conflict("document view is already closed"))?;
        if doc.views.len() > 1 {
            doc.views.remove(&baseline.view);
            if doc.default_view == Some(baseline.view) {
                doc.default_view = None;
            }
        } else if pending {
            return Err(busy());
        } else {
            let retired = state.opened.remove(&baseline.asset);
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if retired.is_some_and(|doc| !doc.history.steps.is_empty())
                && let Some(maintenance) = &self.maintenance
            {
                maintenance.schedule();
            }
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            let _ = retired;
        }
        Ok(())
    }

    fn close_document_view(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            loop {
                match self.try_close_document_view(baseline) {
                    Err(e) if e.code() == ProjectSessionErrorCode::Busy => {
                        self.flush().await?;
                    }
                    result => return result,
                }
            }
        })
    }

    fn open_saved_document(
        &self,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot> {
        Box::pin(self.open_selected(asset, true, false))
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
