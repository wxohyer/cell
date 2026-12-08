//! Bounded observation/checks over original exact Run reads, never another scheduler.
use crate::{
    args::{CliArgs, Command},
    backend::{ReadRequest, Transport},
    output::{self, CliOutcome},
};
use cell_editor_host::{
    automation::{BridgeError, Request},
    run_observation::{RunOutputRecord, RunOutputWindowSnapshot},
};
use serde_json::{Value, json};
use std::{
    io::Read,
    time::{Duration, Instant},
};
fn invalid(s: impl Into<String>) -> BridgeError {
    BridgeError::new("invalid_request", s)
}
fn fields<'a>(
    v: &'a Value,
    allowed: &[&str],
) -> Result<&'a serde_json::Map<String, Value>, BridgeError> {
    let m = v
        .as_object()
        .ok_or_else(|| invalid("observation input must be an object"))?;
    if m.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(invalid("unknown observation field"));
    }
    Ok(m)
}
fn number(v: &Value, k: &str, default: u64, min: u64, max: u64) -> Result<u64, BridgeError> {
    let n = match v.get(k) {
        None => default,
        Some(v) => v
            .as_u64()
            .ok_or_else(|| invalid("budget/cursor fields must be nonnegative integers"))?,
    };
    if n < min || n > max {
        return Err(invalid(format!("{k} exceeds its declared bounds")));
    }
    Ok(n)
}
struct Input {
    run: Value,
    cursor: Option<Value>,
    assertions: Vec<Value>,
    expected: Option<Value>,
    max_records: usize,
    max_bytes: usize,
    max_total: usize,
    max_reads: usize,
    duration: Duration,
    min_duration: Duration,
    interval: Duration,
}
fn parse(raw: Value, check: bool) -> Result<Input, BridgeError> {
    let m = fields(
        &raw,
        &["run", "cursor", "assertions", "expected_context", "budget"],
    )?;
    let run = m
        .get("run")
        .filter(|v| !v.is_null())
        .cloned()
        .ok_or_else(|| invalid("an exact original Run is required; null/latest is unavailable"))?;
    crate::decode_request_value(
        json!({"method":"runtime","intent":{"intent":"observe","run":run}}),
    )?;
    let cursor = m.get("cursor").filter(|v| !v.is_null()).cloned();
    if let Some(c) = &cursor {
        fields(
            c,
            &[
                "host_startup",
                "session_generation",
                "project",
                "fingerprint",
                "run",
                "epoch",
                "next_output",
                "next_diagnostic",
            ],
        )?;
        for k in ["host_startup", "epoch"] {
            if !c[k]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 128)
            {
                return Err(invalid("cursor lacks exact Host/epoch"));
            }
        }
        for k in ["session_generation", "next_output", "next_diagnostic"] {
            number(c, k, 0, 0, u64::MAX)?;
            if c.get(k).is_none() {
                return Err(invalid("cursor must be complete"));
            }
        }
        let _: db::ProjectId = serde_json::from_value(c["project"].clone())
            .map_err(|_| invalid("cursor requires original project identity"))?;
        let _: db::BlobId = serde_json::from_value(c["fingerprint"].clone())
            .map_err(|_| invalid("cursor requires original frozen fingerprint"))?;
        if c["run"] != run {
            return Err(BridgeError::new(
                "revision_conflict",
                "cursor belongs to another Run",
            ));
        }
    }
    let assertions = match m.get("assertions") {
        None => vec![],
        Some(v) => v
            .as_array()
            .filter(|a| a.len() <= 16)
            .cloned()
            .ok_or_else(|| invalid("assertions must be an array with at most16 entries"))?,
    };
    if check && assertions.is_empty() {
        return Err(invalid("run check requires explicit assertions"));
    }
    if !check && !assertions.is_empty() {
        return Err(invalid("use agent run check for assertions"));
    }
    for a in &assertions {
        validate_assertion(a, &run)?;
    }
    let owners: std::collections::BTreeSet<_> = assertions
        .iter()
        .filter(|a| a["kind"] == "public_value")
        .map(|a| a["owner"].to_string())
        .collect();
    if owners.len() > 4 {
        return Err(invalid(
            "public value checks support at most four original owners",
        ));
    }
    let expected = m.get("expected_context").cloned();
    if let Some(e) = &expected {
        let _: cell_editor_host::automation::protocol::AuthorContext =
            serde_json::from_value(e.clone()).map_err(|e| invalid(e.to_string()))?;
    }
    let budget = m.get("budget").cloned().unwrap_or_else(|| json!({}));
    fields(
        &budget,
        &[
            "max_records",
            "max_bytes",
            "max_total_bytes",
            "max_observations",
            "max_duration_ms",
            "min_duration_ms",
            "interval_ms",
        ],
    )?;
    let minimum = number(&budget, "min_duration_ms", 0, 0, 30000)?;
    if minimum > number(&budget, "max_duration_ms", 1000, 0, 30000)? {
        return Err(invalid(
            "minimum observation duration exceeds the maximum time budget",
        ));
    }
    Ok(Input {
        run,
        cursor,
        assertions,
        expected,
        max_records: number(&budget, "max_records", 64, 1, 256)? as usize,
        max_bytes: number(&budget, "max_bytes", 32768, 1024, 2 * 1024 * 1024)? as usize,
        max_total: number(
            &budget,
            "max_total_bytes",
            64 * 1024 * 1024,
            17 * 1024 * 1024,
            64 * 1024 * 1024,
        )? as usize,
        max_reads: if check {
            number(&budget, "max_observations", 8, 1, 32)? as usize
        } else {
            1
        },
        duration: Duration::from_millis(number(&budget, "max_duration_ms", 1000, 0, 30000)?),
        min_duration: Duration::from_millis(minimum),
        interval: Duration::from_millis(number(&budget, "interval_ms", 50, 1, 1000)?),
    })
}
fn validate_assertion(a: &Value, run: &Value) -> Result<(), BridgeError> {
    let kind = a["kind"]
        .as_str()
        .ok_or_else(|| invalid("assertion requires kind"))?;
    match kind {
        "state" => {
            fields(a, &["kind", "equals"])?;
            if !matches!(a["equals"].as_str(), Some("running" | "paused" | "stopped")) {
                return Err(invalid("unknown Run state"));
            }
        }
        "output_exact" => {
            fields(a, &["kind", "text", "channel", "minimum"])?;
            if !a["text"].as_str().is_some_and(|s| s.len() <= 65536) {
                return Err(invalid("exact output text exceeds64KiB"));
            }
            if a.get("channel").is_some()
                && !matches!(a["channel"].as_str(), Some("screen" | "console"))
            {
                return Err(invalid("output channel must be screen or console"));
            }
            number(a, "minimum", 1, 1, 8192)?;
        }
        "no_diagnostics" => {
            fields(a, &["kind"])?;
        }
        "diagnostic_kind" | "diagnostic_code" => {
            fields(a, &["kind", "equals", "minimum"])?;
            if !a["equals"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 256)
            {
                return Err(invalid("diagnostic matches require exact stable kind/code"));
            }
            number(a, "minimum", 1, 1, 4096)?;
        }
        "public_value" => {
            fields(a, &["kind", "owner", "target", "field", "equals"])?;
            let owner: cell_editor_host::automation::RuntimeOwnerRef =
                serde_json::from_value(a["owner"].clone()).map_err(|e| invalid(e.to_string()))?;
            let target: cell_editor_host::automation::RuntimeObjectRef =
                serde_json::from_value(a["target"].clone()).map_err(|e| invalid(e.to_string()))?;
            if target.owner != owner || json!(owner.run) != *run || target.generation == 0 {
                return Err(invalid(
                    "public target must retain the same complete owner/Run",
                ));
            }
            crate::decode_request_value(
                json!({"method":"runtime","intent":{"intent":"ui_observe","owner":owner}}),
            )?;
            if !matches!(a["field"].as_str(), Some("value" | "label")) {
                return Err(invalid("public field must be value or label"));
            }
            fields(&a["equals"], &["kind", "value"])?;
            let v = &a["equals"];
            if !matches!(v["kind"].as_str(), Some("text" | "boolean" | "number"))
                || match v["kind"].as_str() {
                    Some("text") => !v["value"].as_str().is_some_and(|s| s.len() <= 65536),
                    Some("boolean") => !v["value"].is_boolean(),
                    Some("number") => !v["value"].as_f64().is_some_and(f64::is_finite),
                    _ => true,
                }
            {
                return Err(invalid(
                    "public equals must be a bounded tagged text/boolean/finite number",
                ));
            }
        }
        _ => {
            return Err(BridgeError::unsupported(
                "unknown assertion kind; no expression/severity/private-value evaluation",
            ));
        }
    }
    Ok(())
}

