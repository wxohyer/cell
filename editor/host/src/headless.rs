//! Windowless deployment of the original Automation engine and Provider Session.
//!
//! No Controller, GPU or audio device is constructed. Optional runtime models
//! are initialized lazily only by explicit runtime controls. The owning
//! process must keep ticking after a client disconnects or a close is refused.
use crate::automation::{
    AdmissionGate, Automation, BridgeError, CompletedProjectOutcome, HostAdmission, HostContext,
    Instance,
};
use crate::session_api::configure_product_session;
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
        // Match GUI activation ordering: retain the binding before capability probing.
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
        if let Ok(rev) = session.current_project_revision() {
            state["project_revision"] = json!(rev);
        }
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

