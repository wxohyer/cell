use super::*;
#[test]
fn memory32_ranges_reject_wrap_null_empty_and_aliases() {
    assert!(region(u32::MAX, 2, usize::MAX).is_err());
    assert!(region(0, 4, 8).is_err());
    assert!(region(1, 0, 8).is_err());
    assert!(region(4, 5, 8).is_err());
    assert!(overlaps(&(2..6), &(5..8)));
    assert!(!overlaps(&(2..6), &(6..8)));
}
#[test]
fn completion_cancel_after_consumption_is_not_a_second_terminal_or_false_cancel() {
    let completion = Completion::new();
    completion.finish(Ok(42));
    assert_eq!(completion.take().unwrap().unwrap(), 42);
    completion.cancel();
    assert!(!completion.cancelled.load(Ordering::Acquire));
    assert!(completion.take().is_none());
    completion.finish(Ok(43));
    assert!(completion.take().is_none());
}
#[test]
fn staging_reservation_lives_until_output_drop_and_failed_reservation_does_not_leak() {
    let counter = Arc::new(AtomicUsize::new(0));
    let first = StagingPermit::reserve(counter.clone(), STAGING_BYTES).unwrap();
    assert!(StagingPermit::reserve(counter.clone(), 1).is_err());
    assert_eq!(counter.load(Ordering::Acquire), STAGING_BYTES);
    drop(first);
    assert_eq!(counter.load(Ordering::Acquire), 0);
    assert!(StagingPermit::reserve(counter, 1).is_ok());
}

use crate::{ModuleEntry, ModuleSection};
#[path = "../../tests/support/native_faults.rs"]
#[allow(dead_code)]
mod faults;

#[test]
fn dropping_only_backend_keeps_epoch_alive_until_running_store_and_workers_exit() {
    let backend = NativeBackend::new().unwrap();
    let module = Arc::new(
        ValidatedModule::validate(faults::build(faults::Fault::InvokeLoop).into()).unwrap(),
    );
    let request = wire::encode_request(
        &module.section().library.functions[0],
        &Default::default(),
        Default::default(),
    )
    .unwrap();
    let task = backend.submit(module, 0, request).unwrap();
    let timeout = Instant::now() + Duration::from_secs(15);
    while !task.is_running() {
        assert!(!task.is_finished());
        assert!(Instant::now() < timeout);
        thread::sleep(Duration::from_millis(1));
    }
    let workers = backend.inner.live_workers.clone();
    let ticker = backend.inner.epoch_running.clone();
    // Hold one worker-lifetime reservation across shutdown to control the
    // retirement race independent of how quickly this machine consumes fuel.
    let cleanup = WorkerLifetime::new(workers.clone());
    let started = Instant::now();
    drop(backend);
    assert_eq!(
        task.try_recv().unwrap().unwrap_err().kind,
        NativeErrorKind::Cancelled
    );
    while task.is_running() || workers.load(Ordering::Acquire) != 1 {
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "shutdown must retire guest, workers and epoch ticker"
        );
        thread::sleep(Duration::from_millis(1));
    }
    thread::sleep(EPOCH_TICK * 3);
    assert!(
        ticker.load(Ordering::Acquire),
        "a remaining worker must keep epochs alive after backend drop"
    );
    drop(cleanup);
    while ticker.load(Ordering::Acquire) {
        assert!(started.elapsed() < Duration::from_millis(500));
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(workers.load(Ordering::Acquire), 0);
    assert!(task.try_recv().is_none());
}

#[test]
fn unspawned_worker_reservation_is_released_on_drop() {
    let counter = Arc::new(AtomicUsize::new(0));
    let guard = WorkerLifetime::new(counter.clone());
    assert_eq!(counter.load(Ordering::Acquire), 1);
    // A failed Builder::spawn drops its captured closure, which owns this guard.
    drop(move || drop(guard));
    assert_eq!(counter.load(Ordering::Acquire), 0);
}

#[test]
fn expired_wall_deadline_traps_real_wasm_at_the_epoch_callback_with_fuel_remaining() {
    let engine = engine().unwrap();
    let verified = ValidatedModule::validate(faults::build(faults::Fault::None).into()).unwrap();
    let module = Module::new(&engine, verified.bytes().as_ref()).unwrap();
    let mut store = Store::new(
        &engine,
        InvocationState {
            limits: StoreLimitsBuilder::new()
                .memory_size(32 * 1024 * 1024)
                .build(),
            completion: Arc::new(Completion::new()),
            shutdown: Arc::new(AtomicBool::new(false)),
            deadline: Instant::now(),
        },
    );
    configure_store(&mut store).unwrap();
    let instance = Instance::new(&mut store, &module, &[]).unwrap();
    let version = instance
        .get_typed_func::<(), i32>(&mut store, "cell_abi_version")
        .unwrap();
    // Simulate a reached clock deadline, retaining the production fuel amount.
    store.set_epoch_deadline(0);
    let error = version.call(&mut store, ()).unwrap_err();
    assert_eq!(trap(error, store.data()).kind, NativeErrorKind::Deadline);
    assert!(store.get_fuel().unwrap() > 0);
}

