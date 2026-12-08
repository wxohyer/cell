use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCommand, ProjectCreateRequest, ProjectEntryRef,
        ProjectLocator, ProjectRevision, ProjectStoreProvider,
    };
    fn fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation) {
        let temp = tempfile::tempdir().unwrap();
        let session = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
                .create_project(ProjectCreateRequest {
                    name: "Automation".into(),
                    locator: Some(ProjectLocator::DesktopPath(
                        temp.path().join("Automation.cell"),
                    )),
                }),
        )
        .unwrap();
        (temp, session, Automation::start(Arc::new(|| {})).unwrap())
    }
    struct CursorContention {
        inner: ProjectSessionHandle,
        busy_reads: std::sync::atomic::AtomicUsize,
        catalog_reads: std::sync::atomic::AtomicUsize,
        forced_cursor: std::sync::Mutex<Option<Option<cell_project::ProjectEditCursor>>>,
    }
    impl cell_project::ProjectSessionQueryPort for CursorContention {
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
        fn author_cursor(
            &self,
        ) -> Result<Option<cell_project::ProjectEditCursor>, cell_project::ProjectSessionPortError>
        {
            use std::sync::atomic::Ordering;
            if self
                .busy_reads
                .try_update(Ordering::AcqRel, Ordering::Acquire, |remaining| {
                    remaining.checked_sub(1)
                })
                .is_ok()
            {
                return Err(cell_project::ProjectSessionPortError::new(
                    cell_project::ProjectSessionErrorCode::Busy,
                    "edit cursor",
                    "resource session is busy",
                ));
            }
            if let Some(cursor) = *self.forced_cursor.lock().unwrap() {
                return Ok(cursor);
            }
            self.inner.author_cursor()
        }
        fn query_assets(
            &self,
            query: cell_project::ProjectAssetQuery,
        ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectAssetPage> {
            Box::pin(async move {
                let result = self.inner.query_assets(query).await;
                self.catalog_reads
                    .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                self.busy_reads
                    .store(2, std::sync::atomic::Ordering::Release);
                result
            })
        }
    }
    impl cell_project::ProjectSessionAdapterPort for CursorContention {
        fn register_domain_adapter(
            &self,
            adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
        ) -> Result<(), cell_project::ProjectSessionPortError> {
            self.inner.register_domain_adapter(adapter)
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
    impl cell_project::ProjectSessionCommandPort for CursorContention {
        fn execute_command(
            &self,
            command: ProjectCommand,
            label: String,
        ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectCommandResult> {
            self.inner.execute_command(command, label)
        }
    }
    impl cell_project::ProjectSessionExternalPort for CursorContention {
        fn reload_external_changes(&self) -> cell_project::ProjectSessionFuture<'_, ()> {
            self.inner.reload_external_changes()
        }
    }
    #[test]
    fn query_source_validation_retries_busy_without_replaying_successful_catalog() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (_temp, inner, mut app) = fixture();
        let gate = Arc::new(CursorContention {
            inner,
            busy_reads: AtomicUsize::new(0),
            catalog_reads: AtomicUsize::new(0),
            forced_cursor: std::sync::Mutex::new(None),
        });
        let session: ProjectSessionHandle = gate.clone();
        let context = query_context(&mut app, &session);
        assert_eq!(context.author_cursor, session.author_cursor().unwrap());
        assert_eq!(
            gate.catalog_reads.load(Ordering::Acquire),
            1,
            "completed data read must never replay"
        );
        assert_eq!(gate.busy_reads.load(Ordering::Acquire), 0);
        let source = SourceLease::capture(session, 0).unwrap();
        gate.busy_reads.store(2, Ordering::Release);
        *gate.forced_cursor.lock().unwrap() = Some(source.author_cursor.map(|mut cursor| {
            cursor.seq += 1;
            cursor
        }));
        // Published-only providers need a different cursor shape to model the change.
        if source.author_cursor.is_none() {
            *gate.forced_cursor.lock().unwrap() = Some(Some(cell_project::ProjectEditCursor {
                session: cell_id::SystemIdGenerator.generate(),
                seq: 1,
            }));
        }
        assert_eq!(
            source
                .check_state_on_worker(
                    &cell_storage::OperationContext::default(),
                    Instant::now() + Duration::from_secs(1)
                )
                .unwrap_err()
                .code,
            "revision_conflict"
        );
        assert_eq!(gate.catalog_reads.load(Ordering::Acquire), 1);
        assert_ne!(
            cell_project::ProjectSessionQueryPort::author_cursor(gate.as_ref()).unwrap(),
            source.author_cursor
        );
    }
    fn raw_dispatch(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        request: Request,
    ) -> Reply {
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        app.dispatch(envelope, &context(session, 0), &mut |_| {
            panic!("no GUI needed")
        })
    }
    fn query_context(app: &mut Automation, session: &ProjectSessionHandle) -> AuthorContext {
        let started = raw_dispatch(
            app,
            session,
            Request::Catalog {
                query: cell_project::ProjectAssetQuery::new(session.manifest().project_id),
            },
        )
        .unwrap();
        let result = finish(app, session, started["operation"].as_str().unwrap());
        serde_json::from_value(result["receipt"]["result"]["context"].clone()).unwrap()
    }
    #[test]
    fn strict_author_context_is_from_query_and_bare_writes_fail_closed() {
        let (_temp, session, mut app) = fixture();
        let expected = query_context(&mut app, &session);
        assert_eq!(expected.host_startup, app.instance().instance);
        assert_eq!(expected.project, session.manifest().project_id);
        assert_eq!(expected.published_revision, revision(&session));
        assert_eq!(expected.author_cursor, session.author_cursor().unwrap());
        let request = create_request(&session, "Strict", expected.published_revision);
        assert_eq!(
            raw_dispatch(&mut app, &session, request.clone())
                .unwrap_err()
                .code,
            "context_required"
        );
        for mutate in [0, 1, 2] {
            let mut foreign = expected.clone();
            match mutate {
                0 => foreign.host_startup = uuid::Uuid::new_v4().to_string(),
                1 => foreign.session_generation += 1,
                _ => {
                    foreign.published_revision =
                        ProjectRevision::new(foreign.published_revision.value() + 1)
                }
            }
            let error = raw_dispatch(
                &mut app,
                &session,
                Request::Checked {
                    expected_context: foreign,
                    request: Box::new(request.clone()),
                },
            )
            .unwrap_err();
            assert_eq!(
                error.code,
                if mutate == 2 {
                    "revision_conflict"
                } else {
                    "instance_changed"
                }
            );
        }
        for inner in [
            Request::State,
            Request::Checked {
                expected_context: expected.clone(),
                request: Box::new(request.clone()),
            },
        ] {
            assert_eq!(
                raw_dispatch(
                    &mut app,
                    &session,
                    Request::Checked {
                        expected_context: expected.clone(),
                        request: Box::new(inner)
                    }
                )
                .unwrap_err()
                .code,
                "invalid_request"
            );
        }
        let start = raw_dispatch(
            &mut app,
            &session,
            Request::Checked {
                expected_context: expected.clone(),
                request: Box::new(request),
            },
        )
        .unwrap();
        let review = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(
            review["receipt"]["result"]["context"],
            serde_json::to_value(expected).unwrap()
        );
    }
    #[test]
    fn classified_admission_keeps_author_queries_readable_during_drafts() {
        let blocked = HostAdmission {
            author_write: AdmissionGate::DraftActive,
            save_history: AdmissionGate::DraftActive,
            author_freeze: AdmissionGate::DraftActive,
            ..HostAdmission::default()
        };
        assert!(blocked.check(OperationClass::AuthorQuery).is_ok());
        assert!(blocked.check(OperationClass::SavedPublication).is_ok());
        for class in [
            OperationClass::AuthorWrite,
            OperationClass::SaveHistory,
            OperationClass::AuthorFreeze,
        ] {
            assert_eq!(blocked.check(class).unwrap_err().code, "draft_active");
        }
        let (_temp, session, mut app) = fixture();
        let request = checked_test_request(
            &app,
            &session,
            0,
            create_request(&session, "DraftReject", revision(&session)),
        );
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let ctx = HostContext {
            admission: blocked,
            ..context(&session, 0)
        };
        assert_eq!(
            app.dispatch(envelope, &ctx, &mut |_| panic!("no view"))
                .unwrap_err()
                .code,
            "draft_active"
        );
        assert!(app.prepared.is_empty());
        assert!(app.receipts.is_empty());
    }
    #[test]
    fn apply_rechecks_original_save_history_class_without_consuming_plan() {
        let (_temp, session, mut app) = fixture();
        let start = dispatch(
            &mut app,
            &session,
            create_request(&session, "HistoryGate", revision(&session)),
        )
        .unwrap();
        let reviewed = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let start = dispatch(
            &mut app,
            &session,
            Request::Apply {
                prepared: reviewed["receipt"]["result"]["prepared"]
                    .as_str()
                    .unwrap()
                    .into(),
            },
        )
        .unwrap();
        let applied = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(applied["receipt"]["state"], "completed");
        let expected = query_context(&mut app, &session);
        let start = raw_dispatch(
            &mut app,
            &session,
            Request::Checked {
                expected_context: expected.clone(),
                request: Box::new(Request::Prepare {
                    command: cell_project::ProjectCommand::Undo,
                    label: "历史审阅".into(),
                    expected_revision: expected.published_revision,
                }),
            },
        )
        .unwrap();
        let reviewed = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let handle = reviewed["receipt"]["result"]["prepared"]
            .as_str()
            .expect("valid real Undo plan")
            .to_owned();
        let request = Request::Checked {
            expected_context: expected,
            request: Box::new(Request::Apply {
                prepared: handle.clone(),
            }),
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let ctx = HostContext {
            admission: HostAdmission {
                save_history: AdmissionGate::DraftActive,
                ..HostAdmission::default()
            },
            ..context(&session, 0)
        };
        assert_eq!(
            app.dispatch(envelope, &ctx, &mut |_| panic!("no GUI"))
                .unwrap_err()
                .code,
            "draft_active"
        );
        assert!(app.prepared.contains_key(&handle));
        assert_eq!(
            session.author_cursor().unwrap(),
            app.prepared[&handle].source.author_cursor
        );
        let request = checked_test_request(
            &app,
            &session,
            0,
            Request::Apply {
                prepared: handle.clone(),
            },
        );
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let ctx = HostContext {
            admission: HostAdmission {
                author_write: AdmissionGate::DraftActive,
                ..HostAdmission::default()
            },
            ..context(&session, 0)
        };
        let admitted = app
            .dispatch(envelope, &ctx, &mut |_| panic!("no GUI"))
            .unwrap();
        assert!(!app.prepared.contains_key(&handle));
        let result = finish(&mut app, &session, admitted["operation"].as_str().unwrap());
        assert_eq!(result["receipt"]["state"], "completed");
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn query_context_rejects_same_publication_new_author_cursor() {
        let (_temp, session, mut app) = fixture();
        let original = query_context(&mut app, &session);
        let start = dispatch(
            &mut app,
            &session,
            create_request(&session, "Accepted", original.published_revision),
        )
        .unwrap();
        let review = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let started = raw_dispatch(
            &mut app,
            &session,
            Request::Checked {
                expected_context: original.clone(),
                request: Box::new(Request::Apply {
                    prepared: review["receipt"]["result"]["prepared"]
                        .as_str()
                        .unwrap()
                        .into(),
                }),
            },
        )
        .unwrap();
        let applied = finish(&mut app, &session, started["operation"].as_str().unwrap());
        assert_eq!(applied["receipt"]["state"], "completed");
        assert_eq!(revision(&session), original.published_revision);
        assert_ne!(session.author_cursor().unwrap(), original.author_cursor);
        let stale = Request::Checked {
            expected_context: original,
            request: Box::new(create_request(&session, "Stale", revision(&session))),
        };
        assert_eq!(
            raw_dispatch(&mut app, &session, stale).unwrap_err().code,
            "revision_conflict"
        );
    }
    fn revision(session: &ProjectSessionHandle) -> ProjectRevision {
        pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .project_revision
    }
    fn context(session: &ProjectSessionHandle, generation: u64) -> HostContext<'_> {
        HostContext {
            session: Some(session.clone()),
            session_generation: generation,
            state: json!({"observation_generation":5,"project":session.manifest().project_id}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|_, _| true,
        }
    }
    fn dispatch(app: &mut Automation, session: &ProjectSessionHandle, request: Request) -> Reply {
        let request = checked_test_request(app, session, 0, request);
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        app.dispatch(envelope, &context(session, 0), &mut |_| {
            Err(BridgeError::unsupported("test view"))
        })
    }
    fn finish(app: &mut Automation, session: &ProjectSessionHandle, id: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.pump(context(session, 0), &mut |_| {
                Err(BridgeError::unsupported("test view"))
            });
            let receipt = dispatch(
                app,
                session,
                Request::Operation {
                    operation: id.into(),
                },
            )
            .unwrap();
            if receipt["receipt"]["state"] != "pending" {
                return receipt;
            }
            assert!(Instant::now() < deadline, "operation timeout");
            std::thread::yield_now();
        }
    }
    #[test]
    fn saved_publication_uses_checked_read_lane_and_retains_failed_original_receipt() {
        let (_temp, session, mut app) = fixture();
        let before = (
            session.current_catalog().unwrap(),
            session.author_cursor().unwrap(),
            session.history_state().unwrap(),
        );
        let request = Request::ValidateSaved {
            profile: crate::publication_service::PublicationProfile::NativeRaster,
            expected_revision: revision(&session),
        };
        assert_eq!(
            operation_class("publication.validate_saved"),
            OperationClass::SavedPublication
        );
        assert_eq!(
            raw_dispatch(&mut app, &session, request.clone())
                .unwrap_err()
                .code,
            "context_required"
        );
        let request = checked_test_request(&app, &session, 0, request);
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let scope = "project"
            .parse::<cell_permission::ScopePath>()
            .unwrap()
            .child(session.manifest().project_id.to_string())
            .unwrap();
        let authorize = |operation: &str, requirements: &[AuthorizationRequirement]| {
            crate::automation::authorization::authorize_host_operation(
                operation,
                requirements,
                Some(&scope),
                false,
                false,
            )
        };
        let ctx = HostContext {
            admission: HostAdmission {
                author_write: AdmissionGate::DraftActive,
                ..HostAdmission::default()
            },
            authorize: &authorize,
            ..context(&session, 0)
        };
        let started = app
            .dispatch(envelope, &ctx, &mut |_| panic!("no GUI"))
            .unwrap();
        assert!(app.has_work());
        assert!(!app.is_mutating());
        assert!(!app.close_is_drained());
        // An empty project cannot validate a saved main. The original operation
        // still resolves once, without a save, author transaction or GUI callback.
        let result = finish(&mut app, &session, started["operation"].as_str().unwrap());
        assert_eq!(result["receipt"]["state"], "failed");
        assert_eq!(
            result["receipt"]["error"]["code"],
            "publication_validation_failed"
        );
        assert!(!app.has_work());
        assert!(app.close_is_drained());
        assert_eq!(
            (
                session.current_catalog().unwrap(),
                session.author_cursor().unwrap(),
                session.history_state().unwrap()
            ),
            before
        );
    }
    #[test]
    fn saved_publication_gate_denies_before_worker_or_receipt() {
        let (_temp, session, mut app) = fixture();
        let request = checked_test_request(
            &app,
            &session,
            0,
            Request::ValidateSaved {
                profile: crate::publication_service::PublicationProfile::WebRaster,
                expected_revision: revision(&session),
            },
        );
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let ctx = HostContext {
            admission: HostAdmission {
                saved_publication: AdmissionGate::Pending,
                ..HostAdmission::default()
            },
            ..context(&session, 0)
        };
        assert_eq!(
            app.dispatch(envelope, &ctx, &mut |_| panic!("no GUI"))
                .unwrap_err()
                .code,
            "busy"
        );
        assert!(!app.has_work());
        assert!(app.receipts.is_empty());
    }
    #[test]
    fn settings_query_returns_formal_manifest_hash_and_original_context_without_catalog() {
        let (_temp, session, mut app) = fixture();
        let before = (
            session.current_catalog().unwrap(),
            session.author_cursor().unwrap(),
            session.history_state().unwrap(),
        );
        let request = Request::ProjectSettings {
            query: cell_project::ProjectSettingsQuery {
                project: session.manifest().project_id,
                expected_revision: revision(&session),
            },
        };
        let start = dispatch(&mut app, &session, request).unwrap();
        let result = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let view = &result["receipt"]["result"];
        assert!(
            view["manifest_hash"]
                .as_str()
                .unwrap()
                .parse::<db::BlobId>()
                .is_ok()
        );
        assert_eq!(view["project"], json!(session.manifest().project_id));
        assert_eq!(view["context"]["published_revision"], view["revision"]);
        assert!(view.get("catalog").is_none() && view.get("assets").is_none());
        assert_eq!(
            (
                session.current_catalog().unwrap(),
                session.author_cursor().unwrap(),
                session.history_state().unwrap()
            ),
            before
        );
    }
    fn settings_native_dispatch(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        request: Request,
        expected_context: Option<AuthorContext>,
    ) -> Reply {
        let request = match expected_context {
            Some(expected_context) => Request::Checked {
                expected_context,
                request: Box::new(request),
            },
            None => request,
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        // Exercise the same decoder used by Native, with no CLI normalization or
        // test helper that captures a replacement author baseline.
        let decoded = crate::automation::editor_ui_protocol::decode_envelope(
            &serde_json::to_vec(&envelope).unwrap(),
        )
        .unwrap();
        app.dispatch(decoded, &context(session, 0), &mut |_| {
            panic!("settings need no GUI callback")
        })
    }
    fn settings_native_terminal(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        request: Request,
        original: Option<&Value>,
    ) -> Value {
        let expected = original.map(|value| serde_json::from_value(value.clone()).unwrap());
        let start = settings_native_dispatch(app, session, request, expected).unwrap();
        finish(app, session, start["operation"].as_str().unwrap())
    }
    fn settings_native_view(app: &mut Automation, session: &ProjectSessionHandle) -> Value {
        let terminal = settings_native_terminal(
            app,
            session,
            Request::ProjectSettings {
                query: cell_project::ProjectSettingsQuery {
                    project: session.manifest().project_id,
                    expected_revision: revision(session),
                },
            },
            None,
        );
        assert_eq!(terminal["receipt"]["state"], "completed", "{terminal}");
        terminal["receipt"]["result"].clone()
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn native_settings_query_hash_drives_one_author_edit_history_explicit_save_and_reopen() {
        let (temporary, session, mut app) = fixture();
        let original = settings_native_view(&mut app, &session);
        let original_cursor = session.author_cursor().unwrap().unwrap();
        let original_revision = revision(&session);
        let mut settings: db::ProjectSettings =
            serde_json::from_value(original["settings"].clone()).unwrap();
        settings.name = "Formal title after one acceptance".into();
        settings.author = "Author through Command".into();
        let command = ProjectCommand::UpdateProjectSettings {
            settings: settings.clone(),
            expected_manifest: serde_json::from_value(original["manifest_hash"].clone()).unwrap(),
        };
        let prepared = settings_native_terminal(
            &mut app,
            &session,
            Request::Prepare {
                command: command.clone(),
                label: "完整设置原哈希".into(),
                expected_revision: original_revision,
            },
            Some(&original["context"]),
        );
        assert_eq!(prepared["receipt"]["state"], "completed", "{prepared}");
        assert_eq!(session.author_cursor().unwrap(), Some(original_cursor));
        assert_eq!(revision(&session), original_revision);
        let review = &prepared["receipt"]["result"];
        assert_eq!(review["context"], original["context"]);
        assert!(
            review["review"]["authorization_requirements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|requirement| requirement["capability"] == "project.settings.edit")
        );
        let applied = settings_native_terminal(
            &mut app,
            &session,
            Request::Apply {
                prepared: review["prepared"].as_str().unwrap().into(),
            },
            Some(&original["context"]),
        );
        assert_eq!(applied["receipt"]["state"], "completed", "{applied}");
        assert_eq!(
            applied["receipt"]["result"]["status"],
            "accepted_in_session"
        );
        let accepted = session.author_cursor().unwrap().unwrap();
        assert_eq!(accepted.session, original_cursor.session);
        assert_eq!(accepted.seq, original_cursor.seq + 1);
        assert_eq!(revision(&session), original_revision);
        let after = settings_native_view(&mut app, &session);
        assert_eq!(after["settings"], json!(settings));
        assert_eq!(after["manifest_hash"], original["manifest_hash"]);
        // Reusing the original observation cannot accept another edit.
        assert_eq!(
            settings_native_dispatch(
                &mut app,
                &session,
                Request::Prepare {
                    command,
                    label: "stale original context".into(),
                    expected_revision: original_revision,
                },
                Some(serde_json::from_value(original["context"].clone()).unwrap())
            )
            .unwrap_err()
            .code,
            "revision_conflict"
        );
        let undone = settings_native_terminal(
            &mut app,
            &session,
            Request::History {
                redo: false,
                expected_revision: original_revision,
            },
            Some(&after["context"]),
        );
        assert_eq!(
            undone["receipt"]["result"]["status"], "accepted_in_session",
            "{undone}"
        );
        let undo_view = settings_native_view(&mut app, &session);
        assert_eq!(undo_view["settings"], original["settings"]);
        let redone = settings_native_terminal(
            &mut app,
            &session,
            Request::History {
                redo: true,
                expected_revision: original_revision,
            },
            Some(&undo_view["context"]),
        );
        assert_eq!(
            redone["receipt"]["result"]["status"], "accepted_in_session",
            "{redone}"
        );
        let redo_view = settings_native_view(&mut app, &session);
        assert_eq!(redo_view["settings"], json!(settings));
        let saved = settings_native_terminal(
            &mut app,
            &session,
            Request::SaveSettings {
                expected_revision: original_revision,
            },
            Some(&redo_view["context"]),
        );
        assert_eq!(saved["receipt"]["state"], "completed", "{saved}");
        assert_eq!(
            saved["receipt"]["result"]["command"]["status"], "applied",
            "{saved}"
        );
        let published = settings_native_view(&mut app, &session);
        assert_ne!(published["manifest_hash"], original["manifest_hash"]);
        let before_conflict = session.author_cursor().unwrap();
        let stale_hash = settings_native_terminal(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::UpdateProjectSettings {
                    settings: db::ProjectSettings {
                        name: "must not replace accepted title".into(),
                        ..settings.clone()
                    },
                    expected_manifest: serde_json::from_value(original["manifest_hash"].clone())
                        .unwrap(),
                },
                label: "old hash with fresh explicit context".into(),
                expected_revision: revision(&session),
            },
            Some(&published["context"]),
        );
        assert_eq!(stale_hash["receipt"]["state"], "failed", "{stale_hash}");
        assert_eq!(stale_hash["receipt"]["error"]["code"], "revision_conflict");
        assert_eq!(session.author_cursor().unwrap(), before_conflict);
        assert_eq!(
            settings_native_view(&mut app, &session)["settings"],
            json!(settings)
        );
        drop(app);
        drop(session);
        let reopened = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"))
                .open_project(
                    ProjectLocator::DesktopPath(temporary.path().join("Automation.cell")),
                    cell_project::ProjectAccessMode::ReadOnly,
                ),
        )
        .unwrap();
        let mut reopened_app = Automation::start(Arc::new(|| {})).unwrap();
        let readback = settings_native_view(&mut reopened_app, &reopened);
        assert_eq!(readback["settings"], json!(settings));
        assert_eq!(readback["manifest_hash"], published["manifest_hash"]);
        assert_eq!(readback["read_only"], true);
    }
    #[test]
    fn native_settings_whole_command_requires_checked_context_and_current_write_grant() {
        let (temporary, writer, original_app) = fixture();
        drop(original_app);
        drop(writer);
        let session = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"))
                .open_project(
                    ProjectLocator::DesktopPath(temporary.path().join("Automation.cell")),
                    cell_project::ProjectAccessMode::ReadOnly,
                ),
        )
        .unwrap();
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        let original = settings_native_view(&mut app, &session);
        assert_eq!(original["read_only"], true);
        let command = ProjectCommand::UpdateProjectSettings {
            settings: serde_json::from_value(original["settings"].clone()).unwrap(),
            expected_manifest: serde_json::from_value(original["manifest_hash"].clone()).unwrap(),
        };
        let request = Request::Prepare {
            command,
            label: "no implicit authority".into(),
            expected_revision: revision(&session),
        };
        let before = (
            session.author_cursor().unwrap(),
            session.history_state().unwrap(),
        );
        assert_eq!(
            settings_native_dispatch(&mut app, &session, request.clone(), None)
                .unwrap_err()
                .code,
            "context_required"
        );
        let scope = "project"
            .parse::<cell_permission::ScopePath>()
            .unwrap()
            .child(session.manifest().project_id.to_string())
            .unwrap();
        let authorize = |operation: &str, requirements: &[AuthorizationRequirement]| {
            crate::automation::authorization::authorize_host_operation(
                operation,
                requirements,
                Some(&scope),
                true,
                session.access_mode().unwrap() == cell_project::ProjectAccessMode::Writable,
            )
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: Request::Checked {
                expected_context: serde_json::from_value(original["context"].clone()).unwrap(),
                request: Box::new(request),
            },
        };
        let decoded = crate::automation::editor_ui_protocol::decode_envelope(
            &serde_json::to_vec(&envelope).unwrap(),
        )
        .unwrap();
        let read_only = HostContext {
            authorize: &authorize,
            ..context(&session, 0)
        };
        assert_eq!(
            app.dispatch(decoded, &read_only, &mut |_| panic!("no GUI"))
                .unwrap_err()
                .code,
            "permission_denied"
        );
        assert!(!app.in_flight && app.prepared.is_empty());
        assert_eq!(
            (
                session.author_cursor().unwrap(),
                session.history_state().unwrap()
            ),
            before
        );
        assert_eq!(
            settings_native_view(&mut app, &session)["settings"],
            original["settings"]
        );
    }
    #[test]
    fn import_native_methods_require_original_checked_context_before_source_io() {
        let (_temp, session, mut app) = fixture();
        for request in [
            Request::Import3dPrepare {
                path: "/missing/source.glb".into(),
                destination: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                label: "source".into(),
                expected_revision: revision(&session),
            },
            Request::FunctionPackageCancel {
                prepared: "missing".into(),
            },
            Request::ResourcePackagePrepare {
                path: "/missing/source.cellpack".into(),
                destination: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                expected_revision: revision(&session),
            },
        ] {
            assert_eq!(
                raw_dispatch(&mut app, &session, request).unwrap_err().code,
                "context_required"
            );
        }
        assert!(app.imports.is_empty() && app.receipts.is_empty() && !app.has_work());
    }
    fn saved_publication_fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation) {
        let (temporary, session, app) = fixture();
        crate::session_api::configure_product_session(session.as_ref()).unwrap();
        let execute = |command| {
            let result = pollster::block_on(session.execute_command_at_revision(
                command,
                "publication fixture".into(),
                revision(&session),
            ))
            .unwrap();
            assert_eq!(
                result.status,
                cell_project::ProjectCommandStatus::Applied,
                "{result:?}"
            );
        };
        execute(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "Main".into(),
            kind: db::AssetKind::Custom("ui".into()),
        });
        let assets = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap();
        let asset = assets.assets[0].asset;
        let before =
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        let root = ui_editor::UiProjectAdapter::initial_root(asset);
        execute(ProjectCommand::ApplySemanticAction {
            asset,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: cell_semantics::SemanticRef::document_path(
                    "ui.widget".parse().unwrap(),
                    asset.into_raw(),
                    cell_semantics::SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
                ),
                operation: "ui.widget_create".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([(
                    "ui.widget_kind".parse().unwrap(),
                    cell_semantics::SemanticValue::Text("button".into()),
                )]),
                expected_revision: Some(before.document_revision),
                dry_run: false,
            },
        });
        execute(ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(asset),
        });
        execute(ProjectCommand::SaveAll);
        (temporary, session, app)
    }
    #[test]
    fn completed_publication_busy_retains_original_candidate_then_rebind_prevents_delivery() {
        let (temporary, session, mut app) = saved_publication_fixture();
        let output = temporary.path().join("old-source.cellapp");
        let before = (
            session.current_catalog().unwrap(),
            session.author_cursor().unwrap(),
            session.history_state().unwrap(),
        );
        let started = dispatch(
            &mut app,
            &session,
            Request::PublishSaved {
                profile: crate::publication_service::PublicationProfile::NativeRaster,
                expected_revision: revision(&session),
                output: crate::publication_delivery::NativeOutput {
                    path: output.to_str().unwrap().into(),
                    overwrite: false,
                },
            },
        )
        .unwrap();
        let id = started["operation"].as_str().unwrap().to_owned();
        let completion = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(
            &completion.result,
            Finished::Publication { result: Ok(_), .. }
        ));
        let busy = HostContext {
            busy: true,
            ..context(&session, 0)
        };
        app.finish_publication(completion, &busy);
        assert!(app.publication_pending.is_some());
        assert!(app.has_work());
        assert!(!app.close_is_drained());
        assert!(!output.exists());
        assert!(matches!(app.receipts[&id].state, OperationState::Pending));
        let completion = app.publication_pending.take().unwrap();
        app.finish_publication(completion, &context(&session, 1));
        let OperationState::Completed { result } = &app.receipts[&id].state else {
            panic!("bounded stage proof must remain")
        };
        assert_eq!(result["status"], "failed");
        assert_eq!(result["build"]["status"], "completed");
        assert_eq!(result["delivery"]["error"]["delivered"], false);
        assert!(!output.exists());
        assert!(!app.has_work());
        assert_eq!(
            (
                session.current_catalog().unwrap(),
                session.author_cursor().unwrap(),
                session.history_state().unwrap()
            ),
            before
        );
    }
    #[test]
    fn late_publication_denial_and_conflict_keep_completed_build_proof_and_typed_status() {
        for deny in [true, false] {
            let (temporary, session, mut app) = saved_publication_fixture();
            let output = temporary.path().join("refused.cellapp");
            let started = dispatch(
                &mut app,
                &session,
                Request::PublishSaved {
                    profile: crate::publication_service::PublicationProfile::NativeRaster,
                    expected_revision: revision(&session),
                    output: crate::publication_delivery::NativeOutput {
                        path: output.to_str().unwrap().into(),
                        overwrite: false,
                    },
                },
            )
            .unwrap();
            let id = started["operation"].as_str().unwrap().to_owned();
            let completion = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
            if !deny {
                let changed = pollster::block_on(session.execute_command_at_revision(
                    ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project {
                            id: session.manifest().project_id,
                        },
                        name: "changed after build".into(),
                    },
                    "late formal source change".into(),
                    revision(&session),
                ))
                .unwrap();
                assert_eq!(changed.status, cell_project::ProjectCommandStatus::Applied);
            }
            let authorize = |_: &str, _: &[AuthorizationRequirement]| !deny;
            let ctx = HostContext {
                authorize: &authorize,
                ..context(&session, 0)
            };
            app.finish_publication(completion, &ctx);
            let OperationState::Completed { result } = &app.receipts[&id].state else {
                panic!("known build proof retained")
            };
            assert_eq!(result["status"], "failed");
            assert_eq!(result["build"]["status"], "completed");
            assert_eq!(
                result["diagnostics"][0]["code"],
                if deny {
                    "permission_denied"
                } else {
                    "revision_conflict"
                }
            );
            assert_eq!(result["delivery"]["error"]["delivered"], false);
            assert!(!output.exists());
        }
    }
    #[test]
    fn admitted_publication_delivers_and_drains_after_close_admission_is_paused() {
        let (temporary, session, mut app) = saved_publication_fixture();
        let output = temporary.path().join("drained.cellapp");
        let started = dispatch(
            &mut app,
            &session,
            Request::PublishSaved {
                profile: crate::publication_service::PublicationProfile::NativeRaster,
                expected_revision: revision(&session),
                output: crate::publication_delivery::NativeOutput {
                    path: output.to_str().unwrap().into(),
                    overwrite: false,
                },
            },
        )
        .unwrap();
        let id = started["operation"].as_str().unwrap().to_owned();
        let completion = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        app.set_accepting_requests(false);
        let closing = HostContext {
            admission: HostAdmission {
                saved_publication: AdmissionGate::Pending,
                ..HostAdmission::default()
            },
            ..context(&session, 0)
        };
        app.finish_publication(completion, &closing);
        let OperationState::Completed { result } = &app.receipts[&id].state else {
            panic!("original task must terminate")
        };
        assert_eq!(result["status"], "completed", "{result}");
        assert_eq!(result["delivery"]["receipt"]["delivered"], true);
        let bytes = std::fs::read(&output).unwrap();
        assert_eq!(&bytes[..8], b"CELLAPP\0");
        assert!(app.close_is_drained());
    }
    fn create_request(
        session: &ProjectSessionHandle,
        name: &str,
        revision: ProjectRevision,
    ) -> Request {
        Request::Prepare {
            command: ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: name.into(),
            },
            label: "AI 创建目录".into(),
            expected_revision: revision,
        }
    }
    fn author_status() -> &'static str {
        if cfg!(feature = "memory-authoring-test") {
            "accepted_in_session"
        } else {
            "applied"
        }
    }
    #[test]
    fn cancel_prepared_releases_stale_author_candidate_without_history_or_receipt_changes() {
        let (_temp, session, mut app) = fixture();
        let initial = revision(&session);
        let started = dispatch(
            &mut app,
            &session,
            create_request(&session, "Cancelled", initial),
        )
        .unwrap();
        let operation = started["operation"].as_str().unwrap().to_owned();
        let original = finish(&mut app, &session, &operation);
        let handle = original["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        // An unrelated confirmed edit (and, for author sessions, publication) makes
        // the reviewed candidate stale. Releasing it must not need a fresh baseline.
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        prepare_plan(
            &source,
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: source.project },
                name: "Confirmed".into(),
            },
            "Later confirmed edit".into(),
            source.published_revision,
        )
        .unwrap()
        .apply(&session)
        .unwrap();
        #[cfg(feature = "memory-authoring-test")]
        {
            let source = SourceLease::capture(session.clone(), 0).unwrap();
            prepare_plan(
                &source,
                ProjectCommand::SaveAll,
                "Later publication".into(),
                source.published_revision,
            )
            .unwrap()
            .apply(&session)
            .unwrap();
        }
        assert_eq!(
            app.prepared[&handle]
                .source
                .check(&context(&session, 0))
                .unwrap_err()
                .code,
            "revision_conflict"
        );
        let before_cursor = session.author_cursor().unwrap();
        let before_history = session.history_state().unwrap();
        let before_revision = revision(&session);
        let before_receipts = app.receipts.len();
        let result = raw_dispatch(
            &mut app,
            &session,
            Request::CancelPrepared {
                prepared: handle.clone(),
            },
        )
        .unwrap();
        assert_eq!(result["cancelled"], true);
        assert_eq!(result["author_history_changed"], false);
        assert!(result.get("operation").is_none());
        assert!(!app.prepared.contains_key(&handle));
        assert_eq!(app.receipts.len(), before_receipts);
        assert_eq!(session.author_cursor().unwrap(), before_cursor);
        assert_eq!(session.history_state().unwrap(), before_history);
        assert_eq!(revision(&session), before_revision);
        let retained = raw_dispatch(&mut app, &session, Request::Operation { operation }).unwrap();
        assert_eq!(
            retained, original,
            "cancel must retain the complete original prepare receipt"
        );
        assert_eq!(
            dispatch(
                &mut app,
                &session,
                Request::Apply {
                    prepared: handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared { prepared: handle }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
    }

    #[test]
    fn cancel_prepared_rechecks_grant_generation_and_original_session_binding() {
        let (_temp, session, mut app) = fixture();
        let started = dispatch(
            &mut app,
            &session,
            create_request(&session, "Owned", revision(&session)),
        )
        .unwrap();
        let original = finish(&mut app, &session, started["operation"].as_str().unwrap());
        let handle = original["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        let envelope = |app: &Automation| Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: Request::CancelPrepared {
                prepared: handle.clone(),
            },
        };
        let deny_cancel =
            |operation: &str, _: &[AuthorizationRequirement]| operation != "command.cancel";
        let deny_original =
            |operation: &str, _: &[AuthorizationRequirement]| operation == "command.cancel";
        let deny_affected =
            |_: &str, requirements: &[AuthorizationRequirement]| requirements.is_empty();
        for authorize in [
            &deny_cancel as &dyn Fn(&str, &[AuthorizationRequirement]) -> bool,
            &deny_original,
            &deny_affected,
        ] {
            let ctx = HostContext {
                authorize,
                ..context(&session, 0)
            };
            assert_eq!(
                app.dispatch(envelope(&app), &ctx, &mut |_| panic!("no GUI"))
                    .unwrap_err()
                    .code,
                "permission_denied"
            );
            assert!(app.prepared.contains_key(&handle));
        }
        let mut forged = envelope(&app);
        forged.grant = Some("forged".into());
        assert_eq!(
            app.dispatch(forged, &context(&session, 0), &mut |_| panic!("no GUI"))
                .unwrap_err()
                .code,
            "authentication_required"
        );
        let mut foreign_host = envelope(&app);
        foreign_host.instance = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            app.dispatch(foreign_host, &context(&session, 0), &mut |_| panic!(
                "no GUI"
            ))
            .unwrap_err()
            .code,
            "instance_changed"
        );
        assert_eq!(
            app.dispatch(envelope(&app), &context(&session, 1), &mut |_| panic!(
                "no GUI"
            ))
            .unwrap_err()
            .code,
            "instance_changed"
        );
        let (_other_temp, other_session, _other_app) = fixture();
        assert_eq!(
            app.dispatch(
                envelope(&app),
                &context(&other_session, 0),
                &mut |_| panic!("no GUI")
            )
            .unwrap_err()
            .code,
            "instance_changed"
        );
        assert!(app.prepared.contains_key(&handle));
        app.prepared.get_mut(&handle).unwrap().created = Instant::now() - Duration::from_secs(301);
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared {
                    prepared: handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
        assert!(app.prepared.contains_key(&handle));
    }

    #[test]
    fn cancel_prepared_cannot_cancel_consumed_apply_or_source_specific_candidates() {
        let (_temp, session, mut app) = fixture();
        let started = dispatch(
            &mut app,
            &session,
            create_request(&session, "Applied", revision(&session)),
        )
        .unwrap();
        let original = finish(&mut app, &session, started["operation"].as_str().unwrap());
        let handle = original["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        // A source-specific staged plan must not be released by this generic endpoint.
        app.prepared.get_mut(&handle).unwrap().operation = "resource.import3d.prepare".into();
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared {
                    prepared: handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "invalid_target"
        );
        assert!(app.prepared.contains_key(&handle));
        app.prepared.get_mut(&handle).unwrap().operation = "command.prepare.create".into();
        let applying = dispatch(
            &mut app,
            &session,
            Request::Apply {
                prepared: handle.clone(),
            },
        )
        .unwrap();
        assert!(!app.prepared.contains_key(&handle));
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared {
                    prepared: handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
        let applied = finish(&mut app, &session, applying["operation"].as_str().unwrap());
        assert_eq!(applied["receipt"]["result"]["status"], author_status());
        let history = session.history_state().unwrap();
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared { prepared: handle }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(
            app.take_completed_results().len(),
            1,
            "original Applied must still be consumed"
        );
        let save = dispatch(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::SaveAll,
                label: "Save review".into(),
                expected_revision: revision(&session),
            },
        )
        .unwrap();
        let review = finish(&mut app, &session, save["operation"].as_str().unwrap());
        let save_handle = review["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared {
                    prepared: save_handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "invalid_target"
        );
        assert!(app.prepared.contains_key(&save_handle));
    }

    #[test]
    fn real_session_prepare_apply_single_consumption_stale_revision_history_and_receipts() {
        let (_temp, session, mut app) = fixture();
        let initial = revision(&session);
        let started = dispatch(
            &mut app,
            &session,
            create_request(&session, "Draft", initial),
        )
        .unwrap();
        assert!(!app.is_mutating());
        assert!(app.has_work());
        let prepared = finish(&mut app, &session, started["operation"].as_str().unwrap());
        assert_eq!(prepared["receipt"]["state"], "completed", "{prepared}");
        let handle = prepared["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(revision(&session), initial);
        let applied = dispatch(
            &mut app,
            &session,
            Request::Apply {
                prepared: handle.clone(),
            },
        )
        .unwrap();
        assert!(app.is_mutating());
        let result = finish(&mut app, &session, applied["operation"].as_str().unwrap());
        assert_eq!(
            result["receipt"]["result"]["status"],
            author_status(),
            "{result}"
        );
        assert!(dispatch(&mut app, &session, Request::Apply { prepared: handle }).is_err());
        let completed = app.take_completed_results();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].project, session.manifest().project_id);
        #[cfg(not(feature = "memory-authoring-test"))]
        assert!(
            matches!(&completed[0].result, CompletedProjectOutcome::Command(result)
            if result.status == cell_project::ProjectCommandStatus::Applied)
        );
        #[cfg(feature = "memory-authoring-test")]
        assert!(
            matches!(&completed[0].result, CompletedProjectOutcome::SessionEdit(result)
            if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession)
        );
        let stale = dispatch(
            &mut app,
            &session,
            create_request(
                &session,
                "Stale",
                if cfg!(feature = "memory-authoring-test") {
                    ProjectRevision::new(initial.value() + 1)
                } else {
                    initial
                },
            ),
        )
        .unwrap();
        let rejected = finish(&mut app, &session, stale["operation"].as_str().unwrap());
        assert_eq!(rejected["receipt"]["state"], "failed");
        assert_eq!(rejected["receipt"]["error"]["code"], "revision_conflict");
        let now = revision(&session);
        let undo = dispatch(
            &mut app,
            &session,
            Request::History {
                redo: false,
                expected_revision: now,
            },
        )
        .unwrap();
        let undone = finish(&mut app, &session, undo["operation"].as_str().unwrap());
        assert_eq!(
            undone["receipt"]["result"]["status"],
            author_status(),
            "{undone}"
        );
        let unknown = dispatch(
            &mut app,
            &session,
            Request::Operation {
                operation: "not-in-this-instance".into(),
            },
        )
        .unwrap();
        assert_eq!(unknown["receipt"]["state"], "unknown");
        assert_eq!(unknown["retry_safe"], false);
    }
    #[test]
    fn unknown_request_schema_is_rejected_before_preparation_or_author_mutation() {
        let (_temp, session, mut app) = fixture();
        let before = revision(&session);
        let envelope = Envelope {
            schema_id: "unknown.request".into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: create_request(&session, "must-not-exist", before),
        };
        let error = app
            .dispatch(envelope, &context(&session, 0), &mut |_| {
                panic!("old transport must never invoke a view")
            })
            .unwrap_err();
        assert_eq!(error.code, "unsupported");
        assert_eq!(revision(&session), before);
        assert!(app.prepared.is_empty());
        assert!(app.receipts.is_empty());
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn reviewed_author_completion_keeps_original_source_cursor_and_unpublished_root() {
        let (_temp, session, mut app) = fixture();
        let published = revision(&session);
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let started = dispatch(
            &mut app,
            &session,
            create_request(&session, "AuthorReviewed", published),
        )
        .unwrap();
        let review = finish(&mut app, &session, started["operation"].as_str().unwrap());
        assert_eq!(review["receipt"]["state"], "completed", "{review}");
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        let handle = review["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        let applied = dispatch(
            &mut app,
            &session,
            Request::Apply {
                prepared: handle.clone(),
            },
        )
        .unwrap();
        let receipt = finish(&mut app, &session, applied["operation"].as_str().unwrap());
        assert_eq!(
            receipt["receipt"]["result"]["status"], "accepted_in_session",
            "{receipt}"
        );
        let results = app.take_completed_results();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].project, session.manifest().project_id);
        assert_eq!(results[0].session_generation, 0);
        assert!(ProjectSessionHandle::ptr_eq(&results[0].source, &session));
        let CompletedProjectOutcome::SessionEdit(result) = &results[0].result else {
            panic!("ordinary author completion must not be durable Applied");
        };
        assert_eq!(
            result.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(result.from, cursor);
        assert_eq!(result.to, session.edit_cursor().unwrap());
        assert_eq!(result.to.session, cursor.session);
        assert_eq!(result.to.seq, cursor.seq + 1);
        assert_eq!(result.published_revision, published);
        assert_eq!(revision(&session), published);
        assert!(
            !session
                .session_is_fully_published(session.manifest().project_id, result.to)
                .unwrap()
        );
        assert!(dispatch(&mut app, &session, Request::Apply { prepared: handle }).is_err());
    }
    #[cfg(feature = "memory-authoring-test")]
    fn dirty_ui_command(session: &ProjectSessionHandle) -> ProjectCommand {
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let created = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Reviewed UI".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "Create published save fixture".into(),
            revision(session),
        ))
        .unwrap();
        assert_eq!(created.status, cell_project::ProjectCommandStatus::Applied);
        let assets = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap();
        let asset = assets.assets[0].asset;
        let document =
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        let root = ui_editor::UiProjectAdapter::initial_root(asset);
        ProjectCommand::ApplySemanticAction {
            asset,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: cell_semantics::SemanticRef::document_path(
                    "ui.widget".parse().unwrap(),
                    asset.into_raw(),
                    cell_semantics::SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
                ),
                operation: "ui.widget_create".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([(
                    "ui.widget_kind".parse().unwrap(),
                    cell_semantics::SemanticValue::Text("button".into()),
                )]),
                expected_revision: Some(document.document_revision),
                dry_run: false,
            },
        }
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn author_history_and_opaque_save_use_reviewed_plans_and_original_receipts() {
        let (_temp, session, mut app) = fixture();
        let command = dirty_ui_command(&session);
        let published = revision(&session);
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let start = dispatch(
            &mut app,
            &session,
            Request::Prepare {
                command,
                label: "Review author UI".into(),
                expected_revision: published,
            },
        )
        .unwrap();
        let reviewed = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let handle = reviewed["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        let start = dispatch(&mut app, &session, Request::Apply { prepared: handle }).unwrap();
        let accepted = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(
            accepted["receipt"]["result"]["status"], "accepted_in_session",
            "{accepted}"
        );
        assert_eq!(session.edit_cursor().unwrap().seq, cursor.seq + 1);
        assert_eq!(
            session.history_state().unwrap().undo_len,
            history.undo_len + 1
        );
        for (redo, seq, undo_len, redo_len) in [
            (false, cursor.seq + 2, history.undo_len, 1),
            (true, cursor.seq + 3, history.undo_len + 1, 0),
        ] {
            let start = dispatch(
                &mut app,
                &session,
                Request::History {
                    redo,
                    expected_revision: published,
                },
            )
            .unwrap();
            let receipt = finish(&mut app, &session, start["operation"].as_str().unwrap());
            assert_eq!(
                receipt["receipt"]["result"]["status"], "accepted_in_session",
                "{receipt}"
            );
            assert_eq!(session.edit_cursor().unwrap().seq, seq);
            assert_eq!(session.history_state().unwrap().undo_len, undo_len);
            assert_eq!(session.history_state().unwrap().redo_len, redo_len);
            assert_eq!(revision(&session), published);
        }
        let expected = session.edit_cursor().unwrap();
        let before_save_history = session.history_state().unwrap();
        let start = dispatch(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::SaveAll,
                label: "Review save".into(),
                expected_revision: published,
            },
        )
        .unwrap();
        let reviewed = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(reviewed["receipt"]["state"], "completed", "{reviewed}");
        assert_eq!(
            reviewed["receipt"]["result"]["review"]["expected_edit"],
            json!(expected)
        );
        assert!(
            !reviewed["receipt"]["result"]["review"]["authorization_requirements"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(session.edit_cursor().unwrap(), expected);
        assert_eq!(session.history_state().unwrap(), before_save_history);
        assert_eq!(revision(&session), published);
        let handle = reviewed["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(matches!(
            app.prepared[&handle].plan,
            PreparedPlan::Save { .. }
        ));
        let start = dispatch(
            &mut app,
            &session,
            Request::Apply {
                prepared: handle.clone(),
            },
        )
        .unwrap();
        let saved = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(
            saved["receipt"]["result"]["command"]["status"], "applied",
            "{saved}"
        );
        assert_eq!(saved["receipt"]["result"]["saved_through"], json!(expected));
        assert_eq!(session.edit_cursor().unwrap(), expected);
        assert!(revision(&session) > published);
        assert!(app.prepared.is_empty());
        assert!(dispatch(&mut app, &session, Request::Apply { prepared: handle }).is_err());
        let completed = app.take_completed_results();
        assert_eq!(completed.len(), 4);
        assert!(
            completed
                .iter()
                .all(|result| ProjectSessionHandle::ptr_eq(&result.source, &session))
        );
        assert!(
            matches!(&completed[3].result, CompletedProjectOutcome::SessionSave(save)
            if save.saved_through == expected)
        );
        eprintln!(
            "author counters: published={} -> {}, seq={} -> {}, undo={} -> {}, prepared={}, live_sources={}",
            published.value(),
            revision(&session).value(),
            cursor.seq,
            expected.seq,
            history.undo_len,
            session.history_state().unwrap().undo_len,
            app.prepared.len(),
            completed.len()
        );
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn author_history_and_save_review_recheck_grants_cursor_ttl_and_budgets() {
        let (_temp, session, mut app) = fixture();
        let command = dirty_ui_command(&session);
        let published = revision(&session);
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let edit = prepare_plan(&source, command, "Seed accepted state".into(), published).unwrap();
        let CompletedProjectOutcome::SessionEdit(accepted) = edit.apply(&session).unwrap() else {
            panic!("author edit expected")
        };
        let cursor = accepted.to;
        let history = session.history_state().unwrap();
        for request in [
            Request::SaveAll {
                expected_revision: published,
            },
            Request::History {
                redo: false,
                expected_revision: published,
            },
        ] {
            let start = dispatch(&mut app, &session, request).unwrap();
            let done = app.rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let Finished::Prepared { plan: Ok(plan), .. } = &done.result else {
                panic!("expected reviewed plan")
            };
            assert!(!plan.authorization_requirements().unwrap().is_empty());
            app.tx.send(done).unwrap();
            let deny_affected =
                |_: &str, requirements: &[AuthorizationRequirement]| requirements.is_empty();
            app.pump(
                HostContext {
                    authorize: &deny_affected,
                    ..context(&session, 0)
                },
                &mut |_| panic!("no view"),
            );
            let id = start["operation"].as_str().unwrap();
            assert!(
                matches!(&app.receipts[id].state, OperationState::Failed { error } if error.code == "permission_denied")
            );
            assert_eq!(session.edit_cursor().unwrap(), cursor);
            assert_eq!(session.history_state().unwrap(), history);
            assert_eq!(revision(&session), published);
        }
        let start = dispatch(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::SaveAll,
                label: "Frozen save".into(),
                expected_revision: published,
            },
        )
        .unwrap();
        let reviewed = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let handle = reviewed["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        app.prepared.get_mut(&handle).unwrap().created = Instant::now() - Duration::from_secs(301);
        assert_eq!(
            dispatch(
                &mut app,
                &session,
                Request::Apply {
                    prepared: handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
        app.prepared.get_mut(&handle).unwrap().created = Instant::now();
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        prepare_plan(
            &source,
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: source.project },
                name: "Later".into(),
            },
            "Later author edit".into(),
            published,
        )
        .unwrap()
        .apply(&session)
        .unwrap();
        assert_eq!(
            dispatch(&mut app, &session, Request::Apply { prepared: handle })
                .unwrap_err()
                .code,
            "revision_conflict"
        );
        let before = session.edit_cursor().unwrap();
        let start = dispatch(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::SaveAll,
                label: "Budgeted save".into(),
                expected_revision: published,
            },
        )
        .unwrap();
        let reserved = app.prepared.values().map(|plan| plan.bytes).sum::<usize>();
        app.prepared.values_mut().next().unwrap().bytes += MAX_PREPARED_BYTES - reserved;
        let rejected = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(
            rejected["receipt"]["error"]["code"], "budget_exceeded",
            "{rejected}"
        );
        assert_eq!(session.edit_cursor().unwrap(), before);
        assert_eq!(revision(&session), published);
        assert!(app.take_completed_results().is_empty());
    }
    #[test]
    fn grants_busy_capacity_and_original_scope_are_checked_before_apply() {
        let (_temp, session, mut app) = fixture();
        let rev = revision(&session);
        let start = dispatch(&mut app, &session, create_request(&session, "Denied", rev)).unwrap();
        let review = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let handle = review["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        let authorize =
            |_: &str, requirements: &[AuthorizationRequirement]| requirements.is_empty();
        let ctx = HostContext {
            authorize: &authorize,
            ..context(&session, 0)
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: checked_test_request(
                &app,
                &session,
                0,
                Request::Apply {
                    prepared: handle.clone(),
                },
            ),
        };
        let error = app
            .dispatch(envelope, &ctx, &mut |_| Ok(json!({})))
            .unwrap_err();
        assert_eq!(error.code, "permission_denied");
        assert!(
            app.prepared.contains_key(&handle),
            "denial must not consume plan"
        );
        assert_eq!(revision(&session), rev);
        let ctx = HostContext {
            busy: true,
            admission: HostAdmission::default(),
            runtime_access: None,
            ..context(&session, 0)
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: checked_test_request(&app, &session, 0, create_request(&session, "Busy", rev)),
        };
        assert_eq!(
            app.dispatch(envelope, &ctx, &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "busy"
        );
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some("forged".into()),
            request: Request::State,
        };
        assert_eq!(
            app.dispatch(envelope, &context(&session, 0), &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "authentication_required"
        );
        for index in 0..MAX_OPERATIONS {
            app.receipts.insert(
                index.to_string(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state: OperationState::Pending,
                    changed: Instant::now(),
                },
            );
        }
        assert_eq!(
            dispatch(&mut app, &session, create_request(&session, "Full", rev))
                .unwrap_err()
                .code,
            "budget_exceeded"
        );
    }
    #[test]
    fn switching_session_retires_prepared_and_grant_but_retains_terminal_receipt() {
        let (_temp, session, mut app) = fixture();
        let rev = revision(&session);
        let start = dispatch(&mut app, &session, create_request(&session, "Old", rev)).unwrap();
        finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(app.prepared.len(), 1);
        let grant = app.grant.clone();
        app.pump(context(&session, 1), &mut |_| Ok(json!({})));
        assert!(app.prepared.is_empty());
        assert_ne!(app.grant, grant);
        assert!(
            app.receipts
                .contains_key(start["operation"].as_str().unwrap())
        );
    }
    #[test]
    fn peer_transport_reconnect_uses_same_host_session_without_opening_another() {
        let (_temp, session, mut app) = fixture();
        let instance = app.instance().clone();
        let client =
            std::thread::spawn(move || crate::automation::request(&instance, Request::State));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !client.is_finished() {
            app.pump(context(&session, 0), &mut |_| Ok(json!({})));
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(
            client.join().unwrap().unwrap()["project"],
            serde_json::to_value(session.manifest().project_id).unwrap()
        );
    }
    #[test]
    fn view_metadata_authorization_runs_before_gui_and_rechecks_exact_revision() {
        let (_temp, session, mut app) = fixture();
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let create = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "View".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "建立视图测试".into(),
            revision(&session),
        ))
        .unwrap();
        assert_eq!(create.status, cell_project::ProjectCommandStatus::Applied);
        let asset = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .assets[0]
            .asset;
        let started = dispatch(
            &mut app,
            &session,
            Request::View {
                intent: ViewIntent::ActivateDocument { asset },
            },
        )
        .unwrap();
        assert_eq!(started["receipt"]["state"], "pending");
        let mut calls = 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        let id = started["operation"].as_str().unwrap();
        while matches!(app.receipts[id].state, OperationState::Pending) {
            app.pump(context(&session, 0), &mut |intent| {
                assert!(
                    matches!(intent,ViewIntent::ActivateDocument{asset:target} if target==asset)
                );
                calls += 1;
                Ok(json!({"activated":true}))
            });
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(calls, 1);
        assert!(matches!(
            app.receipts[id].state,
            OperationState::Completed { .. }
        ));
        let second = dispatch(
            &mut app,
            &session,
            Request::View {
                intent: ViewIntent::ActivateDocument { asset },
            },
        )
        .unwrap();
        // Hold a completed authorized preflight while a GUI command advances the Head.
        let authorized = app.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let changed = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Changed".into(),
            },
            "视图授权期间修改版本".into(),
            revision(&session),
        ))
        .unwrap();
        assert_eq!(changed.status, cell_project::ProjectCommandStatus::Applied);
        app.tx.send(authorized).unwrap();
        let id = second["operation"].as_str().unwrap();
        while matches!(app.receipts[id].state, OperationState::Pending) {
            app.pump(context(&session, 0), &mut |_| {
                calls += 1;
                Ok(json!({}))
            });
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(calls, 1);
        assert!(
            matches!(&app.receipts[id].state,OperationState::Failed{error} if error.code=="revision_conflict"),
            "{:?}",
            app.receipts[id].state
        );
    }
    #[test]
    fn save_all_is_one_approved_prepare_then_apply() {
        let (temp, session, mut app) = fixture();
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let created = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "login".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "建立测试UI".into(),
            revision(&session),
        ))
        .unwrap();
        assert_eq!(created.status, cell_project::ProjectCommandStatus::Applied);
        let assets = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap();
        let asset = assets.assets[0].asset;
        let before =
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        let root = ui_editor::UiProjectAdapter::initial_root(asset);
        let edit = cell_semantics::SemanticActionRequest {
            request_id: cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
            target: cell_semantics::SemanticRef::document_path(
                "ui.widget".parse().unwrap(),
                asset.into_raw(),
                cell_semantics::SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
            ),
            operation: "ui.widget_create".parse().unwrap(),
            arguments: std::collections::BTreeMap::from([(
                "ui.widget_kind".parse().unwrap(),
                cell_semantics::SemanticValue::Text("button".into()),
            )]),
            expected_revision: Some(before.document_revision),
            dry_run: false,
        };
        let edited = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::ApplySemanticAction {
                asset,
                request: edit,
            },
            "测试修改UI".into(),
            before.project_revision,
        ))
        .unwrap();
        assert_eq!(
            edited.status,
            cell_project::ProjectCommandStatus::Applied,
            "{edited:?}"
        );
        assert!(
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap()
                .dirty
        );
        let rev = revision(&session);
        let started = dispatch(
            &mut app,
            &session,
            Request::SaveAll {
                expected_revision: rev,
            },
        )
        .unwrap();
        let result = finish(&mut app, &session, started["operation"].as_str().unwrap());
        let saved = &result["receipt"]["result"];
        assert_eq!(
            saved.get("command").unwrap_or(saved)["status"],
            "applied",
            "{result}"
        );
        assert!(
            app.prepared.is_empty(),
            "save must execute instead of handing out a new plan"
        );
        assert_eq!(app.take_completed_results().len(), 1);
        assert!(
            !pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap()
                .dirty
        );
        let observed =
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        assert_eq!(
            observed
                .snapshot
                .nodes
                .iter()
                .filter(|node| node.description.as_deref() == Some("Button"))
                .count(),
            1
        );
        let bytes = std::fs::read(
            temp.path()
                .join("Automation.cell")
                .join("Content")
                .join(assets.assets[0].relative_path.as_str()),
        )
        .unwrap();
        let decoded = ui_editor::UiProjectAdapter::new()
            .decode_layout(&bytes)
            .unwrap();
        assert_eq!(
            decoded
                .nodes
                .values()
                .filter(|node| node.tag == "Button")
                .count(),
            1
        );
        drop(app);
        drop(session);
        let reopened = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
                .open_project(
                    ProjectLocator::DesktopPath(temp.path().join("Automation.cell")),
                    cell_project::ProjectAccessMode::ReadOnly,
                ),
        )
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let after =
            pollster::block_on(reopened.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        assert!(!after.dirty);
        assert_eq!(after.snapshot.nodes.len(), observed.snapshot.nodes.len());
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn disconnected_client_does_not_cancel_write_and_duplicate_id_never_replays() {
        let temp = tempfile::tempdir().unwrap();
        use cell_project::ProjectStoreProvider;
        let session = pollster::block_on(
            cell_project::DesktopProjectStoreProvider::with_user_state_root(
                temp.path().join("state"),
            )
            .create_project(cell_project::ProjectCreateRequest {
                name: "Disconnect".into(),
                locator: Some(cell_project::ProjectLocator::DesktopPath(
                    temp.path().join("Disconnect.cell"),
                )),
            }),
        )
        .unwrap();
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        let ctx = || HostContext {
            session: Some(session.clone()),
            session_generation: 0,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|_, _| true,
        };
        let command = cell_project::ProjectCommand::CreateFolder {
            parent: cell_project::ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "Disconnected".into(),
        };
        let revision = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap()
        .project_revision;
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let plan = prepare_plan(&source, command.clone(), "断连测试".into(), revision).unwrap();
        let handle = uuid::Uuid::new_v4().to_string();
        app.prepared.insert(
            handle.clone(),
            Prepared {
                bytes: 0,
                generation: 0,
                operation: "command.prepare.create".into(),
                source,
                plan,
                created: Instant::now(),
            },
        );
        let id = uuid::Uuid::new_v4().to_string();
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: id.clone(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: checked_test_request(&app, &session, 0, Request::Apply { prepared: handle }),
        };
        let mut socket = std::os::unix::net::UnixStream::connect(&app.instance().socket).unwrap();
        let mut bytes = serde_json::to_vec(&envelope).unwrap();
        bytes.push(b'\n');
        socket.write_all(&bytes).unwrap();
        let accepted_deadline = Instant::now() + Duration::from_secs(5);
        while !app.receipts.contains_key(&id) {
            app.pump(ctx(), &mut |_| Ok(json!({})));
            assert!(Instant::now() < accepted_deadline);
            std::thread::yield_now();
        }
        // The one-envelope server may already close its side after admitting the write.
        if let Err(error) = socket.shutdown(std::net::Shutdown::Both) {
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::NotConnected,
                "unexpected disconnect failure: {error}"
            );
        }
        drop(socket);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.pump(ctx(), &mut |_| Ok(json!({})));
            if app
                .receipts
                .get(&id)
                .is_some_and(|receipt| !matches!(receipt.state, OperationState::Pending))
            {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Completed { .. }
        ));
        let completed = app.take_completed_results();
        #[cfg(not(feature = "memory-authoring-test"))]
        assert!(matches!(&completed[0].result,
            CompletedProjectOutcome::Command(result)
                if result.status == cell_project::ProjectCommandStatus::Applied));
        #[cfg(feature = "memory-authoring-test")]
        assert!(
            matches!(&completed[0].result, CompletedProjectOutcome::SessionEdit(result)
            if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession)
        );
        let repeat = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: id.clone(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: checked_test_request(
                &app,
                &session,
                0,
                Request::Prepare {
                    command,
                    label: "不会重放".into(),
                    expected_revision: revision,
                },
            ),
        };
        assert_eq!(
            app.dispatch(repeat, &ctx(), &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "already_submitted"
        );
        assert_eq!(session.history_state().unwrap().undo_len, 1);
    }
    #[test]
    fn unknown_provider_outcomes_and_pending_receipts_are_not_expired() {
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        for (id, state) in [
            (
                "unknown",
                OperationState::Failed {
                    error: BridgeError::new("unknown", "write outcome unknown"),
                },
            ),
            ("pending", OperationState::Pending),
            ("completed", OperationState::Completed { result: json!({}) }),
        ] {
            app.receipts.insert(
                id.into(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state,
                    changed: Instant::now() - Duration::from_secs(601),
                },
            );
        }
        app.pump(
            HostContext {
                session: None,
                session_generation: 0,
                state: json!({}),
                busy: false,
                admission: HostAdmission::default(),
                runtime_access: None,
                authorize: &|_, _| false,
            },
            &mut |_| Ok(json!({})),
        );
        assert!(app.receipts.contains_key("unknown"));
        assert!(app.receipts.contains_key("pending"));
        assert!(!app.receipts.contains_key("completed"));
    }
}

