//! Opt-in process-wide counts of complete Definition operations.
//!
//! The default disabled path performs one atomic flag read and no allocation,
//! locking, traversal, serialization or clock read. A capture counts entry
//! attempts, including invalid definitions and clones that later fail/panic.
//! Native workers and the wasm caller share the same process capture. This is
//! neither a command attribution nor a graph/node/byte count. Concurrent unrelated
//! work is included; QA must isolate its measurement window.
use serde::Serialize;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DefinitionWorkSnapshot {
    pub capture_id: u64,
    pub full_clone_calls: u64,
    pub full_validate_calls: u64,
}
pub struct DefinitionWorkCapture {
    id: u64,
    clones: AtomicU64,
    validations: AtomicU64,
}
static ENABLED: AtomicBool = AtomicBool::new(false);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE: OnceLock<Mutex<Option<Arc<DefinitionWorkCapture>>>> = OnceLock::new();
impl DefinitionWorkCapture {
    /// Start a fresh epoch. Existing handles retain their own independent totals;
    /// replacing a capture never resets or transfers its counters.
    pub fn start() -> Arc<Self> {
        let capture = Arc::new(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            clones: AtomicU64::new(0),
            validations: AtomicU64::new(0),
        });
        let mut active = ACTIVE
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *active = Some(capture.clone());
        ENABLED.store(true, Ordering::Release);
        capture
    }
    /// Stop only this epoch. A stale handle cannot stop its replacement.
    pub fn stop(&self) {
        let Some(active) = ACTIVE.get() else { return };
        if let Ok(mut active) = active.lock() {
            if active.as_ref().is_some_and(|capture| capture.id == self.id) {
                ENABLED.store(false, Ordering::Release);
                *active = None;
            }
        }
    }
    /// Monotonic totals for this exact handle. Reads during concurrent work are
    /// not an atomic pair; join workers before reading a closed QA window.
    pub fn snapshot(&self) -> DefinitionWorkSnapshot {
        DefinitionWorkSnapshot {
            capture_id: self.id,
            full_clone_calls: self.clones.load(Ordering::Relaxed),
            full_validate_calls: self.validations.load(Ordering::Relaxed),
        }
    }
}
pub fn start_definition_work_capture() -> Arc<DefinitionWorkCapture> {
    DefinitionWorkCapture::start()
}
pub fn definition_work_observation_enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}
fn record(clone: bool) {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    // Bind once under the same lock used for start/stop. This attempt cannot
    // change owner if another capture replaces ACTIVE immediately afterwards.
    let Some(owner) = ACTIVE
        .get()
        .and_then(|active| active.lock().ok().and_then(|active| active.clone()))
    else {
        return;
    };
    if clone {
        owner.clones.fetch_add(1, Ordering::Relaxed);
    } else {
        owner.validations.fetch_add(1, Ordering::Relaxed);
    }
}
pub(crate) fn record_full_clone() {
    record(true);
}
pub(crate) fn record_full_validate() {
    record(false);
}
