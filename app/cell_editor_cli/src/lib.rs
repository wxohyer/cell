//! The C1 read-only Cell Editor CLI. This client never opens a project or starts
//! a Host, and every raw or convenience request crosses the same closed whitelist.
pub mod args;
pub mod backend;
pub mod output;

use args::{CliArgs, Command, InputSource};
use backend::{ReadRequest, Transport};
use cell_editor::automation::{
    BridgeError, OperationState, Reply, Request, protocol::MAX_MESSAGE_BYTES,
};
use output::CliOutcome;
use serde_json::{Value, json};
use std::io::Read;

/// Execute parsed CLI arguments using a replaceable read-only transport.
/// Input is decoded and rejected locally before instance discovery or attachment.
pub fn run_with_transport(
    args: CliArgs,
    stdin: &mut dyn Read,
    transport: &mut impl Transport,
) -> CliOutcome {
    match run(args, stdin, transport) {
        Ok(value) => CliOutcome::value(value),
        Err(error) => CliOutcome::error(error),
    }
}

fn run(args: CliArgs, stdin: &mut dyn Read, transport: &mut impl Transport) -> Reply {
    match args.command {
        Command::Help => return Ok(json!({"help": args::HELP})),
        Command::Version => return Ok(json!({"version": env!("CARGO_PKG_VERSION")})),
        Command::Instances => {
            return transport
                .instances()
                .map(|instances| json!({"instances": instances}));
        }
        _ => {}
    }
    if args.timeout_ms > 30_000 {
        return Err(BridgeError::new(
            "invalid_request",
            "timeout must be in 0..=30000 milliseconds",
        ));
    }
    let (request, operation, wait_only, get_only) = match &args.command {
        Command::Attach => (Request::Attach, None, false, false),
        Command::ProjectInfo => (Request::State, None, false, false),
        Command::Capabilities => (Request::Capabilities, None, false, false),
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
            let request = decode_input(command, &args.input, stdin)?;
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
    let instance = transport
        .select_instance(args.instance.as_deref())
        .map_err(|error| retain_operation(error, operation.as_deref()))?;
    if wait_only {
        return transport
            .wait_operation(
                &instance,
                operation.as_deref().expect("operation wait"),
                args.timeout_ms,
            )
            .map_err(|error| retain_operation(error, operation.as_deref()))
            .and_then(|value| {
                bind_operation(value, operation.as_deref().expect("operation wait"))
            });
    }
    let value = transport
        .request(&instance, request)
        .map_err(|error| retain_operation(error, operation.as_deref()))?;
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
    transport
        .wait_operation(&instance, operation, args.timeout_ms)
        .map_err(|error| error.with_operation(operation.into()))
        .and_then(|value| bind_operation(value, operation))
}

fn retain_operation(error: BridgeError, operation: Option<&str>) -> BridgeError {
    match operation {
        Some(operation) => error.with_operation(operation.into()),
        None => error,
    }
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
    let mut value = cell_editor::automation::editor_ui_protocol::transport_json_value(&bytes)
        .map_err(|error| {
            // A local syntax/depth budget is invalid CLI input. Host resource
            // budget errors retain their separate definite-failure meaning.
            if error.code == "budget_exceeded" {
                BridgeError::new("invalid_request", error.message)
            } else {
                error
            }
        })?;
    let object = value.as_object_mut().ok_or_else(|| {
        BridgeError::new("invalid_request", "request input must be a JSON object")
    })?;
    if !matches!(command, Command::Request) {
        if object.contains_key("method") {
            return Err(BridgeError::new(
                "invalid_request",
                "use the query wrapper without method, or use the request command for a full Request",
            ));
        }
        let method = match command {
            Command::AssetList => "catalog",
            Command::DocumentQuery => "query",
            Command::DocumentDiscover => "discover",
            Command::Entrypoint => "entrypoint",
            _ => {
                return Err(BridgeError::new(
                    "invalid_request",
                    "this command does not accept request input",
                ));
            }
        };
        object.insert("method".into(), json!(method));
    }
    let request: Request = serde_json::from_value(value.clone()).map_err(|error| {
        BridgeError::new(
            "invalid_request",
            format!("input does not match the Host request schema: {error}"),
        )
    })?;
    ReadRequest::try_from(request.clone())?;
    // Some existing DTOs and internally tagged unit variants ignore unknown
    // fields. Derive the accepted key shape from the original C1 Request codec,
    // rather than duplicating its author schema in this client. Compare only
    // supplied object keys: optional omissions, nulls and set normalization are
    // still governed by that codec. All C1 input DTOs serialize their Option keys.
    let encoded = serde_json::to_value(&request)
        .map_err(|error| BridgeError::new("internal", error.to_string()))?;
    reject_unknown_keys(&value, &encoded)?;
    Ok(request)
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