#[cfg(test)]
mod behavior_policy_tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    #[test]
    fn single_behavior_properties_and_external_fragments_are_excluded() {
        let mut ids = cell_id::SystemIdGenerator;
        let asset = ids.generate::<db::AssetId>();
        let root = ui_editor::UiProjectAdapter::initial_root(asset);
        let command = |operation: &str,
                       arguments: std::collections::BTreeMap<
            cell_semantics::SemanticName,
            cell_semantics::SemanticValue,
        >| cell_project::ProjectCommand::ApplySemanticAction {
            asset,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: cell_semantics::SemanticRef::document_path(
                    "ui.widget".parse().unwrap(),
                    asset.into_raw(),
                    cell_semantics::SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
                ),
                operation: operation.parse().unwrap(),
                arguments,
                expected_revision: Some(0),
                dry_run: false,
            },
        };
        for property in [
            "attribute.bind",
            "attribute.bind:text",
            "attribute.onClick",
            "attribute.command",
            "attribute.command-id",
        ] {
            let edit = command(
                "ui.property_set",
                std::collections::BTreeMap::from([(
                    "ui.property_name".parse().unwrap(),
                    cell_semantics::SemanticValue::Text(property.into()),
                )]),
            );
            assert_eq!(validate_command(&edit).unwrap_err().code, "unsupported");
        }
        let text = command(
            "ui.property_set",
            std::collections::BTreeMap::from([(
                "ui.property_name".parse().unwrap(),
                cell_semantics::SemanticValue::Text("attribute.text".into()),
            )]),
        );
        assert!(validate_command(&text).is_ok());
        let paste = command(
            "ui.widget_paste",
            std::collections::BTreeMap::from([(
                "ui.fragment".parse().unwrap(),
                cell_semantics::SemanticValue::Text("{}".into()),
            )]),
        );
        assert_eq!(validate_command(&paste).unwrap_err().code, "unsupported");
    }
}