// Controlled occupied lanes: public admission/cancellation stays real while no
// worker drains the queue behind the test's back.
fn occupied_backend() -> NativeBackend {
    NativeBackend {
        inner: Arc::new(BackendInner {
            tasks: Arc::new(PendingQueue::new(QUEUED_TASKS)),
            preparations: Arc::new(PendingQueue::new(QUEUED_PREPARATIONS)),
            cache: Arc::new(Mutex::new(ModuleCache::default())),
            shutdown: Arc::new(AtomicBool::new(false)),
            live_workers: Arc::new(AtomicUsize::new(0)),
            epoch_running: Arc::new(AtomicBool::new(false)),
            task_controls: Mutex::new(vec![]),
            buffer_controls: Mutex::new(vec![]),
            buffer_inputs: Arc::new(AtomicUsize::new(0)),
            buffer_outputs: Arc::new(AtomicUsize::new(0)),
            typed_staging: Arc::new(AtomicUsize::new(0)),
            preparation_controls: Mutex::new(vec![]),
        }),
    }
}
fn verified(fault: faults::Fault) -> Arc<ValidatedModule> {
    Arc::new(ValidatedModule::validate(faults::build(fault).into()).unwrap())
}
fn request(module: &ValidatedModule) -> Vec<u8> {
    wire::encode_request(
        &module.section().library.functions[0],
        &Default::default(),
        Default::default(),
    )
    .unwrap()
}
#[test]
fn cancelling_pending_tasks_immediately_reclaims_slots_and_raw_module_ownership() {
    let backend = occupied_backend();
    let module = verified(faults::Fault::None);
    let raw = Arc::downgrade(&module);
    let tasks = (0..QUEUED_TASKS)
        .map(|_| backend.submit(module.clone(), 0, request(&module)).unwrap())
        .collect::<Vec<_>>();
    assert!(
        matches!(backend.submit(module.clone(),0,request(&module)),Err(error) if error.kind==NativeErrorKind::QueueFull)
    );
    drop(module);
    assert!(raw.upgrade().is_some());
    for task in tasks {
        task.cancel();
        assert_eq!(
            task.try_recv().unwrap().unwrap_err().kind,
            NativeErrorKind::Cancelled
        );
    }
    assert!(
        raw.upgrade().is_none(),
        "pending cancellation must drop the queued raw module synchronously"
    );
    assert!(backend.inner.tasks.state.lock().unwrap().pending.is_empty());
    let module = verified(faults::Fault::None);
    assert!(backend.submit(module.clone(), 0, request(&module)).is_ok());
}
#[test]
fn cancelling_pending_preparations_frees_capacity_but_does_not_revoke_an_active_compiler() {
    let backend = occupied_backend();
    let module = verified(faults::Fault::None);
    let raw = Arc::downgrade(&module);
    let preparations = (0..QUEUED_PREPARATIONS)
        .map(|_| backend.prepare(module.clone()).unwrap())
        .collect::<Vec<_>>();
    assert!(
        matches!(backend.prepare(module.clone()),Err(error) if error.kind==NativeErrorKind::QueueFull)
    );
    drop(module);
    for prepare in preparations {
        prepare.cancel();
    }
    assert!(raw.upgrade().is_none());
    let module = verified(faults::Fault::None);
    let raw = Arc::downgrade(&module);
    let preparation = backend.prepare(module).unwrap();
    let active = backend.inner.preparations.pop().unwrap();
    preparation.cancel();
    assert!(
        raw.upgrade().is_some(),
        "an already active compilation retains its own input until it returns"
    );
    assert!(
        backend
            .inner
            .preparations
            .state
            .lock()
            .unwrap()
            .pending
            .is_empty()
    );
    drop(active);
    assert!(raw.upgrade().is_none());
}
#[test]
fn hot_module_runs_while_the_cold_preparation_lane_is_full() {
    let backend = occupied_backend();
    let engine = engine().unwrap();
    let hot = verified(faults::Fault::None);
    let compiled = Module::new(&engine, hot.bytes().as_ref()).unwrap();
    backend
        .inner
        .cache
        .lock()
        .unwrap()
        .insert(Arc::new(Cached {
            digest: hot.digest().into(),
            raw_bytes: hot.bytes().len(),
            module: compiled,
        }))
        .unwrap();
    let cold = verified(faults::Fault::BadVersion);
    let _blocked = (0..QUEUED_PREPARATIONS)
        .map(|_| backend.prepare(cold.clone()).unwrap())
        .collect::<Vec<_>>();
    let prepare = backend.prepare(hot.clone()).unwrap();
    assert!(prepare.try_recv().unwrap().unwrap().cache_hit);
    assert_eq!(
        backend
            .inner
            .preparations
            .state
            .lock()
            .unwrap()
            .pending
            .len(),
        QUEUED_PREPARATIONS
    );
    let task = backend.submit(hot.clone(), 0, request(&hot)).unwrap();
    let Work::Scalar(mut job) = backend.inner.tasks.pop().unwrap() else {
        panic!("expected scalar work");
    };
    let completion = Arc::new(Completion::new());
    let admitted = Instant::now();
    request_preparation(
        &backend.inner.preparations,
        &backend.inner.cache,
        PreparationJob {
            keep_module: true,
            verified: hot,
            completion: completion.clone(),
            admitted,
            deadline: admitted + PREPARATION_DEADLINE,
        },
    )
    .unwrap();
    let prepared = completion.take().unwrap().unwrap();
    let output = execute(
        &engine,
        &prepared,
        &mut job,
        &backend.inner.shutdown,
        Arc::new(AtomicUsize::new(0)),
        Duration::ZERO,
    )
    .unwrap();
    assert_eq!(
        output.outputs.values()["result"],
        cell_blueprint_function::ScalarValue::Number(12.5)
    );
    job.completion.finish(Ok(output));
    assert!(task.try_recv().unwrap().unwrap().timings.cache_hit);
}
#[test]
fn compiled_cache_does_not_evict_pinned_instances_and_close_releases_unpinned_code() {
    let engine = engine().unwrap();
    let mut cache = ModuleCache::default();
    let mut pins = vec![];
    for fault in [
        faults::Fault::None,
        faults::Fault::BadVersion,
        faults::Fault::ZeroAllocation,
        faults::Fault::Overlap,
        faults::Fault::Overflow,
        faults::Fault::OutOfBounds,
        faults::Fault::ResponseOverlap,
        faults::Fault::WrongStatus,
    ] {
        let module = verified(fault);
        let entry = Arc::new(Cached {
            digest: module.digest().into(),
            raw_bytes: module.bytes().len(),
            module: Module::new(&engine, module.bytes().as_ref()).unwrap(),
        });
        cache.insert(entry.clone()).unwrap();
        pins.push(entry);
    }
    let module = verified(faults::Fault::Grow);
    let next = Arc::new(Cached {
        digest: module.digest().into(),
        raw_bytes: module.bytes().len(),
        module: Module::new(&engine, module.bytes().as_ref()).unwrap(),
    });
    assert_eq!(
        cache.insert(next.clone()).unwrap_err().kind,
        NativeErrorKind::Budget
    );
    assert_eq!(cache.entries.len(), CACHE_MODULES);
    let pinned = Arc::downgrade(&pins[0]);
    let active = pins.remove(0);
    drop(pins);
    cache.insert(next).unwrap();
    assert!(
        cache.get(&active.digest).is_some(),
        "the still active module is not an eviction victim"
    );
    cache.clear();
    assert!(pinned.upgrade().is_some());
    drop(active);
    assert!(pinned.upgrade().is_none());
}

