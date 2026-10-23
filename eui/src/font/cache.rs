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
    pub raster_batches: u64,
    pub raster_batch_requests: u64,
    pub glyf_validation_visits: u64,
    pub glyf_validation_points: u64,
    pub unopened_evictions: u64,
    pub opened_unprepared_evictions: u64,
    pub prepared_evictions: u64,
    pub auto_sweeps_deferred: u64,
}
/// Current cache-owned residency. Known payload is not transitive heap or OS footprint.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BackendCacheResidency {
    pub active_scopes: usize,
    pub ready_faces: usize,
    pub leased_faces: usize,
    pub idle_faces: usize,
    pub unopened_faces: usize,
    pub opened_unprepared_faces: usize,
    pub prepared_faces: usize,
    pub negative_entries: usize,
    pub shaper_owners: usize,
    pub style_owners: usize,
    pub hint_instances: usize,
    pub hint_slots_capacity: usize,
    pub owner_value_bytes: usize,
    pub hint_slots_payload_bytes: usize,
    pub hint_key_coords_capacity_bytes: usize,
    /// Per-reference coordinate payload plus shared Arc/value block; includes the
    /// previous capacity field, so do not add both. Not deduplicated physical heap.
    pub hint_key_coordinate_owner_conservative_bytes: usize,
    pub opaque_heap_bytes: Option<usize>,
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
    active_scopes: usize,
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
    output.raster_batches = output.raster_batches.saturating_add(stats.raster_batches);
    output.raster_batch_requests = output
        .raster_batch_requests
        .saturating_add(stats.raster_batch_requests);
    output.glyf_validation_visits = output
        .glyf_validation_visits
        .saturating_add(stats.glyf_validation_visits);
    output.glyf_validation_points = output
        .glyf_validation_points
        .saturating_add(stats.glyf_validation_points);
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
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.active_scopes = state
            .active_scopes
            .checked_add(1)
            .expect("backend scope count overflow");
        drop(state);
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
        // Full-chain collection pins its front entries before later prepared faces are
        // reacquired. Sweeping here would evict the latter solely because the cold front
        // is pinned. Final scope Drop sweeps after leases end; direct/unscoped callers
        // still converge and explicit pressure trim keeps its original lease protection.
        if !all && state.active_scopes != 0 {
            state.totals.auto_sweeps_deferred = state.totals.auto_sweeps_deferred.saturating_add(1);
            return 0;
        }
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
                let stats = face.stats();
                let resident = face.resident_stats();
                if resident.shaper_ready || resident.styles_ready || resident.hint_instances != 0 {
                    state.totals.prepared_evictions =
                        state.totals.prepared_evictions.saturating_add(1);
                } else if stats.source_accesses == 0 {
                    state.totals.unopened_evictions =
                        state.totals.unopened_evictions.saturating_add(1);
                } else {
                    state.totals.opened_unprepared_evictions =
                        state.totals.opened_unprepared_evictions.saturating_add(1);
                }
                add_backend(&mut state.totals, &stats);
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
    pub fn residency(&self) -> BackendCacheResidency {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut result = BackendCacheResidency {
            active_scopes: state.active_scopes,
            opaque_heap_bytes: Some(0),
            ..Default::default()
        };
        for entry in state.entries.values() {
            let Ok(face) = &entry.value else {
                result.negative_entries += 1;
                continue;
            };
            result.ready_faces += 1;
            if Arc::strong_count(face) > 1 {
                result.leased_faces += 1;
            } else {
                result.idle_faces += 1;
            }
            let stats = face.stats();
            let resident = face.resident_stats();
            if resident.shaper_ready || resident.styles_ready || resident.hint_instances != 0 {
                result.prepared_faces += 1;
            } else if stats.source_accesses == 0 {
                result.unopened_faces += 1;
            } else {
                result.opened_unprepared_faces += 1;
            }
            result.shaper_owners += usize::from(resident.shaper_ready);
            result.style_owners += usize::from(resident.styles_ready);
            result.hint_instances = result
                .hint_instances
                .saturating_add(resident.hint_instances);
            result.hint_slots_capacity = result
                .hint_slots_capacity
                .saturating_add(resident.hint_slots_capacity);
            result.owner_value_bytes = result
                .owner_value_bytes
                .saturating_add(resident.owner_value_bytes);
            result.hint_slots_payload_bytes = result
                .hint_slots_payload_bytes
                .saturating_add(resident.hint_slots_payload_bytes);
            result.hint_key_coords_capacity_bytes = result
                .hint_key_coords_capacity_bytes
                .saturating_add(resident.hint_key_coords_capacity_bytes);
            result.hint_key_coordinate_owner_conservative_bytes = result
                .hint_key_coordinate_owner_conservative_bytes
                .saturating_add(resident.hint_key_coordinate_owner_conservative_bytes);
            result.opaque_heap_bytes = match (result.opaque_heap_bytes, resident.opaque_heap_bytes)
            {
                (Some(a), Some(b)) => a.checked_add(b),
                _ => None,
            };
        }
        result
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
        {
            let mut state = self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.active_scopes = state
                .active_scopes
                .checked_sub(1)
                .expect("unbalanced backend scope");
        }
        // retire() rechecks under its mutex in case a new concurrent scope began after
        // decrement-to-zero. Never reuse an unlocked 'last scope' decision.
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

#[cfg(test)]
mod scoped_retirement_tests {
    use super::*;
    use crate::font::{
        backend::{InstanceKey, RunScript},
        data::FaceBytes,
        manager::test_font_bytes,
    };
    fn sources(count: usize) -> Vec<Arc<FaceData>> {
        (0..count)
            .map(|_| FaceData::new(FaceBytes::Static(test_font_bytes()), 0).unwrap())
            .collect()
    }
    fn prepare(face: &BackendFace) {
        let key = InstanceKey::new(24.0, &[], true).unwrap();
        let run = face
            .shape("A", 0, &key, RunScript::Latin, BackendLimits::default())
            .unwrap();
        face.outline(run.glyphs[0].glyph, &key, BackendLimits::default())
            .unwrap();
    }
    #[test]
    fn a_prepared_late_face_survives_the_pinned_candidate_frontier() {
        let cache = BackendFaceCache::isolated();
        let sources = sources(6);
        let early = cache.acquire_candidate(&sources[0]).unwrap();
        prepare(&early);
        let late = cache.acquire_candidate(&sources[5]).unwrap();
        prepare(&late);
        let late_weak = Arc::downgrade(&late);
        let before = late.stats();
        drop(early);
        drop(late);
        cache.acquire_candidate(&sources[1]).unwrap();
        cache.acquire_candidate(&sources[2]).unwrap();
        cache.touch([sources[0].key, sources[5].key]);
        let scope = cache.scope();
        let mut leases = Vec::new();
        for source in &sources[..4] {
            leases.push(cache.acquire_candidate(source).unwrap());
        }
        assert!(
            late_weak.upgrade().is_some(),
            "a most-recent prepared owner must not be evicted only because earlier candidates are pinned"
        );
        leases.push(cache.acquire_candidate(&sources[4]).unwrap());
        leases.push(cache.acquire_candidate(&sources[5]).unwrap());
        assert!(Arc::ptr_eq(
            &late_weak.upgrade().unwrap(),
            leases.last().unwrap()
        ));
        prepare(leases.last().unwrap());
        assert_eq!(
            leases.last().unwrap().stats().shaper_builds,
            before.shaper_builds
        );
        assert_eq!(
            leases.last().unwrap().stats().hint_builds,
            before.hint_builds
        );
        cache.touch([sources[0].key, sources[5].key]);
        assert_eq!(cache.residency().active_scopes, 1);
        drop(leases);
        drop(scope);
        assert!(cache.residency().ready_faces <= 4);
        assert!(late_weak.upgrade().is_some());
        assert_eq!(cache.backend_stats().prepared_evictions, 0);
    }
    #[test]
    fn nested_scope_early_error_and_unwind_balance_before_final_retirement() {
        let cache = BackendFaceCache::isolated();
        let sources = sources(6);
        let outer = cache.scope();
        let result: Result<(), FontLoadError> = (|| {
            let _inner = cache.scope();
            let leases: Vec<_> = sources
                .iter()
                .map(|source| cache.acquire_candidate(source).unwrap())
                .collect();
            assert_eq!(cache.residency().active_scopes, 2);
            drop(leases);
            Err(FontLoadError::AtlasCapacity)
        })();
        assert_eq!(result, Err(FontLoadError::AtlasCapacity));
        assert_eq!(cache.residency().active_scopes, 1);
        assert_eq!(cache.residency().ready_faces, 6);
        drop(outer);
        assert_eq!(cache.residency().active_scopes, 0);
        assert!(cache.residency().ready_faces <= 4);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _scope = cache.scope();
            let _lease = cache.acquire_candidate(&sources[0]).unwrap();
            panic!("injected caller unwind");
        }));
        assert!(result.is_err());
        assert_eq!(cache.residency().active_scopes, 0);
        assert!(cache.residency().ready_faces <= 4);
    }
    #[test]
    fn explicit_pressure_trim_still_respects_live_leases_inside_a_scope() {
        let cache = BackendFaceCache::isolated();
        let sources = sources(6);
        let scope = cache.scope();
        let live = cache.acquire_candidate(&sources[0]).unwrap();
        for source in &sources[1..] {
            cache.acquire_candidate(source).unwrap();
        }
        assert_eq!(cache.residency().ready_faces, 6);
        assert_eq!(cache.trim_unused(), 5);
        assert_eq!(cache.residency().ready_faces, 1);
        assert!(Arc::ptr_eq(
            &live,
            &cache.acquire_candidate(&sources[0]).unwrap()
        ));
        drop(live);
        drop(scope);
        assert_eq!(cache.residency().active_scopes, 0);
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn concurrent_scope_drop_does_not_sweep_another_collectors_idle_candidates() {
        use std::sync::Barrier;
        let cache = BackendFaceCache::isolated();
        let sources = sources(6);
        let barrier = Arc::new(Barrier::new(2));
        let a = cache.scope();
        std::thread::scope(|threads| {
            let worker_cache = cache.clone();
            let sources = &sources;
            let worker_barrier = barrier.clone();
            threads.spawn(move || {
                let b = worker_cache.scope();
                let leases: Vec<_> = sources
                    .iter()
                    .map(|source| worker_cache.acquire_candidate(source).unwrap())
                    .collect();
                drop(leases);
                drop(b);
                worker_barrier.wait();
                worker_barrier.wait();
            });
            barrier.wait();
            assert_eq!(cache.residency().active_scopes, 1);
            assert_eq!(cache.residency().ready_faces, 6);
            // retire() must recheck the scope under its own mutex, regardless of which
            // thread requested it or whether some previous scope just reached Drop.
            assert_eq!(cache.retire_idle(), 0);
            barrier.wait();
        });
        drop(a);
        assert_eq!(cache.residency().active_scopes, 0);
        assert!(cache.residency().ready_faces <= 4);
    }
    #[test]
    fn residency_separates_unopened_shells_prepared_opaque_state_and_retired_work() {
        let cache = BackendFaceCache::isolated();
        let sources = sources(1);
        let face = cache.acquire_candidate(&sources[0]).unwrap();
        let cold = cache.residency();
        assert_eq!(cold.unopened_faces, 1);
        assert_eq!(cold.opaque_heap_bytes, Some(0));
        cache.acquire(&sources[0]).unwrap();
        let opened = cache.residency();
        assert_eq!(opened.opened_unprepared_faces, 1);
        assert_eq!(opened.prepared_faces, 0);
        prepare(&face);
        let prepared = cache.residency();
        assert_eq!(prepared.prepared_faces, 1);
        assert_eq!(prepared.shaper_owners, 1);
        assert_eq!(prepared.hint_instances, 1);
        assert_eq!(prepared.opaque_heap_bytes, None);
        drop(face);
        cache.trim_unused();
        assert_eq!(cache.residency().ready_faces, 0);
        assert_eq!(cache.residency().opaque_heap_bytes, Some(0));
        assert!(cache.backend_stats().shaper_builds > 0);
    }
}

