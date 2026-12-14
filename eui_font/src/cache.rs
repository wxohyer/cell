//! 有界共享后端元数据缓存，不在此持有 Fontdue 字体或展开轮廓。
use super::{
    FontLoadError,
    backend::{BackendError, BackendFace, BackendLimits, BackendStats},
    data::FaceData,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock, Weak},
};

/// 共享字体后端的累计工作计数和临时峰值，用于区分缓存命中、准备、栅格化与驱逐。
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
    /// 严格 hint 遇到 CVT 索引错误或内置等宽字体的 LOOPCALL 超限后，无指令重画单字形的尝试次数。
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
/// 当前由缓存拥有的驻留量。已知载荷不等于传递堆大小或操作系统占用。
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
    /// 按引用计入坐标载荷与共享 Arc/值块，已包含前述容量字段，不能重复相加；
    /// 不代表去重后的物理堆。
    pub hint_key_coordinate_owner_conservative_bytes: usize,
    pub opaque_heap_bytes: Option<usize>,
}
/// 一个来源的后端结果、验证状态和最近访问时钟；弱来源引用避免额外固定目录。
struct Entry {
    source: Weak<FaceData>,
    value: Result<Arc<BackendFace>, FontLoadError>,
    used: u64,
    validated: bool,
}
/// 后端缓存锁内的条目、活动作用域计数与累计统计。
#[derive(Default)]
struct State {
    entries: BTreeMap<uuid::Uuid, Entry>,
    tick: u64,
    active_scopes: usize,
    totals: BackendCacheStats,
}
/// 按不可变来源 UUID 共享后端字体面的有界缓存。
/// 互斥状态拥有条目与统计，调用者 Arc 租约及活动作用域共同阻止过早驱逐。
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
    /// 仅必需表校验同步执行；整形/hint 数据保持惰性。
    pub fn acquire(&self, source: &Arc<FaceData>) -> Result<Arc<BackendFace>, FontLoadError> {
        self.acquire_with_validator(source, |face| face.validate(BackendLimits::default()))
    }
    /// 候选注册保留源身份，不打开字节。布局覆盖查询只验证实际需要的字体；
    /// 显式应用注册使用 acquire。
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
            // 锁顺序为元数据缓存 → 后端拥有者；后端不得重入本缓存。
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
            // 字体源暂不可用、分配失败或资源拒绝不能永久缓存为损坏；
            // 调用者显式重试时应通过同一稳定源重试。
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
        // 返回的 Arc 仍是活动租约，因此本次清理不能退役刚准入的字体。
        // 仅注册的调用方和获取失败也会执行清理。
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
    /// 退役未租用候选前，把实际参与整形的字体标为最近使用。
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
        // 收集完整链时会先固定前部条目，之后才重新获取后部已准备字体。
        // 此时清理会仅因前部冷候选被固定而驱逐后部。最后一个作用域 Drop 在租约结束后清理；
        // 直接/无作用域调用仍会收敛，显式压力裁减保留原租约保护。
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
            let Some(entry) = victim.and_then(|key| state.entries.remove(&key)) else {
                break;
            };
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn isolated() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            ready_limit: 4,
        })
    }
}

/// 先于临时字体租约声明，确保所有退出路径都先释放租约再清理。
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
        // retire() 在互斥锁内重查，防止计数降为零后并发新建作用域；
        // 不得复用锁外“最后作用域”的判断。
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
    use crate::{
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
            // 无论由哪个线程请求、此前哪个作用域是否刚 Drop，
            // retire() 都必须在自己的互斥锁内重新检查活动作用域。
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
    use crate::{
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
        // 内容相等的默认实例与预留空容量实例复用原槽。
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
