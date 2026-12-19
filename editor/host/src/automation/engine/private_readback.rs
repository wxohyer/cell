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

#[cfg(all(test, feature = "memory-first-authoring"))]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::ProjectStoreProvider;
    use cell_project::{ProjectSessionErrorCode, ProjectSessionPortError};
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    fn metadata_error(code: ProjectSessionErrorCode) -> ProjectSessionPortError {
        ProjectSessionPortError::new(code, "read asset metadata", "injected read result")
    }

    #[test]
    fn private_readback_retries_busy_at_first_and_later_asset_without_replaying_success() {
        let first = SystemIdGenerator.generate();
        let second = SystemIdGenerator.generate();
        let assets = [first, second];
        let ordered = assets
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>();
        let counts = RefCell::new(BTreeMap::new());
        let result = pollster::block_on(check_frozen_asset_closure(
            &assets,
            &cell_storage::OperationContext::default(),
            |asset| {
                let attempt = {
                    let mut counts = counts.borrow_mut();
                    let attempt = counts.entry(asset).or_insert(0);
                    *attempt += 1;
                    *attempt
                };
                std::future::ready(if attempt == 1 {
                    Err(metadata_error(ProjectSessionErrorCode::Busy))
                } else {
                    Ok(())
                })
            },
        ));
        assert!(result.is_ok());
        assert_eq!(
            counts.into_inner(),
            ordered.into_iter().map(|asset| (asset, 2)).collect()
        );
    }

    #[test]
    fn private_readback_permanent_busy_is_bounded_and_denial_is_not_retried() {
        let asset = SystemIdGenerator.generate();
        let context = cell_storage::OperationContext::default();
        let mut attempts = 0;
        let error = pollster::block_on(check_frozen_asset_closure(&[asset], &context, |_| {
            attempts += 1;
            std::future::ready(Err(metadata_error(ProjectSessionErrorCode::Busy)))
        }))
        .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::Busy);
        assert_eq!(attempts, 9);

        let mut denied_attempts = 0;
        let error = pollster::block_on(check_frozen_asset_closure(&[asset], &context, |_| {
            denied_attempts += 1;
            std::future::ready(Err(metadata_error(
                ProjectSessionErrorCode::PermissionDenied,
            )))
        }))
        .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::PermissionDenied);
        assert_eq!(denied_attempts, 1);
    }
    fn fixture() -> (
        tempfile::TempDir,
        ProjectSessionHandle,
        Automation,
        RuntimeAccess,
        String,
    ) {
        let tmp = tempfile::tempdir().unwrap();
        let session = pollster::block_on(
            cell_project::DesktopProjectStoreProvider::with_user_state_root(
                tmp.path().join("state"),
            )
            .create_project(cell_project::ProjectCreateRequest {
                name: "PrivateRead".into(),
                locator: Some(cell_project::ProjectLocator::DesktopPath(
                    tmp.path().join("PrivateRead.cell"),
                )),
            }),
        )
        .unwrap();
        pollster::block_on(session.execute_command(
            cell_project::ProjectCommand::CreateAsset {
                parent: cell_project::ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Source.bin".into(),
                kind: db::AssetKind::Binary,
            },
            "private read source".into(),
        ))
        .unwrap();
        let asset = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .assets[0]
            .asset;
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        let access = RuntimeAccess {
            run: SystemIdGenerator.generate(),
            assets: vec![asset],
        };
        let id = uuid::Uuid::new_v4().to_string();
        app.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 40,
                generation: 0,
                state: OperationState::Completed {
                    result: json!({"private_variables":[{"value":42}],"known":"accepted"}),
                },
                changed: Instant::now(),
            },
        );
        app.private_debug_receipts.insert(
            id.clone(),
            PrivateDebugReceipt {
                run: access.run,
                generation: 0,
                host_generation: Some(7),
            },
        );
        (tmp, session, app, access, id)
    }
    fn context<'a>(
        session: &ProjectSessionHandle,
        access: &RuntimeAccess,
        authorize: &'a dyn Fn(&str, &[AuthorizationRequirement]) -> bool,
    ) -> HostContext<'a> {
        HostContext {
            session: Some(session.clone()),
            session_generation: 0,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: Some(access.clone()),
            authorize,
        }
    }
    fn incoming(
        app: &Automation,
        id: &str,
    ) -> (
        super::super::super::native::Incoming,
        std::sync::mpsc::Receiver<Reply>,
    ) {
        let (response, receiver) = mpsc::sync_channel(1);
        (
            super::super::super::native::Incoming {
                envelope: Envelope {
                    schema_id: REQUEST_SCHEMA_ID.into(),
                    version: PROTOCOL_VERSION,
                    request_id: uuid::Uuid::new_v4().to_string(),
                    instance: app.instance().instance.clone(),
                    grant: Some(app.grant.clone()),
                    request: Request::Operation {
                        operation: id.into(),
                    },
                },
                response,
            },
            receiver,
        )
    }
    fn drain(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        access: &RuntimeAccess,
        allow: bool,
        view: &mut dyn FnMut(ViewIntent) -> Reply,
    ) {
        let authorize = |_: &str, _: &[AuthorizationRequirement]| allow;
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.private_reads_in_flight > 0 {
            app.pump(context(session, access, &authorize), view);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    #[test]
    fn revoked_write_grant_cannot_read_existing_private_payload_and_ack_does_not_cancel() {
        let (_tmp, session, mut app, access, id) = fixture();
        let (incoming, receiver) = incoming(&app, &id);
        app.start_private_readback(incoming, &context(&session, &access, &|_, _| false));
        assert_eq!(
            receiver.recv().unwrap().unwrap_err().code,
            "permission_denied"
        );
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Completed { .. }
        ));
        assert_eq!(app.private_reads_in_flight, 0);
        app.acknowledge(&id, 0).unwrap();
        assert!(!app.private_debug_receipts.contains_key(&id));
        assert!(
            app.tombstones[&id]
                .summary
                .to_string()
                .find("private_variables")
                .is_none()
        );
    }
    #[test]
    fn async_authorization_delivers_original_result_without_replaying_control_and_rechecks_grant() {
        let (_tmp, session, mut app, access, id) = fixture();
        let (request, receiver) = incoming(&app, &id);
        app.start_private_readback(request, &context(&session, &access, &|_, _| true));
        let mut probes = 0;
        drain(&mut app, &session, &access, true, &mut |intent| {
            assert!(matches!(
                intent,
                ViewIntent::Runtime {
                    control,
                    ..
                } if matches!(*control, RuntimeIntent::Debug {
                        control: super::super::super::DebugIntent::AuthorizeReadback {
                            host_generation: Some(7),
                            ..
                        }
                    })
            ));
            probes += 1;
            Ok(json!({"authorized":true}))
        });
        assert_eq!(probes, 1);
        assert_eq!(
            receiver.recv().unwrap().unwrap()["receipt"]["result"]["private_variables"][0]["value"],
            42
        );
        let (request, receiver) = incoming(&app, &id);
        app.start_private_readback(request, &context(&session, &access, &|_, _| true));
        drain(&mut app, &session, &access, false, &mut |_| {
            panic!("revoked grant must not probe or replay VM")
        });
        assert_eq!(
            receiver.recv().unwrap().unwrap_err().code,
            "permission_denied"
        );
        assert!(app.receipts.contains_key(&id));
    }
    #[test]
    fn closure_asset_permission_failure_never_discloses_cached_private_values() {
        let (_tmp, session, mut app, mut access, id) = fixture();
        access.assets.push(SystemIdGenerator.generate());
        let (request, receiver) = incoming(&app, &id);
        app.start_private_readback(request, &context(&session, &access, &|_, _| true));
        drain(&mut app, &session, &access, true, &mut |_| {
            panic!("unknown source cannot reach private probe")
        });
        assert!(receiver.recv().unwrap().is_err());
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Completed { .. }
        ));
    }

    #[test]
    fn retired_run_during_readback_cannot_disclose_or_replay_original_control() {
        let (_tmp, session, mut app, access, id) = fixture();
        let (request, receiver) = incoming(&app, &id);
        app.start_private_readback(request, &context(&session, &access, &|_, _| true));
        let retired = RuntimeAccess {
            run: SystemIdGenerator.generate(),
            assets: access.assets.clone(),
        };
        drain(&mut app, &session, &retired, true, &mut |_| {
            panic!("retired Run must not authorize or replay the original control")
        });
        assert_eq!(
            receiver.recv().unwrap().unwrap_err().code,
            "instance_changed"
        );
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Completed { .. }
        ));
    }
}
