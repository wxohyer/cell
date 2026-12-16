//! 资源缓存的并发去重、取消回滚、托管配额与 LRU 淘汰单元测试。

use super::*;
use std::{
    pin::Pin,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    task::{Context, Wake},
};

fn managed_limits() -> ResourceCacheLimits {
    ResourceCacheLimits {
        max_raw_bytes: 8,
        max_decoded_bytes: 4096,
        max_scratch_bytes: 64,
        max_total_bytes: 8192,
        max_entries: 4,
        max_inflight: 2,
        max_waiters_per_key: 4,
    }
}
fn managed_cache(extra: u64) -> (ResourceCache, ManagedSourceAdmission) {
    let limits = managed_limits();
    let control = ResourceCache::managed_control_upper_bytes(limits).unwrap();
    let domain = ManagedSourceAdmission::new(
        ManagedSourceAdmission::control_layout_bytes().unwrap() + control + extra,
    )
    .unwrap();
    (
        ResourceCache::new_with_managed_admission(limits, domain.clone()).unwrap(),
        domain,
    )
}
#[test]
fn managed_atomic_add_known_exact_quota_and_overflow_preserve_receipt() {
    let (cache, domain) = managed_cache(17);
    let scope = cache.managed_scope().unwrap();
    let initial = scope.snapshot().unwrap();
    scope.atomic_add_known(17).unwrap();
    let full = scope.snapshot().unwrap();
    assert_eq!(full.live_reserved_bytes, initial.live_reserved_bytes + 17);
    assert_eq!(full.active_receipts, initial.active_receipts);
    let amount = scope.reserved_bytes().unwrap();
    assert!(matches!(
        scope.atomic_add_known(1),
        Err(ManagedSourceAdmissionError::LimitExceeded { .. })
    ));
    assert_eq!(scope.snapshot().unwrap(), full);
    assert_eq!(scope.reserved_bytes().unwrap(), amount);
    assert_eq!(
        scope.atomic_add_known(u64::MAX),
        Err(ManagedSourceAdmissionError::Overflow)
    );
    assert_eq!(scope.snapshot().unwrap(), full);
    assert!(scope.same_domain(&domain));
}
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn managed_atomic_add_known_real_concurrent_calls_never_lose_amounts() {
    let (cache, domain) = managed_cache(16);
    let scope = cache.managed_scope().unwrap();
    let initial = scope.snapshot().unwrap();
    let start = Arc::new(std::sync::Barrier::new(17));
    let workers: Vec<_> = (0..16)
        .map(|_| {
            let (scope, start) = (scope.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                scope.atomic_add_known(1)
            })
        })
        .collect();
    start.wait();
    for worker in workers {
        worker.join().unwrap().unwrap();
    }
    let full = domain.snapshot().unwrap();
    assert_eq!(full.live_reserved_bytes, initial.live_reserved_bytes + 16);
    assert_eq!(full.active_receipts, initial.active_receipts);
    assert!(scope.atomic_add_known(1).is_err());
    assert_eq!(scope.snapshot().unwrap(), full);
}

