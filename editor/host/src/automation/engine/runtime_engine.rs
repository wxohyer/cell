//! Runtime preflight runs off the GUI thread. Widgets are touched only by the Host callback.
use super::*;
impl Automation {
    pub(super) fn start_runtime(
        &mut self,
        intent: RuntimeIntent,
        request_id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        self.start_runtime_with_source(intent, request_id, ctx, None)
    }

    pub(super) fn start_runtime_with_source(
        &mut self,
        intent: RuntimeIntent,
        request_id: String,
        ctx: &HostContext<'_>,
        original_source: Option<SourceLease>,
    ) -> Reply {
        intent.validate()?;
        let freezes_author = matches!(
            intent,
            RuntimeIntent::Start { .. }
                | RuntimeIntent::TestUi { .. }
                | RuntimeIntent::HeadlessGraphTrial { .. }
        );
        if original_source.is_some() && !freezes_author {
            return Err(BridgeError::new(
                "invalid_request",
                "runtime controls cannot be bound to an author context",
            ));
        }
        if let Some(source) = &original_source {
            source.check(ctx)?;
        }
        if matches!(
            intent,
            RuntimeIntent::Start { .. }
                | RuntimeIntent::TestUi { .. }
                | RuntimeIntent::HeadlessGraphTrial { .. }
        ) {
            ctx.admission.check(OperationClass::AuthorFreeze)?;
        }
        self.ensure_operation_slot(&request_id)?;
        self.ensure_idle_for_operation(ctx)?;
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
        let revision = match &original_source {
            Some(source) => source.published_revision,
            None => cell_project::ProjectRevision::new(
                session
                    .current_explorer_snapshot()
                    .map_err(BridgeError::from)?
                    .generation,
            ),
        };
        if matches!(intent,RuntimeIntent::Start{expected_revision,..} | RuntimeIntent::TestUi{expected_revision,..} if expected_revision!=revision)
        {
            return Err(BridgeError::new(
                "revision_conflict",
                "start requires the exact current project revision",
            ));
        }
        if let RuntimeIntent::HeadlessGraphTrial { selection } = &intent {
            if selection.project != session.manifest().project_id
                || selection.project_revision != revision
            {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "trial selection differs from original project baseline",
                ));
            }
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
        // A checked start retains the exact lease validated by dispatch. Do not
        // recapture a later author cursor even if Published Revision is unchanged.
        let source = match original_source {
            Some(source) => {
                source.check(ctx)?;
                source
            }
            None => SourceLease::capture(session.clone(), ctx.session_generation)?,
        };
        let project = source.project;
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
        self.insert_pending_receipt(request_id.clone(), generation);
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
        let panic_source = source.clone();
        let panic_intent = intent.clone();
        let panic_access = access.clone();
        self.spawn_completion(
            request_id.clone(),
            project,
            generation,
            operation.to_owned(),
            move || {
                let check = (|| {
                    let source_deadline = Instant::now() + Duration::from_secs(30);
                    if freezes_author {
                        source.check_state_on_worker(&operation_context, source_deadline)?;
                    }
                    pollster::block_on(async {
                        operation_context
                            .check(0)
                            .map_err(|error| BridgeError::new("cancelled", error.to_string()))?;
                        if let Some(access) = &access {
                            let assets = access
                                .assets
                                .iter()
                                .copied()
                                .collect::<std::collections::BTreeSet<_>>()
                                .into_iter()
                                .collect::<Vec<_>>();
                            if session.document_session().is_some() {
                                crate::run_input::read_with_backoff(&operation_context, || {
                                    std::future::ready(
                                        session.authorize_asset_views(project, &assets, revision),
                                    )
                                })
                                .await
                                .map_err(BridgeError::from)?;
                            } else if !assets.is_empty() {
                                let entries =
                                    crate::run_input::read_with_backoff(&operation_context, || {
                                        session.read_asset_metadata_batch(
                                            project,
                                            assets.clone(),
                                            revision,
                                        )
                                    })
                                    .await
                                    .map_err(BridgeError::from)?;
                                let returned = entries
                                    .iter()
                                    .map(|entry| entry.asset)
                                    .collect::<std::collections::BTreeSet<_>>();
                                if entries.len() != assets.len()
                                    || returned.len() != entries.len()
                                    || returned.iter().copied().ne(assets.iter().copied())
                                {
                                    return Err(BridgeError::new(
                                        "runtime_rejected",
                                        "runtime authorization batch returned an incomplete or different asset set",
                                    ));
                                }
                            }
                            operation_context
                                .check(0)
                                .map_err(|error| BridgeError::new("cancelled", error.to_string()))?;
                        } else if let RuntimeIntent::HeadlessGraphTrial { selection } = &intent {
                            crate::run_input::read_with_backoff(&operation_context, || {
                                session.read_asset_metadata(project, selection.asset, revision)
                            })
                            .await
                            .map_err(BridgeError::from)?;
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
                    })?;
                    if freezes_author {
                        source.check_state_on_worker(&operation_context, source_deadline)?;
                    }
                    Ok(())
                })();
                Finished::Runtime {
                    source,
                    intent,
                    access,
                    expected_revision: revision,
                    check,
                }
            },
            move || Finished::Runtime {
                source: panic_source,
                intent: panic_intent,
                access: panic_access,
                expected_revision: revision,
                check: Err(BridgeError::new(
                    "internal",
                    "runtime authorization provider panicked",
                )),
            },
        );
        Self::pending_reply(&request_id, generation)
    }
}

