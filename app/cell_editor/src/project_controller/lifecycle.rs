//! Tracked project lifecycle through the same provider and normal ProjectOpened consumer.
use super::*;
use crate::automation::lifecycle_protocol::HostLifecycleOutcome;
#[derive(Default)]
pub(super) struct LifecycleControllerState {
    pub active: Option<u64>,
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    admitted: std::collections::BTreeSet<u64>,
    #[cfg(test)]
    request_constructions: usize,
    #[cfg(test)]
    dispatch_calls: usize,
    original_intent: Option<crate::automation::ProjectIntent>,
    original_request: Option<cell_project::ProjectLifecycleRequest>,
    pub(super) core_receipt: Option<LifecycleCoreReceipt>,
    pub(super) host_outcome: Option<HostLifecycleOutcome>,
    pub(super) activation_started: bool,
    activation_source: Option<ProjectPresentationSource>,
    returned_session_record: Option<cell_project::ProjectStoreRecord>,
    completed: VecDeque<ProjectLifecycleCompletion>,
}
#[cfg_attr(all(target_arch = "wasm32", not(feature = "read-scale-benchmark")), allow(dead_code, reason = "release web shares receipt types but does not expose the lifecycle automation transport"))]
pub(crate) struct ProjectLifecycleCompletion {
    pub sequence: u64,
    pub project: Option<ProjectId>,
    pub generation: u64,
    pub error: Option<ProjectControllerErrorCode>,
    pub status: String,
    pub original_intent: Option<crate::automation::ProjectIntent>,
    pub original_request: Option<cell_project::ProjectLifecycleRequest>,
    pub core_receipt: Option<LifecycleCoreReceipt>,
    pub host_outcome: Option<HostLifecycleOutcome>,
    pub returned_session_record: Option<cell_project::ProjectStoreRecord>,
    pub target_installed: Option<bool>,
}
/// Snapshot the actual Core outcome BEFORE its convenience Session conversion.
/// These facts are independent of subsequent view/activation/list projection.
#[derive(Clone)]
pub(crate) struct LifecycleCoreReceipt {
    pub command_id: cell_project::ProjectCommandId,
    pub outcome: LifecycleCoreOutcome,
}
#[derive(Clone)]
#[cfg_attr(all(target_arch = "wasm32", not(feature = "read-scale-benchmark")), allow(dead_code, reason = "release web shares receipt types but does not expose the lifecycle automation transport"))]
pub(crate) enum LifecycleCoreOutcome {
    Created {
        record: cell_project::ProjectStoreRecord,
    },
    CreatedNeedsOpen {
        record: cell_project::ProjectStoreRecord,
        error: serde_json::Value,
    },
    Rejected {
        error: serde_json::Value,
    },
    Unknown {
        error: serde_json::Value,
    },
}
#[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
fn store_error_evidence(error: &cell_project::ProjectStoreError) -> serde_json::Value {
    use cell_project::ProjectStoreError;
    use serde_json::json;
    let detail = match error {
        ProjectStoreError::CreationRecovery { context, error } => {
            // Serialize the original Core-owned readonly coordinates intact.
            // Its publication CID/plan are NOT the outer lifecycle correlation.
            json!({"kind":"creation_recovery","context":context,"error":store_error_evidence(error)})
        }
        ProjectStoreError::PublishedNeedsOpen { record, error } => {
            json!({"kind":"published_needs_open","record":record,"error":store_error_evidence(error)})
        }
        ProjectStoreError::OutcomeUnknown(error) => {
            json!({"kind":"outcome_unknown","error":store_error_evidence(error)})
        }
        ProjectStoreError::Unsupported { operation } => {
            json!({"kind":"unsupported","operation":operation})
        }
        ProjectStoreError::ReadAdmission(error) => {
            json!({"kind":"read_admission","reason":format!("{error:?}")})
        }
        ProjectStoreError::InvalidLocator(locator) => {
            json!({"kind":"invalid_locator","locator":locator})
        }
        ProjectStoreError::Provider {
            code,
            operation,
            message,
        } => json!({"kind":"provider","code":code,"operation":operation,"message":message}),
    };
    json!({"code":error.code(),"message":error.to_string(),"detail":detail})
}
#[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
fn guard_failure_outcome(failure: &ProjectTaskFailure) -> Option<HostLifecycleOutcome> {
    let error = match failure {
        ProjectTaskFailure::Session(error) => {
            serde_json::json!({"kind":"session","code":error.code(),"operation":error.operation(),"message":error.provider_message()})
        }
        ProjectTaskFailure::Store(error) => store_error_evidence(error),
        // Internal/lost completion remains Unknown, never a fabricated rejection.
        ProjectTaskFailure::Internal(_) => return None,
    };
    Some(HostLifecycleOutcome::AuthorGuardRejected { error })
}
impl LifecycleCoreReceipt {
    #[cfg(not(target_arch = "wasm32"))]
    fn from_document_result(
        command_id: cell_project::ProjectCommandId,
        locator: ProjectLocator,
        result: &Result<
            cell_project::ProjectDocumentProjectHandle,
            cell_project::ProjectStoreError,
        >,
    ) -> Self {
        use cell_project::ProjectStoreError;
        let outcome = match result {
            Ok(session) => LifecycleCoreOutcome::Created {
                record: cell_project::ProjectStoreRecord {
                    project_id: session.manifest().project_id,
                    name: session.manifest().name.clone(),
                    locator,
                },
            },
            Err(ProjectStoreError::PublishedNeedsOpen { record, error }) => {
                LifecycleCoreOutcome::CreatedNeedsOpen {
                    record: record.clone(),
                    error: store_error_evidence(error),
                }
            }
            Err(
                error @ (ProjectStoreError::OutcomeUnknown(_)
                | ProjectStoreError::CreationRecovery { .. }),
            ) => LifecycleCoreOutcome::Unknown {
                error: store_error_evidence(error),
            },
            Err(error) => LifecycleCoreOutcome::Rejected {
                error: store_error_evidence(error),
            },
        };
        Self {
            command_id,
            outcome,
        }
    }

    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    fn from_result(
        result: &cell_project::ProjectLifecycleResult,
        locator: Option<ProjectLocator>,
    ) -> Self {
        use cell_project::ProjectLifecycleOutcome;
        let outcome = match &result.outcome {
            ProjectLifecycleOutcome::Created(session) => {
                let manifest = session.manifest();
                LifecycleCoreOutcome::Created {
                    record: cell_project::ProjectStoreRecord {
                        project_id: manifest.project_id,
                        name: manifest.name.clone(),
                        locator: locator
                            .unwrap_or(ProjectLocator::BrowserProject(manifest.project_id)),
                    },
                }
            }
            ProjectLifecycleOutcome::CreatedNeedsOpen { record, error } => {
                LifecycleCoreOutcome::CreatedNeedsOpen {
                    record: record.clone(),
                    error: store_error_evidence(error),
                }
            }
            ProjectLifecycleOutcome::Rejected(error) => LifecycleCoreOutcome::Rejected {
                error: store_error_evidence(error),
            },
            ProjectLifecycleOutcome::Unknown(error) => LifecycleCoreOutcome::Unknown {
                error: store_error_evidence(error),
            },
        };
        Self {
            command_id: result.command_id,
            outcome,
        }
    }
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    fn value(&self) -> serde_json::Value {
        use serde_json::json;
        match &self.outcome {
            LifecycleCoreOutcome::Created { record } => json!({"status":"created","record":record}),
            LifecycleCoreOutcome::CreatedNeedsOpen { record, error } => {
                json!({"status":"created_needs_open","record":record,"error":error})
            }
            LifecycleCoreOutcome::Rejected { error } => json!({"status":"rejected","error":error}),
            LifecycleCoreOutcome::Unknown { error } => json!({"status":"unknown","error":error}),
        }
    }
}
fn controller_error_evidence(error: ProjectControllerErrorCode) -> serde_json::Value {
    match error {
        ProjectControllerErrorCode::Command(code) => {
            serde_json::json!({"kind":"command","code":code})
        }
        ProjectControllerErrorCode::Session(code) => {
            serde_json::json!({"kind":"session","code":code})
        }
        ProjectControllerErrorCode::Store(code) => {
            serde_json::json!({"kind":"store","code":code})
        }
        ProjectControllerErrorCode::StaleSource => serde_json::json!({"kind":"stale_source"}),
        ProjectControllerErrorCode::StaleEntry => serde_json::json!({"kind":"stale_entry"}),
        ProjectControllerErrorCode::StaleDestination => {
            serde_json::json!({"kind":"stale_destination"})
        }
        ProjectControllerErrorCode::InvalidDestination => {
            serde_json::json!({"kind":"invalid_destination"})
        }
        ProjectControllerErrorCode::Import => serde_json::json!({"kind":"import"}),
        ProjectControllerErrorCode::Internal => serde_json::json!({"kind":"internal"}),
    }
}
impl ProjectLifecycleCompletion {
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    pub(crate) fn host_result(&self) -> Option<serde_json::Value> {
        let mut value = self.host_outcome.as_ref()?.completion_value(
            self.sequence,
            self.original_intent.as_ref(),
            self.original_request.as_ref(),
            self.project,
            self.generation,
            &self.status,
        );
        value["returned_session_record"] = serde_json::json!(self.returned_session_record);
        value["target_installed"] = serde_json::json!(self.target_installed);
        Some(value)
    }
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    pub(crate) fn core_result(&self) -> Option<serde_json::Value> {
        let receipt = self.core_receipt.as_ref()?;
        let mut value = receipt.value();
        let identity_matches = self
            .original_request
            .as_ref()
            .is_some_and(|request| request.command_id == receipt.command_id);
        if !identity_matches {
            value["status"] = serde_json::json!("unknown");
        }
        value["sequence"] = serde_json::json!(self.sequence);
        // Active context and the target record are intentionally separate.
        value["project"] = serde_json::json!(self.project);
        value["current_project"] = serde_json::json!(self.project);
        value["session_generation"] = serde_json::json!(self.generation);
        value["source_session_generation"] = serde_json::json!(
            self.original_intent
                .as_ref()
                .map(|intent| intent.generation())
        );
        value["command_id"] = serde_json::json!(receipt.command_id);
        value["original_request"] = serde_json::json!(self.original_request);
        value["original_intent"] = serde_json::json!(self.original_intent);
        value["core_outcome"] = receipt.value();
        value["identity_matches"] = serde_json::json!(identity_matches);
        value["retry_safe"] = serde_json::json!(false);
        let activation_error = self.error.map(controller_error_evidence);
        value["activation"] = serde_json::json!({"error":activation_error,"message":self.status,
            "returned_session_record":self.returned_session_record,"target_installed":self.target_installed});
        Some(value)
    }
}
pub(super) fn project_open_event(event: &ProjectTaskEvent) -> &ProjectTaskEvent {
    match event {
        #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
        ProjectTaskEvent::LifecycleCompleted { event, .. } => project_open_event(event),
        ProjectTaskEvent::DocumentProjectMounted { event, .. } => project_open_event(event),
        #[cfg(not(target_arch = "wasm32"))]
        ProjectTaskEvent::NativeOpenFinished { event, .. }
        | ProjectTaskEvent::CleanDocumentOpened { event, .. } => project_open_event(event),
        _ => event,
    }
}

