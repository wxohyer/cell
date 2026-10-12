use super::*;
use crate::{ProjectPreparedCommandOutcome, ProjectPreparedOutcomeUnknownReason};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test(async)]
async fn closed_real_broadcast_channel_keeps_applied_receipt_and_repeated_query_is_read_only() {
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Outcome notification {}", js_sys::Date::now()))
        .await
        .unwrap();
    let command = ProjectCommand::CreateFolder {
        parent: ProjectEntryRef::Project {
            id: session.manifest().project_id,
        },
        name: "Once despite failed notification".into(),
    };
    let before = session.history_state().unwrap();
    let plan = ProjectSessionCommandPort::prepare_command(
        session.as_ref(),
        command,
        "Prepared receipt".into(),
        session.revision().unwrap(),
    )
    .await
    .unwrap();
    let ticket = plan.outcome_ticket().unwrap();
    assert!(matches!(
        ProjectSessionQueryPort::prepared_command_outcome(session.as_ref(), &ticket)
            .await
            .unwrap(),
        ProjectPreparedCommandOutcome::Unknown { .. }
    ));
    session.generation.close_for_test();
    let result = ProjectSessionCommandPort::apply_prepared(session.as_ref(), plan)
        .await
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.message.contains("notification failed"))
    );
    let revision = result.revision;
    drop(result); // The confirmed worker need not have received the reply.
    let catalog = session.current_catalog().unwrap();
    let history = session.history_state().unwrap();
    assert_eq!(history.undo_len, before.undo_len + 1);
    for _ in 0..4 {
        assert_eq!(
            ProjectSessionQueryPort::prepared_command_outcome(session.as_ref(), &ticket)
                .await
                .unwrap(),
            ProjectPreparedCommandOutcome::Applied { revision }
        );
        assert_eq!(session.revision().unwrap(), revision);
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(session.current_catalog().unwrap(), catalog);
    }
    let other_registry = WebProjectSessionRegistry::open().await.unwrap();
    let other = other_registry
        .open_project(session.manifest().project_id, ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    assert_eq!(
        ProjectSessionQueryPort::prepared_command_outcome(other.as_ref(), &ticket)
            .await
            .unwrap(),
        ProjectPreparedCommandOutcome::Unknown {
            reason: ProjectPreparedOutcomeUnknownReason::ForeignSession
        }
    );
}

#[wasm_bindgen_test(async)]
async fn web_cancel_before_apply_has_no_outcome_or_history_change() {
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Outcome ownership {}", js_sys::Date::now()))
        .await
        .unwrap();
    let command = ProjectCommand::CreateFolder {
        parent: ProjectEntryRef::Project {
            id: session.manifest().project_id,
        },
        name: "Never applied".into(),
    };
    let plan = ProjectSessionCommandPort::prepare_command(
        session.as_ref(),
        command,
        "Cancel prepared".into(),
        session.revision().unwrap(),
    )
    .await
    .unwrap();
    let ticket = plan.outcome_ticket().unwrap();
    let revision = session.revision().unwrap();
    let history = session.history_state().unwrap();
    drop(plan);
    assert_eq!(
        ProjectSessionQueryPort::prepared_command_outcome(session.as_ref(), &ticket)
            .await
            .unwrap(),
        ProjectPreparedCommandOutcome::Unknown {
            reason: ProjectPreparedOutcomeUnknownReason::NotObservedOrExpired
        }
    );
    assert_eq!(session.revision().unwrap(), revision);
    assert_eq!(session.history_state().unwrap(), history);
}
