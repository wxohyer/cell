//! Bounded sequential composition of existing requests, never a second executor.
use crate::{
    args::{CliArgs, InputSource},
    backend::{ReadRequest, Transport},
    output::{self, CliOutcome},
};
use cell_editor_host::automation::{
    BridgeError, Instance, Request,
    protocol::{AuthorContext, MAX_MESSAGE_BYTES, MAX_RESULT_BYTES},
};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
};

pub const BATCH_SCHEMA_ID: &str = "cell.automation_cli_batch";
pub const BATCH_SCHEMA_VERSION: u32 = 1;
pub const MAX_STEPS: usize = 64;
pub const MAX_BINDINGS: usize = 256;
pub const MAX_BATCH_RESULT_BYTES: usize = 64 * 1024 * 1024;
const SUMMARY_RESERVE: usize = 128 * 1024;
const STEP_RESERVE: usize = 1024;
const MAX_POINTER_BYTES: usize = 512;
const MAX_POINTER_TOKENS: usize = 32;

struct BatchSpec {
    steps: Vec<StepSpec>,
    literal_binding: Option<AuthorContext>,
}
struct StepSpec {
    id: String,
    request: Value,
    bindings: Vec<Binding>,
    literal: Option<Request>,
}
struct Binding {
    destination: Pointer,
    step: usize,
    source: Pointer,
}
struct Pointer {
    tokens: Vec<String>,
}

fn invalid(message: impl Into<String>) -> BridgeError {
    BridgeError::new("invalid_request", message)
}

fn fields<'a>(value: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>, BridgeError> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid("batch entries must be JSON objects"))?;
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(invalid("unknown batch envelope, step or binding field"));
    }
    Ok(object)
}
fn string<'a>(object: &'a Map<String, Value>, name: &str) -> Result<&'a str, BridgeError> {
    object
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("batch {name} must be a string")))
}

impl Pointer {
    fn parse(raw: &str, destination: bool) -> Result<Self, BridgeError> {
        if raw.len() > MAX_POINTER_BYTES
            || (!raw.is_empty() && !raw.starts_with('/'))
            || (destination && raw.is_empty())
        {
            return Err(invalid("batch pointer must be a bounded RFC 6901 pointer"));
        }
        let mut tokens = Vec::new();
        if !raw.is_empty() {
            for token in raw[1..].split('/') {
                let mut decoded = String::new();
                let mut chars = token.chars();
                while let Some(character) = chars.next() {
                    if character == '~' {
                        decoded.push(match chars.next() {
                            Some('0') => '~',
                            Some('1') => '/',
                            _ => return Err(invalid("batch pointer has an invalid escape")),
                        });
                    } else {
                        decoded.push(character);
                    }
                }
                if decoded == "-" {
                    return Err(invalid("batch pointer cannot append array elements"));
                }
                tokens.push(decoded);
            }
        }
        if tokens.len() > MAX_POINTER_TOKENS {
            return Err(invalid("batch pointer has too many tokens"));
        }
        Ok(Self { tokens })
    }
    fn read<'a>(&self, value: &'a Value) -> Result<&'a Value, BridgeError> {
        let mut current = value;
        for token in &self.tokens {
            current = match current {
                Value::Object(object) => object.get(token),
                Value::Array(array) => {
                    let canonical = token == "0"
                        || (!token.starts_with('0')
                            && !token.is_empty()
                            && token.bytes().all(|c| c.is_ascii_digit()));
                    if !canonical {
                        return Err(invalid("batch source array index is not canonical"));
                    }
                    token
                        .parse::<usize>()
                        .ok()
                        .and_then(|index| array.get(index))
                }
                _ => None,
            }
            .ok_or_else(|| {
                invalid("batch source pointer does not exist in the exact earlier result")
            })?;
        }
        Ok(current)
    }
    fn parent<'a>(&self, value: &'a Value) -> Result<&'a Map<String, Value>, BridgeError> {
        let parent = Self {
            tokens: self.tokens[..self.tokens.len() - 1].to_vec(),
        };
        parent.read(value)?.as_object().ok_or_else(|| {
            invalid("batch binding parent must be an existing object, never an array")
        })
    }
    fn insert(&self, value: &mut Value, source: Value) -> Result<(), BridgeError> {
        let mut current = value;
        for token in &self.tokens[..self.tokens.len() - 1] {
            current = match current {
                Value::Object(object) => object.get_mut(token),
                Value::Array(array) => token
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| array.get_mut(index)),
                _ => None,
            }
            .ok_or_else(|| invalid("batch binding parent is not an existing object"))?;
        }
        let object = current
            .as_object_mut()
            .ok_or_else(|| invalid("batch binding destination is not an object property"))?;
        let key = self.tokens.last().expect("non-root destination");
        if object.contains_key(key) {
            return Err(invalid(
                "batch binding cannot overwrite any existing value, including null",
            ));
        }
        object.insert(key.clone(), source);
        Ok(())
    }
}