fn project(
    input: &Input,
    instance: &cell_editor_host::automation::Instance,
    original: &Value,
    cursor: Option<&Value>,
) -> Result<Value, BridgeError> {
    let body = crate::agent::payload(original);
    let source = body
        .get("frozen_source")
        .ok_or_else(|| BridgeError::unsupported("Host lacks original frozen source projection"))?;
    let _: db::ProjectId = serde_json::from_value(source["project"].clone())
        .map_err(|_| BridgeError::new("unknown", "invalid frozen project"))?;
    let _: db::BlobId = serde_json::from_value(source["fingerprint"].clone())
        .map_err(|_| BridgeError::new("unknown", "invalid frozen fingerprint"))?;
    if !matches!(
        source["policy"].as_str(),
        Some("ConfirmedAuthor" | "SavedPublished")
    ) || !source["published_revision"].is_u64()
        || source.get("author_cursor").is_none()
    {
        return Err(BridgeError::new(
            "unknown",
            "frozen source lacks declared policy/revision/cursor",
        ));
    }
    let window: RunOutputWindowSnapshot =
        serde_json::from_value(body.get("output_window").cloned().ok_or_else(|| {
            BridgeError::unsupported("Host has no bounded original output window")
        })?)
        .map_err(|e| BridgeError::new("unknown", e.to_string()))?;
    window.validate().map_err(|e| {
        BridgeError::new(
            "unknown",
            format!("invalid Host output window: {}", e.message),
        )
    })?;
    if json!(window.run) != input.run || body["run"] != input.run {
        return Err(BridgeError::new(
            "revision_conflict",
            "Run response differs from requested original Run",
        ));
    }
    if !body["host_diagnostic_present"].is_boolean()
        || !body["source_stale"].is_boolean()
        || !body["faulted_instances"].is_u64()
        || !matches!(
            body["state"].as_str(),
            Some("preparing" | "running" | "paused" | "completed" | "stopped" | "faulted")
        )
    {
        return Err(BridgeError::new(
            "unknown",
            "Host lacks complete typed health/stale evidence",
        ));
    }
    let generation = original
        .get("session_generation")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            BridgeError::new("unknown", "original operation lacks session generation")
        })?;
    let mut next = json!({"host_startup":instance.instance,"session_generation":generation,"project":source["project"],"fingerprint":source["fingerprint"],"run":input.run,"epoch":window.epoch,"next_output":0,"next_diagnostic":0});
    if let Some(c) = cursor {
        for k in [
            "host_startup",
            "session_generation",
            "project",
            "fingerprint",
            "run",
            "epoch",
        ] {
            if c[k] != next[k] {
                return Err(BridgeError::new(
                    "revision_conflict",
                    format!("observation cursor source changed: {k}"),
                ));
            }
        }
    }
    let start = cursor.and_then(|c| c["next_output"].as_u64()).unwrap_or(0);
    let dc = cursor
        .and_then(|c| c["next_diagnostic"].as_u64())
        .unwrap_or(0);
    if start > window.next_sequence {
        return Err(invalid("output cursor points beyond the original stream"));
    }
    let mut sequence = start;
    let mut missing = 0u64;
    let mut bytes = 0usize;
    let mut records = vec![];
    let mut more = false;
    for r in window.records.iter().filter(|r| r.sequence >= start) {
        if r.sequence > sequence {
            missing = missing.saturating_add(r.sequence - sequence);
            sequence = r.sequence;
        }
        let size = serde_json::to_vec(r)
            .map_err(|e| invalid(e.to_string()))?
            .len();
        if records.len() >= input.max_records || bytes + size > input.max_bytes {
            if records.is_empty() && bytes + size > input.max_bytes {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "one original output exceeds the requested page byte budget; increase it without replaying Run",
                ));
            }
            more = true;
            break;
        }
        sequence = r.sequence + 1;
        bytes += size;
        records.push(r.clone());
    }
    if !more {
        missing = missing.saturating_add(window.next_sequence.saturating_sub(sequence));
        sequence = window.next_sequence;
    }
    let total = body
        .get("diagnostics_total")
        .and_then(Value::as_u64)
        .ok_or_else(|| BridgeError::unsupported("Host lacks monotonic diagnostic total"))?;
    let all = body
        .get("diagnostics")
        .and_then(Value::as_array)
        .ok_or_else(|| BridgeError::new("unknown", "original diagnostic window is absent"))?;
    if total < all.len() as u64 {
        return Err(BridgeError::new(
            "unknown",
            "Host diagnostic window exceeds its monotonic total",
        ));
    }
    if dc > total {
        return Err(invalid(
            "diagnostic cursor points beyond the original stream",
        ));
    }
    let first = total - all.len() as u64;
    let diag_missing = first.saturating_sub(dc);
    let mut ds = dc.max(first);
    let mut diagnostics = vec![];
    for d in all.iter().skip((ds - first) as usize) {
        let size = serde_json::to_vec(d)
            .map_err(|e| invalid(e.to_string()))?
            .len();
        if diagnostics.len() >= input.max_records || bytes + size > input.max_bytes {
            if records.is_empty() && diagnostics.is_empty() && bytes + size > input.max_bytes {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "one original diagnostic exceeds the requested page byte budget; increase it without replaying Run",
                ));
            }
            more = true;
            break;
        }
        diagnostics.push(json!({"sequence":ds,"diagnostic":d}));
        bytes += size;
        ds += 1;
    }
    next["next_output"] = json!(sequence);
    next["next_diagnostic"] = json!(ds);
    Ok(
        json!({"run":input.run,"state":body["state"],"source_stale":body["source_stale"],"frozen_source":source,"cursor":next,"output":records,"diagnostics":diagnostics,"diagnostics_total":total,"gap":{"output_missing":missing,"diagnostics_missing":diag_missing,"counter_saturated":window.saturated},"has_more":more,"complete":!more&&missing==0&&diag_missing==0&&!window.saturated,"projected_bytes":bytes,"active_seconds":body["active_seconds"],"host_diagnostic_present":body["host_diagnostic_present"],"post_stop_observe_supported":body["post_stop_observe_supported"],"faulted_instances":body["faulted_instances"],"fault":body.get("fault").cloned().unwrap_or(Value::Null),"author_history_changed":false}),
    )
}

