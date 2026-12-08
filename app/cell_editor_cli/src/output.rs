//! CLI presentation and process status. Host payloads are retained unchanged.
use cell_editor_host::automation::BridgeError;
use serde_json::{Value, json};
use std::io::{self, Write};

pub fn agent_intent(
    command: &crate::args::Command,
) -> cell_editor_host::automation::agent_protocol::AgentIntent {
    use crate::args::Command;
    use cell_editor_host::automation::agent_protocol::AgentIntent;
    match command {
        Command::AgentEditPlan
        | Command::CommandPrepare
        | Command::Import3dPrepare
        | Command::FunctionPackagePrepare
        | Command::ResourcePackagePrepare => AgentIntent::Prepare,
        Command::AgentEditApply { .. }
        | Command::CommandApply { .. }
        | Command::DocumentExecute
        | Command::Import3dGlb
        | Command::HistoryUndo
        | Command::HistoryRedo
        | Command::SessionDiscard
        | Command::RecoveryRestore => AgentIntent::Edit,
        Command::AgentSave
        | Command::ProjectSave
        | Command::ProjectSaveSettings
        | Command::DocumentSave => AgentIntent::Save,
        Command::AgentObserve
        | Command::AgentRunCheck
        | Command::OperationGet { .. }
        | Command::OperationWait { .. } => AgentIntent::Observe,
        Command::AgentEditCancel { .. } | Command::OperationAck { .. } => AgentIntent::Release,
        Command::Request
        | Command::RecoveryReconcile
        | Command::ProjectCreate
        | Command::ProjectRecoverCreation
        | Command::ProjectOpen => AgentIntent::Unknown,
        Command::Run { .. }
        | Command::RuntimeUi
        | Command::RuntimeDebug
        | Command::HeadlessGraphTrial
        | Command::FunctionPackageExecution { .. }
        | Command::Publish
        | Command::SessionClose
        | Command::Import3dCancel { .. }
        | Command::FunctionPackageCancel { .. }
        | Command::ResourcePackageCancel { .. } => AgentIntent::Control,
        _ => AgentIntent::Read,
    }
}

pub fn write_agent(
    outcome: &CliOutcome,
    intent: cell_editor_host::automation::agent_protocol::AgentIntent,
    writer: &mut impl Write,
) -> io::Result<()> {
    let reply = cell_editor_host::automation::agent_protocol::AgentReply::from_original(
        outcome.value.clone(),
        outcome.exit_code,
        intent,
    );
    serde_json::to_writer(&mut *writer, &reply)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

pub const SUCCESS: u8 = 0;
pub const FAILURE: u8 = 1;
pub const INVALID_INPUT: u8 = 2;
pub const DENIED: u8 = 3;
pub const CONFLICT: u8 = 4;
pub const UNSUPPORTED: u8 = 5;
pub const CONNECTION: u8 = 6;
pub const UNDETERMINED: u8 = 7;

#[derive(Clone, Debug)]
pub struct CliOutcome {
    pub value: Value,
    pub exit_code: u8,
}

impl CliOutcome {
    pub fn value(value: Value) -> Self {
        Self {
            exit_code: classify(&value),
            value,
        }
    }

    pub fn error(error: BridgeError) -> Self {
        Self {
            exit_code: error_exit_code(&error),
            value: json!({"error": error}),
        }
    }
}

pub fn error_exit_code(error: &BridgeError) -> u8 {
    if error.operation.is_some()
        && matches!(
            error.code.as_str(),
            "transport"
                | "storage_unavailable"
                | "instance_changed"
                | "instance_unavailable"
                | "offline"
                | "busy"
                | "result_too_large"
        )
    {
        return UNDETERMINED;
    }
    code_exit_code(&error.code)
}

fn code_exit_code(code: &str) -> u8 {
    match code {
        "invalid_request" | "invalid_arguments" | "invalid_json" | "input_too_large"
        | "invalid_locator" => INVALID_INPUT,
        "permission_denied" | "read_only" | "authentication_required" | "access_denied" => DENIED,
        "revision_conflict" | "conflict" | "path_conflict" | "lease_busy" | "external_conflict"
        | "external_change" | "unpublished_state" | "already_exists" => CONFLICT,
        "unsupported" | "unavailable_in_stage" => UNSUPPORTED,
        "transport"
        | "storage_unavailable"
        | "instance_changed"
        | "instance_unavailable"
        | "offline" => CONNECTION,
        "pending" | "unknown" | "outcome_expired" | "recovery_required" | "faulted_session" => {
            UNDETERMINED
        }
        _ => FAILURE,
    }
}

/// Inspect only the protocol's result/receipt fields, never arbitrary nested
/// author properties named `status` or `error` inside a query snapshot.
pub fn classify(value: &Value) -> u8 {
    if let Some(error) = value.get("error") {
        return serde_json::from_value::<BridgeError>(error.clone())
            .map(|error| error_exit_code(&error))
            .unwrap_or(FAILURE);
    }
    if let Some(receipt) = value.get("receipt") {
        return match receipt.get("state").and_then(Value::as_str) {
            Some("pending" | "unknown") => UNDETERMINED,
            Some("failed") => receipt
                .get("error")
                .and_then(|error| serde_json::from_value::<BridgeError>(error.clone()).ok())
                .map(|mut error| {
                    if error.operation.is_none() {
                        error.operation = value
                            .get("operation")
                            .and_then(Value::as_str)
                            .map(Into::into);
                    }
                    error_exit_code(&error)
                })
                .unwrap_or(FAILURE),
            Some("completed") => receipt
                .get("result")
                .map(result_exit_code)
                .unwrap_or(FAILURE),
            Some("payload_expired") => FAILURE,
            Some("acknowledged") => receipt
                .get("summary")
                .map(|summary| {
                    if summary["state"] == "failed" {
                        summary["code"]
                            .as_str()
                            .map(code_exit_code)
                            .unwrap_or(FAILURE)
                    } else {
                        result_exit_code(summary)
                    }
                })
                .unwrap_or(FAILURE),
            _ => FAILURE,
        };
    }
    result_exit_code(value)
}

fn result_exit_code(value: &Value) -> u8 {
    let result = value
        .get("command")
        .filter(|command| command.is_object())
        .unwrap_or(value);
    // A completed provider future can still report an indeterminate publication.
    // Match the Host's uncertainty rule before interpreting a rejected status.
    if result
        .get("diagnostics")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                matches!(
                    item.get("code").and_then(Value::as_str),
                    Some(
                        "unknown"
                            | "recovery_required"
                            | "faulted_session"
                            | "storage_unavailable"
                            | "transport"
                    )
                )
            })
        })
    {
        return UNDETERMINED;
    }
    // The Core outcome can be certain while its full wire body/Diff could not be
    // delivered. Preserve that proof, but do not report a complete success or
    // invent execution uncertainty that would encourage replaying the write.
    if value.get("result_body_omitted").and_then(Value::as_bool) == Some(true)
        || value.get("wire_error").and_then(Value::as_str) == Some("result_body_unavailable")
        || result.get("result_body_omitted").and_then(Value::as_bool) == Some(true)
        || result.get("wire_error").and_then(Value::as_str) == Some("result_body_unavailable")
    {
        return FAILURE;
    }
    match result.get("status").and_then(Value::as_str) {
        Some("rejected" | "failed" | "cancelled") => result
            .get("diagnostics")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("code"))
            .and_then(Value::as_str)
            .map(code_exit_code)
            .unwrap_or(FAILURE),
        Some("result_details_expired" | "payload_expired") => FAILURE,
        Some("outcome_expired") => UNDETERMINED,
        Some("conflict") => CONFLICT,
        Some("unsupported") => UNSUPPORTED,
        Some("pending" | "unknown" | "recovery_required" | "faulted_session") => UNDETERMINED,
        _ => SUCCESS,
    }
}