#[cfg(test)]
mod acknowledgement_tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCommand, ProjectCreateRequest, ProjectEntryRef,
        ProjectLocator, ProjectRevision, ProjectStoreProvider,
    };
    fn fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation) {
        let temp = tempfile::tempdir().unwrap();
        let session = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
                .create_project(ProjectCreateRequest {
                    name: "Ack".into(),
                    locator: Some(ProjectLocator::DesktopPath(temp.path().join("Ack.cell"))),
                }),
        )
        .unwrap();
        (temp, session, Automation::start(Arc::new(|| {})).unwrap())
    }
    fn context(session: &ProjectSessionHandle, generation: u64) -> HostContext<'_> {
        HostContext {
            session: Some(session.clone()),
            session_generation: generation,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|_, _| true,
        }
    }
    fn dispatch(app: &mut Automation, session: &ProjectSessionHandle, request: Request) -> Reply {
        let request = checked_test_request(app, session, 0, request);
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            instance: app.instance().instance.clone(),
            request_id: uuid::Uuid::new_v4().to_string(),
            grant: Some(app.grant.clone()),
            request,
        };
        app.dispatch(envelope, &context(session, 0), &mut |_| Ok(json!({})))
    }
    fn run(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        request: Request,
    ) -> (String, Value) {
        let start = dispatch(app, session, request).unwrap();
        let id = start["operation"].as_str().unwrap().to_owned();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.pump(context(session, 0), &mut |_| Ok(json!({})));
            let result = dispatch(
                app,
                session,
                Request::Operation {
                    operation: id.clone(),
                },
            )
            .unwrap();
            if result["receipt"]["state"] != "pending" {
                assert_eq!(result["receipt"]["state"], "completed", "{result}");
                return (id, result["receipt"]["result"].clone());
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
    fn ack(app: &mut Automation, session: &ProjectSessionHandle, id: &str) {
        let result = dispatch(
            app,
            session,
            Request::OperationAck {
                operation: id.into(),
            },
        )
        .unwrap();
        assert_eq!(result["acknowledged"], true);
    }
    #[test]
    fn acknowledge_releases_payload_is_idempotent_and_keeps_original_deadline() {
        let (_temp, session, mut app) = fixture();
        let id = uuid::Uuid::new_v4().to_string();
        let terminal_at = Instant::now() - Duration::from_secs(599);
        app.receipts.insert(id.clone(),Receipt{bytes:100000,generation:0,state:OperationState::Completed{result:json!({"command_id":"projectcmd:original","status":"applied","revision":7,"secret_payload":"removed","prepared":"not-returned"})},changed:terminal_at});
        ack(&mut app, &session, &id);
        assert!(!app.receipts.contains_key(&id));
        assert_eq!(app.tombstones[&id].terminal_at, terminal_at);
        ack(&mut app, &session, &id);
        assert_eq!(app.tombstones[&id].terminal_at, terminal_at);
        assert_eq!(app.receipts.len(), 0);
        let lookup = dispatch(
            &mut app,
            &session,
            Request::Operation {
                operation: id.clone(),
            },
        )
        .unwrap();
        assert_eq!(lookup["receipt"]["state"], "acknowledged");
        assert!(!lookup.to_string().contains("secret_payload"));
        assert!(!lookup.to_string().contains("not-returned"));
        app.tombstones.get_mut(&id).unwrap().terminal_at =
            Instant::now() - Duration::from_secs(601);
        app.pump(context(&session, 0), &mut |_| Ok(json!({})));
        assert_eq!(
            dispatch(&mut app, &session, Request::Operation { operation: id }).unwrap()["receipt"]
                ["state"],
            "acknowledged"
        );
    }
    #[test]
    fn pending_unknown_and_uncertain_outcomes_cannot_be_acknowledged() {
        let (_temp, session, mut app) = fixture();
        let mut states = vec![OperationState::Pending, OperationState::Unknown];
        for code in [
            "unknown",
            "recovery_required",
            "faulted_session",
            "storage_unavailable",
            "transport",
        ] {
            states.push(OperationState::Failed {
                error: BridgeError::new(code, "not definite"),
            });
        }
        for (index, state) in states.into_iter().enumerate() {
            let id = index.to_string();
            app.receipts.insert(
                id.clone(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state,
                    changed: Instant::now(),
                },
            );
            assert_eq!(
                dispatch(
                    &mut app,
                    &session,
                    Request::OperationAck {
                        operation: id.clone()
                    }
                )
                .unwrap_err()
                .code,
                "not_terminal"
            );
            assert!(app.receipts.contains_key(&id));
        }
        assert!(app.tombstones.is_empty());
    }
    #[test]
    fn encoded_rejected_project_results_with_recovery_diagnostics_cannot_ack_or_expire() {
        let (_temp, session, mut app) = fixture();
        let history = cell_project::ProjectHistoryState::default();
        for (index, code) in [
            cell_project::ProjectErrorCode::RecoveryRequired,
            cell_project::ProjectErrorCode::FaultedSession,
        ]
        .into_iter()
        .enumerate()
        {
            let result = cell_project::ProjectCommandResult {
                command_id: cell_id::SystemIdGenerator.generate(),
                status: cell_project::ProjectCommandStatus::Rejected,
                revision: ProjectRevision::INITIAL,
                diff: cell_project::ProjectDiff::empty(ProjectRevision::INITIAL, history),
                history,
                diagnostics: vec![cell_project::ProjectDiagnostic::new(
                    code,
                    "recover before determining write outcome",
                )],
            };
            let encoded = serde_json::to_value(result).unwrap();
            assert_eq!(encoded["status"], "rejected");
            let id = format!("recovery_{index}");
            app.receipts.insert(
                id.clone(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state: OperationState::Completed { result: encoded },
                    changed: Instant::now() - Duration::from_secs(601),
                },
            );
            assert_eq!(
                dispatch(
                    &mut app,
                    &session,
                    Request::OperationAck {
                        operation: id.clone()
                    }
                )
                .unwrap_err()
                .code,
                "not_terminal"
            );
        }
        for code in ["unknown", "transport", "storage_unavailable"] {
            let id = format!("diagnostic_{code}");
            app.receipts.insert(
                id.clone(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state: OperationState::Completed {
                        result: json!({"status":"rejected","diagnostics":[{"code":code}]}),
                    },
                    changed: Instant::now() - Duration::from_secs(601),
                },
            );
            assert_eq!(
                dispatch(&mut app, &session, Request::OperationAck { operation: id })
                    .unwrap_err()
                    .code,
                "not_terminal"
            );
        }
        app.pump(context(&session, 0), &mut |_| Ok(json!({})));
        assert_eq!(app.receipts.len(), 5);
        assert!(app.tombstones.is_empty());
        let safe = OperationState::Completed {
            result: json!({"status":"rejected","diagnostics":[{"code":"permission_denied"}]}),
        };
        assert!(is_acknowledgeable(&safe));
    }
    #[test]
    fn oversized_typed_receipt_keeps_known_applied_proof_and_true_uncertain_source() {
        let (_temporary, session, mut app) = fixture();
        for (status, code, certain) in [
            (
                cell_project::ProjectCommandStatus::Applied,
                cell_project::ProjectErrorCode::OperationFailed,
                true,
            ),
            (
                cell_project::ProjectCommandStatus::Rejected,
                cell_project::ProjectErrorCode::RecoveryRequired,
                false,
            ),
        ] {
            let source = SourceLease::capture(session.clone(), 0).unwrap();
            let id = uuid::Uuid::new_v4().to_string();
            let result = cell_project::ProjectCommandResult {
                command_id: cell_id::SystemIdGenerator.generate(),
                status,
                revision: source.published_revision,
                diff: cell_project::ProjectDiff {
                    from_revision: source.published_revision,
                    to_revision: source.published_revision,
                    changes: Vec::new(),
                    history: Default::default(),
                },
                history: Default::default(),
                diagnostics: vec![cell_project::ProjectDiagnostic::new(
                    code,
                    "x".repeat(MAX_RESULT_BYTES),
                )],
            };
            app.receipts.insert(
                id.clone(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state: OperationState::Pending,
                    changed: Instant::now(),
                },
            );
            app.in_flight = true;
            app.mutating = true;
            app.tx
                .send(Completion {
                    id: id.clone(),
                    project: source.project,
                    generation: 0,
                    operation: "project.save_all".into(),
                    result: Finished::Project {
                        source,
                        result: Ok(CompletedProjectOutcome::Command(result)),
                    },
                })
                .unwrap();
            app.pump(context(&session, 0), &mut |_| panic!("no view"));
            let state = &app.receipts[&id].state;
            let OperationState::Completed { result } = state else {
                panic!("typed Core outcome must retain its known proof")
            };
            assert_eq!(result["result_body_omitted"], true);
            assert_eq!(result["complete_diff"], false);
            assert_eq!(result["retry_safe"], false);
            assert_eq!(result["known_core_outcome"], certain);
            assert!(encode_bounded(state, 4096).is_ok());
            assert_eq!(is_acknowledgeable(state), certain);
            assert_eq!(app.unresolved_sources.contains_key(&id), !certain);
            let completed = app.take_completed_results();
            assert_eq!(
                completed.len(),
                1,
                "Host still consumes the complete original typed receipt"
            );
            let CompletedProjectOutcome::Command(typed) = &completed[0].result else {
                panic!("original outcome changed")
            };
            assert_eq!(typed.status, status);
            assert_eq!(typed.diagnostics[0].message.len(), MAX_RESULT_BYTES);
            if certain {
                app.acknowledge(&id, 0).unwrap();
                assert_eq!(
                    app.tombstones[&id].summary["result_body_omitted"], true,
                    "acknowledgment must not turn incomplete delivery into full success"
                );
                assert_eq!(app.tombstones[&id].summary["complete_diff"], false);
            } else {
                assert_eq!(app.acknowledge(&id, 0).unwrap_err().code, "not_terminal");
                assert!(ProjectSessionHandle::ptr_eq(
                    &app.unresolved_sources[&id].session,
                    &session
                ));
            }
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn discard_requires_nonempty_full_project_grant_before_core_noop_or_write() {
        let (_temporary, session, mut app) = fixture();
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let before = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let grant = |_: &str, requirements: &[AuthorizationRequirement]| requirements.is_empty();
        let request = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: Request::Checked {
                expected_context: source.context(&app.instance().instance),
                request: Box::new(Request::DiscardAll {
                    expected_revision: source.published_revision,
                }),
            },
        };
        let error = app
            .dispatch(
                request,
                &HostContext {
                    authorize: &grant,
                    ..context(&session, 0)
                },
                &mut |_| panic!("no view"),
            )
            .unwrap_err();
        assert_eq!(error.code, "permission_denied");
        assert_eq!(session.edit_cursor().unwrap(), before);
        assert_eq!(session.history_state().unwrap(), history);
        assert!(app.receipts.is_empty());
        assert!(app.take_completed_results().is_empty());
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn unknown_save_reconciliation_never_freezes_a_new_candidate_or_clears_failed_proof() {
        let (_temporary, session, mut app) = fixture();
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let original_context = source.context(&app.instance().instance);
        let cursor = source.author_cursor.unwrap();
        let published = source.published_revision;
        let mut retained = source;
        retained.original_write = Some(OriginalWrite::Save {
            command_id: cell_id::SystemIdGenerator.generate(),
            scope: cell_project::ProjectSessionSaveScope::Project,
            label: "Original lost provider reply".into(),
            requirements: Vec::new(),
        });
        let original = uuid::Uuid::new_v4().to_string();
        app.unresolved_sources.insert(original.clone(), retained);
        app.receipts.insert(
            original.clone(),
            Receipt {
                bytes: 0,
                generation: 0,
                state: OperationState::Unknown,
                changed: Instant::now(),
            },
        );
        let history = session.history_state().unwrap();
        let missing = app.dispatch(
            Envelope {
                schema_id: REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                request_id: uuid::Uuid::new_v4().to_string(),
                instance: app.instance().instance.clone(),
                grant: Some(app.grant.clone()),
                request: Request::RecoveryReconcile {
                    operation: original.clone(),
                },
            },
            &context(&session, 0),
            &mut |_| panic!("no view"),
        );
        assert_eq!(missing.unwrap_err().code, "context_required");
        let started = app
            .dispatch(
                Envelope {
                    schema_id: REQUEST_SCHEMA_ID.into(),
                    version: PROTOCOL_VERSION,
                    request_id: uuid::Uuid::new_v4().to_string(),
                    instance: app.instance().instance.clone(),
                    grant: Some(app.grant.clone()),
                    request: Request::Checked {
                        expected_context: original_context,
                        request: Box::new(Request::RecoveryReconcile {
                            operation: original.clone(),
                        }),
                    },
                },
                &context(&session, 0),
                &mut |_| panic!("no view"),
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let done = loop {
            app.pump(context(&session, 0), &mut |_| panic!("no view"));
            let done = dispatch(
                &mut app,
                &session,
                Request::Operation {
                    operation: started["operation"].as_str().unwrap().into(),
                },
            )
            .unwrap();
            if done["receipt"]["state"] != "pending" {
                break done;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        };
        assert_eq!(done["receipt"]["state"], "failed", "{done}");
        assert_eq!(done["receipt"]["error"]["code"], "recovery_required");
        assert!(app.unresolved_sources.contains_key(&original));
        assert!(matches!(
            app.receipts[&original].state,
            OperationState::Unknown
        ));
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(
            cell_project::ProjectRevision::new(
                session.current_explorer_snapshot().unwrap().generation
            ),
            published
        );
        assert_eq!(session.history_state().unwrap(), history);
        assert!(app.take_completed_results().is_empty());
    }

    #[test]
    fn nested_save_unknowns_retain_original_source_and_never_allow_ack_or_retry() {
        let (_temp, session, mut app) = fixture();
        for code in [
            "unknown",
            "transport",
            "storage_unavailable",
            "recovery_required",
            "faulted_session",
        ] {
            let id = uuid::Uuid::new_v4().to_string();
            let source = SourceLease::capture(session.clone(), 0).unwrap();
            let state = OperationState::Completed {
                result: json!({
                    "command":{"status":"rejected","diagnostics":[{"code":code}]},
                    "saved_through":{"session":"retained","seq":1},
                }),
            };
            assert!(!is_acknowledgeable(&state));
            app.unresolved_sources.insert(id.clone(), source);
            app.receipts.insert(
                id.clone(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state,
                    changed: Instant::now() - Duration::from_secs(601),
                },
            );
            assert_eq!(app.acknowledge(&id, 0).unwrap_err().code, "not_terminal");
            let envelope = Envelope {
                schema_id: REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                instance: app.instance().instance.clone(),
                request_id: id.clone(),
                grant: Some(app.grant.clone()),
                request: checked_test_request(
                    &app,
                    &session,
                    0,
                    Request::SaveAll {
                        expected_revision: ProjectRevision::INITIAL,
                    },
                ),
            };
            assert_eq!(
                app.dispatch(envelope, &context(&session, 0), &mut |_| panic!("no view"))
                    .unwrap_err()
                    .code,
                "already_submitted"
            );
        }
        app.pump(context(&session, 0), &mut |_| panic!("no view"));
        assert_eq!(app.receipts.len(), 5);
        assert_eq!(app.unresolved_sources.len(), 5);
        assert!(
            app.has_unresolved_project_results(),
            "close must retain indeterminate original writes"
        );
        assert!(
            app.unresolved_sources
                .values()
                .all(|source| ProjectSessionHandle::ptr_eq(&source.session, &session))
        );
        assert!(app.tombstones.is_empty());
    }
    #[test]
    fn tombstones_reject_old_ids_across_generations_without_disclosing_payload() {
        let (_temp, session, mut app) = fixture();
        let id = uuid::Uuid::new_v4().to_string();
        app.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: 0,
                state: OperationState::Completed {
                    result: json!({"revision":99,"secret":"hidden"}),
                },
                changed: Instant::now(),
            },
        );
        ack(&mut app, &session, &id);
        app.pump(context(&session, 1), &mut |_| Ok(json!({})));
        for request in [
            Request::Operation {
                operation: id.clone(),
            },
            Request::OperationAck {
                operation: id.clone(),
            },
        ] {
            let envelope = Envelope {
                schema_id: crate::automation::protocol::REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                instance: app.instance().instance.clone(),
                request_id: uuid::Uuid::new_v4().to_string(),
                grant: Some(app.grant.clone()),
                request,
            };
            let error = app
                .dispatch(envelope, &context(&session, 1), &mut |_| Ok(json!({})))
                .unwrap_err();
            assert_eq!(error.code, "instance_changed");
            assert!(!error.message.contains("hidden"));
        }
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            instance: app.instance().instance.clone(),
            request_id: id.clone(),
            grant: Some(app.grant.clone()),
            request: Request::Catalog {
                query: cell_project::ProjectAssetQuery::new(session.manifest().project_id),
            },
        };
        assert_eq!(
            app.dispatch(envelope, &context(&session, 1), &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "already_submitted"
        );
        assert!(!app.has_work());
    }
    #[test]
    fn admission_reserves_tombstones_and_backpressure_cannot_block_existing_ack() {
        let (_temp, session, mut app) = fixture();
        for index in 0..MAX_TOMBSTONES - 1 {
            app.tombstones.insert(
                index.to_string(),
                Tombstone {
                    generation: 0,
                    acknowledged: true,
                    terminal_at: Instant::now(),
                    summary: json!({}),
                },
            );
        }
        let id = uuid::Uuid::new_v4().to_string();
        app.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: 0,
                state: OperationState::Completed { result: json!({}) },
                changed: Instant::now(),
            },
        );
        assert_eq!(
            dispatch(
                &mut app,
                &session,
                Request::Catalog {
                    query: cell_project::ProjectAssetQuery::new(session.manifest().project_id)
                }
            )
            .unwrap_err()
            .code,
            "budget_exceeded"
        );
        ack(&mut app, &session, &id);
        assert_eq!(app.tombstones.len(), MAX_TOMBSTONES);
        assert!(app.receipts.is_empty());
    }
    #[test]
    fn uuid_aliases_cannot_replay_acked_operations_and_summary_is_bounded() {
        let (_temp, session, mut app) = fixture();
        let id = uuid::Uuid::new_v4().to_string();
        app.receipts.insert(id.clone(),Receipt{bytes:0,generation:0,state:OperationState::Completed{result:json!({"status":"\n".repeat(128),"command_id":"\r".repeat(128),"private":"payload"})},changed:Instant::now()});
        ack(&mut app, &session, &id);
        assert!(encode_bounded(&app.tombstones[&id].summary, MAX_TOMBSTONE_SUMMARY_BYTES).is_ok());
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            instance: app.instance().instance.clone(),
            request_id: id.to_uppercase(),
            grant: Some(app.grant.clone()),
            request: Request::Catalog {
                query: cell_project::ProjectAssetQuery::new(session.manifest().project_id),
            },
        };
        assert_eq!(
            app.dispatch(envelope, &context(&session, 0), &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "already_submitted"
        );
        assert_eq!(
            dispatch(
                &mut app,
                &session,
                Request::OperationAck {
                    operation: id.to_uppercase()
                }
            )
            .unwrap()["acknowledged"],
            true
        );
    }
    #[test]
    fn bridge_entrypoint_query_and_prepared_write_use_registered_policy_and_original_revision() {
        let (_temp, session, mut app) = fixture();
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        session
            .register_entrypoint_policy(cell_project::ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![db::AssetKind::Custom("ui".into())],
            })
            .unwrap();
        let revision = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap()
        .project_revision;
        let created = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Main".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "建立入口测试".into(),
            revision,
        ))
        .unwrap();
        assert_eq!(created.status, cell_project::ProjectCommandStatus::Applied);
        let asset = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .assets[0]
            .asset;
        let (id, review) = run(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::SetEntrypoint {
                    role: "main".into(),
                    asset: Some(asset),
                },
                label: "公开命令设置main".into(),
                expected_revision: created.revision,
            },
        );
        ack(&mut app, &session, &id);
        let (id, result) = run(
            &mut app,
            &session,
            Request::Apply {
                prepared: review["prepared"].as_str().unwrap().to_owned(),
            },
        );
        ack(&mut app, &session, &id);
        assert_eq!(
            result["status"],
            if cfg!(feature = "memory-authoring-test") {
                "accepted_in_session"
            } else {
                "applied"
            }
        );
        let published = result
            .get("published_revision")
            .unwrap_or(&result["revision"])
            .clone();
        let (id, entry) = run(
            &mut app,
            &session,
            Request::Entrypoint {
                query: cell_project::ProjectEntrypointQuery {
                    project: session.manifest().project_id,
                    expected_revision: ProjectRevision::new(published.as_u64().unwrap()),
                    role: "main".into(),
                },
            },
        );
        ack(&mut app, &session, &id);
        assert_eq!(
            entry["entry"]["asset"],
            serde_json::to_value(asset).unwrap()
        );
        assert_eq!(entry["project_revision"], published);
        assert_eq!(entry["policy"]["allowed_kinds"], json!([{"custom":"ui"}]));
    }
    #[test]
    fn five_hundred_query_prepare_apply_cycles_with_ack_keep_active_slots_free() {
        let (_temp, session, mut app) = fixture();
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let revision = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap()
        .project_revision;
        let created = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Counter".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "建立ack压力测试资源".into(),
            revision,
        ))
        .unwrap();
        assert_eq!(created.status, cell_project::ProjectCommandStatus::Applied);
        let asset = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .assets[0]
            .asset;
        let mut consumed = None;
        for index in 0..500 {
            let (query_id, query) = run(
                &mut app,
                &session,
                Request::Query {
                    query: cell_project::ProjectDomainQuery::new(asset),
                },
            );
            ack(&mut app, &session, &query_id);
            let target: cell_semantics::SemanticRef = serde_json::from_value(
                query["snapshot"]["nodes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|node| node["reference"]["kind"] == "ui.widget")
                    .unwrap()["reference"]
                    .clone(),
            )
            .unwrap();
            let request = cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: target.clone(),
                operation: "ui.properties_set".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([(
                    "ui.edits".parse().unwrap(),
                    cell_semantics::SemanticValue::List(vec![
                        cell_semantics::SemanticValue::Object(std::collections::BTreeMap::from([
                            (
                                "ui.node".parse().unwrap(),
                                cell_semantics::SemanticValue::Reference(Box::new(target.clone())),
                            ),
                            (
                                "ui.property_name".parse().unwrap(),
                                cell_semantics::SemanticValue::Text("name".into()),
                            ),
                            (
                                "ui.property_value".parse().unwrap(),
                                cell_semantics::SemanticValue::Text(format!("iteration_{index}")),
                            ),
                        ])),
                    ]),
                )]),
                expected_revision: Some(query["document_revision"].as_u64().unwrap()),
                dry_run: false,
            };
            let (prepared_id, review) = run(
                &mut app,
                &session,
                Request::Prepare {
                    command: ProjectCommand::ApplySemanticAction { asset, request },
                    label: format!("连续确认第{index}次"),
                    expected_revision: ProjectRevision::new(
                        query["project_revision"].as_u64().unwrap(),
                    ),
                },
            );
            let handle = review["prepared"].as_str().unwrap().to_owned();
            ack(&mut app, &session, &prepared_id);
            let (applied_id, applied) = run(
                &mut app,
                &session,
                Request::Apply {
                    prepared: handle.clone(),
                },
            );
            assert_eq!(
                applied["status"],
                if cfg!(feature = "memory-authoring-test") {
                    "accepted_in_session"
                } else {
                    "applied"
                }
            );
            ack(&mut app, &session, &applied_id);
            consumed = Some(handle);
            assert!(app.receipts.is_empty());
            assert!(app.prepared.is_empty());
            let results = app.take_completed_results();
            assert_eq!(results.len(), 1);
        }
        assert_eq!(app.tombstones.len(), 1500);
        assert_eq!(
            dispatch(
                &mut app,
                &session,
                Request::Apply {
                    prepared: consumed.unwrap()
                }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
    }
}

#[cfg(test)]
mod p4_context_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    #[test]
    fn equal_generation_cannot_substitute_another_current_project() {
        let expected = SystemIdGenerator.generate();
        assert!(require_runtime_delivery_project(expected, expected).is_ok());
        assert_eq!(
            require_runtime_delivery_project(expected, SystemIdGenerator.generate())
                .unwrap_err()
                .code,
            "instance_changed"
        );
    }
    #[test]
    fn p4_capabilities_report_the_actual_private_operation_grant() {
        let ctx = HostContext {
            session: None,
            session_generation: 0,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|operation, _| operation == "run.observe",
        };
        let capabilities = host_capabilities(&ctx);
        for (name, ..) in crate::automation::schema::debug_inspection_inputs() {
            assert_eq!(capabilities["operation_grants"][name], false);
        }
        assert_eq!(capabilities["operation_grants"]["run.observe"], true);
        assert_eq!(capabilities["write_enabled"], false);
    }
}
