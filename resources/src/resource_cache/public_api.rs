//! 资源缓存的对外构造、托管配额控制、统计查询、清理与异步读取入口。

use super::*;

impl ResourceCache {
    pub fn new(limits: ResourceCacheLimits) -> Self {
        Self {
            limits,
            state: Mutex::new(CacheState::default()),
            managed: None,
        }
    }
    /// Optional same-domain foundation. Local caps/LRU remain authoritative.
    /// Control upper bounds are reserved before constructing this cache/keeper;
    /// producer amounts are conservatively retained until the final scope owner.
    pub fn new_with_managed_admission(
        limits: ResourceCacheLimits,
        admission: ManagedSourceAdmission,
    ) -> Result<Self, Error> {
        let control = Self::managed_control_upper_bytes(limits)?;
        let metadata = arc_layout_bytes::<ManagedCacheKeeper>()?;
        let receipt = admission.reserve(control).map_err(source_admission_error)?;
        Ok(Self {
            limits,
            state: Mutex::new(CacheState::default()),
            managed: Some(ManagedCacheScope {
                inner: Arc::new(ManagedCacheKeeper {
                    admission,
                    receipt: Mutex::new(receipt),
                    gate: Mutex::new(()),
                    metadata_bytes: metadata,
                }),
            }),
        })
    }
    pub fn managed_scope(&self) -> Option<ManagedCacheScope> {
        self.managed.clone()
    }
    /// Atomically cover the real cache receipt and the caller's entry receipt.
    /// Failure preserves both. Success consumes entry without a refund gap, and
    /// cache/Inspection/Trace/failure may retain aliases of the one same keeper.
    pub fn cover_managed_with(
        &self,
        entry: &mut ManagedSourceReceipt,
        peak: u64,
    ) -> Result<ManagedCacheScope, ManagedSourceAdmissionError> {
        let scope = self
            .managed
            .as_ref()
            .ok_or(ManagedSourceAdmissionError::WrongDomain)?;
        scope.cover_with(entry, peak)?;
        Ok(scope.clone())
    }
    /// Locked Rust B=6 tree controls, bounded local transient vectors, Flight/
    /// Waiter layouts and proof wrappers. This is a conservative upfront control
    /// reserve, not actual occupancy/RSS or an opaque executor bound.
    pub fn managed_control_upper_bytes(limits: ResourceCacheLimits) -> Result<u64, Error> {
        use std::mem::size_of;
        let add = |a: u64, b: u64| a.checked_add(b).ok_or_else(budget_error);
        let mul = |a: u64, b: u64| a.checked_mul(b).ok_or_else(budget_error);
        fn node<K, V>() -> Result<u64, Error> {
            let alignment = std::mem::align_of::<K>()
                .max(std::mem::align_of::<V>())
                .max(std::mem::align_of::<usize>()) as u64;
            ((std::mem::size_of::<K>() + std::mem::size_of::<V>()) as u64)
                .checked_mul(11)
                .and_then(|v| v.checked_add(13 * std::mem::size_of::<usize>() as u64 + 4))
                .and_then(|v| v.checked_add(8 * alignment))
                .ok_or_else(budget_error)
        }
        let ready = u64::try_from(limits.max_entries).map_err(|_| budget_error())?;
        let flights = u64::try_from(limits.max_inflight).map_err(|_| budget_error())?;
        let waiters = u64::try_from(limits.max_waiters_per_key).map_err(|_| budget_error())?;
        let trees = add(
            mul(add(ready, 1)?, node::<ResourceCacheKey, ReadyEntry>()?)?,
            mul(add(flights, 1)?, node::<ResourceCacheKey, Arc<Flight>>()?)?,
        )?;
        let flight_controls = mul(
            flights,
            add(
                arc_layout_bytes::<Flight>()?,
                add(
                    mul(add(waiters, 1)?, node::<u64, Waiter>()?)?,
                    mul(add(waiters, 1)?, 4 * size_of::<usize>() as u64)?,
                )?,
            )?,
        )?;
        let proof = [
            size_of::<VerifiedPrimitive>(),
            size_of::<VerifiedTextureMips>(),
            size_of::<VerifiedGaussian>(),
            size_of::<VerifiedBlob>(),
        ]
        .into_iter()
        .max()
        .unwrap() as u64;
        let wrappers = mul(ready, add(2 * proof, 8 * size_of::<usize>() as u64)?)?;
        // Locked RawVec growth is bounded by max(4,2*n), including tiny caches.
        // strict gate serializes LRU planning and clear/query mutation.
        let vector_capacity = mul(ready, 2)?.max(4);
        let local_vectors = mul(
            vector_capacity,
            (size_of::<(ResourceCacheKey, u64, u64)>()
                + 2 * size_of::<ResourceCacheKey>()
                + size_of::<ReadyEntry>()) as u64,
        )?;
        let per_flight_wake = mul(
            flights,
            mul(mul(waiters, 2)?.max(4), size_of::<Waker>() as u64)?,
        )?;
        let whole_wake = mul(
            mul(mul(flights, waiters)?, 2)?.max(4),
            size_of::<Waker>() as u64,
        )?;
        let flight_scan = mul(mul(flights, 2)?.max(4), size_of::<Arc<Flight>>() as u64)?;
        let wake_vectors = add(add(per_flight_wake, whole_wake)?, flight_scan)?;
        add(
            add(
                arc_layout_bytes::<Self>()?,
                arc_layout_bytes::<ManagedCacheKeeper>()?,
            )?,
            add(
                add(trees, flight_controls)?,
                add(wrappers, add(local_vectors, wake_vectors)?)?,
            )?,
        )
    }