fn check_method(request: &Value) -> Result<(bool, bool), BridgeError> {
    let object = request
        .as_object()
        .ok_or_else(|| invalid("batch request must be an object"))?;
    let method = string(object, "method")?;
    let checked = method == "checked";
    let inner = if checked {
        object
            .get("request")
            .ok_or_else(|| invalid("checked batch template requires an inner request"))?
    } else {
        request
    };
    let inner_method = inner
        .as_object()
        .and_then(|object| object.get("method"))
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("batch Request methods must be literal strings"))?;
    // This is the closed frontend admission set, not a copy of any domain schema.
    let runtime = matches!(inner_method, "runtime" | "function_package_execution");
    let trial = inner_method == "headless_graph_trial";
    if (runtime || trial) && !cfg!(feature = "runtime") {
        return Err(BridgeError::unsupported("runtime batch facade is disabled"));
    }
    let read = runtime
        || matches!(
            inner_method,
            "agent_query"
                | "agent_capabilities"
                | "cancel_prepared"
                | "attach"
                | "state"
                | "capabilities"
                | "catalog"
                | "query"
                | "discover"
                | "entrypoint"
                | "operation"
                | "operation_ack"
                | "session_result"
                | "session_status"
                | "recovery_candidates"
                | "project_settings"
                | "function_package_catalog"
                | "project"
        );
    let author = (checked
        && runtime
        && matches!(
            inner["intent"]["intent"].as_str(),
            Some("start" | "test_ui")
        ))
        || trial
        || matches!(
            inner_method,
            "prepare"
                | "apply"
                | "save_all"
                | "save_document"
                | "history"
                | "save_settings"
                | "discard_all"
                | "session_close"
                | "recovery_restore"
                | "recovery_reconcile"
                | "validate_saved"
                | "publish_saved"
                | "import3d_prepare"
                | "import3d_cancel"
                | "function_package_prepare"
                | "function_package_cancel"
                | "resource_package_prepare"
                | "resource_package_cancel"
                | "resource_package_export"
        );
    if (checked && !author) || (!read && !author) {
        // The formal codec still distinguishes malformed/unknown methods from
        // well-formed requests outside the CLI's existing admitted capability set.
        crate::decode_request_value(request.clone())?;
        return Err(BridgeError::unsupported(
            "batch only composes existing CLI requests",
        ));
    }
    Ok((checked, author))
}

