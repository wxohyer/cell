//! Host delivery lifecycle regressions. These exercise Automation itself, without
//! claiming Core persistence, CLI process exits, or GUI interaction coverage.
use super::*;

fn host() -> Automation {
    Automation::start(Arc::new(|| {})).unwrap()
}

fn context() -> HostContext<'static> {
    HostContext {
        session: None,
        session_generation: 0,
        state: json!({}),
        busy: false,
        admission: HostAdmission::default(),
        runtime_access: None,
        authorize: &|_, _| true,
    }
}

fn lookup(app: &mut Automation, id: &str) -> Value {
    let envelope = Envelope {
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        instance: app.instance().instance.clone(),
        request_id: uuid::Uuid::new_v4().to_string(),
        grant: Some(app.grant.clone()),
        request: Request::Operation {
            operation: id.into(),
        },
    };
    app.dispatch(envelope, &context(), &mut |_| Ok(json!({})))
        .unwrap()
}

fn old_receipt(app: &mut Automation, id: &str) {
    app.receipts.insert(
        id.into(),
        Receipt {
            bytes: 100_000,
            generation: 0,
            state: OperationState::Completed {
                result: json!({
                    "command_id":"projectcmd:original", "status":"applied", "revision":7,
                    "private_payload":"must-be-released"
                }),
            },
            changed: Instant::now() - Duration::from_secs(TOMBSTONE_TTL_SECONDS + 1),
        },
    );
}

#[test]
fn ttl_releases_body_preserves_known_summary_and_does_not_acknowledge() {
    let mut app = host();
    let id = uuid::Uuid::new_v4().to_string();
    old_receipt(&mut app, &id);
    app.expire_result_bodies();
    assert!(!app.receipts.contains_key(&id));
    assert!(!app.tombstones[&id].acknowledged);
    let observed = lookup(&mut app, &id);
    assert_eq!(observed["receipt"]["state"], "payload_expired");
    let summary = &observed["receipt"]["summary"];
    assert_eq!(summary["command_id"], "projectcmd:original");
    assert_eq!(summary["status"], "applied");
    assert_eq!(summary["wire_error"], "result_body_unavailable");
    assert_eq!(summary["complete_diff"], false);
    assert_eq!(observed["retry_safe"], false);
    assert!(!observed.to_string().contains("must-be-released"));
    app.expire_result_bodies();
    assert_eq!(lookup(&mut app, &id), observed);
}

#[test]
fn explicit_ack_fact_survives_ttl_and_expired_uuid_cannot_start_another_task() {
    let mut app = host();
    let id = uuid::Uuid::new_v4().to_string();
    old_receipt(&mut app, &id);
    app.expire_result_bodies();
    assert_eq!(app.acknowledge(&id, 0).unwrap()["acknowledged"], true);
    app.expire_result_bodies();
    assert_eq!(lookup(&mut app, &id)["receipt"]["state"], "acknowledged");
    let error = app
        .start_view(
            ViewIntent::SessionClose,
            "session.close",
            id.clone(),
            &context(),
        )
        .unwrap_err();
    assert_eq!(error.code, "already_submitted");
    assert!(!app.has_work());
    assert!(app.tombstones.contains_key(&id));
}

#[test]
fn full_fact_registry_backpressures_without_evicting_the_oldest_expired_fact() {
    let mut app = host();
    let oldest = uuid::Uuid::new_v4().to_string();
    old_receipt(&mut app, &oldest);
    app.expire_result_bodies();
    for index in 1..MAX_TOMBSTONES {
        let seq = app.next_tombstone_seq();
        app.tombstones.insert(
            format!("retained-{index}"),
            Tombstone {
                generation: 0,
                acknowledged: false,
                seq,
                terminal_at: Instant::now() - Duration::from_secs(TOMBSTONE_TTL_SECONDS + 1),
                summary: json!({}),
            },
        );
    }
    app.expire_result_bodies();
    let error = app
        .start_view(
            ViewIntent::SessionClose,
            "session.close",
            uuid::Uuid::new_v4().to_string(),
            &context(),
        )
        .unwrap_err();
    assert_eq!(error.code, "budget_exceeded");
    assert_eq!(app.tombstones.len(), MAX_TOMBSTONES);
    assert_eq!(
        lookup(&mut app, &oldest)["receipt"]["state"],
        "payload_expired"
    );
}

#[test]
fn evicts_oldest_acknowledged_tombstone_fifo_at_max_tombstones() {
    let mut app = host();
    let oldest_ack = "ack-oldest".to_owned();
    let seq0 = app.next_tombstone_seq();
    app.tombstones.insert(
        oldest_ack.clone(),
        Tombstone {
            generation: 0,
            acknowledged: true,
            seq: seq0,
            terminal_at: Instant::now(),
            summary: json!({}),
        },
    );
    let second_ack = "ack-second".to_owned();
    let seq1 = app.next_tombstone_seq();
    app.tombstones.insert(
        second_ack.clone(),
        Tombstone {
            generation: 0,
            acknowledged: true,
            seq: seq1,
            terminal_at: Instant::now(),
            summary: json!({}),
        },
    );
    for index in 2..MAX_TOMBSTONES {
        let seq = app.next_tombstone_seq();
        app.tombstones.insert(
            format!("unack-{index}"),
            Tombstone {
                generation: 0,
                acknowledged: false,
                seq,
                terminal_at: Instant::now(),
                summary: json!({}),
            },
        );
    }
    let fresh = uuid::Uuid::new_v4().to_string();
    assert!(app.ensure_operation_slot(&fresh).is_ok());
    assert!(!app.tombstones.contains_key(&oldest_ack));
    assert!(app.tombstones.contains_key(&second_ack));
    assert_eq!(app.tombstones.len(), MAX_TOMBSTONES - 1);
}

#[test]
fn byte_budget_pressure_retires_oldest_acknowledgeable_receipt_body() {
    let mut app = host();
    let old_id = uuid::Uuid::new_v4().to_string();
    let newer_id = uuid::Uuid::new_v4().to_string();
    let half = MAX_RECEIPT_BYTES / 2;
    app.receipts.insert(
        old_id.clone(),
        Receipt {
            bytes: half,
            generation: 0,
            state: OperationState::Completed { result: json!({}) },
            changed: Instant::now() - Duration::from_secs(10),
        },
    );
    app.receipts.insert(
        newer_id.clone(),
        Receipt {
            bytes: half,
            generation: 0,
            state: OperationState::Completed { result: json!({}) },
            changed: Instant::now() - Duration::from_secs(2),
        },
    );
    let fresh = uuid::Uuid::new_v4().to_string();
    assert!(app.ensure_operation_slot(&fresh).is_ok());
    assert!(!app.receipts.contains_key(&old_id));
    assert!(app.tombstones.contains_key(&old_id));
    assert!(app.receipts.contains_key(&newer_id));
}