#[test]
fn managed_constructor_controls_precede_allocation_and_none_keeps_local_behavior() {
    let limits = managed_limits();
    let bytes = ResourceCache::managed_control_upper_bytes(limits).unwrap();
    let domain = ManagedSourceAdmission::new(
        ManagedSourceAdmission::control_layout_bytes().unwrap() + bytes - 1,
    )
    .unwrap();
    let before = domain.snapshot().unwrap();
    assert_eq!(
        ResourceCache::new_with_managed_admission(limits, domain.clone())
            .unwrap_err()
            .code(),
        Code::BudgetExceeded
    );
    assert_eq!(domain.snapshot().unwrap(), before);
    let (cache, domain) = managed_cache(1024);
    let scope = cache.managed_scope().unwrap();
    assert!(scope.same_domain(&domain));
    assert_eq!(scope.reserved_bytes().unwrap(), bytes);
    assert_eq!(
        scope.metadata_upper_bytes(),
        arc_layout_bytes::<ManagedCacheKeeper>().unwrap()
    );
    let plain = ResourceCache::new(limits);
    assert!(plain.managed_scope().is_none());
    assert_eq!(
        cache.settled_residency_upper_bytes().unwrap()
            - plain.settled_residency_upper_bytes().unwrap(),
        scope.metadata_upper_bytes()
    );
    let overflow = ResourceCacheLimits {
        max_entries: usize::MAX,
        ..limits
    };
    assert_eq!(
        ResourceCache::managed_control_upper_bytes(overflow)
            .unwrap_err()
            .code(),
        Code::BudgetExceeded
    );
}
#[test]
fn managed_same_key_real_leader_and_follower_charge_one_envelope() {
    let (cache, domain) = managed_cache(4096);
    let before = domain.snapshot().unwrap();
    let gate = Gate::default();
    let wake = Arc::new(WakeCount::default());
    let mut first = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 3),
        OperationContext::default(),
        |cx| gated(&gate, cx),
    ));
    let mut second = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 7),
        OperationContext::default(),
        |_| async { panic!("follower producer") },
    ));
    assert!(poll_once(first.as_mut(), &wake).is_pending());
    let admitted = domain.snapshot().unwrap();
    assert!(admitted.live_reserved_bytes >= before.live_reserved_bytes + 7);
    assert_eq!(admitted.active_receipts, 1);
    assert!(poll_once(second.as_mut(), &wake).is_pending());
    assert_eq!(domain.snapshot().unwrap(), admitted);
    gate.release();
    let a = ready(poll_once(first.as_mut(), &wake)).unwrap();
    let b = ready(poll_once(second.as_mut(), &wake)).unwrap();
    assert_eq!(gate.calls.load(Ordering::SeqCst), 1);
    assert_eq!(cache.stats().shared_waits, 1);
    let hit = pollster::block_on(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 0),
        OperationContext::default(),
        |_| async { panic!("cache hit producer") },
    ))
    .unwrap();
    assert_eq!(domain.snapshot().unwrap(), admitted);
    drop((a, b, hit, first, second));
    cache.clear_unused();
    assert_eq!(cache.stats().entries, 0);
    assert_eq!(
        domain.snapshot().unwrap(),
        admitted,
        "scratch/value envelope is deliberately retained after eviction"
    );
    drop(cache);
    assert_eq!(
        domain.snapshot().unwrap().live_reserved_bytes,
        before.control_reserve_bytes
    );
}
#[test]
fn managed_global_refusal_does_not_evict_or_change_the_local_lru() {
    let (cache, domain) = managed_cache(4096);
    for bytes in [b"aaaa", b"bbbb"] {
        drop(
            pollster::block_on(cache.get_or_prepare(
                raw_key(bytes),
                reservation(4, 0),
                OperationContext::default(),
                |_| async { Ok(raw(bytes)) },
            ))
            .unwrap(),
        );
    }
    let before_cache = cache.stats();
    let before_keys = {
        let state = lock(&cache.state);
        state
            .ready
            .iter()
            .map(|(k, v)| (*k, v.used))
            .collect::<Vec<_>>()
    };
    let snap = domain.snapshot().unwrap();
    let _fill = domain
        .reserve(snap.limit_bytes - snap.live_reserved_bytes)
        .unwrap();
    let full = domain.snapshot().unwrap();
    let denied = pollster::block_on(cache.get_or_prepare(
        raw_key(b"cccc"),
        reservation(4, 0),
        OperationContext::default(),
        |_| async { panic!("global refusal must precede producer") },
    ));
    assert_eq!(denied.unwrap_err().code(), Code::BudgetExceeded);
    assert_eq!(cache.stats(), before_cache);
    assert_eq!(domain.snapshot().unwrap(), full);
    assert_eq!(
        {
            let state = lock(&cache.state);
            state
                .ready
                .iter()
                .map(|(k, v)| (*k, v.used))
                .collect::<Vec<_>>()
        },
        before_keys
    );
}
#[test]
fn managed_local_refusal_retires_temporary_receipt_outside_mutexes() {
    let (cache, domain) = managed_cache(4096);
    let before = domain.snapshot().unwrap();
    let refused = pollster::block_on(cache.get_or_prepare(
        raw_key(b"too large"),
        reservation(9, 0),
        OperationContext::default(),
        |_| async { panic!("local limit") },
    ));
    assert_eq!(refused.unwrap_err().code(), Code::BudgetExceeded);
    let after = domain.snapshot().unwrap();
    assert_eq!(after.live_reserved_bytes, before.live_reserved_bytes);
    assert_eq!(after.active_receipts, before.active_receipts);
    assert_eq!(cache.stats().total_bytes, 0);
    assert_eq!(cache.stats().preparations, 0);
    assert!(cache.state.try_lock().is_ok());
    assert!(
        cache
            .managed
            .as_ref()
            .unwrap()
            .inner
            .gate
            .try_lock()
            .is_ok()
    );
    assert!(
        cache
            .managed
            .as_ref()
            .unwrap()
            .inner
            .receipt
            .try_lock()
            .is_ok()
    );
}
#[test]
fn managed_tiny_control_vectors_and_lru_retirement_keep_exact_authority() {
    for count in [1usize, 2] {
        let limits = ResourceCacheLimits {
            max_entries: count,
            max_inflight: 1,
            max_waiters_per_key: 1,
            max_raw_bytes: 4 * count as u64,
            ..managed_limits()
        };
        let control = ResourceCache::managed_control_upper_bytes(limits).unwrap();
        let vectors = 4
            * (std::mem::size_of::<(ResourceCacheKey, u64, u64)>()
                + 2 * std::mem::size_of::<ResourceCacheKey>()
                + std::mem::size_of::<ReadyEntry>()) as u64;
        assert!(control >= vectors);
        let domain = ManagedSourceAdmission::new(
            ManagedSourceAdmission::control_layout_bytes().unwrap() + control + 8192,
        )
        .unwrap();
        let cache = ResourceCache::new_with_managed_admission(limits, domain.clone()).unwrap();
        for bytes in [b"aaaa", b"bbbb"].into_iter().take(count) {
            drop(
                pollster::block_on(cache.get_or_prepare(
                    raw_key(bytes),
                    reservation(4, 0),
                    OperationContext::default(),
                    |_| async { Ok(raw(bytes)) },
                ))
                .unwrap(),
            );
        }
        let live = domain.snapshot().unwrap().live_reserved_bytes;
        drop(
            pollster::block_on(cache.get_or_prepare(
                raw_key(b"cccc"),
                reservation(4, 0),
                OperationContext::default(),
                |_| async {
                    assert!(cache.state.try_lock().is_ok());
                    assert!(
                        cache
                            .managed
                            .as_ref()
                            .unwrap()
                            .inner
                            .gate
                            .try_lock()
                            .is_ok()
                    );
                    assert!(
                        cache
                            .managed
                            .as_ref()
                            .unwrap()
                            .inner
                            .receipt
                            .try_lock()
                            .is_ok()
                    );
                    assert!(
                        !lock(&cache.state).ready.contains_key(&raw_key(b"aaaa")),
                        "same original LRU victim"
                    );
                    Ok(raw(b"cccc"))
                },
            ))
            .unwrap(),
        );
        assert_eq!(cache.stats().evictions, 1);
        assert_eq!(cache.stats().entries, count);
        assert!(domain.snapshot().unwrap().live_reserved_bytes > live);
        cache.clear_unused();
        assert_eq!(cache.stats().entries, 0);
        assert_eq!(cache.stats().total_bytes, 0);
        assert!(
            domain.snapshot().unwrap().live_reserved_bytes > live,
            "clear only retires payload; aggregate stays held"
        );
    }
}
struct ManagedDropProbe<'a> {
    domain: ManagedSourceAdmission,
    cache: &'a ResourceCache,
    base: u64,
    saw: &'a AtomicBool,
}
impl Future for ManagedDropProbe<'_> {
    type Output = Result<ResourceCacheValue, Error>;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Pending
    }
}
impl Drop for ManagedDropProbe<'_> {
    fn drop(&mut self) {
        assert!(self.domain.snapshot().unwrap().live_reserved_bytes >= self.base + 4 + 32);
        assert!(self.cache.state.try_lock().is_ok());
        assert!(
            self.cache
                .managed
                .as_ref()
                .unwrap()
                .inner
                .gate
                .try_lock()
                .is_ok()
        );
        self.saw.store(true, Ordering::SeqCst);
    }
}
#[test]
fn managed_forced_drop_and_cancellation_keep_charge_through_real_producer_drop() {
    for cancel in [false, true] {
        let (cache, domain) = managed_cache(8192);
        let base = domain.snapshot().unwrap().live_reserved_bytes;
        let saw = AtomicBool::new(false);
        let wake = Arc::new(WakeCount::default());
        let caller = OperationContext::default();
        let d = domain.clone();
        let c = &cache;
        let mut future = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 32),
            caller.clone(),
            |_| ManagedDropProbe {
                domain: d,
                cache: c,
                base,
                saw: &saw,
            },
        ));
        assert!(poll_once(future.as_mut(), &wake).is_pending());
        let admitted = domain.snapshot().unwrap().live_reserved_bytes;
        if cancel {
            caller.cancellation.cancel();
            cache.wake_cancelled_waiters();
            assert_eq!(
                ready(poll_once(future.as_mut(), &wake)).unwrap_err().code(),
                Code::Cancelled
            );
        }
        drop(future);
        assert!(saw.load(Ordering::SeqCst));
        assert_eq!(cache.stats().inflight, 0);
        assert_eq!(domain.snapshot().unwrap().live_reserved_bytes, admitted);
        drop(cache);
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            domain.snapshot().unwrap().control_reserve_bytes
        );
    }
}
struct ManagedReenterWake {
    cache: std::sync::Weak<ResourceCache>,
    saw: Arc<AtomicBool>,
}
#[expect(
    clippy::manual_noop_waker,
    reason = "The owned waker's Drop probes lock release; the static noop waker cannot exercise that invariant"
)]
impl Wake for ManagedReenterWake {
    fn wake(self: Arc<Self>) {}
}
impl Drop for ManagedReenterWake {
    fn drop(&mut self) {
        let cache = self.cache.upgrade().unwrap();
        assert!(
            cache.state.try_lock().is_ok(),
            "RawWaker destructor must be outside cache lock"
        );
        assert!(
            cache
                .managed
                .as_ref()
                .unwrap()
                .inner
                .gate
                .try_lock()
                .is_ok()
        );
        assert!(
            cache
                .managed
                .as_ref()
                .unwrap()
                .inner
                .receipt
                .try_lock()
                .is_ok()
        );
        self.saw.store(true, Ordering::SeqCst);
    }
}
#[test]
fn managed_forced_guard_drop_runs_last_waker_destructor_outside_all_cache_locks() {
    let (cache, domain) = managed_cache(8192);
    let cache = Arc::new(cache);
    let saw = Arc::new(AtomicBool::new(false));
    let waker = Waker::from(Arc::new(ManagedReenterWake {
        cache: Arc::downgrade(&cache),
        saw: saw.clone(),
    }));
    let mut future = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 0),
        OperationContext::default(),
        |_| std::future::pending(),
    ));
    assert!(
        future
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_pending()
    );
    let admitted = domain.snapshot().unwrap().live_reserved_bytes;
    drop(waker);
    assert!(!saw.load(Ordering::SeqCst));
    drop(future);
    assert!(saw.load(Ordering::SeqCst));
    assert_eq!(domain.snapshot().unwrap().live_reserved_bytes, admitted);
}

