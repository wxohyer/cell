//! Pure Host outcome consumers: no Provider, backend, Session, writer or GUI.
//! Actual Core Created(SessionHandle) and end-to-end transport remain QA gates.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectLifecycleOutcome, ProjectLifecycleRequest, ProjectLifecycleResult};
use serde_json::json;

fn record(seed: u128) -> cell_project::ProjectStoreRecord {
    let id = SequenceIdGenerator::new(seed).generate();
    cell_project::ProjectStoreRecord {
        project_id: id,
        name: "Original target".into(),
        locator: ProjectLocator::BrowserProject(id),
    }
}
fn original() -> (crate::automation::ProjectIntent, ProjectLifecycleRequest) {
    (
        crate::automation::ProjectIntent::CreateWithProfile {
            name: "Original target".into(),
            profile: crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE.into(),
            locator: None,
            expected_session_generation: 11,
        },
        ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "Original target".into(),
                locator: None,
            },
            crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE.into(),
        ),
    )
}
fn error() -> cell_project::ProjectStoreError {
    cell_project::ProjectStoreError::provider_with_code(
        cell_project::ProjectStoreErrorCode::StorageUnavailable,
        "create publication receipt",
        "original provider failure",
    )
}
fn completion(
    intent: crate::automation::ProjectIntent,
    request: ProjectLifecycleRequest,
    core_receipt: LifecycleCoreReceipt,
) -> ProjectLifecycleCompletion {
    ProjectLifecycleCompletion {
        sequence: 7,
        project: Some(record(991_000_000).project_id), // Different active project.
        generation: 12,
        error: Some(ProjectControllerErrorCode::StaleSource),
        status: "late result: no old Session installed".into(),
        original_intent: Some(intent),
        original_request: Some(request),
        core_receipt: Some(core_receipt),
        host_outcome: None,
        returned_session_record: None,
        target_installed: None,
    }
}
#[test]
fn four_outcomes_keep_actual_cid_original_target_and_active_context_separate() {
    let target = record(992_000_000);
    let (intent, request) = original();
    let id = request.command_id;
    let cases = [
        // A pure Created metadata consumer, not a forged Core/Session acceptance.
        (
            "created",
            LifecycleCoreReceipt {
                command_id: id,
                outcome: LifecycleCoreOutcome::Created {
                    record: target.clone(),
                },
            },
        ),
        (
            "created_needs_open",
            LifecycleCoreReceipt::from_result(
                &ProjectLifecycleResult {
                    command_id: id,
                    outcome: ProjectLifecycleOutcome::CreatedNeedsOpen {
                        record: target.clone(),
                        error: error(),
                    },
                },
                None,
            ),
        ),
        (
            "unknown",
            LifecycleCoreReceipt::from_result(
                &ProjectLifecycleResult {
                    command_id: id,
                    outcome: ProjectLifecycleOutcome::Unknown(error()),
                },
                None,
            ),
        ),
        (
            "rejected",
            LifecycleCoreReceipt::from_result(
                &ProjectLifecycleResult {
                    command_id: id,
                    outcome: ProjectLifecycleOutcome::Rejected(error()),
                },
                None,
            ),
        ),
    ];
    for (status, receipt) in cases {
        let completed = completion(intent.clone(), request.clone(), receipt);
        let first = completed.core_result().unwrap();
        assert_eq!(first["status"], status);
        assert_eq!(first["command_id"], json!(id));
        assert_eq!(first["original_request"], json!(request));
        assert_eq!(first["original_intent"], json!(intent));
        assert_eq!(first["source_session_generation"], 11);
        assert_eq!(first["session_generation"], 12);
        assert_eq!(first["sequence"], 7);
        assert_eq!(first["retry_safe"], false);
        assert_eq!(first["identity_matches"], true);
        assert_eq!(first["project"], json!(completed.project));
        if status == "created" || status == "created_needs_open" {
            assert_eq!(first["record"], json!(target));
            assert_ne!(first["record"]["project_id"], first["project"]);
        } else {
            assert_eq!(first["error"]["code"], "storage_unavailable");
            assert_eq!(
                first["error"]["detail"]["operation"],
                "create publication receipt"
            );
        }
        // Repeated render/query has no execution callback and retains exact facts.
        assert_eq!(completed.core_result().unwrap(), first);
    }
}
#[test]
fn nested_provider_wrappers_remain_structured_without_guessing_message_text() {
    let target = record(993_000_000);
    let raw = cell_project::ProjectStoreError::OutcomeUnknown(Box::new(
        cell_project::ProjectStoreError::PublishedNeedsOpen {
            record: target.clone(),
            error: Box::new(error()),
        },
    ));
    let evidence = store_error_evidence(&raw);
    assert_eq!(evidence["detail"]["kind"], "outcome_unknown");
    assert_eq!(
        evidence["detail"]["error"]["detail"]["kind"],
        "published_needs_open"
    );
    assert_eq!(
        evidence["detail"]["error"]["detail"]["record"],
        json!(target)
    );
    assert_eq!(
        evidence["detail"]["error"]["detail"]["error"]["detail"]["message"],
        "original provider failure"
    );
}
#[test]
fn mismatched_returned_cid_is_unknown_but_preserves_both_original_facts() {
    let (intent, request) = original();
    let other = ProjectLifecycleRequest::create(ProjectCreateRequest {
        name: "different".into(),
        locator: None,
    })
    .command_id;
    let c = completion(
        intent,
        request.clone(),
        LifecycleCoreReceipt {
            command_id: other,
            outcome: LifecycleCoreOutcome::Created {
                record: record(994_000_000),
            },
        },
    );
    let value = c.core_result().unwrap();
    assert_eq!(value["status"], "unknown");
    assert_eq!(value["identity_matches"], false);
    assert_eq!(value["command_id"], json!(other));
    assert_eq!(
        value["original_request"]["command_id"],
        json!(request.command_id)
    );
    assert_eq!(value["core_outcome"]["status"], "created");
}
#[test]
fn late_original_completion_does_not_replace_a_new_flight_or_its_request() {
    let (intent, request) = original();
    let (new_intent, new_request) = original();
    let mut state = LifecycleControllerState {
        active: Some(99),
        original_intent: Some(new_intent),
        original_request: Some(new_request.clone()),
        ..Default::default()
    };
    let receipt = LifecycleCoreReceipt::from_result(
        &ProjectLifecycleResult {
            command_id: request.command_id,
            outcome: ProjectLifecycleOutcome::Unknown(error()),
        },
        None,
    );
    state.retain(completion(intent, request.clone(), receipt));
    assert_eq!(state.active, Some(99));
    assert_eq!(
        state.original_request.as_ref().unwrap().command_id,
        new_request.command_id
    );
    let original = state.completed.front().unwrap().core_result().unwrap();
    assert_eq!(original["sequence"], 7);
    assert_eq!(original["status"], "unknown");
    assert_eq!(original["original_request"], json!(request));
    assert_eq!(
        state.completed.front().unwrap().core_result().unwrap(),
        original
    );
}
#[test]
fn readonly_list_failure_preserves_known_records_and_the_success_label() {
    let known = vec![record(995_000_000)];
    let label = "创建项目 · Original target".to_string();
    let (records, warning) = project_list_projection(known.clone(), Err(error()), label.clone());
    assert_eq!(records, known);
    assert!(warning.starts_with(&label));
    assert!(warning.contains("项目列表尚未刷新"));
    let actual = vec![record(996_000_000), record(997_000_000)];
    let (records, success) = project_list_projection(known, Ok(actual.clone()), label.clone());
    assert_eq!(records, actual);
    assert_eq!(success, label);
}