/// Strict new envelope; literal requests still use the original request codec.
fn parse_batch_value(value: Value) -> Result<BatchSpec, BridgeError> {
    let object = fields(&value, &["schema_id", "schema_version", "steps"])?;
    if string(object, "schema_id")? != BATCH_SCHEMA_ID
        || object.get("schema_version").and_then(Value::as_u64)
            != Some(u64::from(BATCH_SCHEMA_VERSION))
    {
        return Err(invalid(
            "batch requires cell.automation_cli_batch schema version 1",
        ));
    }
    let steps = object
        .get("steps")
        .and_then(Value::as_array)
        .filter(|steps| !steps.is_empty() && steps.len() <= MAX_STEPS)
        .ok_or_else(|| invalid("batch requires 1..64 steps"))?;
    let mut ids = BTreeMap::new();
    let mut parsed = Vec::new();
    let mut total_bindings = 0;
    let mut literal_binding = None;
    for (index, step) in steps.iter().enumerate() {
        let object = fields(step, &["id", "request", "bind"])?;
        let id = string(object, "id")?;
        if id.is_empty()
            || id.len() > 64
            || !id.as_bytes()[0].is_ascii_alphabetic()
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            || ids.contains_key(id)
        {
            return Err(invalid(
                "batch step IDs must be unique ASCII identifiers of 1..64 bytes",
            ));
        }
        let request = object
            .get("request")
            .ok_or_else(|| invalid("batch step requires request"))?;
        let (checked, author) = check_method(request)?;
        let inner = if checked {
            &request["request"]
        } else {
            request
        };
        if matches!(inner["method"].as_str(), Some("session_close" | "project"))
            && index + 1 != steps.len()
        {
            return Err(invalid(
                "session_close and project lifecycle may appear only as the final batch step",
            ));
        }
        let mut bindings = Vec::new();
        if let Some(bind) = object.get("bind") {
            let bind = bind
                .as_object()
                .filter(|bind| bind.len() <= 64)
                .ok_or_else(|| invalid("batch bind must be an object with at most 64 entries"))?;
            let mut destinations = BTreeSet::new();
            for (destination, reference) in bind {
                let destination = Pointer::parse(destination, true)?;
                if destination.tokens[0] == "method"
                    || (checked
                        && destination.tokens[0] == "request"
                        && (destination.tokens.len() == 1 || destination.tokens[1] == "method"))
                    || (destination.tokens[0] == "expected_context" && destination.tokens.len() > 1)
                {
                    return Err(invalid(
                        "batch cannot bind Request methods/containers or author-context fragments",
                    ));
                }
                let parent = destination.parent(request)?;
                if parent.contains_key(destination.tokens.last().unwrap()) {
                    return Err(invalid(
                        "batch binding cannot overwrite existing literal values, including null",
                    ));
                }
                if destinations.iter().any(|other: &Vec<String>| {
                    other.starts_with(&destination.tokens) || destination.tokens.starts_with(other)
                }) {
                    return Err(invalid("batch binding destinations overlap"));
                }
                destinations.insert(destination.tokens.clone());
                let reference = fields(reference, &["step", "pointer"])?;
                let source_step = ids
                    .get(string(reference, "step")?)
                    .copied()
                    .ok_or_else(|| invalid("batch references must name a strictly earlier step"))?;
                bindings.push(Binding {
                    destination,
                    step: source_step,
                    source: Pointer::parse(string(reference, "pointer")?, false)?,
                });
            }
        }
        if author
            && !bindings.is_empty()
            && request.get("expected_context").is_none()
            && !bindings
                .iter()
                .any(|binding| binding.destination.tokens == ["expected_context"])
        {
            return Err(invalid(
                "batch author templates require a complete literal or bound expected_context",
            ));
        }
        total_bindings += bindings.len();
        if total_bindings > MAX_BINDINGS {
            return Err(invalid("batch exceeds its 256 binding budget"));
        }
        if let Some(context) = request.get("expected_context") {
            let context: AuthorContext = serde_json::from_value(context.clone())
                .map_err(|error| invalid(error.to_string()))?;
            if let Some(existing) = &literal_binding {
                check_binding(existing, &context)?;
            } else {
                literal_binding = Some(context);
            }
        }
        let literal = if bindings.is_empty() {
            Some(crate::decode_request_value(request.clone())?)
        } else {
            None
        };
        ids.insert(id.to_owned(), index);
        parsed.push(StepSpec {
            id: id.to_owned(),
            request: request.clone(),
            bindings,
            literal,
        });
    }
    Ok(BatchSpec {
        steps: parsed,
        literal_binding,
    })
}

