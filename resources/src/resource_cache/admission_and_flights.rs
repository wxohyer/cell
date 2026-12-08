//! 资源缓存的准入控制、预留计划、并发在途去重（Flight）、ReadGuard 生命周期与预算记账。

use super::*;

impl ResourceCache {
    pub(super) fn admit(
        &self,
        key: ResourceCacheKey,
        budget: ResourcePrepareBudget,
        caller: &OperationContext,
        future_bytes: usize,
    ) -> Result<Admission<'_>, Error> {
        let Some(scope) = &self.managed else {
            return self.admit_local(key, budget, caller);
        };
        // Declare witnesses before the gate so every error/panic drops the gate
        // before receipts. No lock is held across the caller producer or await.
        let mut temporary;
        let retired;
        let mut plan = ReservationPlan {
            victims: Vec::new(),
            _candidates: Vec::new(),
        };
        let mut retired_entries = Vec::new();
        let gate = lock(&scope.inner.gate);
        {
            let mut state = lock(&self.state);
            if state.ready.contains_key(&key) || state.flights.contains_key(&key) {
                state.tick = state.tick.wrapping_add(1);
                let tick = state.tick;
                if let Some(entry) = state.ready.get_mut(&key) {
                    entry.used = tick;
                    let value = entry.value.clone();
                    state.stats.cache_hits = state.stats.cache_hits.wrapping_add(1);
                    return Ok(Admission::Ready(value));
                }
                let waiter = state.next_waiter.checked_add(1).ok_or_else(budget_error)?;
                let flight = state.flights.get(&key).unwrap().clone();
                {
                    let mut f = lock(&flight.state);
                    if flight.context.cancellation.is_cancelled() {
                        return Err(error(Code::Busy, "cancelled preparation is still exiting"));
                    }
                    if f.waiters.len() >= self.limits.max_waiters_per_key {
                        return Err(budget_error());
                    }
                    f.waiters.insert(
                        waiter,
                        Waiter {
                            cancellation: caller.cancellation.clone(),
                            waker: None,
                        },
                    );
                }
                state.next_waiter = waiter;
                state.stats.shared_waits = state.stats.shared_waits.wrapping_add(1);
                return Ok(Admission::Flight(ReadGuard {
                    cache: self,
                    key,
                    flight,
                    waiter,
                    leader: false,
                }));
            }
            if self.limits.max_waiters_per_key == 0
                || state.flights.len() >= self.limits.max_inflight
            {
                return Err(budget_error());
            }
            state.next_waiter.checked_add(1).ok_or_else(budget_error)?;
        }
        let mut amount = budget
            .value_bytes
            .checked_add(budget.scratch_bytes)
            .ok_or_else(budget_error)?;
        amount = amount
            .checked_add(future_bytes as u64)
            .and_then(|v| v.checked_add(std::mem::size_of::<ReadGuard<'_>>() as u64))
            .and_then(|v| v.checked_add(std::mem::size_of::<PreparedCacheValue>() as u64))
            .ok_or_else(budget_error)?;
        // Every sealed mip includes a nonzero inline DecodedTextureMip in its
        // retained_bytes, bounding its extra shared-allocation controls.
        if key.class == ResourceCacheClass::Mips {
            let headers = budget.value_bytes
                / (std::mem::size_of::<cell_3d::asset::DecodedTextureMip>() as u64);
            amount = amount
                .checked_add(
                    headers
                        .checked_mul(4 * std::mem::size_of::<usize>() as u64)
                        .ok_or_else(budget_error)?,
                )
                .ok_or_else(budget_error)?;
        }
        temporary = scope
            .inner
            .admission
            .reserve(amount)
            .map_err(source_admission_error)?;
        plan._candidates
            .try_reserve_exact(self.limits.max_entries)
            .map_err(|_| budget_error())?;
        plan.victims
            .try_reserve_exact(self.limits.max_entries)
            .map_err(|_| budget_error())?;
        let (mut projected, mut entries) = {
            let state = lock(&self.state);
            plan._candidates.extend(
                state
                    .ready
                    .iter()
                    .filter(|(_, entry)| entry.unreferenced())
                    .map(|(key, entry)| (*key, entry.used, entry.bytes)),
            );
            (state.stats, state.ready.len() + state.flights.len() + 1)
        };
        add_reservation(&mut projected, key.class, budget)?;
        // A total (tick,key) order exactly matches the original stable tick sort
        // of BTreeMap-ordered unique keys; the strict sorter has no heap scratch.
        plan._candidates
            .sort_unstable_by_key(|(key, used, _)| (*used, *key));
        for &(key, _, bytes) in &plan._candidates {
            if self.fits(&projected, entries) {
                break;
            }
            subtract_resident(&mut projected, key.class, bytes);
            entries -= 1;
            plan.victims.push(key);
        }
        if !self.fits(&projected, entries) {
            return Err(budget_error());
        }
        retired_entries
            .try_reserve_exact(plan.victims.len())
            .map_err(|_| budget_error())?;
        retired = scope
            .absorb_temporary(&mut temporary)
            .map_err(source_admission_error)?;
        // Gate prevents a new leader or ready alias. Existing completions only
        // reduce reservation totals/entry count, so this preflight cannot worsen.
        let result = {
            let mut state = lock(&self.state);
            for victim in &plan.victims {
                if let Some(entry) = take_ready(&mut state, *victim) {
                    retired_entries.push(entry);
                }
            }
            add_reservation(&mut state.stats, key.class, budget)?;
            state.tick = state.tick.wrapping_add(1);
            let waiter = state.next_waiter.checked_add(1).ok_or_else(budget_error)?;
            state.next_waiter = waiter;
            let mut context = OperationContext::default().with_priority(caller.priority);
            context.byte_budget = caller.byte_budget;
            let flight = Arc::new(Flight {
                budget,
                context,
                state: Mutex::new(FlightState {
                    outcome: FlightOutcome::Preparing,
                    waiters: BTreeMap::from([(
                        waiter,
                        Waiter {
                            cancellation: caller.cancellation.clone(),
                            waker: None,
                        },
                    )]),
                }),
            });
            state.flights.insert(key, flight.clone());
            state.stats.preparations = state.stats.preparations.wrapping_add(1);
            Admission::Flight(ReadGuard {
                cache: self,
                key,
                flight,
                waiter,
                leader: true,
            })
        };
        drop(gate);
        drop(retired_entries);
        drop(plan);
        drop(retired);
        drop(temporary);
        Ok(result)
    }

    pub(super) fn admit_local(
        &self,
        key: ResourceCacheKey,
        budget: ResourcePrepareBudget,
        caller: &OperationContext,
    ) -> Result<Admission<'_>, Error> {
        let mut state = lock(&self.state);
        state.tick = state.tick.wrapping_add(1);
        let tick = state.tick;
        if let Some(entry) = state.ready.get_mut(&key) {
            entry.used = tick;
            let value = entry.value.clone();
            state.stats.cache_hits = state.stats.cache_hits.wrapping_add(1);
            return Ok(Admission::Ready(value));
        }
        let waiter = state.next_waiter.checked_add(1).ok_or_else(budget_error)?;
        state.next_waiter = waiter;
        if let Some(flight) = state.flights.get(&key).cloned() {
            {
                let mut flight_state = lock(&flight.state);
                if flight.context.cancellation.is_cancelled() {
                    return Err(error(Code::Busy, "cancelled preparation is still exiting"));
                }
                if flight_state.waiters.len() >= self.limits.max_waiters_per_key {
                    return Err(budget_error());
                }
                flight_state.waiters.insert(
                    waiter,
                    Waiter {
                        cancellation: caller.cancellation.clone(),
                        waker: None,
                    },
                );
            }
            state.stats.shared_waits = state.stats.shared_waits.wrapping_add(1);
            return Ok(Admission::Flight(ReadGuard {
                cache: self,
                key,
                flight,
                waiter,
                leader: false,
            }));
        }
        if self.limits.max_waiters_per_key == 0 || state.flights.len() >= self.limits.max_inflight {
            return Err(budget_error());
        }
        self.reserve(&mut state, key.class, budget)?;
        let mut context = OperationContext::default().with_priority(caller.priority);
        context.byte_budget = caller.byte_budget;
        let flight = Arc::new(Flight {
            budget,
            context,
            state: Mutex::new(FlightState {
                outcome: FlightOutcome::Preparing,
                waiters: BTreeMap::from([(
                    waiter,
                    Waiter {
                        cancellation: caller.cancellation.clone(),
                        waker: None,
                    },
                )]),
            }),
        });
        state.flights.insert(key, flight.clone());
        state.stats.preparations = state.stats.preparations.wrapping_add(1);
        Ok(Admission::Flight(ReadGuard {
            cache: self,
            key,
            flight,
            waiter,
            leader: true,
        }))
    }