    /// A ready immutable generated payload is an optimization after a host has authorized the
    /// current author parameters; this lookup grants no Catalog/Project permission.
    pub fn generated_mesh(
        &self,
        fingerprint: BlobId,
    ) -> Option<(u32, cell_3d::parametric::GeneratedMesh)> {
        let _gate = self.managed.as_ref().map(|scope| lock(&scope.inner.gate));
        let mut state = lock(&self.state);
        state.tick = state.tick.wrapping_add(1);
        let tick = state.tick;
        let entry = state.ready.get_mut(&ResourceCacheKey {
            class: ResourceCacheClass::Geometry,
            digest: fingerprint,
        })?;
        let ResourceCacheValue::Geometry(value) = &entry.value else {
            return None;
        };
        let generated = value.generated_mesh()?;
        entry.used = tick;
        state.stats.cache_hits = state.stats.cache_hits.wrapping_add(1);
        Some(generated)
    }
    pub fn stats(&self) -> ResourceCacheStats {
        let state = lock(&self.state);
        let mut stats = state.stats;
        stats.entries = state.ready.len();
        stats.inflight = state.flights.len();
        stats.total_bytes = total_bytes(&stats).expect("admitted cache accounting overflow");
        stats
    }

    /// Conservative managed residency of a settled cache, including ready-map
    /// nodes and control owners. Payload may overlap a snapshot's own accounting;
    /// callers must retain this cache and must not infer a free overlap discount.
    /// Running flights are rejected: opaque executor/waker heaps are not covered.
    /// This is a point-in-time upper bound, not admission for future preparations
    /// and not allocator/driver/process RSS. BTree node layout assumes locked Rust B=6.
    pub fn settled_residency_upper_bytes(&self) -> Result<u64, Error> {
        use std::mem::{align_of, size_of};
        let state = lock(&self.state);
        let stats = &state.stats;
        if !state.flights.is_empty()
            || stats.reserved_raw_bytes != 0
            || stats.reserved_decoded_bytes != 0
            || stats.scratch_bytes != 0
        {
            return Err(error(
                Code::Busy,
                "resource cache residency requires settled preparation",
            ));
        }
        let add = |a: u64, b: u64| a.checked_add(b).ok_or_else(budget_error);
        let mul = |a: u64, b: u64| a.checked_mul(b).ok_or_else(budget_error);
        let arc = 4 * size_of::<usize>() as u64;
        let alignment = align_of::<ResourceCacheKey>()
            .max(align_of::<ReadyEntry>())
            .max(align_of::<usize>()) as u64;
        let node = add(
            mul(
                (size_of::<ResourceCacheKey>() + size_of::<ReadyEntry>()) as u64,
                11,
            )?,
            add(13 * size_of::<usize>() as u64 + 4, mul(8, alignment)?)?,
        )?;
        // An empty Rust BTreeMap may retain a leaf root after removal. Reserve
        // one root for both maps even before either has allocated it.
        let ready_tree = mul(add(state.ready.len() as u64, 1)?, node)?;
        let flight_alignment = align_of::<ResourceCacheKey>()
            .max(align_of::<Arc<Flight>>())
            .max(align_of::<usize>()) as u64;
        let flight_root = add(
            mul(
                (size_of::<ResourceCacheKey>() + size_of::<Arc<Flight>>()) as u64,
                11,
            )?,
            add(
                13 * size_of::<usize>() as u64 + 4,
                mul(8, flight_alignment)?,
            )?,
        )?;
        let trees = add(ready_tree, flight_root)?;
        let proof = [
            size_of::<VerifiedPrimitive>(),
            size_of::<VerifiedTextureMips>(),
            size_of::<VerifiedGaussian>(),
            size_of::<VerifiedBlob>(),
        ]
        .into_iter()
        .max()
        .unwrap_or(0) as u64;
        // Each decoded mip has a separate shared allocation/control header.
        // Inline proof bytes may be counted again by retained_bytes.
        let owners = state.ready.values().try_fold(0, |total, entry| {
            let count = match &entry.value {
                ResourceCacheValue::Raw(_) => 1,
                ResourceCacheValue::Geometry(_) | ResourceCacheValue::Gaussian(_) => 2,
                ResourceCacheValue::Mips(value) => add(value.len() as u64, 1)?,
            };
            add(total, add(mul(count, arc)?, mul(2, proof)?)?)
        })?;
        add(
            add(
                add(stats.raw_bytes, stats.decoded_bytes)?,
                add(size_of::<Self>() as u64, arc)?,
            )?,
            add(
                add(trees, owners)?,
                self.managed
                    .as_ref()
                    .map_or(0, |scope| scope.metadata_upper_bytes()),
            )?,
        )
    }