struct Collector {
    originals: Vec<Value>,
    bytes: usize,
    deadline: Instant,
}
impl Collector {
    fn read(
        &mut self,
        args: &CliArgs,
        instance: &cell_editor_host::automation::Instance,
        request: Request,
        transport: &mut impl Transport,
        limit: usize,
    ) -> Result<Value, BridgeError> {
        // A zero time budget still admits the first original Run snapshot.
        // Every later request (including a public-value read) needs remaining time.
        if !self.originals.is_empty() && Instant::now() >= self.deadline {
            return Err(BridgeError::new(
                "unknown",
                "observation deadline reached before another read; no request sent",
            ));
        }
        if self
            .bytes
            .saturating_add(cell_editor_host::automation::protocol::MAX_RESULT_BYTES + 131072)
            > limit
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "cannot reserve another complete original observation; no request sent",
            ));
        }
        let mut value = match crate::execute_request(
            args,
            instance,
            ReadRequest::try_from(request)?,
            false,
            true,
            transport,
            &mut false,
        ) {
            Ok(v) => v,
            Err(e) => json!({"error":e}),
        };
        // Do not let the generic automatic wait start after this observer's
        // deadline. It is still the same operation and uses the original codec.
        if !args.no_wait && value["receipt"]["state"] == "pending" && Instant::now() < self.deadline
        {
            if let Some(operation) = value["operation"].as_str() {
                let timeout_ms = args.timeout_ms.min(
                    self.deadline
                        .saturating_duration_since(Instant::now())
                        .as_millis() as u64,
                );
                value = match transport
                    .wait_operation(instance, operation, timeout_ms)
                    .map_err(|error| error.with_operation(operation.into()))
                    .and_then(|value| crate::bind_operation(value, operation))
                {
                    Ok(value) => value,
                    Err(error) => json!({"error":error}),
                };
            }
        }
        self.bytes += serde_json::to_vec(&value)
            .map_err(|e| invalid(e.to_string()))?
            .len();
        self.originals.push(value.clone());
        Ok(value)
    }
    fn reply(
        &self,
        primary: usize,
        delta: Option<Value>,
        check: Option<Value>,
        error: Option<BridgeError>,
        exit: u8,
    ) -> CliOutcome {
        let mut value = self
            .originals
            .get(primary)
            .cloned()
            .unwrap_or_else(|| json!({}));
        let original_profile =
            cell_editor_host::automation::agent_protocol::AgentReply::from_original(
                value.clone(),
                output::classify(&value),
                cell_editor_host::automation::agent_protocol::AgentIntent::Observe,
            );
        if let Some(m) = value.as_object_mut() {
            m.insert("operation_evidence".into(),json!({"completion":original_profile.completion,"effect":original_profile.effect,"delivery":original_profile.delivery,"exit_code":original_profile.exit_code,"operation":original_profile.operation,"scope":"original operation only; independent of task assertions"}));
            m.insert(
                "observations".into(),
                json!(
                    self.originals
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != primary)
                        .map(|(_, v)| v)
                        .collect::<Vec<_>>()
                ),
            );
            if let Some(d) = delta {
                m.insert("run_observation".into(), d);
            }
            if let Some(c) = check {
                m.insert("run_check".into(), c);
            }
            if let Some(e) = error {
                m.insert("error".into(), json!(e));
            }
        }
        CliOutcome {
            value,
            exit_code: exit,
        }
    }
}
fn typed_equal(a: &Value, b: &Value) -> bool {
    a == b
        || a["kind"] == "number"
            && b["kind"] == "number"
            && a["value"].as_f64() == b["value"].as_f64()
}
fn evaluate(
    assertions: &[Value],
    body: &Value,
    events: &[RunOutputRecord],
    diagnostics: &[Value],
    public: &[Value],
    gap: bool,
) -> Value {
    let mut results = vec![];
    for (i, a) in assertions.iter().enumerate() {
        let kind = a["kind"].as_str().unwrap();
        let mut status = "not_met";
        match kind {
            "state" => {
                if body["state"] == a["equals"] {
                    status = "met"
                }
            }
            "output_exact" => {
                let n = events
                    .iter()
                    .filter(|e| {
                        e.text == a["text"].as_str().unwrap()
                            && a.get("channel").is_none_or(|c| json!(e.channel) == *c)
                    })
                    .count() as u64;
                if n >= a["minimum"].as_u64().unwrap_or(1) {
                    status = "met"
                } else if gap {
                    status = "undetermined"
                }
            }
            "no_diagnostics" => {
                if gap {
                    status = "undetermined";
                } else if body["diagnostics_total"] == 0
                    && body["host_diagnostic_present"] == false
                    && body["faulted_instances"] == 0
                    && body.get("fault").is_none_or(Value::is_null)
                {
                    status = "met"
                }
            }
            "diagnostic_kind" | "diagnostic_code" => {
                let n = diagnostics
                    .iter()
                    .filter(|d| {
                        if kind == "diagnostic_kind" {
                            d["diagnostic"]
                                .get("typed_kind")
                                .unwrap_or(&d["diagnostic"]["kind"])
                                == &a["equals"]
                        } else {
                            d["diagnostic"]["library_error"]["code"] == a["equals"]
                        }
                    })
                    .count() as u64;
                if n >= a["minimum"].as_u64().unwrap_or(1) {
                    status = "met"
                } else if gap {
                    status = "undetermined"
                }
            }
            "public_value" => {
                let obs = public.iter().find(|o| o["owner"] == a["owner"]);
                if let Some(obs) = obs {
                    if let Some(node) = obs["nodes"]
                        .as_array()
                        .and_then(|nodes| nodes.iter().find(|n| n["target"] == a["target"]))
                    {
                        if node.get("sensitive").and_then(Value::as_bool) != Some(false) {
                            status = "unsupported"
                        } else {
                            let actual = if a["field"] == "label" {
                                json!({"kind":"text","value":node["label"]})
                            } else {
                                node["value"].clone()
                            };
                            if actual.is_null() {
                                status = "unsupported"
                            } else if typed_equal(&actual, &a["equals"]) {
                                status = "met"
                            }
                        }
                    } else {
                        status = "undetermined"
                    }
                } else {
                    status = "unsupported"
                }
            }
            _ => status = "unsupported",
        }
        results.push(json!({"index":i,"kind":kind,"status":status}));
    }
    let healthy = body["diagnostics_total"] == 0
        && body["host_diagnostic_present"] == false
        && body["faulted_instances"] == 0
        && body.get("fault").is_none_or(Value::is_null);
    json!({"assertions":results,"assertions_met":results.iter().all(|r|r["status"]=="met"),"runtime_healthy":healthy,"source_current":body["source_stale"]==false,"stream_gap":gap,"scope":"exact original Run and explicit cursor range; no pixel/audio claim"})
}

