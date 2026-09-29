//! Minimal async lifecycle receipts; authority and completion belong to the existing Controller.
use super::*;
use crate::automation::{BridgeError, ProjectIntent};
use serde_json::{Value, json};
use std::collections::BTreeMap;
#[derive(Default)]
pub(super) struct AutomationLifecycleState {
    next_sequence: u64,
    pending: Option<(u64, u64, String)>,
    completed: BTreeMap<u64, Result<Value, BridgeError>>,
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
        if self.blueprint_run.is_running()
            || self.application_run_ui.preparing.is_some()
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
            || !matches!(
                self.scene_run.session.state(),
                crate::scene_execution::SceneExecutionState::Stopped
                    | crate::scene_execution::SceneExecutionState::Failed
            )
        {
            return Err(BridgeError::new(
                "run_active",
                "stop active application/scene execution before switching projects",
            ));
        }
        let sequence = self
            .automation_lifecycle
            .next_sequence
            .checked_add(1)
            .ok_or_else(|| BridgeError::new("budget_exceeded", "lifecycle sequence exhausted"))?;
        self.automation_lifecycle.next_sequence = sequence;
        let operation = intent.operation().to_owned();
        let origin = intent.generation();
        self.automation_lifecycle.pending = Some((sequence, origin, operation));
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
        Ok(json!({"project_pending":true,"sequence":sequence}))
    }
    pub(super) fn automation_project_poll(&mut self, sequence: u64) -> Result<Value, BridgeError> {
        if let Some(result) = self.automation_lifecycle.completed.get(&sequence) {
            return result.clone();
        }
        let Some((active, _, operation)) = self.automation_lifecycle.pending.clone() else {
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
        if let Some(completion) = self
            .project_controller
            .take_automation_lifecycle_completion(sequence)
        {
            debug_assert_eq!(completion.sequence, sequence);
            self.automation_lifecycle.pending = None;
            let result = if let Some(error) = completion.error {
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
                    json!({"sequence":sequence,"project":project,"session_generation":completion.generation,"status":if operation=="project.create" {"created"} else {"opened"}}),
                )
            };
            self.retain_lifecycle_terminal(sequence, result.clone());
            return result;
        }
        if !self
            .project_controller
            .tracks_automation_lifecycle(sequence)
        {
            self.automation_lifecycle.pending = None;
            let error = BridgeError::new(
                "unknown",
                "lifecycle completion was not observed; inspect original target, never retry Create",
            );
            self.retain_lifecycle_terminal(sequence, Err(error.clone()));
            return Err(error);
        }
        Ok(json!({"project_pending":true,"sequence":sequence}))
    }
    fn retain_lifecycle_terminal(&mut self, sequence: u64, result: Result<Value, BridgeError>) {
        if self.automation_lifecycle.completed.len() >= 64 {
            if let Some(old) = self.automation_lifecycle.completed.keys().next().copied() {
                self.automation_lifecycle.completed.remove(&old);
            }
        }
        self.automation_lifecycle.completed.insert(sequence, result);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "automation_lifecycle_tests.rs"]
mod tests;
