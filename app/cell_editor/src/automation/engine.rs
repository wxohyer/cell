use super::{native::Server, protocol::*};
use cell_project::{AuthorizationRequirement, ProjectPreparedCommand, ProjectSessionHandle};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

/// Trusted Host supplies the already-open session. `authorize` checks the grant's operation
/// subset and ALL affected requirements. Empty requirements never imply permission to write.
pub struct HostContext<'a> {
    pub session: Option<cell_project::ProjectSessionHandle>,
    pub session_generation: u64,
    /// Workbench observations only. Author content must use authorized query ports.
    pub state: Value,
    pub busy: bool,
    pub authorize: &'a dyn Fn(&str, &[AuthorizationRequirement]) -> bool,
}
struct Receipt {
    bytes: usize,
    generation: u64,
    state: OperationState,
    changed: Instant,
}
struct Prepared {
    bytes: usize,
    generation: u64,
    operation: String,
    plan: ProjectPreparedCommand,
    created: Instant,
}
enum Finished {
    Value(Reply),
    View {
        intent: ViewIntent,
        asset: db::AssetId,
        expected_revision: cell_project::ProjectRevision,
        check: Result<(), BridgeError>,
    },
    Prepared {
        plan: Result<ProjectPreparedCommand, BridgeError>,
        apply_after: bool,
    },
}
struct Completion {
    id: String,
    project: db::ProjectId,
    generation: u64,
    operation: String,
    result: Finished,
}
/// Original identity and terminal result; Host must consume Applied even after switching views.
pub struct CompletedProjectResult {
    pub project: db::ProjectId,
    pub session_generation: u64,
    pub result: cell_project::ProjectCommandResult,
}
pub struct Automation {
    server: Server,
    grant: String,
    generation: u64,
    receipts: HashMap<String, Receipt>,
    prepared: HashMap<String, Prepared>,
    tx: SyncSender<Completion>,
    rx: Receiver<Completion>,
    wake: Arc<dyn Fn() + Send + Sync>,
    in_flight: bool,
    mutating: bool,
    completed_results: Vec<CompletedProjectResult>,
}
impl Automation {
    pub fn start(wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, BridgeError> {
        let server = Server::start(wake.clone())?;
        let (tx, rx) = mpsc::sync_channel(32);
        Ok(Self {
            server,
            grant: uuid::Uuid::new_v4().to_string(),
            generation: 0,
            receipts: HashMap::new(),
            prepared: HashMap::new(),
            tx,
            rx,
            wake,
            in_flight: false,
            mutating: false,
            completed_results: Vec::new(),
        })
    }
    pub fn instance(&self) -> &Instance {
        &self.server.instance
    }
    /// Include this in Host wake scheduling. An active write also gates GUI author commands.
    pub fn has_work(&self) -> bool {
        self.in_flight
    }
    pub fn is_mutating(&self) -> bool {
        self.mutating
    }
    pub fn take_completed_results(&mut self) -> Vec<CompletedProjectResult> {
        std::mem::take(&mut self.completed_results)
    }
    pub fn pump(&mut self, ctx: HostContext<'_>, view: &mut dyn FnMut(ViewIntent) -> Reply) {
        if self.generation != ctx.session_generation {
            self.generation = ctx.session_generation;
            self.grant = uuid::Uuid::new_v4().to_string();
            self.prepared.clear();
        }
        self.prepared
            .retain(|_, v| v.created.elapsed() < Duration::from_secs(300));
        self.receipts.retain(|_, v| {
            matches!(v.state, OperationState::Pending)
                || matches!(&v.state, OperationState::Failed{error} if matches!(error.code.as_str(),"unknown"|"recovery_required"|"faulted_session"|"storage_unavailable"|"transport"))
                || v.changed.elapsed() < Duration::from_secs(600)
        });
        while let Ok(completion) = self.rx.try_recv() {
            self.in_flight = false;
            self.mutating = false;
            if let Finished::Value(Ok(value)) = &completion.result {
                if let Ok(result) =
                    serde_json::from_value::<cell_project::ProjectCommandResult>(value.clone())
                {
                    self.completed_results.push(CompletedProjectResult {
                        project: completion.project,
                        session_generation: completion.generation,
                        result,
                    });
                }
            }
            let state = match completion.result {
                Finished::Value(result) => terminal(result),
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
                    if matches!(intent, ViewIntent::PreviewObserve { .. })
                        && observation_asset(&ctx.state) != Some(asset)
                    {
                        return Err(BridgeError::new(
                            "instance_changed",
                            "preview changed during authorization",
                        ));
                    }
                    view(intent)
                })),
                Finished::Prepared {
                    plan: result,
                    apply_after,
                } => match result {
                    Err(error) => OperationState::Failed { error },
                    Ok(plan) => {
                        if completion.generation != ctx.session_generation {
                            OperationState::Failed {
                                error: BridgeError::new(
                                    "instance_changed",
                                    "project session changed during preparation",
                                ),
                            }
                        } else if !apply_after && self.prepared.len() >= MAX_PREPARED {
                            OperationState::Failed {
                                error: BridgeError::new(
                                    "budget_exceeded",
                                    "prepared capacity reached",
                                ),
                            }
                        } else if let Err(error) = plan.authorization_requirements() {
                            OperationState::Failed {
                                error: error.into(),
                            }
                        } else if !plan.authorization_requirements().is_ok_and(|requirements| {
                            (ctx.authorize)(&completion.operation, requirements)
                        }) {
                            OperationState::Failed {
                                error: BridgeError::new(
                                    "permission_denied",
                                    "grant excludes affected capabilities or scope",
                                ),
                            }
                        } else if encode_bounded(plan.preview(), MAX_RESULT_BYTES / 2).is_err() {
                            OperationState::Failed {
                                error: BridgeError::new(
                                    "budget_exceeded",
                                    "complete review exceeds budget",
                                ),
                            }
                        } else if apply_after {
                            let (tx, wake, id, generation, operation) = (
                                self.tx.clone(),
                                self.wake.clone(),
                                completion.id.clone(),
                                completion.generation,
                                completion.operation.clone(),
                            );
                            let session = ctx
                                .session
                                .clone()
                                .expect("session generation remains active");
                            let project = completion.project;
                            self.in_flight = true;
                            self.mutating = true;
                            std::thread::spawn(move || {
                                let result =
                                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                        pollster::block_on(session.apply_prepared(plan))
                                            .map(|v| serde_json::to_value(v).unwrap())
                                            .map_err(Into::into)
                                    }))
                                    .unwrap_or_else(|_| {
                                        Err(BridgeError::new(
                                            "unknown",
                                            "provider panicked; do not replay",
                                        ))
                                    });
                                let _ = tx.send(Completion {
                                    id,
                                    project,
                                    generation,
                                    operation,
                                    result: Finished::Value(result),
                                });
                                wake();
                            });
                            OperationState::Pending
                        } else {
                            let encoded = encode_bounded(plan.preview(), MAX_RESULT_BYTES / 2)
                                .expect("review budget checked");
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
                                self.prepared.insert(
                                    handle.clone(),
                                    Prepared {
                                        bytes: encoded.len(),
                                        generation: completion.generation,
                                        operation: completion.operation,
                                        plan,
                                        created: Instant::now(),
                                    },
                                );
                                OperationState::Completed {
                                    result: json!({"prepared":handle,"review":review,"expires_in_seconds":300}),
                                }
                            }
                        }
                    }
                },
            };
            if let Some(receipt) = self.receipts.get_mut(&completion.id) {
                receipt.bytes = serde_json::to_vec(&state).map_or(MAX_RESULT_BYTES, |v| v.len());
                receipt.state = state;
                receipt.changed = Instant::now();
            }
        }
        for _ in 0..8 {
            let Ok(incoming) = self.server.incoming.try_recv() else {
                break;
            };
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
        if uuid::Uuid::parse_str(&envelope.request_id).is_err() {
            return Err(BridgeError::new(
                "invalid_request",
                "request_id must be a UUID correlation ID",
            ));
        }
        if envelope.version != PROTOCOL_VERSION {
            return Err(BridgeError::unsupported("protocol version mismatch"));
        }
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
        match envelope.request {
            Request::Attach => unreachable!(),
            Request::State => Ok(ctx.state.clone()),
            Request::Capabilities => Ok(host_capabilities(ctx)),
            Request::Operation { operation } => Ok(match self.receipts.get(&operation) {
                Some(receipt) if receipt.generation == ctx.session_generation => {
                    json!({"operation":operation,"session_generation":receipt.generation,"receipt":receipt.state})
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
            }),
            Request::View { intent } => {
                if matches!(
                    intent,
                    ViewIntent::PreviewObserve { .. } | ViewIntent::PreviewPerform { .. }
                ) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "use the declared preview protocol method",
                    ));
                }
                self.start_view(intent, "editor.view_intent", envelope.request_id, ctx)
            }
            Request::PreviewObserve {
                expected_generation,
            } => self.start_view(
                ViewIntent::PreviewObserve {
                    expected_generation,
                },
                "preview.observe",
                envelope.request_id,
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
                    envelope.request_id,
                    ctx,
                )
            }
            request => self.start_project(request, envelope.request_id, ctx),
        }
    }
    fn start_view(
        &mut self,
        intent: ViewIntent,
        operation: &str,
        request_id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        if self.receipts.contains_key(&request_id) {
            return Err(BridgeError::new(
                "already_submitted",
                "query the original operation instead of replaying",
            )
            .with_operation(request_id));
        }
        if self.in_flight || ctx.busy {
            return Err(BridgeError::new(
                "busy",
                "Host has an active project operation",
            ));
        }
        if self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.values().map(|v| v.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full",
            ));
        }
        if !(ctx.authorize)(operation, &[]) {
            return denied();
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "editor has no open project"))?;
        let asset = match &intent {
            ViewIntent::ActivateDocument { asset }
            | ViewIntent::SetMode { asset, .. }
            | ViewIntent::Fit { asset }
            | ViewIntent::SetZoom { asset, .. }
            | ViewIntent::PreviewPerform { asset, .. } => *asset,
            ViewIntent::PreviewObserve { .. } => observation_asset(&ctx.state)
                .ok_or_else(|| BridgeError::new("not_found", "no active document to observe"))?,
        };
        let project = session.manifest().project_id;
        let revision = cell_project::ProjectRevision::new(
            session
                .current_explorer_snapshot()
                .map_err(BridgeError::from)?
                .generation,
        );
        let generation = ctx.session_generation;
        self.receipts.insert(
            request_id.clone(),
            Receipt {
                bytes: 0,
                generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        self.in_flight = true;
        self.mutating = false;
        let (tx, wake, id, operation) = (
            self.tx.clone(),
            self.wake.clone(),
            request_id.clone(),
            operation.to_owned(),
        );
        std::thread::spawn(move || {
            let check = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pollster::block_on(session.read_asset_metadata(project, asset, revision))
                    .map(|_| ())
                    .map_err(Into::into)
            }))
            .unwrap_or_else(|_| {
                Err(BridgeError::new(
                    "internal",
                    "view authorization provider panicked",
                ))
            });
            let _ = tx.send(Completion {
                id,
                project,
                generation,
                operation,
                result: Finished::View {
                    intent,
                    asset,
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
    fn start_project(
        &mut self,
        request: Request,
        request_id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        if self.receipts.contains_key(&request_id) {
            return Err(BridgeError::new(
                "already_submitted",
                "request ID exists; query original operation instead of replaying",
            )
            .with_operation(request_id));
        }
        if self.in_flight || ctx.busy {
            return Err(BridgeError::new(
                "busy",
                "host has an active project operation",
            ));
        }
        if self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.values().map(|v| v.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full; terminal receipts expire after 600 seconds",
            ));
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "editor has no open project"))?;
        let (operation, mutating) = match &request {
            Request::Catalog { .. } => ("project.catalog", false),
            Request::Query { .. } => ("document.query", false),
            Request::Discover { .. } => ("capabilities.discover", false),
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
        if !(ctx.authorize)(operation, &[]) {
            return denied();
        }
        let prepared = if let Request::Apply { prepared } = &request {
            let plan = self.prepared.get(prepared).ok_or_else(|| {
                BridgeError::new(
                    "unknown",
                    "prepared handle expired, consumed or belongs to another startup",
                )
            })?;
            if plan.generation != ctx.session_generation {
                return Err(BridgeError::new(
                    "instance_changed",
                    "prepared handle belongs to a retired project",
                ));
            }
            plan.plan
                .authorization_requirements()
                .map_err(BridgeError::from)?;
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
            Some(self.prepared.remove(prepared).unwrap().plan)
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
        self.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        self.in_flight = true;
        self.mutating = mutating;
        let (tx, wake, completion_id) = (self.tx.clone(), self.wake.clone(), id.clone());
        let operation = operation.to_owned();
        std::thread::spawn(move || {
            // Future is constructed and driven on this worker; the GUI never blocks on I/O.
            // Catching a provider panic preserves Unknown instead of encouraging a replay.
            let completed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(session, request, prepared)
            }));
            let result = completed.unwrap_or_else(|_| {
                Finished::Value(Err(BridgeError::new(
                    "unknown",
                    "provider panicked; do not replay the operation",
                )))
            });
            let _ = tx.send(Completion {
                id: completion_id,
                project,
                generation,
                operation,
                result,
            });
            wake();
        });
        Ok(
            json!({"operation":id,"receipt":OperationState::Pending,"session_generation":generation}),
        )
    }
}
fn observation_asset(state: &Value) -> Option<db::AssetId> {
    serde_json::from_value(state.get("active_view")?.get("asset")?.clone()).ok()
}
fn host_capabilities(ctx: &HostContext<'_>) -> Value {
    let mut capabilities = capabilities();
    capabilities["write_enabled"] = json!((ctx.authorize)("command.apply", &[]));
    capabilities
}
fn bridge_domain_view(mut view: cell_project::ProjectDomainView) -> Value {
    // This is a narrower capability projection, not a second domain implementation.
    view.schema.operations.retain(|operation| {
        !operation
            .action
            .operation
            .as_str()
            .starts_with("ui.binding")
    });
    for node in &mut view.snapshot.nodes {
        node.affordances
            .retain(|action| !action.operation.as_str().starts_with("ui.binding"));
    }
    serde_json::to_value(view).unwrap()
}
fn denied() -> Reply {
    Err(BridgeError::new(
        "permission_denied",
        "operation is outside the Host-approved attach grant",
    ))
}
fn terminal(reply: Reply) -> OperationState {
    match reply {
        Ok(result) => OperationState::Completed { result },
        Err(error) => OperationState::Failed { error },
    }
}
fn command_operation(command: &cell_project::ProjectCommand) -> &'static str {
    use cell_project::ProjectCommand::*;
    match command {
        ApplySemanticAction { .. } => "command.prepare.semantic",
        CreateFolder { .. } | CreateAsset { .. } => "command.prepare.create",
        RenameEntry { .. } => "command.prepare.rename",
        DeleteEntries { .. } => "command.prepare.delete",
        MoveEntries { .. } => "command.prepare.move",
        DuplicateAssets { .. } => "command.prepare.duplicate",
        CommitWorkingCopy { .. } => "document.save",
        SaveAll => "project.save_all",
        _ => "command.prepare.unsupported",
    }
}
fn validate_command(command: &cell_project::ProjectCommand) -> Result<(), BridgeError> {
    use cell_project::ProjectCommand::*;
    match command {
        ApplySemanticAction { request, .. } => {
            let operation = request.operation.to_string();
            if request.expected_revision.is_none() || request.dry_run {
                return Err(BridgeError::new(
                    "invalid_request",
                    "semantic author edits require the exact document revision and dry_run=false",
                ));
            }
            if operation == "ui.binding_set" || operation.starts_with("ui.binding") {
                return Err(BridgeError::unsupported(
                    "Blueprint business bindings are outside this implementation",
                ));
            }
            if operation == "ui.property_set" {
                if let Some(cell_semantics::SemanticValue::Text(property)) =
                    request.arguments.get(&"ui.property_name".parse().unwrap())
                {
                    let property = property.to_ascii_lowercase();
                    let attribute = property.strip_prefix("attribute.").unwrap_or(&property);
                    if attribute.starts_with("bind")
                        || attribute.starts_with("on")
                        || attribute.starts_with("command")
                    {
                        return Err(BridgeError::unsupported(
                            "behavior attributes are excluded from this bridge",
                        ));
                    }
                }
            }
            if operation == "ui.widget_paste"
                && request
                    .arguments
                    .contains_key(&"ui.fragment".parse().unwrap())
            {
                return Err(BridgeError::unsupported(
                    "external UI fragments require a formal behavior-policy adapter; use existing authorized source copy or create typed components",
                ));
            }
            Ok(())
        }
        CreateFolder { .. }
        | CreateAsset { .. }
        | RenameEntry { .. }
        | DeleteEntries { .. }
        | MoveEntries { .. }
        | DuplicateAssets { .. }
        | CommitWorkingCopy { .. }
        | SaveAll => Ok(()),
        _ => Err(BridgeError::unsupported(
            "use a declared bounded operation; filesystem, migrations and lifecycle commands are unavailable",
        )),
    }
}
fn run(
    session: ProjectSessionHandle,
    request: Request,
    prepared: Option<ProjectPreparedCommand>,
) -> Finished {
    let result: Reply = match request {
        Request::Catalog { query } => pollster::block_on(session.query_assets(query))
            .map(|v| serde_json::to_value(v).unwrap())
            .map_err(Into::into),
        Request::Query { query } | Request::Discover { query } => {
            pollster::block_on(session.query_domain(query))
                .map(bridge_domain_view)
                .map_err(Into::into)
        }
        Request::Prepare {
            command,
            label,
            expected_revision,
        } => {
            return Finished::Prepared {
                plan: pollster::block_on(session.prepare_command(
                    command,
                    label,
                    expected_revision,
                ))
                .map_err(Into::into),
                apply_after: false,
            };
        }
        Request::Apply { .. } => {
            pollster::block_on(session.apply_prepared(prepared.expect("validated opaque prepared")))
                .map(|v| serde_json::to_value(v).unwrap())
                .map_err(Into::into)
        }
        Request::SaveAll { expected_revision } => {
            return Finished::Prepared {
                plan: pollster::block_on(session.prepare_command(
                    cell_project::ProjectCommand::SaveAll,
                    "AI 保存全部作者文档".into(),
                    expected_revision,
                ))
                .map_err(Into::into),
                apply_after: true,
            };
        }
        Request::SaveDocument {
            asset,
            expected_revision,
        } => {
            return Finished::Prepared {
                plan: pollster::block_on(session.prepare_command(
                    cell_project::ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "AI 保存作者文档".into(),
                    },
                    "AI 保存作者文档".into(),
                    expected_revision,
                ))
                .map_err(Into::into),
                apply_after: true,
            };
        }
        Request::History {
            redo,
            expected_revision,
        } => pollster::block_on(session.execute_command_at_revision(
            if redo {
                cell_project::ProjectCommand::Redo
            } else {
                cell_project::ProjectCommand::Undo
            },
            if redo { "AI 重做" } else { "AI 撤销" }.into(),
            expected_revision,
        ))
        .map(|v| serde_json::to_value(v).unwrap())
        .map_err(Into::into),
        _ => Err(BridgeError::unsupported("no project task")),
    };
    Finished::Value(result)
}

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
            authorize: &|_, _| true,
        }
    }
    fn dispatch(app: &mut Automation, session: &ProjectSessionHandle, request: Request) -> Reply {
        let envelope = Envelope {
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
        assert_eq!(result["receipt"]["result"]["status"], "applied", "{result}");
        assert!(dispatch(&mut app, &session, Request::Apply { prepared: handle }).is_err());
        let completed = app.take_completed_results();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].project, session.manifest().project_id);
        assert_eq!(
            completed[0].result.status,
            cell_project::ProjectCommandStatus::Applied
        );
        let stale = dispatch(
            &mut app,
            &session,
            create_request(&session, "Stale", initial),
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
        assert_eq!(undone["receipt"]["result"]["status"], "applied", "{undone}");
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
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: Request::Apply {
                prepared: handle.clone(),
            },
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
            ..context(&session, 0)
        };
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: create_request(&session, "Busy", rev),
        };
        assert_eq!(
            app.dispatch(envelope, &ctx, &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "busy"
        );
        let envelope = Envelope {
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
        let client = std::thread::spawn(move || super::super::request(&instance, Request::State));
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
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::layout_authoring()))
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
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::layout_authoring()))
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
            request_id: cell_id::IdGeneratorExt::generate(
                &mut cell_id::SystemIdGenerator::default(),
            ),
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
        assert_eq!(result["receipt"]["result"]["status"], "applied", "{result}");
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
        let decoded = ui_editor::UiProjectAdapter::layout_authoring()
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
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::layout_authoring()))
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
        let plan = pollster::block_on(session.prepare_command(
            command.clone(),
            "断连测试".into(),
            revision,
        ))
        .unwrap();
        let handle = uuid::Uuid::new_v4().to_string();
        app.prepared.insert(
            handle.clone(),
            Prepared {
                bytes: 0,
                generation: 0,
                operation: "command.prepare.create".into(),
                plan,
                created: Instant::now(),
            },
        );
        let id = uuid::Uuid::new_v4().to_string();
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            request_id: id.clone(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: Request::Apply { prepared: handle },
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
        socket.shutdown(std::net::Shutdown::Both).unwrap();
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
        assert_eq!(
            app.take_completed_results()[0].result.status,
            cell_project::ProjectCommandStatus::Applied
        );
        let repeat = Envelope {
            version: PROTOCOL_VERSION,
            request_id: id.clone(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: Request::Prepare {
                command,
                label: "不会重放".into(),
                expected_revision: revision,
            },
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
