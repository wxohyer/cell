//! Explicit private-debug capability into the same retained GUI/Kernel driver.
use super::debugger::DebugAccess;
use super::*;
use crate::automation::{BridgeError, DebugIntent, DebugLease, Reply, debug_output};
use serde_json::json;
fn rejected(_error: impl std::fmt::Display) -> BridgeError {
    BridgeError::new(
        "debug_rejected",
        "exact debugger operation rejected; query current targets and inspect editor diagnostics",
    )
}
impl CellEditor {
    pub(super) fn automation_debug_intent(
        &mut self,
        _operation: String,
        intent: DebugIntent,
    ) -> Reply {
        intent.validate()?;
        // Private reads deliberately require the independent explicit write capability too.
        if !self.project_controller.has_project_write_access()
            || !std::env::var("CELL_EDITOR_AUTOMATION_WRITE").is_ok_and(|value| value == "1")
        {
            return Err(BridgeError::new(
                "permission_denied",
                "explicit private-debug Host write grant is required",
            ));
        }
        let access = if matches!(
            intent,
            DebugIntent::AuthorizeReadback { .. }
                | DebugIntent::Targets { .. }
                | DebugIntent::Frames { .. }
                | DebugIntent::Variables { .. }
        ) {
            DebugAccess::Inspect
        } else {
            DebugAccess::Control
        };
        let proof = self.authorize_debug_access(access).map_err(rejected)?;
        if intent.run() != proof.run {
            return Err(BridgeError::new(
                "stale_run",
                "debug request targets a retired run",
            ));
        }
        if intent
            .lease()
            .is_some_and(|lease| lease.host_generation != proof.host_generation)
        {
            return Err(BridgeError::new(
                "invalid_handle",
                "debug Host generation has changed",
            ));
        }
        let result = (|| match intent {
            DebugIntent::AuthorizeReadback {
                host_generation, ..
            } => {
                if host_generation.is_some_and(|generation| generation != proof.host_generation) {
                    return Err(BridgeError::new(
                        "invalid_handle",
                        "private receipt Host generation has retired",
                    ));
                }
                Ok(json!({"authorized":true}))
            }
            DebugIntent::Targets { limit, .. } => {
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let session = live.run.session();
                Ok(
                    json!({"run":proof.run,"tasks":session.debug_targets(limit).map_err(rejected)?.into_iter().map(debug_output::target).collect::<Vec<_>>(),"lease":session.debug_selection().map(DebugLease::from),"state":format!("{:?}",session.observe().state).to_lowercase(),"author_history_changed":false}),
                )
            }
            DebugIntent::Pause { task } => {
                let lease = self
                    .debug_pause_task(proof, task.into())
                    .map_err(rejected)?;
                Ok(
                    json!({"lease":DebugLease::from(lease),"pause_requested":true,"author_history_changed":false}),
                )
            }
            DebugIntent::Frames {
                lease,
                frames,
                values,
                bytes,
            } => {
                let kernel: cell_runtime::DebugTaskLease = lease.into();
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let snapshot = live
                    .run
                    .session()
                    .debug_frames(
                        &kernel,
                        ::blueprint::DebugSnapshotLimits {
                            frames,
                            values,
                            bytes,
                        },
                    )
                    .map_err(rejected)?;
                Ok(debug_output::frames(snapshot, kernel))
            }
            DebugIntent::Variables {
                lease,
                offset,
                limit,
                bytes,
            } => {
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                Ok(debug_output::variables(
                    live.run
                        .session()
                        .debug_variables(&lease.into(), offset, limit, bytes)
                        .map_err(rejected)?,
                ))
            }
            DebugIntent::Breakpoints {
                instance,
                sources,
                stop_on_entry,
            } => {
                let lease = self
                    .debug_set_policy_with_proof(
                        proof,
                        instance.into(),
                        ::blueprint::DebugPolicy {
                            breakpoints: sources.into_iter().map(Into::into).collect(),
                            stop_on_entry,
                            ..Default::default()
                        },
                    )
                    .map_err(rejected)?;
                Ok(
                    json!({"instance":instance,"lease":lease.map(DebugLease::from),"policy_updated":true,"author_history_changed":false}),
                )
            }
            DebugIntent::Continue { lease } => {
                self.automation_debug_control(proof, lease, ::blueprint::DebugCommand::Continue)
            }
            DebugIntent::StepInto { lease } => {
                self.automation_debug_control(proof, lease, ::blueprint::DebugCommand::StepInto)
            }
            DebugIntent::StepOver { lease } => {
                self.automation_debug_control(proof, lease, ::blueprint::DebugCommand::StepOver)
            }
            DebugIntent::StepOut { lease } => {
                self.automation_debug_control(proof, lease, ::blueprint::DebugCommand::StepOut)
            }
            DebugIntent::Cancel { lease } => {
                self.automation_debug_control(proof, lease, ::blueprint::DebugCommand::Cancel)
            }
        })();
        result.map(|mut value| {
            value["private_debug_context"]=json!({"run":proof.run,"session_generation":proof.session_generation,"host_generation":proof.host_generation});
            value
        })
    }
    fn automation_debug_control(
        &mut self,
        proof: super::debugger::DebugHostProof,
        lease: DebugLease,
        command: ::blueprint::DebugCommand,
    ) -> Reply {
        let lease = self
            .debug_control_with_lease(proof, &lease.into(), command)
            .map_err(rejected)?;
        Ok(
            json!({"lease":lease.map(DebugLease::from),"control_accepted":true,"progress":"CPU yielding and pending installs continue through the shared debugger driver; requery targets for a stable pause or waiting lease","author_history_changed":false}),
        )
    }
}
