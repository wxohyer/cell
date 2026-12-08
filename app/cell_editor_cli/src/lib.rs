//! GUI/session-connected and independent Cell Editor CLI.
//! Every raw/convenience request crosses the same strict typed facade.
pub mod agent;
pub mod agent_runtime;
pub mod args;
pub mod backend;
pub mod batch;
pub mod local;
mod local_document;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod output;
pub mod recipe;
pub mod workflow;

#[cfg(test)]
#[path = "tests/project_folders.rs"]
mod project_folders_tests;

use args::{CliArgs, Command, InputSource};
use backend::{ReadRequest, Transport};
use cell_editor_host::automation::{
    BridgeError, OperationState, Reply, Request, protocol::MAX_MESSAGE_BYTES,
};
use cell_editor_host::publication_delivery::NativeOutput;
use output::CliOutcome;
use serde_json::{Value, json};
use std::io::Read;

/// Execute parsed CLI arguments using a replaceable transport.
/// Input is decoded and rejected locally before instance discovery or attachment.
pub fn run_with_transport(
    args: CliArgs,
    stdin: &mut dyn Read,
    transport: &mut impl Transport,
) -> CliOutcome {
    if args.document_project && !matches!(args.command, Command::Help | Command::Version) {
        return run_local_document(&args, stdin).outcome;
    }
    if matches!(args.command, Command::AgentObserve | Command::AgentRunCheck) {
        return agent_runtime::run(args, stdin, transport);
    }
    if matches!(
        args.command,
        Command::AgentWorkflowValidate
            | Command::AgentWorkflowExplain
            | Command::AgentWorkflowRun
            | Command::AgentWorkflowRecover
    ) {
        return workflow::run(args, stdin, transport);
    }
    if matches!(args.command, Command::Batch) {
        return batch::run(args, stdin, transport);
    }
    if matches!(
        args.command,
        Command::AgentCapabilities
            | Command::AgentSchema
            | Command::AgentQuery
            | Command::AgentEditPlan
            | Command::AgentEditApply { .. }
            | Command::AgentEditCancel { .. }
            | Command::AgentSave
    ) {
        return match agent::run(&args, stdin, transport) {
            Ok(value) => CliOutcome::value(value),
            Err(error) => CliOutcome::error(error),
        };
    }
    match run(args, stdin, transport) {
        Ok(value) => CliOutcome::value(value),
        Err(error) => CliOutcome::error(error),
    }
}

pub struct LocalDocumentExecution {
    pub outcome: CliOutcome,
    delivery: Option<local_document::Delivery>,
}

impl LocalDocumentExecution {
    pub fn acknowledge_output(self) -> Result<(), BridgeError> {
        if let Some(delivery) = self.delivery {
            delivery.confirm()?;
        }
        Ok(())
    }
}

pub fn run_local_document(args: &CliArgs, stdin: &mut dyn Read) -> LocalDocumentExecution {
    let mut delivery = None;
    match local_document::run(args, stdin, &mut delivery) {
        Ok(value) => LocalDocumentExecution {
            outcome: CliOutcome::value(value),
            delivery,
        },
        Err(error) => LocalDocumentExecution {
            outcome: CliOutcome::error(error),
            delivery: None,
        },
    }
}