#[test]
fn managed_failed_producer_retains_conservative_reservation_and_can_retry() {
    let (cache, domain) = managed_cache(8192);
    let before = domain.snapshot().unwrap().live_reserved_bytes;
    let failure = pollster::block_on(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 32),
        OperationContext::default(),
        |_| async { Err(error(Code::InvalidRequest, "producer failed")) },
    ));
    assert_eq!(failure.unwrap_err().code(), Code::InvalidRequest);
    let failed = domain.snapshot().unwrap().live_reserved_bytes;
    assert!(failed > before);
    assert_eq!(cache.stats().total_bytes, 0);
    drop(
        pollster::block_on(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { Ok(raw(b"data")) },
        ))
        .unwrap(),
    );
    assert!(domain.snapshot().unwrap().live_reserved_bytes > failed);
    assert_eq!(cache.stats().preparations, 2);
}
#[test]
fn managed_entry_atomic_cover_and_last_scope_owner_keep_all_amounts() {
    let (cache, domain) = managed_cache(4096);
    let scope = cache.managed_scope().unwrap();
    let mut entry = domain.reserve(64).unwrap();
    let before = domain.snapshot().unwrap();
    let merged = cache
        .cover_managed_with(&mut entry, scope.reserved_bytes().unwrap())
        .unwrap();
    assert!(!entry.is_active());
    assert_eq!(
        domain.snapshot().unwrap().live_reserved_bytes,
        before.live_reserved_bytes
    );
    assert_eq!(domain.snapshot().unwrap().active_receipts, 1);
    drop(entry);
    let held = domain.snapshot().unwrap().live_reserved_bytes;
    drop(cache);
    drop(scope);
    assert_eq!(domain.snapshot().unwrap().live_reserved_bytes, held);
    let wanted = merged.reserved_bytes().unwrap() + 100;
    merged.grow_cover(wanted).unwrap();
    assert_eq!(merged.reserved_bytes().unwrap(), wanted);
    drop(merged);
    assert_eq!(
        domain.snapshot().unwrap().live_reserved_bytes,
        before.control_reserve_bytes
    );
}
#[test]
fn managed_cover_failure_is_atomic_for_cache_entry_and_foreign_domain() {
    let (cache, domain) = managed_cache(1024);
    let mut entry = domain.reserve(8).unwrap();
    let before = domain.snapshot().unwrap();
    let old = cache.managed_scope().unwrap().reserved_bytes().unwrap();
    assert!(matches!(
        cache.cover_managed_with(&mut entry, u64::MAX),
        Err(ManagedSourceAdmissionError::Overflow
            | ManagedSourceAdmissionError::LimitExceeded { .. })
    ));
    assert!(entry.is_active());
    assert_eq!(entry.reserved_bytes(), 8);
    assert_eq!(domain.snapshot().unwrap(), before);
    assert_eq!(
        cache.managed_scope().unwrap().reserved_bytes().unwrap(),
        old
    );
    let other = ManagedSourceAdmission::new(512).unwrap();
    let mut foreign = other.reserve(1).unwrap();
    let other_before = other.snapshot().unwrap();
    assert!(matches!(
        cache.cover_managed_with(&mut foreign, old),
        Err(ManagedSourceAdmissionError::WrongDomain)
    ));
    assert_eq!(other.snapshot().unwrap(), other_before);
    assert_eq!(domain.snapshot().unwrap(), before);
}

