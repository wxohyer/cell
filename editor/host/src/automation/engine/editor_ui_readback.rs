//! Re-authorize cached UI delivery without replaying any input.
use super::*;
impl Automation {
    pub(in crate::automation::engine) fn start_editor_ui_readback(
        &mut self,
        incoming: crate::automation::native::Incoming,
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
                return Err(editor_error("instance_changed"));
            }
            if incoming.envelope.grant.as_deref() != Some(&self.grant) {
                return Err(editor_error("permission_denied"));
            }
            let header = self
                .private_editor_ui_receipts
                .get(&id)
                .cloned()
                .ok_or_else(|| editor_error("instance_changed"))?;
            let source = header
                .source
                .as_ref()
                .ok_or_else(|| editor_error("instance_changed"))?;
            source.check_origin(ctx)?;
            if !(ctx.authorize)(header.access.operation(), &[requirement(source.context)])
                || (header.access == EditorUiAccess::Perform && !writes_enabled())
            {
                return Err(editor_error("permission_denied"));
            }
            let delivery =
                SourceLease::capture(source.source.session.clone(), ctx.session_generation)?;
            let receipt = self
                .receipts
                .get(&id)
                .ok_or_else(|| editor_error("instance_changed"))?;
            if receipt.generation != ctx.session_generation {
                return Err(editor_error("instance_changed"));
            }
            if matches!(receipt.state, OperationState::Pending) {
                // Pending contains no cached UI payload. Reading it must not
                // start metadata I/O that holds this same Session's resource
                // lock while the original UI input tries to validate/consume.
                delivery
                    .session
                    .authorize_asset_views(
                        delivery.project,
                        &[source.context.asset],
                        delivery.asset_revision()?,
                    )
                    .map_err(editor_authorization_error)?;
                if header.access == EditorUiAccess::Perform
                    && delivery
                        .session
                        .access_mode()
                        .map_err(editor_authorization_error)?
                        != cell_project::ProjectAccessMode::Writable
                {
                    return Err(editor_error("permission_denied"));
                }
                delivery.check(ctx)?;
                return Ok((header, delivery, true));
            }
            if ctx.busy || self.in_flight || self.private_reads_in_flight >= 16 {
                return Err(editor_error("busy"));
            }
            if header.access == EditorUiAccess::Observe {
                source.source.check(ctx)?;
            }
            Ok((header, delivery, false))
        })();
        let (header, delivery, pending) = match setup {
            Ok(v) => v,
            Err(e) => {
                let _ = incoming
                    .response
                    .send(Err(editor_error(&e.code).with_operation(id)));
                return;
            }
        };
        if pending {
            let _ = incoming.response.send(Ok(json!({
                "operation":id,"session_generation":delivery.generation,
                "receipt":{"state":"pending"},"retry_safe":false,
            })));
            return;
        }
        self.private_reads_in_flight += 1;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let asset = header
                .source
                .as_ref()
                .expect("checked source")
                .context
                .asset;
            let check = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pollster::block_on(delivery.session.read_asset_metadata(
                    delivery.project,
                    asset,
                    delivery.asset_revision()?,
                ))
                .map(|_| ())
                .map_err(|e| editor_error(&BridgeError::from(e).code))
            }))
            .unwrap_or_else(|_| Err(editor_error("permission_denied")));
            let _ = tx.send(Completion {
                id,
                project: delivery.project,
                generation: delivery.generation,
                operation: header.access.operation().into(),
                result: Finished::EditorUiReadback {
                    header,
                    response: incoming.response,
                    delivery,
                    check,
                },
            });
            wake();
        });
    }
    pub(in crate::automation::engine) fn finish_editor_ui_readback(
        &mut self,
        c: Completion,
        ctx: &HostContext<'_>,
        view: &mut dyn FnMut(ViewIntent) -> Reply,
    ) {
        self.private_reads_in_flight = self.private_reads_in_flight.saturating_sub(1);
        let Finished::EditorUiReadback {
            header,
            response,
            delivery,
            check,
        } = c.result
        else {
            unreachable!()
        };
        let result = (|| {
            check?;
            delivery.check(ctx)?;
            let source = header
                .source
                .as_ref()
                .ok_or_else(|| editor_error("instance_changed"))?;
            source.check_origin(ctx)?;
            if !(ctx.authorize)(header.access.operation(), &[requirement(source.context)])
                || (header.access == EditorUiAccess::Perform && !writes_enabled())
            {
                return Err(editor_error("permission_denied"));
            }
            if header.access == EditorUiAccess::Perform
                && delivery
                    .session
                    .access_mode()
                    .map_err(editor_authorization_error)?
                    != cell_project::ProjectAccessMode::Writable
            {
                return Err(editor_error("permission_denied"));
            }
            delivery
                .session
                .authorize_asset_views(
                    delivery.project,
                    &[source.context.asset],
                    delivery.asset_revision()?,
                )
                .map_err(editor_authorization_error)?;
            if header.access == EditorUiAccess::Observe {
                source.source.check(ctx)?;
                if let Some(generation) = &header.observation {
                    view(ViewIntent::EditorUiReadback {
                        expected_generation: generation.clone(),
                    })?;
                }
            }
            // Bind the completed delivery to its fresh stamp after authorization.
            delivery.check(ctx)?;
            let receipt = self.receipts.get(&c.id).ok_or_else(|| {
                BridgeError::new(
                    "acknowledged",
                    "editor UI receipt was released; input must not replay",
                )
            })?;
            if receipt.generation != ctx.session_generation {
                return Err(editor_error("instance_changed"));
            }
            Ok(
                json!({"operation":c.id,"session_generation":receipt.generation,
                "receipt":receipt.state,"retry_safe":false}),
            )
        })()
        .map_err(|error| editor_error(&error.code).with_operation(c.id));
        let _ = response.send(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCommand, ProjectCreateRequest, ProjectLocator,
        ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionExternalPort,
        ProjectSessionFuture, ProjectSessionPortError, ProjectSessionQueryPort,
    };
    struct AuthorizationGate {
        inner: ProjectSessionHandle,
        busy_once: Arc<AtomicBool>,
    }
    impl ProjectSessionQueryPort for AuthorizationGate {
        fn document_session(&self) -> Option<&dyn cell_project::ProjectDocumentSessionPort> {
            self.inner.document_session()
        }
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn author_cursor(
            &self,
        ) -> Result<Option<cell_project::ProjectEditCursor>, ProjectSessionPortError> {
            self.inner.author_cursor()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<cell_project::ProjectExplorerSnapshot, ProjectSessionPortError> {
            self.inner.current_explorer_snapshot()
        }
        fn history_state(
            &self,
        ) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
            self.inner.history_state()
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            self.inner.current_catalog()
        }
        fn authorize_asset_views(
            &self,
            project: db::ProjectId,
            assets: &[db::AssetId],
            revision: cell_project::ProjectRevision,
        ) -> Result<(), ProjectSessionPortError> {
            if self.busy_once.swap(false, Ordering::AcqRel) {
                return Err(ProjectSessionPortError::new(
                    cell_project::ProjectSessionErrorCode::Busy,
                    "authorize asset views",
                    "resource lock held by another real session operation",
                ));
            }
            self.inner.authorize_asset_views(project, assets, revision)
        }
    }
    impl ProjectSessionAdapterPort for AuthorizationGate {
        fn register_domain_adapter(
            &self,
            adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            self.inner.register_domain_adapter(adapter)
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            self.inner.registered_domain_adapter_count()
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            self.inner.registered_domain_names()
        }
    }
    impl ProjectSessionCommandPort for AuthorizationGate {
        fn execute_command<'a>(
            &'a self,
            command: ProjectCommand,
            label: String,
        ) -> ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
            self.inner.execute_command(command, label)
        }
    }
    impl ProjectSessionExternalPort for AuthorizationGate {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            self.inner.reload_external_changes()
        }
    }

    #[test]
    fn editor_ui_busy_delivery_keeps_consumed_result_and_retries_only_original_read() {
        let (_tmp, inner, context) = real_source_fixture();
        let query = pollster::block_on(
            inner.query_domain(cell_project::ProjectDomainQuery::new(context.asset)),
        )
        .unwrap();
        let target = query
            .snapshot
            .nodes
            .iter()
            .find(|node| blueprint_editor::parse_node_target(&node.reference).is_some())
            .unwrap()
            .reference
            .clone();
        let session: ProjectSessionHandle = Arc::new(AuthorizationGate {
            inner,
            busy_once: Arc::new(AtomicBool::new(true)),
        });
        let source = FrozenEditorUiSource {
            source: SourceLease::capture(session.clone(), 0).unwrap(),
            context,
            access: EditorUiAccess::SelectNode,
            deadline: Some(Instant::now() + EDITOR_UI_INPUT_TTL),
            live: Arc::new(AtomicBool::new(true)),
            authorized: Arc::new(AtomicBool::new(true)),
        };
        let header = EditorUiPrivateReceipt {
            source: Some(source),
            access: EditorUiAccess::SelectNode,
            observation: None,
        };
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let outcome = json!({"status":"selected","selected":target,"author_acceptance":"not_reported","retry_safe":false});
        app.receipts.insert(
            id.clone(),
            Receipt {
                generation: 0,
                bytes: 0,
                state: OperationState::Completed {
                    result: outcome.clone(),
                },
                changed: Instant::now(),
            },
        );
        app.private_editor_ui_receipts
            .insert(id.clone(), header.clone());
        let ctx = HostContext {
            session: Some(session.clone()),
            session_generation: 0,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|_, _| true,
        };
        for retry in [false, true] {
            let (sender, receiver) = mpsc::sync_channel(1);
            app.private_reads_in_flight = 1;
            app.finish_editor_ui_readback(
                Completion {
                    id: id.clone(),
                    project: context.project,
                    generation: 0,
                    operation: "editor.ui.select_node".into(),
                    result: Finished::EditorUiReadback {
                        header: header.clone(),
                        response: sender,
                        delivery: SourceLease::capture(session.clone(), 0).unwrap(),
                        check: Ok(()),
                    },
                },
                &ctx,
                &mut |_| panic!("a result read must never dispatch another UI action"),
            );
            let result = receiver.recv().unwrap();
            if retry {
                assert_eq!(result.unwrap()["receipt"]["result"], outcome);
            } else {
                let error = result.unwrap_err();
                assert_eq!(error.code, "busy");
                assert_eq!(error.operation.as_deref(), Some(id.as_str()));
            }
            assert_eq!(app.private_reads_in_flight, 0);
            assert!(
                matches!(&app.receipts[&id].state, OperationState::Completed { result } if result == &outcome)
            );
            assert!(app.editor_ui_lane.is_none());
        }
    }
    fn real_source_fixture() -> (tempfile::TempDir, ProjectSessionHandle, EditorUiContext) {
        let tmp = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(tmp.path().join("state"));
        crate::session_api::configure_product_provider(&provider).unwrap();
        let documents = pollster::block_on(
            cell_project::ProjectLifecycleCommands::trusted_local(&provider)
                .create_empty_document_project(ProjectCreateRequest {
                    name: "Pending".into(),
                    locator: Some(ProjectLocator::DesktopPath(tmp.path().join("Pending.cell"))),
                }),
        )
        .unwrap();
        let session =
            crate::session_api::mount_selected_document_session_port(documents, None, None)
                .unwrap();
        let created = pollster::block_on(session.execute_command(
            ProjectCommand::CreateAsset {
                parent: cell_project::ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Probe.bp".into(),
                kind: db::AssetKind::Blueprint,
            },
            "Create Pending input source".into(),
        ))
        .unwrap();
        assert_eq!(
            created.status,
            cell_project::ProjectCommandStatus::AcceptedInSession
        );
        let asset = created
            .diff
            .changes
            .iter()
            .find_map(|change| match change {
                cell_project::ProjectChange::EntryCreated { entry } => match entry.key {
                    cell_project::ProjectEntryRef::Asset { id } => Some(id),
                    _ => None,
                },
                _ => None,
            })
            .expect("created blueprint");
        let document =
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        let graph = document
            .snapshot
            .nodes
            .iter()
            .find_map(|n| {
                blueprint_editor::parse_graph_target(&n.reference).map(|(_, graph)| graph)
            })
            .unwrap();
        let lease = SourceLease::capture(session.clone(), 0).unwrap();
        let context = EditorUiContext {
            project: lease.project,
            asset,
            graph,
            project_revision: lease.asset_revision().unwrap(),
            document_revision: document.document_revision,
        };
        (tmp, session, context)
    }
    #[test]
    fn editor_ui_pending_read_is_synchronous_authorized_and_does_not_compete_with_input() {
        let (_tmp, session, context) = real_source_fixture();
        let lease = SourceLease::capture(session.clone(), 0).unwrap();
        let deadline = Instant::now() + EDITOR_UI_INPUT_TTL;
        let source = FrozenEditorUiSource {
            source: lease,
            context,
            access: EditorUiAccess::SelectNode,
            deadline: Some(deadline),
            live: Arc::new(AtomicBool::new(true)),
            authorized: Arc::new(AtomicBool::new(false)),
        };
        let mut a = Automation::start(Arc::new(|| {})).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        a.private_editor_ui_receipts.insert(
            id.clone(),
            EditorUiPrivateReceipt {
                source: Some(source.clone()),
                access: EditorUiAccess::SelectNode,
                observation: None,
            },
        );
        a.receipts.insert(
            id.clone(),
            Receipt {
                generation: 0,
                bytes: 0,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        a.editor_ui_lane = Some(EditorUiLane {
            operation: id.clone(),
            generation: 0,
            sequence: None,
            deadline,
            source: source.clone(),
            retiring: false,
        });
        let read = |a: &mut Automation, grant_ok: bool, authorized: bool, generation| {
            let envelope = Envelope {
                schema_id: REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                request_id: uuid::Uuid::new_v4().to_string(),
                instance: a.instance().instance.clone(),
                grant: grant_ok.then(|| a.grant.clone()),
                request: Request::Operation {
                    operation: id.clone(),
                },
            };
            let (tx, rx) = mpsc::sync_channel(1);
            let ctx = HostContext {
                session: Some(session.clone()),
                session_generation: generation,
                state: json!({}),
                busy: false,
                admission: HostAdmission::default(),
                runtime_access: None,
                authorize: &|_, _| authorized,
            };
            a.start_editor_ui_readback(
                crate::automation::native::Incoming {
                    envelope,
                    response: tx,
                },
                &ctx,
            );
            // No completion pump: the old metadata worker leaves this Empty.
            rx.try_recv()
                .expect("Pending must not spawn asynchronous metadata I/O")
        };
        let expected = json!({"operation":id,"session_generation":0,
            "receipt":{"state":"pending"},"retry_safe":false});
        assert_eq!(read(&mut a, true, true, 0).unwrap(), expected);
        assert_eq!(a.private_reads_in_flight, 0);
        a.in_flight = true; // The original request may still be authorizing.
        assert_eq!(read(&mut a, true, true, 0).unwrap(), expected);
        for (grant, authorized, generation, code) in [
            (false, true, 0, "permission_denied"),
            (true, false, 0, "permission_denied"),
            (true, true, 1, "instance_changed"),
        ] {
            let error = read(&mut a, grant, authorized, generation).unwrap_err();
            assert_eq!(error.code, code);
            assert_eq!(error.operation.as_deref(), Some(id.as_str()));
        }
        assert_eq!(a.private_reads_in_flight, 0);
        assert!(matches!(a.receipts[&id].state, OperationState::Pending));
        assert_eq!(a.editor_ui_lane.as_ref().unwrap().deadline, deadline);
        assert!(a.editor_ui_lane.as_ref().unwrap().sequence.is_none());
        assert!(source.live.load(Ordering::Acquire));
        assert!(!source.authorized.load(Ordering::Acquire));
    }
    #[test]
    fn editor_ui_denied_readback_keeps_original_consumed_receipt_private_and_never_dispatches() {
        let tmp = tempfile::tempdir().unwrap();
        let session = {
            let _path = tmp.path().join("Read.cell");
            let _provider = DesktopProjectStoreProvider::with_user_state_root(tmp.path().join("state"));
            let _source = pollster::block_on(
                cell_project::ProjectLifecycleCommands::trusted_local(&_provider)
                    .create_document_project(
                        ProjectCreateRequest {
                            name: "Readback".into(),
                            locator: Some(ProjectLocator::DesktopPath(_path.clone())),
                        },
                        cell_project::ProjectDocumentInitialState { main: None, assets: Vec::new() },
                    ),
            )
            .unwrap();
            let _session: ProjectSessionHandle = std::sync::Arc::new(crate::document_port::SelectedDocumentPort::mount(
                _source,
                None,
                Some(_path),
                std::time::Instant::now(),
            )
            .unwrap());
            _session
        };
        let lease = SourceLease::capture(session.clone(), 0).unwrap();
        let c = EditorUiContext {
            project: lease.project,
            asset: cell_id::SystemIdGenerator.generate(),
            graph: blueprint_editor::GraphTarget::Definition {
                definition: cell_id::SystemIdGenerator.generate(),
                graph: cell_id::SystemIdGenerator.generate(),
            },
            project_revision: lease.published_revision,
            document_revision: 1,
        };
        let source = FrozenEditorUiSource {
            source: lease,
            context: c,
            access: EditorUiAccess::Perform,
            deadline: Some(Instant::now() - Duration::from_secs(1)),
            live: Arc::new(AtomicBool::new(true)),
            authorized: Arc::new(AtomicBool::new(true)),
        };
        let mut a = Automation::start(Arc::new(|| {})).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        a.private_editor_ui_receipts.insert(
            id.clone(),
            EditorUiPrivateReceipt {
                source: Some(source),
                access: EditorUiAccess::Perform,
                observation: None,
            },
        );
        a.receipts.insert(id.clone(),Receipt{generation:0,bytes:10,state:OperationState::Completed{result:json!({"status":"ui_consumed","dispatched":true,"private-test-marker":"not-delivered"})},changed:Instant::now()});
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: a.instance().instance.clone(),
            grant: Some(a.grant.clone()),
            request: Request::Operation {
                operation: id.clone(),
            },
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let ctx = HostContext {
            session: Some(session),
            session_generation: 0,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|_, _| false,
        };
        a.start_editor_ui_readback(
            crate::automation::native::Incoming {
                envelope,
                response: tx,
            },
            &ctx,
        );
        let e = rx.recv().unwrap().unwrap_err();
        assert_eq!(e.code, "permission_denied");
        assert_eq!(e.operation.as_deref(), Some(id.as_str()));
        assert!(e.message.contains("may already be consumed"));
        assert!(!e.message.contains("not-delivered"));
        assert!(matches!(
            a.receipts[&id].state,
            OperationState::Completed { .. }
        ));
        assert_eq!(a.private_reads_in_flight, 0);
        assert!(!a.has_work());
    }
}