fn run(args: CliArgs, stdin: &mut dyn Read, transport: &mut impl Transport) -> Reply {
    if args.command.requires_runtime() {
        if !cfg!(feature = "runtime") {
            return Err(BridgeError::unsupported(
                "runtime commands require the optional CLI runtime feature; no body or project was opened",
            ));
        }
        require_runtime_target(&args, args.command == Command::HeadlessGraphTrial)?;
    }
    match args.command {
        Command::AgentContract => {
            let mut value = cell_editor_host::automation::agent_protocol::contract();
            value["workflow_inputs"] = workflow::contract();
            value["run_observation_inputs"] = agent_runtime::contract();
            return Ok(value);
        }
        Command::Help => return Ok(json!({"help": args::HELP})),
        Command::Version => return Ok(json!({"version": env!("CARGO_PKG_VERSION")})),
        Command::Instances => {
            return transport
                .instances()
                .map(|instances| json!({"instances": instances}));
        }
        Command::SessionList => {
            return transport
                .sessions()
                .map(|sessions| json!({"sessions": sessions}));
        }
        Command::RecipeInspect | Command::RecipeRender => {
            return Err(BridgeError::unsupported(
                "Recipe jobs require recipe::execute so the caller retains the original RenderFailure through output/drain",
            ));
        }
        Command::SessionServe => {
            return Err(BridgeError::unsupported(
                "session serve requires the native foreground process Host",
            ));
        }
        _ => {}
    }
    if args.timeout_ms > 30_000 {
        return Err(BridgeError::new(
            "invalid_request",
            "timeout must be in 0..=30000 milliseconds",
        ));
    }

    if args.command == Command::ProjectRecoverCreation && args.project.is_some() {
        let request =
            cell_editor_host::project_lifecycle_service::decode_creation_recovery_request(
                read_input(&args.input, stdin)?,
            )
            .map_err(|error| BridgeError::new("invalid_request", error))?;
        let target =
            cell_project::ProjectLocator::DesktopPath(args.project.clone().expect("closed target"));
        if request.context.target().locator != target {
            return Err(BridgeError::new(
                "invalid_request",
                "--project must equal the original recovery target locator",
            ));
        }
        return transport.local_recover_creation(request);
    }
    if args.command == Command::ProjectCreate && args.project.is_some() {
        require_empty_input(stdin)?;
        let name = args.name.clone().ok_or_else(|| {
            BridgeError::new("invalid_request", "standalone create requires --name NAME")
        })?;
        return transport.local_create_with_profile(name, args.creation_profile.clone());
    }
    if args.command == Command::ResourcePackageExport && args.project.is_some() {
        if args.source != args::ProjectSource::Saved {
            return Err(BridgeError::unsupported(
                "local package export supports CurrentSaved only",
            ));
        }
        if args.no_wait || args.timeout_ms != args::DEFAULT_TIMEOUT_MS {
            return Err(BridgeError::new(
                "invalid_request",
                "local package export has no cross-process wait controls",
            ));
        }
        let output = package_output(&args)?;
        let selection = decode_local_selection(read_input(&args.input, stdin)?)?;
        return transport.local_resource_export(selection, output);
    }
    if matches!(args.command, Command::Validate | Command::Publish) && args.project.is_some() {
        if args.source != args::ProjectSource::Saved {
            return Err(BridgeError::unsupported(
                "CurrentSaved publication does not accept the author source",
            ));
        }
        if !matches!(args.input, InputSource::Stdin) || args.no_wait {
            return Err(BridgeError::new(
                "invalid_request",
                "CurrentSaved publication accepts no file/context or async receipt controls",
            ));
        }
        require_empty_input(stdin)?;
        let output = publication_output(&args)?;
        return transport.local_publication(args.profile, output);
    }
    let (request, _operation, wait_only, get_only) = match &args.command {
        Command::Attach => (Request::Attach, None, false, false),
        Command::ProjectInfo => (Request::State, None, false, false),
        Command::Capabilities => (Request::Capabilities, None, false, false),
        Command::SessionStatus => (Request::SessionStatus, None, false, false),
        Command::RecoveryList => (Request::RecoveryCandidates, None, false, false),
        Command::ResourcePackageExport => {
            (decode_package_export(&args, stdin)?, None, false, false)
        }
        Command::Validate | Command::Publish => {
            (decode_publication_input(&args, stdin)?, None, false, false)
        }
        Command::OperationGet { operation } => {
            validate_operation(operation)?;
            (
                Request::Operation {
                    operation: operation.clone(),
                },
                Some(operation.clone()),
                false,
                true,
            )
        }
        Command::OperationAck { operation } => {
            validate_operation(operation)?;
            (
                Request::OperationAck {
                    operation: operation.clone(),
                },
                Some(operation.clone()),
                false,
                true,
            )
        }
        Command::OperationWait { operation } => {
            validate_operation(operation)?;
            (
                Request::Operation {
                    operation: operation.clone(),
                },
                Some(operation.clone()),
                true,
                false,
            )
        }
        command => {
            let request = if *command == Command::ProjectFolders {
                let mut value = read_input(&args.input, stdin)?;
                let query = value
                    .get_mut("query")
                    .and_then(Value::as_object_mut)
                    .ok_or_else(|| {
                        BridgeError::new(
                            "invalid_request",
                            "project folders requires a query object",
                        )
                    })?;
                if query.contains_key("source") {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "project folders selects source through --source; use request for an explicit source query",
                    ));
                }
                query.insert(
                    "source".into(),
                    json!(if args.source == args::ProjectSource::Saved {
                        "selected_saved"
                    } else {
                        "author"
                    }),
                );
                decode_value(command, value)?
            } else {
                decode_input(command, &args.input, stdin)?
            };
            let operation = match &request {
                Request::Operation { operation } => {
                    validate_operation(operation)?;
                    Some(operation.clone())
                }
                _ => None,
            };
            let get_only = operation.is_some();
            (request, operation, false, get_only)
        }
    };
    let request = ReadRequest::try_from(request)?;
    if args.project.is_some() {
        request.require_local_read()?;
    }
    validate_request_target(&args, request.as_request())?;
    let instance = select_target(&args, transport)
        .map_err(|error| retain_operation(error, request_operation_hint(request.as_request())))?;
    execute_request(
        &args, &instance, request, wait_only, get_only, transport, &mut false,
    )
}

fn require_empty_input(stdin: &mut dyn Read) -> Result<(), BridgeError> {
    let mut supplied = [0u8; 1];
    if stdin.read(&mut supplied).map_err(|error| {
        BridgeError::new(
            "invalid_request",
            format!("cannot inspect standalone input: {error}"),
        )
    })? != 0
    {
        return Err(BridgeError::new(
            "invalid_request",
            "this standalone operation accepts no JSON/body or historical source context",
        ));
    }
    Ok(())
}
fn validate_package_selection(
    selection: &[cell_project::ProjectEntryRef],
) -> Result<(), BridgeError> {
    if selection.is_empty() || selection.len() > cell_project::IMPORT_GRAPH_ASSETS {
        return Err(BridgeError::new(
            "invalid_request",
            "resource package selection requires 1..2048 exact entries",
        ));
    }
    Ok(())
}
fn decode_local_selection(value: Value) -> Result<Vec<cell_project::ProjectEntryRef>, BridgeError> {
    let object=value.as_object().filter(|object|object.len()==1 && object.contains_key("selection"))
        .ok_or_else(||BridgeError::new("invalid_request","CurrentSaved resource export input is exactly {selection:[...]}; historical/native source fields are unavailable"))?;
    let source = object.get("selection").unwrap();
    let count = source.as_array().map(Vec::len).ok_or_else(|| {
        BridgeError::new("invalid_request", "resource selection must be an array")
    })?;
    if count == 0 || count > cell_project::IMPORT_GRAPH_ASSETS {
        return Err(BridgeError::new(
            "invalid_request",
            "resource selection requires 1..2048 entries",
        ));
    }
    let selection: Vec<cell_project::ProjectEntryRef> = serde_json::from_value(source.clone())
        .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
    let encoded = serde_json::to_value(&selection)
        .map_err(|error| BridgeError::new("internal", error.to_string()))?;
    reject_unknown_keys(source, &encoded)?;
    validate_package_selection(&selection)?;
    Ok(selection)
}
fn package_output(
    args: &CliArgs,
) -> Result<cell_editor_host::resource_exchange_delivery::NativeOutput, BridgeError> {
    let path = args
        .output
        .as_ref()
        .and_then(|path| path.to_str())
        .ok_or_else(|| {
            BridgeError::new(
                "invalid_request",
                "package export requires lossless UTF-8 --output ABS.cellpack",
            )
        })?;
    let output = cell_editor_host::resource_exchange_delivery::NativeOutput {
        path: path.into(),
        overwrite: args.overwrite,
    };
    output
        .validate()
        .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
    Ok(output)
}
fn decode_package_export(args: &CliArgs, stdin: &mut dyn Read) -> Result<Request, BridgeError> {
    let output = package_output(args)?;
    let mut value = read_input(&args.input, stdin)?;
    let object = value.as_object_mut().ok_or_else(|| {
        BridgeError::new("invalid_request", "package export input must be an object")
    })?;
    if object.contains_key("method") || object.contains_key("output") {
        return Err(BridgeError::new(
            "invalid_request",
            "package export output comes from flags; input contains source/selection/context/revision only",
        ));
    }
    if !object.contains_key("expected_context") {
        return Err(BridgeError::new(
            "invalid_request",
            "package export requires the complete original expected_context",
        ));
    }
    object.insert("method".into(), json!("resource_package_export"));
    object.insert("output".into(), json!(output));
    decode_request_value(value)
}