fn check_binding(pinned: &AuthorContext, context: &AuthorContext) -> Result<(), BridgeError> {
    if pinned.host_startup != context.host_startup
        || pinned.project != context.project
        || pinned.session_generation != context.session_generation
    {
        return Err(BridgeError::new(
            "instance_changed",
            "batch logical project/session binding changed; no later request was sent",
        ));
    }
    Ok(())
}
fn pin_context(
    pinned: &mut Option<AuthorContext>,
    context: &AuthorContext,
    instance: &Instance,
) -> Result<(), BridgeError> {
    if context.host_startup != instance.instance {
        return Err(BridgeError::new(
            "instance_changed",
            "batch context belongs to a different Host startup",
        ));
    }
    if let Some(pinned) = pinned {
        check_binding(pinned, context)
    } else {
        *pinned = Some(context.clone());
        Ok(())
    }
}
fn expected_context(request: &Request) -> Option<&AuthorContext> {
    match request {
        Request::Checked {
            expected_context, ..
        } => Some(expected_context),
        _ => None,
    }
}
fn official_context(
    request: &Request,
    value: &Value,
) -> Result<Option<AuthorContext>, BridgeError> {
    let request = match request {
        Request::Checked { request, .. } => request.as_ref(),
        request => request,
    };
    if !matches!(
        request,
        Request::AgentQuery { .. }
            | Request::Catalog { .. }
            | Request::Query { .. }
            | Request::Discover { .. }
            | Request::Entrypoint { .. }
            | Request::Prepare { .. }
            | Request::SessionStatus
            | Request::RecoveryCandidates
            | Request::SessionClose { .. }
            | Request::ProjectSettings { .. }
            | Request::ProjectSettingsSource { .. }
            | Request::ProjectResourceArchiveSource { .. }
            | Request::ProjectAssetPathsSource { .. }
            | Request::ProjectFoldersSource { .. }
            | Request::Import3dPrepare { .. }
            | Request::FunctionPackagePrepare { .. }
            | Request::ResourcePackagePrepare { .. }
    ) {
        return Ok(None);
    }
    let root = if value.get("receipt").is_some() {
        if value["receipt"]["state"] != "completed" {
            return Ok(None);
        }
        &value["receipt"]["result"]
    } else {
        value
    };
    root.get("context")
        .map(|context| {
            serde_json::from_value(context.clone()).map_err(|_| {
                BridgeError::new(
                    "unknown",
                    "Host returned a malformed official author context",
                )
            })
        })
        .transpose()
}

