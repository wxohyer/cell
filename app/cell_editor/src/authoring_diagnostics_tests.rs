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

#[cfg(feature = "read-scale-benchmark")]
mod allocation_endpoint_tests {
    use super::*;
    use cell_perf::allocation::AllocationWindow;
    use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};

    fn command(
        ids: &mut SequenceIdGenerator,
        asset: db::AssetId,
        target: SemanticRef,
        revision: u64,
        property: &str,
    ) -> cell_project::ProjectCommand {
        cell_project::ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: ids.generate(),
                target,
                operation: SemanticName::new("ui.property_set").unwrap(),
                arguments: std::collections::BTreeMap::from([
                    (
                        SemanticName::new("ui.property_name").unwrap(),
                        SemanticValue::Text(property.into()),
                    ),
                    (
                        SemanticName::new("ui.property_value").unwrap(),
                        SemanticValue::Text("next".into()),
                    ),
                ]),
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }
    fn target(ids: &mut SequenceIdGenerator) -> SemanticRef {
        SemanticRef::persistent(
            SemanticName::new("ui.widget").unwrap(),
            cell_id::IdGenerator::next_raw(ids),
        )
    }
    fn arm(project: db::ProjectId, asset: db::AssetId, target: SemanticRef) {
        assert!(
            arm_next_allocation_observation(
                project,
                asset,
                "ui.property_set",
                target,
                "text",
                7,
                AllocationWindow::start().unwrap(),
            )
            .is_ok()
        );
    }

    #[test]
    fn allocation_scope_rejects_wrong_target_field_revision_and_second_trace() {
        let _guard = test_capture_lock();
        let capture = start_capture(64);
        let mut ids = SequenceIdGenerator::new(84_100_000);
        let project = ids.generate();
        let asset = ids.generate();
        let expected_target = target(&mut ids);
        let different_target = target(&mut ids);
        for (actual_target, property, revision) in [
            (different_target, "text", 7),
            (expected_target.clone(), "visible", 7),
            (expected_target.clone(), "text", 8),
        ] {
            let cmd = command(&mut ids, asset, actual_target, revision, property);
            arm(project, asset, expected_target.clone());
            let _trace = Trace::new(Domain::Ui, project, asset, 1, None)
                .unwrap()
                .command_metadata(&cmd);
            let invalid = take_allocation_observation().unwrap();
            assert_eq!(
                invalid.invalid_reason,
                Some("unexpected_target_field_or_document_revision")
            );
            assert!(ARMED_ALLOCATION.lock().unwrap().is_none());
            assert!(AllocationWindow::start().unwrap().finish().is_some());
        }
        let cmd = command(&mut ids, asset, expected_target.clone(), 7, "text");
        arm(project, asset, expected_target);
        let first = Trace::new(Domain::Ui, project, asset, 1, None)
            .unwrap()
            .command_metadata(&cmd);
        assert!(take_allocation_observation().is_none());
        let _second = Trace::new(Domain::Ui, project, asset, 1, None)
            .unwrap()
            .command_metadata(&cmd);
        let invalid = take_allocation_observation().unwrap();
        assert_eq!(
            invalid.invalid_reason,
            Some("multiple_command_traces_in_allocation_window")
        );
        finish_allocation_observation(first);
        assert!(
            take_allocation_observation().is_none(),
            "late first endpoint cannot overwrite invalid result"
        );
        stop_capture(&capture);
    }

    #[test]
    fn allocation_scope_freezes_only_exact_installed_trace_and_clears_pending() {
        let _guard = test_capture_lock();
        let capture = start_capture(64);
        let mut ids = SequenceIdGenerator::new(84_200_000);
        let project = ids.generate();
        let asset = ids.generate();
        let target = target(&mut ids);
        let cmd = command(&mut ids, asset, target.clone(), 7, "text");
        arm(project, asset, target);
        let mut trace = Trace::new(Domain::Ui, project, asset, 1, None)
            .unwrap()
            .command_metadata(&cmd);
        trace.revision = Some(cell_project::ProjectRevision::new(8));
        let mut observations = UiObservations::default();
        observations.received(Some(trace));
        observations.update_complete();
        assert!(
            take_allocation_observation().is_none(),
            "pending projection is not update completion"
        );
        let unrelated = Trace {
            id: trace.id + 1,
            ..trace
        };
        finish_allocation_observation(unrelated);
        assert!(take_allocation_observation().is_none());
        assert!(AllocationWindow::start().is_err());
        let installed = observations.pending.remove(0);
        observations.installed.push(installed);
        observations.update_complete();
        let completed = take_allocation_observation().unwrap();
        assert_eq!(completed.trace.id, trace.id);
        assert!(completed.invalid_reason.is_none());
        assert!(completed.wall_ms.is_finite() && completed.wall_ms >= 0.);
        assert_eq!(
            completed.work_before.definition.capture_id,
            completed.work_after.definition.capture_id
        );
        let published = observer_snapshot(&capture_binding().unwrap());
        assert!(published.projection_pending.is_empty() && published.update_pending.is_empty());
        assert_eq!(published.endpoints_observed, 1);
        assert!(AllocationWindow::start().unwrap().finish().is_some());
        stop_capture(&capture);
    }

    #[test]
    fn allocation_scope_capture_replacement_invalidates_bound_window() {
        let _guard = test_capture_lock();
        let first = start_capture(64);
        let mut ids = SequenceIdGenerator::new(84_300_000);
        let project = ids.generate();
        let asset = ids.generate();
        let target = target(&mut ids);
        let cmd = command(&mut ids, asset, target.clone(), 7, "text");
        arm(project, asset, target);
        let mut trace = Trace::new(Domain::Ui, project, asset, 1, None)
            .unwrap()
            .command_metadata(&cmd);
        trace.revision = Some(cell_project::ProjectRevision::new(8));
        let mut observations = UiObservations::default();
        observations.received(Some(trace));
        observations.installed.push(trace);
        let second = start_capture(64);
        let invalid = take_allocation_observation().unwrap();
        assert_eq!(invalid.trace.capture_epoch, trace.capture_epoch);
        assert_eq!(invalid.invalid_reason, Some("diagnostic_capture_replaced"));
        let successor_window = AllocationWindow::start().unwrap();
        stop_capture(&first);
        observations.update_complete(); // Drops obsolete pending/installed Trace identities.
        assert!(observations.pending.is_empty() && observations.installed.is_empty());
        assert!(
            successor_window.finish().is_some(),
            "late old observer cannot close a new allocation epoch"
        );
        assert!(take_allocation_observation().is_none());
        stop_capture(&second);
    }
}
