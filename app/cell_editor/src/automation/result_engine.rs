//! Host result delivery owns only bounded observations, never Core execution facts.
use super::*;

#[cfg(feature = "memory-authoring-test")]
pub(super) struct ResultReadGuard {
    // A retired observation must not keep the original writer/session alive.
    session: std::sync::Weak<dyn cell_project::ProjectSessionPort + Send + Sync>,
    command_id: cell_project::ProjectCommandId,
}

impl Automation {
    /// TTL releases only a terminal body. The reserved UUID fact stays until this
    /// Host startup ends; a full registry applies admission backpressure.
    pub(super) fn expire_result_bodies(&mut self) {
        let expired: Vec<_> = self
            .receipts
            .iter()
            .filter(|(_, receipt)| {
                is_acknowledgeable(&receipt.state)
                    && receipt.changed.elapsed() >= Duration::from_secs(TOMBSTONE_TTL_SECONDS)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.retire_result_body(&id);
        }
    }

    fn retire_result_body(&mut self, operation: &str) {
        let Some(receipt) = self.receipts.remove(operation) else {
            return;
        };
        let mut summary = terminal_summary(&receipt.state);
        summary["result_body_omitted"] = json!(true);
        summary["complete_diff"] = json!(false);
        summary["retry_safe"] = json!(false);
        summary["wire_error"] = json!("result_body_unavailable");
        // terminal_summary reserves room for the fixed expiry markers.
        debug_assert!(encode_bounded(&summary, MAX_TOMBSTONE_SUMMARY_BYTES).is_ok());
        self.private_debug_receipts.remove(operation);
        self.private_editor_ui_receipts.remove(operation);
        self.tombstones.insert(
            operation.to_owned(),
            Tombstone {
                generation: receipt.generation,
                acknowledged: false,
                #[cfg(test)]
                terminal_at: receipt.changed,
                summary,
            },
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn retain_result_read_guard(
        &mut self,
        operation: &str,
        source: &SourceLease,
        result: &CompletedProjectOutcome,
    ) {
        let command_id = match result {
            CompletedProjectOutcome::SessionEdit(result)
                if matches!(
                    result.status,
                    cell_project::ProjectSessionEditStatus::AcceptedInSession
                        | cell_project::ProjectSessionEditStatus::ResultDetailsExpired
                ) =>
            {
                result.command_id
            }
            CompletedProjectOutcome::SessionSave(result)
                if matches!(
                    result.command.status,
                    cell_project::ProjectCommandStatus::Applied
                        | cell_project::ProjectCommandStatus::ResultDetailsExpired
                ) =>
            {
                result.command.command_id
            }
            _ => return,
        };
        self.result_read_guards.insert(
            operation.to_owned(),
            ResultReadGuard {
                session: Arc::downgrade(&source.session),
                command_id,
            },
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn authorize_cached_result(
        &mut self,
        operation: &str,
        ctx: &HostContext<'_>,
    ) -> Result<(), BridgeError> {
        let Some(guard) = self.result_read_guards.get(operation) else {
            return Ok(());
        };
        let session = guard.session.upgrade().ok_or_else(|| {
            BridgeError::new(
                "instance_changed",
                "original result Session has retired; do not replay",
            )
        })?;
        let generation = self
            .receipts
            .get(operation)
            .map(|receipt| receipt.generation)
            .or_else(|| self.tombstones.get(operation).map(|fact| fact.generation));
        if generation != Some(ctx.session_generation)
            || ctx
                .session
                .as_ref()
                .is_none_or(|current| !ProjectSessionHandle::ptr_eq(current, &session))
        {
            return Err(BridgeError::new(
                "instance_changed",
                "original result belongs to a retired Session; do not replay",
            ));
        }
        if !(ctx.authorize)("session.result", &[]) {
            return Err(BridgeError::new(
                "permission_denied",
                "current Host grant excludes original result reads",
            ));
        }
        let availability = session
            .command_result_availability(
                guard.command_id,
                &cell_storage::OperationContext::default(),
            )
            .map_err(BridgeError::from)?;
        match availability {
            cell_project::ProjectCommandResultAvailability::Available
            | cell_project::ProjectCommandResultAvailability::LegacySession => Ok(()),
            cell_project::ProjectCommandResultAvailability::Expired => {
                self.retire_result_body(operation);
                Ok(())
            }
            cell_project::ProjectCommandResultAvailability::Unknown => Err(BridgeError::new(
                "unknown",
                "original result read authority is unavailable; reconcile without replay",
            )),
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn query_original_result(
        &self,
        query: &cell_project::ProjectCommandResultQuery,
        ctx: &HostContext<'_>,
    ) -> Reply {
        if !(ctx.authorize)("session.result", &[]) {
            return denied();
        }
        let session = ctx
            .session
            .as_ref()
            .ok_or_else(|| BridgeError::new("not_found", "no bound original Session"))?;
        if session.manifest().project_id != query.project {
            return Err(BridgeError::new(
                "invalid_target",
                "result query belongs to another project",
            ));
        }
        let state = session
            .query_command_result(query, &cell_storage::OperationContext::default())
            .map_err(BridgeError::from)?;
        crate::automation::protocol::queried_command_result_wire(query, state)
    }
}
