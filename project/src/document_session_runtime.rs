//! 文档项目存储中立权威会话门面：聚合挂载初始化、基础读写校验、命令准备应用与 SessionPort 实现子模块。
use super::*;
use crate::document_storage::{
    DOCUMENT_PAGE_MAX_BYTES as PAGE_LIMIT, DocumentDirectorySource, DocumentStorageReadBudget,
    DocumentStorageReader,
    control::{DocumentPublication, DocumentStorageHead, read_recovery_head, read_selected_head},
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
#[cfg(not(target_arch = "wasm32"))]
#[path = "document_session_gc_roots.rs"]
mod gc_roots;
#[path = "document_session_pages.rs"]
mod pages;
use pages::*;

#[path = "document_project_commands.rs"]
mod project_commands;
pub(crate) use project_commands::PreparedProjectDocumentCommand;
#[path = "document_resource_package_source.rs"]
mod package_source;
#[path = "document_session_resource_import.rs"]
mod resource_import;
#[path = "document_session_resources.rs"]
mod resources;
#[path = "document_session_results.rs"]
mod results;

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
    recovery_head: Option<usize>,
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
    resource_history: project_commands::ResourceHistory,
    pending_catalog: Option<(
        project_commands::ResourceHistory,
        Option<Arc<ProjectManifest>>,
    )>,
    opened: BTreeMap<AssetId, DocumentViews>,
    next_view: u64,
    saved_preview: Option<Arc<Opened>>,
    pending: Option<Arc<Publication>>,
    // The durable directory remains readable while its replacement is staged.
    // Only changed catalog entries are overlaid for Author reads until flush.
    pending_entries: Arc<project_commands::EntryUpdates>,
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
    diff_journal: DocumentDiffJournal,
}

#[derive(Clone)]
struct DocumentDiffJournalEntry {
    project_revision_before: ProjectRevision,
    project_revision_after: ProjectRevision,
    document_revision_before: u64,
    document_revision_after: u64,
    diff_bytes: Box<[u8]>,
}

/// Business-agnostic monotonic revision diff ring buffer retained in memory per open document.
/// Unlike `DocumentHistory` (which truncates redo branches on new edits), this journal records
/// every accepted revision transition (including Undo/Redo) in monotonic document revision order.
#[derive(Clone)]
struct DocumentDiffJournal {
    earliest_revision: u64,
    current_revision: u64,
    retained_bytes: usize,
    entries: VecDeque<DocumentDiffJournalEntry>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize, Deserialize)]
struct PersistedDocumentDiffEntry {
    project_revision_before: u64,
    project_revision_after: u64,
    document_revision_before: u64,
    document_revision_after: u64,
    diff_json: String,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize, Deserialize)]
struct PersistedDocumentDiffJournal {
    earliest_revision: u64,
    current_revision: u64,
    entries: Vec<PersistedDocumentDiffEntry>,
}

