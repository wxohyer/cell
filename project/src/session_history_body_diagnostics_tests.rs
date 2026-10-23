use super::*;
use crate::diagnostics::{ProjectPerformanceCapture, ProjectPerformanceStage};

// Execute with a single test filter: this intentionally owns the global recorder.
#[test]
fn opt_in_diagnostics_preserve_author_metadata_history_and_materialization() {
    fn scenario(enabled: bool) -> (Vec<u8>, crate::ProjectHistoryState, usize, usize) {
        let mut f = Fixture::new();
        let metadata = serde_json::to_value(&f.session.state.catalog).unwrap();
        let capture = enabled.then(|| ProjectPerformanceCapture::start(4));
        f.edit(f.target, 1, true);
        let first_encodes = f.checks.encodes.load(Ordering::Relaxed);
        f.edit(f.target, 2, true);
        f.accept(ProjectCommand::Undo);
        f.accept(ProjectCommand::Redo);
        assert!(
            !f.session.state.working_copies[&f.target]
                .bytes
                .is_materialized()
        );
        assert_eq!(
            f.checks.encodes.load(Ordering::Relaxed),
            first_encodes,
            "warm edits and history must not gain full-body encoding from diagnostics"
        );
        assert_eq!(
            serde_json::to_value(&f.session.state.catalog).unwrap(),
            metadata,
            "author diagnostics must not change catalog metadata"
        );
        let encodes = f.checks.encodes.load(Ordering::Relaxed);
        let opens = f.checks.opens.load(Ordering::Relaxed);
        if let Some(capture) = capture {
            capture.stop();
            let snapshot = capture.snapshot();
            assert!(snapshot.dropped > 0);
            assert!(
                snapshot
                    .totals
                    .iter()
                    .any(|total| total.stage == ProjectPerformanceStage::Accept
                        && total.records == 4)
            );
            assert_eq!(snapshot.records.len(), 4);
        }
        // Only after checking encode counters may the oracle explicitly materialize.
        let body = f.session.state.working_copies[&f.target]
            .bytes
            .as_slice()
            .to_vec();
        assert_eq!(body, b"2");
        assert_eq!(f.session.state.working_copies[&f.target].revision, 2);
        (body, f.session.history_state(), encodes, opens)
    }
    assert_eq!(scenario(false), scenario(true));
}
