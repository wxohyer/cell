//! Automation execution engine: transport ingress, admission policy, receipt lifecycle,
//! and domain sub-engine coordination.
mod breakpoint_engine;
mod capabilities;
mod editor_ui_engine;
mod function_package_engine;
mod function_package_source;
mod import_engine;
mod lifecycle_engine;
mod policy;
mod prepared;
mod private_readback;
mod project_runner;
mod publication_engine;
mod receipts;
mod resource_package_engine;
mod result_engine;
mod runtime_engine;
mod session_engine;
mod source_lease;
mod worker;

use super::{
    RuntimeAccess, RuntimeIntent, native::Server, protocol::*, transport::AutomationTransport,
};
use capabilities::*;
use cell_id::IdGeneratorExt;
use cell_project::{AuthorizationRequirement, ProjectPreparedCommand, ProjectSessionHandle};
pub use editor_ui_engine::FrozenEditorUiSource;
use import_engine::ImportLease;
use policy::*;
pub use policy::{AdmissionGate, HostAdmission, OperationClass};
use prepared::*;
use project_runner::run_project_task;
use receipts::*;
pub use receipts::{CompletedProjectOutcome, CompletedProjectResult};
use serde_json::{Value, json};
use source_lease::*;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};
use worker::*;

/// Trusted Host supplies the already-open session. `authorize` checks the grant's operation
/// subset and ALL affected requirements. Empty requirements never imply permission to write.
pub struct HostContext<'a> {
    pub session: Option<cell_project::ProjectSessionHandle>,
    pub session_generation: u64,
    /// Workbench observations only. Author content must use authorized query ports.
    pub state: Value,
    pub busy: bool,
    pub admission: HostAdmission,
    pub runtime_access: Option<RuntimeAccess>,
    pub authorize: &'a dyn Fn(&str, &[AuthorizationRequirement]) -> bool,
}

pub struct Automation {
    server: Box<dyn AutomationTransport>,
    grant: String,
    generation: u64,
    receipts: HashMap<String, Receipt>,
    // 与原receipt同寿命/容量的server-owned kind+project标记；不另存资产清单或旧授权。
    archive_query_receipts: HashMap<String, db::ProjectId>,
    private_debug_receipts: HashMap<String, PrivateDebugReceipt>,
    private_editor_ui_receipts: HashMap<String, editor_ui_engine::EditorUiPrivateReceipt>,
    editor_ui_lane: Option<editor_ui_engine::EditorUiLane>,
    private_reads_in_flight: usize,
    publication_pending: Option<Completion>,
    #[cfg(any(test, feature = "test-support"))]
    publication_delivery_held: bool,
    publication_active: Option<(SourceLease, cell_storage::OperationContext)>,
    tombstones: HashMap<String, Tombstone>,
    #[cfg(feature = "memory-authoring-test")]
    result_read_guards: HashMap<String, result_engine::ResultReadGuard>,
    prepared: HashMap<String, Prepared>,
    tx: SyncSender<Completion>,
    rx: Receiver<Completion>,
    wake: Arc<dyn Fn() + Send + Sync>,
    in_flight: bool,
    mutating: bool,
    closing: bool,
    completed_results: Vec<CompletedProjectResult>,
    document_results: HashMap<String, UnacknowledgedDocumentResult>,
    acknowledged_document_results: Vec<(ProjectSessionHandle, cell_project::ProjectCommandResult)>,
    // Uncertain writes retain their original authority, without polling or replaying it.
    unresolved_sources: HashMap<String, SourceLease>,
    runtime_pending: HashMap<String, (u64, u64)>,
    runtime_preflights: HashMap<
        String,
        (
            u64,
            Option<::blueprint::RunId>,
            db::ProjectId,
            cell_storage::OperationContext,
        ),
    >,
    lifecycle_pending: HashMap<String, (u64, u64, String)>,
    screenshot_pending: HashMap<String, (u64, u64)>,
    imports: HashMap<String, ImportLease>,
    import_cleanup_receipts: HashMap<String, String>,
    headless_runtime_enabled: bool,
}

