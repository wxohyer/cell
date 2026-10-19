//! A font-only process cache. Sources/catalogs never pin parsed outlines permanently.
use super::{FontLoadError, data::FaceData};
use fontdue::{Font, FontSettings};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock, Weak},
};

const DEFAULT_READY_FACES: usize = 4;
const MAX_IDLE_RECORDS: usize = 128;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FontCacheStats {
    pub ready_faces: usize,
    pub inflight: usize,
    pub hits: u64,
    pub parses: u64,
    pub failures: u64,
    pub evictions: u64,
    pub parse_microseconds: u64,
}

pub(super) struct ParsedFaceCache {
    state: Mutex<State>,
    /// At most one producer expands outlines in this cache at a time. No cache map lock is held.
    parse_gate: Mutex<()>,
    ready_limit: usize,
}
#[derive(Default)]
struct State {
    entries: BTreeMap<uuid::Uuid, Entry>,
    tick: u64,
    stats: FontCacheStats,
}
struct Entry {
    source: Weak<FaceData>,
    used: u64,
    value: Value,
}
enum Value {
    Ready(Arc<Font>),
    Parsing(Arc<Flight>),
    Failed(FontLoadError),
}
struct Flight {
    result: Mutex<Option<Result<Arc<Font>, FontLoadError>>>,
    #[cfg(not(target_arch = "wasm32"))]
    ready: std::sync::Condvar,
}
struct Completion<'a> {
    cache: &'a ParsedFaceCache,
    key: uuid::Uuid,
    flight: &'a Flight,
    done: bool,
}
impl Drop for Completion<'_> {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let error = FontLoadError::Invalid("font outline preparation was interrupted");
        {
            let mut state = lock(&self.cache.state);
            if let Some(entry) = state.entries.get_mut(&self.key) {
                entry.value = Value::Failed(error);
            }
            state.stats.failures = state.stats.failures.saturating_add(1);
        }
        self.flight.complete(Err(error));
    }
}
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
impl Flight {
    fn new() -> Self {
        Self {
            result: Mutex::new(None),
            #[cfg(not(target_arch = "wasm32"))]
            ready: std::sync::Condvar::new(),
        }
    }
    fn wait(&self) -> Result<Arc<Font>, FontLoadError> {
        let mut result = lock(&self.result);
        #[cfg(not(target_arch = "wasm32"))]
        while result.is_none() {
            result = self
                .ready
                .wait(result)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        result.clone().unwrap_or(Err(FontLoadError::Invalid(
            "font preparation is already in progress",
        )))
    }
    fn complete(&self, result: Result<Arc<Font>, FontLoadError>) {
        *lock(&self.result) = Some(result);
        #[cfg(not(target_arch = "wasm32"))]
        self.ready.notify_all();
    }
}
impl ParsedFaceCache {
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<ParsedFaceCache>> = OnceLock::new();
        SHARED
            .get_or_init(|| Arc::new(Self::new(DEFAULT_READY_FACES)))
            .clone()
    }
    fn new(ready_limit: usize) -> Self {
        Self {
            state: Mutex::new(State::default()),
            parse_gate: Mutex::new(()),
            ready_limit,
        }
    }
    pub fn acquire(&self, source: &Arc<FaceData>) -> Result<Arc<Font>, FontLoadError> {
        let (flight, producer) = {
            let mut state = lock(&self.state);
            state.tick = state.tick.saturating_add(1);
            let tick = state.tick;
            if let Some(entry) = state.entries.get_mut(&source.key) {
                entry.used = tick;
                match &entry.value {
                    Value::Ready(font) => {
                        let font = font.clone();
                        state.stats.hits = state.stats.hits.saturating_add(1);
                        return Ok(font);
                    }
                    Value::Failed(error) => return Err(*error),
                    Value::Parsing(flight) => (flight.clone(), false),
                }
            } else {
                let flight = Arc::new(Flight::new());
                state.entries.insert(
                    source.key,
                    Entry {
                        source: Arc::downgrade(source),
                        used: tick,
                        value: Value::Parsing(flight.clone()),
                    },
                );
                (flight, true)
            }
        };
        if !producer {
            return flight.wait();
        }
        let mut completion = Completion {
            cache: self,
            key: source.key,
            flight: &flight,
            done: false,
        };
        // Parsing is synchronous in this first implementation. Reentrant WASM preparation never
        // blocks on a Condvar; asynchronous font swapping is deliberately not introduced here.
        let gate = lock(&self.parse_gate);
        let started = web_time::Instant::now();
        let result = source.with_bytes(|bytes| {
            Font::from_bytes(
                bytes,
                FontSettings {
                    collection_index: source.collection_index,
                    ..Default::default()
                },
            )
            .map(Arc::new)
            .map_err(FontLoadError::Invalid)
        });
        let elapsed = started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
        drop(gate);
        {
            let mut state = lock(&self.state);
            state.stats.parses = state.stats.parses.saturating_add(1);
            state.stats.parse_microseconds = state.stats.parse_microseconds.saturating_add(elapsed);
            if result.is_err() {
                state.stats.failures = state.stats.failures.saturating_add(1);
            }
            if let Some(entry) = state.entries.get_mut(&source.key) {
                entry.value = match &result {
                    Ok(font) => Value::Ready(font.clone()),
                    Err(error) => Value::Failed(*error),
                };
            }
        }
        flight.complete(result.clone());
        completion.done = true;
        self.trim(false);
        result
    }
    /// Soft face-count policy only. fontdue's opaque outline heaps are not a hard byte budget.
    /// Active caller Arcs are never evicted; they may temporarily exceed this idle cache target.
    pub fn trim_unused(&self) -> usize {
        self.trim(true)
    }
    fn trim(&self, all: bool) -> usize {
        // Move victims out under the lock, destroy potentially large font heaps after unlocking.
        let retired = {
            let mut state = lock(&self.state);
            let mut retired = Vec::new();
            loop {
                let ready = state
                    .entries
                    .values()
                    .filter(|e| matches!(&e.value, Value::Ready(_)))
                    .count();
                let victim = state
                    .entries
                    .iter()
                    .filter(|(_, entry)| match &entry.value {
                        Value::Ready(font) => {
                            Arc::strong_count(font) == 1
                                && (all
                                    || ready > self.ready_limit
                                    || entry.source.strong_count() == 0)
                        }
                        Value::Failed(_) => {
                            entry.source.strong_count() == 0
                                || state.entries.len() > MAX_IDLE_RECORDS
                        }
                        Value::Parsing(_) => false,
                    })
                    .min_by_key(|(_, entry)| entry.used)
                    .map(|(key, _)| *key);
                let Some(key) = victim else { break };
                retired.push(state.entries.remove(&key).unwrap());
                state.stats.evictions = state.stats.evictions.saturating_add(1);
            }
            retired
        };
        let count = retired.len();
        drop(retired);
        count
    }
    pub fn stats(&self) -> FontCacheStats {
        let state = lock(&self.state);
        let mut stats = state.stats;
        stats.ready_faces = state
            .entries
            .values()
            .filter(|e| matches!(&e.value, Value::Ready(_)))
            .count();
        stats.inflight = state
            .entries
            .values()
            .filter(|e| matches!(&e.value, Value::Parsing(_)))
            .count();
        stats
    }
    #[cfg(test)]
    pub fn isolated() -> Arc<Self> {
        Arc::new(Self::new(DEFAULT_READY_FACES))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{data::FaceBytes, manager::test_font_bytes};
    use super::*;

    #[test]
    fn trim_drops_idle_outlines_but_not_active_lease_or_stable_source() {
        let source = FaceData::new(FaceBytes::Static(test_font_bytes()), 0).unwrap();
        let cache = ParsedFaceCache::isolated();
        let lease = cache.acquire(&source).unwrap();
        assert_eq!(cache.trim_unused(), 0);
        assert!(Arc::ptr_eq(&lease, &cache.acquire(&source).unwrap()));
        drop(lease);
        assert_eq!(cache.trim_unused(), 1);
        assert_eq!(cache.stats().ready_faces, 0);
        assert!(cache.acquire(&source).unwrap().has_glyph('A'));
        assert_eq!(cache.stats().parses, 2);
    }

    #[test]
    fn malformed_face_failure_is_cached_until_its_source_retires() {
        let source = Arc::new(FaceData {
            key: uuid::Uuid::new_v4(),
            collection_index: 0,
            bytes: FaceBytes::Application(Arc::from(&b"invalid font"[..])),
        });
        let cache = ParsedFaceCache::isolated();
        assert!(cache.acquire(&source).is_err());
        assert!(cache.acquire(&source).is_err());
        assert_eq!(cache.stats().parses, 1);
        assert_eq!(cache.stats().failures, 1);
        drop(source);
        assert_eq!(cache.trim_unused(), 1);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn concurrent_first_use_parses_exactly_once_and_shares_arc() {
        let cache = ParsedFaceCache::isolated();
        let source = FaceData::new(FaceBytes::Static(test_font_bytes()), 0).unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(4));
        let jobs = (0..4)
            .map(|_| {
                let (cache, source, barrier) = (cache.clone(), source.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    cache.acquire(&source).unwrap()
                })
            })
            .collect::<Vec<_>>();
        let fonts = jobs
            .into_iter()
            .map(|job| job.join().unwrap())
            .collect::<Vec<_>>();
        assert!(fonts.iter().all(|font| Arc::ptr_eq(font, &fonts[0])));
        assert_eq!(cache.stats().parses, 1);
    }
}