#[cfg(not(target_arch = "wasm32"))]
fn diff_journal_path(project_id: ProjectId, asset: AssetId) -> Option<std::path::PathBuf> {
    let base = std::env::var_os("CELL_DIFF_JOURNAL_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("cell_diff_journal"));
    Some(base.join(format!("{}-{}.json", project_id.into_raw(), asset.into_raw())))
}

impl DocumentDiffJournal {
    fn new(initial_revision: u64) -> Self {
        Self {
            earliest_revision: initial_revision,
            current_revision: initial_revision,
            retained_bytes: 0,
            entries: VecDeque::new(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn load_or_new(project_id: ProjectId, asset: AssetId, initial_revision: u64) -> Self {
        let Some(path) = diff_journal_path(project_id, asset) else {
            return Self::new(initial_revision);
        };
        let Ok(raw) = std::fs::read(&path) else {
            return Self::new(initial_revision);
        };
        let Ok(persisted) = serde_json::from_slice::<PersistedDocumentDiffJournal>(&raw) else {
            return Self::new(initial_revision);
        };
        if persisted.current_revision != initial_revision
            || persisted.earliest_revision > initial_revision
            || persisted.entries.len() > DOCUMENT_DIFF_JOURNAL_MAX_REVISIONS
        {
            return Self::new(initial_revision);
        }
        let mut entries = VecDeque::with_capacity(persisted.entries.len());
        let mut retained_bytes = 0usize;
        for item in persisted.entries {
            let bytes = item.diff_json.into_bytes().into_boxed_slice();
            retained_bytes = retained_bytes.saturating_add(bytes.len());
            if retained_bytes > DOCUMENT_DIFF_JOURNAL_MAX_BYTES {
                return Self::new(initial_revision);
            }
            entries.push_back(DocumentDiffJournalEntry {
                project_revision_before: ProjectRevision::new(item.project_revision_before),
                project_revision_after: ProjectRevision::new(item.project_revision_after),
                document_revision_before: item.document_revision_before,
                document_revision_after: item.document_revision_after,
                diff_bytes: bytes,
            });
        }
        Self {
            earliest_revision: persisted.earliest_revision,
            current_revision: persisted.current_revision,
            retained_bytes,
            entries,
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn load_or_new(_project_id: ProjectId, _asset: AssetId, initial_revision: u64) -> Self {
        Self::new(initial_revision)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn persist(&self, project_id: ProjectId, asset: AssetId) {
        let Some(path) = diff_journal_path(project_id, asset) else {
            return;
        };
        let Some(parent) = path.parent() else {
            return;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let mut entries = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let Ok(diff_json) = std::str::from_utf8(&entry.diff_bytes) else {
                return;
            };
            entries.push(PersistedDocumentDiffEntry {
                project_revision_before: entry.project_revision_before.value(),
                project_revision_after: entry.project_revision_after.value(),
                document_revision_before: entry.document_revision_before,
                document_revision_after: entry.document_revision_after,
                diff_json: diff_json.to_owned(),
            });
        }
        let persisted = PersistedDocumentDiffJournal {
            earliest_revision: self.earliest_revision,
            current_revision: self.current_revision,
            entries,
        };
        let Ok(bytes) = serde_json::to_vec(&persisted) else {
            return;
        };
        let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn persist(&self, _project_id: ProjectId, _asset: AssetId) {}

    fn record(
        &mut self,
        project_revision_before: ProjectRevision,
        project_revision_after: ProjectRevision,
        document_revision_before: u64,
        document_revision_after: u64,
        diff: &cell_semantics::SemanticDiff,
    ) {
        let Ok(bytes) = serde_json::to_vec(diff) else {
            // If serialization ever fails unexpectedly, advance window floor so we never
            // fabricate an incomplete diff across the gap.
            self.entries.clear();
            self.retained_bytes = 0;
            self.earliest_revision = document_revision_after;
            self.current_revision = document_revision_after;
            return;
        };
        let entry_bytes = bytes.len();
        if entry_bytes > DOCUMENT_DIFF_JOURNAL_MAX_BYTES {
            self.entries.clear();
            self.retained_bytes = 0;
            self.earliest_revision = document_revision_after;
            self.current_revision = document_revision_after;
            return;
        }
        let entry = DocumentDiffJournalEntry {
            project_revision_before,
            project_revision_after,
            document_revision_before,
            document_revision_after,
            diff_bytes: bytes.into_boxed_slice(),
        };
        self.retained_bytes = self.retained_bytes.saturating_add(entry_bytes);
        self.entries.push_back(entry);
        self.current_revision = document_revision_after;
        while self.entries.len() > DOCUMENT_DIFF_JOURNAL_MAX_REVISIONS
            || self.retained_bytes > DOCUMENT_DIFF_JOURNAL_MAX_BYTES
        {
            if let Some(evicted) = self.entries.pop_front() {
                self.retained_bytes = self.retained_bytes.saturating_sub(evicted.diff_bytes.len());
                self.earliest_revision = evicted.document_revision_after;
            } else {
                break;
            }
        }
    }

    fn query(
        &self,
        since_revision: u64,
        current_project_revision: ProjectRevision,
    ) -> Result<DocumentRevisionDiffRange> {
        if since_revision == self.current_revision {
            return Ok(DocumentRevisionDiffRange::UpToDate {
                current_document_revision: self.current_revision,
                current_project_revision,
            });
        }
        if since_revision < self.earliest_revision || since_revision > self.current_revision {
            return Ok(DocumentRevisionDiffRange::RevisionTooOld {
                requested_revision: since_revision,
                earliest_available_revision: self.earliest_revision,
                current_document_revision: self.current_revision,
                current_project_revision,
            });
        }
        let mut collected = Vec::new();
        let mut cursor = since_revision;
        for entry in &self.entries {
            if entry.document_revision_after <= since_revision {
                continue;
            }
            if entry.document_revision_before != cursor {
                return Ok(DocumentRevisionDiffRange::RevisionTooOld {
                    requested_revision: since_revision,
                    earliest_available_revision: self.earliest_revision,
                    current_document_revision: self.current_revision,
                    current_project_revision,
                });
            }
            let diff: cell_semantics::SemanticDiff = serde_json::from_slice(&entry.diff_bytes)
                .map_err(|e| invalid(e.to_string()))?;
            collected.push(DocumentRevisionDiffEntry {
                project_revision_before: entry.project_revision_before,
                project_revision_after: entry.project_revision_after,
                document_revision_before: entry.document_revision_before,
                document_revision_after: entry.document_revision_after,
                diff,
            });
            cursor = entry.document_revision_after;
        }
        if cursor != self.current_revision {
            return Ok(DocumentRevisionDiffRange::RevisionTooOld {
                requested_revision: since_revision,
                earliest_available_revision: self.earliest_revision,
                current_document_revision: self.current_revision,
                current_project_revision,
            });
        }
        Ok(DocumentRevisionDiffRange::Entries {
            base_revision: since_revision,
            current_document_revision: self.current_revision,
            current_project_revision,
            entries: collected,
        })
    }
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
    before_working: Option<Arc<dyn ProjectDomainWorkingState>>,
    after_working: Option<Arc<dyn ProjectDomainWorkingState>>,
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

#[path = "document_session_runtime/mount_and_init.rs"]
mod mount_and_init;
#[path = "document_session_runtime/port_impl.rs"]
mod port_impl;
#[path = "document_session_runtime/session_ops.rs"]
mod session_ops;
#[path = "document_session_runtime/session_prepare_and_apply.rs"]
mod session_prepare_and_apply;

#[cfg(not(target_arch = "wasm32"))]
use crate::document_storage::control::RECOVERY_HEAD_SLOTS;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use mount_and_init::select_recovery_mount;
use mount_and_init::{authorize, requirement};
pub(super) use mount_and_init::{initialize, initialize_snapshot, open_session, select_mount, validate_snapshot, validate_initial};
use session_prepare_and_apply::{check_command, pending_created};
