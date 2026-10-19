//! Windowless deployment of the original Automation engine and Provider Session.
//!
//! No Controller, Widget, runtime, GPU or audio host is constructed. The owning
//! process must keep ticking after a client disconnects or a close is refused.
use crate::automation::{
    AdmissionGate, Automation, BridgeError, CompletedProjectOutcome, HostAdmission, HostContext,
    Instance,
};
use crate::session_api::{
    ProjectAuthoringMode, configure_product_session, inspect_authoring_capability,
};
use crate::session_recovery_host::SessionRecoveryHost;
use cell_project::{
    AuthorizationRequirement, DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommandStatus,
    ProjectLocator, ProjectSessionHandle, ProjectStoreProvider,
};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};

/// One long-lived writable binding. Dropping this object is permitted only after
/// `try_close` returns true. An error never authorizes discarding the Session.
pub struct HeadlessHost {
    // Retain the formal Provider and the exact original Session for the full lifetime.
    _provider: DesktopProjectStoreProvider,
    session: ProjectSessionHandle,
    canonical_path: PathBuf,
    automation: Automation,
    recovery: SessionRecoveryHost,
    close_requested: bool,
    receipt_error: Option<BridgeError>,
}

impl HeadlessHost {
    /// Open through the same Desktop provider/registry/lease used by the GUI.
    /// `--write` authorizes this Host grant; Core still checks every request.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, BridgeError> {
        let path = path.into();
        let canonical_path = path.canonicalize().map_err(|error| {
            BridgeError::new(
                if error.kind() == std::io::ErrorKind::NotFound {
                    "not_found"
                } else {
                    "storage_unavailable"
                },
                format!("resolve project path: {error}"),
            )
        })?;
        let provider = DesktopProjectStoreProvider::new();
        let session = pollster::block_on(provider.open_project(
            ProjectLocator::DesktopPath(canonical_path.clone()),
            ProjectAccessMode::Writable,
        ))
        .map_err(|error| {
            let code = serde_json::to_value(error.code())
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_else(|| "internal".into());
            BridgeError::new(&code, error.to_string())
        })?;
        Self::bind(provider, session, canonical_path, |project| {
            Automation::start_headless(Arc::new(|| {}), project, true)
        })
    }

    fn bind(
        provider: DesktopProjectStoreProvider,
        session: ProjectSessionHandle,
        canonical_path: PathBuf,
        engine: impl FnOnce(db::ProjectId) -> Result<Automation, BridgeError>,
    ) -> Result<Self, BridgeError> {
        configure_product_session(session.as_ref())?;
        let mut recovery = SessionRecoveryHost::default();
        // Match GUI activation ordering: retain the binding before capability probing.
        recovery.activate(&session);
        if inspect_authoring_capability(session.as_ref())?.mode != ProjectAuthoringMode::Session {
            return Err(BridgeError::unsupported(
                "writable headless service requires Session authoring",
            ));
        }
        let automation = engine(session.manifest().project_id)?;
        Ok(Self {
            _provider: provider,
            session,
            canonical_path,
            automation,
            recovery,
            close_requested: false,
            receipt_error: None,
        })
    }

    pub fn instance(&self) -> &Instance {
        self.automation.instance()
    }

    /// Startup policy is explicit: recovery flush runs, publication requires Save.
    pub fn startup_info(&self) -> Value {
        json!({
            "instance": self.instance(),
            "host_kind": "headless_session",
            "project": self.session.manifest().project_id,
            "session_generation": 1,
            "canonical_path": self.canonical_path.to_str(),
            "access": "writable",
            "author_mode": "session",
            "automatic_save": false,
            "recovery_flush": true,
        })
    }

    /// Pump original receipts first, then the shared recovery scheduler. Any error
    /// is an observation requiring the process to retain this object and continue.
    pub fn tick(&mut self) -> Result<(), BridgeError> {
        let session = self.session.clone();
        let project = session.manifest().project_id;
        let project_scope = "project"
            .parse::<cell_permission::ScopePath>()
            .ok()
            .and_then(|scope| scope.child(project.to_string()).ok());
        let writable = session
            .access_mode()
            .is_ok_and(|mode| mode == ProjectAccessMode::Writable);
        let gate = if self.close_requested || self.recovery.source_operation_in_flight(&session) {
            AdmissionGate::Pending
        } else {
            AdmissionGate::Ready
        };
        let authorize = |operation: &str, requirements: &[AuthorizationRequirement]| {
            supported_operation(operation)
                && crate::automation::authorization::authorize_host_operation(
                    operation,
                    requirements,
                    project_scope.as_ref(),
                    true,
                    writable,
                )
        };
        let mut state = self.startup_info();
        state["closing"] = json!(self.close_requested);
        state["observation_kind"] = json!("headless_session_state");
        state["author_state_source"] = json!("document.query");
        state["write_enabled"] = json!(writable && !self.close_requested);
        self.automation.pump(
            HostContext {
                session: Some(session),
                session_generation: 1,
                state,
                busy: false,
                admission: HostAdmission {
                    author_query: gate,
                    author_write: gate,
                    save_history: gate,
                    author_freeze: AdmissionGate::Pending,
                    saved_publication: AdmissionGate::Pending,
                },
                runtime_access: None,
                authorize: &authorize,
            },
            &mut |_| {
                Err(BridgeError::unsupported(
                    "this operation requires a GUI/runtime Host",
                ))
            },
        );
        self.consume_completed_results();
        let warning = self.recovery.tick(Some(project));
        if let Some(error) = self.receipt_error.clone() {
            return Err(error);
        }
        if let Some(warning) = warning {
            return Err(BridgeError::new("recovery_required", warning));
        }
        Ok(())
    }

    fn consume_completed_results(&mut self) {
        // Consume every receipt even if one reports a violated binding invariant.
        for completed in self.automation.take_completed_results() {
            if completed.project != self.session.manifest().project_id
                || completed.session_generation != 1
                || !ProjectSessionHandle::ptr_eq(&completed.source, &self.session)
            {
                self.receipt_error = Some(BridgeError::new(
                    "unknown",
                    "receipt binding differs; retain original authority and reconcile",
                ));
            }
            match completed.result {
                CompletedProjectOutcome::Command(_command) => {
                    // Durable effects/history are already installed by the original Core.
                }
                CompletedProjectOutcome::SessionEdit(edit) => {
                    self.recovery
                        .accepted(completed.project, completed.source, &edit);
                }
                CompletedProjectOutcome::SessionSave(save) => {
                    if save.command.status == ProjectCommandStatus::Applied {
                        self.recovery.published(
                            completed.project,
                            &completed.source,
                            save.saved_through,
                        );
                    }
                }
            }
        }
    }

    /// Stop admitting new author work while retaining already handed-off operations.
    pub fn request_close(&mut self) {
        self.automation.set_accepting_requests(false);
        self.close_requested = true;
    }
    pub fn is_close_requested(&self) -> bool {
        self.close_requested
    }

    fn resume_admission(&mut self) {
        self.close_requested = false;
        self.automation.set_accepting_requests(true);
    }

    /// True alone permits release. Pending work returns false. Unpublished or
    /// indeterminate state refuses close and resumes admission so clients can Save.
    pub fn try_close(&mut self) -> Result<bool, BridgeError> {
        if !self.close_requested {
            return Ok(false);
        }
        // The owning loop has already ticked; never drop the original write future.
        if !self.automation.close_is_drained() || self.recovery.has_pending_io() {
            return Ok(false);
        }
        if self.automation.has_unresolved_project_results() || self.receipt_error.is_some() {
            self.resume_admission();
            return Err(BridgeError::new(
                "unknown",
                "close refused: an original write result is unresolved; retain this session",
            ));
        }
        match crate::session_api::check_session_fully_published(
            self.session.as_ref(),
            self.session.manifest().project_id,
        ) {
            Ok(true) => {
                self.recovery.retire(&self.session);
                Ok(true)
            }
            Ok(false) => {
                self.resume_admission();
                Err(BridgeError::new(
                    "unpublished_state",
                    "close refused: session has unpublished author, catalog or settings state; explicitly save before closing",
                ))
            }
            Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => Ok(false),
            Err(error) => {
                self.resume_admission();
                Err(error.into())
            }
        }
    }
}

