//! Retain each original Core until its accepted author prefix is durable.
use super::*;
use cell_project::{ProjectCommandResult, ProjectDocumentSessionState};

struct PendingRecovery {
    // Lives through both the recovery flush and acknowledgement of its receipts.
    completion: Arc<()>,
    source: ProjectSessionHandle,
    through: u64,
    queued: bool,
    observed: VecDeque<Arc<ProjectCommandResult>>,
}

#[derive(Default)]
pub(super) struct DocumentRecovery {
    pub(super) tasks: ProjectTaskHost<Result<u64, ProjectSessionPortError>>,
    pending: VecDeque<PendingRecovery>,
    pub(super) pending_save: Option<(
        ProjectSessionHandle,
        cell_project::ProjectDocumentCommandTicket,
    )>,
    in_flight: Option<(ProjectSessionHandle, u64, usize)>,
}

fn confirmed(state: ProjectDocumentSessionState, through: u64) -> bool {
    state.recovery_synced >= through.max(state.author)
        && !state.save_in_flight
        && !state.publication_uncertain
}

fn recovery_error(
    source: &ProjectSessionHandle,
    error: ProjectSessionPortError,
) -> ProjectControllerOutcome {
    controller_error(
        ProjectControllerErrorCode::Session(error.code()),
        format!(
            "{} 的文档恢复待确认，原请求仍保留：{error}",
            source.manifest().name
        ),
    )
}

/// A worker waits for the preceding publication from its own source only.
/// RecoverySynced alone does not cover the subsequent receipt acknowledgement.
pub(super) struct PriorPublication(std::sync::Weak<()>);

impl PriorPublication {
    pub(super) async fn wait(
        &self,
        context: &OperationContext,
    ) -> Result<(), ProjectSessionPortError> {
        if self.0.strong_count() == 0 {
            return Ok(());
        }
        cell_project::retry_immutable_session_read(
            context,
            "wait for prior publication",
            || async {
                if self.0.upgrade().is_some() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "wait for prior publication",
                        "上一笔文档修改仍待确认，请稍后重试",
                    ));
                }
                Ok(())
            },
        )
        .await
    }
}

impl DocumentRecovery {
    pub(super) fn prior_publication(&self, source: &ProjectSessionHandle) -> PriorPublication {
        PriorPublication(
            self.pending
                .iter()
                .find(|entry| ProjectSessionHandle::ptr_eq(&entry.source, source))
                .map(|entry| Arc::downgrade(&entry.completion))
                .unwrap_or_default(),
        )
    }