fn checked_result(
    mut result: Value,
    input: &Input,
    run_reads: usize,
    health_span: Duration,
    public_rechecked: bool,
) -> Value {
    result["run_observations"] = json!(run_reads);
    result["health_observation_span_ms"] = json!(health_span.as_millis() as u64);
    result["minimum_duration_met"] = json!(health_span >= input.min_duration);
    result["public_health_rechecked"] = json!(public_rechecked);
    result
}

fn failed_check(collector: &Collector, primary: usize, delta: Value, result: Value) -> CliOutcome {
    let uncertain = result["stream_gap"] == true
        || delta["has_more"] == true
        || result["minimum_duration_met"] == false
        || result["public_health_rechecked"] == false
        || result["assertions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| matches!(a["status"].as_str(), Some("undetermined" | "unsupported")));
    let code = if result["source_current"] == false {
        4
    } else if uncertain {
        7
    } else {
        1
    };
    collector.reply(
        primary,
        Some(delta),
        Some(result),
        Some(BridgeError::new(
            if code == 7 {
                "unknown"
            } else if code == 4 {
                "revision_conflict"
            } else {
                "run_check_failed"
            },
            "declared Run checks did not prove a healthy current task within the explicit budget; no start/replay/cancel/ACK was sent",
        )),
        code,
    )
}

pub fn run(args: CliArgs, stdin: &mut dyn Read, transport: &mut impl Transport) -> CliOutcome {
    if !cfg!(feature = "runtime") {
        return CliOutcome::error(BridgeError::unsupported(
            "Agent observations require optional CLI runtime feature; no input or Host opened",
        ));
    }
    if let Err(e) = crate::require_runtime_target(&args, false) {
        return CliOutcome::error(e);
    }
    let check = args.command == Command::AgentRunCheck;
    let input = match crate::read_input(&args.input, stdin).and_then(|v| parse(v, check)) {
        Ok(v) => v,
        Err(e) => return CliOutcome::error(e),
    };
    let instance = match crate::select_target(&args, transport) {
        Ok(v) => v,
        Err(e) => return CliOutcome::error(e),
    };
    if input
        .cursor
        .as_ref()
        .is_some_and(|c| c["host_startup"] != instance.instance)
    {
        return CliOutcome::error(BridgeError::new(
            "revision_conflict",
            "cursor belongs to another Host startup",
        ));
    }
    let began = Instant::now();
    let deadline = began + input.duration;
    let mut cursor = input.cursor.clone();
    let mut collector = Collector {
        originals: vec![],
        bytes: 131072,
        deadline,
    };
    let mut events = vec![];
    let mut diagnostics = vec![];
    let mut gap = false;
    let mut last_delta = None;
    let mut last_result = None;
    let mut primary = 0;
    let mut run_reads = 0;
    let mut first_health_received = None;
    // Public values are read between two same-Run health samples. The tail
    // consumes the same max_observations budget as every other Run observation.
    let mut pending_public: Option<Vec<Value>> = None;
    loop {
        if run_reads > 0 && (run_reads >= input.max_reads || Instant::now() >= deadline) {
            return failed_check(
                &collector,
                primary,
                last_delta.expect("a successful previous Run sample"),
                last_result.expect("the previous check is incomplete"),
            );
        }
        let request = match crate::decode_request_value(
            json!({"method":"runtime","intent":{"intent":"observe","run":input.run}}),
        ) {
            Ok(v) => v,
            Err(e) => {
                return collector.reply(
                    primary,
                    last_delta,
                    None,
                    Some(e.clone()),
                    output::error_exit_code(&e),
                );
            }
        };
        let next_primary = collector.originals.len();
        let health_started = Instant::now();
        run_reads += 1;
        let original = match collector.read(&args, &instance, request, transport, input.max_total) {
            Ok(v) => {
                primary = next_primary;
                v
            }
            Err(e) => {
                return collector.reply(
                    primary,
                    last_delta,
                    None,
                    Some(e.clone()),
                    output::error_exit_code(&e),
                );
            }
        };
        let health_received = Instant::now();
        let exit = output::classify(&original);
        if exit != 0 {
            return collector.reply(primary, last_delta, None, None, exit);
        }
        let delta = match project(&input, &instance, &original, cursor.as_ref()) {
            Ok(v) => v,
            Err(mut e) => {
                e.operation = original
                    .get("operation")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                return collector.reply(
                    primary,
                    last_delta,
                    None,
                    Some(e.clone()),
                    output::error_exit_code(&e),
                );
            }
        };
        if let Some(expected) = &input.expected {
            let src = &delta["frozen_source"];
            if expected["host_startup"] != instance.instance
                || expected["session_generation"] != original["session_generation"]
                || expected["project"] != src["project"]
                || expected["published_revision"] != src["published_revision"]
                || expected["author_cursor"] != src["author_cursor"]
            {
                return collector.reply(
                    primary,
                    Some(delta),
                    None,
                    Some(BridgeError::new(
                        "revision_conflict",
                        "Run frozen source differs from supplied exact author after-state",
                    )),
                    4,
                );
            }
        }
        let current: Vec<RunOutputRecord> = match serde_json::from_value(delta["output"].clone()) {
            Ok(v) => v,
            Err(e) => {
                return collector.reply(
                    primary,
                    Some(delta),
                    None,
                    Some(BridgeError::new("unknown", e.to_string())),
                    7,
                );
            }
        };
        events.extend(current);
        diagnostics.extend(delta["diagnostics"].as_array().unwrap().iter().cloned());
        gap |= delta["complete"] == false && delta["has_more"] == false
            || delta["gap"]["output_missing"] != 0
            || delta["gap"]["diagnostics_missing"] != 0
            || delta["gap"]["counter_saturated"] == true;
        cursor = Some(delta["cursor"].clone());
        last_delta = Some(delta.clone());
        if !check {
            return collector.reply(primary, Some(delta), None, None, 0);
        }
        // The first remote sample happened no later than its receipt arrival;
        // the latest sample happened no earlier than its request dispatch. This
        // conservative span never treats a slow first RPC or UI read as a sample.
        let first = *first_health_received.get_or_insert(health_received);
        let health_span = health_started.saturating_duration_since(first);
        let public_rechecked = pending_public.is_some();
        let mut public = pending_public.take().unwrap_or_default();
        let mut owners = std::collections::BTreeSet::new();
        for a in input
            .assertions
            .iter()
            .filter(|a| !public_rechecked && a["kind"] == "public_value")
        {
            if run_reads >= input.max_reads {
                let result = checked_result(
                    evaluate(
                        &input.assertions,
                        crate::agent::payload(&original),
                        &events,
                        &diagnostics,
                        &public,
                        gap,
                    ),
                    &input,
                    run_reads,
                    health_span,
                    false,
                );
                return failed_check(&collector, primary, delta, result);
            }
            let key = a["owner"].to_string();
            if !owners.insert(key) {
                continue;
            }
            if owners.len() > 4 {
                return collector.reply(
                    primary,
                    Some(delta),
                    None,
                    Some(BridgeError::new(
                        "budget_exceeded",
                        "public value checks support at most four original owners",
                    )),
                    1,
                );
            }
            let request = match crate::decode_request_value(
                json!({"method":"runtime","intent":{"intent":"ui_observe","owner":a["owner"]}}),
            ) {
                Ok(v) => v,
                Err(e) => {
                    return collector.reply(
                        primary,
                        Some(delta),
                        None,
                        Some(e.clone()),
                        output::error_exit_code(&e),
                    );
                }
            };
            let v = match collector.read(&args, &instance, request, transport, input.max_total) {
                Ok(v) => v,
                Err(e) => {
                    return collector.reply(
                        primary,
                        Some(delta),
                        None,
                        Some(e.clone()),
                        output::error_exit_code(&e),
                    );
                }
            };
            let exit = output::classify(&v);
            if exit != 0 {
                return collector.reply(
                    collector.originals.len() - 1,
                    Some(delta),
                    None,
                    None,
                    exit,
                );
            }
            public.push(crate::agent::payload(&v).clone());
        }
        let needs_tail = !public_rechecked && !owners.is_empty();
        let result = checked_result(
            evaluate(
                &input.assertions,
                crate::agent::payload(&original),
                &events,
                &diagnostics,
                &public,
                gap,
            ),
            &input,
            run_reads,
            health_span,
            !needs_tail,
        );
        last_result = Some(result.clone());
        if needs_tail {
            pending_public = Some(public);
            continue;
        }
        let met = result["assertions_met"] == true
            && result["runtime_healthy"] == true
            && result["source_current"] == true
            && !gap
            && delta["has_more"] == false
            && result["minimum_duration_met"] == true;
        if met {
            return collector.reply(primary, Some(delta), Some(result), None, 0);
        }
        let last = run_reads == input.max_reads
            || Instant::now() >= deadline
            || result["runtime_healthy"] == false
            || result["source_current"] == false;
        if last {
            return failed_check(&collector, primary, delta, result);
        }
        std::thread::sleep(
            input
                .interval
                .min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}

pub fn contract() -> Value {
    json!({"commands":["agent observe","agent run check"],"run":"exact original typed Run ID, never null/latest","cursor":"complete prior cursor bound to Host/session/project/Run/frozen fingerprint/window epoch and two counters; absent means from stream start","assertions":["state {equals:running|paused|stopped}","output_exact {text,channel?:screen|console,minimum?:1}","no_diagnostics","diagnostic_kind|diagnostic_code {equals,minimum?:1}","public_value {owner,target,field:value|label,equals:{kind:text|boolean|number,value}}"],"expected_context":"optional original author after-state, checked against original frozen source only","budget":{"max_records":"1..256 default64 per output/diagnostic page","max_bytes":"1024..2097152 default32768 projected entries","max_total_bytes":"17..64MiB default64MiB complete original receipts","max_observations":"1..32 default8 Run reads including mandatory post-public-value health tail; at most four additional Owner reads per public round","max_duration_ms":"0..30000 default1000 cooperative; first Run snapshot allowed at zero; no later read/wait starts at deadline; in-flight calls are consumed","min_duration_ms":"0..max_duration default0; measured conservatively from first Run receipt to latest Run request, not UI/RPC duration alone","interval_ms":"1..1000 default50"},"check":"explicit predicates and mandatory zero diagnostics/faults/current source health gate; public values require a later same-Run health read; no severity inference; no VM clock tick added","receipts":"all original operations retained; no autoACK/replay/start/stop; repeated raw cumulative snapshot is not new execution","post_stop":"Headless retains original stopped Live; GUI retires Live, so consume prior/Stop original receipts instead of reobserving a retired Run","follow":"no JSONL daemon; bounded original polling suffices first scope"})
}
