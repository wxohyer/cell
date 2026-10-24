//! Process-wide counterpart to explicitly enabled same-thread UI QA observations.
//! Default disabled recording does not allocate, lock, encode or traverse a body.
use super::UiAuthorWorkStats;
use serde::Serialize;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct UiAuthorWorkSnapshot {
    pub capture_id: u64,
    pub work: UiAuthorWorkStats,
}
pub struct UiAuthorWorkCapture {
    id: u64,
    work: Mutex<UiAuthorWorkStats>,
}
static ENABLED: AtomicBool = AtomicBool::new(false);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE: OnceLock<Mutex<Option<Arc<UiAuthorWorkCapture>>>> = OnceLock::new();
impl UiAuthorWorkCapture {
    /// Start a fresh epoch across all Native workers/wasm calls. Existing handle
    /// snapshots retain independent totals. No implicit reset is performed.
    pub fn start() -> Arc<Self> {
        let owner = Arc::new(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            work: Mutex::new(UiAuthorWorkStats::default()),
        });
        let mut active = ACTIVE
            .get_or_init(|| Mutex::new(None))
            .lock()
            .expect("UI author work capture lock");
        *active = Some(owner.clone());
        ENABLED.store(true, Ordering::Release);
        owner
    }
    /// Stop only this capture; a stale handle cannot stop a replacement.
    pub fn stop(&self) {
        if let Some(active) = ACTIVE.get() {
            if let Ok(mut active) = active.lock() {
                if active.as_ref().is_some_and(|a| a.id == self.id) {
                    ENABLED.store(false, Ordering::Release);
                    *active = None;
                }
            }
        }
    }
    /// Read this exact capture. Join workers before reading a closed QA window.
    pub fn snapshot(&self) -> UiAuthorWorkSnapshot {
        UiAuthorWorkSnapshot {
            capture_id: self.id,
            work: *self.work.lock().expect("UI author work snapshot lock"),
        }
    }
}
pub(super) fn record(update: impl Fn(&mut UiAuthorWorkStats)) {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    let Some(owner) = ACTIVE
        .get()
        .and_then(|a| a.lock().ok().and_then(|a| a.clone()))
    else {
        return;
    };
    if let Ok(mut work) = owner.work.lock() {
        update(&mut work);
    }
}