    pub(super) fn publishing_for(&self, source: &ProjectSessionHandle) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|(active, ..)| ProjectSessionHandle::ptr_eq(active, source))
            || self
                .pending
                .iter()
                .any(|entry| entry.queued && ProjectSessionHandle::ptr_eq(&entry.source, source))
    }

    pub(super) fn needs_poll(&self) -> bool {
        self.in_flight.is_some() || self.pending.iter().any(|entry| entry.queued)
    }

    fn retain(&mut self, source: ProjectSessionHandle, through: u64) {
        if let Some(entry) = self
            .pending
            .iter_mut()
            .find(|entry| ProjectSessionHandle::ptr_eq(&entry.source, &source))
        {
            if through > entry.through {
                entry.through = through;
                entry.queued = true;
            }
        } else {
            self.pending.push_back(PendingRecovery {
                completion: Arc::new(()),
                source,
                through,
                queued: true,
                observed: VecDeque::new(),
            });
        }
    }

    fn observed(&mut self, source: ProjectSessionHandle, result: ProjectCommandResult) {
        self.retain(source.clone(), result.revision.value());
        let entry = self
            .pending
            .iter_mut()
            .find(|entry| ProjectSessionHandle::ptr_eq(&entry.source, &source))
            .expect("retained document source");
        if !entry
            .observed
            .iter()
            .any(|queued| queued.command_id == result.command_id)
        {
            entry.observed.push_back(Arc::new(result));
            entry.queued = true;
        }
    }

    fn start_next(&mut self) -> Option<ProjectControllerOutcome> {
        if self.in_flight.is_some() {
            return None;
        }
        let index = self.pending.iter().position(|entry| entry.queued)?;
        let mut entry = self.pending.remove(index).expect("queued recovery entry");
        entry.queued = false;
        let through = entry.through;
        let source = entry.source.clone();
        let observed = entry.observed.clone();
        let count = observed.len();
        self.pending.push_back(entry);
        let worker_source = source.clone();
        match self.tasks.dispatch(move || async move {
            let document = worker_source
                .document_session()
                .expect("document recovery source");
            let synced = document.flush_document_recovery().await?;
            for receipt in observed {
                document
                    .acknowledge_observed_command_result((*receipt).clone())
                    .await?;
            }
            Ok(synced)
        }) {
            Ok(ProjectTaskDispatch::Pending) => {
                self.in_flight = Some((source, through, count));
                None
            }
            result => Some(controller_error(
                ProjectControllerErrorCode::Internal,
                format!(
                    "{} 的文档恢复未启动，原请求仍保留{}",
                    source.manifest().name,
                    result
                        .err()
                        .map_or_else(String::new, |error| format!("：{error}"))
                ),
            )),
        }
    }

    fn poll(&mut self, current: Option<&ProjectSessionHandle>) -> Option<ProjectControllerOutcome> {
        let completed = self.tasks.poll().and_then(|result| {
            let (source, attempted_through, completed_receipts) = self
                .in_flight
                .take()
                .expect("original recovery task source");
            let index = self
                .pending
                .iter()
                .position(|entry| ProjectSessionHandle::ptr_eq(&entry.source, &source))
                .expect("original recovery entry remains until confirmed");
            let entry = &mut self.pending[index];
            let synced = match result {
                Ok(Ok(synced)) => synced,
                Ok(Err(error)) => return Some(recovery_error(&source, error)),
                Err(error) => {
                    return Some(controller_error(
                        ProjectControllerErrorCode::Internal,
                        format!(
                            "{} 的文档恢复任务未返回结果，原请求仍保留：{error}",
                            source.manifest().name
                        ),
                    ));
                }
            };
            let state = match source
                .document_session()
                .expect("document recovery source")
                .state()
            {
                Ok(state) => state,
                Err(error) => return Some(recovery_error(&source, error)),
            };
            entry.observed.drain(..completed_receipts);
            if !entry.observed.is_empty() {
                entry.queued = true;
                return None;
            }
            if confirmed(state, entry.through) {
                self.pending.remove(index);
                #[cfg(not(target_arch = "wasm32"))]
                if std::env::var_os("CELL_SAVED_PREVIEW_TRACE").is_some() {
                    eprintln!("DOCUMENT_RECOVERY_SYNCED sequence={synced}");
                }
                return current
                    .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, &source))
                    .then(|| outcome(format!("文档恢复已同步 · {}", state.recovery_synced)));
            }
            if state.author > attempted_through && state.author > synced {
                // A newer accepted edit was not covered by this flush.
                entry.through = entry.through.max(state.author);
                entry.queued = true;
                return None;
            }
            Some(recovery_error(
                &source,
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RecoveryRequired,
                    "observe original document recovery",
                    "原恢复水位尚未得到可靠确认",
                ),
            ))
        });
        let dispatch = self.start_next();
        completed.or(dispatch)
    }

    fn retry_unconfirmed(&mut self) {
        self.pending.retain_mut(|entry| {
            if self
                .in_flight
                .as_ref()
                .is_some_and(|(source, _, _)| ProjectSessionHandle::ptr_eq(source, &entry.source))
            {
                return true;
            }
            let document = entry
                .source
                .document_session()
                .expect("document recovery source");
            if entry.observed.is_empty()
                && document
                    .state()
                    .is_ok_and(|state| confirmed(state, entry.through))
            {
                return false;
            }
            entry.queued = true;
            true
        });
    }
}

impl ProjectController {
    pub(crate) fn confirm_consumed_document_result(
        &mut self,
        source: ProjectSessionHandle,
        result: ProjectCommandResult,
    ) {
        if source.document_session().is_some()
            && matches!(
                result.status,
                ProjectCommandStatus::AcceptedInSession | ProjectCommandStatus::Applied
            )
        {
            self.document_recovery.observed(source, result);
            if let Some(error) = self.document_recovery.start_next() {
                self.browser_state.browser_state_warnings.push_back(error);
            }
        }
    }

