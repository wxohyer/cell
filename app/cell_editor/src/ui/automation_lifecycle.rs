//! Minimal async lifecycle receipts; authority and completion belong to the existing Controller.
use super::*;
use crate::automation::{BridgeError, ProjectIntent};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Default)]
pub(super) struct AutomationLifecycleState {
    next_sequence: u64,
    // Lifetime reservations: no automatic retirement, including uncertain facts.
    reserved: BTreeSet<u64>,
    pending: Option<(u64, u64, String, Option<Value>)>,
    completed: BTreeMap<u64, Result<Value, BridgeError>>,
}
const LIFECYCLE_RECEIPT_LIMIT: usize = 64;
impl AutomationLifecycleState {
    fn reserve_sequence(&mut self) -> Result<u64, BridgeError> {
        if self.reserved.len().max(self.completed.len()) >= LIFECYCLE_RECEIPT_LIMIT {
            return Err(BridgeError::new(
                "budget_exceeded",
                "lifecycle receipts are full; retain original results; no new request dispatched",
            ));
        }
        let sequence = self
            .next_sequence
            .checked_add(1)
            .ok_or_else(|| BridgeError::new("budget_exceeded", "lifecycle sequence exhausted"))?;
        self.next_sequence = sequence;
        self.reserved.insert(sequence);
        Ok(sequence)
    }
    fn retain_terminal(
        &mut self,
        sequence: u64,
        incoming: Result<Value, BridgeError>,
    ) -> Result<Value, BridgeError> {
        if !self.completed.contains_key(&sequence)
            && (!self.reserved.contains(&sequence)
                || self.completed.len() >= LIFECYCLE_RECEIPT_LIMIT)
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "unreserved lifecycle result; existing original facts retained",
            ));
        }
        let retained = retain_lifecycle_result(self.completed.get(&sequence), incoming);
        self.completed.insert(sequence, retained.clone());
        retained
    }
}
fn lifecycle_identity(value: &Value) -> Option<(u64, Option<&Value>, Option<u64>)> {
    let sequence = value["sequence"].as_u64()?;
    let cid = [
        value.pointer("/original_request/command_id"),
        value.pointer("/lifecycle/original_request/command_id"),
        value.pointer("/lifecycle/command_id"),
        value.get("command_id"),
    ]
    .into_iter()
    .flatten()
    .find(|id| !id.is_null());
    let origin = value["source_session_generation"]
        .as_u64()
        .or_else(|| {
            value
                .pointer("/original_intent/expected_session_generation")
                .and_then(Value::as_u64)
        })
        .or_else(|| {
            value
                .pointer("/lifecycle/original_intent/expected_session_generation")
                .and_then(Value::as_u64)
        });
    Some((sequence, cid, origin))
}
/// Read-only refresh is monotonic and bound to the ORIGINAL sequence/CID/source.
/// Generic cache misses/context errors cannot erase uncertain or known evidence.
pub(super) fn retain_lifecycle_result(
    previous: Option<&Result<Value, BridgeError>>,
    incoming: Result<Value, BridgeError>,
) -> Result<Value, BridgeError> {
    let Some(previous) = previous else {
        return incoming;
    };
    let (Ok(old), Ok(new)) = (previous, &incoming) else {
        return previous.clone();
    };
    let same =
        lifecycle_identity(old).is_some_and(|identity| Some(identity) == lifecycle_identity(new));
    if !same || new["identity_matches"] == false {
        return previous.clone();
    }
    let old_pending = old["project_pending"] == true;
    let new_pending = new["project_pending"] == true;
    let new_settled = matches!(
        new["status"].as_str(),
        Some("created" | "opened" | "created_needs_open" | "rejected")
    );
    let host_terminal =
        crate::automation::lifecycle_protocol::HostLifecycleOutcome::is_queued_terminal(new);
    let host_upgrade = host_terminal && old.get("core_outcome").is_none();
    let host_unknown_enrichment = old["status"] == "unknown"
        && old.get("core_outcome").is_none()
        && old.get("host_outcome").is_none()
        && crate::automation::lifecycle_protocol::HostLifecycleOutcome::is_queued_unknown(new);
    let upgrade = (old_pending
        && !new_pending
        && (new_settled || host_upgrade || new["status"] == "unknown"))
        || (old["status"] == "unknown" && (new_settled || host_upgrade))
        || host_unknown_enrichment
        || (old["status"] == "unknown"
            && new["status"] == "unknown"
            && !old
                .get("core_outcome")
                .is_some_and(|core| core["status"] == "unknown")
            && new
                .get("core_outcome")
                .is_some_and(|core| core["status"] == "unknown"));
    if upgrade { incoming } else { previous.clone() }
}
fn pending_lifecycle_submission(sequence: u64, original: Option<Value>) -> Value {
    json!({"project_pending":true,"sequence":sequence,"lifecycle":original})
}
fn missing_lifecycle_completion(
    sequence: u64,
    origin: u64,
    current: u64,
    original: Option<Value>,
) -> Value {
    json!({"sequence":sequence,"status":"unknown","source_session_generation":origin,
        "session_generation":current,"lifecycle":original,"retry_safe":false,
        "error":{"code":"unknown","message":"lifecycle completion was not observed; inspect original target, never retry Create"}})
}
impl CellEditor {
    pub(super) fn automation_project_intent(
        &mut self,
        _operation: String,
        intent: ProjectIntent,
    ) -> Result<Value, BridgeError> {
        intent.validate()?;
        if intent.generation() != self.project_controller.application_session_generation() {
            return Err(BridgeError::new(
                "instance_changed",
                "project session generation has retired",
            ));
        }
        if self.automation_lifecycle.pending.is_some()
            || self.project_controller.has_pending_operation()
        {
            return Err(BridgeError::new(
                "busy",
                "project or lifecycle operation is pending",
            ));
        }
        if self.author_start_gate() != crate::application_run_control::AuthorStartGate::Ready {
            return Err(BridgeError::new(
                "draft_active",
                "finish or cancel the current author draft before switching projects",
            ));
        }
        if self.application_run_ui.preparing.is_some()
            || self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| {
                    !matches!(
                        live.run.observe().state,
                        cell_runtime::RunState::Stopped
                            | cell_runtime::RunState::Faulted
                            | cell_runtime::RunState::Completed
                    )
                })
        {
            return Err(BridgeError::new(
                "run_active",
                "stop active application execution before switching projects",
            ));
        }
        // Reserve BEFORE Controller constructs any Core request/CID or dispatch.
        let sequence = self.automation_lifecycle.reserve_sequence()?;
        let operation = intent.operation().to_owned();
        let origin = intent.generation();
        self.automation_lifecycle.pending = Some((sequence, origin, operation, None));
        let outcome = self
            .project_controller
            .begin_automation_lifecycle(sequence, intent);
        let immediate_error = outcome.error_code;
        let immediate_message = outcome.status.clone();
        self.apply_project_outcome(outcome);
        if immediate_error.is_some()
            && !self
                .project_controller
                .tracks_automation_lifecycle(sequence)
        {
            self.automation_lifecycle.pending = None;
            // No controller flight/request was admitted by these early gates.
            self.automation_lifecycle.reserved.remove(&sequence);
            return Err(BridgeError::new(
                if matches!(
                    immediate_error,
                    Some(
                        crate::project_controller::ProjectControllerErrorCode::Session(
                            cell_project::ProjectSessionErrorCode::Busy
                        )
                    )
                ) {
                    "busy"
                } else {
                    "storage_unavailable"
                },
                immediate_message,
            ));
        }
        let original = self.project_controller.lifecycle_request_evidence(sequence);
        if let Some((_, _, _, retained)) = self.automation_lifecycle.pending.as_mut() {
            *retained = original.clone();
        }
        Ok(pending_lifecycle_submission(sequence, original))
    }
    pub(super) fn automation_project_poll(&mut self, sequence: u64) -> Result<Value, BridgeError> {
        if let Some(completion) = self
            .project_controller
            .take_automation_lifecycle_completion(sequence)
        {
            debug_assert_eq!(completion.sequence, sequence);
            // A late completion may belong to an older original sequence.
            // Consume its metadata without clearing a newer active flight.
            if self
                .automation_lifecycle
                .pending
                .as_ref()
                .is_some_and(|pending| pending.0 == sequence)
            {
                self.automation_lifecycle.pending = None;
            }
            let operation = completion
                .original_intent
                .as_ref()
                .map(|intent| intent.operation())
                .unwrap_or("project.open");
            let result = if let Some(result) = completion
                .core_result()
                .or_else(|| completion.host_result())
            {
                Ok(result)
            } else if completion.error
                == Some(crate::project_controller::ProjectControllerErrorCode::Internal)
                && completion.original_intent.is_some()
            {
                let original = json!({"command_id":completion.original_request.as_ref().map(|r|r.command_id),
                    "original_request":completion.original_request,"original_intent":completion.original_intent});
                let mut unknown = missing_lifecycle_completion(
                    sequence,
                    completion.original_intent.as_ref().unwrap().generation(),
                    completion.generation,
                    Some(original),
                );
                unknown["error"] = json!({"code":"unknown","message":completion.status,"kind":"core_outcome_not_observed"});
                Ok(unknown)
            } else if let Some(error) = completion.error {
                Err(BridgeError::new(
                    if matches!(
                        error,
                        crate::project_controller::ProjectControllerErrorCode::Internal
                    ) {
                        "unknown"
                    } else {
                        "lifecycle_failed"
                    },
                    completion.status,
                ))
            } else {
                let project = completion.project.ok_or_else(|| {
                    BridgeError::new("unknown", "lifecycle finished without a bound project")
                })?;
                Ok(
                    json!({"sequence":sequence,"project":project,"session_generation":completion.generation,"status":if matches!(operation, "project.create" | "project.create_with_profile" | "project.recover_creation") {"created"} else {"opened"},"source_session_generation":completion.original_intent.as_ref().map(|intent|intent.generation()),"original_intent":completion.original_intent,"retry_safe":false}),
                )
            };
            return self.retain_lifecycle_terminal(sequence, result);
        }
        if let Some(result) = self.automation_lifecycle.completed.get(&sequence) {
            return result.clone();
        }
        let Some((active, origin, _operation, original)) =
            self.automation_lifecycle.pending.clone()
        else {
            return Err(BridgeError::new(
                "unknown",
                "lifecycle sequence is unknown; never retry Create",
            ));
        };
        if active != sequence {
            return Err(BridgeError::new(
                "instance_changed",
                "lifecycle sequence does not match the pending operation",
            ));
        }
        if !self
            .project_controller
            .tracks_automation_lifecycle(sequence)
        {
            self.automation_lifecycle.pending = None;
            let result = missing_lifecycle_completion(
                sequence,
                origin,
                self.project_controller.application_session_generation(),
                original,
            );
            return self.retain_lifecycle_terminal(sequence, Ok(result));
        }
        Ok(json!({"project_pending":true,"sequence":sequence}))
    }
    fn retain_lifecycle_terminal(
        &mut self,
        sequence: u64,
        result: Result<Value, BridgeError>,
    ) -> Result<Value, BridgeError> {
        self.automation_lifecycle.retain_terminal(sequence, result)
    }
}

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "automation_lifecycle_tests.rs"]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod missing_completion_tests {
    use super::*;
    #[test]
    fn lost_completion_keeps_original_cid_target_and_origin_without_claiming_a_new_context() {
        let request =
            cell_project::ProjectLifecycleRequest::create(cell_project::ProjectCreateRequest {
                name: "Original".into(),
                locator: None,
            });
        let original = json!({"command_id":request.command_id,"original_request":request});
        let first = missing_lifecycle_completion(5, 7, 9, Some(original.clone()));
        assert_eq!(first["status"], "unknown");
        assert_eq!(first["sequence"], 5);
        assert_eq!(first["source_session_generation"], 7);
        assert_eq!(first["session_generation"], 9);
        assert_eq!(first["lifecycle"], original);
        assert_eq!(first["retry_safe"], false);
        assert_eq!(missing_lifecycle_completion(5, 7, 9, Some(original)), first);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "lifecycle_retention_tests.rs"]
mod retention_tests;