struct Counter {
    size: usize,
    limit: usize,
}
impl Write for Counter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.size) {
            return Err(std::io::Error::other("batch encoding budget exceeded"));
        }
        self.size += bytes.len();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn encoded_size(value: &Value, limit: usize) -> Result<usize, BridgeError> {
    let mut counter = Counter { size: 0, limit };
    serde_json::to_writer(&mut counter, value)
        .map_err(|_| invalid("batch encoded value exceeds its budget"))?;
    Ok(counter.size)
}
fn depth(value: &Value, at: usize, limit: usize) -> Result<(), BridgeError> {
    if at > limit {
        return Err(invalid(
            "resolved batch request exceeds the JSON depth budget",
        ));
    }
    match value {
        Value::Object(object) => {
            for value in object.values() {
                depth(value, at + 1, limit)?;
            }
        }
        Value::Array(array) => {
            for value in array {
                depth(value, at + 1, limit)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn materialize(step: &StepSpec, results: &[Value]) -> Result<Request, BridgeError> {
    if let Some(request) = &step.literal {
        return Ok(request.clone());
    }
    let mut charge = encoded_size(&step.request, MAX_MESSAGE_BYTES)?;
    let mut copies = Vec::new();
    // Charge every source before cloning it. Fields are absent and cannot be
    // replaced, so the sum conservatively bounds the final compact request.
    for binding in &step.bindings {
        let source = binding.source.read(&results[binding.step]["value"])?;
        depth(source, binding.destination.tokens.len(), 128)?;
        let size = encoded_size(source, MAX_MESSAGE_BYTES.saturating_sub(charge))?;
        charge = charge
            .checked_add(size + binding.destination.tokens.last().unwrap().len() * 6 + 4)
            .filter(|charge| *charge <= MAX_MESSAGE_BYTES)
            .ok_or_else(|| invalid("resolved batch request exceeds 4 MiB"))?;
        copies.push(source);
    }
    let mut request = step.request.clone();
    for (binding, source) in step.bindings.iter().zip(copies) {
        binding.destination.insert(&mut request, source.clone())?;
    }
    let bytes = cell_editor_host::automation::protocol::encode_bounded(&request, MAX_MESSAGE_BYTES)
        .map_err(|_| invalid("resolved batch request exceeds 4 MiB"))?;
    let value = crate::read_input(&InputSource::Stdin, &mut bytes.as_slice())?;
    crate::decode_request_value(value)
}

fn record(
    index: usize,
    id: &str,
    dispatched: bool,
    outcome: CliOutcome,
    error: Option<BridgeError>,
) -> Value {
    let mut object = Map::new();
    object.insert("index".into(), json!(index));
    object.insert("id".into(), json!(id));
    object.insert("dispatched".into(), json!(dispatched));
    object.insert("exit_code".into(), json!(outcome.exit_code));
    object.insert("value".into(), outcome.value);
    if let Some(error) = error {
        object.insert("error".into(), json!(error));
    }
    Value::Object(object)
}
fn finish(
    status: &str,
    target: Option<&Instance>,
    total: Option<usize>,
    prefix: usize,
    stopped: Option<(usize, &str)>,
    steps: Vec<Value>,
    exit_code: u8,
    error: Option<BridgeError>,
) -> CliOutcome {
    let mut batch = Map::new();
    batch.insert("status".into(), json!(status));
    batch.insert(
        "target".into(),
        target
            .map(|target| json!({"instance":target.instance,"host_kind":target.host_kind}))
            .unwrap_or(Value::Null),
    );
    batch.insert("total_steps".into(), json!(total));
    batch.insert("successful_prefix".into(), json!(prefix));
    batch.insert(
        "stopped_at".into(),
        stopped
            .map(|(index, id)| json!({"index":index,"id":id}))
            .unwrap_or(Value::Null),
    );
    batch.insert(
        "not_started".into(),
        json!(total.map(|total| total.saturating_sub(steps.len()))),
    );
    batch.insert("exit_code".into(), json!(exit_code));
    batch.insert("steps".into(), Value::Array(steps));
    if let Some(error) = error {
        batch.insert("error".into(), json!(error));
    }
    let mut value = Map::new();
    value.insert("batch".into(), Value::Object(batch));
    CliOutcome {
        value: Value::Object(value),
        exit_code,
    }
}

pub(crate) fn run(
    args: CliArgs,
    stdin: &mut dyn Read,
    transport: &mut impl Transport,
) -> CliOutcome {
    run_with_budget(args, stdin, transport, MAX_BATCH_RESULT_BYTES)
}
fn run_with_budget(
    args: CliArgs,
    stdin: &mut dyn Read,
    transport: &mut impl Transport,
    result_limit: usize,
) -> CliOutcome {
    if args.timeout_ms > crate::args::MAX_TIMEOUT_MS {
        return finish(
            "rejected",
            None,
            None,
            0,
            None,
            vec![],
            output::INVALID_INPUT,
            Some(invalid("timeout must be in 0..=30000 milliseconds")),
        );
    }
    if args.project.is_some() {
        let error = BridgeError::unsupported(
            "batch only connects an existing GUI/headless session; --project remains read-only",
        );
        return finish(
            "rejected",
            None,
            None,
            0,
            None,
            vec![],
            output::UNSUPPORTED,
            Some(error),
        );
    }
    let spec = match crate::read_input(&args.input, stdin).and_then(parse_batch_value) {
        Ok(spec) => spec,
        Err(error) => {
            let code = output::error_exit_code(&error);
            return finish("rejected", None, None, 0, None, vec![], code, Some(error));
        }
    };
    execute_spec(args, transport, spec, result_limit, None)
}

/// Same parser and executor; the Agent policy adds stricter source continuity.
pub(crate) fn inspect(value: Value) -> Result<Value, BridgeError> {
    let spec = parse_batch_value(value)?;
    Ok(
        json!({"total_steps":spec.steps.len(),"steps":spec.steps.iter().enumerate().map(|(index,step)|json!({"index":index,"id":step.id,"request":step.request,"bindings":step.bindings.len(),"validation":if step.literal.is_some(){"typed_request_validated"}else{"requires_prior_result"}})).collect::<Vec<_>>(),"atomic":false,"domain_validation":"only the original Host can validate materialized future requests","max_steps":MAX_STEPS,"max_bindings":MAX_BINDINGS}),
    )
}

pub(crate) fn run_workflow(
    args: CliArgs,
    transport: &mut impl Transport,
    value: Value,
    limit: usize,
    policy: &mut crate::workflow::Policy,
) -> CliOutcome {
    match parse_batch_value(value) {
        Ok(spec) => execute_spec(args, transport, spec, limit, Some(policy)),
        Err(error) => CliOutcome::error(error),
    }
}

fn execute_spec(
    args: CliArgs,
    transport: &mut impl Transport,
    spec: BatchSpec,
    result_limit: usize,
    mut policy: Option<&mut crate::workflow::Policy>,
) -> CliOutcome {
    for step in &spec.steps {
        let inner = if step.request["method"] == "checked" {
            &step.request["request"]
        } else {
            &step.request
        };
        if matches!(
            inner["method"].as_str(),
            Some("runtime" | "headless_graph_trial" | "function_package_execution")
        ) {
            if let Err(error) =
                crate::require_runtime_target(&args, inner["method"] == "headless_graph_trial")
            {
                return finish(
                    "rejected",
                    None,
                    None,
                    0,
                    None,
                    vec![],
                    output::UNSUPPORTED,
                    Some(error),
                );
            }
        }
    }
    let selection_operation = spec.steps[0]
        .literal
        .as_ref()
        .and_then(crate::request_operation_hint);
    let instance = match crate::select_target(&args, transport) {
        Ok(instance) => instance,
        Err(error) => {
            let error = crate::retain_operation(error, selection_operation);
            let code = output::error_exit_code(&error);
            let first = &spec.steps[0];
            return finish(
                "stopped",
                None,
                Some(spec.steps.len()),
                0,
                Some((0, &first.id)),
                vec![record(0, &first.id, false, CliOutcome::error(error), None)],
                code,
                None,
            );
        }
    };
    let total = spec.steps.len();
    let mut pinned = spec.literal_binding;
    if let Some(context) = &pinned {
        if context.host_startup != instance.instance {
            let first = &spec.steps[0];
            let error = BridgeError::new(
                "instance_changed",
                "literal batch context belongs to a different Host startup",
            );
            return finish(
                "stopped",
                Some(&instance),
                Some(total),
                0,
                Some((0, &first.id)),
                vec![record(0, &first.id, false, CliOutcome::error(error), None)],
                output::CONNECTION,
                None,
            );
        }
    }
    let mut results = Vec::new();
    let mut used = SUMMARY_RESERVE;
    for (index, step) in spec.steps.iter().enumerate() {
        if let Some(policy) = policy.as_deref_mut() {
            policy.reset(&step.request);
        }
        let mut dispatched = false;
        let mut error = None;
        let outcome = if used.saturating_add(MAX_RESULT_BYTES + STEP_RESERVE) > result_limit {
            CliOutcome::error(BridgeError::new(
                "budget_exceeded",
                "batch result capacity cannot reserve the next complete result; step not sent",
            ))
        } else {
            match materialize(step, &results).and_then(|request| {
                if let Some(policy) = policy.as_deref_mut() {
                    policy.before(&request)?;
                }
                if let Some(context) = expected_context(&request) {
                    pin_context(&mut pinned, context, &instance)?;
                }
                let facade = ReadRequest::try_from(request.clone())?;
                let get_only = matches!(request, Request::Operation { .. });
                let reply = crate::execute_request(
                    &args,
                    &instance,
                    facade,
                    false,
                    get_only,
                    transport,
                    &mut dispatched,
                );
                let mut outcome = match reply {
                    Ok(value) => CliOutcome::value(value),
                    Err(error) => CliOutcome::error(error),
                };
                if let Some(policy) = policy.as_deref_mut() {
                    policy.after(&request, &mut outcome);
                }
                if outcome.exit_code == 0 {
                    match official_context(&request, &outcome.value).and_then(|context| {
                        context
                            .map(|context| pin_context(&mut pinned, &context, &instance))
                            .transpose()
                    }) {
                        Ok(_) => {}
                        Err(cause) => {
                            let cause = if let Some(operation) =
                                outcome.value.get("operation").and_then(Value::as_str)
                            {
                                cause.with_operation(operation.into())
                            } else {
                                cause
                            };
                            // This is a known binding observation, not uncertain
                            // execution. Keep its original query ID but report 6.
                            outcome.exit_code = if cause.code == "instance_changed" {
                                output::CONNECTION
                            } else {
                                output::error_exit_code(&cause)
                            };
                            error = Some(cause);
                        }
                    }
                }
                Ok(outcome)
            }) {
                Ok(outcome) => outcome,
                Err(error) => CliOutcome::error(error),
            }
        };
        let exit_code = outcome.exit_code;
        let mut entry = record(index, &step.id, dispatched, outcome, error);
        if let Some(policy) = policy.as_deref_mut() {
            policy.decorate(&mut entry);
        }
        // The native transport has already enforced MAX_RESULT_BYTES; reserve a
        // complete value before dispatch rather than truncating known results.
        used = used.saturating_add(encoded_size(&entry, usize::MAX).unwrap_or(usize::MAX));
        results.push(entry);
        if exit_code != 0 {
            return finish(
                "stopped",
                Some(&instance),
                Some(total),
                index,
                Some((index, &step.id)),
                results,
                exit_code,
                None,
            );
        }
    }
    finish(
        "completed",
        Some(&instance),
        Some(total),
        total,
        None,
        results,
        0,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_editor_host::automation::protocol::HostKind;
    use std::ffi::OsString;

    fn envelope(steps: Vec<Value>) -> Value {
        json!({"schema_id":BATCH_SCHEMA_ID,"schema_version":1,"steps":steps})
    }
    fn read(id: &str) -> Value {
        json!({"id":id,"request":{"method":"state"}})
    }
    fn template(binding: Value) -> Value {
        json!({"id":"write","request":{"method":"save_all","expected_revision":0},"bind":binding})
    }
    fn reference(pointer: &str) -> Value {
        json!({"step":"read","pointer":pointer})
    }

    #[test]
    fn envelope_and_backward_reference_structure_fail_before_execution() {
        let valid = envelope(vec![
            read("read"),
            template(json!({"/expected_context":reference("/context")})),
        ]);
        assert!(parse_batch_value(valid.clone()).is_ok());
        for value in [
            json!({"steps":[]}),
            json!({"schema_id":BATCH_SCHEMA_ID,"schema_version":2,"steps":[read("read")]}),
            json!({"schema_id":BATCH_SCHEMA_ID,"schema_version":1,"steps":[read("read")],"extra":true}),
            envelope(vec![]),
            envelope((0..65).map(|n| read(&format!("s{n}"))).collect()),
            envelope(vec![read("same"), read("same")]),
            envelope(vec![read("1invalid")]),
            envelope(vec![
                template(json!({"/expected_context":{"step":"later","pointer":"/context"}})),
                read("later"),
            ]),
            envelope(vec![template(
                json!({"/expected_context":{"step":"write","pointer":"/context"}}),
            )]),
            envelope(vec![
                read("read"),
                template(
                    json!({"/expected_context":{"step":"read","pointer":"/context","default":{}}}),
                ),
            ]),
            envelope(vec![
                read("read"),
                template(json!({"/expected_context":reference("/bad~2escape")})),
            ]),
            envelope(vec![
                read("read"),
                template(json!({"/expected_context":reference("#/context")})),
            ]),
            envelope(vec![
                read("read"),
                template(json!({"/expected_context":reference(&format!("/{}","x".repeat(513)))})),
            ]),
        ] {
            assert!(parse_batch_value(value.clone()).is_err(), "{value}");
        }
    }

    #[test]
    fn destinations_never_overwrite_literals_context_fragments_or_request_methods() {
        for binding in [
            json!({"/expected_revision":reference("/revision")}),
            json!({"/method":reference("/method")}),
            json!({"":reference("/request")}),
            json!({"/expected_context/author_cursor":reference("/context/author_cursor")}),
            json!({"/unknown_parent/field":reference("/anything")}),
        ] {
            assert!(parse_batch_value(envelope(vec![read("read"), template(binding)])).is_err());
        }
        let checked = json!({"id":"write","request":{"method":"checked","request":{"method":"save_all","expected_revision":0}},"bind":{"/request":{"step":"read","pointer":"/request"},"/expected_context":{"step":"read","pointer":"/context"}}});
        assert!(parse_batch_value(envelope(vec![read("read"), checked])).is_err());
        let mut literal =
            json!({"domain":{"method":"ordinary data","expected_context":{"field":"literal"}}});
        let pointer = Pointer::parse("/domain/expected_context/new_field", true).unwrap();
        assert!(pointer.parent(&literal).is_ok());
        pointer.insert(&mut literal, json!(42)).unwrap();
        assert_eq!(literal["domain"]["method"], "ordinary data");
        assert_eq!(literal["domain"]["expected_context"]["field"], "literal");
    }

    #[test]
    fn weak_author_template_and_nonfinal_close_are_statically_rejected() {
        let weak = json!({"id":"weak","request":{"method":"apply"},"bind":{"/prepared":{"step":"read","pointer":"/prepared"}}});
        assert!(parse_batch_value(envelope(vec![read("read"), weak])).is_err());
        let close = json!({"id":"close","request":{"method":"session_close","expected_revision":0},"bind":{"/expected_context":{"step":"read","pointer":"/context"}}});
        assert!(
            parse_batch_value(envelope(vec![read("read"), close.clone(), read("after")])).is_err()
        );
        assert!(parse_batch_value(envelope(vec![read("read"), close])).is_ok());
    }

    #[test]
    fn references_are_bounded_before_copy_and_resolved_requests_keep_depth_limit() {
        let spec = parse_batch_value(envelope(vec![
            read("read"),
            template(json!({"/expected_context":reference("/source")})),
        ]))
        .unwrap();
        let oversized = json!({"value":{"source":"x".repeat(MAX_MESSAGE_BYTES)}});
        assert_eq!(
            materialize(&spec.steps[1], &[oversized]).unwrap_err().code,
            "invalid_request"
        );
        let mut deep = json!(0);
        for _ in 0..129 {
            deep = Value::Array(vec![deep]);
        }
        let source = json!({"value":{"source":deep}});
        assert_eq!(
            materialize(&spec.steps[1], &[source]).unwrap_err().code,
            "invalid_request"
        );
        assert!(
            Pointer::parse("/array/00", false)
                .unwrap()
                .read(&json!({"array":[0]}))
                .is_err()
        );
        assert_eq!(
            Pointer::parse("/a~1b/~0field", false)
                .unwrap()
                .read(&json!({"a/b":{"~field":7}}))
                .unwrap(),
            &json!(7)
        );
    }

    struct Fake {
        selected: usize,
        dispatched: usize,
    }
    impl Transport for Fake {
        fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
            panic!("no discovery loop")
        }
        fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
            self.selected += 1;
            Ok(Instance {
                schema_id: "cell.automation_instance".into(),
                protocol: 1,
                instance: "host".into(),
                pid: 1,
                started_unix_ms: 1,
                executable: "qa".into(),
                build: "qa".into(),
                socket: "unused".into(),
                host_kind: HostKind::Gui,
                project: None,
                writable: None,
            })
        }
        fn request(&mut self, _: &Instance, _: ReadRequest) -> cell_editor_host::automation::Reply {
            self.dispatched += 1;
            Ok(json!({"original":"complete value must remain intact"}))
        }
        fn wait_operation(
            &mut self,
            _: &Instance,
            _: &str,
            _: u64,
        ) -> cell_editor_host::automation::Reply {
            panic!("must not wait")
        }
    }
    #[test]
    fn full_next_result_is_reserved_before_dispatch_and_prefix_is_not_truncated() {
        let input =
            serde_json::to_vec(&envelope(vec![read("one"), read("two"), read("three")])).unwrap();
        let args =
            crate::args::parse(["batch", "--file", "-"].into_iter().map(OsString::from)).unwrap();
        let mut fake = Fake {
            selected: 0,
            dispatched: 0,
        };
        let limit = SUMMARY_RESERVE + MAX_RESULT_BYTES + STEP_RESERVE + 1;
        let outcome = run_with_budget(args, &mut input.as_slice(), &mut fake, limit);
        assert_eq!(outcome.exit_code, 1);
        assert_eq!(fake.selected, 1);
        assert_eq!(fake.dispatched, 1);
        assert_eq!(outcome.value["batch"]["successful_prefix"], 1);
        assert_eq!(
            outcome.value["batch"]["steps"][0]["value"]["original"],
            "complete value must remain intact"
        );
        assert_eq!(outcome.value["batch"]["steps"][1]["dispatched"], false);
        assert_eq!(outcome.value["batch"]["not_started"], 1);
        assert!(encoded_size(&outcome.value, limit).is_ok());
    }
}
