//! Operation receipts, tombstones, typed project outcomes, and shared admission helpers.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct PrivateDebugReceipt {
    pub(super) run: blueprint::RunId,
    pub(super) generation: u64,
    pub(super) host_generation: Option<u64>,
}

pub(super) struct UnacknowledgedDocumentResult {
    pub(super) source: std::sync::Weak<dyn cell_project::ProjectSessionPort + Send + Sync>,
    pub(super) result: cell_project::ProjectCommandResult,
}

pub(super) struct Receipt {
    pub(super) bytes: usize,
    pub(super) generation: u64,
    pub(super) state: OperationState,
    pub(super) changed: Instant,
}

pub(super) struct Tombstone {
    pub(super) generation: u64,
    pub(super) acknowledged: bool,
    #[cfg(test)]
    pub(super) terminal_at: Instant,
    pub(super) summary: Value,
}

/// Original identity and terminal result; Host must consume Applied even after switching views.
pub struct CompletedProjectResult {
    pub project: db::ProjectId,
    pub session_generation: u64,
    pub source: ProjectSessionHandle,
    pub result: CompletedProjectOutcome,
}

/// Typed Core receipts. Accepted author edits never claim durable Applied status.
pub enum CompletedProjectOutcome {
    Command(cell_project::ProjectCommandResult),
    DocumentEdit {
        command: cell_project::ProjectCommandResult,
        from: cell_project::ProjectEditCursor,
        to: cell_project::ProjectEditCursor,
        published_revision: cell_project::ProjectRevision,
    },
    #[cfg(feature = "memory-authoring-test")]
    SessionEdit(cell_project::ProjectSessionEditResult),
    #[cfg(feature = "memory-authoring-test")]
    SessionSave(cell_project::ProjectSessionSaveResult),
    #[cfg(feature = "memory-authoring-test")]
    SessionDiscard(cell_project::ProjectSessionDiscardResult),
    #[cfg(feature = "memory-authoring-test")]
    SessionRecovery {
        report: cell_project::session_recovery::RecoveryRestoreReport,
        expected_cursor: cell_project::ProjectEditCursor,
    },
}

impl CompletedProjectOutcome {
    pub(super) fn wire_value(&self) -> Result<Value, BridgeError> {
        if self.details_expired() {
            return Ok(self.bounded_known_proof());
        }
        let value = match self {
            Self::Command(result) => encode_bounded(result, MAX_RESULT_BYTES - 4096),
            Self::DocumentEdit {
                command,
                from,
                to,
                published_revision,
            } => {
                #[derive(serde::Serialize)]
                struct AcceptedEdit<'a> {
                    command_id: cell_project::ProjectCommandId,
                    status: cell_project::ProjectSessionEditStatus,
                    published_revision: cell_project::ProjectRevision,
                    from: cell_project::ProjectEditCursor,
                    to: cell_project::ProjectEditCursor,
                    changes: &'a [cell_project::ProjectChange],
                    history: cell_project::ProjectHistoryState,
                    diagnostics: &'a [cell_project::ProjectDiagnostic],
                }
                encode_bounded(
                    &AcceptedEdit {
                        command_id: command.command_id,
                        status: cell_project::ProjectSessionEditStatus::AcceptedInSession,
                        published_revision: *published_revision,
                        from: *from,
                        to: *to,
                        changes: &command.diff.changes,
                        history: command.history,
                        diagnostics: &command.diagnostics,
                    },
                    MAX_RESULT_BYTES - 4096,
                )
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionEdit(result) => encode_bounded(result, MAX_RESULT_BYTES - 4096),
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionSave(result) => encode_bounded(result, MAX_RESULT_BYTES - 4096),
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionDiscard(result) => encode_bounded(result, MAX_RESULT_BYTES - 4096),
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionRecovery {
                report,
                expected_cursor,
            } => encode_bounded(
                &session_engine::recovery_report_value(report, *expected_cursor),
                MAX_RESULT_BYTES - 4096,
            ),
        };
        Ok(value
            .and_then(|bytes| {
                serde_json::from_slice(&bytes)
                    .map_err(|_| BridgeError::new("internal", "receipt decode failed"))
            })
            .unwrap_or_else(|_| self.bounded_known_proof()))
    }

