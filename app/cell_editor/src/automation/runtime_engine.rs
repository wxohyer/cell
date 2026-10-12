//! Runtime preflight runs off the GUI thread. Widgets are touched only by the Host callback.
use super::*;
impl Automation {
    pub(super) fn start_runtime(
        &mut self,
        intent: RuntimeIntent,
        request_id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        intent.validate()?;
        if self.receipts.contains_key(&request_id) || self.tombstones.contains_key(&request_id) {
            return Err(BridgeError::new(
                "already_submitted",
                "query the original operation; do not replay",
            )
            .with_operation(request_id));
        }
        if self.in_flight || ctx.busy || !self.lifecycle_pending.is_empty() {
            return Err(BridgeError::new(
                "busy",
                "Host has an active project operation",
            ));
        }
        if self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
            || self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.values().map(|r| r.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full",
            ));
        }
        let operation = intent.operation();
        if !(ctx.authorize)(operation, &[]) {
            return denied();
        }
        if intent.run().is_some_and(|run| {
            ctx.runtime_access
                .as_ref()
                .is_none_or(|access| access.run != run)
        }) {
            return Err(BridgeError::new(
                "stale_run",
                "the exact requested run has retired",
            ));
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "editor has no project"))?;
        let revision = cell_project::ProjectRevision::new(
            session
                .current_explorer_snapshot()
                .map_err(BridgeError::from)?
                .generation,
        );
        if matches!(intent,RuntimeIntent::Start{expected_revision,..} | RuntimeIntent::TestUi{expected_revision,..} if expected_revision!=revision)
        {
            return Err(BridgeError::new(
                "revision_conflict",
                "start requires the exact current project revision",
            ));
        }
        let access = ctx.runtime_access.clone();
        if access
            .as_ref()
            .is_some_and(|a| a.assets.is_empty() || a.assets.len() > 4096)
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "invalid frozen runtime closure",
            ));
        }
        let project = session.manifest().project_id;
        let generation = ctx.session_generation;
        let operation_context = cell_storage::OperationContext::default()
            .with_priority(cell_storage::OperationPriority::High);
        self.runtime_preflights.insert(
            request_id.clone(),
            (
                generation,
                access.as_ref().map(|access| access.run),
                project,
                operation_context.clone(),
            ),
        );
        self.receipts.insert(
            request_id.clone(),
            Receipt {
                bytes: 0,
                generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        if let RuntimeIntent::Debug { control } = &intent {
            self.private_debug_receipts.insert(
                request_id.clone(),
                PrivateDebugReceipt {
                    run: control.run(),
                    generation,
                    host_generation: control.lease().map(|lease| lease.host_generation),
                },
            );
        }
        self.in_flight = true;
        self.mutating = false; // Runtime effects never hold author writer/History busy.
        let (tx, wake, id, operation) = (
            self.tx.clone(),
            self.wake.clone(),
            request_id.clone(),
            operation.to_owned(),
        );
        std::thread::spawn(move || {
            let check = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pollster::block_on(async {
                    operation_context
                        .check(0)
                        .map_err(|error| BridgeError::new("cancelled", error.to_string()))?;
                    if let Some(access) = &access {
                        for asset in access
                            .assets
                            .iter()
                            .copied()
                            .collect::<std::collections::BTreeSet<_>>()
                        {
                            crate::run_input::read_with_backoff(&operation_context, || {
                                session.read_asset_metadata(project, asset, revision)
                            })
                            .await
                            .map_err(BridgeError::from)?;
                            operation_context.check(0).map_err(|error| {
                                BridgeError::new("cancelled", error.to_string())
                            })?;
                        }
                    } else if let RuntimeIntent::TestUi { asset, .. } = &intent {
                        crate::run_input::read_with_backoff(&operation_context, || {
                            session.read_asset_metadata(project, *asset, revision)
                        })
                        .await
                        .map_err(BridgeError::from)?;
                    } else {
                        // No live run. Query main policy and assignment via the formal authorized port.
                        let query = cell_project::ProjectEntrypointQuery {
                            project,
                            expected_revision: revision,
                            role: "main".into(),
                        };
                        crate::run_input::read_with_backoff(&operation_context, || {
                            session.query_entrypoint(query.clone())
                        })
                        .await
                        .map_err(BridgeError::from)?;
                    }
                    operation_context
                        .check(0)
                        .map_err(|error| BridgeError::new("cancelled", error.to_string()))?;
                    Ok(())
                })
            }))
            .unwrap_or_else(|_| {
                Err(BridgeError::new(
                    "internal",
                    "runtime authorization provider panicked",
                ))
            });
            let _ = tx.send(Completion {
                id,
                project,
                generation,
                operation,
                result: Finished::Runtime {
                    intent,
                    access,
                    expected_revision: revision,
                    check,
                },
            });
            wake();
        });
        Ok(
            json!({"operation":request_id,"receipt":OperationState::Pending,"session_generation":generation}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectLocator, ProjectStoreProvider,
    };
    #[test]
    fn runtime_preflight_uses_one_context_and_retirement_cancels_original_operation() {
        let (_temp, session, mut app) = fixture();
        let generation = 0;
        let id = uuid::Uuid::new_v4().to_string();
        let revision = cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        );
        app.start_runtime(
            RuntimeIntent::Start {
                debug: false,
                expected_revision: revision,
            },
            id.clone(),
            &context(&session, generation, None),
        )
        .unwrap();
        let token = app.runtime_preflights[&id].3.cancellation.clone();
        app.pump(context(&session, 1, None), &mut |_| {
            panic!("retired preflight must not call Host or restart")
        });
        assert!(token.is_cancelled());
        drain(&mut app, &session, 1, None, &mut |_| {
            panic!("cancelled preflight must not perform an effect")
        });
        assert!(!app.runtime_preflights.contains_key(&id));
        assert!(
            matches!(&app.receipts[&id].state,OperationState::Failed{error} if matches!(error.code.as_str(),"cancelled"|"instance_changed"))
        );
        assert_eq!(app.receipts[&id].generation, generation);
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            revision.value()
        );
    }
    #[test]
    fn runtime_preflight_retired_run_cancels_without_cancelling_other_contexts() {
        let (_temp, session, mut app) = fixture();
        let mut ids = SystemIdGenerator;
        let old = ids.generate();
        let current = ids.generate();
        let retired = cell_storage::OperationContext::default();
        let active = cell_storage::OperationContext::default();
        app.runtime_preflights.insert(
            "old".into(),
            (0, Some(old), session.manifest().project_id, retired.clone()),
        );
        app.runtime_preflights.insert(
            "current".into(),
            (
                0,
                Some(current),
                session.manifest().project_id,
                active.clone(),
            ),
        );
        app.pump(
            context(
                &session,
                0,
                Some(RuntimeAccess {
                    run: current,
                    assets: vec![],
                }),
            ),
            &mut |_| panic!("metadata retirement must not execute Host"),
        );
        assert!(retired.cancellation.is_cancelled());
        assert!(!active.cancellation.is_cancelled());
    }
    fn fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation) {
        let tmp = tempfile::tempdir().unwrap();
        let session = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(tmp.path().join("state"))
                .create_project(ProjectCreateRequest {
                    name: "Runtime protocol".into(),
                    locator: Some(ProjectLocator::DesktopPath(tmp.path().join("Runtime.cell"))),
                }),
        )
        .unwrap();
        (tmp, session, Automation::start(Arc::new(|| {})).unwrap())
    }
    fn context(
        session: &ProjectSessionHandle,
        generation: u64,
        access: Option<RuntimeAccess>,
    ) -> HostContext<'_> {
        HostContext {
            session: Some(session.clone()),
            session_generation: generation,
            state: json!({}),
            busy: false,
            runtime_access: access,
            authorize: &|_, _| true,
        }
    }
    fn drain(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        generation: u64,
        access: Option<RuntimeAccess>,
        callback: &mut dyn FnMut(ViewIntent) -> Reply,
    ) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.in_flight {
            app.pump(context(session, generation, access.clone()), callback);
            assert!(Instant::now() < deadline, "runtime preflight timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    #[test]
    fn start_receipt_stays_pending_until_real_host_installation_then_ack() {
        let (_tmp, session, mut app) = fixture();
        let revision = cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        );
        let id = uuid::Uuid::new_v4().to_string();
        app.start_runtime(
            RuntimeIntent::Start {
                debug: false,
                expected_revision: revision,
            },
            id.clone(),
            &context(&session, 0, None),
        )
        .unwrap();
        let mut starts = 0;
        drain(&mut app, &session, 0, None, &mut |intent| match intent {
            ViewIntent::Runtime { control, .. }
                if matches!(*control, RuntimeIntent::Start { .. }) =>
            {
                starts += 1;
                Ok(json!({"runtime_pending":true,"sequence":7}))
            }
            ViewIntent::RuntimePoll { sequence: 7 } => Ok(json!({"runtime_pending":true})),
            _ => panic!("unexpected hook"),
        });
        assert_eq!(starts, 1);
        assert!(matches!(app.receipts[&id].state, OperationState::Pending));
        assert!(app.acknowledge(&id, 0).is_err());
        assert_eq!(
            app.start_runtime(
                RuntimeIntent::Start {
                    debug: false,
                    expected_revision: revision
                },
                id.clone(),
                &context(&session, 0, None)
            )
            .unwrap_err()
            .code,
            "already_submitted"
        );
        app.pump(context(&session, 0, None), &mut |_| {
            Err(BridgeError::new("busy", "temporary read contention"))
        });
        assert!(matches!(app.receipts[&id].state, OperationState::Pending));
        assert_eq!(app.runtime_pending[&id], (0, 7));
        app.pump(context(&session, 0, None), &mut |intent| {
            assert!(matches!(intent, ViewIntent::RuntimePoll { sequence: 7 }));
            Ok(json!({"state":"running"}))
        });
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Completed { .. }
        ));
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            revision.value(),
            "runtime changes must not alter author history"
        );
        app.acknowledge(&id, 0).unwrap();
        app.acknowledge(&id, 0).unwrap();
    }
    #[test]
    fn closure_preflight_failure_never_calls_runtime_host() {
        let (_tmp, session, mut app) = fixture();
        let run = SystemIdGenerator.generate();
        pollster::block_on(session.execute_command(
            cell_project::ProjectCommand::CreateAsset {
                parent: cell_project::ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Authorized.bin".into(),
                kind: db::AssetKind::Binary,
            },
            "runtime authorization fixture".into(),
        ))
        .unwrap();
        let known = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .assets[0]
            .asset;
        let access = Some(RuntimeAccess {
            run,
            assets: vec![known, SystemIdGenerator.generate()],
        });
        let id = uuid::Uuid::new_v4().to_string();
        app.start_runtime(
            RuntimeIntent::Observe { run: Some(run) },
            id.clone(),
            &context(&session, 0, access.clone()),
        )
        .unwrap();
        drain(&mut app, &session, 0, access, &mut |_| {
            panic!("unauthorized resource must not reach runtime")
        });
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Failed { .. }
        ));
    }
    #[test]
    fn replaced_run_and_revoked_write_grant_reject_before_execution() {
        let (_tmp, session, mut app) = fixture();
        let old = SystemIdGenerator.generate();
        let current = SystemIdGenerator.generate();
        let access = Some(RuntimeAccess {
            run: current,
            assets: vec![],
        });
        assert_eq!(
            app.start_runtime(
                RuntimeIntent::Pause { run: old },
                uuid::Uuid::new_v4().to_string(),
                &context(&session, 0, access)
            )
            .unwrap_err()
            .code,
            "stale_run"
        );
        let ctx = HostContext {
            authorize: &|operation, _| operation == "run.observe",
            ..context(&session, 0, None)
        };
        assert_eq!(
            app.start_runtime(
                RuntimeIntent::Start {
                    debug: false,
                    expected_revision: cell_project::ProjectRevision::new(0)
                },
                uuid::Uuid::new_v4().to_string(),
                &ctx
            )
            .unwrap_err()
            .code,
            "permission_denied"
        );
        assert!(!app.in_flight);
    }
    #[test]
    fn pending_start_project_generation_change_does_not_poll_or_disclose_old_result() {
        let (_tmp, session, mut app) = fixture();
        let id = uuid::Uuid::new_v4().to_string();
        app.runtime_pending.insert(id.clone(), (0, 12));
        app.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: 0,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        app.pump(context(&session, 1, None), &mut |_| {
            panic!("old run must not poll new host")
        });
        assert!(app.runtime_pending.is_empty());
        assert_eq!(app.receipts[&id].generation, 0);
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Failed { .. }
        ));
        assert!(app.acknowledge(&id, 1).is_err());
    }
}
