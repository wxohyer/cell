//! A stricter policy over the original batch executor, not a durable task authority.
use crate::{
    args::{CliArgs, Command},
    backend::{ReadRequest, Transport},
    output::{self, CliOutcome},
};
use cell_editor_host::automation::{
    BridgeError, Request, RuntimeIntent,
    agent_protocol::{AgentCompletion, AgentDelivery, AgentIntent, AgentReply},
    protocol::AuthorContext,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::Read,
    time::{Duration, Instant},
};
fn invalid(s: impl Into<String>) -> BridgeError {
    BridgeError::new("invalid_request", s)
}
fn fields<'a>(
    v: &'a Value,
    names: &[&str],
) -> Result<&'a serde_json::Map<String, Value>, BridgeError> {
    let m = v
        .as_object()
        .ok_or_else(|| invalid("workflow input must be an object"))?;
    if m.keys().any(|k| !names.contains(&k.as_str())) {
        return Err(invalid("unknown workflow field"));
    }
    Ok(m)
}

pub(crate) struct Policy {
    context: AuthorContext,
    reviewed: BTreeSet<String>,
    deadline: Instant,
    intent: AgentIntent,
}
impl Policy {
    pub(crate) fn reset(&mut self, request: &Value) {
        let r = if request["method"] == "checked" {
            &request["request"]
        } else {
            request
        };
        self.intent = match r["method"].as_str() {
            Some("apply") => AgentIntent::Edit,
            Some("save_all") => AgentIntent::Save,
            Some("runtime") => {
                if r["intent"]["intent"] == "observe" {
                    AgentIntent::Observe
                } else {
                    AgentIntent::Control
                }
            }
            _ => AgentIntent::Read,
        };
    }
    pub(crate) fn before(&self, r: &Request) -> Result<(), BridgeError> {
        if Instant::now() >= self.deadline {
            return Err(BridgeError::new(
                "budget_exceeded",
                "workflow scheduling deadline reached; this step was not dispatched",
            ));
        }
        let inner = if let Request::Checked {
            expected_context,
            request,
        } = r
        {
            if expected_context != &self.context {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "workflow expected context differs from the exact proven previous after-state",
                ));
            }
            request.as_ref()
        } else {
            r
        };
        match inner {
            Request::Apply { prepared }
                if matches!(r, Request::Checked { .. }) && self.reviewed.contains(prepared) =>
            {
                Ok(())
            }
            Request::SaveAll { .. } if matches!(r, Request::Checked { .. }) => Ok(()),
            Request::Runtime {
                intent: RuntimeIntent::Start { .. } | RuntimeIntent::TestUi { .. },
            } if matches!(r, Request::Checked { .. }) => Ok(()),
            Request::Runtime {
                intent:
                    RuntimeIntent::Observe { run: Some(_) }
                    | RuntimeIntent::Pause { .. }
                    | RuntimeIntent::Resume { .. }
                    | RuntimeIntent::Stop { .. },
            } => Ok(()),
            Request::AgentQuery { .. }
            | Request::Query { .. }
            | Request::SessionStatus
            | Request::State
            | Request::AgentCapabilities
            | Request::Operation { .. } => Ok(()),
            _ => Err(BridgeError::unsupported(
                "workflow composes explicit reviewed apply, project save, checked author start/test-ui, exact Run controls/observe and reads only; no implicit prepare/apply, ACK, Undo, lifecycle or imports",
            )),
        }
    }
    pub(crate) fn after(&mut self, r: &Request, out: &mut CliOutcome) {
        if out.exit_code != 0 {
            return;
        }
        let original = out.value.clone();
        let profile = AgentReply::from_original(original.clone(), 0, self.intent);
        let result = (|| -> Result<(), BridgeError> {
            if profile.completion != AgentCompletion::Succeeded
                || profile.delivery != AgentDelivery::Full
            {
                return Err(BridgeError::new(
                    "unknown",
                    "workflow needs the complete original result before continuing",
                ));
            }
            let payload = crate::agent::payload(&original);
            let inner = if let Request::Checked { request, .. } = r {
                request.as_ref()
            } else {
                r
            };
            if matches!(inner, Request::Apply { .. }) {
                self.context = cell_editor_host::automation::agent_authoring::continuation_context(
                    &self.context,
                    &original,
                )
                .ok_or_else(|| {
                    BridgeError::new(
                        "unknown",
                        "edit receipt cannot prove exact continuation; no later step sent",
                    )
                })?;
            } else if matches!(inner, Request::SaveAll { .. }) {
                let command_value = payload.get("command").unwrap_or(&payload);
                let save: cell_project::ProjectCommandResult =
                    serde_json::from_value(command_value.clone()).map_err(|_| {
                        BridgeError::new(
                            "unknown",
                            "save result is incomplete or is not the original typed receipt",
                        )
                    })?;
                let saved_through = payload
                    .get("saved_through")
                    .map(|value| {
                        serde_json::from_value::<cell_project::ProjectEditCursor>(value.clone())
                    })
                    .transpose()
                    .map_err(|_| {
                        BridgeError::new(
                            "unknown",
                            "save result is incomplete or is not the original typed receipt",
                        )
                    })?;
                if !matches!(
                    save.status,
                    cell_project::ProjectCommandStatus::Applied
                        | cell_project::ProjectCommandStatus::Validated
                ) || saved_through != self.context.author_cursor
                    || !save.diagnostics.is_empty()
                {
                    return Err(BridgeError::new(
                        "unknown",
                        "save did not prove the exact author prefix",
                    ));
                }
                let old = self.context.published_revision.value();
                let new = save.revision.value();
                if save.diff.from_revision != self.context.published_revision
                    || save.diff.to_revision != save.revision
                    || (save.status == cell_project::ProjectCommandStatus::Applied
                        && old.checked_add(1) != Some(new))
                    || (save.status == cell_project::ProjectCommandStatus::Validated
                        && (old != new || !save.diff.changes.is_empty()))
                {
                    return Err(BridgeError::new(
                        "revision_conflict",
                        "save does not prove the exact original publication/no-op edge",
                    ));
                }
                self.context.published_revision = save.revision;
            } else if matches!(
                inner,
                Request::AgentQuery { .. } | Request::Query { .. } | Request::SessionStatus
            ) {
                let context: AuthorContext =
                    serde_json::from_value(payload.get("context").cloned().ok_or_else(|| {
                        BridgeError::new("unknown", "read lacks official source context")
                    })?)
                    .map_err(|_| BridgeError::new("unknown", "read source context is malformed"))?;
                if context != self.context {
                    return Err(BridgeError::new(
                        "revision_conflict",
                        "intervening author/publication change cannot be silently included in workflow",
                    ));
                }
            }
            if matches!(inner, Request::Runtime { .. })
                && (payload["host_diagnostic_present"] == true
                    || payload
                        .get("diagnostics")
                        .and_then(Value::as_array)
                        .is_some_and(|x| !x.is_empty())
                    || payload["state"] == "faulted"
                    || payload["run"]["state"] == "faulted"
                    || payload.get("fault").is_some_and(|v| !v.is_null()))
            {
                return Err(BridgeError::new(
                    "runtime_diagnostics",
                    "original Run reports diagnostics/fault; workflow cannot claim task success",
                ));
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                if let Some(m) = out.value.as_object_mut() {
                    m.insert("continuation_context".into(), json!(self.context));
                }
            }
            Err(mut error) => {
                error.operation = original
                    .get("operation")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                out.exit_code = output::error_exit_code(&error);
                if let Some(m) = out.value.as_object_mut() {
                    m.insert("workflow_error".into(), json!(error));
                } else {
                    out.value = json!({"original":original,"workflow_error":error});
                }
            }
        }
    }
    pub(crate) fn decorate(&self, entry: &mut Value) {
        let value = entry["value"].clone();
        let original_exit = output::classify(&value);
        let mut profile =
            serde_json::to_value(AgentReply::from_original(value, original_exit, self.intent))
                .expect("serializable reply");
        profile.as_object_mut().unwrap().remove("result");
        entry["agent"] = profile;
        entry["admission"] = json!(if entry["dispatched"] == true {
            "original_transport_called; acceptance is determined only by original receipt"
        } else {
            "not_dispatched"
        });
    }
}