#[cfg(all(test, feature = "memory-first-authoring"))]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectLocator, ProjectStoreProvider,
    };
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn start_preflight_keeps_original_author_cursor_and_never_loads_same_revision_latest_edit() {
        let (_temporary, session, mut app) = fixture();
        let revision = cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        );
        let cursor = session.author_cursor().unwrap().unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        app.start_runtime(
            RuntimeIntent::Start {
                expected_revision: revision,
                debug: false,
            },
            id.clone(),
            &context(&session, 0, None),
        )
        .unwrap();
        let plan = pollster::block_on(session.prepare_session_edit(
            cell_id::SystemIdGenerator.generate(),
            cell_project::ProjectCommand::CreateFolder {
                parent: cell_project::ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "accepted during original runtime preflight".into(),
            },
            "single author transaction".into(),
            revision,
            cursor,
        ))
        .unwrap();
        let accepted = pollster::block_on(session.apply_prepared_session_edit(plan)).unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            revision.value()
        );
        let accepted_history = session.history_state().unwrap();
        drain(&mut app, &session, 0, None, &mut |_| {
            panic!("a stale original runtime preflight must not call Host")
        });
        assert!(
            matches!(&app.receipts[&id].state,OperationState::Failed {error} if error.code=="revision_conflict")
        );
        assert_ne!(session.author_cursor().unwrap(), Some(cursor));
        assert_eq!(session.history_state().unwrap(), accepted_history);
    }
    fn dispatch_runtime(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        intent: RuntimeIntent,
        expected: Option<AuthorContext>,
    ) -> (String, Reply) {
        let id = uuid::Uuid::new_v4().to_string();
        let request = Request::Runtime { intent };
        let request = match expected {
            Some(expected_context) => Request::Checked {
                expected_context,
                request: Box::new(request),
            },
            None => request,
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            instance: app.instance().instance.clone(),
            request_id: id.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let result = app.dispatch(envelope, &context(session, 0, None), &mut |_| {
            panic!("runtime dispatch must remain asynchronous")
        });
        (id, result)
    }

    #[test]
    fn checked_start_and_test_ui_accept_exact_context_while_bare_start_remains_compatible() {
        for checked in [false, true] {
            let (_temporary, session, mut app) = fixture();
            let source = SourceLease::capture(session.clone(), 0).unwrap();
            let expected = checked.then(|| source.context(&app.instance().instance));
            let (id, result) = dispatch_runtime(
                &mut app,
                &session,
                RuntimeIntent::Start {
                    expected_revision: source.published_revision,
                    debug: false,
                },
                expected,
            );
            assert!(result.is_ok(), "{result:?}");
            let mut calls = 0;
            drain(&mut app, &session, 0, None, &mut |intent| {
                assert!(matches!(intent, ViewIntent::Runtime { .. }));
                calls += 1;
                Ok(json!({"state":"running"}))
            });
            assert_eq!(calls, 1);
            assert!(matches!(
                app.receipts[&id].state,
                OperationState::Completed { .. }
            ));
        }
        let (_temporary, session, mut app) = fixture();
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let expected = source.context(&app.instance().instance);
        let (id, result) = dispatch_runtime(
            &mut app,
            &session,
            RuntimeIntent::TestUi {
                asset: SystemIdGenerator.generate(),
                expected_revision: source.published_revision,
            },
            Some(expected),
        );
        assert!(
            result.is_ok(),
            "exact-context TestUi must reach the original metadata preflight: {result:?}"
        );
        drain(&mut app, &session, 0, None, &mut |_| {
            panic!("missing UI asset must fail metadata preflight")
        });
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Failed { .. }
        ));
    }

    #[test]
    fn checked_runtime_rejects_retired_host_session_project_and_revision_before_preflight() {
        let (_temporary, session, mut app) = fixture();
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let base = source.context(&app.instance().instance);
        for field in [
            "host",
            "generation",
            "project",
            "published_revision",
            "cursor",
            "cursor_session",
        ] {
            let mut expected = base.clone();
            match field {
                "host" => expected.host_startup = "retired-host".into(),
                "generation" => expected.session_generation += 1,
                "project" => expected.project = SystemIdGenerator.generate(),
                "published_revision" => {
                    expected.published_revision =
                        cell_project::ProjectRevision::new(source.published_revision.value() + 1)
                }
                "cursor" => {
                    expected.author_cursor = Some(cell_project::ProjectEditCursor {
                        session: base
                            .author_cursor
                            .map_or_else(|| SystemIdGenerator.generate(), |cursor| cursor.session),
                        seq: base.author_cursor.map_or(0, |cursor| cursor.seq + 1),
                    })
                }
                "cursor_session" => {
                    expected.author_cursor = Some(cell_project::ProjectEditCursor {
                        session: SystemIdGenerator.generate(),
                        seq: base.author_cursor.map_or(0, |cursor| cursor.seq),
                    });
                }
                _ => unreachable!(),
            }
            let (_, result) = dispatch_runtime(
                &mut app,
                &session,
                RuntimeIntent::Start {
                    expected_revision: source.published_revision,
                    debug: false,
                },
                Some(expected),
            );
            let error = result.unwrap_err();
            assert!(
                matches!(
                    error.code.as_str(),
                    "instance_changed" | "revision_conflict"
                ),
                "{field}: {error:?}"
            );
            assert!(!app.in_flight && app.runtime_preflights.is_empty() && app.receipts.is_empty());
        }
    }

    #[test]
    fn checked_runtime_controls_are_rejected_and_never_require_latest_author_state() {
        let (_temporary, session, mut app) = fixture();
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let expected = source.context(&app.instance().instance);
        let run = SystemIdGenerator.generate();
        for intent in [
            RuntimeIntent::Pause { run },
            RuntimeIntent::Resume { run },
            RuntimeIntent::Stop { run },
            RuntimeIntent::Observe { run: Some(run) },
        ] {
            assert!(!accepts_checked_context(&Request::Runtime {
                intent: intent.clone()
            }));
            let (_, result) = dispatch_runtime(&mut app, &session, intent, Some(expected.clone()));
            assert_eq!(result.unwrap_err().code, "invalid_request");
        }
        assert!(!requires_author_context(&Request::Runtime {
            intent: RuntimeIntent::Start {
                expected_revision: source.published_revision,
                debug: false
            }
        }));
        assert!(app.receipts.is_empty() && app.runtime_preflights.is_empty());
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn checked_start_preserves_its_lease_during_accepted_edit_or_save_in_preflight() {
        for publish in [false, true] {
            let (_temporary, session, mut app) = fixture();
            let source = SourceLease::capture(session.clone(), 0).unwrap();
            let expected = source.context(&app.instance().instance);
            let (id, result) = dispatch_runtime(
                &mut app,
                &session,
                RuntimeIntent::Start {
                    expected_revision: source.published_revision,
                    debug: false,
                },
                Some(expected),
            );
            result.unwrap();
            let plan = pollster::block_on(session.prepare_session_edit(
                SystemIdGenerator.generate(),
                cell_project::ProjectCommand::CreateFolder {
                    parent: cell_project::ProjectEntryRef::Project { id: source.project },
                    name: "Concurrent accepted author edit".into(),
                },
                "concurrent edit after checked Run dispatch".into(),
                source.published_revision,
                source.author_cursor.unwrap(),
            ))
            .unwrap();
            pollster::block_on(session.apply_prepared_session_edit(plan)).unwrap();
            if publish {
                let plan = pollster::block_on(session.prepare_session_save(
                    SystemIdGenerator.generate(),
                    None,
                    "concurrent publication after checked Run dispatch".into(),
                    source.published_revision,
                    session.author_cursor().unwrap().unwrap(),
                ))
                .unwrap();
                pollster::block_on(session.apply_prepared_session_save(plan)).unwrap();
            }
            drain(&mut app, &session, 0, None, &mut |_| {
                panic!("checked start must not install using concurrent author state")
            });
            assert!(
                matches!(&app.receipts[&id].state,OperationState::Failed {error} if error.code=="revision_conflict")
            );
            assert_eq!(
                session.current_explorer_snapshot().unwrap().generation
                    != source.published_revision.value(),
                publish
            );
            assert_ne!(session.author_cursor().unwrap(), source.author_cursor);
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn bare_stop_of_original_run_is_not_bound_to_a_new_author_cursor() {
        let (_temporary, session, mut app) = fixture();
        pollster::block_on(session.execute_command(
            cell_project::ProjectCommand::CreateAsset {
                parent: cell_project::ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Run closure binary".into(),
                kind: db::AssetKind::Binary,
            },
            "runtime closure fixture".into(),
        ))
        .unwrap();
        let assets = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap()
        .assets
        .into_iter()
        .map(|entry| entry.asset)
        .collect::<Vec<_>>();
        let access = Some(RuntimeAccess {
            run: SystemIdGenerator.generate(),
            assets,
        });
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        app.start_runtime(
            RuntimeIntent::Stop {
                run: access.as_ref().unwrap().run,
            },
            id.clone(),
            &context(&session, 0, access.clone()),
        )
        .unwrap();
        let plan = pollster::block_on(session.prepare_session_edit(
            SystemIdGenerator.generate(),
            cell_project::ProjectCommand::CreateFolder {
                parent: cell_project::ProjectEntryRef::Project { id: source.project },
                name: "Edit while stopping old Run".into(),
            },
            "new author cursor must not prevent old Run Stop".into(),
            source.published_revision,
            source.author_cursor.unwrap(),
        ))
        .unwrap();
        pollster::block_on(session.apply_prepared_session_edit(plan)).unwrap();
        let mut stopped = 0;
        drain(&mut app, &session, 0, access, &mut |intent| {
            assert!(
                matches!(intent,ViewIntent::Runtime{control,..} if matches!(*control,RuntimeIntent::Stop{..}))
            );
            stopped += 1;
            Ok(json!({"state":"stopped"}))
        });
        assert_eq!(stopped, 1);
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Completed { .. }
        ));
    }

    #[test]
    fn graph_trial_is_rejected_by_gui_before_runtime_preflight_or_callback() {
        let (_temporary, session, mut app) = fixture();
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let mut ids = cell_id::SystemIdGenerator;
        let selection = crate::automation::runtime_protocol::HeadlessTrialSelection {
            project: source.project,
            asset: ids.generate(),
            project_revision: source.published_revision,
            document_revision: 0,
            definition: ids.generate(),
            graph: ids.generate(),
            selected: None,
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            instance: app.instance().instance.clone(),
            request_id: uuid::Uuid::new_v4().to_string(),
            grant: Some(app.grant.clone()),
            request: Request::Checked {
                expected_context: source.context(&app.instance().instance),
                request: Box::new(Request::HeadlessGraphTrial { selection }),
            },
        };
        let decoded = crate::automation::editor_ui_protocol::decode_envelope(
            &serde_json::to_vec(&envelope).unwrap(),
        )
        .unwrap();
        assert_eq!(
            app.dispatch(decoded, &context(&session, 0, None), &mut |_| panic!(
                "GUI must not receive headless Trial"
            ))
            .unwrap_err()
            .code,
            "unsupported"
        );
        assert!(app.receipts.is_empty() && !app.in_flight && app.runtime_preflights.is_empty());
    }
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
    pub(super) fn fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation) {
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
    pub(super) fn context(
        session: &ProjectSessionHandle,
        generation: u64,
        access: Option<RuntimeAccess>,
    ) -> HostContext<'_> {
        HostContext {
            session: Some(session.clone()),
            session_generation: generation,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: access,
            authorize: &|_, _| true,
        }
    }
    pub(super) fn drain(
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

#[cfg(all(test, feature = "memory-first-authoring"))]
mod batch_authorization_tests {
    use super::tests::{context, drain, fixture};
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_project::{
        ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionExternalPort,
        ProjectSessionQueryPort,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Probe {
        inner: ProjectSessionHandle,
        calls: AtomicUsize,
        truncate: bool,
    }
    impl ProjectSessionQueryPort for Probe {
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<cell_project::ProjectExplorerSnapshot, cell_project::ProjectSessionPortError>
        {
            self.inner.current_explorer_snapshot()
        }
        fn history_state(
            &self,
        ) -> Result<cell_project::ProjectHistoryState, cell_project::ProjectSessionPortError>
        {
            self.inner.history_state()
        }
        fn current_catalog(
            &self,
        ) -> Result<db::ResourceCatalog, cell_project::ProjectSessionPortError> {
            self.inner.current_catalog()
        }
        fn read_asset_metadata(
            &self,
            _p: db::ProjectId,
            _a: db::AssetId,
            _r: cell_project::ProjectRevision,
        ) -> cell_project::ProjectSessionFuture<'_, cell_project::AuthorizedAssetEntry> {
            panic!("runtime closure must not issue per-asset metadata reads")
        }
        fn read_asset_metadata_batch(
            &self,
            p: db::ProjectId,
            a: Vec<db::AssetId>,
            r: cell_project::ProjectRevision,
        ) -> cell_project::ProjectSessionFuture<'_, Vec<cell_project::AuthorizedAssetEntry>>
        {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                let mut entries = self.inner.read_asset_metadata_batch(p, a, r).await?;
                if self.truncate {
                    entries.pop();
                }
                Ok(entries)
            })
        }
    }
    impl ProjectSessionAdapterPort for Probe {
        fn register_domain_adapter(
            &self,
            a: Arc<dyn cell_project::ProjectDomainAdapter>,
        ) -> Result<(), cell_project::ProjectSessionPortError> {
            self.inner.register_domain_adapter(a)
        }
        fn registered_domain_adapter_count(
            &self,
        ) -> Result<usize, cell_project::ProjectSessionPortError> {
            self.inner.registered_domain_adapter_count()
        }
        fn registered_domain_names(
            &self,
        ) -> Result<Vec<String>, cell_project::ProjectSessionPortError> {
            self.inner.registered_domain_names()
        }
    }
    impl ProjectSessionCommandPort for Probe {
        fn execute_command<'a>(
            &'a self,
            _c: cell_project::ProjectCommand,
            _l: String,
        ) -> cell_project::ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
            panic!("runtime preflight must not issue author commands")
        }
    }
    impl ProjectSessionExternalPort for Probe {
        fn reload_external_changes(&self) -> cell_project::ProjectSessionFuture<'_, ()> {
            panic!("runtime preflight must not reload author state")
        }
    }
    #[test]
    fn runtime_full_closure_uses_one_authoritative_batch_and_rejects_partial_provider_result() {
        for truncate in [false, true] {
            let (_tmp, inner, mut app) = fixture();
            for index in 0..3 {
                pollster::block_on(inner.execute_command(
                    cell_project::ProjectCommand::CreateAsset {
                        parent: cell_project::ProjectEntryRef::Project {
                            id: inner.manifest().project_id,
                        },
                        name: format!("Bound-{index}.bin"),
                        kind: db::AssetKind::Binary,
                    },
                    "batch fixture".into(),
                ))
                .unwrap();
            }
            let assets = pollster::block_on(inner.query_assets(
                cell_project::ProjectAssetQuery::new(inner.manifest().project_id),
            ))
            .unwrap()
            .assets
            .into_iter()
            .map(|a| a.asset)
            .collect::<Vec<_>>();
            let history = inner.history_state().unwrap();
            let catalog = inner.current_catalog().unwrap();
            let probe = Arc::new(Probe {
                inner: inner.clone(),
                calls: AtomicUsize::new(0),
                truncate,
            });
            let session: ProjectSessionHandle = probe.clone();
            let run = cell_id::SystemIdGenerator.generate();
            let access = Some(RuntimeAccess { run, assets });
            let id = uuid::Uuid::new_v4().to_string();
            app.start_runtime(
                RuntimeIntent::Observe { run: Some(run) },
                id.clone(),
                &context(&session, 0, access.clone()),
            )
            .unwrap();
            let mut reached = 0;
            drain(&mut app, &session, 0, access, &mut |_| {
                reached += 1;
                Ok(json!({"observed":true}))
            });
            assert_eq!(probe.calls.load(Ordering::SeqCst), 1);
            assert_eq!(reached, usize::from(!truncate));
            assert!(matches!(app.receipts[&id].state, OperationState::Failed { .. }) == truncate);
            assert_eq!(inner.history_state().unwrap(), history);
            assert_eq!(inner.current_catalog().unwrap(), catalog);
        }
    }
    #[test]
    fn empty_live_runtime_closure_keeps_existing_rejection_without_batch_or_effect() {
        let (_tmp, inner, mut app) = fixture();
        let probe = Arc::new(Probe {
            inner,
            calls: AtomicUsize::new(0),
            truncate: false,
        });
        let session: ProjectSessionHandle = probe.clone();
        let run = cell_id::SystemIdGenerator.generate();
        let result = app.start_runtime(
            RuntimeIntent::Observe { run: Some(run) },
            uuid::Uuid::new_v4().to_string(),
            &context(
                &session,
                0,
                Some(RuntimeAccess {
                    run,
                    assets: vec![],
                }),
            ),
        );
        assert_eq!(result.unwrap_err().code, "budget_exceeded");
        assert_eq!(probe.calls.load(Ordering::SeqCst), 0);
        assert!(!app.in_flight);
    }
}
