//! Synchronous Host dispatch for personal configuration, independent of live runtime grants.
use super::*;
use crate::automation::BreakpointIntent;

impl Automation {
    pub(super) fn dispatch_breakpoints(
        &mut self,
        intent: BreakpointIntent,
        request_id: String,
        ctx: &HostContext<'_>,
        view: &mut dyn FnMut(ViewIntent) -> Reply,
    ) -> Reply {
        intent.validate_host(
            ctx.session
                .as_ref()
                .map(|session| session.manifest().project_id),
            ctx.session_generation,
        )?;
        if !(ctx.authorize)(intent.operation(), &[]) {
            return denied();
        }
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
            || self
                .receipts
                .values()
                .map(|receipt| receipt.bytes)
                .sum::<usize>()
                + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full",
            ));
        }
        // The callback executes on this Host pump, rechecks its binding, and calls the
        // same Controller API as GUI. It does not enqueue a ProjectCommand or install a Run.
        let mut result = view(ViewIntent::Breakpoints { control: intent });
        match &mut result {
            Ok(value) => value["operation"] = json!(request_id),
            Err(error) => error.operation = Some(request_id.clone()),
        }
        let state = match &result {
            Ok(value) => OperationState::Completed {
                result: value.clone(),
            },
            Err(error) => OperationState::Failed {
                error: error.clone(),
            },
        };
        // Retain a terminal receipt even if response encoding fails after acceptance.
        let encoded = encode_bounded(&state, MAX_RESULT_BYTES);
        self.receipts.insert(
            request_id.clone(),
            Receipt {
                bytes: encoded.as_ref().map_or(MAX_RESULT_BYTES, Vec::len),
                generation: ctx.session_generation,
                state,
                changed: Instant::now(),
            },
        );
        encoded.map_err(|error| error.with_operation(request_id))?;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectLocator,
    };

    fn fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation) {
        let temp = tempfile::tempdir().unwrap();
        let session = {
            let _path = temp.path().join("Offline.cell");
            let _provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
            let _source = pollster::block_on(
                cell_project::ProjectLifecycleCommands::trusted_local(&_provider)
                    .create_document_project(
                        ProjectCreateRequest {
                            name: "Offline breakpoints".into(),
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
        (temp, session, Automation::start(Arc::new(|| {})).unwrap())
    }

    fn context(session: &ProjectSessionHandle) -> HostContext<'_> {
        HostContext {
            session: Some(session.clone()),
            session_generation: 7,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|_, _| true,
        }
    }

    fn clear(project: db::ProjectId) -> BreakpointIntent {
        BreakpointIntent::Clear {
            project,
            expected_session_generation: 7,
            expected_config_generation: 0,
        }
    }

    fn envelope(app: &Automation, request: Request, id: &str) -> Envelope {
        Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: id.into(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        }
    }

    #[test]
    fn offline_dispatch_returns_acceptance_receipt_and_never_a_project_command() {
        let (_temp, session, mut app) = fixture();
        let ctx = context(&session);
        let id = uuid::Uuid::new_v4().to_string();
        let request = Request::Breakpoints {
            intent: clear(session.manifest().project_id),
        };
        let request = envelope(&app, request, &id);
        let mut calls = 0;
        let result = app
            .dispatch(request.clone(), &ctx, &mut |intent| {
                calls += 1;
                assert!(matches!(
                    intent,
                    ViewIntent::Breakpoints {
                        control: BreakpointIntent::Clear { .. }
                    }
                ));
                Ok(json!({"accepted":true,"config_generation":1,"persistence_state":"unconfirmed"}))
            })
            .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(result["accepted"], true);
        assert_eq!(result["config_generation"], 1);
        assert_eq!(result["persistence_state"], "unconfirmed");
        assert!(result.get("saved").is_none());
        assert!(matches!(
            &app.receipts[&id].state,
            OperationState::Completed { .. }
        ));
        assert!(!app.is_mutating());
        assert!(app.take_completed_results().is_empty());
        let error = app
            .dispatch(request, &ctx, &mut |_| {
                panic!("duplicate request reached Host")
            })
            .unwrap_err();
        assert_eq!(error.code, "already_submitted");
    }

    #[test]
    fn engine_rejects_stale_bindings_live_only_grant_and_view_bypass() {
        let (_temp, session, mut app) = fixture();
        let project = session.manifest().project_id;
        let denied_live_only =
            |operation: &str, _: &[AuthorizationRequirement]| operation == "run.debug.breakpoints";
        let ctx = HostContext {
            authorize: &denied_live_only,
            ..context(&session)
        };
        let request = envelope(
            &app,
            Request::Breakpoints {
                intent: clear(project),
            },
            &uuid::Uuid::new_v4().to_string(),
        );
        assert_eq!(
            app.dispatch(request, &ctx, &mut |_| panic!("denied call reached Host"))
                .unwrap_err()
                .code,
            "permission_denied"
        );

        for (intent, generation) in [
            (clear(project), 8),
            (clear(cell_id::SystemIdGenerator.generate()), 7),
        ] {
            let ctx = HostContext {
                session_generation: generation,
                ..context(&session)
            };
            let request = envelope(
                &app,
                Request::Breakpoints { intent },
                &uuid::Uuid::new_v4().to_string(),
            );
            assert_eq!(
                app.dispatch(request, &ctx, &mut |_| panic!("stale request reached Host"))
                    .unwrap_err()
                    .code,
                "instance_changed"
            );
        }
        let request = envelope(
            &app,
            Request::View {
                intent: ViewIntent::Breakpoints {
                    control: clear(project),
                },
            },
            &uuid::Uuid::new_v4().to_string(),
        );
        assert_eq!(
            app.dispatch(request, &context(&session), &mut |_| panic!(
                "view bypass reached Host"
            ))
            .unwrap_err()
            .code,
            "invalid_request"
        );
    }
}