    /// Reclaims only values no longer retained by any consumer or completed flight.
    pub fn clear_unused(&self) {
        if let Some(scope) = &self.managed {
            let mut retired_entries = Vec::new();
            let mut keys = Vec::new();
            let gate = lock(&scope.inner.gate);
            // Full bounded capacities are covered by constructor controls.
            // Refuse before mutation if either scratch allocation fails.
            if retired_entries
                .try_reserve_exact(self.limits.max_entries)
                .is_err()
                || keys.try_reserve_exact(self.limits.max_entries).is_err()
            {
                return;
            }
            {
                let mut state = lock(&self.state);
                keys.extend(
                    state
                        .ready
                        .iter()
                        .filter(|(_, entry)| entry.unreferenced())
                        .map(|(key, _)| *key),
                );
                for key in &keys {
                    if let Some(entry) = take_ready(&mut state, *key) {
                        retired_entries.push(entry);
                    }
                }
            }
            drop(gate);
            drop(retired_entries);
            drop(keys);
            return;
        }
        let mut state = lock(&self.state);
        let keys: Vec<_> = state
            .ready
            .iter()
            .filter(|(_, entry)| entry.unreferenced())
            .map(|(key, _)| *key)
            .collect();
        for key in keys {
            remove_ready(&mut state, key);
        }
    }

    /// Call after cancelling consumer tokens. The bounded scan also wakes a cancelled leader
    /// when its last follower has cancelled, so its local producer can be dropped promptly.
    pub fn wake_cancelled_waiters(&self) {
        let flights: Vec<_> = lock(&self.state).flights.values().cloned().collect();
        let mut wake = Vec::new();
        for flight in flights {
            let mut state = lock(&flight.state);
            if state
                .waiters
                .values()
                .any(|w| w.cancellation.is_cancelled())
            {
                if state
                    .waiters
                    .values()
                    .all(|w| w.cancellation.is_cancelled())
                {
                    flight.context.cancellation.cancel();
                }
                if self.managed.is_some() {
                    let taken = waiter_wakers(&mut state, true);
                    drop(state);
                    wake.extend(taken);
                } else {
                    wake.extend(state.waiters.values().filter_map(|w| w.waker.clone()));
                }
            }
        }
        for waker in wake {
            waker.wake();
        }
    }

    /// Coalesces immutable preparation, not authorization. Callers must authorize the descriptor
    /// before this call and validate their full snapshot again before publishing it for display.
    /// A new request arriving while a fully cancelled producer is exiting receives Busy; it must
    /// retry after that receipt rather than inherit another consumer's cancelled shared context.
    pub async fn get_or_prepare<P, F>(
        &self,
        key: ResourceCacheKey,
        budget: ResourcePrepareBudget,
        caller: OperationContext,
        prepare: P,
    ) -> Result<ResourceCacheValue, Error>
    where
        P: FnOnce(OperationContext) -> F,
        F: Future<Output = Result<ResourceCacheValue, Error>>,
    {
        self.get_or_prepare_internal(key, budget, caller, |context| async move {
            prepare(context).await.map(|value| PreparedCacheValue {
                value,
                raw_proof: None,
            })
        })
        .await
    }