#[test]
fn gaussian_decode_is_shared_only_for_the_same_proven_source_and_format() {
    let cloud = || {
        GaussianCloud::new(
            vec![cell_3d::gaussian::GaussianSplat {
                position: [0.; 3],
                scale: [1.; 3],
                rotation_wxyz: [1., 0., 0., 0.],
                opacity: 1.,
                sh: [[0.; 3]; 16],
            }],
            0,
        )
        .unwrap()
    };
    let bytes: Arc<[u8]> = vec![1_u8; 32].into();
    let digest = BlobId::for_bytes(&bytes);
    let proof = VerifiedBlob::verify(&bytes, digest).unwrap();
    let cache = ResourceCache::default();
    let first = pollster::block_on(cache.get_or_prepare_gaussian(
        bytes.clone(),
        proof.clone(),
        GaussianSourceFormat::Splat,
        1,
        OperationContext::default(),
        |_, _| async { Ok(cloud()) },
    ))
    .unwrap();
    let second = pollster::block_on(cache.get_or_prepare_gaussian(
        bytes.clone(),
        proof.clone(),
        GaussianSourceFormat::Splat,
        1,
        OperationContext::default(),
        |_, _| async { panic!("a cache hit must not decode again") },
    ))
    .unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(cache.stats().preparations, 1);
    assert_eq!(cache.stats().cache_hits, 1);

    let copied: Arc<[u8]> = bytes.to_vec().into();
    assert_eq!(
        pollster::block_on(cache.get_or_prepare_gaussian(
            copied,
            proof.clone(),
            GaussianSourceFormat::Splat,
            1,
            OperationContext::default(),
            |_, _| async { Ok(cloud()) },
        ))
        .unwrap_err()
        .code(),
        Code::InvalidRequest
    );
    assert!(
        pollster::block_on(cache.get_or_prepare_gaussian(
            bytes,
            proof,
            GaussianSourceFormat::Ply,
            1,
            OperationContext::default(),
            |_, _| async { Err(error(Code::InvalidRequest, "different format")) },
        ))
        .is_err()
    );
}

#[test]
fn tiny_non_splat_gaussian_fits_a_small_decoded_budget() {
    for format in [GaussianSourceFormat::Ply, GaussianSourceFormat::Ksplat] {
        let bytes: Arc<[u8]> = vec![1; 32].into();
        let proof = VerifiedBlob::verify(&bytes, BlobId::for_bytes(&bytes)).unwrap();
        let cache = ResourceCache::new(ResourceCacheLimits {
            max_decoded_bytes: 2048,
            max_total_bytes: 4096,
            ..Default::default()
        });
        let result = pollster::block_on(cache.get_or_prepare_gaussian(
            bytes,
            proof,
            format,
            1,
            OperationContext::default(),
            |_, _| async {
                Ok(GaussianCloud::new(
                    vec![cell_3d::gaussian::GaussianSplat {
                        position: [0.; 3],
                        scale: [1.; 3],
                        rotation_wxyz: [1., 0., 0., 0.],
                        opacity: 1.,
                        sh: [[0.; 3]; 16],
                    }],
                    0,
                )
                .unwrap())
            },
        ));
        assert!(
            result.is_ok(),
            "tiny {format:?} should fit its actual reservation: {result:?}"
        );
    }
}

#[test]
fn gaussian_producer_cannot_exceed_declared_point_capacity() {
    let bytes: Arc<[u8]> = vec![1; 32].into();
    let proof = VerifiedBlob::verify(&bytes, BlobId::for_bytes(&bytes)).unwrap();
    let cache = ResourceCache::default();
    let result = pollster::block_on(cache.get_or_prepare_gaussian(
        bytes,
        proof,
        GaussianSourceFormat::Ply,
        1,
        OperationContext::default(),
        |_, _| async {
            Ok(GaussianCloud::new(
                vec![
                    cell_3d::gaussian::GaussianSplat {
                        position: [0.; 3],
                        scale: [1.; 3],
                        rotation_wxyz: [1., 0., 0., 0.],
                        opacity: 1.,
                        sh: [[0.; 3]; 16],
                    };
                    2
                ],
                0,
            )
            .unwrap())
        },
    ));
    assert_eq!(result.unwrap_err().code(), Code::BudgetExceeded);
    assert_eq!(cache.stats().decoded_bytes, 0);
}