    pub(super) fn reservation_plan(
        &self,
        state: &CacheState,
        class: ResourceCacheClass,
        budget: ResourcePrepareBudget,
    ) -> Result<ReservationPlan, Error> {
        let mut projected = state.stats;
        add_reservation(&mut projected, class, budget)?;
        let mut entries = state.ready.len() + state.flights.len() + 1;
        let mut candidates: Vec<_> = state
            .ready
            .iter()
            .filter(|(_, entry)| entry.unreferenced())
            .map(|(key, entry)| (*key, entry.used, entry.bytes))
            .collect();
        candidates.sort_by_key(|(_, used, _)| *used);
        let mut victims = Vec::new();
        for &(key, _, bytes) in &candidates {
            if self.fits(&projected, entries) {
                break;
            }
            subtract_resident(&mut projected, key.class, bytes);
            entries -= 1;
            victims.push(key);
        }
        if !self.fits(&projected, entries) {
            return Err(budget_error());
        }
        Ok(ReservationPlan {
            victims,
            _candidates: candidates,
        })
    }
    pub(super) fn reserve(
        &self,
        state: &mut CacheState,
        class: ResourceCacheClass,
        budget: ResourcePrepareBudget,
    ) -> Result<(), Error> {
        let plan = self.reservation_plan(state, class, budget)?;
        for key in plan.victims {
            remove_ready(state, key);
        }
        add_reservation(&mut state.stats, class, budget)?;
        Ok(())
    }

