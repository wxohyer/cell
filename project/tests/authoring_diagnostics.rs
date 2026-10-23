use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::diagnostics::{
    PROJECT_PERFORMANCE_MAX_RECORDS, ProjectPerformanceCapture, ProjectPerformanceSpan,
    ProjectPerformanceStage, ProjectPerformanceWork,
};

// A single test owns this integration-test process's global capture lifecycle.
#[test]
fn recorder_is_opt_in_bounded_explicit_and_non_present() {
    let mut ids = SequenceIdGenerator::new(8_900_000);
    let command = ids.generate();
    let off = ProjectPerformanceSpan::start(ProjectPerformanceStage::Accept, Some(command));
    let first = ProjectPerformanceCapture::start(2);
    drop(off); // A span begun while disabled is never retroactively observed.
    assert!(first.snapshot().records.is_empty());
    for _ in 0..5 {
        ProjectPerformanceSpan::record(
            ProjectPerformanceStage::PhysicalWrite,
            Some(command),
            ProjectPerformanceWork {
                items: 1,
                logical_bytes: 3,
                physical_bytes: 2,
            },
        );
    }
    let snapshot = first.snapshot();
    assert_eq!(snapshot.capacity, 2);
    assert_eq!(snapshot.dropped, 3);
    assert_eq!(snapshot.totals.len(), 1);
    assert_eq!(snapshot.totals[0].records, 5);
    assert_eq!(snapshot.totals[0].work.physical_bytes, 10);
    assert_eq!(snapshot.totals[0].work.logical_bytes, 15);
    assert_eq!(
        snapshot
            .records
            .iter()
            .map(|r| r.sequence)
            .collect::<Vec<_>>(),
        vec![3, 4]
    );
    assert!(
        snapshot
            .records
            .iter()
            .all(|r| r.command_id == Some(command) && r.work.physical_bytes == 2)
    );
    first.drain();
    assert_eq!(first.snapshot().totals[0].records, 5);
    let in_flight =
        ProjectPerformanceSpan::start(ProjectPerformanceStage::UiUpdateComplete, Some(command))
            .with_correlation_id(77);
    let second = ProjectPerformanceCapture::start(0);
    first.stop(); // Stopping a replaced capture cannot stop the replacement.
    drop(in_flight);
    assert_eq!(first.snapshot().records.len(), 1);
    assert_eq!(first.snapshot().records[0].correlation_id, Some(77));
    ProjectPerformanceSpan::record(
        ProjectPerformanceStage::UiUpdateComplete,
        None,
        ProjectPerformanceWork::default(),
    );
    let json = serde_json::to_value(second.snapshot()).unwrap();
    assert_eq!(json["capacity"], 1);
    assert_eq!(json["records"][0]["stage"], "ui_update_complete");
    assert!(json["records"][0]["command_id"].is_null());
    assert!(!json.to_string().contains("present"));
    second.stop();
    ProjectPerformanceSpan::record(
        ProjectPerformanceStage::Accept,
        Some(command),
        ProjectPerformanceWork::default(),
    );
    assert_eq!(second.snapshot().records.len(), 1);
    let threaded = ProjectPerformanceCapture::start(4);
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let worker_barrier = barrier.clone();
    let worker = std::thread::spawn(move || {
        let span = ProjectPerformanceSpan::start(ProjectPerformanceStage::Accept, Some(command));
        worker_barrier.wait();
        worker_barrier.wait();
        drop(span);
    });
    barrier.wait();
    let replacement = ProjectPerformanceCapture::start(4);
    barrier.wait();
    worker.join().unwrap();
    assert_eq!(threaded.snapshot().records.len(), 1);
    assert!(replacement.snapshot().records.is_empty());
    threaded.stop();
    ProjectPerformanceSpan::record(
        ProjectPerformanceStage::Accept,
        Some(command),
        ProjectPerformanceWork::default(),
    );
    assert_eq!(replacement.snapshot().records.len(), 1);
    replacement.stop();
    let explicit_a = ProjectPerformanceCapture::start(8);
    let explicit_b = ProjectPerformanceCapture::start(8);
    drop(explicit_a.span(ProjectPerformanceStage::Accept, Some(command)));
    drop(explicit_a.point(ProjectPerformanceStage::UiWorkerAccept, Some(command)));
    explicit_a.stop();
    drop(explicit_a.point(ProjectPerformanceStage::UiReceiptConsume, Some(command)));
    let worker_capture = explicit_a.clone();
    std::thread::spawn(move || {
        drop(worker_capture.span(ProjectPerformanceStage::UiCommandRoundTrip, Some(command)));
    })
    .join()
    .unwrap();
    assert_eq!(explicit_a.snapshot().records.len(), 4);
    assert!(explicit_b.snapshot().records.is_empty());
    explicit_b.stop();
    let capped = ProjectPerformanceCapture::start(usize::MAX);
    assert_eq!(capped.snapshot().capacity, PROJECT_PERFORMANCE_MAX_RECORDS);
    capped.stop();
}
