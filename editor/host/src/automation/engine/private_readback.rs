//! Private cached results are authorized on every delivery, never by replaying a control.
use super::*;

async fn check_frozen_asset_closure<F, Fut>(
    assets: &[db::AssetId],
    context: &cell_storage::OperationContext,
    mut read: F,
) -> Result<(), cell_project::ProjectSessionPortError>
where
    F: FnMut(db::AssetId) -> Fut,
    Fut: std::future::Future<Output = Result<(), cell_project::ProjectSessionPortError>>,
{
    for asset in assets
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
    {
        crate::run_input::read_with_backoff(context, || read(asset)).await?;
    }
    Ok(())
}
impl Automation {
    pub(super) fn start_private_readback(
        &mut self,
        incoming: super::super::native::Incoming,
        ctx: &HostContext<'_>,
    ) {
        let Request::Operation { operation } = &incoming.envelope.request else {
            unreachable!()
        };
        let id = canonical_operation_id(operation);
        let setup = (|| {
            incoming.envelope.validate()?;
            if incoming.envelope.instance != self.instance().instance
                || uuid::Uuid::parse_str(&incoming.envelope.request_id).is_err()
            {
                return Err(BridgeError::new(
                    "invalid_request",
                    "private read request has a different transport identity",
                ));
            }
            if incoming.envelope.grant.as_deref() != Some(&self.grant) {
                return Err(BridgeError::new(
                    "authentication_required",
                    "attach grant missing or expired",
                ));
            }
            let header = *self
                .private_debug_receipts
                .get(&id)
                .ok_or_else(|| BridgeError::new("not_found", "private receipt retired"))?;
            if header.generation != ctx.session_generation {
                return Err(BridgeError::new(
                    "instance_changed",
                    "private receipt belongs to a retired project session",
                ));
            }
            if !(ctx.authorize)("run.debug.readback", &[]) {
                return Err(BridgeError::new(
                    "permission_denied",
                    "private-debug write grant is revoked",
                ));
            }
            if ctx.busy || self.in_flight || self.private_reads_in_flight >= 16 {
                return Err(BridgeError::new(
                    "busy",
                    "private receipt authorization is busy; original result remains accepted",
                ));
            }
            let access = ctx
                .runtime_access
                .clone()
                .filter(|access| access.run == header.run)
                .ok_or_else(|| BridgeError::new("stale_run", "private receipt Run has retired"))?;
            if access.assets.is_empty() || access.assets.len() > 4096 {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "private read requires the complete bounded frozen closure",
                ));
            }
            let session = ctx.session.clone().ok_or_else(|| {
                BridgeError::new("instance_changed", "private read project closed")
            })?;
            let revision = cell_project::ProjectRevision::new(
                session
                    .current_explorer_snapshot()
                    .map_err(BridgeError::from)?
                    .generation,
            );
            Ok((header, access, session, revision))
        })();
        let (header, access, session, revision) = match setup {
            Ok(value) => value,
            Err(error) => {
                let _ = incoming.response.send(Err(error.with_operation(id)));
                return;
            }
        };
        self.private_reads_in_flight += 1;
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let project = session.manifest().project_id;
        std::thread::spawn(move || {
            let check = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let read_context = cell_storage::OperationContext::default();
                pollster::block_on(check_frozen_asset_closure(
                    &access.assets,
                    &read_context,
                    |asset| {
                        let session = &session;
                        async move {
                            session
                                .read_asset_metadata(project, asset, revision)
                                .await
                                .map(|_| ())
                        }
                    },
                ))
                .map_err(BridgeError::from)
            }))
            .unwrap_or_else(|_| {
                Err(BridgeError::new(
                    "authorization_unavailable",
                    "private authorization failed; original result remains accepted",
                ))
            });
            let _ = tx.send(Completion {
                id,
                project,
                generation: header.generation,
                operation: "run.debug.readback".into(),
                result: Finished::PrivateReadback {
                    header,
                    response: incoming.response,
                    access,
                    expected_revision: revision,
                    check,
                },
            });
            wake();
        });
    }
    pub(super) fn finish_private_readback(
        &mut self,
        completion: Completion,
        ctx: &HostContext<'_>,
        view: &mut dyn FnMut(ViewIntent) -> Reply,
    ) {
        self.private_reads_in_flight = self.private_reads_in_flight.saturating_sub(1);
        let Finished::PrivateReadback {
            header,
            response,
            access,
            expected_revision,
            check,
        } = completion.result
        else {
            unreachable!()
        };
        let result=(||{
            check?;
            if ctx.busy||self.in_flight{return Err(BridgeError::new("busy","author operation postpones private delivery; original result remains accepted"))}
            if ctx.session_generation!=header.generation||ctx.runtime_access.as_ref()!=Some(&access){return Err(BridgeError::new("instance_changed","private receipt Run or source context has retired"))}
            if !(ctx.authorize)("run.debug.readback",&[]){return denied()}
            let session=ctx.session.as_ref().ok_or_else(||BridgeError::new("instance_changed","private read project closed"))?;
            if session.manifest().project_id!=completion.project||session.current_explorer_snapshot().map_err(BridgeError::from)?.generation!=expected_revision.value(){return Err(BridgeError::new("revision_conflict","permissions or author head changed during private authorization"))}
            let receipt=self.receipts.get(&completion.id);
            let host_generation=header.host_generation;
            view(ViewIntent::Runtime{operation:completion.id.clone(),control:Box::new(RuntimeIntent::Debug{control:super::super::DebugIntent::AuthorizeReadback{run:header.run,host_generation}})})?;
            match receipt {
                Some(receipt) if receipt.generation==header.generation=>Ok(json!({"operation":completion.id,"session_generation":header.generation,"receipt":receipt.state})),
                _=>Err(BridgeError::new("acknowledged","private receipt was released while authorization was pending; original control must not replay")),
            }
        })().map_err(|error|error.with_operation(completion.id));
        let _ = response.send(result);
    }
}