#[test]
fn controller64_existing_late_fact_never_evicts_other_original_outcomes() {
    let mut state = LifecycleControllerState::default();
    for sequence in 1..=64 {
        assert!(state.admit(sequence));
        let (intent, request) = original();
        let receipt = LifecycleCoreReceipt::from_result(
            &ProjectLifecycleResult {
                command_id: request.command_id,
                outcome: ProjectLifecycleOutcome::Unknown(error()),
            },
            None,
        );
        let mut item = completion(intent, request, receipt);
        item.sequence = sequence;
        state.retain(item);
    }
    let before = state
        .completed
        .iter()
        .map(|c| c.core_result().unwrap())
        .collect::<Vec<_>>();
    let old = state.completed.back().unwrap();
    let mut late = completion(
        old.original_intent.clone().unwrap(),
        old.original_request.clone().unwrap(),
        LifecycleCoreReceipt {
            command_id: old.core_receipt.as_ref().unwrap().command_id,
            outcome: LifecycleCoreOutcome::Created {
                record: record(998_000_000),
            },
        },
    );
    late.sequence = 64;
    state.retain(late);
    assert_eq!(state.completed.len(), 64);
    for (index, item) in state.completed.iter().enumerate().take(63) {
        assert_eq!(item.core_result().unwrap(), before[index]);
    }
    assert_eq!(
        state.completed.back().unwrap().core_result().unwrap()["status"],
        "created"
    );
    assert!(!state.admit(65));
    assert!(!state.admit(1));
    // Consumption hands the original metadata to UI; it does not release the
    // lifetime admission for another dispatch or retire other uncertain facts.
    state.completed.pop_front();
    assert!(!state.admit(65));
    assert_eq!(state.admitted.len(), 64);
}