fn raw_key(bytes: &[u8]) -> ResourceCacheKey {
    ResourceCacheKey {
        class: ResourceCacheClass::Raw,
        digest: BlobId::for_bytes(bytes),
    }
}
fn reservation(value_bytes: u64, scratch_bytes: u64) -> ResourcePrepareBudget {
    ResourcePrepareBudget {
        value_bytes,
        scratch_bytes,
    }
}
fn raw(bytes: &[u8]) -> ResourceCacheValue {
    ResourceCacheValue::Raw(Arc::from(bytes))
}
#[test]
fn settled_residency_includes_ready_management_and_keeps_payload_charged() {
    let cache = ResourceCache::default();
    let empty = cache.settled_residency_upper_bytes().unwrap();
    assert!(empty >= std::mem::size_of::<ResourceCache>() as u64);
    let value = pollster::block_on(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 0),
        OperationContext::default(),
        |_| async { Ok(raw(b"data")) },
    ))
    .unwrap();
    let occupied = cache.settled_residency_upper_bytes().unwrap();
    assert!(occupied > empty + cache.stats().total_bytes);
    cache.clear_unused();
    assert_eq!(cache.settled_residency_upper_bytes().unwrap(), occupied);
    drop(value);
    cache.clear_unused();
    assert_eq!(cache.settled_residency_upper_bytes().unwrap(), empty);
}
#[test]
fn settled_residency_rejects_a_real_inflight_then_recovers_after_drain() {
    let cache = ResourceCache::default();
    let gate = Gate::default();
    let wake = Arc::new(WakeCount::default());
    let mut pending = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        OperationContext::default(),
        |context| gated(&gate, context),
    ));
    assert!(poll_once(pending.as_mut(), &wake).is_pending());
    assert_eq!(
        cache.settled_residency_upper_bytes().unwrap_err().code(),
        Code::Busy
    );
    gate.release();
    let _value = ready(poll_once(pending.as_mut(), &wake)).unwrap();
    assert_eq!(cache.stats().inflight, 0);
    assert!(cache.settled_residency_upper_bytes().is_ok());
}
#[test]
fn settled_residency_checked_sum_does_not_wrap_payload_accounting() {
    let cache = ResourceCache::default();
    let mut state = lock(&cache.state);
    state.stats.raw_bytes = u64::MAX;
    state.stats.decoded_bytes = 1;
    drop(state);
    assert_eq!(
        cache.settled_residency_upper_bytes().unwrap_err().code(),
        Code::BudgetExceeded
    );
}
#[test]
fn settled_residency_includes_each_verified_mip_control_owner() {
    use cell_3d::asset::{
        BlobSpan, DataBlock, PixelFormat, PixelOrigin, TextureAsset, TextureMip,
    };
    let pixels = vec![255u8; 84];
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(&pixels),
            len: 84,
        }],
        mips: [(4, 0, 64), (2, 64, 16), (1, 80, 4)]
            .into_iter()
            .map(|(edge, offset, len)| TextureMip {
                width: edge,
                height: edge,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset,
                    len,
                }],
            })
            .collect(),
    };
    let cache = ResourceCache::default();
    let key = ResourceCacheKey {
        class: ResourceCacheClass::Mips,
        digest: texture.mip_fingerprint().unwrap(),
    };
    let value = pollster::block_on(cache.get_or_prepare(
        key,
        reservation(4096, 0),
        OperationContext::default(),
        |_| async {
            Ok(ResourceCacheValue::Mips(Arc::new(
                texture
                    .decode_verified_mips(84, |_| Some(pixels.as_slice()))
                    .unwrap(),
            )))
        },
    ))
    .unwrap();
    let ResourceCacheValue::Mips(mips) = &value else {
        panic!()
    };
    assert_eq!(mips.len(), 3);
    let upper = cache.settled_residency_upper_bytes().unwrap();
    assert!(
        upper
            >= cache.stats().total_bytes
                + std::mem::size_of::<ResourceCache>() as u64
                + 5 * 4 * std::mem::size_of::<usize>() as u64
    );
}
fn tiny_cache() -> ResourceCache {
    ResourceCache::new(ResourceCacheLimits {
        max_raw_bytes: 8,
        max_decoded_bytes: 4096,
        max_scratch_bytes: 64,
        max_total_bytes: 8192,
        max_entries: 4,
        max_inflight: 2,
        max_waiters_per_key: 4,
    })
}
#[derive(Default)]
struct WakeCount(AtomicUsize);
impl Wake for WakeCount {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
fn poll_once<F: Future>(future: Pin<&mut F>, wake: &Arc<WakeCount>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(&Waker::from(wake.clone())))
}
fn ready<T>(poll: Poll<T>) -> T {
    match poll {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("expected completed cache call"),
    }
}
#[derive(Default)]
struct Gate {
    open: AtomicBool,
    calls: AtomicUsize,
    waker: Mutex<Option<Waker>>,
    shared: Mutex<Option<CancellationToken>>,
}
impl Gate {
    fn release(&self) {
        self.open.store(true, Ordering::SeqCst);
        let wake = lock(&self.waker).take();
        if let Some(wake) = wake {
            wake.wake();
        }
    }
    fn shared_cancelled(&self) -> bool {
        lock(&self.shared).as_ref().unwrap().is_cancelled()
    }
}
async fn gated(gate: &Gate, context: OperationContext) -> Result<ResourceCacheValue, Error> {
    gate.calls.fetch_add(1, Ordering::SeqCst);
    *lock(&gate.shared) = Some(context.cancellation.clone());
    poll_fn(|cx| {
        *lock(&gate.waker) = Some(cx.waker().clone());
        if gate.open.load(Ordering::SeqCst) {
            Poll::Ready(Ok(raw(b"data")))
        } else {
            Poll::Pending
        }
    })
    .await
}

#[test]
fn concurrent_consumers_prepare_once_and_share_one_charged_allocation() {
    let cache = tiny_cache();
    let gate = Gate::default();
    let wake = Arc::new(WakeCount::default());
    let followers_prepared = AtomicUsize::new(0);
    let mut first = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 3),
        OperationContext::default(),
        |context| gated(&gate, context),
    ));
    let mut second = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 7),
        OperationContext::default(),
        |_| async {
            followers_prepared.fetch_add(1, Ordering::SeqCst);
            Ok(raw(b"data"))
        },
    ));
    assert!(poll_once(first.as_mut(), &wake).is_pending());
    assert!(poll_once(second.as_mut(), &wake).is_pending());
    assert_eq!(cache.stats().reserved_raw_bytes, 4);
    assert_eq!(
        cache.stats().scratch_bytes,
        3,
        "followers do not reserve a second producer"
    );
    gate.release();
    let a = ready(poll_once(first.as_mut(), &wake)).unwrap();
    let b = ready(poll_once(second.as_mut(), &wake)).unwrap();
    let (ResourceCacheValue::Raw(a), ResourceCacheValue::Raw(b)) = (&a, &b) else {
        panic!()
    };
    assert!(Arc::ptr_eq(a, b));
    assert_eq!(gate.calls.load(Ordering::SeqCst), 1);
    assert_eq!(followers_prepared.load(Ordering::SeqCst), 0);
    assert_eq!(cache.stats().preparations, 1);
    assert_eq!(cache.stats().shared_waits, 1);
    assert_eq!(cache.stats().raw_bytes, 4);
    assert_eq!(cache.stats().scratch_bytes, 0);
    cache.clear_unused();
    assert_eq!(
        cache.stats().raw_bytes,
        4,
        "live output Arcs remain charged"
    );
}

