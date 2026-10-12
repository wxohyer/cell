use super::*;
use std::sync::atomic::AtomicUsize;
struct Fake {
    calls: Arc<AtomicUsize>,
    drops: Arc<AtomicUsize>,
}
impl Drop for Fake {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}
impl Engine for Fake {
    fn identity(&self) -> Identity {
        Identity {
            path: PathBuf::from("/test/oidn"),
            hash: "00".repeat(32),
        }
    }
    fn retained(&self) -> Result<u64, String> {
        Ok(64)
    }
    fn forecast(&self, _: &TraceImage) -> Result<u64, String> {
        Ok(64)
    }
    fn run(
        &mut self,
        image: &TraceImage,
        cancel: &AtomicBool,
        _: RecipeDenoise,
    ) -> Result<TraceImage, String> {
        check_cancel(cancel)?;
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut result = image.clone();
        for pixel in &mut result.pixels {
            pixel[0] *= 0.9;
        }
        Ok(result)
    }
    fn statistics(&self) -> Statistics {
        Statistics::default()
    }
}
fn image() -> Arc<TraceImage> {
    Arc::new(TraceImage {
        width: 2,
        height: 2,
        epoch: 4,
        pixels: vec![[0.2, 0.3, 0.4, 0.5]; 4],
        samples: vec![8; 4],
        albedo: Some(vec![[0.2, 0.2, 0.2]; 4]),
        normals: Some(vec![[0., 0., 0.5]; 4]),
        shadow_catcher: None,
        invalid_samples: 0,
        diagnostics: Default::default(),
        debug_mode: 0,
        background_mode: 4,
    })
}
#[test]
fn worker_does_not_filter_before_grant_and_joins_before_returning_derived() {
    let calls = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let (c, d) = (calls.clone(), drops.clone());
    let mut work = DenoiseWork::spawn(RecipeDenoise::Oidn, 100, move |_| {
        Ok(Fake { calls: c, drops: d })
    })
    .unwrap();
    let cancel = CancellationToken::default();
    let deadline = Instant::now() + Duration::from_secs(2);
    assert_eq!(work.wait_ready(&cancel, deadline).unwrap(), 64);
    let raw = image();
    let plan = work.prepare(raw.clone(), 7, &cancel, deadline).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        plan.phase_bytes(64).unwrap(),
        plan.raw_bytes + plan.output_bytes
    );
    let result = work.run_after_admission(1000, &cancel, deadline).unwrap();
    assert!(!work.unfinished());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(result.image.samples, raw.samples);
    assert_eq!(result.image.albedo, raw.albedo);
    assert_eq!(result.report.raw_snapshot_serial, 7);
    assert_eq!(result.report.requested_mode, RecipeDenoise::Oidn);
}
#[test]
fn cancellation_before_grant_releases_raw_only_after_worker_join() {
    let calls = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let (c, d) = (calls.clone(), drops.clone());
    let mut work = DenoiseWork::spawn(RecipeDenoise::Oidn, 123, move |_| {
        Ok(Fake { calls: c, drops: d })
    })
    .unwrap();
    let cancel = CancellationToken::default();
    let deadline = Instant::now() + Duration::from_secs(2);
    work.wait_ready(&cancel, deadline).unwrap();
    let raw = image();
    let weak = Arc::downgrade(&raw);
    work.prepare(raw, 8, &cancel, deadline).unwrap();
    assert!(weak.upgrade().is_some());
    let _ = work.try_drain(Duration::from_secs(2));
    assert!(!work.unfinished());
    assert!(weak.upgrade().is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}
#[test]
fn derived_output_cannot_change_coverage_or_samples() {
    let raw = image();
    let mut bad = raw.as_ref().clone();
    bad.pixels[0][3] = 1.;
    assert!(validate_derived(&raw, &bad).is_err());
    let mut bad = raw.as_ref().clone();
    bad.samples[0] = 7;
    assert!(validate_derived(&raw, &bad).is_err());
}

thread_local! {
    static AFTER_FINISHED: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}
pub(super) fn after_finished() {
    AFTER_FINISHED.with(|hook| {
        if let Some(hook) = hook.borrow_mut().take() {
            hook();
        }
    });
}
struct ReleaseOnDrop(Option<mpsc::Sender<()>>);
impl ReleaseOnDrop {
    fn release(&mut self) {
        if let Some(send) = self.0.take() {
            let _ = send.send(());
        }
    }
}
impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.release();
    }
}
struct Blocking {
    fake: Fake,
    started: mpsc::Sender<()>,
    gate: mpsc::Receiver<()>,
}
impl Engine for Blocking {
    fn identity(&self) -> Identity {
        self.fake.identity()
    }
    fn retained(&self) -> Result<u64, String> {
        self.fake.retained()
    }
    fn forecast(&self, image: &TraceImage) -> Result<u64, String> {
        self.fake.forecast(image)
    }
    fn run(
        &mut self,
        image: &TraceImage,
        cancel: &AtomicBool,
        mode: RecipeDenoise,
    ) -> Result<TraceImage, String> {
        let _ = self.started.send(());
        // Simulate an SDK interval that does not invoke a progress callback.
        self.gate.recv().map_err(|_| "test SDK gate disconnected")?;
        self.fake.run(image, cancel, mode)
    }
    fn statistics(&self) -> Statistics {
        self.fake.statistics()
    }
}
#[test]
fn uncooperative_sdk_timeout_keeps_raw_and_charge_until_original_worker_joins() {
    let calls = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let (c, d) = (calls.clone(), drops.clone());
    let (started, observe_started) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let mut work = DenoiseWork::spawn(RecipeDenoise::Oidn, 128, move |_| {
        Ok(Blocking {
            fake: Fake { calls: c, drops: d },
            started,
            gate,
        })
    })
    .unwrap();
    // Created after Work so assertion unwinding releases the test gate before Work::drop joins.
    let mut release = ReleaseOnDrop(Some(release));
    let cancel = CancellationToken::default();
    let setup_deadline = Instant::now() + Duration::from_secs(2);
    work.wait_ready(&cancel, setup_deadline).unwrap();
    let raw = image();
    let weak = Arc::downgrade(&raw);
    work.prepare(raw, 9, &cancel, setup_deadline).unwrap();
    let error = work
        .run_after_admission(4096, &cancel, Instant::now() + Duration::from_millis(50))
        .err()
        .unwrap();
    observe_started
        .recv_timeout(Duration::from_secs(1))
        .unwrap();
    assert!(error.contains("deadline"));
    assert!(work.unfinished());
    assert_eq!(work.admitted_peak_bytes(), 4096);
    assert!(weak.upgrade().is_some());
    assert!(!work.try_drain(Duration::ZERO).unwrap());
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    release.release();
    let _ = work.try_drain(Duration::from_secs(2));
    assert!(!work.unfinished());
    assert!(weak.upgrade().is_none());
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}
#[test]
fn finished_event_is_not_join_and_drop_cannot_detach_the_original_thread() {
    let calls = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let (c, d) = (calls.clone(), drops.clone());
    let (reached, observe_reached) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let mut work = DenoiseWork::spawn(RecipeDenoise::Oidn, 128, move |_| {
        AFTER_FINISHED.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let _ = reached.send(());
                let _ = gate.recv();
            }))
        });
        Ok(Fake { calls: c, drops: d })
    })
    .unwrap();
    let mut release = ReleaseOnDrop(Some(release));
    let cancel = CancellationToken::default();
    let setup_deadline = Instant::now() + Duration::from_secs(2);
    work.wait_ready(&cancel, setup_deadline).unwrap();
    let raw = image();
    let weak = Arc::downgrade(&raw);
    work.prepare(raw, 10, &cancel, setup_deadline).unwrap();
    let error = work
        .run_after_admission(4096, &cancel, Instant::now() + Duration::from_millis(50))
        .err()
        .unwrap();
    observe_reached
        .recv_timeout(Duration::from_secs(1))
        .unwrap();
    assert!(error.contains("has not joined"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(work.unfinished() && weak.upgrade().is_some());
    assert!(!work.try_drain(Duration::ZERO).unwrap());
    let (dropped, observe_dropped) = mpsc::channel();
    let dropper = std::thread::spawn(move || {
        drop(work);
        let _ = dropped.send(());
    });
    assert!(matches!(
        observe_dropped.recv_timeout(Duration::from_millis(20)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    release.release();
    observe_dropped
        .recv_timeout(Duration::from_secs(2))
        .unwrap();
    dropper.join().unwrap();
    assert!(weak.upgrade().is_none());
}