#[test]
fn actual_guard_error_projection_is_a_queued_host_fact_and_internal_is_not_rejected() {
    let (intent, request) = original();
    let failure = ProjectTaskFailure::Session(ProjectSessionPortError::new(
        ProjectSessionErrorCode::InvalidRequest,
        "project lifecycle",
        "unsaved original author state",
    ));
    let outcome = guard_failure_outcome(&failure).unwrap();
    let c = ProjectLifecycleCompletion {
        sequence: 7,
        project: None,
        generation: 11,
        error: Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::InvalidRequest,
        )),
        status: "original queued guard returned Err".into(),
        original_intent: Some(intent),
        original_request: Some(request.clone()),
        core_receipt: None,
        host_outcome: Some(outcome),
        returned_session_record: None,
        target_installed: None,
    };
    let value = c.host_result().unwrap();
    assert_eq!(value["status"], "host_rejected");
    assert_eq!(value["command_id"], json!(request.command_id));
    assert_eq!(value["source_session_generation"], 11);
    assert_eq!(value["host_outcome"]["error"]["code"], "invalid_request");
    assert_eq!(
        value["host_outcome"]["error"]["operation"],
        "project lifecycle"
    );
    assert_eq!(value["host_outcome"]["core_create_dispatched"], false);
    assert!(c.core_result().is_none());
    assert_eq!(c.host_result().unwrap(), value);
    assert!(
        guard_failure_outcome(&ProjectTaskFailure::Internal(
            "unobserved internal failure".into()
        ))
        .is_none()
    );
}
#[test]
fn returned_session_activation_failure_records_target_and_installation_without_claiming_unexecuted_open()
 {
    let target = record(999_000_000);
    for installed in [false, true] {
        let intent = crate::automation::ProjectIntent::Open {
            locator: target.locator.clone(),
            access: cell_project::ProjectAccessMode::Writable,
            expected_session_generation: 11,
        };
        let c = ProjectLifecycleCompletion {
            sequence: 8,
            project: if installed {
                Some(target.project_id)
            } else {
                None
            },
            generation: 12,
            error: Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::Unsupported,
            )),
            status: "provider returned Session; activation failed".into(),
            original_intent: Some(intent),
            original_request: None,
            core_receipt: None,
            host_outcome: Some(HostLifecycleOutcome::ActivationFailed {
                error: json!({"kind":"session","code":"unsupported"}),
            }),
            returned_session_record: Some(target.clone()),
            target_installed: Some(installed),
        };
        let value = c.host_result().unwrap();
        assert_eq!(value["status"], "activation_failed");
        assert_eq!(value["host_outcome"]["provider_open_dispatched"], true);
        assert_eq!(value["host_outcome"]["provider_session_returned"], true);
        assert_eq!(value["host_outcome"]["core_create_dispatched"], false);
        assert_eq!(value["returned_session_record"], json!(target));
        assert_eq!(value["target_installed"], installed);
        assert!(value["command_id"].is_null());
        assert!(c.core_result().is_none());
    }
}

