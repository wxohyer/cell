//! Pure bounded receipt consumers; no Provider, Session, writer, backend or GUI.
use super::*;
use cell_project::{ProjectCreateRequest, ProjectLifecycleRequest};
fn original(name: &str) -> ProjectLifecycleRequest {
    ProjectLifecycleRequest::create(ProjectCreateRequest {
        name: name.into(),
        locator: None,
    })
}
fn facts(sequence: u64, request: &ProjectLifecycleRequest, status: &str) -> Value {
    json!({"sequence":sequence,"source_session_generation":34,"session_generation":35,
        "command_id":request.command_id,"original_request":request,"identity_matches":true,
        "status":status,"retry_safe":false,
        "error":{"code":"original_uncertain","message":"retain original publication evidence"}})
}
fn full_unknowns() -> (AutomationLifecycleState, Vec<ProjectLifecycleRequest>) {
    let mut state = AutomationLifecycleState::default();
    let mut requests = Vec::new();
    for sequence in 1..=64 {
        assert_eq!(state.reserve_sequence().unwrap(), sequence);
        let request = original(&format!("Original {sequence}"));
        state
            .retain_terminal(sequence, Ok(facts(sequence, &request, "unknown")))
            .unwrap();
        requests.push(request);
    }
    (state, requests)
}
#[test]
fn full64_existing_unknown_upgrade_never_evicts_another_original_receipt() {
    let (mut state, requests) = full_unknowns();
    let before = state.completed.clone();
    let late = facts(64, &requests[63], "created");
    assert_eq!(state.retain_terminal(64, Ok(late.clone())).unwrap(), late);
    assert_eq!(state.completed.len(), 64);
    assert_eq!(state.reserved.len(), 64);
    for sequence in 1..64 {
        assert_eq!(state.completed[&sequence], before[&sequence]);
    }
    assert_eq!(state.completed[&64], Ok(late));
    let another = facts(2, &requests[1], "created_needs_open");
    assert_eq!(
        state.retain_terminal(2, Ok(another.clone())).unwrap(),
        another
    );
    assert_eq!(state.completed.len(), 64);
    assert_eq!(state.completed[&1], before[&1]);
    let next = state.next_sequence;
    assert_eq!(
        state.reserve_sequence().unwrap_err().code,
        "budget_exceeded"
    );
    assert_eq!(state.next_sequence, next);
    assert_eq!(state.completed.len(), 64);
    assert_eq!(state.completed[&1], before[&1]);
}
#[test]
fn last_pending_reservation_is_not_retired_to_admit_a_65th_request() {
    let mut state = AutomationLifecycleState::default();
    for sequence in 1..64 {
        state.reserve_sequence().unwrap();
        state
            .retain_terminal(
                sequence,
                Ok(facts(sequence, &original("Unknown"), "unknown")),
            )
            .unwrap();
    }
    let sequence = state.reserve_sequence().unwrap();
    let original = json!({"original_request":original("Pending")});
    state.pending = Some((sequence, 34, "project.create".into(), Some(original)));
    let pending = state.pending.clone();
    assert_eq!(
        state.reserve_sequence().unwrap_err().code,
        "budget_exceeded"
    );
    assert_eq!(state.pending, pending);
    assert_eq!(state.reserved.len(), 64);
    assert_eq!(state.completed.len(), 63);
}
#[test]
fn repeated_cache_miss_or_other_context_lookup_cannot_erase_original_unknown_or_known_facts() {
    let (mut state, requests) = full_unknowns();
    let unknown = state.completed[&1].clone();
    let known = facts(2, &requests[1], "created");
    state.retain_terminal(2, Ok(known.clone())).unwrap();
    for _ in 0..8 {
        for code in ["unknown", "instance_changed", "lifecycle_failed"] {
            assert_eq!(
                state.retain_terminal(1, Err(BridgeError::new(code, "generic lookup only"))),
                unknown
            );
            assert_eq!(
                state.retain_terminal(2, Err(BridgeError::new(code, "different active context"))),
                Ok(known.clone())
            );
        }
        assert_eq!(
            state.retain_terminal(
                1,
                Ok(json!({"status":"unknown","error":"cache miss without original identity"}))
            ),
            unknown
        );
    }
    assert_eq!(state.completed.len(), 64);
    assert_eq!(state.completed[&1], unknown);
    assert_eq!(state.completed[&2], Ok(known));
}
#[test]
fn late_upgrade_requires_original_sequence_cid_and_source_generation() {
    let request = original("Original");
    let old = Ok(facts(7, &request, "unknown"));
    let created = facts(7, &request, "created");
    for wrong in [
        facts(8, &request, "created"),
        facts(7, &original("Other CID"), "created"),
        {
            let mut wrong = created.clone();
            wrong["source_session_generation"] = json!(99);
            wrong
        },
        {
            let mut wrong = created.clone();
            wrong["identity_matches"] = json!(false);
            wrong
        },
    ] {
        assert_eq!(retain_lifecycle_result(Some(&old), Ok(wrong)), old);
    }
    assert_eq!(
        retain_lifecycle_result(Some(&old), Ok(created.clone())),
        Ok(created.clone())
    );
    let settled = Ok(created);
    assert_eq!(
        retain_lifecycle_result(Some(&settled), Ok(facts(7, &request, "unknown"))),
        settled
    );
    assert_eq!(
        retain_lifecycle_result(Some(&settled), Ok(facts(7, &request, "rejected"))),
        settled
    );
}
#[test]
fn actual_core_unknown_adds_evidence_but_a_partial_lookup_cannot_remove_it() {
    let request = original("Original");
    let old = Ok(facts(7, &request, "unknown"));
    let mut observed = facts(7, &request, "unknown");
    observed["core_outcome"] =
        json!({"status":"unknown","error":{"detail":{"kind":"outcome_unknown"}}});
    let actual = retain_lifecycle_result(Some(&old), Ok(observed.clone()));
    assert_eq!(actual, Ok(observed));
    assert_eq!(retain_lifecycle_result(Some(&actual), old), actual);
}
#[test]
fn open_without_a_core_create_cid_uses_exact_sequence_and_source_identity() {
    let pending = Ok(json!({"project_pending":true,"sequence":5,
        "lifecycle":{"command_id":null,"original_intent":{"expected_session_generation":34}}}));
    let opened = json!({"status":"opened","sequence":5,"source_session_generation":34});
    assert_eq!(
        retain_lifecycle_result(Some(&pending), Ok(opened.clone())),
        Ok(opened)
    );
    assert_eq!(
        retain_lifecycle_result(
            Some(&pending),
            Ok(json!({"status":"opened","sequence":6,"source_session_generation":34}))
        ),
        pending
    );
}