fn publication_output(args: &CliArgs) -> Result<Option<NativeOutput>, BridgeError> {
    if args.command != Command::Publish {
        return Ok(None);
    }
    let path = args
        .output
        .as_ref()
        .and_then(|path| path.to_str())
        .ok_or_else(|| {
            BridgeError::new(
                "invalid_request",
                "publish requires an absolute lossless UTF-8 --output path",
            )
        })?;
    let output = NativeOutput {
        path: path.into(),
        overwrite: args.overwrite,
    };
    output
        .validate()
        .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
    Ok(Some(output))
}
fn decode_publication_input(args: &CliArgs, stdin: &mut dyn Read) -> Result<Request, BridgeError> {
    let output = publication_output(args)?;
    let mut value = read_input(&args.input, stdin)?;
    let object = value.as_object_mut().ok_or_else(|| {
        BridgeError::new(
            "invalid_request",
            "publication source input must be an object",
        )
    })?;
    if object.contains_key("method")
        || object.contains_key("profile")
        || object.contains_key("output")
    {
        return Err(BridgeError::new(
            "invalid_request",
            "named publication input contains source context/revision only; profile/output come from flags",
        ));
    }
    if !object.contains_key("expected_context") {
        return Err(BridgeError::new(
            "invalid_request",
            "connected publication requires the complete original expected_context",
        ));
    }
    object.insert(
        "method".into(),
        json!(if output.is_some() {
            "publish_saved"
        } else {
            "validate_saved"
        }),
    );
    object.insert("profile".into(), json!(args.profile));
    if let Some(output) = output {
        object.insert("output".into(), json!(output));
    }
    decode_request_value(value)
}

pub(crate) fn select_target(
    args: &CliArgs,
    transport: &mut impl Transport,
) -> Result<cell_editor_host::automation::Instance, BridgeError> {
    match args.session.as_deref() {
        Some(session) => transport.select_session(session),
        None => transport.select_instance(args.instance.as_deref()),
    }
}

pub(crate) fn require_runtime_target(args: &CliArgs, trial: bool) -> Result<(), BridgeError> {
    if args.project.is_some() || (args.instance.is_none() && args.session.is_none()) {
        return Err(BridgeError::unsupported(
            "runtime requires an explicit existing --instance or --session; --project remains read-only",
        ));
    }
    if trial && args.session.is_none() {
        return Err(BridgeError::unsupported(
            "headless_graph_trial requires an explicit --session; GUI trial context is unavailable",
        ));
    }
    Ok(())
}
fn is_headless_trial(request: &Request) -> bool {
    matches!(request, Request::HeadlessGraphTrial { .. })
        || matches!(request, Request::Checked { request, .. } if matches!(request.as_ref(), Request::HeadlessGraphTrial { .. }))
}
fn validate_request_target(args: &CliArgs, request: &Request) -> Result<(), BridgeError> {
    let inner = match request {
        Request::Checked { request, .. } => request.as_ref(),
        request => request,
    };
    if matches!(
        inner,
        Request::Runtime { .. }
            | Request::HeadlessGraphTrial { .. }
            | Request::FunctionPackageExecution { .. }
    ) {
        if !cfg!(feature = "runtime") {
            return Err(BridgeError::unsupported("runtime facade is disabled"));
        }
        require_runtime_target(args, is_headless_trial(request))?;
    }
    Ok(())
}

pub(crate) fn request_operation_hint(request: &Request) -> Option<&str> {
    match request {
        Request::Operation { operation } | Request::OperationAck { operation } => Some(operation),
        Request::Checked { request, .. } => match request.as_ref() {
            Request::RecoveryReconcile { operation } => Some(operation),
            _ => None,
        },
        _ => None,
    }
}