    /// Share one validated Gaussian decode across Scene and preview consumers.
    /// The caller must independently authorize the exact source role/revision;
    /// this proof only binds these bytes to the frozen content digest.
    /// `splat_capacity` comes from the bounded source-header preflight; decoded
    /// count and retained bytes are checked before entering the shared cache.
    pub async fn get_or_prepare_gaussian<P, F>(
        &self,
        bytes: Arc<[u8]>,
        proof: VerifiedBlob,
        format: GaussianSourceFormat,
        splat_capacity: usize,
        caller: OperationContext,
        prepare: P,
    ) -> Result<Arc<GaussianCloud>, Error>
    where
        P: FnOnce(Arc<[u8]>, OperationContext) -> F,
        F: Future<Output = Result<GaussianCloud, Error>>,
    {
        if !proof.matches(&bytes) || bytes.len() > 128 * 1024 * 1024 {
            return Err(error(
                Code::InvalidRequest,
                "Gaussian source proof or size mismatch",
            ));
        }
        if splat_capacity == 0 || splat_capacity > MAX_GAUSSIANS {
            return Err(budget_error());
        }
        let source = proof.digest();
        let key = ResourceCacheKey {
            class: gaussian_class(format),
            digest: source,
        };
        let budget = ResourcePrepareBudget {
            // Includes a decoder Vec capacity rounded above the maximum valid splat count.
            value_bytes: (splat_capacity as u64)
                .saturating_mul(std::mem::size_of::<cell_3d::gaussian::GaussianSplat>() as u64)
                .saturating_mul(2)
                .saturating_add(std::mem::size_of::<GaussianCloud>() as u64),
            scratch_bytes: bytes.len() as u64,
        };
        let value = self
            .get_or_prepare(key, budget, caller, move |context| async move {
                context.check(0).map_err(|_| cancelled())?;
                let cloud = prepare(bytes, context.clone()).await?;
                if cloud.len() > splat_capacity {
                    return Err(budget_error());
                }
                context.check(0).map_err(|_| cancelled())?;
                Ok(ResourceCacheValue::Gaussian(Arc::new(VerifiedGaussian {
                    source,
                    format,
                    cloud: Arc::new(cloud),
                })))
            })
            .await?;
        let ResourceCacheValue::Gaussian(verified) = value else {
            return Err(error(Code::InvalidRequest, "shared Gaussian resource type"));
        };
        Ok(verified.cloud.clone())
    }
    /// Only the canonical hasher can construct the proof carried across this crate's loader.
    /// Shares bytes only after the caller has authorized the current descriptor and
    /// supplied a content proof; a cache hit is not an authorization decision.
    pub async fn get_or_prepare_raw<P, F>(
        &self,
        digest: BlobId,
        budget: ResourcePrepareBudget,
        caller: OperationContext,
        prepare: P,
    ) -> Result<(Arc<[u8]>, VerifiedBlob), Error>
    where
        P: FnOnce(OperationContext) -> F,
        F: Future<Output = Result<(Arc<[u8]>, VerifiedBlob), Error>>,
    {
        let key = ResourceCacheKey {
            class: ResourceCacheClass::Raw,
            digest,
        };
        let value = self
            .get_or_prepare_internal(key, budget, caller, |context| async move {
                prepare(context)
                    .await
                    .map(|(bytes, proof)| PreparedCacheValue {
                        value: ResourceCacheValue::Raw(bytes),
                        raw_proof: Some(proof),
                    })
            })
            .await?;
        let ResourceCacheValue::Raw(bytes) = value else {
            return Err(error(Code::InvalidRequest, "shared raw resource type"));
        };
        // The returned strong Arc prevents eviction while this matching retained proof is obtained.
        let proof = self
            .raw_proof(digest, &bytes)
            .ok_or_else(|| error(Code::InvalidRequest, "missing raw identity proof"))?;
        Ok((bytes, proof))
    }
    /// Returns a content proof for this exact retained allocation, not permission
    /// to use it for a particular asset or typed role.
    pub fn raw_proof(&self, digest: BlobId, bytes: &Arc<[u8]>) -> Option<VerifiedBlob> {
        let _gate = self.managed.as_ref().map(|scope| lock(&scope.inner.gate));
        lock(&self.state)
            .ready
            .get(&ResourceCacheKey {
                class: ResourceCacheClass::Raw,
                digest,
            })
            .and_then(|entry| entry.raw_proof.as_ref())
            .filter(|proof| proof.matches(bytes))
            .cloned()
    }
    async fn get_or_prepare_internal<P, F>(
        &self,
        key: ResourceCacheKey,
        budget: ResourcePrepareBudget,
        caller: OperationContext,
        prepare: P,
    ) -> Result<ResourceCacheValue, Error>
    where
        P: FnOnce(OperationContext) -> F,
        F: Future<Output = Result<PreparedCacheValue, Error>>,
    {
        let mut prepare = Some(prepare);
        loop {
            if caller.cancellation.is_cancelled() {
                return Err(cancelled());
            }
            match self.admit(key, budget, &caller, std::mem::size_of::<F>())? {
                Admission::Ready(value) => {
                    return if caller.cancellation.is_cancelled() {
                        Err(cancelled())
                    } else {
                        checked_value_budget(value, budget)
                    };
                }
                Admission::Flight(guard) if !guard.leader => {
                    let outcome = poll_fn(|cx| {
                        guard.register_waker(cx.waker());
                        let flight = lock(&guard.flight.state);
                        if caller.cancellation.is_cancelled() {
                            return Poll::Ready(FlightOutcome::Finished(Err(cancelled())));
                        }
                        match &flight.outcome {
                            FlightOutcome::Preparing => Poll::Pending,
                            outcome => Poll::Ready(outcome.clone()),
                        }
                    })
                    .await;
                    drop(guard);
                    match outcome {
                        FlightOutcome::Finished(result) => {
                            return if caller.cancellation.is_cancelled() {
                                Err(cancelled())
                            } else {
                                result.and_then(|value| checked_value_budget(value, budget))
                            };
                        }
                        FlightOutcome::Abandoned => continue,
                        FlightOutcome::Preparing => unreachable!(),
                    }
                }
                Admission::Flight(guard) => {
                    let producer = prepare.take().expect("one producer per consumer");
                    let mut future = Box::pin(producer(guard.flight.context.clone()));
                    let result = poll_fn(|cx| {
                        let interested = {
                            guard.register_waker(cx.waker());
                            let state = lock(&guard.flight.state);
                            let interested = state
                                .waiters
                                .values()
                                .any(|w| !w.cancellation.is_cancelled());
                            if !interested {
                                guard.flight.context.cancellation.cancel();
                            }
                            interested
                        };
                        if !interested {
                            return Poll::Ready(Err(cancelled()));
                        }
                        // Polling may synchronously decode or complete an I/O operation. Neither
                        // the cache nor the flight mutex may be held during this call.
                        future.as_mut().poll(cx)
                    })
                    .await;
                    drop(future);
                    let result = {
                        let state = lock(&guard.flight.state);
                        if state
                            .waiters
                            .values()
                            .all(|w| w.cancellation.is_cancelled())
                        {
                            guard.flight.context.cancellation.cancel();
                            Err(cancelled())
                        } else {
                            result
                        }
                    };
                    let mut raw_proof = None;
                    let result = result.and_then(|prepared| {
                        let value = prepared.value;
                        if value.class() != key.class {
                            return Err(error(
                                Code::InvalidRequest,
                                "prepared cache identity mismatch",
                            ));
                        }
                        // Reject an oversized producer result before scanning any untrusted bytes.
                        let value = checked_value_budget(value, budget)?;
                        if let ResourceCacheValue::Raw(bytes) = &value {
                            let proof = if let Some(proof) = prepared.raw_proof {
                                if proof.digest() != key.digest || !proof.matches(bytes) {
                                    return Err(error(
                                        Code::InvalidRequest,
                                        "prepared cache identity mismatch",
                                    ));
                                }
                                proof
                            } else {
                                {
                                    let mut state = lock(&self.state);
                                    state.stats.raw_content_hashes += 1;
                                    state.stats.raw_content_hash_bytes += bytes.len() as u64;
                                }
                                VerifiedBlob::verify(bytes, key.digest).map_err(|_| {
                                    error(Code::InvalidRequest, "prepared cache identity mismatch")
                                })?
                            };
                            raw_proof = Some(proof);
                        } else if prepared.raw_proof.is_some() || value.fingerprint() != key.digest
                        {
                            return Err(error(
                                Code::InvalidRequest,
                                "prepared cache identity mismatch",
                            ));
                        }
                        Ok(value)
                    });
                    let result = self.complete(&guard, result, raw_proof);
                    drop(guard);
                    return if caller.cancellation.is_cancelled() {
                        Err(cancelled())
                    } else {
                        result
                    };
                }
            }
        }
    }
}