#[test]
fn cancelled_follower_cannot_cancel_an_interested_leader() {
    let cache = tiny_cache();
    let gate = Gate::default();
    let wake = Arc::new(WakeCount::default());
    let caller = OperationContext::default();
    let mut first = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        OperationContext::default(),
        |context| gated(&gate, context),
    ));
    let mut second = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        caller.clone(),
        |_| async { panic!("follower must not prepare") },
    ));
    assert!(poll_once(first.as_mut(), &wake).is_pending());
    assert!(poll_once(second.as_mut(), &wake).is_pending());
    caller.cancellation.cancel();
    cache.wake_cancelled_waiters();
    assert!(wake.0.load(Ordering::SeqCst) > 0);
    assert_eq!(
        ready(poll_once(second.as_mut(), &wake)).unwrap_err().code(),
        Code::Cancelled
    );
    assert!(!gate.shared_cancelled());
    assert_eq!(cache.stats().reserved_raw_bytes, 4);
    gate.release();
    assert!(ready(poll_once(first.as_mut(), &wake)).is_ok());
    assert_eq!(cache.stats().preparations, 1);
}

#[test]
fn cancelled_leader_finishes_original_producer_for_interested_followers() {
    let cache = tiny_cache();
    let gate = Gate::default();
    let wake = Arc::new(WakeCount::default());
    let caller = OperationContext::default();
    let mut first = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        caller.clone(),
        |context| gated(&gate, context),
    ));
    let mut second = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        OperationContext::default(),
        |_| async { panic!("follower must not restart work") },
    ));
    assert!(poll_once(first.as_mut(), &wake).is_pending());
    assert!(poll_once(second.as_mut(), &wake).is_pending());
    caller.cancellation.cancel();
    cache.wake_cancelled_waiters();
    assert!(poll_once(first.as_mut(), &wake).is_pending());
    assert!(!gate.shared_cancelled());
    gate.release();
    assert_eq!(
        ready(poll_once(first.as_mut(), &wake)).unwrap_err().code(),
        Code::Cancelled
    );
    assert!(ready(poll_once(second.as_mut(), &wake)).is_ok());
    assert_eq!(gate.calls.load(Ordering::SeqCst), 1);
    assert_eq!(cache.stats().preparations, 1);
    assert_eq!(cache.stats().abandoned_flights, 0);
}

#[test]
fn last_cancel_rolls_back_after_producer_exit_and_does_not_cache_failure() {
    let cache = tiny_cache();
    let gate = Gate::default();
    let wake = Arc::new(WakeCount::default());
    let one = OperationContext::default();
    let two = OperationContext::default();
    let mut first = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        one.clone(),
        |context| gated(&gate, context),
    ));
    let mut second = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        two.clone(),
        |_| async { panic!("cancelled follower must not prepare") },
    ));
    assert!(poll_once(first.as_mut(), &wake).is_pending());
    assert!(poll_once(second.as_mut(), &wake).is_pending());
    one.cancellation.cancel();
    two.cancellation.cancel();
    cache.wake_cancelled_waiters();
    assert!(gate.shared_cancelled());
    assert_eq!(
        cache.stats().reserved_raw_bytes,
        4,
        "do not release an executing producer's reservation"
    );
    let mut later = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        OperationContext::default(),
        |_| async { panic!("new caller cannot join an already cancelled shared context") },
    ));
    assert_eq!(
        ready(poll_once(later.as_mut(), &wake)).unwrap_err().code(),
        Code::Busy
    );
    assert_eq!(
        ready(poll_once(second.as_mut(), &wake)).unwrap_err().code(),
        Code::Cancelled
    );
    assert_eq!(
        ready(poll_once(first.as_mut(), &wake)).unwrap_err().code(),
        Code::Cancelled
    );
    let stats = cache.stats();
    assert_eq!(
        (stats.entries, stats.inflight, stats.total_bytes),
        (0, 0, 0)
    );
    let value = pollster::block_on(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 0),
        OperationContext::default(),
        |_| async { Ok(raw(b"data")) },
    ))
    .unwrap();
    assert_eq!(value.retained_bytes(), 4);
    assert_eq!(cache.stats().preparations, 2);
}

#[test]
fn cancellation_during_synchronous_prepare_does_not_publish_an_unwanted_value() {
    let cache = tiny_cache();
    let caller = OperationContext::default();
    let result = pollster::block_on(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        caller.clone(),
        |_| async {
            assert_eq!(
                cache.stats().inflight,
                1,
                "producer must not run under the cache mutex"
            );
            caller.cancellation.cancel();
            Ok(raw(b"data"))
        },
    ));
    assert_eq!(result.unwrap_err().code(), Code::Cancelled);
    assert_eq!(cache.stats().total_bytes, 0);
    assert_eq!(cache.stats().entries, 0);
}

#[test]
fn forced_leader_drop_wakes_followers_to_retry_without_stranded_reservation() {
    let cache = tiny_cache();
    let gate = Gate::default();
    let wake = Arc::new(WakeCount::default());
    let mut first = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        OperationContext::default(),
        |context| gated(&gate, context),
    ));
    let mut second = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        OperationContext::default(),
        |_| async { Ok(raw(b"data")) },
    ));
    assert!(poll_once(first.as_mut(), &wake).is_pending());
    assert!(poll_once(second.as_mut(), &wake).is_pending());
    drop(first);
    assert_eq!(cache.stats().total_bytes, 0);
    assert!(wake.0.load(Ordering::SeqCst) > 0);
    assert!(ready(poll_once(second.as_mut(), &wake)).is_ok());
    assert!(
        gate.shared_cancelled(),
        "last old-flight waiter leaves during transparent retry"
    );
    assert_eq!(cache.stats().abandoned_flights, 1);
    assert_eq!(cache.stats().preparations, 2);
}