#[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
pub(super) fn returned_session_record(
    session: &ProjectSessionHandle,
    intent: &crate::automation::ProjectIntent,
) -> cell_project::ProjectStoreRecord {
    let manifest = session.manifest();
    let locator = match intent {
        crate::automation::ProjectIntent::Create { locator, .. }
        | crate::automation::ProjectIntent::Open { locator, .. } => Some(locator.clone()),
        crate::automation::ProjectIntent::CreateWithProfile { locator, .. } => locator.clone(),
        crate::automation::ProjectIntent::RecoverCreation { context, .. } => {
            Some(context.target().locator.clone())
        }
    };
    cell_project::ProjectStoreRecord {
        project_id: manifest.project_id,
        name: manifest.name.clone(),
        locator: locator.unwrap_or(ProjectLocator::BrowserProject(manifest.project_id)),
    }
}
impl LifecycleControllerState {
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    pub(super) fn observe_returned_session(
        &mut self,
        session: &ProjectSessionHandle,
        intent: &crate::automation::ProjectIntent,
    ) {
        self.returned_session_record = Some(returned_session_record(session, intent));
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.activation_source = Some(std::sync::Arc::downgrade(session));
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.activation_source = Some(std::rc::Rc::downgrade(session));
        }
    }
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    fn admit(&mut self, sequence: u64) -> bool {
        if self.admitted.len() >= 64 || self.admitted.contains(&sequence) {
            return false;
        }
        self.admitted.insert(sequence);
        true
    }
    pub(super) fn retain(&mut self, completion: ProjectLifecycleCompletion) {
        if let Some(index) = self
            .completed
            .iter()
            .position(|old| old.sequence == completion.sequence)
        {
            let old = &self.completed[index];
            if !same_original_request(
                old.original_request.as_ref(),
                completion.original_request.as_ref(),
            ) || old.original_intent.as_ref().map(|i| i.generation())
                != completion.original_intent.as_ref().map(|i| i.generation())
            {
                return;
            }
            if old.host_outcome.is_some() {
                return;
            }
            let upgrade = match (&old.core_receipt, &completion.core_receipt) {
                (None, Some(_)) => true,
                (Some(old), Some(new)) => {
                    old.command_id == new.command_id
                        && matches!(&old.outcome, LifecycleCoreOutcome::Unknown { .. })
                        && !matches!(&new.outcome, LifecycleCoreOutcome::Unknown { .. })
                }
                (None, None) => old.host_outcome.is_none() && completion.host_outcome.is_some(),
                _ => false,
            };
            if upgrade {
                self.completed[index] = completion;
            }
            return;
        }
        // Every real dispatch reserves one of64 lifetime identities first.
        // No accepted pending/unknown/settled detail is automatically retired.
        if self.completed.len() < 64 {
            self.completed.push_back(completion);
        }
    }
}
fn same_original_request(
    a: Option<&cell_project::ProjectLifecycleRequest>,
    b: Option<&cell_project::ProjectLifecycleRequest>,
) -> bool {
    use cell_project::ProjectLifecycleCommand;
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) if a.command_id == b.command_id => match (&a.command, &b.command) {
            (ProjectLifecycleCommand::Create(a), ProjectLifecycleCommand::Create(b)) => {
                a.name == b.name && a.locator == b.locator
            }
            (
                ProjectLifecycleCommand::CreateWithProfile {
                    request: a,
                    profile: ap,
                },
                ProjectLifecycleCommand::CreateWithProfile {
                    request: b,
                    profile: bp,
                },
            ) => a.name == b.name && a.locator == b.locator && ap == bp,
            _ => false,
        },
        _ => false,
    }
}
#[cfg(any(test, target_arch = "wasm32"))]
pub(super) fn project_list_projection(
    known: Vec<cell_project::ProjectStoreRecord>,
    listed: Result<Vec<cell_project::ProjectStoreRecord>, cell_project::ProjectStoreError>,
    label: String,
) -> (Vec<cell_project::ProjectStoreRecord>, String) {
    match listed {
        Ok(projects) => (projects, label),
        Err(error) => (
            known,
            format!("{label}（项目列表尚未刷新，保留已知列表：{error}）"),
        ),
    }
}
impl ProjectController {
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    pub(crate) fn tracks_automation_lifecycle(&self, sequence: u64) -> bool {
        self.lifecycle.active == Some(sequence)
            || self
                .lifecycle
                .completed
                .iter()
                .any(|c| c.sequence == sequence)
    }
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    pub(crate) fn take_automation_lifecycle_completion(
        &mut self,
        sequence: u64,
    ) -> Option<ProjectLifecycleCompletion> {
        let index = self
            .lifecycle
            .completed
            .iter()
            .position(|c| c.sequence == sequence)?;
        self.lifecycle.completed.remove(index)
    }
    pub(super) fn complete_automation_lifecycle(
        &mut self,
        sequence: u64,
        error: Option<ProjectControllerErrorCode>,
        status: String,
    ) {
        if self.lifecycle.active != Some(sequence) {
            return;
        }
        self.lifecycle.active = None;
        if self.lifecycle.activation_started
            && self.lifecycle.core_receipt.is_none()
            && self.lifecycle.host_outcome.is_none()
            && let Some(error) = error
        {
            let evidence =
                serde_json::json!({"controller":controller_error_evidence(error),"message":status});
            self.lifecycle.host_outcome = Some(if error == ProjectControllerErrorCode::Internal {
                HostLifecycleOutcome::ActivationUnknown { error: evidence }
            } else {
                HostLifecycleOutcome::ActivationFailed { error: evidence }
            });
        }
        self.lifecycle.activation_started = false;
        // Weak identity observes the actual returned binding, not only its ID.
        // No SessionHandle/Weak is retained in the completed receipt cache.
        let target_installed = self.lifecycle.activation_source.take().map(|weak| {
            weak.upgrade().is_some_and(|source| {
                self.session
                    .as_ref()
                    .is_some_and(|current| ProjectSessionHandle::ptr_eq(&source, current))
            })
        });
        let completion = ProjectLifecycleCompletion {
            sequence,
            project: self.current_project_id(),
            generation: self.session_binding_generation,
            error,
            status,
            original_intent: self.lifecycle.original_intent.take(),
            original_request: self.lifecycle.original_request.take(),
            core_receipt: self.lifecycle.core_receipt.take(),
            host_outcome: self.lifecycle.host_outcome.take(),
            returned_session_record: self.lifecycle.returned_session_record.take(),
            target_installed,
        };
        self.lifecycle.retain(completion);
    }
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    pub(crate) fn lifecycle_request_evidence(&self, sequence: u64) -> Option<serde_json::Value> {
        if self.lifecycle.active != Some(sequence) {
            return None;
        }
        Some(serde_json::json!({
            "original_intent":self.lifecycle.original_intent,
            "original_request":self.lifecycle.original_request,
            "command_id":self.lifecycle.original_request.as_ref().map(|request| request.command_id),
        }))
    }
    #[cfg(test)]
    pub(crate) fn automation_lifecycle_counters_for_test(&self) -> (usize, usize) {
        (
            self.lifecycle.request_constructions,
            self.lifecycle.dispatch_calls,
        )
    }
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    pub(crate) fn begin_automation_lifecycle(
        &mut self,
        sequence: u64,
        intent: crate::automation::ProjectIntent,
    ) -> ProjectControllerOutcome {
        if let Some(outcome) = self.guard_document_recovery_transition() {
            return outcome;
        }
        if self.has_pending_operation() || self.lifecycle.active.is_some() {
            return controller_error(
                ProjectControllerErrorCode::Session(ProjectSessionErrorCode::Busy),
                "项目操作正在进行",
            );
        }
        if intent.generation() != self.session_binding_generation {
            return controller_error(ProjectControllerErrorCode::StaleSource, "项目会话已变化");
        }
        let Some(provider) = self.provider.clone() else {
            return controller_error(ProjectControllerErrorCode::Internal, "项目存储服务未就绪");
        };
        self.browser_state_writer.request_flush();
        if !self.browser_state_writer.is_idle() {
            return controller_error(
                ProjectControllerErrorCode::Session(ProjectSessionErrorCode::Busy),
                "浏览器视图状态仍在保存，请稍后切换",
            );
        }
        if !self.lifecycle.admit(sequence) {
            return controller_error(
                ProjectControllerErrorCode::Session(ProjectSessionErrorCode::BudgetExceeded),
                "生命周期原始回执已满或 sequence 已接纳；未构造新请求或调度任务",
            );
        }
        #[cfg(test)]
        if !matches!(&intent, crate::automation::ProjectIntent::Open { .. }) {
            // Count the actual original-request constructor boundary below,
            // whose Core constructor mints one Create CID or binds the original recovery publication CID.
            self.lifecycle.request_constructions += 1;
        }
        // Allocate the actual original Core request exactly once; retain its
        // identity even if the task fails before/after publication is observed.
        let create_request = match &intent {
            crate::automation::ProjectIntent::Create { name, locator, .. } => Some(
                cell_project::ProjectLifecycleRequest::create(ProjectCreateRequest {
                    name: name.clone(),
                    locator: Some(locator.clone()),
                }),
            ),
            crate::automation::ProjectIntent::CreateWithProfile {
                name,
                profile,
                locator,
                ..
            } => Some(cell_project::ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: name.clone(),
                    locator: locator.clone(),
                },
                profile.clone(),
            )),
            crate::automation::ProjectIntent::RecoverCreation { context, .. } => {
                Some(cell_project::ProjectLifecycleRequest::recover_creation(
                    cell_project::ProjectCreationRecoveryRequest {
                        context: context.clone(),
                    },
                ))
            }
            crate::automation::ProjectIntent::Open { .. } => None,
        };
        self.lifecycle.original_intent = Some(intent.clone());
        self.lifecycle.original_request = create_request.clone();
        self.lifecycle.core_receipt = None;
        self.lifecycle.host_outcome = None;
        self.lifecycle.activation_started = false;
        self.lifecycle.activation_source = None;
        self.lifecycle.returned_session_record = None;
        let old_session = self.session.clone();
        #[cfg(target_arch = "wasm32")]
        let known_projects = self.web.projects.clone();
        self.lifecycle.active = Some(sequence);
        let original_intent = intent.clone();
        let original_request = create_request.clone();
        #[cfg(test)]
        {
            self.lifecycle.dispatch_calls += 1;
        }
        self.dispatch_task(
            move || async move {
                let mut core_receipt = None;
                let mut host_outcome = None;
                let result = async {
                    if let Err(failure) =
                        super::lifecycle_guard::guard_author_state(old_session.as_ref().map(
                            |session| session.as_ref() as &dyn cell_project::ProjectSessionPort,
                        ))
                        .await
                    {
                        host_outcome = guard_failure_outcome(&failure);
                        return Err(failure);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    match &intent {
                        crate::automation::ProjectIntent::Create {
                            locator: ProjectLocator::DesktopPath(path),
                            ..
                        } => {
                            let request = create_request.expect("original typed document Create request");
                            let command_id = request.command_id;
                            let selected_at = std::time::Instant::now();
                            let result = cell_project::ProjectLifecycleCommands::trusted_local(provider.as_ref())
                                .create_empty_document_project_for_request(request).await;
                            core_receipt = Some(LifecycleCoreReceipt::from_document_result(
                                command_id, ProjectLocator::DesktopPath(path.clone()), &result,
                            ));
                            let source = result.map_err(ProjectTaskFailure::Store)?;
                            let session = document_project::SelectedDocumentPort::mount(source, None, Some(path.clone()), selected_at)
                                .map_err(ProjectTaskFailure::Session)?;
                            return Ok(saved_open::document_opened_event("创建项目", session, None));
                        }
                        crate::automation::ProjectIntent::Open {
                            locator: ProjectLocator::DesktopPath(path), access, ..
                        } => {
                            let mut open = saved_open::NativeOpen::new(provider.clone(), path, *access, "打开项目");
                            match open.open_author_for_lifecycle().await {
                                Ok(event) => return Ok(event),
                                Err(failure) => {
                                    host_outcome = match &failure {
                                        ProjectTaskFailure::Store(error) => Some(HostLifecycleOutcome::ProviderOpenFailed {
                                            error: store_error_evidence(error),
                                        }),
                                        ProjectTaskFailure::Session(error) => Some(HostLifecycleOutcome::ActivationFailed {
                                            error: serde_json::json!({"kind":"session","code":error.code(),"operation":error.operation(),"message":error.provider_message()}),
                                        }),
                                        ProjectTaskFailure::Internal(_) => None,
                                    };
                                    return Err(failure);
                                }
                            }
                        }
                        _ => {}
                    }
                    let (session, label, created) = match intent {
                        crate::automation::ProjectIntent::Create { .. }
                        | crate::automation::ProjectIntent::CreateWithProfile { .. } => {
                            let request = create_request.expect("original typed Create request");
                            let locator = match &request.command {
                                cell_project::ProjectLifecycleCommand::Create(request)
                                | cell_project::ProjectLifecycleCommand::CreateWithProfile {
                                    request,
                                    ..
                                } => request.locator.clone(),
                                _ => unreachable!("original typed Create request"),
                            };
                            let result = crate::project_lifecycle_service::execute_create(
                                provider.as_ref(),
                                request,
                            )
                            .await;
                            core_receipt =
                                Some(LifecycleCoreReceipt::from_result(&result, locator));
                            let session =
                                result.into_session().map_err(ProjectTaskFailure::Store)?;
                            (session, "创建项目", true)
                        }
                        crate::automation::ProjectIntent::RecoverCreation { context, .. } => {
                            let request =
                                create_request.expect("original typed RecoverCreation request");
                            let locator = context.target().locator.clone();
                            let result =
                                crate::project_lifecycle_service::execute_recover_creation(
                                    provider.as_ref(),
                                    request,
                                )
                                .await;
                            core_receipt =
                                Some(LifecycleCoreReceipt::from_result(&result, Some(locator)));
                            let session =
                                result.into_session().map_err(ProjectTaskFailure::Store)?;
                            (session, "恢复创建项目", false)
                        }
                        crate::automation::ProjectIntent::Open {
                            locator, access, ..
                        } => {
                            let session = match provider.open_project(locator, access).await {
                                Ok(session) => session,
                                Err(error) => {
                                    host_outcome = Some(HostLifecycleOutcome::ProviderOpenFailed {
                                        error: store_error_evidence(&error),
                                    });
                                    return Err(ProjectTaskFailure::Store(error));
                                }
                            };
                            (session, "打开项目", false)
                        }
                    };
                    let project = session.manifest().project_id;
                    let browser_state = if created {
                        None
                    } else {
                        read_browser_state(&provider, project).await
                    };
                    let (scene_tool_state, scene_tool_warning) = if created {
                        (None, None)
                    } else {
                        read_scene_tool_state(&provider, project).await
                    };
                    let label = format!("{label} · {}", session.manifest().name);
                    // Creation/open already succeeded. A later read-only list
                    // failure cannot reject that receipt or encourage replay.
                    // Preserve the known projection instead of wiping it.
                    #[cfg(target_arch = "wasm32")]
                    let (projects, label) = project_list_projection(
                        known_projects,
                        provider.list_projects().await,
                        label,
                    );
                    #[cfg(not(target_arch = "wasm32"))]
                    let projects = Vec::new();
                    Ok::<_, ProjectTaskFailure>(ProjectTaskEvent::ProjectOpened {
                        label,
                        session,
                        projects,
                        browser_state,
                        scene_tool_state,
                        scene_tool_warning,
                    })
                }
                .await;
                ProjectTaskEvent::LifecycleCompleted {
                    sequence,
                    event: Box::new(result.unwrap_or_else(ProjectTaskEvent::Failed)),
                    core_receipt,
                    host_outcome,
                    original_intent,
                    original_request,
                }
            },
            "正在处理项目生命周期请求…".into(),
        )
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "lifecycle_receipt_tests.rs"]
mod receipt_tests;