    fn details_expired(&self) -> bool {
        match self {
            Self::Command(result) => {
                result.status == cell_project::ProjectCommandStatus::ResultDetailsExpired
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionEdit(result) => {
                result.status == cell_project::ProjectSessionEditStatus::ResultDetailsExpired
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionSave(result) => {
                result.command.status == cell_project::ProjectCommandStatus::ResultDetailsExpired
            }
            _ => false,
        }
    }

    /// Preserve original Core certainty if the complete external body cannot be
    /// delivered. This is explicitly incomplete and never authorizes a replay.
    fn bounded_known_proof(&self) -> Value {
        fn diagnostics(items: &[cell_project::ProjectDiagnostic]) -> Value {
            if items.iter().any(|item| {
                matches!(
                    item.code,
                    cell_project::ProjectErrorCode::RecoveryRequired
                        | cell_project::ProjectErrorCode::FaultedSession
                )
            }) {
                json!([{"code":"recovery_required","message":"original Core publication remains unresolved"}])
            } else {
                json!([])
            }
        }
        fn command(result: &cell_project::ProjectCommandResult) -> Value {
            json!({"status":result.status,"command_id":result.command_id,"revision":result.revision,"diagnostics":diagnostics(&result.diagnostics)})
        }
        let mut proof = match self {
            Self::Command(result) => command(result),
            Self::DocumentEdit {
                command,
                from,
                to,
                published_revision,
            } => {
                json!({"status":command.status,"command_id":command.command_id,"published_revision":published_revision,"from":from,"to":to,"diagnostics":diagnostics(&command.diagnostics)})
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionEdit(result) => {
                json!({"status":result.status,"command_id":result.command_id,"published_revision":result.published_revision,"from":result.from,"to":result.to,"diagnostics":diagnostics(&result.diagnostics)})
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionSave(result) => {
                json!({"command":command(&result.command),"saved_through":result.saved_through})
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionDiscard(result) => {
                json!({"command":command(&result.command),"from":result.from,"to":result.to})
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionRecovery {
                report,
                expected_cursor,
            } => session_engine::recovery_report_value(report, *expected_cursor),
        };
        if self.details_expired() {
            // Core's expired status preserves execution certainty, but carries no
            // complete historical Diff. Only typed variants choose the effect.
            #[cfg(feature = "memory-authoring-test")]
            if matches!(self, Self::SessionEdit(_)) {
                proof["status"] = json!("accepted_in_session");
            } else if matches!(self, Self::SessionSave(_)) {
                proof["command"]["status"] = json!("applied");
            }
            proof["result_details_expired"] = json!(true);
        }
        let certain = is_acknowledgeable(&OperationState::Completed {
            result: proof.clone(),
        });
        let object = proof
            .as_object_mut()
            .expect("typed receipt proof is an object");
        object.insert("known_core_outcome".into(), json!(certain));
        object.insert("result_body_omitted".into(), json!(true));
        object.insert("complete_diff".into(), json!(false));
        object.insert("retry_safe".into(), json!(false));
        object.insert("wire_error".into(), json!("result_body_unavailable"));
        proof
    }
}

pub(super) fn canonical_operation_id(value: &str) -> String {
    uuid::Uuid::parse_str(value)
        .map(|id| id.to_string())
        .unwrap_or_else(|_| value.to_owned())
}

pub(super) fn is_uncertain_code(code: &str) -> bool {
    matches!(
        code,
        "unknown" | "recovery_required" | "faulted_session" | "storage_unavailable" | "transport"
    )
}

pub(super) fn is_acknowledgeable(state: &OperationState) -> bool {
    match state {
        OperationState::Completed { result } => {
            // A resolved future can still report an indeterminate durable write through
            // ProjectCommandResult::Rejected diagnostics. Completion alone is not certainty.
            let result = result
                .get("command")
                .filter(|command| command.is_object())
                .unwrap_or(result);
            !result
                .get("status")
                .and_then(Value::as_str)
                .is_some_and(is_uncertain_code)
                && !result
                    .get("diagnostics")
                    .and_then(Value::as_array)
                    .is_some_and(|items| {
                        items.iter().any(|item| {
                            item.get("code")
                                .and_then(Value::as_str)
                                .is_some_and(is_uncertain_code)
                        })
                    })
        }
        OperationState::Failed { error } => !is_uncertain_code(&error.code),
        OperationState::Pending
        | OperationState::Unknown
        | OperationState::Acknowledged { .. }
        | OperationState::PayloadExpired { .. } => false,
    }
}

pub(super) fn terminal_summary(state: &OperationState) -> Value {
    match state {
        OperationState::Completed { result } => {
            let mut summary = json!({"state":"completed"});
            let omitted = result["result_body_omitted"] == true
                || result["command"]["result_body_omitted"] == true;
            if omitted {
                summary["result_body_omitted"] = json!(true);
                summary["complete_diff"] = json!(false);
                summary["retry_safe"] = json!(false);
                summary["wire_error"] = json!("result_body_unavailable");
            }
            if let Some(cursor) = result.get("saved_through").filter(|value| {
                serde_json::from_value::<cell_project::ProjectEditCursor>((*value).clone()).is_ok()
            }) {
                summary["saved_through"] = cursor.clone();
            }
            let result = result
                .get("command")
                .filter(|command| command.is_object())
                .unwrap_or(result);
            // Only bounded scalar command metadata, never query bodies, secrets or prepared handles.
            for key in ["command_id", "status", "revision", "published_revision"] {
                if let Some(value) = result
                    .get(key)
                    .filter(|v| v.is_u64() || v.as_str().is_some_and(|s| s.len() <= 128))
                {
                    summary[key] = value.clone();
                }
            }
            for key in ["from", "to"] {
                if let Some(value) = result.get(key).filter(|value| {
                    serde_json::from_value::<cell_project::ProjectEditCursor>((*value).clone())
                        .is_ok()
                }) {
                    summary[key] = value.clone();
                }
            }
            if let Some(command) = result
                .get("review")
                .and_then(|v| v.get("command_id"))
                .and_then(Value::as_str)
                .filter(|s| s.len() <= 128)
            {
                summary["command_id"] = json!(command);
            }
            if encode_bounded(&summary, MAX_TOMBSTONE_SUMMARY_BYTES - 192).is_err() {
                if omitted {
                    json!({"state":"completed","result_body_omitted":true,"complete_diff":false,"retry_safe":false,"wire_error":"result_body_unavailable"})
                } else {
                    json!({"state":"completed"})
                }
            } else {
                summary
            }
        }
        OperationState::Failed { error } => {
            json!({"state":"failed","code":error.code.chars().take(64).filter(|ch|ch.is_ascii_alphanumeric()||*ch=='_').collect::<String>()})
        }
        _ => unreachable!("summary only for definite terminal states"),
    }
}

pub(super) fn denied() -> Reply {
    Err(BridgeError::new(
        "permission_denied",
        "operation is outside the Host-approved attach grant",
    ))
}

pub(super) fn terminal(reply: Reply) -> OperationState {
    match reply {
        Ok(result) => OperationState::Completed { result },
        Err(error) => OperationState::Failed { error },
    }
}

pub(super) fn require_runtime_delivery_project(
    expected: db::ProjectId,
    current: db::ProjectId,
) -> Result<(), BridgeError> {
    if expected != current {
        return Err(BridgeError::new(
            "instance_changed",
            "runtime authorization belongs to a retired project",
        ));
    }
    Ok(())
}

impl Automation {
    /// Enforce operation-ID uniqueness and receipt/tombstone capacity bounds in one place.
    pub(super) fn ensure_operation_slot(&self, operation_id: &str) -> Result<(), BridgeError> {
        if self.receipts.contains_key(operation_id) || self.tombstones.contains_key(operation_id) {
            return Err(BridgeError::new(
                "already_submitted",
                "query the original operation instead of replaying",
            )
            .with_operation(operation_id.to_owned()));
        }
        self.ensure_receipt_capacity()
    }

    pub(super) fn ensure_receipt_capacity(&self) -> Result<(), BridgeError> {
        if self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
            || self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.values().map(|v| v.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full; startup facts remain reserved after body retirement",
            ));
        }
        Ok(())
    }

    pub(super) fn ensure_idle_for_operation(
        &self,
        ctx: &HostContext<'_>,
    ) -> Result<(), BridgeError> {
        if self.in_flight || ctx.busy || !self.lifecycle_pending.is_empty() {
            return Err(BridgeError::new(
                "busy",
                "Host has an active project operation",
            ));
        }
        Ok(())
    }

    pub(super) fn insert_pending_receipt(&mut self, operation_id: String, generation: u64) {
        self.receipts.insert(
            operation_id,
            Receipt {
                bytes: 0,
                generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
    }

    pub(super) fn pending_reply(operation_id: &str, generation: u64) -> Reply {
        Ok(json!({
            "operation": operation_id,
            "receipt": OperationState::Pending,
            "session_generation": generation,
        }))
    }
}