#[cfg(test)]
mod coordinate_owner_residency_tests {
    use super::*;
    use crate::font::{
        backend::{InstanceKey, RunScript},
        data::FaceBytes,
        manager::test_font_bytes,
    };

    #[test]
    fn aggregate_owner_charge_keeps_payload_field_and_hint_slot_limits_distinct() {
        let cache = BackendFaceCache::isolated();
        let source = FaceData::new(FaceBytes::Static(test_font_bytes()), 0).unwrap();
        let face = cache.acquire(&source).unwrap();
        let key = InstanceKey::reserved_empty_coordinates_for_test(18.25, true, 8);
        let run = face
            .shape("A", 0, &key, RunScript::Latin, BackendLimits::default())
            .unwrap();
        face.outline(run.glyphs[0].glyph, &key, BackendLimits::default())
            .unwrap();
        let resident = face.resident_stats();
        assert_eq!(resident.hint_instances, 1);
        assert_eq!(
            resident.hint_key_coords_capacity_bytes,
            key.coordinates_bytes()
        );
        assert_eq!(
            resident.hint_key_coordinate_owner_conservative_bytes,
            key.coordinates_conservative_bytes().unwrap()
        );
        assert!(
            resident.hint_key_coordinate_owner_conservative_bytes
                > resident.hint_key_coords_capacity_bytes
        );
        let aggregate = cache.residency();
        assert_eq!(
            aggregate.hint_key_coords_capacity_bytes,
            resident.hint_key_coords_capacity_bytes
        );
        assert_eq!(
            aggregate.hint_key_coordinate_owner_conservative_bytes,
            resident.hint_key_coordinate_owner_conservative_bytes
        );
        // Content-equal default and reserved-empty instances reuse the original slot.
        let empty = InstanceKey::new(18.25, &[], true).unwrap();
        let before = face.stats().hint_builds;
        face.outline(run.glyphs[0].glyph, &empty, BackendLimits::default())
            .unwrap();
        assert_eq!(face.stats().hint_builds, before);
        assert_eq!(face.resident_stats().hint_instances, 1);
        assert_eq!(
            face.resident_stats().hint_key_coords_capacity_bytes,
            key.coordinates_bytes()
        );
        face.trim();
        let retired = cache.residency();
        assert_eq!(retired.hint_instances, 0);
        assert_eq!(retired.hint_key_coords_capacity_bytes, 0);
        assert_eq!(retired.hint_key_coordinate_owner_conservative_bytes, 0);
    }
}
