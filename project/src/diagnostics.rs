//! Opt-in, bounded numeric observations shared by GUI and headless callers.
//!
//! Captures are process-wide and contain no document contents, paths, labels, or
//! caller-controlled strings. Spans measure attempts (including early returns),
//! not successful commands. Command identity is passed explicitly; `None` means
//! global work or a multi-command batch, never an inferred command attribution.
use crate::ProjectCommandId;
use serde::Serialize;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use web_time::Instant;

pub const PROJECT_PERFORMANCE_MAX_RECORDS: usize = 4096;
pub const PROJECT_PERFORMANCE_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectPerformanceStage {
    Accept,
    TypedAdmission,
    TypedColdOpen,
    HistorySeedCapture,
    HistorySeedEncode,
    DocumentMaterialize,
    DocumentMaterializeRequest,
    RecoveryFreeze,
    RecoveryPrepare,
    RecoveryFrameEncode,
    RecoveryPersist,
    RecoveryAck,
    SaveFreeze,
    SavePrepare,
    SaveReview,
    SaveWorker,
    SavePublish,
    SaveComplete,
    ObjectStoreRequest,
    PhysicalWrite,
    UiTraceLink,
    UiCommandPrepared,
    UiWorkerAccept,
    UiUpdateComplete,
    UiBusyInterval,
    UiProjectionPending,
    UiCommandDispatch,
    UiCommandRoundTrip,
    UiReceiptConsume,
    UiAuthorProjection,
    UiReceiptRefresh,
    UiInspectorRefresh,
    UiInspectorMetadataValidate,
    UiSceneBuild,
    UiRenderFrame,
    UiRecoveryFlush,
    UiAutosave,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectTypedAdmission {
    UnsupportedAction,
    MissingSchema,
    MissingWorkingCopy,
    DomainMismatch,
    UnsupportedDocument,
    IncompleteRelations,
    UnsupportedTransition,
    Typed,
    VerifiedNoop,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ProjectPerformanceWork {
    pub items: u64,
    /// Existing logical payload size; does not imply bytes were written.
    pub logical_bytes: u64,
    /// Bytes supplied to a successful observed Storage write call; not disk sectors.
    pub physical_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProjectPerformanceRecord {
    pub sequence: u64,
    pub stage: ProjectPerformanceStage,
    pub command_id: Option<ProjectCommandId>,
    pub correlation_id: Option<u64>,
    pub recovery_cursor: Option<crate::ProjectEditCursor>,
    /// Monotonic start offset within the original capture.
    pub started_ns: u64,
    /// Wall duration, including await/queue suspension; never CPU duration.
    pub elapsed_ns: u64,
    /// Numeric process-local execution metadata, not OS thread identity.
    /// Start/end values do not describe intermediate polls of a future.
    pub start_thread_id: u64,
    pub end_thread_id: u64,
    pub work: ProjectPerformanceWork,
    pub typed_admission: Option<ProjectTypedAdmission>,
}

/// Capture-wide totals survive ring eviction and have no command attribution.
/// Nested stage wall durations overlap and must not be summed as CPU time.
#[derive(Clone, Debug, Serialize)]
pub struct ProjectPerformanceTotals {
    pub stage: ProjectPerformanceStage,
    pub records: u64,
    pub elapsed_ns: u64,
    pub work: ProjectPerformanceWork,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProjectPerformanceSnapshot {
    pub schema_version: u32,
    /// Retained completion-order records; `dropped > 0` means correlation is incomplete.
    pub records: Vec<ProjectPerformanceRecord>,
    pub dropped: u64,
    pub capacity: usize,
    pub totals: Vec<ProjectPerformanceTotals>,
}

struct Buffer {
    records: VecDeque<ProjectPerformanceRecord>,
    dropped: u64,
    next: u64,
    totals: BTreeMap<ProjectPerformanceStage, ProjectPerformanceTotals>,
}
pub struct ProjectPerformanceCapture {
    capacity: usize,
    epoch: Instant,
    buffer: Mutex<Buffer>,
}
static NEXT_THREAD: AtomicU64 = AtomicU64::new(1);
std::thread_local! { static THREAD_ID: u64 = NEXT_THREAD.fetch_add(1, Ordering::Relaxed); }
fn thread_id() -> u64 {
    THREAD_ID.with(|id| *id)
}
fn nanos(duration: std::time::Duration) -> u64 {
    duration.as_nanos().min(u64::MAX as u128) as u64
}
static ENABLED: AtomicBool = AtomicBool::new(false);
static ACTIVE: OnceLock<Mutex<Option<Arc<ProjectPerformanceCapture>>>> = OnceLock::new();
pub fn project_performance_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}
fn active() -> Option<Arc<ProjectPerformanceCapture>> {
    if !ENABLED.load(Ordering::Relaxed) {
        return None;
    }
    ACTIVE.get()?.lock().ok()?.clone()
}

impl ProjectPerformanceCapture {
    /// Starts a stage bound to this capture, without reading global ACTIVE state.
    /// A retained handle can finish its trace here even after stop or replacement.
    pub fn span(
        self: &Arc<Self>,
        stage: ProjectPerformanceStage,
        command_id: Option<ProjectCommandId>,
    ) -> ProjectPerformanceSpan {
        ProjectPerformanceSpan::from_capture(Some(self.clone()), stage, command_id)
    }

    /// A zero-duration event bound to this capture, without reading global state.
    pub fn point(
        self: &Arc<Self>,
        stage: ProjectPerformanceStage,
        command_id: Option<ProjectCommandId>,
    ) -> ProjectPerformanceSpan {
        let mut span = self.span(stage, command_id);
        span.start = None;
        span
    }

    /// Replaces the active capture. Existing spans finish in their original bounded buffer.
    pub fn start(capacity: usize) -> Arc<Self> {
        let capture = Arc::new(Self {
            epoch: Instant::now(),
            capacity: capacity.clamp(1, PROJECT_PERFORMANCE_MAX_RECORDS),
            buffer: Mutex::new(Buffer {
                records: VecDeque::new(),
                dropped: 0,
                next: 0,
                totals: BTreeMap::new(),
            }),
        });
        if let Ok(mut current) = ACTIVE.get_or_init(|| Mutex::new(None)).lock() {
            *current = Some(capture.clone());
            ENABLED.store(true, Ordering::Relaxed);
        }
        capture
    }
    pub fn stop(self: &Arc<Self>) {
        if let Some(active) = ACTIVE.get() {
            if let Ok(mut current) = active.lock() {
                if current
                    .as_ref()
                    .is_some_and(|capture| Arc::ptr_eq(capture, self))
                {
                    *current = None;
                    ENABLED.store(false, Ordering::Relaxed);
                }
            }
        }
    }
    pub fn snapshot(&self) -> ProjectPerformanceSnapshot {
        let buffer = self
            .buffer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        ProjectPerformanceSnapshot {
            schema_version: PROJECT_PERFORMANCE_SCHEMA_VERSION,
            records: buffer.records.iter().cloned().collect(),
            dropped: buffer.dropped,
            capacity: self.capacity,
            totals: buffer.totals.values().cloned().collect(),
        }
    }
    /// Drains records; totals and dropped count remain cumulative for this capture.
    pub fn drain(&self) -> ProjectPerformanceSnapshot {
        let mut buffer = self
            .buffer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        ProjectPerformanceSnapshot {
            schema_version: PROJECT_PERFORMANCE_SCHEMA_VERSION,
            records: buffer.records.drain(..).collect(),
            dropped: buffer.dropped,
            capacity: self.capacity,
            totals: buffer.totals.values().cloned().collect(),
        }
    }
    fn push(&self, mut record: ProjectPerformanceRecord) {
        // Diagnostics must never turn a poisoned observation lock into author failure.
        let mut buffer = self
            .buffer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let total = buffer
            .totals
            .entry(record.stage)
            .or_insert(ProjectPerformanceTotals {
                stage: record.stage,
                records: 0,
                elapsed_ns: 0,
                work: ProjectPerformanceWork::default(),
            });
        total.records = total.records.saturating_add(1);
        total.elapsed_ns = total.elapsed_ns.saturating_add(record.elapsed_ns);
        total.work.items = total.work.items.saturating_add(record.work.items);
        total.work.logical_bytes = total
            .work
            .logical_bytes
            .saturating_add(record.work.logical_bytes);
        total.work.physical_bytes = total
            .work
            .physical_bytes
            .saturating_add(record.work.physical_bytes);
        record.sequence = buffer.next;
        buffer.next = buffer.next.saturating_add(1);
        if buffer.records.len() == self.capacity {
            buffer.records.pop_front();
            buffer.dropped = buffer.dropped.saturating_add(1);
        }
        buffer.records.push_back(record);
    }
}

pub struct ProjectPerformanceSpan {
    capture: Option<Arc<ProjectPerformanceCapture>>,
    start: Option<Instant>,
    record: ProjectPerformanceRecord,
}
impl ProjectPerformanceSpan {
    pub fn start(stage: ProjectPerformanceStage, command_id: Option<ProjectCommandId>) -> Self {
        Self::from_capture(active(), stage, command_id)
    }
    fn from_capture(
        capture: Option<Arc<ProjectPerformanceCapture>>,
        stage: ProjectPerformanceStage,
        command_id: Option<ProjectCommandId>,
    ) -> Self {
        let start = capture.as_ref().map(|_| Instant::now());
        let started_ns = capture.as_ref().zip(start).map_or(0, |(capture, start)| {
            nanos(start.duration_since(capture.epoch))
        });
        let start_thread_id = capture.as_ref().map_or(0, |_| thread_id());
        Self {
            capture,
            start,
            record: ProjectPerformanceRecord {
                sequence: 0,
                stage,
                command_id,
                correlation_id: None,
                recovery_cursor: None,
                started_ns,
                elapsed_ns: 0,
                start_thread_id,
                end_thread_id: 0,
                work: ProjectPerformanceWork::default(),
                typed_admission: None,
            },
        }
    }
    pub fn with_correlation_id(mut self, id: u64) -> Self {
        self.record.correlation_id = Some(id);
        self
    }
    pub fn with_recovery_cursor(mut self, cursor: crate::ProjectEditCursor) -> Self {
        self.record.recovery_cursor = Some(cursor);
        self
    }
    pub fn set_recovery_cursor(&mut self, cursor: crate::ProjectEditCursor) {
        self.record.recovery_cursor = Some(cursor);
    }
    pub fn set_work(&mut self, work: ProjectPerformanceWork) {
        self.record.work = work;
    }
    pub fn set_typed_admission(&mut self, reason: ProjectTypedAdmission) {
        self.record.typed_admission = Some(reason);
    }
    /// A numeric event at the current capture time with zero duration.
    pub fn point(stage: ProjectPerformanceStage, command_id: Option<ProjectCommandId>) -> Self {
        let mut span = Self::start(stage, command_id);
        span.start = None;
        span
    }
    pub fn record(
        stage: ProjectPerformanceStage,
        command_id: Option<ProjectCommandId>,
        work: ProjectPerformanceWork,
    ) {
        let mut span = Self::point(stage, command_id);
        span.set_work(work);
    }
}
impl Drop for ProjectPerformanceSpan {
    fn drop(&mut self) {
        if let Some(capture) = &self.capture {
            self.record.elapsed_ns = self.start.map_or(0, |start| nanos(start.elapsed()));
            self.record.end_thread_id = thread_id();
            capture.push(self.record.clone());
        }
    }
}

/// Counts successful Storage API payload writes, not device sectors or durability.
/// Kept below the caller's existing serialization so observation cannot encode a body.
pub(crate) async fn write_atomic<S: cell_storage::AsyncStorage>(
    storage: &S,
    path: &cell_storage::VirtualPath,
    bytes: &[u8],
    context: &cell_storage::OperationContext,
) -> Result<(), cell_storage::StorageError> {
    storage.write_atomic_async(path, bytes, context).await?;
    ProjectPerformanceSpan::record(
        ProjectPerformanceStage::PhysicalWrite,
        None,
        ProjectPerformanceWork {
            items: 1,
            logical_bytes: 0,
            physical_bytes: bytes.len() as u64,
        },
    );
    Ok(())
}