impl Automation {
    pub fn start(wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, BridgeError> {
        let server = Server::start(wake.clone())?;
        Self::with_transport(server, wake)
    }

    /// Bind a windowless service to one retained Provider Session before publishing ingress.
    pub fn start_headless(
        wake: Arc<dyn Fn() + Send + Sync>,
        project: db::ProjectId,
        writable: bool,
    ) -> Result<Self, BridgeError> {
        Self::with_transport(
            Server::start_headless(wake.clone(), project, writable)?,
            wake,
        )
    }

    /// The execution/receipt owner is independent of its ingress transport.
    pub fn with_transport(
        transport: impl AutomationTransport + 'static,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, BridgeError> {
        transport.instance().validate()?;
        let (tx, rx) = mpsc::sync_channel(32);
        Ok(Self {
            server: Box::new(transport),
            grant: uuid::Uuid::new_v4().to_string(),
            generation: 0,
            receipts: HashMap::new(),
            archive_query_receipts: HashMap::new(),
            private_debug_receipts: HashMap::new(),
            private_editor_ui_receipts: HashMap::new(),
            editor_ui_lane: None,
            private_reads_in_flight: 0,
            publication_pending: None,
            #[cfg(any(test, feature = "test-support"))]
            publication_delivery_held: false,
            publication_active: None,
            tombstones: HashMap::new(),
            #[cfg(feature = "memory-authoring-test")]
            result_read_guards: HashMap::new(),
            prepared: HashMap::new(),
            tx,
            rx,
            wake,
            in_flight: false,
            mutating: false,
            closing: false,
            completed_results: Vec::new(),
            document_results: HashMap::new(),
            acknowledged_document_results: Vec::new(),
            unresolved_sources: HashMap::new(),
            runtime_pending: HashMap::new(),
            runtime_preflights: HashMap::new(),
            lifecycle_pending: HashMap::new(),
            screenshot_pending: HashMap::new(),
            imports: HashMap::new(),
            import_cleanup_receipts: HashMap::new(),
            headless_runtime_enabled: false,
        })
    }

    pub fn set_headless_runtime_enabled(&mut self, enabled: bool) {
        self.headless_runtime_enabled = enabled;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_publication_delivery_for_test(&mut self, hold: bool) {
        self.publication_delivery_held = hold;
        if !hold {
            (self.wake)();
        }
    }

    pub fn instance(&self) -> &Instance {
        self.server.instance()
    }

    /// Include this in Host wake scheduling. An active write also gates GUI author commands.
    pub fn has_work(&self) -> bool {
        self.in_flight || self.editor_ui_lane.is_some() || self.publication_pending.is_some()
    }

    pub fn is_mutating(&self) -> bool {
        self.mutating
    }

    /// Establish a transport admission barrier before draining already queued requests.
    pub fn set_accepting_requests(&mut self, accepting: bool) {
        self.closing = !accepting;
        self.server.set_accepting_requests(accepting);
        if !accepting {
            self.queue_prepared_import_cleanup();
            self.schedule_import_cleanup();
        }
    }

    /// A Host may release its original Session only after all admitted work and
    /// typed receipts have been consumed. Client disconnection does not affect this gate.
    pub fn close_is_drained(&self) -> bool {
        !self.server.has_pending_requests()
            && !self.has_work()
            && self.private_reads_in_flight == 0
            && self.runtime_pending.is_empty()
            && self.runtime_preflights.is_empty()
            && self.lifecycle_pending.is_empty()
            && self.screenshot_pending.is_empty()
            && self.completed_results.is_empty()
            && !self.imports.values().any(|lease| {
                matches!(
                    lease.status,
                    import_engine::ImportStatus::Preparing
                        | import_engine::ImportStatus::Prepared
                        | import_engine::ImportStatus::CleanupQueued
                        | import_engine::ImportStatus::Cleaning
                )
            })
            && !self
                .receipts
                .values()
                .any(|receipt| matches!(receipt.state, OperationState::Pending))
    }

    /// Indeterminate original writes retain their source even after a worker returns.
    pub fn has_unresolved_project_results(&self) -> bool {
        !self.unresolved_sources.is_empty()
            || self.imports.values().any(|lease| {
                matches!(
                    lease.status,
                    import_engine::ImportStatus::Unknown
                        | import_engine::ImportStatus::CleanupFailed
                )
            })
    }

    pub fn take_acknowledged_document_results(
        &mut self,
    ) -> Vec<(ProjectSessionHandle, cell_project::ProjectCommandResult)> {
        std::mem::take(&mut self.acknowledged_document_results)
    }

    fn deliver_document_acknowledgement(&mut self, operation: &str) {
        if let Some(entry) = self.document_results.remove(operation)
            && let Some(source) = entry.source.upgrade()
        {
            self.acknowledged_document_results
                .push((source, entry.result));
        }
    }

    pub fn take_completed_results(&mut self) -> Vec<CompletedProjectResult> {
        std::mem::take(&mut self.completed_results)
    }

    pub fn pump(&mut self, ctx: HostContext<'_>, view: &mut dyn FnMut(ViewIntent) -> Reply) {
        for (generation, run, project, operation_context) in self.runtime_preflights.values() {
            if *generation != ctx.session_generation
                || *run != ctx.runtime_access.as_ref().map(|access| access.run)
                || ctx
                    .session
                    .as_ref()
                    .is_none_or(|session| session.manifest().project_id != *project)
            {
                operation_context.cancellation.cancel();
            }
        }
        if self.generation != ctx.session_generation {
            self.generation = ctx.session_generation;
            self.grant = uuid::Uuid::new_v4().to_string();
            self.prepared.clear();
        }
        self.prepared
            .retain(|_, v| v.created.elapsed() < Duration::from_secs(300));
        self.expire_result_bodies();
        self.document_results
            .retain(|id, _| self.receipts.contains_key(id) || self.tombstones.contains_key(id));
        self.archive_query_receipts
            .retain(|id, _| self.receipts.contains_key(id));
        self.private_debug_receipts
            .retain(|id, _| self.receipts.contains_key(id));
        if let Some((source, context)) = &self.publication_active {
            if source.generation != ctx.session_generation
                || ctx
                    .session
                    .as_ref()
                    .is_none_or(|session| !ProjectSessionHandle::ptr_eq(session, &source.session))
            {
                context.cancellation.cancel();
            }
        }
        self.poll_lifecycle(&ctx, view);
        self.poll_editor_ui(&ctx, view);
        self.poll_screenshots(&ctx, view);
        for (operation, (generation, sequence)) in self.runtime_pending.clone() {
            if ctx.busy || self.in_flight {
                continue;
            }
            let result = if generation != ctx.session_generation {
                Err(BridgeError::new(
                    "instance_changed",
                    "project changed during run preparation",
                ))
            } else if !(ctx.authorize)("run.start", &[]) {
                denied()
            } else {
                view(ViewIntent::RuntimePoll { sequence })
            };
            // Polling performs no effect. A transient author lock/version race postpones the read,
            // never issues another Start and never rewrites its original preparation identity.
            if matches!(&result,Err(error) if matches!(error.code.as_str(),"busy"|"revision_conflict"))
            {
                continue;
            }
            if !matches!(&result,Ok(v) if v["runtime_pending"]==true) {
                self.runtime_pending.remove(&operation);
                let state = terminal(result);
                let bytes = encode_bounded(&state, MAX_RESULT_BYTES)
                    .map(|b| b.len())
                    .unwrap_or(MAX_RESULT_BYTES);
                self.receipts.insert(
                    operation,
                    Receipt {
                        bytes,
                        generation,
                        state,
                        changed: Instant::now(),
                    },
                );
            }
        }
        if let Some(completion) = self.publication_pending.take() {
            if matches!(completion.result, Finished::ResourceExchange { .. }) {
                self.finish_resource_exchange(completion, &ctx);
            } else {
                self.finish_publication(completion, &ctx);
            }
        }
        while let Ok(completion) = self.rx.try_recv() {
            if matches!(
                completion.result,
                Finished::Publication { .. } | Finished::ResourceExchange { .. }
            ) {
                if matches!(completion.result, Finished::ResourceExchange { .. }) {
                    self.finish_resource_exchange(completion, &ctx);
                } else {
                    self.finish_publication(completion, &ctx);
                }
                continue;
            }
            #[cfg(feature = "memory-authoring-test")]
            if matches!(completion.result, Finished::Reconciled { .. }) {
                self.finish_session_reconciliation(completion);
                continue;
            }
            if matches!(completion.result, Finished::EditorUiReadback { .. }) {
                self.finish_editor_ui_readback(completion, &ctx, view);
                continue;
            }
            if matches!(completion.result, Finished::EditorUi { .. }) {
                self.finish_editor_ui(completion, &ctx, view);
                continue;
            }
            if matches!(completion.result, Finished::PrivateReadback { .. }) {
                self.finish_private_readback(completion, &ctx, view);
                continue;
            }
            self.runtime_preflights.remove(&completion.id);
            self.in_flight = false;
            self.mutating = false;
            self.publication_active = None;
            if let Finished::ImportCleaned { handle, result } = &completion.result {
                self.complete_import_cleanup(handle.clone(), result.clone());
                continue;
            }
            if let Finished::Value(result) = &completion.result {
                self.finish_import_apply(&completion.id, result);
            }
            let state = match completion.result {
                Finished::ResourcePackagePrepared { source, result } => {
                    self.complete_resource_package_import(&completion.id, source, result, &ctx)
                }
                Finished::ResourceExchange { .. } => {
                    unreachable!("exchange has retained completion")
                }
                Finished::Publication { .. } => {
                    unreachable!("publication uses retained original completion")
                }
                #[cfg(feature = "memory-authoring-test")]
                Finished::Reconciled { .. } => {
                    unreachable!("session reconciliation has its original receipt path")
                }
                Finished::EditorUi { .. } | Finished::EditorUiReadback { .. } => unreachable!(),
                Finished::PrivateReadback { .. } => {
                    unreachable!("private reads never replace original receipts")
                }
                Finished::FunctionImportPrepared { source, result } => {
                    self.complete_function_import(&completion.id, source, result, &ctx)
                }
                Finished::FunctionExecution { source, result } => {
                    terminal(result.and_then(|proof| {
                        source.check(&ctx)?;
                        if ctx.busy {
                            return Err(BridgeError::new(
                                "busy",
                                "Host became busy during execution verification",
                            ));
                        }
                        if !(ctx.authorize)(&completion.operation, &[]) {
                            return denied();
                        }
                        proof
                            .recheck(&source.session, ctx.session_generation)
                            .map_err(BridgeError::from)?;
                        view(ViewIntent::VerifiedFunctionPackageExecution { proof })
                    }))
                }
                Finished::FunctionCatalog { source, result } => {
                    terminal(result.and_then(|value| {
                        source.check(&ctx)?;
                        if !(ctx.authorize)("function_package.catalog", &[]) {
                            return denied();
                        }
                        Ok(value)
                    }))
                }
                Finished::ImportPrepared(result) => {
                    self.complete_import(&completion.id, completion.generation, *result, &ctx)
                }
                Finished::ImportCleaned { .. } => {
                    unreachable!("cleanup completions use their dedicated receipt identity")
                }
                Finished::Runtime {
                    source,
                    intent,
                    access,
                    expected_revision,
                    check,
                } => terminal(check.and_then(|_| {
                    source.check_binding(&ctx)?;
                    if matches!(
                        intent,
                        RuntimeIntent::Start { .. }
                            | RuntimeIntent::TestUi { .. }
                            | RuntimeIntent::HeadlessGraphTrial { .. }
                    ) {
                        source.check_state()?;
                    }
                    if completion.generation != ctx.session_generation
                        || access != ctx.runtime_access
                    {
                        return Err(BridgeError::new(
                            "instance_changed",
                            "run or project changed during runtime authorization",
                        ));
                    }
                    if matches!(
                        intent,
                        RuntimeIntent::Start { .. }
                            | RuntimeIntent::TestUi { .. }
                            | RuntimeIntent::HeadlessGraphTrial { .. }
                    ) {
                        ctx.admission.check(OperationClass::AuthorFreeze)?;
                    }
                    if ctx.busy {
                        return Err(BridgeError::new(
                            "busy",
                            "Host has an active author operation",
                        ));
                    }
                    if !(ctx.authorize)(&completion.operation, &[]) {
                        return denied();
                    }
                    let session = ctx
                        .session
                        .as_ref()
                        .ok_or_else(|| BridgeError::new("instance_changed", "project closed"))?;
                    require_runtime_delivery_project(
                        completion.project,
                        session.manifest().project_id,
                    )?;
                    if session
                        .current_explorer_snapshot()
                        .map_err(BridgeError::from)?
                        .generation
                        != expected_revision.value()
                    {
                        return Err(BridgeError::new(
                            "revision_conflict",
                            "project changed during runtime authorization",
                        ));
                    }
                    view(ViewIntent::Runtime {
                        operation: completion.id.clone(),
                        control: Box::new(intent),
                    })
                })),
                Finished::ContextValue { source, result } => terminal(result.and_then(|value| {
                    ctx.admission.check(OperationClass::AuthorQuery)?;
                    source
                        .check(&ctx)
                        .map_err(|error| query_source_error("delivery source check", error))?;
                    if !(ctx.authorize)(&completion.operation, &[]) {
                        return denied();
                    }
                    if completion.operation == "project.resource_archive_source" {
                        authorize_archive_delivery(&source, &value)?;
                    }
                    with_host_domain_capabilities(value, &ctx)
                })),
                Finished::Value(result) => terminal(result),
                Finished::Project { source, result } => {
                    let reply = match result {
                        Ok(result) => {
                            #[cfg(feature = "memory-authoring-test")]
                            self.retain_result_read_guard(&completion.id, &source, &result);
                            let reply = result.wire_value();
                            if reply.is_ok()
                                && source.session.document_session().is_some()
                                && let CompletedProjectOutcome::DocumentEdit { command, .. }
                                | CompletedProjectOutcome::Command(command) = &result
                                && matches!(
                                    command.status,
                                    cell_project::ProjectCommandStatus::AcceptedInSession
                                        | cell_project::ProjectCommandStatus::Applied
                                )
                            {
                                self.document_results.insert(
                                    completion.id.clone(),
                                    UnacknowledgedDocumentResult {
                                        source: Arc::downgrade(&source.session),
                                        result: command.clone(),
                                    },
                                );
                            }
                            self.completed_results.push(CompletedProjectResult {
                                project: source.project,
                                session_generation: source.generation,
                                source: source.session.clone(),
                                result,
                            });
                            reply
                        }
                        Err(error) => Err(error),
                    };
                    self.finish_import_apply(&completion.id, &reply);
                    let state = terminal(reply);
                    if !is_acknowledgeable(&state) {
                        self.unresolved_sources
                            .insert(completion.id.clone(), source);
                    }
                    state
                }
                Finished::View {
                    intent,
                    asset,
                    expected_revision,
                    check,
                } => terminal(check.and_then(|_| {
                    if !(ctx.authorize)(&completion.operation, &[]) {
                        return Err(BridgeError::new(
                            "permission_denied",
                            "view delegation changed during authorization",
                        ));
                    }
                    if completion.generation != ctx.session_generation {
                        return Err(BridgeError::new(
                            "instance_changed",
                            "project changed during view authorization",
                        ));
                    }
                    if ctx.busy {
                        return Err(BridgeError::new(
                            "busy",
                            "Host became busy during view authorization",
                        ));
                    }
                    let session = ctx.session.as_ref().ok_or_else(|| {
                        BridgeError::new(
                            "instance_changed",
                            "project closed during view authorization",
                        )
                    })?;
                    // Internal version comparison only. Authorizing data came from the formal port.
                    if session
                        .current_explorer_snapshot()
                        .map_err(BridgeError::from)?
                        .generation
                        != expected_revision.value()
                    {
                        return Err(BridgeError::new(
                            "revision_conflict",
                            "project changed during view authorization",
                        ));
                    }
                    if matches!(
                        intent,
                        ViewIntent::PreviewObserve { .. } | ViewIntent::ModelPreviewObserve { .. }
                    ) && observation_asset(&ctx.state) != Some(asset)
                    {
                        return Err(BridgeError::new(
                            "instance_changed",
                            "preview changed during authorization",
                        ));
                    }
                    view(intent)
                })),
                Finished::Prepared {
                    mut source,
                    plan: result,
                    apply_after,
                } => match result {
                    Err(error) => OperationState::Failed { error },
                    Ok(plan) => {
                        if let Err(error) = if ctx.busy {
                            Err(BridgeError::new("busy", "Host became busy during review"))
                        } else {
                            ctx.admission.check(operation_class(&completion.operation))
                        } {
                            OperationState::Failed { error }
                        } else if let Err(error) = source.check(&ctx) {
                            OperationState::Failed { error }
                        } else if !apply_after && self.prepared.len() >= MAX_PREPARED {
                            OperationState::Failed {
                                error: BridgeError::new(
                                    "budget_exceeded",
                                    "prepared capacity reached",
                                ),
                            }
                        } else if let Err(error) = plan.authorization_requirements() {
                            OperationState::Failed { error }
                        } else if !plan.authorization_requirements().is_ok_and(|requirements| {
                            (ctx.authorize)(&completion.operation, requirements)
                                && (!apply_after || (ctx.authorize)("command.apply", requirements))
                        }) {
                            OperationState::Failed {
                                error: BridgeError::new(
                                    "permission_denied",
                                    "grant excludes affected capabilities or scope",
                                ),
                            }
                        } else if plan.encode_review(&source).is_err() {
                            OperationState::Failed {
                                error: BridgeError::new(
                                    "budget_exceeded",
                                    "complete review exceeds budget",
                                ),
                            }
                        } else if apply_after {
                            plan.retain_original_write(&mut source);
                            let session = source.session.clone();
                            let source_for_panic = source.clone();
                            self.in_flight = true;
                            self.mutating = true;
                            self.spawn_completion(
                                completion.id.clone(),
                                completion.project,
                                completion.generation,
                                completion.operation.clone(),
                                move || Finished::Project {
                                    source,
                                    result: plan.apply(&session),
                                },
                                move || Finished::Project {
                                    source: source_for_panic,
                                    result: Err(BridgeError::new(
                                        "unknown",
                                        "provider panicked; do not replay",
                                    )),
                                },
                            );
                            OperationState::Pending
                        } else {
                            let encoded =
                                plan.encode_review(&source).expect("review budget checked");
                            let review: Value = serde_json::from_slice(&encoded).unwrap();
                            if encoded.len()
                                + self.prepared.values().map(|v| v.bytes).sum::<usize>()
                                > MAX_PREPARED_BYTES
                            {
                                OperationState::Failed {
                                    error: BridgeError::new(
                                        "budget_exceeded",
                                        "complete preparation diff exceeds budget",
                                    ),
                                }
                            } else {
                                let handle = uuid::Uuid::new_v4().to_string();
                                let context = source.context(&self.instance().instance);
                                self.prepared.insert(
                                    handle.clone(),
                                    Prepared {
                                        bytes: encoded.len(),
                                        generation: completion.generation,
                                        operation: completion.operation,
                                        source,
                                        plan,
                                        created: Instant::now(),
                                    },
                                );
                                OperationState::Completed {
                                    result: json!({"prepared":handle,"review":review,"context":context,"expires_in_seconds":300}),
                                }
                            }
                        }
                    }
                },
            };
            let state = match state {
                OperationState::Completed { ref result } if result["runtime_pending"] == true => {
                    if let Some(sequence) = result["sequence"].as_u64() {
                        self.runtime_pending
                            .insert(completion.id.clone(), (completion.generation, sequence));
                        OperationState::Pending
                    } else {
                        OperationState::Failed {
                            error: BridgeError::new(
                                "internal",
                                "Host pending runtime result has no sequence",
                            ),
                        }
                    }
                }
                state => state,
            };
            if let OperationState::Completed { result } = &state
                && let Some(header) = self.private_debug_receipts.get_mut(&completion.id)
                && let Some(stamp) = result.get("private_debug_context")
                && stamp["run"] == json!(header.run)
                && stamp["session_generation"] == json!(header.generation)
            {
                header.host_generation = stamp["host_generation"].as_u64();
            }
            if let Some(receipt) = self.receipts.get_mut(&completion.id) {
                receipt.bytes = serde_json::to_vec(&state).map_or(MAX_RESULT_BYTES, |v| v.len());
                receipt.state = state;
                receipt.changed = Instant::now();
            }
        }
        self.maintain_imports(ctx.session_generation, ctx.busy);
        for _ in 0..8 {
            let Ok(incoming) = self.server.try_recv() else {
                break;
            };
            if let Request::Operation { operation } = &incoming.envelope.request {
                let id = canonical_operation_id(operation);
                if self.private_editor_ui_receipts.contains_key(&id) {
                    self.start_editor_ui_readback(incoming, &ctx);
                    continue;
                }
                if self.private_debug_receipts.contains_key(&id) {
                    self.start_private_readback(incoming, &ctx);
                    continue;
                }
            }
            let result = self.dispatch(incoming.envelope, &ctx, view);
            // Disconnection does not cancel any in-flight task or forget a receipt.
            let _ = incoming.response.send(result);
        }
    }

    fn dispatch(
        &mut self,
        envelope: Envelope,
        ctx: &HostContext<'_>,
        _view: &mut dyn FnMut(ViewIntent) -> Reply,
    ) -> Reply {
        let request_id = uuid::Uuid::parse_str(&envelope.request_id)
            .map_err(|_| {
                BridgeError::new(
                    "invalid_request",
                    "request_id must be a UUID correlation ID",
                )
            })?
            .to_string();
        envelope.validate()?;
        if envelope.instance != self.instance().instance {
            return Err(BridgeError::new(
                "instance_changed",
                "request belongs to a different editor startup",
            ));
        }
        if matches!(envelope.request, Request::Attach) {
            return Ok(
                json!({"instance":self.instance(),"grant":self.grant,"session_generation":ctx.session_generation,"capabilities":host_capabilities(ctx),"principal":"authenticated_local_user_proxy"}),
            );
        }
        if envelope.grant.as_deref() != Some(&self.grant) {
            return Err(BridgeError::new(
                "authentication_required",
                "attach grant missing or expired",
            ));
        }
        let headless_trial = matches!(&envelope.request, Request::HeadlessGraphTrial { .. })
            || matches!(&envelope.request, Request::Checked { request, .. } if matches!(request.as_ref(), Request::HeadlessGraphTrial { .. }));
        if headless_trial
            && (self.instance().host_kind != HostKind::HeadlessSession
                || !self.headless_runtime_enabled)
        {
            return Err(BridgeError::unsupported(
                "graph trial requires the explicit windowless runtime feature and Host",
            ));
        }
        if self.instance().host_kind == HostKind::HeadlessSession
            && !headless_request_supported(&envelope.request, self.headless_runtime_enabled)
        {
            return Err(BridgeError::unsupported(
                "this request requires another Host capability",
            ));
        }
        if (requires_author_context(&envelope.request)
            || matches!(envelope.request, Request::Checked { .. }))
            && (self.receipts.contains_key(&request_id)
                || self.tombstones.contains_key(&request_id))
        {
            return Err(BridgeError::new(
                "already_submitted",
                "query the original operation instead of replaying",
            )
            .with_operation(request_id));
        }
        let mut envelope = envelope;
        if self.closing
            && !matches!(
                envelope.request,
                Request::State
                    | Request::Capabilities
                    | Request::AgentCapabilities
                    | Request::Operation { .. }
                    | Request::OperationAck { .. }
            )
        {
            return Err(BridgeError::new(
                "busy",
                "Host is closing; request was not admitted",
            ));
        }
        let mut checked_source = None;
        let checked_context = if let Request::Checked {
            expected_context,
            request,
        } = envelope.request
        {
            if !accepts_checked_context(&request) {
                return Err(BridgeError::new(
                    "invalid_request",
                    "checked accepts one declared context-bound operation only",
                ));
            }
            if self.closing {
                return Err(BridgeError::new(
                    "busy",
                    "Host is closing; author request was not admitted",
                ));
            }
            #[cfg(feature = "memory-authoring-test")]
            let reconciliation = if let Request::RecoveryReconcile { operation } = request.as_ref()
            {
                Some(self.reconciliation_source(operation, ctx)?)
            } else {
                None
            };
            #[cfg(not(feature = "memory-authoring-test"))]
            let reconciliation: Option<SourceLease> = None;
            let current = if let Some(source) = reconciliation {
                source
            } else {
                let session = ctx
                    .session
                    .clone()
                    .ok_or_else(|| BridgeError::new("not_found", "editor has no open project"))?;
                SourceLease::capture(session, ctx.session_generation)?
            };
            if expected_context.host_startup != self.instance().instance
                || expected_context.session_generation != ctx.session_generation
                || expected_context.project != current.project
            {
                return Err(BridgeError::new(
                    "instance_changed",
                    "expected_context belongs to a retired Host/session source",
                ));
            }
            if expected_context != current.context(&self.instance().instance) {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "author state differs from the exact original context",
                ));
            }
            checked_source = Some(current);
            envelope.request = *request;
            Some(expected_context)
        } else {
            None
        };
        if requires_author_context(&envelope.request) && checked_context.is_none() {
            return Err(BridgeError::new(
                "context_required",
                "context-bound operations require checked and the original query context; upgrade the client",
            ));
        }
        if self.editor_ui_lane.is_some()
            && !matches!(
                &envelope.request,
                Request::Operation { .. }
                    | Request::OperationAck { .. }
                    | Request::State
                    | Request::Capabilities
                    | Request::AgentCapabilities
                    | Request::AgentQuery { .. }
                    | Request::Query { .. }
                    | Request::Discover { .. }
                    | Request::Catalog { .. }
                    | Request::Entrypoint { .. }
            )
        {
            return Err(editor_ui_engine::editor_error("busy"));
        }
        match envelope.request {
            Request::EditorUiObserve {
                context,
                expected_generation,
            } => self.start_editor_ui(
                super::editor_ui_protocol::EditorUiHostIntent::Observe {
                    context,
                    expected_generation,
                },
                request_id,
                ctx,
            ),
            Request::EditorUiPerform {
                context,
                expected_generation,
                target,
                action,
            } => self.start_editor_ui(
                super::editor_ui_protocol::EditorUiHostIntent::Perform {
                    context,
                    expected_generation,
                    target,
                    action,
                },
                request_id,
                ctx,
            ),
            Request::EditorUiSelectNode { context, target } => self.start_editor_ui(
                super::editor_ui_protocol::EditorUiHostIntent::SelectNode { context, target },
                request_id,
                ctx,
            ),
            Request::Attach | Request::Checked { .. } => unreachable!(),
            Request::Breakpoints { intent } => {
                self.dispatch_breakpoints(intent, request_id, ctx, _view)
            }
            Request::HeadlessGraphTrial { selection } => self.start_runtime_with_source(
                RuntimeIntent::HeadlessGraphTrial { selection },
                request_id,
                ctx,
                checked_source,
            ),
            Request::Runtime { intent } => match checked_source {
                Some(source) => {
                    self.start_runtime_with_source(intent, request_id, ctx, Some(source))
                }
                None => self.start_runtime(intent, request_id, ctx),
            },
            Request::FunctionPackagePrepare {
                path,
                destination,
                resource_path,
                display_name,
                expected_revision,
            } => self.start_function_import_with_source(
                path,
                destination,
                resource_path,
                display_name,
                expected_revision,
                request_id,
                ctx,
                checked_source.expect("checked import source"),
            ),
            Request::FunctionPackageCancel { prepared } => self.cancel_import_for_operation(
                prepared,
                request_id,
                ctx,
                "resource.function_package.cancel",
                "resource.function_package.prepare",
            ),
            Request::FunctionPackageExecution { intent } => {
                self.start_function_execution(intent, request_id, ctx)
            }
            Request::FunctionPackageCatalog {
                project,
                expected_revision,
            } => self.start_function_catalog(project, expected_revision, request_id, ctx),
            Request::Import3dPrepare {
                path,
                destination,
                label,
                expected_revision,
            } => self.start_import_with_source(
                path,
                destination,
                label,
                expected_revision,
                request_id,
                ctx,
                checked_source.expect("checked import source"),
            ),
            Request::Import3dCancel { prepared } => self.cancel_import(prepared, request_id, ctx),
            Request::ResourcePackagePrepare {
                path,
                destination,
                expected_revision,
            } => self.start_resource_package_import(
                path,
                destination,
                expected_revision,
                request_id,
                ctx,
                checked_source.expect("checked resource package source"),
            ),
            Request::ResourcePackageCancel { prepared } => self.cancel_import_for_operation(
                prepared,
                request_id,
                ctx,
                "resource.package.cancel",
                "resource.package.prepare",
            ),
            Request::Project { intent } => self.start_lifecycle(intent, request_id, ctx, _view),
            Request::SessionClose { expected_revision } => {
                self.start_session_close(request_id, expected_revision, ctx, _view)
            }
            Request::State => Ok(ctx.state.clone()),
            Request::Capabilities => {
                let mut capabilities = host_capabilities(ctx);
                capabilities["import_staging"] = json!({"jobs":self.imports.len(),"reserved_output_bytes":self.imports.values().map(|lease|lease.budget).sum::<u64>(),"unresolved":self.imports.values().filter(|lease|matches!(lease.status,import_engine::ImportStatus::Unknown|import_engine::ImportStatus::CleanupFailed)).count()});
                capabilities["schemas"] = super::schema::bundle();
                // 离线 schema 仍列可识别类型；当前可执行 prepare 集合来自原 Core。
                capabilities["schemas"]["supported_prepare_commands"] =
                    capabilities["supported_prepare_commands"].clone();
                Ok(capabilities)
            }
            Request::AgentCapabilities => {
                let mut value =
                    super::agent_discovery::compact_capabilities(host_capabilities(ctx));
                value["host_kind"] = json!(self.instance().host_kind);
                value["host_startup"] = json!(self.instance().instance);
                value["session_generation"] = json!(ctx.session_generation);
                let headless = self.instance().host_kind == HostKind::HeadlessSession;
                value["run_observation"] = json!({"supported":!headless || ctx.state["headless_runtime"].is_object(),"output_window_schema":"cell.run_output_window","output_window_version":1,"frozen_source":true,"diagnostics_total":true,"typed_library_codes":true,"post_stop_observe_supported":headless,"clock":"original Host schedule; reads add no normal simulation turn","authorization":"current full frozen closure, every read"});
                Ok(value)
            }
            #[cfg(feature = "memory-authoring-test")]
            Request::SessionResult { query } => self.query_original_result(&query, ctx),
            Request::OperationAck { operation } => {
                self.acknowledge(&canonical_operation_id(&operation), ctx.session_generation)
            }
            Request::CancelPrepared { prepared } => self.cancel_prepared(&prepared, ctx),
            Request::Operation { operation } => {
                let operation = canonical_operation_id(&operation);
                if self.private_editor_ui_receipts.contains_key(&operation) {
                    return Err(BridgeError::new("busy","editor UI readback requires asynchronous authorization; use the live transport").with_operation(operation));
                }
                if self.private_debug_receipts.contains_key(&operation) {
                    return Err(BridgeError::new("busy","private receipt retrieval requires asynchronous authorization; use the live transport").with_operation(operation));
                }
                #[cfg(feature = "memory-authoring-test")]
                self.authorize_cached_result(&operation, ctx)?;
                Ok(match self.receipts.get(&operation) {
                    Some(receipt) if receipt.generation == ctx.session_generation => {
                        self.authorize_cached_archive_read(&operation, receipt, ctx)?;
                        json!({"operation":operation,"session_generation":receipt.generation,"receipt":receipt.state,"runtime_preparation":self.runtime_pending.get(&operation).map(|(_,sequence)|json!({"sequence":sequence}))})
                    }
                    Some(_) => {
                        return Err(BridgeError::new(
                            "instance_changed",
                            "receipt belongs to a retired project grant; do not replay",
                        ));
                    }
                    None => match self.tombstones.get(&operation) {
                        Some(tomb) if tomb.generation == ctx.session_generation => {
                            json!({"operation":operation,"session_generation":tomb.generation,"receipt":if tomb.acknowledged { OperationState::Acknowledged{summary:tomb.summary.clone()} } else { OperationState::PayloadExpired{summary:tomb.summary.clone()} },"retry_safe":false})
                        }
                        Some(_) => {
                            return Err(BridgeError::new(
                                "instance_changed",
                                "receipt belongs to a retired project grant; do not replay",
                            ));
                        }
                        None => {
                            json!({"operation":operation,"receipt":OperationState::Unknown,"retry_safe":false})
                        }
                    },
                })
            }
            Request::View { intent } => {
                if matches!(
                    intent,
                    ViewIntent::SessionClose
                        | ViewIntent::EditorUi { .. }
                        | ViewIntent::EditorUiPoll { .. }
                        | ViewIntent::EditorUiRetire { .. }
                        | ViewIntent::EditorUiReadback { .. }
                        | ViewIntent::VerifiedFunctionPackageExecution { .. }
                        | ViewIntent::PreviewObserve { .. }
                        | ViewIntent::Breakpoints { .. }
                        | ViewIntent::PreviewPerform { .. }
                        | ViewIntent::ModelPreviewObserve { .. }
                        | ViewIntent::ModelPreviewControl { .. }
                        | ViewIntent::EditorScreenshot { .. }
                        | ViewIntent::EditorScreenshotPoll { .. }
                        | ViewIntent::Runtime { .. }
                        | ViewIntent::RuntimePoll { .. }
                        | ViewIntent::Project { .. }
                        | ViewIntent::ProjectPoll { .. }
                ) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "use the declared preview protocol method",
                    ));
                }
                self.start_view(intent, "editor.view_intent", request_id, ctx)
            }
            Request::PreviewObserve {
                expected_generation,
            } => self.start_view(
                ViewIntent::PreviewObserve {
                    expected_generation,
                },
                "preview.observe",
                request_id,
                ctx,
            ),
            Request::PreviewPerform {
                asset,
                expected_generation,
                target,
                action,
            } => {
                action.validate()?;
                self.start_view(
                    ViewIntent::PreviewPerform {
                        asset,
                        expected_generation,
                        target,
                        action,
                    },
                    "preview.perform",
                    request_id,
                    ctx,
                )
            }
            Request::ModelPreviewObserve { asset } => self.start_view(
                ViewIntent::ModelPreviewObserve { asset },
                "model.preview.observe",
                request_id,
                ctx,
            ),
            Request::ModelPreviewControl { asset, action } => {
                action.validate()?;
                self.start_view(
                    ViewIntent::ModelPreviewControl { asset, action },
                    "model.preview.control",
                    request_id,
                    ctx,
                )
            }
            Request::EditorScreenshot { request } => {
                self.start_screenshot(request, request_id, ctx, _view)
            }
            request => self.start_project(request, request_id, ctx, checked_context),
        }
    }

    /// 仅原归档query的完整Completed body在GET时重验当前授权；拒绝不改原事实。
    fn authorize_cached_archive_read(
        &self,
        operation: &str,
        receipt: &Receipt,
        ctx: &HostContext<'_>,
    ) -> Result<(), BridgeError> {
        let Some(project) = self.archive_query_receipts.get(operation).copied() else {
            return Ok(());
        };
        let OperationState::Completed { result } = &receipt.state else {
            return Ok(());
        };
        if !(ctx.authorize)("project.resource_archive_source", &[]) {
            return denied().map(|_| ());
        }
        let session = ctx.session.as_ref().ok_or_else(|| {
            BridgeError::new(
                "instance_changed",
                "archive receipt project is no longer bound",
            )
        })?;
        if session.manifest().project_id != project {
            return Err(BridgeError::new(
                "instance_changed",
                "archive receipt belongs to another project",
            ));
        }
        // 不要求原snapshot cursor/PR等于当前作者；旧body保持原来源，权限以当前Session核验。
        let current_revision = session
            .current_project_revision()
            .map_err(BridgeError::from)?;
        let assets = archive_delivery_assets(result)?;
        session
            .authorize_resource_archive_asset_views(project, &assets, current_revision)
            .map_err(BridgeError::from)
    }

    fn acknowledge(&mut self, operation: &str, generation: u64) -> Reply {
        if let Some(tomb) = self.tombstones.get_mut(operation) {
            if tomb.generation != generation {
                return Err(BridgeError::new(
                    "instance_changed",
                    "operation belongs to a retired project grant",
                ));
            }
            tomb.acknowledged = true;
            self.deliver_document_acknowledgement(operation);
            return Ok(
                json!({"operation":operation,"acknowledged":true,"session_generation":generation}),
            );
        }
        let Some(receipt) = self.receipts.get(operation) else {
            return Err(BridgeError::new(
                "unknown",
                "operation expired or was not observed; acknowledgement cannot authorize a retry",
            ));
        };
        if receipt.generation != generation {
            return Err(BridgeError::new(
                "instance_changed",
                "operation belongs to a retired project grant",
            ));
        }
        if !is_acknowledgeable(&receipt.state) {
            return Err(BridgeError::new(
                "not_terminal",
                "pending or uncertain outcomes cannot be acknowledged",
            ));
        }
        // Admission reserves this capacity before the task starts; acknowledgement cannot
        // deadlock behind a full tombstone budget and does not produce a new receipt.
        let receipt = self
            .receipts
            .remove(operation)
            .expect("checked original receipt");
        self.deliver_document_acknowledgement(operation);
        self.archive_query_receipts.remove(operation);
        self.private_debug_receipts.remove(operation);
        self.private_editor_ui_receipts.remove(operation);
        let summary = terminal_summary(&receipt.state);
        self.tombstones.insert(
            operation.to_owned(),
            Tombstone {
                generation,
                acknowledged: true,
                #[cfg(test)]
                terminal_at: receipt.changed,
                summary,
            },
        );
        Ok(json!({"operation":operation,"acknowledged":true,"session_generation":generation}))
    }

    /// Release only a still-owned ordinary candidate. Binding checks deliberately do
    /// not require its old author cursor or published revision to remain current.
    fn cancel_prepared(&mut self, handle: &str, ctx: &HostContext<'_>) -> Reply {
        if handle.is_empty() || handle.len() > 128 {
            return Err(BridgeError::new(
                "invalid_request",
                "opaque prepared handle must contain 1..=128 bytes",
            ));
        }
        if !(ctx.authorize)("command.cancel", &[]) {
            return denied();
        }
        let candidate = self.prepared.get(handle).ok_or_else(|| {
            BridgeError::new("unknown", "prepared handle expired, consumed or belongs to another startup; cancellation does not undo an applied command")
        })?;
        if candidate.created.elapsed() >= Duration::from_secs(300) {
            return Err(BridgeError::new(
                "unknown",
                "prepared handle expired; no cancellation was accepted",
            ));
        }
        if candidate.generation != ctx.session_generation {
            return Err(BridgeError::new(
                "instance_changed",
                "prepared handle belongs to a retired project",
            ));
        }
        candidate.source.check_binding(ctx)?;
        if !is_ordinary_prepared_operation(&candidate.operation)
            || !candidate.plan.is_ordinary_author_plan()
            || self.imports.contains_key(handle)
        {
            return Err(BridgeError::new(
                "invalid_target",
                "command.cancel only releases ordinary unconsumed command.prepare author candidates; use the original source-specific cancellation",
            ));
        }
        let requirements = candidate.plan.authorization_requirements()?;
        if !(ctx.authorize)("command.cancel", requirements)
            || !(ctx.authorize)(&candidate.operation, requirements)
        {
            return denied();
        }
        self.prepared.remove(handle);
        Ok(json!({"prepared":handle,"cancelled":true,"author_history_changed":false}))
    }

    fn start_screenshot(
        &mut self,
        request: super::ScreenshotRequest,
        request_id: String,
        ctx: &HostContext<'_>,
        host: &mut dyn FnMut(ViewIntent) -> Reply,
    ) -> Reply {
        request.validate()?;
        self.ensure_operation_slot(&request_id)?;
        if !(ctx.authorize)("editor.screenshot", &[]) {
            return denied();
        }
        let generation = ctx.session_generation;
        self.insert_pending_receipt(request_id.clone(), generation);
        let result = host(ViewIntent::EditorScreenshot {
            operation: request_id.clone(),
            request,
        });
        if let Ok(value) = &result
            && value["screenshot_pending"] == true
        {
            if let Some(sequence) = value["sequence"].as_u64().filter(|s| *s > 0) {
                self.screenshot_pending
                    .insert(request_id.clone(), (generation, sequence));
            } else {
                self.receipts.get_mut(&request_id).unwrap().state = OperationState::Failed {
                    error: BridgeError::new(
                        "internal",
                        "Host accepted screenshot without a tracking sequence",
                    ),
                };
            }
        } else {
            let state = terminal(result);
            let bytes = encode_bounded(&state, MAX_RESULT_BYTES)
                .map(|b| b.len())
                .unwrap_or(MAX_RESULT_BYTES);
            let receipt = self.receipts.get_mut(&request_id).unwrap();
            receipt.bytes = bytes;
            receipt.state = state;
            receipt.changed = Instant::now();
        }
        Ok(
            json!({"operation":request_id,"session_generation":generation,"receipt":self.receipts[&request_id].state}),
        )
    }

    fn poll_screenshots(
        &mut self,
        ctx: &HostContext<'_>,
        host: &mut dyn FnMut(ViewIntent) -> Reply,
    ) {
        for (operation, (generation, sequence)) in self.screenshot_pending.clone() {
            let result = if !(ctx.authorize)("editor.screenshot", &[]) {
                denied()
            } else {
                host(ViewIntent::EditorScreenshotPoll { sequence })
            };
            if matches!(&result, Ok(v) if v["screenshot_pending"] == true) {
                continue;
            }
            self.screenshot_pending.remove(&operation);
            let state = terminal(result);
            let bytes = encode_bounded(&state, MAX_RESULT_BYTES)
                .map(|b| b.len())
                .unwrap_or(MAX_RESULT_BYTES);
            self.receipts.insert(
                operation,
                Receipt {
                    bytes,
                    generation,
                    state,
                    changed: Instant::now(),
                },
            );
        }
    }

    fn start_view(
        &mut self,
        intent: ViewIntent,
        operation: &str,
        request_id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        self.ensure_operation_slot(&request_id)?;
        self.ensure_idle_for_operation(ctx)?;
        if !(ctx.authorize)(operation, &[]) {
            return denied();
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "editor has no open project"))?;
        let asset = match &intent {
            ViewIntent::SessionClose
            | ViewIntent::EditorUi { .. }
            | ViewIntent::EditorUiPoll { .. }
            | ViewIntent::EditorUiRetire { .. }
            | ViewIntent::EditorUiReadback { .. }
            | ViewIntent::VerifiedFunctionPackageExecution { .. }
            | ViewIntent::Breakpoints { .. }
            | ViewIntent::Runtime { .. }
            | ViewIntent::RuntimePoll { .. }
            | ViewIntent::Project { .. }
            | ViewIntent::ProjectPoll { .. }
            | ViewIntent::EditorScreenshot { .. }
            | ViewIntent::EditorScreenshotPoll { .. } => {
                return Err(BridgeError::new("invalid_request", "use runtime protocol"));
            }
            ViewIntent::ActivateDocument { asset }
            | ViewIntent::SetMode { asset, .. }
            | ViewIntent::Fit { asset }
            | ViewIntent::SetZoom { asset, .. }
            | ViewIntent::SelectWidgets { asset, .. }
            | ViewIntent::SetLayoutBounds { asset, .. }
            | ViewIntent::SetCanvasSize { asset, .. }
            | ViewIntent::PreviewPerform { asset, .. }
            | ViewIntent::ModelPreviewControl { asset, .. } => *asset,
            ViewIntent::ModelPreviewObserve { asset: Some(asset) } => *asset,
            ViewIntent::PreviewObserve { .. } | ViewIntent::ModelPreviewObserve { asset: None } => {
                observation_asset(&ctx.state)
                    .ok_or_else(|| BridgeError::new("not_found", "no active document to observe"))?
            }
        };
        let project = session.manifest().project_id;
        let revision = cell_project::ProjectRevision::new(
            session
                .current_explorer_snapshot()
                .map_err(BridgeError::from)?
                .generation,
        );
        let generation = ctx.session_generation;
        self.insert_pending_receipt(request_id.clone(), generation);
        self.in_flight = true;
        self.mutating = false;
        let panic_intent = intent.clone();
        self.spawn_completion(
            request_id.clone(),
            project,
            generation,
            operation.to_owned(),
            move || {
                // Retry only this immutable authorization read at its original
                // revision. The original operation stays pending; dispatching
                // the View intent still happens once after final Host checks.
                let context = cell_storage::OperationContext::default()
                    .with_priority(cell_storage::OperationPriority::High);
                let check =
                    pollster::block_on(crate::run_input::read_with_backoff(&context, || {
                        session.read_asset_metadata(project, asset, revision)
                    }))
                    .map(|_| ())
                    .map_err(Into::into);
                Finished::View {
                    intent,
                    asset,
                    expected_revision: revision,
                    check,
                }
            },
            move || Finished::View {
                intent: panic_intent,
                asset,
                expected_revision: revision,
                check: Err(BridgeError::new(
                    "internal",
                    "view authorization provider panicked",
                )),
            },
        );
        Self::pending_reply(&request_id, generation)
    }

    fn start_project(
        &mut self,
        request: Request,
        request_id: String,
        ctx: &HostContext<'_>,
        expected_context: Option<AuthorContext>,
    ) -> Reply {
        if requires_author_context(&request) && expected_context.is_none() {
            return Err(BridgeError::new(
                "context_required",
                "author request is missing its original query context",
            ));
        }
        self.ensure_operation_slot(&request_id)?;
        if self.in_flight || !self.lifecycle_pending.is_empty() {
            return Err(BridgeError::new(
                "busy",
                "host has an active project operation",
            ));
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "editor has no open project"))?;
        let (operation, mutating) = match &request {
            Request::ValidateSaved { .. } => ("publication.validate_saved", false),
            Request::PublishSaved { .. } => ("publication.publish_saved", false),
            Request::ProjectSettings { .. } | Request::ProjectSettingsSource { .. } => {
                ("project.settings", false)
            }
            Request::ProjectFoldersSource { .. } => ("project.folders_source", false),
            Request::ProjectAssetPathsSource { .. } => ("project.asset_paths_source", false),
            Request::ProjectResourceArchiveSource { .. } => {
                ("project.resource_archive_source", false)
            }
            Request::ResourcePackageExport { .. } => ("resource.package.export", false),
            Request::Catalog { .. } => ("project.catalog", false),
            Request::SessionStatus => ("session.status", false),
            Request::RecoveryCandidates => ("recovery.candidates", false),
            Request::SaveSettings { .. } => ("project.save_settings", true),
            Request::DiscardAll { .. } => ("session.discard", true),
            Request::RecoveryRestore { .. } => ("recovery.restore", true),
            Request::RecoveryReconcile { .. } => ("recovery.reconcile", true),
            Request::Query { .. } => ("document.query", false),
            Request::AgentQuery { .. } => ("document.query", false),
            Request::Discover { .. } => ("capabilities.discover", false),
            Request::Entrypoint { .. } => ("project.entrypoint", false),
            Request::Prepare { command, .. } => (command_operation(command), false),
            Request::Apply { .. } => ("command.apply", true),
            Request::SaveAll { .. } => ("project.save_all", true),
            Request::SaveDocument { .. } => ("document.save", true),
            Request::History { redo, .. } => (
                if *redo {
                    "history.redo"
                } else {
                    "history.undo"
                },
                true,
            ),
            _ => return Err(BridgeError::unsupported("request has no project handler")),
        };
        if ctx.busy && operation_class(operation) != OperationClass::AuthorQuery {
            return Err(BridgeError::new(
                "busy",
                "Host has an active local project operation",
            ));
        }
        // Apply inherits the reviewed plan's category; a save/history plan must not
        // accidentally require the unrelated AuthorWrite gate as well.
        if !matches!(request, Request::Apply { .. }) {
            ctx.admission.check(operation_class(operation))?;
        }
        if !(ctx.authorize)(operation, &[]) {
            return denied();
        }
        if let Request::ResourcePackageExport {
            selection, output, ..
        } = &request
        {
            output
                .validate()
                .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
            if selection.is_empty() || selection.len() > 2048 {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "resource export selection requires 1..2048 original entries",
                ));
            }
        }
        if let Request::PublishSaved { output, .. } = &request {
            output
                .validate()
                .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
        }
        let prepared = if let Request::Apply { prepared } = &request {
            let plan = self.prepared.get(prepared).ok_or_else(|| {
                BridgeError::new(
                    "unknown",
                    "prepared handle expired, consumed or belongs to another startup",
                )
            })?;
            if plan.created.elapsed() >= Duration::from_secs(300) {
                return Err(BridgeError::new(
                    "unknown",
                    "prepared handle expired; review a new request",
                ));
            }
            if plan.generation != ctx.session_generation {
                return Err(BridgeError::new(
                    "instance_changed",
                    "prepared handle belongs to a retired project",
                ));
            }
            ctx.admission.check(operation_class(&plan.operation))?;
            plan.source.check(ctx)?;
            if expected_context
                .as_ref()
                .is_some_and(|expected| *expected != plan.source.context(&self.instance().instance))
            {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "apply context differs from the reviewed plan",
                ));
            }
            plan.plan.authorization_requirements()?;
            if !plan
                .plan
                .authorization_requirements()
                .is_ok_and(|requirements| {
                    (ctx.authorize)(&plan.operation, requirements)
                        && (ctx.authorize)("command.apply", requirements)
                })
            {
                return denied();
            }
            self.mark_import_apply(prepared, &request_id);
            let mut retained = self.prepared.remove(prepared).unwrap();
            retained.plan.retain_original_write(&mut retained.source);
            Some(retained)
        } else {
            None
        };
        if let Request::Prepare { command, label, .. } = &request {
            validate_command(command)?;
            if label.len() > 1024 {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "command label exceeds 1024 bytes",
                ));
            }
        }
        let id = request_id;
        let generation = ctx.session_generation;
        let project = session.manifest().project_id;
        #[cfg(feature = "memory-authoring-test")]
        let reconcile_source = if let Request::RecoveryReconcile { operation } = &request {
            Some(self.reconciliation_source(operation, ctx)?)
        } else {
            None
        };
        #[cfg(not(feature = "memory-authoring-test"))]
        let reconcile_source: Option<SourceLease> = None;
        let mut source = if let Some(source) = reconcile_source {
            Some(source)
        } else if let Some(prepared) = &prepared {
            Some(prepared.source.clone())
        } else {
            Some(SourceLease::capture(session.clone(), generation)?)
        };
        #[cfg(feature = "memory-authoring-test")]
        session_engine::retain_new_request(source.as_mut().expect("captured source"), &request)?;
        #[cfg(feature = "memory-authoring-test")]
        session_engine::authorize_lifecycle_request(
            source.as_ref().expect("captured source"),
            &request,
            ctx,
        )?;
        if let Some(expected) = expected_context {
            if source
                .as_ref()
                .expect("write source")
                .context(&self.instance().instance)
                != expected
            {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "author source changed before preparation admission",
                ));
            }
        }
        let publication_context = matches!(
            request,
            Request::ValidateSaved { .. }
                | Request::PublishSaved { .. }
                | Request::ResourcePackageExport { .. }
        )
        .then(cell_storage::OperationContext::default);
        if let Some(context) = &publication_context {
            self.publication_active =
                Some((source.clone().expect("publication source"), context.clone()));
        }
        let query_context = (!requires_author_context(&request)).then(|| {
            source
                .as_ref()
                .expect("source captured")
                .context(&self.instance().instance)
        });
        if matches!(&request, Request::ProjectResourceArchiveSource { .. }) {
            // 复用原operation准入：上方已保留MAX_OPERATIONS/MAX_TOMBSTONES/body额度。
            self.archive_query_receipts.insert(id.clone(), project);
        }
        self.insert_pending_receipt(id.clone(), generation);
        self.in_flight = true;
        self.mutating = mutating;
        let query_read_context = cell_storage::OperationContext::default();
        let query_read_deadline = Instant::now() + Duration::from_secs(30);
        let source_for_panic = source.clone();
        self.spawn_completion(
            id.clone(),
            project,
            generation,
            operation.to_owned(),
            move || {
                // Future is constructed and driven on this worker; the GUI never blocks on I/O.
                if query_context.is_some() {
                    if let Err(error) = source
                        .as_ref()
                        .expect("query source")
                        .check_state_on_worker(&query_read_context, query_read_deadline)
                    {
                        return Finished::ContextValue {
                            source: source.clone().unwrap(),
                            result: Err(query_source_error("before read", error)),
                        };
                    }
                }
                let finished = match request {
                    Request::ResourcePackageExport {
                        selection,
                        source: policy,
                        expected_revision,
                        output,
                    } => resource_package_engine::build_exchange(
                        source.clone().expect("exchange source"),
                        selection,
                        policy,
                        expected_revision,
                        output,
                        publication_context.expect("exchange context"),
                    ),
                    Request::ValidateSaved {
                        profile,
                        expected_revision,
                    } => publication_engine::build(
                        source.clone().expect("publication source"),
                        profile,
                        expected_revision,
                        None,
                        publication_context.expect("publication context"),
                    ),
                    Request::PublishSaved {
                        profile,
                        expected_revision,
                        output,
                    } => publication_engine::build(
                        source.clone().expect("publication source"),
                        profile,
                        expected_revision,
                        Some(output),
                        publication_context.expect("publication context"),
                    ),
                    request => run_project_task(session, request, prepared, source.clone()),
                };
                if let (Some(context), Finished::Value(result)) = (&query_context, &finished) {
                    let result = result.clone().and_then(|mut value| {
                        source
                            .as_ref()
                            .expect("query source")
                            .check_state_on_worker(&query_read_context, query_read_deadline)
                            .map_err(|error| query_source_error("after read", error))?;
                        value
                            .as_object_mut()
                            .ok_or_else(|| {
                                BridgeError::new("internal", "author query must return an object")
                            })?
                            .insert(
                                "context".into(),
                                serde_json::to_value(context).expect("context JSON"),
                            );
                        Ok(value)
                    });
                    Finished::ContextValue {
                        source: source.clone().unwrap(),
                        result,
                    }
                } else {
                    finished
                }
            },
            move || {
                let error =
                    BridgeError::new("unknown", "provider panicked; do not replay the operation");
                if mutating {
                    Finished::Project {
                        source: source_for_panic.expect("writes retain original source"),
                        result: Err(error),
                    }
                } else {
                    Finished::Value(Err(error))
                }
            },
        );
        Self::pending_reply(&id, generation)
    }
}