fn exact_pending(
    sequence: u64,
    request: Option<&ProjectLifecycleRequest>,
    intent: ProjectIntent,
) -> Value {
    pending_lifecycle_submission(
        sequence,
        Some(json!({"command_id":request.map(|r|r.command_id),
        "original_request":request,"original_intent":intent})),
    )
}
fn queued_failure(
    sequence: u64,
    request: Option<&ProjectLifecycleRequest>,
    intent: ProjectIntent,
    outcome: crate::automation::lifecycle_protocol::HostLifecycleOutcome,
) -> Value {
    outcome.completion_value(
        sequence,
        Some(&intent),
        request,
        None,
        35,
        "original queued completion",
    )
}
#[test]
fn actual_pending_shape_advances_to_same_identity_guard_rejection_without_a_core_outcome() {
    use crate::automation::lifecycle_protocol::HostLifecycleOutcome;
    let request = original("Original");
    let intent = ProjectIntent::CreateWithProfile {
        name: "Original".into(),
        profile: crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE.into(),
        locator: None,
        expected_session_generation: 34,
    };
    let pending = Ok(exact_pending(7, Some(&request), intent.clone()));
    let terminal = queued_failure(
        7,
        Some(&request),
        intent,
        HostLifecycleOutcome::AuthorGuardRejected {
            error: json!({"kind":"session","code":"invalid_request","operation":"project lifecycle","message":"unsaved author state"}),
        },
    );
    assert_eq!(
        retain_lifecycle_result(Some(&pending), Ok(terminal.clone())),
        Ok(terminal.clone())
    );
    assert_eq!(terminal["status"], "host_rejected");
    assert_eq!(terminal["host_outcome"]["phase"], "author_state_guard");
    assert_eq!(terminal["host_outcome"]["core_create_dispatched"], false);
    assert_eq!(terminal["command_id"], json!(request.command_id));
    assert!(terminal.get("core_outcome").is_none());
    let retained = Ok(terminal);
    assert_eq!(
        retain_lifecycle_result(
            Some(&retained),
            Err(BridgeError::new("unknown", "generic query cache miss"))
        ),
        retained
    );
}
#[test]
fn actual_open_pending_shape_advances_to_provider_failure_with_no_invented_create_cid() {
    use crate::automation::lifecycle_protocol::HostLifecycleOutcome;
    let intent = ProjectIntent::Open {
        locator: cell_project::ProjectLocator::DesktopPath(
            "/Volumes/App/codex/task/Original.cell".into(),
        ),
        access: cell_project::ProjectAccessMode::Writable,
        expected_session_generation: 34,
    };
    let pending = Ok(exact_pending(8, None, intent.clone()));
    let failed = queued_failure(
        8,
        None,
        intent,
        HostLifecycleOutcome::ProviderOpenFailed {
            error: json!({"kind":"provider","code":"storage_unavailable","operation":"open original","message":"original open failed"}),
        },
    );
    assert_eq!(
        retain_lifecycle_result(Some(&pending), Ok(failed.clone())),
        Ok(failed.clone())
    );
    assert_eq!(failed["status"], "open_failed");
    assert_eq!(failed["host_outcome"]["provider_open_dispatched"], true);
    assert_eq!(failed["host_outcome"]["core_create_dispatched"], false);
    assert!(failed["command_id"].is_null());
    assert!(failed.get("core_outcome").is_none());
}
#[test]
fn queued_host_fact_requires_original_identity_and_admission_failure_is_not_retroactive() {
    use crate::automation::lifecycle_protocol::HostLifecycleOutcome;
    let request = original("Original");
    let intent = ProjectIntent::Create {
        name: "Original".into(),
        locator: cell_project::ProjectLocator::DesktopPath(
            "/Volumes/App/codex/task/Original.cell".into(),
        ),
        expected_session_generation: 34,
    };
    let pending = Ok(exact_pending(7, Some(&request), intent.clone()));
    let guard = || HostLifecycleOutcome::AuthorGuardRejected {
        error: json!({"code":"invalid_request"}),
    };
    for wrong in [
        queued_failure(8, Some(&request), intent.clone(), guard()),
        queued_failure(7, Some(&original("Other CID")), intent.clone(), guard()),
        queued_failure(
            7,
            Some(&request),
            intent.clone(),
            HostLifecycleOutcome::AdmissionRejected {
                error: BridgeError::new("budget_exceeded", "initial admission only"),
            },
        ),
    ] {
        assert_eq!(retain_lifecycle_result(Some(&pending), Ok(wrong)), pending);
    }
    assert_eq!(
        retain_lifecycle_result(
            Some(&pending),
            Err(BridgeError::new(
                "instance_changed",
                "observation failure only"
            ))
        ),
        pending
    );
    let mut malformed = queued_failure(7, Some(&request), intent, guard());
    malformed["host_outcome"]["core_create_dispatched"] = json!(true);
    assert_eq!(
        retain_lifecycle_result(Some(&pending), Ok(malformed)),
        pending
    );
}
#[test]
fn core_four_outcomes_still_settle_actual_first_pending_and_internal_stays_unknown() {
    let request = original("Original");
    let intent = ProjectIntent::Create {
        name: "Original".into(),
        locator: cell_project::ProjectLocator::DesktopPath(
            "/Volumes/App/codex/task/Original.cell".into(),
        ),
        expected_session_generation: 34,
    };
    let pending = Ok(exact_pending(7, Some(&request), intent.clone()));
    for status in ["created", "created_needs_open", "rejected", "unknown"] {
        let mut actual = facts(7, &request, status);
        actual["core_outcome"] = json!({"status":status});
        assert_eq!(
            retain_lifecycle_result(Some(&pending), Ok(actual.clone())),
            Ok(actual)
        );
    }
    let original = json!({"original_request":request,"original_intent":intent,"command_id":request.command_id});
    let unknown = missing_lifecycle_completion(7, 34, 35, Some(original));
    assert_eq!(
        retain_lifecycle_result(Some(&pending), Ok(unknown.clone())),
        Ok(unknown.clone())
    );
    assert_eq!(unknown["status"], "unknown");
    assert!(unknown.get("core_outcome").is_none());
}