    pub(super) fn fits(&self, stats: &ResourceCacheStats, entries: usize) -> bool {
        let raw = stats.raw_bytes.checked_add(stats.reserved_raw_bytes);
        let decoded = stats
            .decoded_bytes
            .checked_add(stats.reserved_decoded_bytes);
        raw.is_some_and(|n| n <= self.limits.max_raw_bytes)
            && decoded.is_some_and(|n| n <= self.limits.max_decoded_bytes)
            && stats.scratch_bytes <= self.limits.max_scratch_bytes
            && total_bytes(stats).is_some_and(|n| n <= self.limits.max_total_bytes)
            && entries <= self.limits.max_entries
    }

    pub(super) fn complete(
        &self,
        guard: &ReadGuard<'_>,
        mut result: Result<ResourceCacheValue, Error>,
        raw_proof: Option<VerifiedBlob>,
    ) -> Result<ResourceCacheValue, Error> {
        let mut retired_result = None;
        let wake = {
            let mut state = lock(&self.state);
            let mut flight = lock(&guard.flight.state);
            if !state
                .flights
                .get(&guard.key)
                .is_some_and(|v| Arc::ptr_eq(v, &guard.flight))
            {
                return Err(cancelled());
            }
            if flight
                .waiters
                .values()
                .all(|w| w.cancellation.is_cancelled())
            {
                guard.flight.context.cancellation.cancel();
                if self.managed.is_some() {
                    retired_result = Some(std::mem::replace(&mut result, Err(cancelled())));
                } else {
                    result = Err(cancelled());
                }
            }
            state.flights.remove(&guard.key);
            subtract_reservation(&mut state.stats, guard.key.class, guard.flight.budget);
            if let Ok(value) = &result {
                let bytes = value.retained_bytes();
                match guard.key.class {
                    ResourceCacheClass::Raw => state.stats.raw_bytes += bytes,
                    _ => state.stats.decoded_bytes += bytes,
                }
                let used = state.tick;
                state.ready.insert(
                    guard.key,
                    ReadyEntry {
                        value: value.clone(),
                        raw_proof,
                        bytes,
                        used,
                    },
                );
            }
            flight.outcome = FlightOutcome::Finished(result.clone());
            waiter_wakers(&mut flight, self.managed.is_some())
        };
        drop(retired_result);
        for waker in wake {
            waker.wake();
        }
        result
    }
}

