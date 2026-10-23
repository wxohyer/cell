use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

// All diagnostic tests share the same process-global observer lock.
#[test]
fn old_capture_endpoint_cannot_enter_replacement_capture() {
    let _guard = test_capture_lock();
    let mut ids = SequenceIdGenerator::new(84_000_000);
    let first = start_capture(32);
    let binding_a = capture_binding().unwrap();
    let mut trace = Trace::new(Domain::Ui, ids.generate(), ids.generate(), 1, None).unwrap();
    trace.revision = Some(cell_project::ProjectRevision::new(1));
    let late_span = trace.span(Stage::UiCommandRoundTrip).unwrap();
    let mut observations = UiObservations::default();
    observations.received(Some(trace));
    observations.installed.push(trace);
    observations.publish();
    let temporary = tempfile::tempdir().unwrap();
    let export = temporary.path().join("old-capture.jsonl");
    observations.export = Some((binding_a.clone(), export.clone()));
    let second = start_capture(32);
    let binding_b = capture_binding().unwrap();
    let empty = observer_snapshot(&binding_b);
    assert!(
        empty.links.is_empty()
            && empty.projection_pending.is_empty()
            && empty.update_pending.is_empty()
    );
    assert_eq!((empty.observer_dropped, empty.endpoints_observed), (0, 0));
    assert_ne!(empty.capture_epoch, trace.capture_epoch);
    assert!(trace.point(Stage::UiWorkerAccept).is_none());
    drop(late_span);
    let old_records = first.snapshot().records;
    assert_eq!(
        old_records
            .iter()
            .filter(|record| record.stage == Stage::UiCommandRoundTrip)
            .count(),
        1
    );
    assert_eq!(
        old_records
            .iter()
            .filter(|record| record.stage == Stage::UiProjectionPending)
            .count(),
        1
    );
    assert!(second.snapshot().records.is_empty());
    stop_capture(&first);
    assert_eq!(current_epoch(), binding_b.epoch);
    observations.update_complete();
    assert!(
        second.snapshot().records.is_empty(),
        "late endpoints must not enter a replacement capture"
    );
    drop(observations); // Exports/stops A only, despite B being the active capture.
    assert_eq!(current_epoch(), binding_b.epoch);
    let rows: Vec<serde_json::Value> = std::fs::read_to_string(export)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let summary = rows
        .iter()
        .find(|row| row["observation"] == "capture_summary")
        .unwrap();
    assert_eq!(summary["capture_epoch"], binding_a.epoch);
    let fresh = Trace::new(Domain::Ui, trace.project, trace.asset, 1, None).unwrap();
    drop(fresh.point(Stage::UiWorkerAccept));
    assert_eq!(second.snapshot().records.len(), 1);
    stop_capture(&second);
    assert!(fresh.span(Stage::UiCommandDispatch).is_none());
    let third = start_capture(32);
    let observer = observer_snapshot(&capture_binding().unwrap());
    assert!(
        observer.links.is_empty()
            && observer.projection_pending.is_empty()
            && observer.update_pending.is_empty()
    );
    assert_eq!(
        (observer.observer_dropped, observer.endpoints_observed),
        (0, 0)
    );
    assert!(fresh.point(Stage::UiUpdateComplete).is_none());
    stop_capture(&third);
}

#[test]
fn host_frame_fixed_buckets_keep_totals_after_ring_eviction_and_reject_invalid_times() {
    let _guard = test_capture_lock();
    let capture = start_capture(32);
    for ms in [0., 1., 4., 8., 16., 33., 66., 100., 101.] {
        host_frames::observe(eui_winit::HostFrameStats {
            frame_interval_ms: ms,
            cpu_frame_ms: ms,
            ..Default::default()
        });
    }
    let s = host_frames::snapshot();
    assert_eq!(s.totals.cpu_frame_buckets, [2, 1, 1, 1, 1, 1, 1, 1]);
    host_frames::observe(eui_winit::HostFrameStats {
        frame_interval_ms: f64::NAN,
        cpu_frame_ms: -1.,
        ..Default::default()
    });
    for _ in 0..130 {
        host_frames::observe(Default::default());
    }
    let s = host_frames::snapshot();
    assert_eq!(s.records.len(), 128);
    assert_eq!(s.totals.count, 140);
    assert_eq!(s.dropped, 12);
    assert!(!s.detail_complete);
    assert_eq!(s.totals.invalid_timing_samples, 1);
    assert_eq!(s.totals.max_cpu_frame_ms, Some(101.));
    assert_eq!(s.totals.cpu_frame_buckets.iter().sum::<u64>(), 139);
    assert!(!s.gpu_execution_time_observed && !s.display_scanout_observed);
    assert_eq!(s.author_revision_attribution, "unavailable");
    stop_capture(&capture);
    host_frames::observe(Default::default());
    assert_eq!(host_frames::snapshot().totals.count, 140);
}
