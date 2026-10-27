//! CLI presentation and process status. Host payloads are retained unchanged.
use cell_editor::automation::BridgeError;
use serde_json::{Value, json};
use std::io::{self, Write};

pub fn agent_intent(
    command: &crate::args::Command,
) -> cell_editor::automation::agent_protocol::AgentIntent {
    use crate::args::Command;
    use cell_editor::automation::agent_protocol::AgentIntent;
    match command {
        Command::AgentEditPlan
        | Command::CommandPrepare
        | Command::Import3dPrepare
        | Command::FunctionPackagePrepare
        | Command::ResourcePackagePrepare => AgentIntent::Prepare,
        Command::AgentEditApply { .. }
        | Command::CommandApply { .. }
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
        | Command::ProjectOpen
        | Command::ProjectFormat => AgentIntent::Unknown,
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
    intent: cell_editor::automation::agent_protocol::AgentIntent,
    writer: &mut impl Write,
) -> io::Result<()> {
    let mut reply = cell_editor::automation::agent_protocol::AgentReply::from_original(
        outcome.value.clone(),
        outcome.exit_code,
        intent,
    );
    apply_format_agent_evidence(&mut reply);
    serde_json::to_writer(&mut *writer, &reply)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Interpret only this product lifecycle result, retaining the original body and
/// exit code. A well-formed typed proof is required before claiming publication.
fn apply_format_agent_evidence(reply: &mut cell_editor::automation::agent_protocol::AgentReply) {
    use cell_editor::automation::agent_protocol::{
        AgentCompletion, AgentDelivery, AgentEffect, AgentIntent, AgentNextAction,
    };
    use cell_editor::project_lifecycle_service::{
        FORMAT_MIGRATION_RESULT_SCHEMA, FormatMigrationAction,
    };
    use cell_project::{
        ProjectCommandId, ProjectFormatMigrationDirection, ProjectFormatMigrationPlan,
        ProjectFormatMigrationProof, ProjectFormatMigrationState,
    };
    let value = &reply.result;
    if value["schema_id"] != FORMAT_MIGRATION_RESULT_SCHEMA || value["schema_version"] != 1 {
        return;
    }
    let Ok(action) = serde_json::from_value::<FormatMigrationAction>(value["action"].clone())
    else {
        return;
    };
    let status = value["status"].as_str();
    let command = serde_json::from_value::<ProjectCommandId>(value["command_id"].clone()).ok();
    let proof = match action {
        FormatMigrationAction::Apply | FormatMigrationAction::Recover
            if status == Some("migrated") =>
        {
            serde_json::from_value::<ProjectFormatMigrationProof>(value["proof"].clone()).ok()
        }
        FormatMigrationAction::Query if status == Some("queried") && command.is_some() => {
            match serde_json::from_value::<ProjectFormatMigrationState>(value["migration"].clone())
            {
                Ok(ProjectFormatMigrationState::Settled(proof)) => Some(proof),
                Ok(ProjectFormatMigrationState::NotStarted) => {
                    reply.intent = AgentIntent::Observe;
                    reply.effect = AgentEffect::None;
                    reply.next_actions.clear();
                    return;
                }
                Ok(ProjectFormatMigrationState::Pending) => {
                    reply.intent = AgentIntent::Observe;
                    reply.completion = AgentCompletion::Pending;
                    reply.effect = AgentEffect::Unknown;
                    reply.delivery = AgentDelivery::Full;
                    reply.next_actions = vec![AgentNextAction::ObserveOriginal];
                    return;
                }
                Err(_) => None,
            }
        }
        _ => None,
    };
    if let Some(proof) = proof
        && proof.schema_version == 1
        && command == Some(proof.command_id)
        && (action != FormatMigrationAction::Apply
            || proof.direction == ProjectFormatMigrationDirection::Complete)
        && reply.exit_code == 0
    {
        reply.intent = if action == FormatMigrationAction::Query {
            AgentIntent::Observe
        } else {
            AgentIntent::Control
        };
        reply.completion = AgentCompletion::Succeeded;
        reply.effect = AgentEffect::Published;
        reply.delivery = AgentDelivery::Full;
        reply.durability["format_migration"] = json!({"terminal_confirmed":true,"command_id":proof.command_id,"project":proof.project_id,"direction":proof.direction,"manifest_hash":proof.manifest_hash,"head_hash":proof.head_hash});
        reply.next_actions.clear();
        return;
    }
    if matches!(
        action,
        FormatMigrationAction::Plan | FormatMigrationAction::Inspect
    ) {
        let valid = if status == Some("planned") {
            serde_json::from_value::<ProjectFormatMigrationPlan>(value["plan"].clone())
                .is_ok_and(|plan| Some(plan.command_id()) == command)
        } else if status == Some("inspected") {
            value["command_id"].is_null() || command.is_some()
        } else {
            status == Some("rejected")
        };
        if valid {
            reply.intent = AgentIntent::Read;
            reply.effect = AgentEffect::NotApplicable;
            reply.delivery = AgentDelivery::Full;
            reply.completion = if reply.exit_code == 0 {
                AgentCompletion::Succeeded
            } else {
                AgentCompletion::Failed
            };
            reply.next_actions.clear();
            return;
        }
    }
    reply.intent = if action == FormatMigrationAction::Query {
        AgentIntent::Observe
    } else {
        AgentIntent::Control
    };
    let rejected_with_unconfirmed_original = matches!(
        value["error"]["code"].as_str(),
        Some("lease_busy" | "conflict" | "storage_unavailable" | "transport" | "offline")
    );
    if status == Some("rejected")
        && action != FormatMigrationAction::Query
        && !rejected_with_unconfirmed_original
    {
        reply.effect = AgentEffect::None;
        reply.next_actions = if reply.exit_code == 4 || action == FormatMigrationAction::Recover {
            vec![AgentNextAction::ObserveOriginal]
        } else {
            Vec::new()
        };
    } else {
        // An uncertain query cannot prove the original migration was not applied.
        // Malformed/mismatched proof likewise remains unknown, never published.
        reply.effect = AgentEffect::Unknown;
        reply.next_actions = vec![AgentNextAction::ObserveOriginal];
        if matches!(status, Some("unknown" | "migrated" | "queried")) {
            reply.completion = AgentCompletion::Unknown;
        }
    }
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
    if value["schema_id"] == cell_editor::project_lifecycle_service::FORMAT_MIGRATION_RESULT_SCHEMA
        && value["schema_version"] == 1
    {
        use cell_editor::project_lifecycle_service::FormatMigrationAction;
        use cell_project::{
            ProjectCommandId, ProjectFormatMigrationDirection, ProjectFormatMigrationProof,
            ProjectFormatMigrationState,
        };
        let action = serde_json::from_value::<FormatMigrationAction>(value["action"].clone()).ok();
        let command = serde_json::from_value::<ProjectCommandId>(value["command_id"].clone()).ok();
        let confirms = |proof: &ProjectFormatMigrationProof| {
            proof.schema_version == 1
                && command == Some(proof.command_id)
                && (action != Some(FormatMigrationAction::Apply)
                    || proof.direction == ProjectFormatMigrationDirection::Complete)
        };
        if value["status"] == "migrated" {
            return if matches!(
                action,
                Some(FormatMigrationAction::Apply | FormatMigrationAction::Recover)
            ) && serde_json::from_value::<ProjectFormatMigrationProof>(
                value["proof"].clone(),
            )
            .is_ok_and(|proof| confirms(&proof))
            {
                SUCCESS
            } else {
                UNDETERMINED
            };
        }
        if value["status"] == "queried" {
            if action != Some(FormatMigrationAction::Query) || command.is_none() {
                return UNDETERMINED;
            }
            return match serde_json::from_value::<ProjectFormatMigrationState>(
                value["migration"].clone(),
            ) {
                Ok(ProjectFormatMigrationState::NotStarted) => SUCCESS,
                Ok(ProjectFormatMigrationState::Settled(proof)) if confirms(&proof) => SUCCESS,
                _ => UNDETERMINED,
            };
        }
    }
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
#[path = "p1_format_output_qa_tests.rs"]
mod p1_independent_qa;

#[cfg(test)]
#[path = "output_result_lifecycle_tests.rs"]
mod output_result_lifecycle_tests;