fn spec(raw: Value) -> Result<(Value, Policy, usize, Value), BridgeError> {
    let m = fields(
        &raw,
        &["expected_context", "reviewed_prepared", "batch", "budget"],
    )?;
    let context: AuthorContext = serde_json::from_value(
        m.get("expected_context")
            .cloned()
            .ok_or_else(|| invalid("workflow requires original expected_context"))?,
    )
    .map_err(|e| invalid(e.to_string()))?;
    if context.author_cursor.is_none() {
        return Err(BridgeError::unsupported(
            "workflow exact continuation requires an original author cursor",
        ));
    }
    let reviewed=m.get("reviewed_prepared").and_then(Value::as_array).ok_or_else(||invalid("reviewed_prepared must be an explicit array of externally reviewed original handles"))?;
    if reviewed.len() > 32 {
        return Err(invalid("at most 32 reviewed handles"));
    }
    let mut handles = BTreeSet::new();
    for h in reviewed {
        let h = h
            .as_str()
            .ok_or_else(|| invalid("prepared must be a string"))?;
        crate::validate_handle(h)?;
        if !handles.insert(h.into()) {
            return Err(invalid("duplicate reviewed handle"));
        }
    }
    let budget = m.get("budget").cloned().unwrap_or_else(|| json!({}));
    let b = fields(&budget, &["max_result_bytes", "max_duration_ms"])?;
    let number = |key: &str, default: u64| -> Result<u64, BridgeError> {
        match b.get(key) {
            Some(v) => v
                .as_u64()
                .ok_or_else(|| invalid("budget values must be nonnegative integers")),
            None => Ok(default),
        }
    };
    let limit = number(
        "max_result_bytes",
        crate::batch::MAX_BATCH_RESULT_BYTES as u64,
    )?;
    let ms = number("max_duration_ms", 120000)?;
    if !(1..=300000).contains(&ms)
        || limit > crate::batch::MAX_BATCH_RESULT_BYTES as u64
        || limit < 17 * 1024 * 1024
    {
        return Err(invalid(
            "workflow budget requires duration 1..300000ms and result 17..64MiB",
        ));
    }
    let batch = m
        .get("batch")
        .cloned()
        .ok_or_else(|| invalid("workflow requires original batch v1"))?;
    let explanation = crate::batch::inspect(batch.clone())?;
    // Examine the same strict parser's templates before any Host selection.
    for step in explanation["steps"].as_array().expect("batch inspection") {
        let request = &step["request"];
        let inner = if request["method"] == "checked" {
            &request["request"]
        } else {
            request
        };
        let method = inner["method"].as_str().unwrap_or("");
        if !matches!(
            method,
            "apply"
                | "save_all"
                | "runtime"
                | "agent_query"
                | "query"
                | "session_status"
                | "state"
                | "agent_capabilities"
                | "operation"
        ) {
            return Err(BridgeError::unsupported(
                "workflow step is outside the explicit reviewed author/Run/read subset",
            ));
        }
        if method == "runtime"
            && !matches!(
                inner["intent"]["intent"].as_str(),
                Some("start" | "test_ui" | "observe" | "pause" | "resume" | "stop")
            )
        {
            return Err(BridgeError::unsupported(
                "workflow runtime intent is outside the declared subset",
            ));
        }
        if method == "apply"
            && !inner["prepared"]
                .as_str()
                .is_some_and(|h| handles.contains(h))
        {
            return Err(invalid(
                "apply must contain a literal externally reviewed prepared handle; cannot bind a new unreviewed plan",
            ));
        }
        if matches!(method, "apply" | "save_all")
            || method == "runtime"
                && matches!(
                    inner["intent"]["intent"].as_str(),
                    Some("start" | "test_ui")
                )
        {
            if request["method"] != "checked" {
                return Err(invalid(
                    "workflow author and start requests must explicitly use checked",
                ));
            }
        }
    }
    let policy = Policy {
        context,
        reviewed: handles,
        deadline: Instant::now() + Duration::from_millis(ms),
        intent: AgentIntent::Read,
    };
    Ok((batch, policy, limit as usize, explanation))
}