#[test]
fn producer_error_reaches_existing_waiters_but_a_later_call_can_retry() {
    let cache = tiny_cache();
    let gate = Gate::default();
    let gate_ref = &gate;
    let wake = Arc::new(WakeCount::default());
    let mut first = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        OperationContext::default(),
        |context| async move {
            gated(gate_ref, context).await?;
            Err(error(Code::StorageUnavailable, "injected read failure"))
        },
    ));
    let mut second = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        OperationContext::default(),
        |_| async { panic!("failure is shared with existing waiters") },
    ));
    assert!(poll_once(first.as_mut(), &wake).is_pending());
    assert!(poll_once(second.as_mut(), &wake).is_pending());
    gate.release();
    assert_eq!(
        ready(poll_once(first.as_mut(), &wake)).unwrap_err().code(),
        Code::StorageUnavailable
    );
    assert_eq!(
        ready(poll_once(second.as_mut(), &wake)).unwrap_err().code(),
        Code::StorageUnavailable
    );
    assert_eq!(cache.stats().total_bytes, 0);
    assert!(
        pollster::block_on(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { Ok(raw(b"data")) }
        ))
        .is_ok()
    );
}

#[test]
fn rejected_admission_preserves_cache_and_lru_never_evicts_live_values() {
    let cache = ResourceCache::new(ResourceCacheLimits {
        max_total_bytes: 10,
        ..tiny_cache().limits
    });
    let a = pollster::block_on(cache.get_or_prepare(
        raw_key(b"aaaa"),
        reservation(4, 0),
        OperationContext::default(),
        |_| async { Ok(raw(b"aaaa")) },
    ))
    .unwrap();
    drop(
        pollster::block_on(cache.get_or_prepare(
            raw_key(b"bbbb"),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { Ok(raw(b"bbbb")) },
        ))
        .unwrap(),
    );
    let rejected = pollster::block_on(cache.get_or_prepare(
        raw_key(b"cccc"),
        reservation(4, 3),
        OperationContext::default(),
        |_| async { panic!("reservation must fail before prepare") },
    ));
    assert_eq!(rejected.unwrap_err().code(), Code::BudgetExceeded);
    assert_eq!((cache.stats().entries, cache.stats().raw_bytes), (2, 8));
    drop(
        pollster::block_on(cache.get_or_prepare(
            raw_key(b"bbbb"),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { panic!("failed admission must not evict b") },
        ))
        .unwrap(),
    );
    let c = pollster::block_on(cache.get_or_prepare(
        raw_key(b"cccc"),
        reservation(4, 2),
        OperationContext::default(),
        |_| async { Ok(raw(b"cccc")) },
    ))
    .unwrap();
    assert_eq!(cache.stats().evictions, 1);
    cache.clear_unused();
    assert_eq!(cache.stats().raw_bytes, 8);
    drop(a);
    cache.clear_unused();
    assert_eq!(cache.stats().raw_bytes, 4);
    drop(c);
    cache.clear_unused();
    assert_eq!(cache.stats().total_bytes, 0);
}

#[test]
fn simultaneous_reservations_and_waiters_obey_the_same_limits() {
    let cache = ResourceCache::new(ResourceCacheLimits {
        max_scratch_bytes: 3,
        max_waiters_per_key: 1,
        ..tiny_cache().limits
    });
    let gate = Gate::default();
    let wake = Arc::new(WakeCount::default());
    let mut first = Box::pin(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(4, 2),
        OperationContext::default(),
        |context| gated(&gate, context),
    ));
    assert!(poll_once(first.as_mut(), &wake).is_pending());
    for key in [raw_key(b"data"), raw_key(b"else")] {
        let result = pollster::block_on(cache.get_or_prepare(
            key,
            reservation(4, 2),
            OperationContext::default(),
            |_| async { panic!("bounded admission precedes producer") },
        ));
        assert_eq!(result.unwrap_err().code(), Code::BudgetExceeded);
    }
    assert_eq!(cache.stats().reserved_raw_bytes, 4);
    assert_eq!(cache.stats().scratch_bytes, 2);
    drop(first);
    assert_eq!(cache.stats().total_bytes, 0);
}

#[test]
fn overflowing_reservation_is_rejected_before_allocating_or_changing_the_ledger() {
    let cache = ResourceCache::new(ResourceCacheLimits {
        max_raw_bytes: u64::MAX,
        max_total_bytes: u64::MAX,
        ..tiny_cache().limits
    });
    let result = pollster::block_on(cache.get_or_prepare(
        raw_key(b"data"),
        reservation(u64::MAX, 1),
        OperationContext::default(),
        |_| async { panic!("overflow must fail before prepare") },
    ));
    assert_eq!(result.unwrap_err().code(), Code::BudgetExceeded);
    assert_eq!(cache.stats().total_bytes, 0);
    assert_eq!(cache.stats().inflight, 0);
}

#[test]
fn wrong_identity_class_and_oversized_outputs_rollback_and_remain_retryable() {
    let cache = tiny_cache();
    for (key, bytes, expected) in [
        (raw_key(b"data"), b"evil".as_slice(), Code::InvalidRequest),
        (
            ResourceCacheKey {
                class: ResourceCacheClass::Geometry,
                digest: BlobId::for_bytes(b"data"),
            },
            b"data".as_slice(),
            Code::InvalidRequest,
        ),
        (raw_key(b"large"), b"large".as_slice(), Code::BudgetExceeded),
    ] {
        let result = pollster::block_on(cache.get_or_prepare(
            key,
            reservation(4, 0),
            OperationContext::default(),
            |_| async { Ok(raw(bytes)) },
        ));
        assert_eq!(result.unwrap_err().code(), expected);
        assert_eq!(cache.stats().total_bytes, 0);
    }
    assert!(
        pollster::block_on(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { Ok(raw(b"data")) }
        ))
        .is_ok()
    );
}