    pub(super) fn request_document_recovery(&mut self, source: ProjectSessionHandle, through: u64) {
        if source.document_session().is_none() {
            return;
        }
        self.document_recovery.retain(source, through);
        if let Some(error) = self.document_recovery.start_next() {
            self.browser_state.browser_state_warnings.push_back(error);
        }
    }

    pub(super) fn poll_document_recovery(&mut self) -> Option<ProjectControllerOutcome> {
        self.document_recovery.poll(self.session.as_ref())
    }

    pub(crate) fn guard_document_recovery_transition(
        &mut self,
    ) -> Option<ProjectControllerOutcome> {
        if let Some(mut outcome) = self.retry_document_save() {
            outcome
                .error_code
                .get_or_insert(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy,
                ));
            return Some(outcome);
        }
        if let Some(source) = self.session.as_ref()
            && let Some(document) = source.document_session()
        {
            match document.state() {
                Ok(state) if confirmed(state, state.author) => {}
                Ok(state) => self.document_recovery.retain(source.clone(), state.author),
                Err(_) => self.document_recovery.retain(source.clone(), 0),
            }
        }
        self.document_recovery.retry_unconfirmed();
        if let Some(error) = self.document_recovery.start_next() {
            return Some(error);
        }
        let pending = self.document_recovery.pending.front()?;
        Some(controller_error(
            ProjectControllerErrorCode::Session(ProjectSessionErrorCode::Busy),
            format!(
                "正在核实 {} 的文档恢复，请完成后再切换或退出",
                pending.source.manifest().name
            ),
        ))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::document_project::{SelectedDocumentPort, ui_layout};
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        ProjectCommandResult, ProjectDocumentInitialState, ProjectLifecycleCommands,
        ProjectStoreProvider,
    };
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    use db::{AssetImport, AssetPath};
    use std::path::PathBuf;
    use ui_editor::{
        UiNodeId, UiProjectAdapter,
        layout_document::{LayoutDocument, UiLayoutNode},
        widget_ref,
    };

    struct EditedProject {
        source: ProjectSessionHandle,
        result: ProjectCommandResult,
        ticket: cell_project::ProjectDocumentCommandTicket,
        path: PathBuf,
        asset: AssetId,
        label: UiNodeId,
    }

    fn edited_project(
        provider: &DesktopProjectStoreProvider,
        path: PathBuf,
        name: &str,
    ) -> EditedProject {
        pollster::block_on(async {
            let asset = SystemIdGenerator.generate();
            let layout = LayoutDocument::new("Main", UiLayoutNode::new("Label"));
            let label = layout.root;
            let bytes = UiProjectAdapter::new().encode_layout(&layout).unwrap();
            let source = ProjectLifecycleCommands::trusted_local(provider)
                .create_document_project(
                    ProjectCreateRequest {
                        name: name.into(),
                        locator: Some(ProjectLocator::DesktopPath(path.clone())),
                    },
                    ProjectDocumentInitialState {
                        main: Some(asset),
                        assets: vec![AssetImport {
                            id: asset,
                            kind: AssetKind::Custom("ui".into()),
                            path: AssetPath::new("Main.eui").unwrap(),
                            display_name: "Main".into(),
                            tags: Default::default(),
                            message: "Initial saved UI".into(),
                            bytes,
                        }],
                    },
                )
                .await
                .unwrap();
            let author = source.open_document(asset).await.unwrap();
            let command = ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target: widget_ref(asset, label),
                    operation: "ui.property_set".parse().unwrap(),
                    arguments: BTreeMap::from([
                        (
                            "ui.property_name".parse().unwrap(),
                            SemanticValue::Text("text".into()),
                        ),
                        (
                            "ui.property_value".parse().unwrap(),
                            SemanticValue::Text(name.into()),
                        ),
                    ]),
                    expected_revision: Some(author.baseline.document_revision()),
                    dry_run: false,
                },
            };
            let command_id = SystemIdGenerator.generate();
            let ticket = source
                .document_command_result_ticket(author.baseline, command_id, &command)
                .unwrap();
            let plan = source
                .prepare_document_command(author.baseline, command_id, command)
                .await
                .unwrap();
            let result = source
                .apply_prepared_document_command(plan)
                .await
                .unwrap()
                .result;
            assert_eq!(result.status, ProjectCommandStatus::AcceptedInSession);
            assert_eq!(source.state().unwrap().recovery_synced, 0);
            let current = source.current_open_document(asset).unwrap();
            let source = Arc::new(
                SelectedDocumentPort::new(
                    source,
                    &current,
                    path.clone(),
                    std::time::Instant::now(),
                )
                .unwrap(),
            );
            EditedProject {
                source,
                result,
                ticket,
                path,
                asset,
                label,
            }
        })
    }

    #[test]
    fn confirmed_workbench_receipt_retires_only_after_durable_delivery() {
        let temp = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(UiProjectAdapter::new())])
            .unwrap();
        let edit = edited_project(&provider, temp.path().join("Receipt.cell"), "Observed");
        let mut controller = ProjectController::new();
        let document = edit.source.document_session().unwrap();
        controller.confirm_consumed_document_result(edit.source.clone(), edit.result);
        let outcomes = drain(&mut controller);
        assert!(outcomes.iter().all(|status| status.error_code.is_none()));
        assert_eq!(document.state().unwrap().recovery_synced, 1);
        assert!(matches!(
            pollster::block_on(document.query_command_result(edit.ticket)).unwrap(),
            cell_project::ProjectDocumentCommandOutcome::Expired
        ));
    }

    fn drain(controller: &mut ProjectController) -> Vec<ProjectControllerOutcome> {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut outcomes = Vec::new();
        while controller.document_recovery.needs_poll() {
            assert!(
                std::time::Instant::now() < deadline,
                "document recovery did not drain"
            );
            outcomes.extend(controller.poll_document_recovery());
            std::thread::sleep(Duration::from_millis(2));
        }
        outcomes
    }

    #[test]
    fn failed_project_save_recovers_its_original_receipt_on_save_or_close() {
        for closing in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let provider =
                DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
            provider
                .register_domain_adapters(vec![Arc::new(UiProjectAdapter::new())])
                .unwrap();
            let edit = edited_project(&provider, temp.path().join("Retry.cell"), "Recovered");
            let document = edit.source.document_session().unwrap();
            pollster::block_on(document.flush_document_recovery()).unwrap();
            let mut controller = ProjectController::new();
            controller.session = Some(edit.source.clone());
            // Fail the original frozen save after preparation, independently
            // of the test process's directory permission privileges.
            let plan = pollster::block_on(edit.source.prepare_command(
                ProjectCommand::SaveAll,
                "保存项目".into(),
                edit.result.revision,
            ))
            .unwrap();
            let ticket = plan.document_project_result_ticket().unwrap();
            let segments = edit.path.join(".cell/document-storage/segments");
            let held = segments.with_file_name("held-segments");
            std::fs::rename(&segments, &held).unwrap();
            std::fs::write(&segments, b"directory unavailable").unwrap();
            let result = pollster::block_on(document.apply_prepared_project_command(plan));
            let failed =
                controller.finish_document_save(edit.source.clone(), ticket.clone(), result);
            assert_eq!(
                failed.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RecoveryRequired
                ))
            );
            assert_eq!(document.state().unwrap().saved_through, 0);
            assert!(document.state().unwrap().save_in_flight);
            std::fs::remove_file(&segments).unwrap();
            std::fs::rename(&held, &segments).unwrap();

            let pending = if closing {
                controller.guard_document_recovery_transition().unwrap()
            } else {
                controller.save_project()
            };
            let recovered = controller.complete_pending_for_test(pending);
            assert!(recovered.project_save_completed, "{}", recovered.status);
            assert_eq!(recovered.error_code, None, "{}", recovered.status);
            assert!(
                drain(&mut controller)
                    .iter()
                    .all(|reply| reply.error_code.is_none())
            );
            assert!(controller.guard_document_recovery_transition().is_none());
            let state = document.state().unwrap();
            assert_eq!((state.author, state.saved_through), (2, 2));
            assert_eq!(
                pollster::block_on(document.query_command_result(ticket)).unwrap(),
                cell_project::ProjectDocumentCommandOutcome::Expired
            );
            assert_eq!(
                pollster::block_on(document.query_command_result(edit.ticket)).unwrap(),
                cell_project::ProjectDocumentCommandOutcome::Synced {
                    result: edit.result
                }
            );
        }
    }

    #[test]
    fn document_recovery_retains_two_retired_writers_across_one_io_failure() {
        let temp = std::env::var_os("CELL_DOCUMENT_RECOVERY_TEST_ROOT")
            .map_or_else(tempfile::tempdir, tempfile::tempdir_in)
            .unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(UiProjectAdapter::new())])
            .unwrap();
        let first = edited_project(&provider, temp.path().join("First.cell"), "First edit");
        let second = edited_project(&provider, temp.path().join("Second.cell"), "Second edit");
        let segments = first.path.join(".cell/document-storage/segments");
        let held_segments = segments.with_file_name("held-segments");
        std::fs::rename(&segments, &held_segments).unwrap();
        // Force a real filesystem error while the original Core installs its frozen segment.
        std::fs::write(&segments, b"directory temporarily unavailable").unwrap();

        let mut controller = ProjectController::new();
        let first_handle = Arc::downgrade(&first.source);
        let second_handle = Arc::downgrade(&second.source);
        controller.request_document_recovery(first.source, first.result.revision.value());
        // The first worker can complete quickly, but its task remains in flight until polled.
        assert!(controller.document_recovery.tasks.is_pending());
        let second_project = second.source.manifest().project_id;
        controller.consume_automation_result_from_source(
            second_project,
            2,
            second.source,
            second.result,
        );
        assert!(
            second_handle.upgrade().is_some(),
            "late accepted source was not retained"
        );
        assert_eq!(controller.document_recovery.pending.len(), 2);
        let blocked = controller.open_project_path_with_access(
            &second.path,
            "switch",
            ProjectAccessMode::Writable,
        );
        assert_eq!(
            blocked.error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::Busy
            ))
        );

        let outcomes = drain(&mut controller);
        assert_eq!(
            outcomes
                .iter()
                .filter(|outcome| outcome.error_code.is_some())
                .count(),
            1
        );
        assert!(
            second_handle.upgrade().is_none(),
            "independent source should have synchronized"
        );
        {
            let source = first_handle
                .upgrade()
                .expect("failed retired writer lost its authority");
            let state = source.document_session().unwrap().state().unwrap();
            assert_eq!(state.author, first.result.revision.value());
            assert_eq!(state.recovery_synced, 0);
            assert!(state.publication_uncertain);
        }
        assert!(controller.poll_document_recovery().is_none());
        assert!(
            !controller.document_recovery.needs_poll(),
            "failed plan retried without an explicit action"
        );

        std::fs::remove_file(&segments).unwrap();
        std::fs::rename(&held_segments, &segments).unwrap();
        // Explicit exit/switch preflight resumes the retained original plan after repair.
        assert!(controller.guard_document_recovery_transition().is_some());
        assert!(drain(&mut controller).is_empty());
        assert!(controller.guard_document_recovery_transition().is_none());
        assert!(first_handle.upgrade().is_none());
        for (path, asset, label, expected) in [
            (first.path, first.asset, first.label, "First edit"),
            (second.path, second.asset, second.label, "Second edit"),
        ] {
            let source = pollster::block_on(provider.open_document_project(
                ProjectLocator::DesktopPath(path),
                ProjectAccessMode::ReadOnly,
            ))
            .unwrap();
            let author = pollster::block_on(source.open_document(asset)).unwrap();
            assert_eq!(ui_layout(&author).unwrap().nodes[&label].text, expected);
            let saved = pollster::block_on(source.open_saved_document(asset)).unwrap();
            assert_ne!(ui_layout(&saved).unwrap().nodes[&label].text, expected);
            let state = source.state().unwrap();
            assert_eq!(
                (state.author, state.recovery_synced, state.saved_through),
                (1, 1, 0)
            );
        }
    }
}
