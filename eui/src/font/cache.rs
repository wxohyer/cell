//! Bounded shared backend metadata owners. No Fontdue font or outline expansion exists here.
use super::{
    FontLoadError,
    backend::{BackendError, BackendFace, BackendLimits, BackendStats},
    data::FaceData,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock, Weak},
};

/// Compatibility diagnostic for the retired Fontdue cache. Its counters remain zero;
/// use BackendCacheStats for the actual production backend.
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
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BackendCacheStats {
    pub metadata_faces: usize,
    pub metadata_builds: u64,
    pub hits: u64,
    pub failures: u64,
    pub evictions: u64,
    pub source_accesses: u64,
    pub shaper_builds: u64,
    pub style_builds: u64,
    pub hint_builds: u64,
    /// Glyph-local unhinted retries after a typed strict-hint CVT index failure.
    pub hint_compatibility_retries: u64,
    pub outline_draws: u64,
    pub rasterizations: u64,
    pub draw_scratch_peak: usize,
    pub rgba_peak: usize,
    pub path_peak: usize,
}
struct Entry {
    source: Weak<FaceData>,
    value: Result<Arc<BackendFace>, FontLoadError>,
    used: u64,
    validated: bool,
}
#[derive(Default)]
struct State {
    entries: BTreeMap<uuid::Uuid, Entry>,
    tick: u64,
    totals: BackendCacheStats,
}
pub(super) struct BackendFaceCache {
    state: Mutex<State>,
    ready_limit: usize,
}
fn add_backend(output: &mut BackendCacheStats, stats: &BackendStats) {
    output.source_accesses = output.source_accesses.saturating_add(stats.source_accesses);
    output.shaper_builds = output.shaper_builds.saturating_add(stats.shaper_builds);
    output.style_builds = output.style_builds.saturating_add(stats.style_builds);
    output.hint_builds = output.hint_builds.saturating_add(stats.hint_builds);
    output.hint_compatibility_retries = output
        .hint_compatibility_retries
        .saturating_add(stats.hint_compatibility_retries);
    output.outline_draws = output.outline_draws.saturating_add(stats.outline_draws);
    output.rasterizations = output.rasterizations.saturating_add(stats.rasterizations);
    output.draw_scratch_peak = output.draw_scratch_peak.max(stats.draw_scratch_peak);
    output.rgba_peak = output.rgba_peak.max(stats.rgba_peak);
    output.path_peak = output.path_peak.max(stats.path_peak);
}
impl BackendFaceCache {
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<BackendFaceCache>> = OnceLock::new();
        SHARED
            .get_or_init(|| {
                Arc::new(Self {
                    state: Mutex::new(State::default()),
                    ready_limit: 4,
                })
            })
            .clone()
    }
    /// Only required table validation is synchronous; shaper/hint data stays lazy.
    pub fn acquire(&self, source: &Arc<FaceData>) -> Result<Arc<BackendFace>, FontLoadError> {
        self.acquire_with_validator(source, |face| face.validate(BackendLimits::default()))
    }
    /// Candidate registration preserves source identity without opening its bytes. Layout
    /// coverage validates only faces it actually needs; explicit app registration uses acquire.
    pub fn acquire_candidate(
        &self,
        source: &Arc<FaceData>,
    ) -> Result<Arc<BackendFace>, FontLoadError> {
        let result = (|| {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.tick = state.tick.wrapping_add(1);
            let tick = state.tick;
            if let Some(entry) = state.entries.get_mut(&source.key) {
                entry.used = tick;
                let value = entry.value.clone();
                state.totals.hits = state.totals.hits.saturating_add(1);
                return value;
            }
            let value = Arc::new(BackendFace::new(source.clone()));
            state.totals.metadata_builds = state.totals.metadata_builds.saturating_add(1);
            state.entries.insert(
                source.key,
                Entry {
                    source: Arc::downgrade(source),
                    value: Ok(value.clone()),
                    used: tick,
                    validated: false,
                },
            );
            Ok(value)
        })();
        self.retire_idle();
        result
    }
    fn acquire_with_validator(
        &self,
        source: &Arc<FaceData>,
        validate: impl FnOnce(&BackendFace) -> super::backend::Result<()>,
    ) -> Result<Arc<BackendFace>, FontLoadError> {
        let result = (|| {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.tick = state.tick.wrapping_add(1);
            let tick = state.tick;
            let existing = state.entries.get_mut(&source.key).map(|entry| {
                entry.used = tick;
                (entry.value.clone(), entry.validated)
            });
            let face = if let Some((value, validated)) = existing {
                state.totals.hits = state.totals.hits.saturating_add(1);
                if validated || value.is_err() {
                    return value;
                }
                value?
            } else {
                state.totals.metadata_builds = state.totals.metadata_builds.saturating_add(1);
                Arc::new(BackendFace::new(source.clone()))
            };
            // Lock order is metadata cache -> backend owner. Backend never reenters this cache.
            let validated = validate(&face);
            let stable = matches!(
                validated,
                Ok(()) | Err(BackendError::Invalid(_) | BackendError::Unsupported(_))
            );
            let result = validated
                .map(|()| face)
                .map_err(super::measurement::backend_error);
            if result.is_err() {
                state.totals.failures = state.totals.failures.saturating_add(1);
            }
            // A temporarily unavailable source, allocation failure or resource refusal must
            // be retried through the same stable source once the caller explicitly retries.
            if stable {
                state.entries.insert(
                    source.key,
                    Entry {
                        source: Arc::downgrade(source),
                        value: result.clone(),
                        used: tick,
                        validated: true,
                    },
                );
            }
            result
        })();
        // The returned Arc is still a live lease, so this cannot retire the admitted face.
        // This sweep also runs for register-only users and failed acquisition.
        self.retire_idle();
        result
    }
    pub fn scope(self: &Arc<Self>) -> BackendCacheScope {
        BackendCacheScope(self.clone())
    }
    /// Keep the actual shaped faces most recent before retiring unleased candidates.
    pub fn touch(&self, keys: impl IntoIterator<Item = uuid::Uuid>) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for key in keys {
            state.tick = state.tick.wrapping_add(1);
            let tick = state.tick;
            if let Some(entry) = state.entries.get_mut(&key) {
                entry.used = tick;
            }
        }
    }
    pub fn trim_unused(&self) -> usize {
        self.retire(true)
    }
    pub fn retire_idle(&self) -> usize {
        self.retire(false)
    }
    fn retire(&self, all: bool) -> usize {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut count = 0;
        loop {
            let ready = state.entries.values().filter(|e| e.value.is_ok()).count();
            let victim = state
                .entries
                .iter()
                .filter(|(_, entry)| match &entry.value {
                    Ok(value) => {
                        Arc::strong_count(value) == 1
                            && (all || ready > self.ready_limit || entry.source.strong_count() <= 1)
                    }
                    Err(_) => all || entry.source.strong_count() == 0 || state.entries.len() > 128,
                })
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| *key);
            let Some(key) = victim else { break };
            let entry = state.entries.remove(&key).unwrap();
            if let Ok(face) = entry.value {
                add_backend(&mut state.totals, &face.stats());
            }
            state.totals.evictions = state.totals.evictions.saturating_add(1);
            count += 1;
        }
        count
    }
    pub fn stats(&self) -> FontCacheStats {
        FontCacheStats::default()
    }
    pub fn backend_stats(&self) -> BackendCacheStats {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut stats = state.totals;
        for entry in state.entries.values() {
            if let Ok(face) = &entry.value {
                stats.metadata_faces += 1;
                add_backend(&mut stats, &face.stats());
            }
        }
        stats
    }
    #[cfg(test)]
    pub fn isolated() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            ready_limit: 4,
        })
    }
}