#[test]
fn decoded_mips_and_escaped_child_mips_remain_charged_separately_from_raw() {
    use cell_3d::asset::{
        BlobSpan, DataBlock, PixelFormat, PixelOrigin, TextureAsset, TextureMip,
    };
    let cache = tiny_cache();
    let pixels = [255, 128, 0, 255];
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(&pixels),
            len: 4,
        }],
        mips: vec![TextureMip {
            width: 1,
            height: 1,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: 4,
            }],
        }],
    };
    let key = ResourceCacheKey {
        class: ResourceCacheClass::Mips,
        digest: texture.mip_fingerprint().unwrap(),
    };
    let source = pollster::block_on(cache.get_or_prepare(
        raw_key(&pixels),
        reservation(4, 0),
        OperationContext::default(),
        |_| async { Ok(raw(&pixels)) },
    ))
    .unwrap();
    let decoded = pollster::block_on(cache.get_or_prepare(
        key,
        reservation(4096, 16),
        OperationContext::default(),
        |_| async {
            Ok(ResourceCacheValue::Mips(Arc::new(
                texture.decode_verified_mips(4, |_| Some(&pixels)).unwrap(),
            )))
        },
    ))
    .unwrap();
    let retained = decoded.retained_bytes();
    assert!(retained > 4);
    assert_eq!(cache.stats().raw_bytes, 4);
    assert_eq!(cache.stats().decoded_bytes, retained);
    let ResourceCacheValue::Mips(mips) = &decoded else {
        panic!()
    };
    let child = mips[0].clone();
    drop(decoded);
    cache.clear_unused();
    assert_eq!(
        cache.stats().decoded_bytes,
        retained,
        "escaped FX mip must pin its parent allocation"
    );
    drop(child);
    cache.clear_unused();
    assert_eq!(cache.stats().decoded_bytes, 0);
    assert_eq!(cache.stats().raw_bytes, 4);
    drop(source);
    cache.clear_unused();
    assert_eq!(cache.stats().total_bytes, 0);
}

#[test]
fn escaped_verified_geometry_payload_keeps_its_cache_entry_charged() {
    use cell_3d::asset::*;
    let cache = tiny_cache();
    let mut bytes: Vec<u8> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    bytes.extend([0_u32, 1, 2].into_iter().flat_map(u32::to_le_bytes));
    let id = |s| LocalId::new(s).unwrap();
    let stream = |format: ElementFormat, offset, len| TypedStream {
        format,
        count: 3,
        stride: format.size() as u32,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset,
            len,
        }],
    };
    let model = ModelAsset {
        lighting: None,
        skinning: None,
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: id("node"),
            name: "Triangle".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(id("mesh")),
        }],
        meshes: vec![ModelMesh {
            id: id("mesh"),
            primitives: vec![MeshPrimitive {
                id: id("primitive"),
                positions: stream(ElementFormat::F32x3, 0, 36),
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                indices: stream(ElementFormat::U32, 36, 12),
                material_slot: None,
                joints: None,
                weights: None,
                bounds: Bounds {
                    min: [0.; 3],
                    max: [1., 1., 0.],
                },
            }],
        }],
        material_slots: vec![],
        thumbnail_view: Default::default(),
    };
    let primitive = id("primitive");
    let key = ResourceCacheKey {
        class: ResourceCacheClass::Geometry,
        digest: model.primitive_fingerprint(&primitive).unwrap(),
    };
    let value = pollster::block_on(cache.get_or_prepare(
        key,
        reservation(4096, 0),
        OperationContext::default(),
        |_| async {
            Ok(ResourceCacheValue::Geometry(Arc::new(
                model
                    .decode_verified_primitive(&primitive, 48, |_| Some(bytes.as_slice()))
                    .unwrap(),
            )))
        },
    ))
    .unwrap();
    let retained = value.retained_bytes();
    let ResourceCacheValue::Geometry(verified) = value else {
        panic!()
    };
    let escaped = verified.decoded_arc();
    drop(verified);
    cache.clear_unused();
    assert_eq!(cache.stats().decoded_bytes, retained);
    assert_eq!(escaped.positions.len(), 3);
    drop(escaped);
    cache.clear_unused();
    assert_eq!(cache.stats().total_bytes, 0);
}
#[test]
fn sealed_raw_proof_keeps_cache_bytes_charged_without_a_raw_consumer() {
    pollster::block_on(async {
        let cache = ResourceCache::default();
        let bytes: Arc<[u8]> = Arc::from(b"proof".as_slice());
        let digest = BlobId::for_bytes(&bytes);
        let proof = VerifiedBlob::verify(&bytes, digest).unwrap();
        let (returned, proof) = cache
            .get_or_prepare_raw(
                digest,
                ResourcePrepareBudget {
                    value_bytes: 5,
                    scratch_bytes: 5,
                },
                OperationContext::default(),
                |_| async move { Ok((bytes, proof)) },
            )
            .await
            .unwrap();
        assert_eq!(cache.stats().raw_content_hashes, 0);
        drop(returned);
        cache.clear_unused();
        assert_eq!(cache.stats().raw_bytes, 5);
        drop(proof);
        cache.clear_unused();
        assert_eq!(cache.stats().raw_bytes, 0);
        assert_eq!(cache.stats().entries, 0);
    });
}
#[test]
fn producer_cannot_attach_a_proof_from_another_allocation() {
    pollster::block_on(async {
        let cache = ResourceCache::default();
        let original: Arc<[u8]> = Arc::from(b"good".as_slice());
        let digest = BlobId::for_bytes(&original);
        let proof = VerifiedBlob::verify(&original, digest).unwrap();
        let replacement: Arc<[u8]> = Arc::from(b"evil".as_slice());
        let result = cache
            .get_or_prepare_raw(
                digest,
                ResourcePrepareBudget {
                    value_bytes: 4,
                    scratch_bytes: 4,
                },
                OperationContext::default(),
                |_| async move { Ok((replacement, proof)) },
            )
            .await;
        assert!(matches!(result,Err(e) if e.code()==Code::InvalidRequest));
        assert_eq!(cache.stats().raw_bytes, 0);
        assert_eq!(cache.stats().entries, 0);
    });
}
#[test]
fn oversized_raw_result_is_rejected_before_hashing() {
    pollster::block_on(async {
        let cache = ResourceCache::default();
        let bytes: Arc<[u8]> = Arc::from(b"too large".as_slice());
        let digest = BlobId::for_bytes(&bytes);
        let result = cache
            .get_or_prepare(
                ResourceCacheKey {
                    class: ResourceCacheClass::Raw,
                    digest,
                },
                ResourcePrepareBudget {
                    value_bytes: 1,
                    scratch_bytes: 1,
                },
                OperationContext::default(),
                |_| async { Ok(ResourceCacheValue::Raw(bytes)) },
            )
            .await;
        assert!(matches!(result,Err(e) if e.code()==Code::BudgetExceeded));
        assert_eq!(cache.stats().raw_content_hashes, 0);
    });
}