#[cfg(test)]
fn test_author_context(app: &Automation, session: &ProjectSessionHandle) -> AuthorContext {
    SourceLease::capture(session.clone(), 0)
        .unwrap()
        .context(&app.instance().instance)
}

#[cfg(test)]
fn checked_test_request(
    app: &Automation,
    session: &ProjectSessionHandle,
    generation: u64,
    request: Request,
) -> Request {
    if requires_author_context(&request) {
        Request::Checked {
            expected_context: SourceLease::capture(session.clone(), generation)
                .unwrap()
                .context(&app.instance().instance),
            request: Box::new(request),
        }
    } else {
        request
    }
}

#[cfg(test)]
#[path = "tests/asset_paths_source_tests.rs"]
mod asset_paths_source_tests;
#[cfg(all(test, feature = "memory-first-authoring"))]
#[path = "tests/core_tests.rs"]
mod core_tests;
#[cfg(all(test, feature = "memory-authoring-test"))]
#[path = "tests/effective_capabilities_tests.rs"]
mod effective_capabilities_tests;
#[cfg(test)]
#[path = "tests/folders_source_tests.rs"]
mod folders_source_tests;
#[cfg(all(test, feature = "memory-first-authoring"))]
#[path = "tests/hosted_behavior_protocol_tests.rs"]
mod hosted_behavior_protocol_tests;
#[cfg(all(test, feature = "memory-first-authoring"))]
#[path = "tests/m7_protocol_tests.rs"]
mod m7_protocol_tests;
#[cfg(test)]
#[path = "tests/resource_archive_tests.rs"]
mod resource_archive_tests;
#[cfg(all(test, feature = "memory-authoring-test"))]
#[path = "tests/result_guard_runtime_tests.rs"]
mod result_guard_runtime_tests;
#[cfg(test)]
#[path = "tests/result_lifecycle_tests.rs"]
mod result_lifecycle_tests;
