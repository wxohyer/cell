//! A real Reference outcome must progress independently of a capability retry timer.
//! Only query delivery is controlled; the original Native Session owns acceptance.
use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct CapabilityGate {
    entered: AtomicBool,
    released: Mutex<bool>,
    changed: std::sync::Condvar,
}
impl CapabilityGate {
    pub(super) fn wait(&self) {
        self.entered.store(true, Ordering::SeqCst);
        let mut released = self.released.lock().unwrap();
        while !*released {
            released = self.changed.wait(released).unwrap();
        }
    }
    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.changed.notify_all();
    }
}
struct ReleaseCapability(Arc<CapabilityGate>);
impl Drop for ReleaseCapability {
    fn drop(&mut self) {
        self.0.release();
    }
}

fn poll_record(
    controller: &mut ProjectController,
    requests: &mut Vec<cell_semantics::SemanticRequestId>,
) {
    if let Some(outcome) = controller.poll_async() {
        assert!(outcome.error_code.is_none(), "poll failed: {outcome:?}");
        if let Some(receipt) = outcome.blueprint_submission {
            assert!(matches!(
                receipt.result,
                BlueprintSubmissionResult::Accepted { .. }
            ));
            requests.push(receipt.request);
        }
    }
}

fn wait_for_projection(
    controller: &mut ProjectController,
    cursor: ProjectEditCursor,
    node: NodeId,
    title: &str,
    requests: &mut Vec<cell_semantics::SemanticRequestId>,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut partial_page_seen = false;
    while Instant::now() < deadline {
        partial_page_seen |= controller
            .blueprint_author
            .receipt_delivery
            .as_ref()
            .is_some_and(|pending| pending.offset > 0);
        poll_record(controller, requests);
        let projected = controller.blueprint_snapshot().is_some_and(|snapshot| {
            snapshot.edit_cursor == Some(cursor)
                && snapshot
                    .document
                    .node(node)
                    .is_some_and(|node| node.title == title)
        });
        if projected
            && controller.blueprint_author.receipt_delivery.is_none()
            && !controller.has_pending_operation()
        {
            return partial_page_seen;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!(
        "accepted Reference did not progress by polling: expected={cursor:?}, actual={:?}, receipt_offset={:?}, capability_worker={}, retry_due={:?}",
        controller
            .blueprint_snapshot()
            .and_then(|snapshot| snapshot.edit_cursor),
        controller
            .blueprint_author
            .receipt_delivery
            .as_ref()
            .map(|pending| pending.offset),
        controller.blueprint_capabilities.worker_pending(),
        controller.blueprint_capabilities.retry_due_for_test()
    );
}

fn assert_original_pages(port: &BusyPort, reference: &ProjectChangeSetRef) {
    let pages = port.result_pages.lock().unwrap();
    let own = pages
        .iter()
        .filter(|(source, _, _)| source.command_id == reference.command_id)
        .collect::<Vec<_>>();
    assert!(
        own.len() >= 2,
        "the regression must exercise segmented Reference delivery"
    );
    let mut offset = 0;
    for (source, from, to) in own {
        assert_eq!(
            source, reference,
            "a page cannot switch the original command/source"
        );
        assert_eq!(*from, offset);
        assert!(*to > *from);
        offset = *to;
    }
    assert_eq!(offset, reference.result_bytes);
}

#[test]
fn accepted_reference_progresses_past_due_capability_retry_without_new_input() {
    let base = std::path::Path::new(
        "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-20261101/receipt-scheduler",
    );
    let (_temporary, mut controller, port, session, _asset, node) = setup_busy_branch_in(base);
    let mut requests = Vec::new();
    // The query Port may return a shorter legal page; the original Session still
    // supplies and validates every byte of the exact accepted result.
    port.result_page_limit.store(4096, Ordering::SeqCst);

    // First prove the exclusion is a real worker ownership rule, using the same
    // production capability TaskHost while an actual accepted Reference waits.
    let gate = Arc::new(CapabilityGate::default());
    let _release_on_panic = ReleaseCapability(gate.clone());
    *port.capability_gate.lock().unwrap() = Some(gate.clone());
    controller.invalidate_blueprint_operation_availability();
    let availability = controller.blueprint_operation_availability();
    assert!(availability.pending);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !gate.entered.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < deadline,
            "the real capability worker never entered"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let before = session.edit_cursor().unwrap();
    let accepts = port.accepts.load(Ordering::SeqCst);
    let first_title = format!("S2 held worker {}", "界".repeat(4096));
    let outcome = title_edit(&mut controller, node, &first_title);
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    let first_request = controller.blueprint_author.feedback_submission.unwrap().0;
    let deadline = Instant::now() + Duration::from_secs(5);
    while controller.blueprint_author.receipt_delivery.is_none() {
        poll_record(&mut controller, &mut requests);
        assert!(
            Instant::now() < deadline,
            "the actual command did not return a Reference"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let first_receipt = port
        .accepted_receipts
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    let ProjectSessionChangeDelivery::Reference {
        reference: first_source,
    } = &first_receipt.changes
    else {
        panic!("a synthetic pending flag cannot replace a real Reference receipt");
    };
    assert_eq!(
        first_receipt.status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    assert_eq!(first_receipt.from, before);
    assert_eq!(first_receipt.to.seq, before.seq + 1);
    let pending = controller
        .blueprint_author
        .receipt_delivery
        .as_ref()
        .unwrap();
    assert_eq!(pending.receipt.command_id, first_receipt.command_id);
    assert!(ProjectSessionHandle::ptr_eq(&pending.session, &session));
    assert!(controller.blueprint_capabilities.worker_pending());
    for _ in 0..8 {
        poll_record(&mut controller, &mut requests);
        assert!(controller.start_scene_refresh().is_none());
        assert_eq!(
            controller
                .blueprint_author
                .receipt_delivery
                .as_ref()
                .unwrap()
                .offset,
            0
        );
    }
    assert!(
        !port
            .result_pages
            .lock()
            .unwrap()
            .iter()
            .any(|(source, _, _)| source == first_source),
        "an actual capability worker must exclude receipt page reads"
    );
    gate.release();
    *port.capability_gate.lock().unwrap() = None;
    assert!(wait_for_projection(
        &mut controller,
        first_receipt.to,
        node,
        &first_title,
        &mut requests
    ));
    assert_original_pages(&port, first_source);
    assert_eq!(requests, [first_request]);
    assert_eq!(port.accepts.load(Ordering::SeqCst), accepts + 1);

    // A genuine transient capability query now creates the original retry timer.
    // Once due, keep that timer untouched and accept a second Reference through
    // the same author command path. From then on, only poll_async may make progress.
    controller.invalidate_blueprint_operation_availability();
    port.capability_busy_once.store(true, Ordering::SeqCst);
    assert!(controller.blueprint_operation_availability().pending);
    let deadline = Instant::now() + Duration::from_secs(5);
    while controller
        .blueprint_capabilities
        .retry_due_for_test()
        .is_none()
    {
        controller.poll_blueprint_operation_capabilities();
        assert!(
            Instant::now() < deadline,
            "the original transient-query retry was not scheduled"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let due = controller
        .blueprint_capabilities
        .retry_due_for_test()
        .unwrap();
    while web_time::Instant::now() < due {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        controller.blueprint_capabilities.needs_poll(),
        "a due timer must still request a wake"
    );
    assert!(!controller.blueprint_capabilities.worker_pending());
    let before = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let accepts = port.accepts.load(Ordering::SeqCst);
    let legacy = port.legacy_accepts.load(Ordering::SeqCst);
    let second_title = format!("S2 timer only {}", "新".repeat(4096));
    let outcome = title_edit(&mut controller, node, &second_title);
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    let second_request = controller.blueprint_author.feedback_submission.unwrap().0;
    let partial_page_seen = wait_for_projection(
        &mut controller,
        ProjectEditCursor {
            seq: before.seq + 1,
            ..before
        },
        node,
        &second_title,
        &mut requests,
    );
    assert!(
        partial_page_seen,
        "polling must advance the original Reference in bounded pages"
    );
    let second_receipt = port
        .accepted_receipts
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    let ProjectSessionChangeDelivery::Reference {
        reference: second_source,
    } = &second_receipt.changes
    else {
        panic!("timer-only proof requires the real accepted Reference");
    };
    assert_original_pages(&port, second_source);
    assert_eq!(requests, [first_request, second_request]);
    assert_eq!(second_receipt.from, before);
    assert_eq!(session.edit_cursor().unwrap(), second_receipt.to);
    assert_eq!(
        port.accepts.load(Ordering::SeqCst),
        accepts + 1,
        "polling cannot replay acceptance"
    );
    assert_eq!(port.legacy_accepts.load(Ordering::SeqCst), legacy);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        poll_record(&mut controller, &mut requests);
        if !controller.blueprint_operation_availability().pending {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "capability retry did not recover after receipt delivery"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        controller
            .blueprint_operation_availability()
            .reason(
                controller.blueprint_edit_context(),
                "blueprint.property_set"
            )
            .is_none()
    );
    assert!(!controller.has_pending_operation());
    assert!(controller.can_modify_project());
    println!(
        "S2_REFERENCE_RETRY_TIMER_COMPLETE {}",
        serde_json::json!({
            "first_command": first_receipt.command_id, "first_to": first_receipt.to,
            "second_command": second_receipt.command_id, "second_to": second_receipt.to,
            "semantic_requests": requests, "second_result_bytes": second_source.result_bytes,
            "second_accept_count": port.accepts.load(Ordering::SeqCst) - accepts,
            "partial_page_seen": partial_page_seen,
            "capability_worker_pending": controller.blueprint_capabilities.worker_pending(),
            "capability_retry_pending": controller.blueprint_capabilities.needs_poll(),
        })
    );
}
