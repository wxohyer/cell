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
        let output_bytes = intent.output_bytes();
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
                | DebugIntent::Pins { .. }
                | DebugIntent::Watch { .. }
                | DebugIntent::Trace { .. }
                | DebugIntent::History { .. }
                | DebugIntent::HistoryFault { .. }
                | DebugIntent::HistoryTrace { .. }
                | DebugIntent::HistoryVariables { .. }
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
                let session = live.run.session();
                let calls = session.debug_call_chain(&kernel, 64).map_err(rejected)?;
                let wait = session.debug_wait(&kernel).map_err(rejected)?;
                let targets = session
                    .debug_targets(session.limits().tasks)
                    .map_err(rejected)?;
                let calls = calls
                    .into_iter()
                    .map(|call| {
                        let caller = targets.iter().find(|target| target.scope == call.caller);
                        let target = targets.iter().find(|target| target.scope == call.target);
                        debug_output::inspection::causal_call(
                            call.clone(),
                            caller.and_then(|target| target.code_source),
                            target.and_then(|target| target.code_source),
                            caller.and_then(|target| target.endpoint_source),
                            target.and_then(|target| target.endpoint_source),
                        )
                    })
                    .collect::<Vec<_>>();
                let wait_relation = wait.as_ref().and_then(|wait| {
                    let cell_runtime::DebugWaitKind::HostTask { ticket } = &wait.kind else {
                        return None;
                    };
                    let call = session
                        .observe_public_calls()
                        .into_iter()
                        .find(|call| call.caller == kernel.scope && call.ticket == *ticket)?;
                    let caller = targets.iter().find(|target| target.scope == call.caller);
                    let target = targets.iter().find(|target| target.scope == call.target);
                    Some(debug_output::inspection::causal_call(
                        call.clone(),
                        caller.and_then(|target| target.code_source),
                        target.and_then(|target| target.code_source),
                        caller.and_then(|target| target.endpoint_source),
                        target.and_then(|target| target.endpoint_source),
                    ))
                });
                let mut result = if kernel.core_pause_generation.is_some() {
                    let snapshot = session
                        .debug_frames(
                            &kernel,
                            ::blueprint::DebugSnapshotLimits {
                                frames,
                                values,
                                bytes,
                            },
                        )
                        .map_err(rejected)?;
                    debug_output::frames(snapshot, kernel)
                } else {
                    // A waiting invocation has a real lease and origin, but no
                    // inspectable paused frame. Never manufacture a VM frame.
                    json!({"lease":DebugLease::from(kernel.clone()),
                        "code_source":session.debug_code_source(kernel.scope.instance).map_err(rejected)?.map(debug_output::definition),
                        "frames":[],"frames_available":false,"steps_used":null,"charged_bytes":null,
                        "truncated":false,"author_history_changed":false})
                };
                result["calls"] = json!(calls);
                result["calls_truncated"] = json!(false);
                result["wait"] = debug_output::inspection::wait(wait);
                if let Some(relation) = wait_relation {
                    result["wait"]["public_relation"] = relation;
                }
                Ok(result)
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
            DebugIntent::Pins {
                instance,
                limit,
                bytes,
            } => {
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let sites = live
                    .run
                    .session()
                    .debug_pin_sites(instance.into())
                    .map_err(rejected)?;
                if sites.len() > limit {
                    return Err(BridgeError::new(
                        "budget_exceeded",
                        "full pin catalog requires a larger explicit limit",
                    ));
                }
                let mut remaining = bytes;
                let mut pins = Vec::with_capacity(sites.len());
                for site in sites {
                    if site.runtime_node.len().saturating_add(site.pin.len()) > remaining {
                        return Err(BridgeError::new(
                            "budget_exceeded",
                            "full pin catalog exceeds encoded byte budget",
                        ));
                    }
                    let row = debug_output::inspection::pin_site(site);
                    let encoded = crate::automation::protocol::encode_bounded(&row, remaining)?;
                    remaining = remaining.saturating_sub(encoded.len());
                    pins.push(row);
                }
                Ok(json!({"instance":instance,"pins":pins,"author_history_changed":false}))
            }
            DebugIntent::Watch {
                lease,
                pin_source,
                limits,
            } => {
                let kernel: cell_runtime::DebugFrameLease = lease.clone().into();
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let pin = live
                    .run
                    .session()
                    .debug_watch(&kernel, &pin_source.into(), limits.into())
                    .map_err(rejected)?;
                Ok(
                    json!({"lease":lease,"pin":debug_output::inspection::pin(pin),"author_history_changed":false}),
                )
            }
            DebugIntent::Trace {
                lease,
                limit,
                bytes,
            } => {
                let kernel: cell_runtime::DebugTaskLease = lease.clone().into();
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let mut result = debug_output::inspection::trace(
                    live.run
                        .session()
                        .debug_trace(&kernel, limit, bytes)
                        .map_err(rejected)?,
                );
                result["lease"] = json!(lease);
                Ok(result)
            }
            DebugIntent::Capture {
                trace_events,
                trace_bytes,
                fault_limits,
                capture_faults,
                history_limits,
                ..
            } => {
                let mut shared = self.application_run_ui.shared.borrow_mut();
                let live = shared
                    .as_mut()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let session = live.run.session_mut();
                session
                    .set_debug_capture_policy(
                        ::blueprint::DebugCapturePolicy {
                            trace_events,
                            trace_bytes,
                            fault_limits: fault_limits.into(),
                            capture_faults,
                        },
                        history_limits.into(),
                    )
                    .map_err(rejected)?;
                Ok(
                    json!({"run":proof.run,"accepted":true,"policy":debug_output::inspection::capture_policy(session.debug_capture_policy()),"history_limits":history_limits,"lease":session.debug_selection().map(DebugLease::from),"author_history_changed":false}),
                )
            }
            DebugIntent::History { limit, .. } => {
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let entries = live.run.session().debug_history(limit).map_err(rejected)?;
                Ok(
                    json!({"run":proof.run,"count":entries.len(),"entries":entries.into_iter().map(debug_output::inspection::history).collect::<Vec<_>>(),"author_history_changed":false}),
                )
            }
            DebugIntent::HistoryFault { lease, limits } => {
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let mut result = debug_output::inspection::fault(
                    live.run
                        .session()
                        .debug_history_fault(&lease.into(), limits.into())
                        .map_err(rejected)?,
                );
                result["lease"] = json!(lease);
                result["variables_tool"] = json!("run.debug.history_variables");
                Ok(result)
            }
            DebugIntent::HistoryTrace {
                lease,
                limit,
                bytes,
            } => {
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let mut result = debug_output::inspection::trace(
                    live.run
                        .session()
                        .debug_history_trace(&lease.into(), limit, bytes)
                        .map_err(rejected)?,
                );
                result["lease"] = json!(lease);
                Ok(result)
            }
            DebugIntent::HistoryVariables {
                lease,
                offset,
                limit,
                bytes,
            } => {
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let page = live
                    .run
                    .session()
                    .debug_history_variables(&lease.into(), offset, limit, bytes)
                    .map_err(rejected)?;
                Ok(debug_output::inspection::captured_variables(
                    page.lease,
                    page.values,
                    page.next_offset,
                    page.bytes,
                    page.truncated,
                    page.total,
                ))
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
        result.and_then(|mut value| {
            value["private_debug_context"]=json!({"run":proof.run,"session_generation":proof.session_generation,"host_generation":proof.host_generation});
            crate::automation::protocol::encode_bounded(&value, output_bytes)?;
            Ok(value)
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