/// The one request/receipt execution path shared by ordinary and batch commands.
/// `dispatched` records only the requested operation, not capability negotiation.
pub(crate) fn execute_request(
    args: &CliArgs,
    instance: &cell_editor_host::automation::Instance,
    request: ReadRequest,
    wait_only: bool,
    get_only: bool,
    transport: &mut impl Transport,
    dispatched: &mut bool,
) -> Reply {
    validate_request_target(args, request.as_request())?;
    if is_headless_trial(request.as_request())
        && instance.host_kind != cell_editor_host::automation::HostKind::HeadlessSession
    {
        return Err(BridgeError::unsupported(
            "headless_graph_trial requires an actual Headless Host; no GUI context fallback is available",
        ));
    }
    let ack_only = matches!(request.as_request(), Request::OperationAck { .. });
    let changes_project = matches!(request.as_request(), Request::Project { .. });
    let operation = match request.as_request() {
        Request::Operation { operation } | Request::OperationAck { operation } => {
            Some(operation.clone())
        }
        _ => None,
    };
    let error_operation = request_operation_hint(request.as_request()).map(str::to_owned);
    let error_operation = error_operation.as_deref();
    if request.requires_checked_host() {
        // This is capability negotiation only. The supplied source baseline is
        // never read again or replaced by a client-side "latest" snapshot.
        let capability = transport
            .checked_host_capabilities(
                instance,
                args.command.is_agent() || args.command == Command::AgentWorkflowRun,
            )
            .map_err(|error| retain_operation(error, error_operation))?;
        if capability
            .get("strict_author_context")
            .and_then(Value::as_bool)
            != Some(true)
            || capability
                .get("checked_request_method")
                .and_then(Value::as_str)
                != Some("checked")
        {
            return Err(retain_operation(
                BridgeError::unsupported(
                    "the selected Host does not declare the strict checked author context contract; no author request was sent",
                ),
                error_operation,
            ));
        }
        if let Request::Checked { request, .. } = request.as_request() {
            if let Request::Runtime {
                intent:
                    intent @ (cell_editor_host::automation::RuntimeIntent::Start { .. }
                    | cell_editor_host::automation::RuntimeIntent::TestUi { .. }),
            } = request.as_ref()
            {
                if !capability["optional_checked_runtime"]
                    .as_array()
                    .is_some_and(|items| {
                        items.iter().any(|v| v.as_str() == Some(intent.operation()))
                    })
                {
                    return Err(BridgeError::unsupported(
                        "Host does not declare exact checked runtime source; no start request sent",
                    ));
                }
            }
        }
    }
    if wait_only {
        *dispatched = true;
        return transport
            .wait_operation_across_generations(
                instance,
                operation.as_deref().expect("operation wait"),
                args.timeout_ms,
            )
            .map_err(|error| retain_operation(error, operation.as_deref()))
            .and_then(|value| {
                bind_operation(value, operation.as_deref().expect("operation wait"))
            });
    }
    *dispatched = true;
    let value = transport
        .request(instance, request)
        .map_err(|error| retain_operation(error, error_operation))?;
    if ack_only {
        return bind_acknowledgement(value, operation.as_deref().expect("ack operation"));
    }
    let value = match operation.as_deref() {
        Some(operation) => bind_operation(value, operation)?,
        None => value,
    };
    if value.get("receipt").is_some() {
        let operation = value
            .get("operation")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                BridgeError::new(
                    "unknown",
                    "Host returned a receipt without an operation ID; no request was replayed",
                )
            })?;
        validate_operation(operation).map_err(|_| {
            BridgeError::new(
                "unknown",
                "Host returned an invalid operation ID; no request was replayed",
            )
        })?;
        validate_receipt(&value, operation)?;
    }
    if get_only || args.no_wait || value["receipt"]["state"] != "pending" {
        return Ok(value);
    }
    let operation = value
        .get("operation")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            BridgeError::new(
                "unknown",
                "Host returned Pending without an operation ID; no request was replayed",
            )
        })?;
    validate_operation(operation).map_err(|_| {
        BridgeError::new(
            "unknown",
            "Host returned an invalid operation ID; no request was replayed",
        )
    })?;
    let receipt = if changes_project {
        transport.wait_operation_across_generations(instance, operation, args.timeout_ms)
    } else {
        transport.wait_operation(instance, operation, args.timeout_ms)
    };
    receipt
        .map_err(|error| error.with_operation(operation.into()))
        .and_then(|value| bind_operation(value, operation))
}

fn retain_operation(error: BridgeError, operation: Option<&str>) -> BridgeError {
    match operation {
        Some(operation) => error.with_operation(operation.into()),
        None => error,
    }
}

fn bind_acknowledgement(value: Value, operation: &str) -> Reply {
    let valid = value.as_object().is_some_and(|object| {
        object.len() == 3
            && object.get("operation").and_then(Value::as_str) == Some(operation)
            && object.get("acknowledged").and_then(Value::as_bool) == Some(true)
            && object
                .get("session_generation")
                .and_then(Value::as_u64)
                .is_some()
    });
    if !valid {
        return Err(BridgeError::new("unknown", "Host returned an incomplete or different acknowledgement; retain the original operation and do not replay its write")
            .with_operation(operation.into()));
    }
    Ok(value)
}

fn bind_operation(mut value: Value, operation: &str) -> Reply {
    let object = value.as_object_mut().ok_or_else(|| {
        BridgeError::new("unknown", "Host returned an invalid operation response")
            .with_operation(operation.into())
    })?;
    if let Some(actual) = object.get("operation")
        && actual.as_str() != Some(operation)
    {
        return Err(BridgeError::new(
            "unknown",
            "Host returned a different operation; query the original ID",
        )
        .with_operation(operation.into()));
    }
    object
        .entry("operation")
        .or_insert_with(|| json!(operation));
    validate_receipt(&value, operation)?;
    Ok(value)
}

fn validate_receipt(value: &Value, operation: &str) -> Result<(), BridgeError> {
    let receipt = value.get("receipt").cloned().ok_or_else(|| {
        BridgeError::new(
            "unknown",
            "Host returned no receipt for the original operation",
        )
        .with_operation(operation.into())
    })?;
    serde_json::from_value::<OperationState>(receipt).map_err(|_| {
        BridgeError::new("unknown", "Host returned an invalid operation receipt")
            .with_operation(operation.into())
    })?;
    Ok(())
}