#[test]
fn queued_buffer_cancel_drops_physical_guards_before_terminal_receipt() {
    use cell_blueprint_function::buffer::{BufferLimits, CallArguments, HostCall};
    struct Guard(Arc<AtomicUsize>);
    impl Drop for Guard {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }
    #[path = "../../tests/support/buffer_faults.rs"]
    mod buffer_faults;
    let backend = occupied_backend();
    let module = buffer_faults::module("ok");
    let exited = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let host = HostCall::prepare(
        &module.section().library.functions[0],
        CallArguments::default(),
        BufferLimits::default(),
    )
    .unwrap();
    let task = backend
        .submit_buffer(
            module,
            0,
            host,
            Box::new(Guard(exited.clone())),
            Box::new(Guard(output.clone())),
        )
        .unwrap();
    assert!(backend.buffer_transport_stats().input_bytes > 0);
    assert_eq!(exited.load(Ordering::Acquire), 0);
    assert!(task.try_recv().is_none());
    task.cancel();
    assert_eq!(exited.load(Ordering::Acquire), 1);
    assert_eq!(output.load(Ordering::Acquire), 1);
    assert_eq!(backend.buffer_transport_stats().input_bytes, 0);
    assert_eq!(
        task.try_recv().unwrap().unwrap_err().kind,
        NativeErrorKind::Cancelled
    );
}
