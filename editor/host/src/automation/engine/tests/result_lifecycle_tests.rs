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
        app.tombstones.insert(
            format!("retained-{index}"),
            Tombstone {
                generation: 0,
                acknowledged: true,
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

#[cfg(feature = "memory-authoring-test")]
#[test]
fn typed_expired_fact_wire_preserves_exact_fact_and_agent_effect() {
    use crate::automation::agent_protocol::{AgentDelivery, AgentEffect, AgentIntent, AgentReply};
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::*;
    let cursor = ProjectEditCursor {
        session: SystemIdGenerator.generate(),
        seq: 7,
    };
    let fact = ProjectSettledCommandFact {
        project: SystemIdGenerator.generate(),
        command_id: SystemIdGenerator.generate(),
        wal_sequence: 9,
        outcome: ProjectSettledCommandOutcome::AuthorAccepted,
        published_revision: ProjectRevision::new(3),
        from: ProjectEditCursor { seq: 6, ..cursor },
        to: cursor,
        history: ProjectHistoryState {
            can_undo: true,
            can_redo: false,
            undo_len: 1,
            redo_len: 0,
        },
    };
    let state = ProjectCommandResultState::Settled {
        fact: fact.clone(),
        details: ProjectCommandResultDetails::Expired,
    };
    let wire = crate::automation::protocol::command_result_wire(state.clone()).unwrap();
    assert_eq!(wire["command_result"], serde_json::to_value(state).unwrap());
    assert_eq!(
        wire["command"]["command_id"],
        serde_json::to_value(fact.command_id).unwrap()
    );
    assert_eq!(wire["wire_error"], "result_body_unavailable");
    assert_eq!(wire["retry_safe"], false);
    assert!(wire["command"].get("diff").is_none());
    let reply = AgentReply::from_original(wire, 1, AgentIntent::Observe);
    assert_eq!(reply.effect, AgentEffect::AcceptedInSession);
    assert_eq!(reply.delivery, AgentDelivery::BodyUnavailable);
    let unknown =
        crate::automation::protocol::command_result_wire(ProjectCommandResultState::Unknown)
            .unwrap();
    assert_eq!(unknown["command"]["status"], "unknown");
    assert_eq!(unknown["retry_safe"], false);
    assert_eq!(
        AgentReply::from_original(unknown, 7, AgentIntent::Observe).effect,
        AgentEffect::Unknown
    );
}