impl ReadGuard<'_> {
    pub(super) fn register_waker(&self, waker: &Waker) {
        if self.cache.managed.is_some() {
            let fresh = waker.clone();
            let retired = {
                let mut state = lock(&self.flight.state);
                state
                    .waiters
                    .get_mut(&self.waiter)
                    .unwrap()
                    .waker
                    .replace(fresh)
            };
            drop(retired); // arbitrary RawWaker Drop occurs outside flight/cache locks
        } else {
            lock(&self.flight.state)
                .waiters
                .get_mut(&self.waiter)
                .unwrap()
                .waker = Some(waker.clone());
        }
    }
}
pub(super) fn waiter_wakers(state: &mut FlightState, strict: bool) -> Vec<Waker> {
    if strict {
        state
            .waiters
            .values_mut()
            .filter_map(|w| w.waker.take())
            .collect()
    } else {
        state
            .waiters
            .values()
            .filter_map(|w| w.waker.clone())
            .collect()
    }
}

impl Drop for ReadGuard<'_> {
    fn drop(&mut self) {
        let mut retired_waiter = None;
        let wake = {
            let mut state = lock(&self.cache.state);
            let mut flight = lock(&self.flight.state);
            if self.cache.managed.is_some() {
                retired_waiter = flight.waiters.remove(&self.waiter);
            } else {
                flight.waiters.remove(&self.waiter);
            }
            if flight
                .waiters
                .values()
                .all(|w| w.cancellation.is_cancelled())
            {
                self.flight.context.cancellation.cancel();
            }
            if self.leader && matches!(flight.outcome, FlightOutcome::Preparing) {
                // A forced Future drop cannot transfer a non-Send, borrowing producer. Release
                // its reservation and let remaining consumers elect a fresh local producer.
                if state
                    .flights
                    .get(&self.key)
                    .is_some_and(|v| Arc::ptr_eq(v, &self.flight))
                {
                    state.flights.remove(&self.key);
                    subtract_reservation(&mut state.stats, self.key.class, self.flight.budget);
                    state.stats.abandoned_flights = state.stats.abandoned_flights.wrapping_add(1);
                }
                flight.outcome = FlightOutcome::Abandoned;
            }
            waiter_wakers(&mut flight, self.cache.managed.is_some())
        };
        drop(retired_waiter);
        for waker in wake {
            waker.wake();
        }
    }
}

pub(super) fn checked_value_budget(
    value: ResourceCacheValue,
    budget: ResourcePrepareBudget,
) -> Result<ResourceCacheValue, Error> {
    if value.retained_bytes() > budget.value_bytes {
        Err(budget_error())
    } else {
        Ok(value)
    }
}

pub(super) fn total_bytes(stats: &ResourceCacheStats) -> Option<u64> {
    stats
        .raw_bytes
        .checked_add(stats.decoded_bytes)?
        .checked_add(stats.reserved_raw_bytes)?
        .checked_add(stats.reserved_decoded_bytes)?
        .checked_add(stats.scratch_bytes)
}

pub(super) fn add_reservation(
    stats: &mut ResourceCacheStats,
    class: ResourceCacheClass,
    budget: ResourcePrepareBudget,
) -> Result<(), Error> {
    let slot = match class {
        ResourceCacheClass::Raw => &mut stats.reserved_raw_bytes,
        _ => &mut stats.reserved_decoded_bytes,
    };
    *slot = slot
        .checked_add(budget.value_bytes)
        .ok_or_else(budget_error)?;
    stats.scratch_bytes = stats
        .scratch_bytes
        .checked_add(budget.scratch_bytes)
        .ok_or_else(budget_error)?;
    Ok(())
}

pub(super) fn subtract_reservation(
    stats: &mut ResourceCacheStats,
    class: ResourceCacheClass,
    budget: ResourcePrepareBudget,
) {
    match class {
        ResourceCacheClass::Raw => stats.reserved_raw_bytes -= budget.value_bytes,
        _ => stats.reserved_decoded_bytes -= budget.value_bytes,
    }
    stats.scratch_bytes -= budget.scratch_bytes;
}

pub(super) fn subtract_resident(stats: &mut ResourceCacheStats, class: ResourceCacheClass, bytes: u64) {
    match class {
        ResourceCacheClass::Raw => stats.raw_bytes -= bytes,
        _ => stats.decoded_bytes -= bytes,
    }
}

pub(super) fn take_ready(state: &mut CacheState, key: ResourceCacheKey) -> Option<ReadyEntry> {
    let entry = state.ready.remove(&key)?;
    subtract_resident(&mut state.stats, key.class, entry.bytes);
    state.stats.evictions = state.stats.evictions.wrapping_add(1);
    Some(entry)
}
pub(super) fn remove_ready(state: &mut CacheState, key: ResourceCacheKey) {
    // Original None path keeps its original immediate local retirement.
    drop(take_ready(state, key));
}
