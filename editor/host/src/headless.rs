//! Windowless deployment of the original Automation engine and Provider Session.
//!
//! No Controller, GPU or audio device is constructed. Optional runtime models
//! are initialized lazily only by explicit runtime controls. The owning
//! process must keep ticking after a client disconnects or a close is refused.
use crate::automation::{
    AdmissionGate, Automation, BridgeError, CompletedProjectOutcome, HostAdmission, HostContext,
    Instance,
};
#[cfg(feature = "memory-first-authoring")]
use crate::session_api::{ProjectAuthoringMode, inspect_authoring_capability};
use crate::session_api::configure_product_session;
#[cfg(feature = "memory-first-authoring")]
use crate::session_recovery_host::SessionRecoveryHost;
#[cfg(feature = "memory-first-authoring")]
use cell_project::ProjectCommandStatus;
use cell_project::{
    AuthorizationRequirement, DesktopProjectStoreProvider, ProjectAccessMode,
    ProjectLocator, ProjectSessionHandle, ProjectStoreProvider,
};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};

/// Pluggable windowless runtime driver injected by callers that enable runtime execution.
pub trait HeadlessRuntimeDriver {
    fn service(&mut self, delta: std::time::Duration, advance_clock: bool);
    fn access(&self) -> Option<crate::automation::RuntimeAccess>;
    fn handle(&mut self, intent: crate::automation::ViewIntent) -> crate::automation::Reply;
    fn request_close(&mut self);
    fn resume_admission(&mut self);
    fn is_drained(&self) -> bool;
}

/// Factory for lazy windowless runtime creation and static capability reporting.
pub trait HeadlessRuntimeFactory {
    fn capabilities(&self) -> Value;
    fn supports_operation(&self, operation: &str) -> bool;
    fn create(&self, session: ProjectSessionHandle) -> Box<dyn HeadlessRuntimeDriver>;
}

/// One long-lived writable binding. Dropping this object is permitted only after
/// `try_close` returns true. An error never authorizes discarding the Session.
pub struct HeadlessHost {
    // Retain the formal Provider and the exact original Session for the full lifetime.
    _provider: DesktopProjectStoreProvider,
    session: ProjectSessionHandle,
    canonical_path: PathBuf,
    automation: Automation,
    #[cfg(feature = "memory-first-authoring")]
    recovery: SessionRecoveryHost,
    close_requested: bool,
    receipt_error: Option<BridgeError>,
    runtime_factory: Option<Box<dyn HeadlessRuntimeFactory>>,
    runtime: Option<Box<dyn HeadlessRuntimeDriver>>,
}