#[test]
fn opaque_creation_recovery_metadata_keeps_internal_publication_and_outer_lifecycle_ids_distinct() {
    // Consumer-only opaque JSON fixture, NOT a constructed/validated Core
    // ProjectCreationRecoveryContext or a generated publication/recovery plan.
    // Core's private construction/no-Deserialize boundary remains untouched.
    let target = record(1_001_000_000);
    let internal: cell_project::ProjectCommandId =
        SequenceIdGenerator::new(1_002_000_000).generate();
    for (status, stage, rename, retained, database) in [
        (
            "unknown",
            "workspace_parent_sync",
            true,
            ProjectLocator::DesktopPath("/Volumes/App/codex/task/original-staging.cell".into()),
            None,
        ),
        (
            "created_needs_open",
            "browser_index",
            false,
            target.locator.clone(),
            Some("task-owned-opaque-browser-db"),
        ),
    ] {
        let (intent, request) = original();
        let mut target = target.clone();
        if database.is_none() {
            target.locator =
                ProjectLocator::DesktopPath("/Volumes/App/codex/task/original-final.cell".into());
        }
        assert_ne!(internal, request.command_id);
        let context = json!({
            "publication":{"project":target.project_id,"publication":internal,
                "plan":db::BlobId::for_bytes(b"opaque plan"),"source_head":null,
                "intent_head":db::BlobId::for_bytes(b"opaque intent"),
                "final_head":db::BlobId::for_bytes(b"opaque final"),"storage_generation":9},
            "stage":stage,"rename_confirmed":rename,"target":target,
            "retained_locator":retained,"browser_database":database,"index_registered":false,
        });
        let error = json!({"code":"storage_unavailable","message":"opaque consumer wrapper",
            "detail":{"kind":"creation_recovery","context":context,"error":{
                "code":"storage_unavailable","detail":{"kind":"provider","operation":"original publication"}}}});
        let receipt = LifecycleCoreReceipt {
            command_id: request.command_id,
            outcome: if status == "unknown" {
                LifecycleCoreOutcome::Unknown {
                    error: error.clone(),
                }
            } else {
                LifecycleCoreOutcome::CreatedNeedsOpen {
                    record: target.clone(),
                    error: error.clone(),
                }
            },
        };
        let completed = completion(intent, request.clone(), receipt);
        let value = completed.core_result().unwrap();
        assert_eq!(value["status"], status);
        assert_eq!(value["command_id"], json!(request.command_id));
        assert_eq!(value["error"], error);
        assert_eq!(value["core_outcome"]["error"], error);
        assert_eq!(value["error"]["detail"]["context"], context);
        assert_eq!(
            value["error"]["detail"]["context"]["publication"]["publication"],
            json!(internal)
        );
        assert_ne!(
            value["command_id"],
            value["error"]["detail"]["context"]["publication"]["publication"]
        );
        // False means unconfirmed; the consumer neither claims absence nor
        // turns these coordinates into Applied/retry/grant authority.
        assert_eq!(
            value["error"]["detail"]["context"]["index_registered"],
            false
        );
        assert_eq!(value["retry_safe"], false);
        assert_eq!(completed.core_result().unwrap(), value);
    }
}