/// Host capability subset; the shared policy still checks all affected requirements.
fn supported_operation(operation: &str) -> bool {
    matches!(
        operation,
        "project.catalog"
            | "document.query"
            | "capabilities.discover"
            | "project.entrypoint"
            | "command.prepare.semantic"
            | "command.prepare.extract"
            | "command.prepare.create"
            | "command.prepare.rename"
            | "command.prepare.delete"
            | "command.prepare.move"
            | "command.prepare.duplicate"
            | "command.prepare.set_entrypoint"
            | "command.apply"
            | "project.save_all"
            | "document.save"
            | "history.undo"
            | "history.redo"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::{
        Envelope, Reply, Request,
        protocol::{AuthorContext, PROTOCOL_VERSION, REQUEST_SCHEMA_ID},
        transport::{InProcessClient, InProcessTransport, PendingResponse},
    };
    use cell_project::{
        ProjectAssetQuery, ProjectCommand, ProjectCreateRequest, ProjectEntryRef, ProjectRevision,
    };
    use std::time::{Duration, Instant};

    fn fixture() -> (tempfile::TempDir, HeadlessHost, InProcessClient) {
        let root = std::path::Path::new("/Volumes/App/codex/Cell-editor-cli/c4/c4a/host-tests");
        std::fs::create_dir_all(root).unwrap();
        let temporary = tempfile::Builder::new()
            .prefix("headless-")
            .tempdir_in(root)
            .unwrap();
        let path = temporary.path().join("host.cell");
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("user"));
        let session = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "Headless authority".into(),
            locator: Some(ProjectLocator::DesktopPath(path.clone())),
        }))
        .unwrap();
        let (transport, client) = InProcessTransport::new(Arc::new(|| {}));
        let host = HeadlessHost::bind(provider, session, path, |_| {
            Automation::with_transport(transport, Arc::new(|| {}))
        })
        .unwrap();
        (temporary, host, client)
    }

    fn enqueue(
        host: &HeadlessHost,
        client: &InProcessClient,
        grant: Option<&str>,
        request: Request,
    ) -> (String, PendingResponse) {
        let id = uuid::Uuid::new_v4().to_string();
        let response = client
            .enqueue(Envelope {
                schema_id: REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                request_id: id.clone(),
                instance: host.instance().instance.clone(),
                grant: grant.map(str::to_owned),
                request,
            })
            .unwrap();
        (id, response)
    }

    fn send(
        host: &mut HeadlessHost,
        client: &InProcessClient,
        grant: Option<&str>,
        request: Request,
    ) -> Reply {
        let (_, response) = enqueue(host, client, grant, request);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            host.tick().unwrap();
            if let Ok(reply) = response.try_recv() {
                return reply;
            }
            assert!(
                Instant::now() < deadline,
                "original request did not complete"
            );
            std::thread::yield_now();
        }
    }

    fn finish(host: &mut HeadlessHost, client: &InProcessClient, grant: &str, id: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let receipt = send(
                host,
                client,
                Some(grant),
                Request::Operation {
                    operation: id.into(),
                },
            )
            .unwrap();
            if receipt["receipt"]["state"] != "pending" {
                return receipt;
            }
            assert!(
                Instant::now() < deadline,
                "original operation did not complete"
            );
            std::thread::yield_now();
        }
    }

    fn authorized_context(
        host: &mut HeadlessHost,
        client: &InProcessClient,
        grant: &str,
    ) -> AuthorContext {
        let request = Request::Catalog {
            query: ProjectAssetQuery::new(host.session.manifest().project_id),
        };
        let started = send(host, client, Some(grant), request).unwrap();
        let receipt = finish(host, client, grant, started["operation"].as_str().unwrap());
        serde_json::from_value(receipt["receipt"]["result"]["context"].clone()).unwrap()
    }

    fn checked(context: &AuthorContext, request: Request) -> Request {
        Request::Checked {
            expected_context: context.clone(),
            request: Box::new(request),
        }
    }

    #[test]
    fn disconnected_apply_is_consumed_dirty_close_refuses_then_explicit_save_allows_release() {
        let (_temporary, mut host, client) = fixture();
        let attached = send(&mut host, &client, None, Request::Attach).unwrap();
        let grant = attached["grant"].as_str().unwrap().to_owned();
        let context = authorized_context(&mut host, &client, &grant);
        let before = host.session.edit_cursor().unwrap();
        let history = host.session.history_state().unwrap();
        let started = send(
            &mut host,
            &client,
            Some(&grant),
            checked(
                &context,
                Request::Prepare {
                    command: ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project {
                            id: context.project,
                        },
                        name: "Accepted after disconnect".into(),
                    },
                    label: "Headless folder".into(),
                    expected_revision: context.published_revision,
                },
            ),
        )
        .unwrap();
        let prepared = finish(
            &mut host,
            &client,
            &grant,
            started["operation"].as_str().unwrap(),
        );
        assert_eq!(
            host.session.edit_cursor().unwrap(),
            before,
            "query and prepare are read-only"
        );
        assert_eq!(host.session.history_state().unwrap(), history);
        let handle = prepared["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        let (operation, response) = enqueue(
            &host,
            &client,
            Some(&grant),
            checked(&context, Request::Apply { prepared: handle }),
        );
        host.tick().unwrap(); // hand off the original worker before simulating disconnect
        drop(response);
        let completed = finish(&mut host, &client, &grant, &operation);
        assert_eq!(
            completed["receipt"]["result"]["status"], "accepted_in_session",
            "{completed}"
        );
        assert_eq!(host.session.edit_cursor().unwrap().seq, before.seq + 1);
        assert_eq!(
            host.session.history_state().unwrap().undo_len,
            history.undo_len + 1
        );
        assert!(
            host.automation.take_completed_results().is_empty(),
            "Host consumed the typed result"
        );
        host.request_close();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            host.tick().unwrap();
            match host.try_close() {
                Err(error) => {
                    assert_eq!(error.code, "unpublished_state");
                    break;
                }
                Ok(false) => assert!(Instant::now() < deadline),
                Ok(true) => panic!("unpublished catalog state must retain the original Session"),
            }
            std::thread::yield_now();
        }
        assert!(!host.is_close_requested());
        let context = authorized_context(&mut host, &client, &grant);
        let accepted_cursor = host.session.edit_cursor().unwrap();
        let failed = send(
            &mut host,
            &client,
            Some(&grant),
            checked(
                &context,
                Request::Prepare {
                    command: ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project {
                            id: context.project,
                        },
                        name: "../invalid".into(),
                    },
                    label: "Rejected later edit".into(),
                    expected_revision: context.published_revision,
                },
            ),
        )
        .unwrap();
        let failed = finish(
            &mut host,
            &client,
            &grant,
            failed["operation"].as_str().unwrap(),
        );
        assert_eq!(failed["receipt"]["state"], "failed", "{failed}");
        assert_eq!(
            host.session.edit_cursor().unwrap(),
            accepted_cursor,
            "a later failed edit preserves the accepted prefix"
        );
        let started = send(
            &mut host,
            &client,
            Some(&grant),
            checked(
                &context,
                Request::SaveAll {
                    expected_revision: context.published_revision,
                },
            ),
        )
        .unwrap();
        let saved = finish(
            &mut host,
            &client,
            &grant,
            started["operation"].as_str().unwrap(),
        );
        assert_eq!(
            saved["receipt"]["result"]["command"]["status"], "applied",
            "{saved}"
        );
        host.request_close();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !host.try_close().unwrap() {
            host.tick().unwrap();
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }

    #[test]
    fn clean_close_drains_the_entire_bounded_ingress_queue_before_releasing_session() {
        let (_temporary, mut host, client) = fixture();
        let mut responses = Vec::new();
        for _ in 0..crate::automation::transport::REQUEST_QUEUE_CAPACITY {
            responses.push(enqueue(&host, &client, None, Request::Attach).1);
        }
        host.request_close();
        host.tick().unwrap(); // Engine consumes at most eight envelopes per pump.
        assert!(
            !host.try_close().unwrap(),
            "queued admitted envelopes still require definite replies"
        );
        let denied = client
            .enqueue(Envelope {
                schema_id: REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                request_id: uuid::Uuid::new_v4().to_string(),
                instance: host.instance().instance.clone(),
                grant: None,
                request: Request::Attach,
            })
            .err()
            .expect("the close barrier must reject new intake after a queue slot opens");
        assert_eq!(denied.code, "busy");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !host.try_close().unwrap() {
            host.tick().unwrap();
            assert!(Instant::now() < deadline);
        }
        for response in responses {
            assert!(
                response.try_recv().unwrap().is_ok(),
                "every admitted request receives its original reply"
            );
        }
    }

    #[test]
    fn missing_context_and_stale_context_do_not_replace_or_mutate_original_session() {
        let (_temporary, mut host, client) = fixture();
        let grant = send(&mut host, &client, None, Request::Attach).unwrap()["grant"]
            .as_str()
            .unwrap()
            .to_owned();
        let context = authorized_context(&mut host, &client, &grant);
        let cursor = host.session.edit_cursor().unwrap();
        let missing = send(
            &mut host,
            &client,
            Some(&grant),
            Request::SaveAll {
                expected_revision: context.published_revision,
            },
        )
        .unwrap_err();
        assert_eq!(missing.code, "context_required");
        let mut stale = context.clone();
        stale.published_revision = ProjectRevision::new(context.published_revision.value() + 1);
        let rejected = send(
            &mut host,
            &client,
            Some(&grant),
            checked(
                &stale,
                Request::SaveAll {
                    expected_revision: context.published_revision,
                },
            ),
        )
        .unwrap_err();
        assert_eq!(rejected.code, "revision_conflict");
        assert_eq!(host.session.edit_cursor().unwrap(), cursor);
        assert!(
            crate::session_api::check_session_fully_published(
                host.session.as_ref(),
                context.project
            )
            .unwrap()
        );
        host.request_close();
        assert!(host.try_close().unwrap());
    }
}