impl HeadlessHost {
    /// Open through the same Desktop provider/registry/lease used by the GUI.
    /// `--write` authorizes this Host grant; Core still checks every request.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, BridgeError> {
        Self::open_inner(path, None)
    }

    /// Open a writable windowless Host with an explicit runtime driver factory.
    pub fn open_with_runtime(
        path: impl Into<PathBuf>,
        factory: Box<dyn HeadlessRuntimeFactory>,
    ) -> Result<Self, BridgeError> {
        Self::open_inner(path, Some(factory))
    }

    fn open_inner(
        path: impl Into<PathBuf>,
        runtime_factory: Option<Box<dyn HeadlessRuntimeFactory>>,
    ) -> Result<Self, BridgeError> {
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
        crate::session_api::configure_product_provider(&provider).map_err(|error| {
            let code = serde_json::to_value(error.code())
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_else(|| "internal".into());
            BridgeError::new(&code, error.to_string())
        })?;
        let doc_session = pollster::block_on(provider.open_document_project(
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
        let session = pollster::block_on(crate::session_api::mount_document_session_port(
            doc_session,
            Some(canonical_path.clone()),
            cell_project::ProjectDocumentSource::Author,
        ))?;
        Self::bind_with_runtime(
            provider,
            session,
            canonical_path,
            runtime_factory,
            |project| Automation::start_headless(Arc::new(|| {}), project, true),
        )
    }

    #[cfg(all(test, feature = "memory-first-authoring"))]
    fn bind(
        provider: DesktopProjectStoreProvider,
        session: ProjectSessionHandle,
        canonical_path: PathBuf,
        engine: impl FnOnce(db::ProjectId) -> Result<Automation, BridgeError>,
    ) -> Result<Self, BridgeError> {
        Self::bind_with_runtime(provider, session, canonical_path, None, engine)
    }

    fn bind_with_runtime(
        provider: DesktopProjectStoreProvider,
        session: ProjectSessionHandle,
        canonical_path: PathBuf,
        runtime_factory: Option<Box<dyn HeadlessRuntimeFactory>>,
        engine: impl FnOnce(db::ProjectId) -> Result<Automation, BridgeError>,
    ) -> Result<Self, BridgeError> {
        if session.document_session().is_none() {
            configure_product_session(session.as_ref())?;
        }
        #[cfg(feature = "memory-first-authoring")]
        let mut recovery = SessionRecoveryHost::default();
        // Match GUI activation ordering: retain the binding before capability probing.
        #[cfg(feature = "memory-first-authoring")]
        recovery.activate(&session);
        #[cfg(feature = "memory-first-authoring")]
        if !matches!(
            inspect_authoring_capability(session.as_ref())?.mode,
            ProjectAuthoringMode::Document | ProjectAuthoringMode::Session
        ) {
            return Err(BridgeError::unsupported(
                "writable headless service requires Document or Session authoring",
            ));
        }
        #[cfg(not(feature = "memory-first-authoring"))]
        if session.document_session().is_none() {
            return Err(BridgeError::unsupported(
                "writable headless service requires a V3 document project",
            ));
        }
        let mut automation = engine(session.manifest().project_id)?;
        automation.set_headless_runtime_enabled(runtime_factory.is_some());
        Ok(Self {
            _provider: provider,
            session,
            canonical_path,
            automation,
            #[cfg(feature = "memory-first-authoring")]
            recovery,
            close_requested: false,
            receipt_error: None,
            runtime_factory,
            runtime: None,
        })
    }

    pub fn runtime_capabilities(&self) -> Value {
        self.runtime_factory
            .as_ref()
            .map(|factory| factory.capabilities())
            .unwrap_or_else(|| json!({"enabled": false}))
    }

    pub fn instance(&self) -> &Instance {
        self.automation.instance()
    }

    /// Startup policy is explicit: recovery flush runs, publication requires Save.
    pub fn startup_info(&self) -> Value {
        let mut value = json!({
            "instance": self.instance(),
            "host_kind": "headless_session",
            "project": self.session.manifest().project_id,
            "session_generation": 1,
            "canonical_path": self.canonical_path.to_str(),
            "access": "writable",
            "author_mode": "session",
            "automatic_save": false,
            "recovery_flush": true,
        });
        value["runtime"] = self.runtime_capabilities();
        value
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
        #[cfg(feature = "memory-first-authoring")]
        let recovery_pending = self.recovery.has_pending_io();
        #[cfg(not(feature = "memory-first-authoring"))]
        let recovery_pending = false;
        let gate = if self.close_requested || recovery_pending {
            AdmissionGate::Pending
        } else {
            AdmissionGate::Ready
        };
        let runtime_factory = self.runtime_factory.as_deref();
        let authorize = |operation: &str, requirements: &[AuthorizationRequirement]| {
            supported_operation(operation, runtime_factory)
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
        if let Some(runtime) = &mut self.runtime {
            runtime.service(std::time::Duration::ZERO, false);
        }
        let runtime_access = self
            .runtime
            .as_deref()
            .and_then(HeadlessRuntimeDriver::access);
        let runtime_enabled = self.runtime_factory.is_some();
        let mut close_intent = false;
        let runtime_factory_ref = self.runtime_factory.as_deref();
        let runtime_slot = &mut self.runtime;
        self.automation.pump(
            HostContext {
                session: Some(session.clone()),
                session_generation: 1,
                state,
                busy: false,
                admission: HostAdmission {
                    author_query: gate,
                    author_write: gate,
                    save_history: gate,
                    author_freeze: if runtime_enabled {
                        gate
                    } else {
                        AdmissionGate::Pending
                    },
                    saved_publication: gate,
                },
                runtime_access,
                authorize: &authorize,
            },
            &mut |intent| {
                if matches!(intent, crate::automation::ViewIntent::SessionClose) {
                    close_intent = true;
                    return Ok(json!({"close_requested":true}));
                }
                if let Some(factory) = runtime_factory_ref {
                    if matches!(
                        intent,
                        crate::automation::ViewIntent::Runtime { .. }
                            | crate::automation::ViewIntent::RuntimePoll { .. }
                            | crate::automation::ViewIntent::VerifiedFunctionPackageExecution { .. }
                    ) {
                        return runtime_slot
                            .get_or_insert_with(|| factory.create(session.clone()))
                            .handle(intent);
                    }
                }
                Err(BridgeError::unsupported(
                    "this operation requires another Host capability",
                ))
            },
        );
        if close_intent {
            self.request_close();
        }
        self.consume_completed_results();
        #[cfg(feature = "memory-first-authoring")]
        let warning = self.recovery.tick_with_publication(
            Some(project),
            self.automation.is_mutating() || self.automation.has_unresolved_project_results(),
        );
        #[cfg(not(feature = "memory-first-authoring"))]
        let warning: Option<String> = None;
        if let Some(error) = self.receipt_error.clone() {
            return Err(error);
        }
        if let Some(warning) = warning {
            return Err(BridgeError::new("recovery_required", warning));
        }
        Ok(())
    }

    /// A normal platform time turn. Service/observe/poll never calls this method.
    /// No author clock or state changes; all simulation uses the original Player driver.
    pub fn advance_runtime(&mut self, delta: std::time::Duration) {
        if let Some(runtime) = &mut self.runtime {
            runtime.service(delta, true);
        }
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
                CompletedProjectOutcome::DocumentEdit { .. } => {
                    // V3 document edits are committed through ProjectDocumentSession.
                }
                #[cfg(feature = "memory-first-authoring")]
                CompletedProjectOutcome::SessionEdit(edit) => {
                    self.recovery
                        .accepted(completed.project, completed.source, &edit);
                }
                #[cfg(feature = "memory-first-authoring")]
                CompletedProjectOutcome::SessionDiscard(discard) => {
                    if discard.command.status == ProjectCommandStatus::Applied {
                        if let Err(message) =
                            self.recovery
                                .discarded(completed.project, &completed.source, &discard)
                        {
                            self.receipt_error =
                                Some(BridgeError::new("recovery_required", message));
                        }
                    }
                }
                #[cfg(feature = "memory-first-authoring")]
                CompletedProjectOutcome::SessionRecovery {
                    report,
                    expected_cursor,
                } => {
                    if let Err(message) = self.recovery.restored_exact(
                        completed.project,
                        completed.source,
                        &report,
                        expected_cursor,
                    ) {
                        self.receipt_error = Some(BridgeError::new("recovery_required", message));
                    }
                }
                #[cfg(feature = "memory-first-authoring")]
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
        if let Some(runtime) = &mut self.runtime {
            runtime.request_close();
        }
    }
    pub fn is_close_requested(&self) -> bool {
        self.close_requested
    }

    fn resume_admission(&mut self) {
        self.close_requested = false;
        self.automation.set_accepting_requests(true);
        if let Some(runtime) = &mut self.runtime {
            runtime.resume_admission();
        }
    }

    /// True alone permits release. Pending work returns false. Unpublished or
    /// indeterminate state refuses close and resumes admission so clients can Save.
    pub fn try_close(&mut self) -> Result<bool, BridgeError> {
        if !self.close_requested {
            return Ok(false);
        }
        if self
            .runtime
            .as_ref()
            .is_some_and(|runtime| !runtime.is_drained())
        {
            return Ok(false);
        }
        // The owning loop has already ticked; never drop the original write future.
        #[cfg(feature = "memory-first-authoring")]
        let recovery_pending = self.recovery.has_pending_io();
        #[cfg(not(feature = "memory-first-authoring"))]
        let recovery_pending = false;
        if !self.automation.close_is_drained() || recovery_pending {
            return Ok(false);
        }
        if self.automation.has_unresolved_project_results() || self.receipt_error.is_some() {
            self.resume_admission();
            return Err(BridgeError::new(
                "unknown",
                "close refused: an original write result is unresolved; retain this session",
            ));
        }
        if let Some(documents) = self.session.document_session() {
            return match documents.state() {
                Ok(state)
                    if !state.dirty && !state.publication_uncertain && !state.save_in_flight =>
                {
                    #[cfg(feature = "memory-first-authoring")]
                    self.recovery.retire(&self.session);
                    Ok(true)
                }
                Ok(state) if state.save_in_flight => Ok(false),
                Ok(_) => {
                    self.resume_admission();
                    Err(BridgeError::new(
                        "unpublished_state",
                        "close refused: document project has unsaved changes; explicitly save before closing",
                    ))
                }
                Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {
                    Ok(false)
                }
                Err(error) => {
                    self.resume_admission();
                    Err(BridgeError::new(
                        serde_json::to_value(error.code())
                            .ok()
                            .and_then(|value| value.as_str().map(str::to_owned))
                            .as_deref()
                            .unwrap_or("internal"),
                        error.to_string(),
                    ))
                }
            };
        }
        #[cfg(feature = "memory-first-authoring")]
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
        #[cfg(not(feature = "memory-first-authoring"))]
        Err(BridgeError::unsupported(
            "close requires a V3 document project session",
        ))
    }
}

/// Host capability subset; the shared policy still checks all affected requirements.
fn supported_operation(
    operation: &str,
    runtime_factory: Option<&dyn HeadlessRuntimeFactory>,
) -> bool {
    if runtime_factory.is_some_and(|factory| factory.supports_operation(operation)) {
        return true;
    }
    matches!(
        operation,
        "publication.validate_saved"
            | "publication.publish_saved"
            | "session.result"
            | "session.status"
            | "recovery.candidates"
            | "project.save_settings"
            | "session.discard"
            | "session.close"
            | "recovery.restore"
            | "recovery.reconcile"
            | "project.catalog"
            | "document.query"
            | "capabilities.discover"
            | "project.settings"
            | "project.folders_source"
            | "project.resource_archive_source"
            | "project.asset_paths_source"
            | "function_package.catalog"
            | "resource.import3d.prepare"
            | "resource.import3d.cancel"
            | "resource.function_package.prepare"
            | "resource.function_package.cancel"
            | "resource.package.prepare"
            | "resource.package.cancel"
            | "resource.package.export"
            | "project.entrypoint"
            | "command.prepare.semantic"
            | "command.prepare.extract"
            | "command.prepare.create"
            | "command.prepare.rename"
            | "command.prepare.delete"
            | "command.prepare.restore"
            | "command.prepare.move"
            | "command.prepare.duplicate"
            | "command.prepare.set_entrypoint"
            | "command.prepare.settings"
            | "command.apply"
            | "command.cancel"
            | "project.save_all"
            | "document.save"
            | "history.undo"
            | "history.redo"
    )
}

#[cfg(all(test, feature = "memory-first-authoring"))]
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

    struct HeadlessTestTransport {
        inner: InProcessTransport,
        instance: Instance,
    }
    impl crate::automation::transport::AutomationTransport for HeadlessTestTransport {
        fn instance(&self) -> &Instance {
            &self.instance
        }
        fn try_recv(
            &mut self,
        ) -> Result<crate::automation::transport::Incoming, std::sync::mpsc::TryRecvError> {
            crate::automation::transport::AutomationTransport::try_recv(&mut self.inner)
        }
        fn set_accepting_requests(&mut self, accepting: bool) {
            crate::automation::transport::AutomationTransport::set_accepting_requests(
                &mut self.inner,
                accepting,
            );
        }
        fn has_pending_requests(&self) -> bool {
            crate::automation::transport::AutomationTransport::has_pending_requests(&self.inner)
        }
    }

    fn fixture() -> (tempfile::TempDir, HeadlessHost, InProcessClient) {
        let root = std::env::temp_dir().join("cell-host-headless-tests");
        std::fs::create_dir_all(&root).unwrap();
        let temporary = tempfile::Builder::new()
            .prefix("headless-")
            .tempdir_in(&root)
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
        let host = HeadlessHost::bind(provider, session, path, |project| {
            let mut instance =
                crate::automation::transport::AutomationTransport::instance(&transport).clone();
            instance.host_kind = crate::automation::HostKind::HeadlessSession;
            instance.project = Some(project);
            instance.writable = Some(true);
            Automation::with_transport(
                HeadlessTestTransport {
                    inner: transport,
                    instance,
                },
                Arc::new(|| {}),
            )
        })
        .unwrap();
        (temporary, host, client)
    }

    #[test]
    fn optional_runtime_stays_uninitialized_for_author_state_observation() {
        let (_directory, mut host, client) = fixture();
        assert!(host.runtime.is_none());
        let _ = host.startup_info();
        let _ = send(&mut host, &client, None, Request::Attach).unwrap();
        assert!(host.runtime.is_none());
        host.tick().unwrap();
        assert!(host.runtime.is_none());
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

    fn status(host: &mut HeadlessHost, client: &InProcessClient, grant: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let started = match send(host, client, Some(grant), Request::SessionStatus) {
                Ok(value) => value,
                Err(error) if error.code == "busy" => {
                    assert!(Instant::now() < deadline);
                    std::thread::yield_now();
                    continue;
                }
                Err(error) => panic!("status failed: {error}"),
            };
            let done = finish(host, client, grant, started["operation"].as_str().unwrap());
            if done["receipt"]["state"] == "failed" && done["receipt"]["error"]["code"] == "busy" {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
                continue;
            }
            assert_eq!(done["receipt"]["state"], "completed", "{done}");
            return done["receipt"]["result"].clone();
        }
    }

    fn create_folder(host: &mut HeadlessHost, client: &InProcessClient, grant: &str, name: &str) {
        let context = authorized_context(host, client, grant);
        let started = send(
            host,
            client,
            Some(grant),
            checked(
                &context,
                Request::Prepare {
                    command: ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project {
                            id: context.project,
                        },
                        name: name.into(),
                    },
                    label: "Lifecycle folder".into(),
                    expected_revision: context.published_revision,
                },
            ),
        )
        .unwrap();
        let reviewed = finish(host, client, grant, started["operation"].as_str().unwrap());
        let prepared = reviewed["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        let started = send(
            host,
            client,
            Some(grant),
            checked(&context, Request::Apply { prepared }),
        )
        .unwrap();
        let done = finish(host, client, grant, started["operation"].as_str().unwrap());
        assert_eq!(
            done["receipt"]["result"]["status"], "accepted_in_session",
            "{done}"
        );
    }

    #[test]
    fn lifecycle_status_distinguishes_recovery_and_publication_then_discard_retires_epoch() {
        let (_temporary, mut host, client) = fixture();
        let grant = send(&mut host, &client, None, Request::Attach).unwrap()["grant"]
            .as_str()
            .unwrap()
            .to_owned();
        let clean = status(&mut host, &client, &grant);
        assert_eq!(clean["fully_published"], true);
        create_folder(&mut host, &client, &grant, "Unsaved catalog");
        let accepted = status(&mut host, &client, &grant);
        assert_eq!(accepted["cursor"]["seq"], 1);
        assert_eq!(accepted["saved_through"]["seq"], 0);
        assert_eq!(accepted["fully_published"], false);
        let deadline = Instant::now() + Duration::from_secs(10);
        let synced = loop {
            let observed = status(&mut host, &client, &grant);
            if observed["recovery_synced"]["seq"] == 1 {
                break observed;
            }
            assert!(
                Instant::now() < deadline,
                "Core recovery prefix did not advance"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(
            synced["saved_through"]["seq"], 0,
            "recovery flush never publishes"
        );
        let context: AuthorContext = serde_json::from_value(synced["context"].clone()).unwrap();
        let refused = send(
            &mut host,
            &client,
            Some(&grant),
            checked(
                &context,
                Request::SessionClose {
                    expected_revision: context.published_revision,
                },
            ),
        )
        .unwrap();
        assert_eq!(refused["receipt"]["state"], "failed", "{refused}");
        assert_eq!(refused["receipt"]["error"]["code"], "unpublished_state");
        assert!(!host.is_close_requested());
        let started = send(
            &mut host,
            &client,
            Some(&grant),
            checked(
                &context,
                Request::DiscardAll {
                    expected_revision: context.published_revision,
                },
            ),
        )
        .unwrap();
        let done = finish(
            &mut host,
            &client,
            &grant,
            started["operation"].as_str().unwrap(),
        );
        assert_eq!(
            done["receipt"]["result"]["command"]["status"], "applied",
            "{done}"
        );
        let discarded = status(&mut host, &client, &grant);
        assert_ne!(discarded["cursor"]["session"], synced["cursor"]["session"]);
        assert_eq!(discarded["cursor"]["seq"], 0);
        assert_eq!(discarded["fully_published"], true);
        assert_eq!(host.session.history_state().unwrap().undo_len, 0);
        assert!(
            !host
                .recovery
                .drain_observations_for_test()
                .iter()
                .any(|record| record.edit_session == context.author_cursor.unwrap().session)
        );
    }

    #[test]
    fn acknowledged_close_blocks_later_queued_author_request_in_the_same_pump() {
        let (_temporary, mut host, client) = fixture();
        let grant = send(&mut host, &client, None, Request::Attach).unwrap()["grant"]
            .as_str()
            .unwrap()
            .to_owned();
        let context = authorized_context(&mut host, &client, &grant);
        let before = host.session.edit_cursor().unwrap();
        let (_, closing) = enqueue(
            &host,
            &client,
            Some(&grant),
            checked(
                &context,
                Request::SessionClose {
                    expected_revision: context.published_revision,
                },
            ),
        );
        let (_, later) = enqueue(
            &host,
            &client,
            Some(&grant),
            checked(
                &context,
                Request::SaveAll {
                    expected_revision: context.published_revision,
                },
            ),
        );
        let (_, later_read) = enqueue(
            &host,
            &client,
            Some(&grant),
            Request::Catalog {
                query: ProjectAssetQuery::new(context.project),
            },
        );
        host.tick().unwrap();
        let closed = closing.try_recv().unwrap().unwrap();
        assert_eq!(closed["receipt"]["state"], "completed", "{closed}");
        assert_eq!(closed["receipt"]["result"]["status"], "close_accepted");
        assert_eq!(later.try_recv().unwrap().unwrap_err().code, "busy");
        assert_eq!(later_read.try_recv().unwrap().unwrap_err().code, "busy");
        assert_eq!(host.session.edit_cursor().unwrap(), before);
        assert!(host.is_close_requested());
        assert!(host.try_close().unwrap());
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