/// Declared before temporary face leases, so every exit path releases them before sweeping.
pub(super) struct BackendCacheScope(Arc<BackendFaceCache>);
impl Drop for BackendCacheScope {
    fn drop(&mut self) {
        self.0.retire_idle();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{data::FaceBytes, manager::test_font_bytes};
    use super::*;
    fn source() -> Arc<FaceData> {
        FaceData::new(FaceBytes::Application(Arc::from(test_font_bytes())), 0).unwrap()
    }
    #[test]
    fn a_lazy_candidate_is_still_validated_by_explicit_application_registration() {
        let cache = BackendFaceCache::isolated();
        let source = source();
        let candidate = cache.acquire_candidate(&source).unwrap();
        assert_eq!(candidate.stats().source_accesses, 0);
        assert!(!cache.state.lock().unwrap().entries[&source.key].validated);
        let prepared = cache.acquire(&source).unwrap();
        assert!(Arc::ptr_eq(&candidate, &prepared));
        assert!(prepared.stats().source_accesses > 0);
        assert!(cache.state.lock().unwrap().entries[&source.key].validated);
    }
    #[test]
    fn acquisition_itself_bounds_unleased_metadata_without_successful_measurement() {
        let cache = BackendFaceCache::isolated();
        let mut sources = Vec::new();
        for _ in 0..20 {
            let source = source();
            cache.acquire(&source).unwrap();
            sources.push(source);
            assert!(cache.backend_stats().metadata_faces <= 4);
        }
        drop(sources);
        cache.retire_idle();
        assert_eq!(cache.backend_stats().metadata_faces, 0);
    }
    #[test]
    fn failed_scope_releases_all_unowned_sources_after_its_short_leases_end() {
        let cache = BackendFaceCache::isolated();
        let result: Result<(), FontLoadError> = (|| {
            let _retirement = cache.scope();
            let mut sources = Vec::new();
            let mut leases = Vec::new();
            for _ in 0..10 {
                let source = source();
                leases.push(cache.acquire(&source)?);
                sources.push(source);
            }
            assert_eq!(cache.backend_stats().metadata_faces, 10);
            Err(FontLoadError::AtlasCapacity)
        })();
        assert_eq!(result, Err(FontLoadError::AtlasCapacity));
        assert_eq!(cache.backend_stats().metadata_faces, 0);
    }
    #[test]
    fn temporary_source_allocation_and_budget_failures_allow_the_same_source_to_recover() {
        let cache = BackendFaceCache::isolated();
        for error in [
            BackendError::Source(FontLoadError::Invalid("source temporarily unavailable")),
            BackendError::Allocation,
            BackendError::Budget("temporary capacity"),
        ] {
            let source = source();
            assert!(
                cache
                    .acquire_with_validator(&source, |_| Err(error))
                    .is_err()
            );
            assert!(
                !cache
                    .state
                    .lock()
                    .unwrap()
                    .entries
                    .contains_key(&source.key)
            );
            assert!(cache.acquire(&source).is_ok());
        }
    }
    #[test]
    fn explicit_trim_removes_stable_failure_records_even_while_the_source_is_alive() {
        let cache = BackendFaceCache::isolated();
        let source = source();
        assert!(
            cache
                .acquire_with_validator(&source, |_| Err(BackendError::Invalid("damaged table")))
                .is_err()
        );
        assert!(
            cache
                .state
                .lock()
                .unwrap()
                .entries
                .contains_key(&source.key)
        );
        assert_eq!(cache.trim_unused(), 1);
        assert!(
            !cache
                .state
                .lock()
                .unwrap()
                .entries
                .contains_key(&source.key)
        );
        assert!(cache.acquire(&source).is_ok());
    }
}
