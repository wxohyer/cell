//! Session lifecycle operations in the original Automation receipt and authority lane.
use super::*;





impl Automation {

    /// Terminal receipt is returned in this same response before ingress retirement.
    /// The Host callback only records intent; actual release follows all socket replies.
    pub(super) fn start_session_close(
        &mut self,
        id: String,
        expected_revision: cell_project::ProjectRevision,
        ctx: &HostContext<'_>,
        host: &mut dyn FnMut(ViewIntent) -> Reply,
    ) -> Reply {
        if self.instance().host_kind != HostKind::HeadlessSession {
            return Err(BridgeError::unsupported(
                "session close is not implemented by this Host",
            ));
        }
        if self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full",
            ));
        }
        let result = (|| {
            ctx.admission.check(OperationClass::SaveHistory)?;
            let close_requirements = Vec::new();
            if !(ctx.authorize)("session.close", &close_requirements) {
                return denied();
            }
            let session = ctx
                .session
                .as_ref()
                .ok_or_else(|| BridgeError::new("not_found", "Session is not bound"))?;
            let source = SourceLease::capture(session.clone(), ctx.session_generation)?;
            if expected_revision != source.published_revision {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "close revision differs from original context",
                ));
            }
            if self.in_flight || self.mutating || ctx.busy || !self.completed_results.is_empty() {
                return Err(BridgeError::new(
                    "busy",
                    "drain original author work before closing",
                ));
            }
            if self.has_unresolved_project_results() {
                return Err(BridgeError::new(
                    "unknown",
                    "original publication remains unresolved; reconcile before closing",
                ));
            }
            // Only this exact authorized close may retire known unused plans.
            let cleanup_queued = self
                .imports
                .values()
                .any(|lease| matches!(lease.status, import_engine::ImportStatus::Prepared));
            self.queue_prepared_import_cleanup();
            self.schedule_import_cleanup();
            if cleanup_queued {
                return Ok(
                    json!({"status":"failed","close_accepted":false,"cleanup_queued":true,"project":source.project,"context":source.context(&self.instance().instance),"diagnostics":[{"code":"busy","message":"original prepared import cleanup was queued; close was not accepted; explicitly close again after it drains"}],"retry_safe":false}),
                );
            }
            if self.in_flight {
                return Err(BridgeError::new(
                    "busy",
                    "original import cleanup is still running",
                ));
            }
            {
                let _ = host;
                Err(BridgeError::unsupported(
                    "full Session close proof is unavailable",
                ))
            }
        })();
        let state = terminal(result);
        let bytes = encode_bounded(&state, MAX_RESULT_BYTES)?.len();
        self.receipts.insert(
            id.clone(),
            Receipt {
                bytes,
                generation: ctx.session_generation,
                state: state.clone(),
                changed: Instant::now(),
            },
        );
        Ok(json!({"operation":id,"session_generation":ctx.session_generation,"receipt":state}))
    }

}