/// Reuse the registered Bridge reply envelope. Each JSON reply is one complete line;
/// foreground serving emits a sequence of lifecycle replies with this same envelope.
/// human output uses readable formatting without replacing any Host result fields.
pub fn write(outcome: &CliOutcome, json_output: bool, writer: &mut impl Write) -> io::Result<()> {
    write_formatted(outcome, json_output, false, writer)
}

/// Batch selects compact presentation explicitly; author fields never select a
/// renderer. Both presentations retain exactly the same original values.
pub fn write_formatted(
    outcome: &CliOutcome,
    json_output: bool,
    compact: bool,
    writer: &mut impl Write,
) -> io::Result<()> {
    if json_output {
        serde_json::to_writer(
            &mut *writer,
            &json!({"schema_id":"cell.automation_cli_reply","schema_version":1,"value":outcome.value}),
        )?;
        writer.write_all(b"\n")?;
    } else if let Some(help) = outcome.value.get("help").and_then(Value::as_str) {
        writer.write_all(help.as_bytes())?;
        if !help.ends_with('\n') {
            writer.write_all(b"\n")?;
        }
    } else if let Some(version) = outcome.value.get("version").and_then(Value::as_str) {
        writeln!(writer, "cell_editor_cli {version}")?;
    } else {
        if compact {
            serde_json::to_writer(&mut *writer, &outcome.value)?;
        } else {
            serde_json::to_writer_pretty(&mut *writer, &outcome.value)?;
        }
        writer.write_all(b"\n")?;
    }
    writer.flush()
}

#[cfg(test)]
mod batch_presentation_tests {
    use super::*;
    #[test]
    fn batch_compact_presentation_is_explicit_and_retains_the_original_value() {
        let outcome = CliOutcome::value(
            json!({"batch":{"status":"completed","steps":[{"value":{"original":{"nested":[1,2,3]}}}]}}),
        );
        let mut compact = Vec::new();
        write_formatted(&outcome, false, true, &mut compact).unwrap();
        assert_eq!(compact.iter().filter(|byte| **byte == b'\n').count(), 1);
        assert_eq!(
            serde_json::from_slice::<Value>(&compact).unwrap(),
            outcome.value
        );
        assert_eq!(
            compact.len(),
            serde_json::to_vec(&outcome.value).unwrap().len() + 1
        );
        let mut ordinary = Vec::new();
        write(&outcome, false, &mut ordinary).unwrap();
        assert!(
            ordinary.iter().filter(|byte| **byte == b'\n').count() > 1,
            "ordinary author property named batch cannot change presentation"
        );
        let mut envelope = Vec::new();
        write_formatted(&outcome, true, true, &mut envelope).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&envelope).unwrap()["value"],
            outcome.value
        );
    }
}

#[cfg(test)]
#[path = "output_result_lifecycle_tests.rs"]
mod output_result_lifecycle_tests;