#[test]
fn returned_open_session_activation_failure_or_internal_unknown_settles_pending_without_reopen() {
    use crate::automation::lifecycle_protocol::HostLifecycleOutcome;
    let intent = ProjectIntent::Open {
        locator: cell_project::ProjectLocator::DesktopPath(
            "/Volumes/App/codex/task/Original.cell".into(),
        ),
        access: cell_project::ProjectAccessMode::Writable,
        expected_session_generation: 34,
    };
    let pending = Ok(exact_pending(9, None, intent.clone()));
    for outcome in [
        HostLifecycleOutcome::ActivationFailed {
            error: json!({"code":"unsupported"}),
        },
        HostLifecycleOutcome::ActivationUnknown {
            error: json!({"kind":"internal"}),
        },
    ] {
        let failed = queued_failure(9, None, intent.clone(), outcome);
        let result = retain_lifecycle_result(Some(&pending), Ok(failed.clone()));
        assert_eq!(result, Ok(failed.clone()));
        assert_eq!(failed["host_outcome"]["phase"], "session_activation");
        assert_eq!(failed["host_outcome"]["provider_open_dispatched"], true);
        assert_eq!(failed["host_outcome"]["provider_session_returned"], true);
        assert_eq!(failed["host_outcome"]["core_create_dispatched"], false);
        assert!(failed.get("core_outcome").is_none());
        assert_eq!(
            retain_lifecycle_result(
                Some(&result),
                Err(BridgeError::new("instance_changed", "observer only"))
            ),
            result
        );
    }
}
#[test]
fn initial_admission_rejected_fact_is_terminal_without_claiming_an_accepted_core_request() {
    use crate::automation::lifecycle_protocol::HostLifecycleOutcome;
    for code in ["budget_exceeded", "instance_changed", "invalid_request"] {
        let fact = HostLifecycleOutcome::AdmissionRejected {
            error: BridgeError::new(code, "initial caller not admitted"),
        }
        .value();
        assert_eq!(fact["status"], "admission_rejected");
        assert_eq!(fact["host_outcome"]["phase"], "ui_admission");
        assert_eq!(fact["host_outcome"]["app_accepted"], false);
        assert_eq!(fact["host_outcome"]["host_task_dispatched"], false);
        assert_eq!(fact["host_outcome"]["core_create_dispatched"], false);
        assert!(fact.get("sequence").is_none());
        assert!(fact.get("command_id").is_none());
        assert!(fact.get("core_outcome").is_none());
        assert_eq!(retain_lifecycle_result(None, Ok(fact.clone())), Ok(fact));
    }
}
