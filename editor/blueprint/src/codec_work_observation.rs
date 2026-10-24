//! Opt-in process-wide complete-codec observations. Counts are attempts, not
//! successful edits or bytes. Typed adapter passes and actual standalone codecs
//! are separate fields: they can nest and must not be summed as unique calls.
use serde::Serialize;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BlueprintCodecWorkSnapshot {
    pub capture_id: u64,
    pub document_decodes: u64,
    pub document_encodes: u64,
    pub typed_decode_attempts: u64,
    pub typed_encode_attempts: u64,
    pub graph_projection_clones: u64,
    pub graph_projection_clone_nodes: u64,
    pub graph_projection_clone_edges: u64,
}
pub struct BlueprintCodecWorkCapture {
    id: u64,
    counters: [AtomicU64; 7],
}
static ENABLED: AtomicBool = AtomicBool::new(false);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE: OnceLock<Mutex<Option<Arc<BlueprintCodecWorkCapture>>>> = OnceLock::new();
impl BlueprintCodecWorkCapture {
    /// Fresh process-wide epoch; old handles never reset or transfer totals.
    pub fn start() -> Arc<Self> {
        let owner = Arc::new(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            counters: std::array::from_fn(|_| AtomicU64::new(0)),
        });
        let mut active = ACTIVE
            .get_or_init(|| Mutex::new(None))
            .lock()
            .expect("Blueprint codec capture lock");
        *active = Some(owner.clone());
        ENABLED.store(true, Ordering::Release);
        owner
    }
    /// A stale epoch handle cannot stop its replacement.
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
    /// Join concurrent workers before reading a closed QA window. No reset.
    pub fn snapshot(&self) -> BlueprintCodecWorkSnapshot {
        BlueprintCodecWorkSnapshot {
            capture_id: self.id,
            document_decodes: self.counters[0].load(Ordering::Relaxed),
            document_encodes: self.counters[1].load(Ordering::Relaxed),
            typed_decode_attempts: self.counters[2].load(Ordering::Relaxed),
            typed_encode_attempts: self.counters[3].load(Ordering::Relaxed),
            graph_projection_clones: self.counters[4].load(Ordering::Relaxed),
            graph_projection_clone_nodes: self.counters[5].load(Ordering::Relaxed),
            graph_projection_clone_edges: self.counters[6].load(Ordering::Relaxed),
        }
    }
}
pub(crate) fn record(kind: usize) {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    let Some(owner) = ACTIVE
        .get()
        .and_then(|a| a.lock().ok().and_then(|a| a.clone()))
    else {
        return;
    };
    owner.counters[kind].fetch_add(1, Ordering::Relaxed);
}

/// The actual BlueprintEditor Clone entry records one selected-graph projection
/// copy and its vector lengths. Disabled recording does not inspect the graph.
pub(crate) fn record_graph_clone(editor: &crate::BlueprintEditor) {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    let Some(owner) = ACTIVE
        .get()
        .and_then(|active| active.lock().ok().and_then(|active| active.clone()))
    else {
        return;
    };
    owner.counters[4].fetch_add(1, Ordering::Relaxed);
    owner.counters[5].fetch_add(editor.nodes.len() as u64, Ordering::Relaxed);
    owner.counters[6].fetch_add(editor.connections.len() as u64, Ordering::Relaxed);
}