pub fn run(args: CliArgs, stdin: &mut dyn Read, transport: &mut impl Transport) -> CliOutcome {
    if args.project.is_some() {
        return CliOutcome::error(BridgeError::unsupported(
            "workflow does not open an independent writer",
        ));
    }
    let raw = match crate::read_input(&args.input, stdin) {
        Ok(v) => v,
        Err(e) => return CliOutcome::error(e),
    };
    if args.command == Command::AgentWorkflowRecover {
        return recover(args, raw, transport);
    }
    let (batch, mut policy, limit, explanation) = match spec(raw) {
        Ok(v) => v,
        Err(e) => return CliOutcome::error(e),
    };
    if matches!(
        args.command,
        Command::AgentWorkflowValidate | Command::AgentWorkflowExplain
    ) {
        if args.instance.is_some() || args.session.is_some() {
            return CliOutcome::error(invalid(
                "workflow validate/explain are offline and accept no Host selector",
            ));
        }
        return CliOutcome::value(
            json!({"validated":true,"explanation":explanation,"source":policy.context,"atomic":false,"future_domain_validation":false,"recovery":"external progress cannot prove never-dispatched steps; observe originals only"}),
        );
    }
    if args.no_wait {
        return CliOutcome::error(invalid(
            "workflow run requires completed original step results; omit --no-wait",
        ));
    }
    let mut out = crate::batch::run_workflow(args, transport, batch, limit, &mut policy);
    if let Some(m) = out.value.as_object_mut() {
        if let Some(mut batch) = m.remove("batch") {
            batch["atomic"] = json!(false);
            batch["continuation_context"] = json!(policy.context);
            batch["replay_safe"] = json!(false);
            batch["runtime_assertions_evaluated"] = json!(false);
            batch["recovery"] = json!(
                "retain original operations; external checkpoints cannot authorize continuation"
            );
            let not_dispatched: Vec<_> = explanation["steps"]
                .as_array()
                .expect("inspected steps")
                .iter()
                .enumerate()
                .filter(|(i, _)| batch["steps"][*i]["dispatched"] != true)
                .map(|(i, s)| json!({"index":i,"id":s["id"]}))
                .collect();
            batch["not_dispatched"] = json!(not_dispatched);
            m.insert("workflow".into(), batch);
        }
    }
    out
}
fn recover(args: CliArgs, raw: Value, transport: &mut impl Transport) -> CliOutcome {
    let parsed = (|| -> Result<Vec<String>, BridgeError> {
        let m = fields(&raw, &["operations"])?;
        let a = m
            .get("operations")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty() && a.len() <= 64)
            .ok_or_else(|| invalid("recover requires 1..64 original operation IDs"))?;
        let mut seen = BTreeSet::new();
        let mut result = vec![];
        for v in a {
            let op = v
                .as_str()
                .ok_or_else(|| invalid("operation must be a string"))?;
            crate::validate_operation(op)?;
            if !seen.insert(op) {
                return Err(invalid("duplicate operation"));
            }
            result.push(op.into())
        }
        Ok(result)
    })();
    let ops = match parsed {
        Ok(v) => v,
        Err(e) => return CliOutcome::error(e),
    };
    let instance = match crate::select_target(&args, transport) {
        Ok(v) => v,
        Err(e) => return CliOutcome::error(e),
    };
    let mut results = vec![];
    let mut used = 128 * 1024usize;
    let total = ops.len();
    for op in ops {
        if used.saturating_add(cell_editor_host::automation::protocol::MAX_RESULT_BYTES + 1024)
            > crate::batch::MAX_BATCH_RESULT_BYTES
        {
            break;
        }

        let request = ReadRequest::try_from(Request::Operation {
            operation: op.clone(),
        })
        .expect("original read");
        let out = match crate::execute_request(
            &args, &instance, request, false, true, transport, &mut false,
        ) {
            Ok(v) => CliOutcome::value(v),
            Err(e) => CliOutcome::error(e),
        };
        let record = json!({"operation":op,"exit_code":out.exit_code,"original":out.value});
        used = used.saturating_add(
            serde_json::to_vec(&record)
                .expect("bounded original result")
                .len(),
        );
        results.push(record);
    }
    CliOutcome {
        exit_code: 7,
        value: json!({"workflow":{"status":"reconciliation_required","not_observed":total-results.len(),"observations":results,"continuation_allowed":false,"replay_safe":false,"reason":"original receipts do not authenticate external step-to-operation mapping or prove the next step was never dispatched; explicit Session recovery/replanning required"}}),
    }
}

/// Offline frontend contract; the embedded batch remains its original versioned codec.
pub fn contract() -> Value {
    json!({"commands":["agent workflow validate","agent workflow explain","agent workflow run","agent workflow recover"],"run_input":{"expected_context":"original complete AuthorContext with author_cursor","reviewed_prepared":"explicit array of already reviewed original UUID handles","batch":"cell.automation_cli_batch v1; only bounded backward RFC6901 references","budget":{"max_result_bytes":"17..64 MiB; default64MiB","max_duration_ms":"1..300000; default120000; cooperative dispatch deadline, original in-flight request is not aborted"}},"step_continuation":"/continuation_context from complete original accepted edit/save; never latest","reply":"run/recover use the original compact CLI envelope with workflow aggregate and per-step original values plus Agent dimensions; no atomic effect claim","recover_input":{"operations":"1..64 original UUIDs; at most64MiB original observation results"},"recovery":"observe original IDs only, always reconciliation_required; external progress cannot prove never-dispatched steps or bind operation to intention","review":"prepare separately and inspect original full Diff before declaring reviewed_prepared","ack":"never automatic"})
}