fn validate_operation(operation: &str) -> Result<(), BridgeError> {
    if operation.is_empty() || operation.len() > 128 {
        return Err(BridgeError::new(
            "invalid_request",
            "operation ID must contain 1..=128 bytes",
        ));
    }
    Ok(())
}

fn decode_input(
    command: &Command,
    source: &InputSource,
    stdin: &mut dyn Read,
) -> Result<Request, BridgeError> {
    decode_value(command, read_input(source, stdin)?)
}

pub(crate) fn read_input(source: &InputSource, stdin: &mut dyn Read) -> Result<Value, BridgeError> {
    read_input_or_empty(source, stdin, false)
}

fn read_input_or_empty(
    source: &InputSource,
    stdin: &mut dyn Read,
    allow_empty: bool,
) -> Result<Value, BridgeError> {
    let mut bytes = Vec::new();
    match source {
        InputSource::Stdin => stdin
            .take((MAX_MESSAGE_BYTES + 1) as u64)
            .read_to_end(&mut bytes),
        InputSource::File(path) => std::fs::File::open(path).and_then(|file| {
            file.take((MAX_MESSAGE_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
        }),
    }
    .map_err(|error| {
        BridgeError::new(
            "invalid_request",
            format!("cannot read request input: {error}"),
        )
    })?;
    if bytes.len() > MAX_MESSAGE_BYTES {
        return Err(BridgeError::new(
            "input_too_large",
            "request input exceeds the 4 MiB protocol budget",
        ));
    }
    if allow_empty && bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(json!({}));
    }
    cell_editor_host::automation::editor_ui_protocol::transport_json_value(&bytes).map_err(
        |error| {
            // A local syntax/depth budget is invalid CLI input. Host resource
            // budget errors retain their separate definite-failure meaning.
            if error.code == "budget_exceeded" {
                BridgeError::new("invalid_request", error.message)
            } else {
                error
            }
        },
    )
}

pub(crate) fn decode_request_value(value: Value) -> Result<Request, BridgeError> {
    decode_value(&Command::Request, value)
}

fn decode_value(command: &Command, mut value: Value) -> Result<Request, BridgeError> {
    if matches!(
        command,
        Command::Run { .. }
            | Command::RuntimeUi
            | Command::RuntimeDebug
            | Command::FunctionPackageExecution { .. }
    ) {
        return decode_runtime_input(command, value);
    }
    if matches!(
        command,
        Command::ProjectCreate | Command::ProjectRecoverCreation | Command::ProjectOpen
    ) {
        let object = value.as_object_mut().ok_or_else(|| {
            BridgeError::new(
                "invalid_request",
                "project lifecycle input must be an object",
            )
        })?;
        if object.contains_key("method") || object.contains_key("intent") {
            return Err(BridgeError::new(
                "invalid_request",
                "named project lifecycle input omits method/intent",
            ));
        }
        object.insert(
            "intent".into(),
            json!(if *command == Command::ProjectCreate {
                "create"
            } else if *command == Command::ProjectRecoverCreation {
                "recover_creation"
            } else {
                "open"
            }),
        );
        return decode_request_value(json!({"method":"project","intent":value}));
    }
    let object = value.as_object_mut().ok_or_else(|| {
        BridgeError::new("invalid_request", "request input must be a JSON object")
    })?;
    if !matches!(command, Command::Request) {
        if object.contains_key("method") {
            return Err(BridgeError::new(
                "invalid_request",
                "use the command body without method, or use request for a full Request",
            ));
        }
        if matches!(
            command,
            Command::CommandPrepare
                | Command::CommandApply { .. }
                | Command::ProjectSave
                | Command::ProjectSaveSettings
                | Command::SessionClose
                | Command::SessionDiscard
                | Command::RecoveryRestore
                | Command::RecoveryReconcile
                | Command::DocumentSave
                | Command::HistoryUndo
                | Command::HistoryRedo
                | Command::Import3dPrepare
                | Command::Import3dCancel { .. }
                | Command::FunctionPackagePrepare
                | Command::FunctionPackageCancel { .. }
                | Command::ResourcePackagePrepare
                | Command::ResourcePackageCancel { .. }
                | Command::HeadlessGraphTrial
        ) && !object.contains_key("expected_context")
        {
            return Err(BridgeError::new(
                "invalid_request",
                "author command input requires the complete original expected_context",
            ));
        }
        let method = match command {
            Command::HeadlessGraphTrial => "headless_graph_trial",
            Command::AssetList => "catalog",
            Command::ProjectSettings => "project_settings",
            Command::ProjectFolders => "project_folders_source",
            Command::FunctionPackageCatalog => "function_package_catalog",
            Command::Import3dPrepare => "import3d_prepare",
            Command::Import3dCancel { .. } => "import3d_cancel",
            Command::FunctionPackagePrepare => "function_package_prepare",
            Command::FunctionPackageCancel { .. } => "function_package_cancel",
            Command::ResourcePackagePrepare => "resource_package_prepare",
            Command::ResourcePackageCancel { .. } => "resource_package_cancel",
            Command::DocumentQuery => "query",
            Command::DocumentDiscover => "discover",
            Command::Entrypoint => "entrypoint",
            Command::CommandPrepare => "prepare",
            Command::CommandApply { .. } => "apply",
            Command::ProjectSave => "save_all",
            Command::ProjectSaveSettings => "save_settings",
            Command::SessionClose => "session_close",
            Command::SessionDiscard => "discard_all",
            Command::RecoveryRestore => "recovery_restore",
            Command::RecoveryReconcile => "recovery_reconcile",
            Command::DocumentSave => "save_document",
            Command::HistoryUndo | Command::HistoryRedo => "history",
            _ => {
                return Err(BridgeError::new(
                    "invalid_request",
                    "this command does not accept request input",
                ));
            }
        };
        object.insert("method".into(), json!(method));
        if let Command::CommandApply {
            prepared: Some(prepared),
        }
        | Command::Import3dCancel {
            prepared: Some(prepared),
        }
        | Command::FunctionPackageCancel {
            prepared: Some(prepared),
        }
        | Command::ResourcePackageCancel {
            prepared: Some(prepared),
        } = command
        {
            if object.contains_key("prepared") {
                return Err(BridgeError::new(
                    "invalid_request",
                    "supply prepared in either the command or JSON body, only once",
                ));
            }
            validate_handle(prepared)?;
            object.insert("prepared".into(), json!(prepared));
        }
        if matches!(command, Command::HistoryUndo | Command::HistoryRedo) {
            if object.contains_key("redo") {
                return Err(BridgeError::new(
                    "invalid_request",
                    "history undo/redo selects redo; omit it from the JSON body",
                ));
            }
            object.insert(
                "redo".into(),
                json!(matches!(command, Command::HistoryRedo)),
            );
        }
    }
    // The shared protocol helper owns checked decoding. Normalizing the flat
    // convenience body here only supplies its transport envelope; every caller
    // context field remains exactly as read, with no fallback to live state.
    let inner = if value["method"] == "checked" {
        &value["request"]
    } else {
        &value
    };
    let optional_checked_start = inner["method"] == "runtime"
        && matches!(
            inner["intent"]["intent"].as_str(),
            Some("start" | "test_ui")
        );
    if matches!(
        inner["method"].as_str(),
        Some("runtime" | "function_package_execution")
    ) && (value["method"] == "checked" || value.get("expected_context").is_some())
        && !optional_checked_start
    {
        return Err(BridgeError::new(
            "invalid_request",
            "runtime and execution permission requests use original run/source leases, without expected_context or Checked wrappers",
        ));
    }
    let request = cell_editor_host::automation::protocol::checked_request_value(value.clone())?;
    normalize_checked_shape(&mut value);
    ReadRequest::try_from(request.clone())?;
    if let Request::Operation { operation } | Request::OperationAck { operation } = &request {
        validate_operation(operation)?;
    }
    if let Request::Project { intent } = &request {
        intent.validate()?;
    }
    if let Request::Runtime { intent } = &request {
        intent.validate()?;
    }
    if let Request::Checked { request, .. } = &request {
        if let Request::Runtime { intent } = request.as_ref() {
            intent.validate()?;
        }
    }
    if let Request::FunctionPackageExecution { intent } = &request {
        intent
            .validate()
            .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
    }
    if let Request::Checked { request: inner, .. } = &request {
        match inner.as_ref() {
            Request::Apply { prepared }
            | Request::Import3dCancel { prepared }
            | Request::FunctionPackageCancel { prepared }
            | Request::ResourcePackageCancel { prepared } => validate_handle(prepared)?,
            Request::Import3dPrepare {
                path,
                destination,
                label,
                ..
            } => cell_editor_host::automation::import_protocol::validate_source(
                path,
                destination,
                label,
            )?,
            Request::FunctionPackagePrepare {
                path,
                destination,
                resource_path,
                display_name,
                ..
            } => cell_editor_host::automation::import_protocol::validate_function_source(
                path,
                destination,
                resource_path,
                display_name,
            )?,
            Request::ResourcePackagePrepare {
                path, destination, ..
            } => cell_editor_host::automation::import_protocol::validate_resource_package_source(
                path,
                destination,
            )?,
            Request::ResourcePackageExport {
                output, selection, ..
            } => {
                validate_package_selection(selection)?;
                output
                    .validate()
                    .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
            }
            Request::RecoveryReconcile { operation } => validate_operation(operation)?,
            Request::PublishSaved { output, .. } => {
                output
                    .validate()
                    .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
            }
            Request::RecoveryRestore { candidate } => {
                candidate.validate().map_err(|error| {
                    if error.code == "budget_exceeded" {
                        BridgeError::new("invalid_request", error.message)
                    } else {
                        error
                    }
                })?;
            }
            _ => {}
        }
    }
    // Some existing DTOs and internally tagged unit variants ignore unknown
    // fields. Derive the accepted key shape from the shared Request codec,
    // rather than duplicating its author schema in this client. Compare only
    // supplied object keys: optional omissions, nulls and set normalization are
    // still governed by that codec, including the complete typed author context.
    let encoded = serde_json::to_value(&request)
        .map_err(|error| BridgeError::new("internal", error.to_string()))?;
    reject_unknown_keys(&value, &encoded)?;
    Ok(request)
}

fn decode_runtime_input(command: &Command, mut value: Value) -> Result<Request, BridgeError> {
    if !cfg!(feature = "runtime") {
        return Err(BridgeError::unsupported("runtime facade is disabled"));
    }
    let object = value
        .as_object_mut()
        .ok_or_else(|| BridgeError::new("invalid_request", "runtime input must be an object"))?;
    if object.contains_key("method") {
        return Err(BridgeError::new(
            "invalid_request",
            "named runtime input omits method",
        ));
    }
    if object.contains_key("expected_context") {
        return Err(BridgeError::new(
            "invalid_request",
            "original runtime/execution controls do not accept expected_context; retain exact run/source leases",
        ));
    }
    let wire = match command {
        Command::RuntimeUi => {
            // The original RuntimeIntent codec validates every owner/object/grant.
            let intent = object.remove("intent").ok_or_else(|| {
                BridgeError::new(
                    "invalid_request",
                    "runtime ui requires the original intent object",
                )
            })?;
            if !object.is_empty() {
                return Err(BridgeError::new(
                    "invalid_request",
                    "runtime ui only accepts intent",
                ));
            }
            json!({"method":"runtime","intent":intent})
        }
        Command::Run { .. } | Command::RuntimeDebug => {
            if object.contains_key("intent") {
                return Err(BridgeError::new(
                    "invalid_request",
                    "named run/debug input omits intent",
                ));
            }
            let intent = match command {
                Command::Run { action } => action.wire_intent(),
                _ => "debug",
            };
            object.insert("intent".into(), json!(intent));
            json!({"method":"runtime","intent":value})
        }
        Command::FunctionPackageExecution { grant } => {
            if object.contains_key("action") {
                return Err(BridgeError::new(
                    "invalid_request",
                    "named execution permission input omits action",
                ));
            }
            object.insert(
                "action".into(),
                json!(if *grant { "grant" } else { "revoke" }),
            );
            json!({"method":"function_package_execution","intent":value})
        }
        _ => unreachable!(),
    };
    let request = decode_request_value(wire)?;
    if matches!(command, Command::RuntimeUi) {
        use cell_editor_host::automation::RuntimeIntent;
        if !matches!(
            &request,
            Request::Runtime {
                intent: RuntimeIntent::UiObserve { .. }
                    | RuntimeIntent::UiPerform { .. }
                    | RuntimeIntent::Interfaces { .. }
                    | RuntimeIntent::RevokeDiagnostics { .. }
                    | RuntimeIntent::RevokeUiValue { .. }
                    | RuntimeIntent::RevokeSceneAnimator { .. }
                    | RuntimeIntent::RevokePublicNumber { .. }
            }
        ) {
            return Err(BridgeError::unsupported(
                "runtime ui admits only original UI/interface/revoke controls",
            ));
        }
    }
    Ok(request)
}

fn validate_handle(prepared: &str) -> Result<(), BridgeError> {
    if prepared.is_empty() || prepared.len() > 128 {
        return Err(BridgeError::new(
            "invalid_request",
            "prepared handle must contain 1..=128 bytes",
        ));
    }
    Ok(())
}

fn normalize_checked_shape(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if object.get("method").and_then(Value::as_str) == Some("checked") {
        return;
    }
    if let Some(expected_context) = object.remove("expected_context") {
        let request = std::mem::replace(value, Value::Null);
        *value =
            json!({"method": "checked", "expected_context": expected_context, "request": request});
    }
}

fn reject_unknown_keys(input: &Value, encoded: &Value) -> Result<(), BridgeError> {
    match (input, encoded) {
        (Value::Object(input), Value::Object(encoded)) => {
            for (key, value) in input {
                let known = encoded.get(key).ok_or_else(|| {
                    BridgeError::new("invalid_request", format!("unknown request field: {key}"))
                })?;
                reject_unknown_keys(value, known)?;
            }
        }
        (Value::Array(input), Value::Array(encoded)) => {
            for (value, known) in input.iter().zip(encoded) {
                reject_unknown_keys(value, known)?;
            }
        }
        (Value::Object(_) | Value::Array(_), _) | (_, Value::Object(_) | Value::Array(_)) => {
            return Err(BridgeError::new(
                "invalid_request",
                "request container shape does not match the Host request schema",
            ));
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod checked_input_tests {
    use super::*;

    fn context() -> Value {
        json!({
            "host_startup": "observed-startup",
            "session_generation": 4,
            "project": "project:01a13a2a-0917-75e0-9d36-729bae92ca15",
            "published_revision": 12,
            "author_cursor": null
        })
    }

    fn decode(command: Command, input: Value) -> Result<Request, BridgeError> {
        let bytes = serde_json::to_vec(&input).unwrap();
        decode_input(&command, &InputSource::Stdin, &mut bytes.as_slice())
    }

    #[test]
    fn flat_and_enveloped_inputs_preserve_exact_observed_context() {
        let context = context();
        let flat = decode(
            Command::Request,
            json!({"method": "apply", "prepared": "opaque-plan", "expected_context": context}),
        )
        .unwrap();
        let enveloped = decode(Command::Request, json!({"method": "checked", "expected_context": context, "request": {"method": "apply", "prepared": "opaque-plan"}})).unwrap();
        let named = decode(
            Command::CommandApply {
                prepared: Some("opaque-plan".into()),
            },
            json!({"expected_context": context}),
        )
        .unwrap();
        let encoded = serde_json::to_value(flat).unwrap();
        assert_eq!(encoded, serde_json::to_value(enveloped).unwrap());
        assert_eq!(encoded, serde_json::to_value(named).unwrap());
        assert_eq!(encoded["expected_context"], context);
    }

    #[test]
    fn context_cannot_omit_fields_or_accept_wrong_types_or_nested_extras() {
        let baseline = context();
        for field in [
            "host_startup",
            "session_generation",
            "project",
            "published_revision",
            "author_cursor",
        ] {
            let mut incomplete = baseline.clone();
            incomplete.as_object_mut().unwrap().remove(field);
            let error = decode(
                Command::ProjectSave,
                json!({"expected_revision": 12, "expected_context": incomplete}),
            )
            .unwrap_err();
            assert_eq!(error.code, "invalid_request", "missing {field}");
        }
        for context in [
            json!({"host_startup": "observed-startup", "session_generation": "4", "project": baseline["project"], "published_revision":12, "author_cursor":null}),
            json!({"host_startup": "observed-startup", "session_generation": 4, "project": baseline["project"], "published_revision":12, "author_cursor":{"session":"projectedit:01a13a2a-0917-75e0-9d36-729bae92ca15", "seq":0, "extra":true}}),
        ] {
            assert_eq!(
                decode(
                    Command::ProjectSave,
                    json!({"expected_revision": 12, "expected_context": context})
                )
                .unwrap_err()
                .code,
                "invalid_request"
            );
        }
    }

    #[test]
    fn convenience_commands_never_fill_missing_baselines_or_override_handle() {
        for input in [
            json!({}),
            json!({"expected_revision": 12}),
            json!({"expected_context":context()}),
        ] {
            assert_eq!(
                decode(Command::ProjectSave, input).unwrap_err().code,
                "invalid_request"
            );
        }
        assert_eq!(
            decode(
                Command::CommandApply {
                    prepared: Some("original".into())
                },
                json!({"prepared":"replacement", "expected_context":context()})
            )
            .unwrap_err()
            .code,
            "invalid_request"
        );
        assert_eq!(
            decode(
                Command::HistoryUndo,
                json!({"redo":true,"expected_revision":12,"expected_context":context()})
            )
            .unwrap_err()
            .code,
            "invalid_request"
        );
    }

    #[test]
    fn legacy_and_wrapped_non_author_requests_never_cross_checked_facade() {
        for input in [
            json!({"method":"apply", "prepared":"opaque-plan"}),
            json!({"method":"checked", "expected_context":context(), "request":{"method":"state"}}),
            json!({"method":"checked", "expected_context":context(), "request":{"method":"checked", "expected_context":context(), "request":{"method":"apply", "prepared":"opaque-plan"}}}),
        ] {
            assert_eq!(
                decode(Command::Request, input).unwrap_err().code,
                "unsupported"
            );
        }
    }

    fn selected_candidate() -> Value {
        let head = db::BlobId::for_bytes(b"selected-head");
        let raw = "01a13a2a-0917-75e0-9d36-729bae92ca15";
        json!({
            "session":format!("projectedit:{raw}"), "base_head":head,
            "paths":[format!("project://.cell/recovery/{raw}/{}/1-2.rec", head.hex())],
            "first_seq":1, "last_seq":2, "trailing_bytes":0,
            "base_matches_current_head":true,
        })
    }

    #[test]
    fn c4b_checked_bodies_are_exact_and_do_not_fill_any_source_field() {
        for (command, method) in [
            (Command::ProjectSaveSettings, "save_settings"),
            (Command::SessionClose, "session_close"),
            (Command::SessionDiscard, "discard_all"),
        ] {
            let expected = json!({"method":"checked", "expected_context":context(), "request":{"method":method,"expected_revision":12}});
            let parsed = decode(
                command.clone(),
                json!({"expected_context":context(),"expected_revision":12}),
            )
            .unwrap();
            assert_eq!(serde_json::to_value(parsed).unwrap(), expected);
            for input in [
                json!({}),
                json!({"expected_revision":12}),
                json!({"expected_context":context()}),
                json!({"expected_revision":12,"expected_context":context(),"save":true}),
                json!({"method":method,"expected_revision":12,"expected_context":context()}),
            ] {
                assert_eq!(
                    decode(command.clone(), input).unwrap_err().code,
                    "invalid_request"
                );
            }
        }
    }

    #[test]
    fn recovery_input_requires_explicit_complete_candidate_or_original_operation() {
        let candidate = selected_candidate();
        let restored = decode(
            Command::RecoveryRestore,
            json!({"expected_context":context(),"candidate":candidate}),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(restored).unwrap(),
            json!({"method":"checked","expected_context":context(),"request":{"method":"recovery_restore","candidate":candidate}})
        );
        for field in [
            "session",
            "base_head",
            "paths",
            "first_seq",
            "last_seq",
            "trailing_bytes",
            "base_matches_current_head",
        ] {
            let mut missing = candidate.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert_eq!(
                decode(
                    Command::RecoveryRestore,
                    json!({"expected_context":context(),"candidate":missing})
                )
                .unwrap_err()
                .code,
                "invalid_request",
                "missing {field}"
            );
        }
        for paths in [
            json!([]),
            json!([candidate["paths"][0].clone(), candidate["paths"][0].clone()]),
            json!(["project://.cell/recovery/other/1-2.rec"]),
            json!(["user://.cell/recovery/other/1-2.rec"]),
            json!(["/Volumes/App/codex/untrusted.rec"]),
        ] {
            let mut invalid = candidate.clone();
            invalid["paths"] = paths;
            assert_eq!(
                decode(
                    Command::RecoveryRestore,
                    json!({"expected_context":context(),"candidate":invalid})
                )
                .unwrap_err()
                .code,
                "invalid_request"
            );
        }
        let mut extra = candidate.clone();
        extra["newest"] = json!(true);
        for input in [
            json!({"expected_context":context()}),
            json!({"expected_context":context(),"candidate":extra}),
            json!({"expected_context":context(),"candidate":candidate,"latest":true}),
            json!({"expected_context":context(),"candidate":candidate,"expected_revision":12}),
        ] {
            assert_eq!(
                decode(Command::RecoveryRestore, input).unwrap_err().code,
                "invalid_request"
            );
        }
        for input in [
            json!({"expected_context":context()}),
            json!({"expected_context":context(),"operation":""}),
            json!({"expected_context":context(),"operation":"x".repeat(129)}),
            json!({"expected_context":context(),"operation":"original","candidate":candidate}),
        ] {
            assert_eq!(
                decode(Command::RecoveryReconcile, input).unwrap_err().code,
                "invalid_request"
            );
        }
        let reconciled = decode(
            Command::RecoveryReconcile,
            json!({"expected_context":context(),"operation":"original-restore"}),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(reconciled).unwrap(),
            json!({"method":"checked","expected_context":context(),"request":{"method":"recovery_reconcile","operation":"original-restore"}})
        );
    }
}
