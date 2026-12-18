//! 任务失败收敛、异步队列轮询（`poll_async`）、Web 注册表与本地项目导入流程。

use super::*;

impl ProjectController {
    pub(super) fn apply_task_failure(
        &mut self,
        failure: ProjectTaskFailure,
    ) -> ProjectControllerOutcome {
        let (message, error_code) = match failure {
            ProjectTaskFailure::Session(error) => (
                error.to_string(),
                ProjectControllerErrorCode::Session(error.code()),
            ),
            ProjectTaskFailure::Store(error) => (
                error.to_string(),
                ProjectControllerErrorCode::Store(error.code()),
            ),
            ProjectTaskFailure::Internal(message) => {
                (message, ProjectControllerErrorCode::Internal)
            }
        };
        if let Some(sequence) = self.lifecycle.active {
            self.complete_automation_lifecycle(sequence, Some(error_code), message.clone());
        }
        let conflict = matches!(
            error_code,
            ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RevisionConflict
                    | ProjectSessionErrorCode::ExternalConflict
            )
        );
        let faulted = matches!(
            error_code,
            ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::FaultedSession | ProjectSessionErrorCode::RecoveryRequired
            )
        );
        let model_changed = self.session.is_none() || conflict || faulted;
        if model_changed {
            self.model.state = if conflict {
                ProjectExplorerState::Conflict
            } else {
                ProjectExplorerState::Error
            };
            self.model.message.clone_from(&message);
        }
        ProjectControllerOutcome {
            status: message,
            model_changed,
            error_code: Some(error_code),
            discard_submitted_edit: true,
            ..ProjectControllerOutcome::default()
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn record_session_accepted(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        result: &cell_project::ProjectSessionEditResult,
    ) {
        if self
            .session
            .as_ref()
            .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, &session))
        {
            self.observe_accepted_publication(result);
            self.advance_session_projection_cursors(result);
        }
        self.session_recovery.accepted(project, session, result);
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn record_session_published(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        through: cell_project::ProjectEditCursor,
    ) {
        self.session_recovery.published(project, &session, through);
    }

    pub fn poll_async(&mut self) -> Option<ProjectControllerOutcome> {
        self.poll_async_impl(true)
    }

    pub(super) fn poll_async_impl(
        &mut self,
        allow_publication: bool,
    ) -> Option<ProjectControllerOutcome> {
        if let Some(outcome) = self.poll_document_recovery() {
            return Some(outcome);
        }
        if let Some(outcome) = self.poll_pending_document_history() {
            return Some(outcome);
        }
        self.refresh_asset_creation_capabilities();
        if let Some(outcome) = self.poll_asset_creation_capabilities() {
            return Some(outcome);
        }
        if let Some(outcome) = self.poll_blueprint_operation_capabilities() {
            return Some(outcome);
        }
        if let Some(outcome) = self.service_package_import_cleanup() {
            return Some(outcome);
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Some(outcome) = self.service_import_unknown_observation() {
            return Some(outcome);
        }
        if let Some(outcome) = self.poll_recent_projects() {
            return Some(outcome);
        }
        self.collect_browser_state_completions();
        // Personal-state readiness is observed through its status and Host wake,
        // never through the project/author command completion channel.
        self.poll_breakpoint_configuration();
        #[cfg(feature = "memory-authoring-test")]
        if let Some(outcome) = self.poll_scene_snapshot_validation() {
            return Some(outcome);
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Some(outcome) = self.poll_authoring_activation_retry() {
            return Some(outcome);
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        let _ = allow_publication;
        #[cfg(feature = "memory-authoring-test")]
        if allow_publication
            && !self.has_pending_operation()
            && !self.session_save_pending()
            && let Some(project) = self.current_project_id()
            && let Some((session, cursor)) = self
                .session_recovery
                .take_save_due(project, self.author_interaction_active)
        {
            let revision = self
                .document_revision
                .unwrap_or(cell_project::ProjectRevision::INITIAL);
            let source = session.clone();
            let command_id = cell_id::SystemIdGenerator.generate();
            let observation = crate::authoring_diagnostics::bind_capture();
            return Some(self.dispatch_session_save(
                move || async move {
                    let _autosave_observation = observation.map(|capture| {
                        capture
                            .span(
                                cell_project::diagnostics::ProjectPerformanceStage::UiAutosave,
                                Some(command_id),
                            )
                            .with_recovery_cursor(cursor)
                    });
                    let result = source
                        .save_all_session_edits_with_history(
                            command_id,
                            "自动保存项目".into(),
                            revision,
                            cursor,
                            cell_project::ProjectSessionSaveHistory::Preserve,
                        )
                        .await;
                    ProjectTaskEvent::SessionAutosaved {
                        project,
                        session: source,
                        cursor,
                        result,
                    }
                },
                "正在后台保存项目…".into(),
            ));
        }
        #[cfg(feature = "pathtrace")]
        if let Some(outcome) = self.service_trace_recipe_preview() {
            return Some(outcome);
        }
        #[cfg(feature = "pathtrace")]
        if let Some(outcome) = self.service_model_trace_preview() {
            return Some(outcome);
        }
        #[cfg(feature = "memory-authoring-test")]
        let recovery_project = self.current_project_id();
        #[cfg(feature = "memory-authoring-test")]
        let recovery_publication_pending =
            self.session_save_pending() || self.external_command_pending;
        #[cfg(feature = "memory-authoring-test")]
        if let Some(error) = self
            .session_recovery
            .tick_with_publication(recovery_project, recovery_publication_pending)
        {
            self.browser_state_warnings.push_back(controller_error(
                ProjectControllerErrorCode::Internal,
                format!("恢复日志同步失败：{error}"),
            ));
        }
        self.resource_cache.wake_cancelled_waiters();
        // Cancellation only retires disposable work. Keep its already qualified
        // source evidence without querying or copying the Explorer projection.
        let drained_source = self.session.clone();
        let drained_binding = self.session_binding_generation;
        let drained_project = self.current_project_id();
        let drained_revision = self.document_revision;
        let drained_model = (self.model.generation, self.model.state);
        let drained_images = self.images.qualified_scope();
        let drained_thumbnails = self.asset_thumbnails.qualified_scope();
        let cancelled_reads_drained = self.schedule_read_priority();
        self.collect_browser_state_completions();
        #[cfg(feature = "memory-authoring-test")]
        if let Some(event) = self.session_saves.poll() {
            return Some(match event {
                Ok(event) => self.apply_task_event(event),
                Err(error) => {
                    self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string()))
                }
            });
        }
        if let Some(event) = self.tasks.poll() {
            let mut result = match event {
                Ok(event) => {
                    #[cfg(feature = "memory-authoring-test")]
                    {
                        self.apply_authoring_task_event(event)
                    }
                    #[cfg(not(feature = "memory-authoring-test"))]
                    {
                        self.apply_task_event(event)
                    }
                }
                Err(error) => {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        self.saved_preview = None;
                    }
                    self.ui_task_failed();
                    self.blueprint_task_failed();
                    self.scene.pending_read = None;
                    self.scene.pending_payload = false;
                    if self.scene.pending.take().is_some() {
                        self.refresh();
                        self.invalidate_scene_snapshot();
                    }
                    self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string()))
                }
            };
            if let Some(queued) = self.start_queued_scene_edit(&result) {
                result = queued;
            } else if let Some(queued) = self.start_queued_blueprint_edit() {
                result = queued;
            }
            #[cfg(feature = "memory-authoring-test")]
            let original_blueprint_receipt = result
                .blueprint_submission
                .as_deref()
                .filter(|_| result.error_code.is_none())
                .and_then(|submission| self.blueprint_receipt_for_submission(submission));
            // 目录回执已移除当前页时，先交付删除结果，让标签同步统一关闭旧页并选择相邻页。
            // 否则会在关闭前重读刚删掉的资源，把已接受的命令覆写成 NotFound。
            if self.author_read_requested()
                && !(result.model_changed
                    && self.active_document().is_some_and(|(asset, _)| {
                        !self.document_metadata.iter().any(|(id, _, _)| *id == asset)
                    }))
                && let Some(refresh) = self.start_scene_refresh()
            {
                if refresh.error_code.is_some() {
                    result.status = format!("{} · {}", result.status, refresh.status);
                    result.error_code = refresh.error_code;
                    result.discard_submitted_edit = true;
                } else {
                    #[cfg(feature = "memory-authoring-test")]
                    if original_blueprint_receipt.is_some()
                        && original_blueprint_receipt == refresh.blueprint_receipt_progress
                    {
                        // Keep the original command ACK/trace and unrelated effects. Only
                        // its fully validated result delivery may supersede its wait status.
                        result.status = refresh.status;
                        result.model_changed |= refresh.model_changed;
                        result.blueprint_receipt_progress = refresh.blueprint_receipt_progress;
                    }
                }
            }
            return Some(result);
        }
        if let Some(result) = self.start_queued_effect_author() {
            return Some(result);
        }
        if self.effect_author_queued() {
            return self.browser_state_warnings.pop_front();
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_error.is_some() {
            // Receipts above still drain. A capability latch is not another
            // reader and cannot bypass its retry deadline/budget through refresh.
            return self.browser_state_warnings.pop_front();
        }
        if let Some(result) = self.start_queued_scene_edit(&ProjectControllerOutcome::default()) {
            return Some(result);
        }
        if let Some(result) = self.start_queued_blueprint_edit() {
            return Some(result);
        }
        if self.start_effect_author_read_if_requested() {
            return None;
        }
        if let Some(result) = self.start_queued_render_recipe_author() {
            return Some(result);
        }
        if self.start_render_recipe_author_read_if_requested() {
            return Some(outcome("正在读取渲染配方…"));
        }
        if let Some(result) = self.start_queued_material_author() {
            return Some(result);
        }
        if self.start_material_author_read_if_requested() {
            return Some(outcome("正在读取材质作者参数…"));
        }
        if let Some(result) = self.start_scene_refresh() {
            return Some(result);
        }
        if !self.has_pending_operation() {
            if let Some(outcome) = self.poll_document_directory() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_model_preview() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_recipe_preview() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_material_draft_preview() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_author_material_preview() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_material_preview() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_images() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_asset_thumbnails() {
                return Some(outcome);
            }
        }
        self.browser_state_warnings.pop_front().or_else(|| {
            cancelled_reads_drained.drained.then(|| {
                let mut result = outcome("取消的后台读取已退出");
                if drained_source.as_ref().is_some_and(|source| {
                    self.application_source_is_current(source, drained_binding)
                }) && drained_project == self.current_project_id()
                    && drained_revision == self.document_revision
                    && drained_model == (self.model.generation, self.model.state)
                    && drained_images == self.images.qualified_scope()
                    && drained_thumbnails == self.asset_thumbnails.qualified_scope()
                {
                    result.preview_pixels = cancelled_reads_drained.pixels;
                }
                result
            })
        })
    }

    pub(super) fn collect_browser_state_completions(&mut self) {
        // A worker may finish between the last poll and the idle check. Check
        // first so its receipt either gets drained here or keeps polling armed.
        if self.browser_state_writer.is_idle() {
            self.browser_state_poll_pending = false;
        }
        while let Some(completion) = self.browser_state_writer.poll_completed() {
            if self.consume_breakpoint_write_completion(&completion) {
                continue;
            }
            if completion.key.state_key == WORKBENCH_LAYOUT_KEY
                && self.pending_layout_write == Some(completion.generation)
            {
                self.pending_layout_write = None;
                self.layout_write_completion =
                    Some((completion.generation, completion.result.is_ok()));
            }
            if let Err(error) = completion.result {
                let warning = if completion.key.state_key == SCENE_TOOL_STATE_KEY {
                    scene_tool_write_warning(error)
                } else if completion.key.state_key == WORKBENCH_LAYOUT_KEY {
                    controller_error(
                        ProjectControllerErrorCode::Store(error.code()),
                        format!("项目布局保存失败：{error}"),
                    )
                } else {
                    browser_state_write_warning(Some(completion.generation), error)
                };
                self.browser_state_warnings.push_back(warning);
            }
        }
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn complete_pending_for_test(
        &mut self,
        initial: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        if !self.has_pending_operation() && !self.has_pending_publication() {
            return initial;
        }
        // Full host regressions render multiple workbenches while worker IO is queued.
        // Keep a bounded wait without treating CPU contention as a failed transaction.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            if let Some(outcome) = self.poll_async() {
                return outcome;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "project task did not complete"
            );
            std::thread::yield_now();
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn start_web_registry(&mut self) {
        let _ = self.tasks.dispatch(move || async move {
            let event = match WebProjectStoreProvider::open().await {
                Ok(provider) => {
                    let provider = web_provider_handle(provider);
                    if let Err(error) =
                        crate::session_api::configure_product_provider(provider.as_ref())
                    {
                        return ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error));
                    }
                    match provider.list_document_projects().await {
                        Ok(projects) => ProjectTaskEvent::ProviderReady { provider, projects },
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    }
                }
                Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
            };
            event
        });
    }

    #[cfg(target_arch = "wasm32")]
    pub fn import_local_project(
        &mut self,
        request: cell_project::ProjectImportRequest,
    ) -> ProjectControllerOutcome {
        self.begin_web_document_selection(
            WebDocumentSelection::Import(request),
            "正在校验并导入项目到浏览器…".into(),
            None,
        )
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn begin_web_document_selection(
        &mut self,
        selection: WebDocumentSelection,
        pending: String,
        interactive: Option<(ProjectSelection, bool)>,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return outcome("项目操作正在进行，请稍候");
        }
        if let Some(outcome) = self
            .project_open_recovery_gate(interactive.as_ref().map(|(target, wait)| (target, *wait)))
        {
            return outcome;
        }
        let Some(provider) = self.provider.clone() else {
            return outcome("Web 项目服务仍在初始化");
        };
        let old_session = self.session.clone();
        let known = self.web.projects.clone();
        let flush = self.browser_state_writer.flush(Duration::from_secs(2));
        self.dispatch_task(
            move || async move {
                let selection_feedback = interactive.map(|(selection, _)| selection);
                let interactive = selection_feedback.is_some();
                if let Some(event) =
                    preflight_project_open(old_session.as_ref(), selection_feedback).await
                {
                    return event;
                }
                let result = async {
                    if !flush.await {
                        return Err(ProjectTaskFailure::Internal(
                            "浏览器状态仍在保存，暂未切换项目，请稍后重试".into(),
                        ));
                    }
                    let commands =
                        cell_project::ProjectLifecycleCommands::trusted_local(provider.as_ref());
                    let (source, label, restore_preferences) = match selection {
                        WebDocumentSelection::Create(request) => (
                            commands.create_empty_document_project(request).await,
                            "创建项目",
                            false,
                        ),
                        WebDocumentSelection::Import(request) => (
                            commands
                                .import_document_project_for_request(
                                    cell_project::ProjectLifecycleRequest::import(request),
                                )
                                .await,
                            "导入项目",
                            false,
                        ),
                        WebDocumentSelection::Open(project) => (
                            provider
                                .open_document_project(
                                    ProjectLocator::BrowserProject(project),
                                    ProjectAccessMode::Writable,
                                )
                                .await,
                            "打开项目",
                            true,
                        ),
                    };
                    finish_web_document_open(
                        &provider,
                        source.map_err(ProjectTaskFailure::Store)?,
                        known,
                        label,
                        restore_preferences,
                    )
                    .await
                }
                .await;
                project_open_finished(result.unwrap_or_else(ProjectTaskEvent::Failed), interactive)
            },
            pending,
        )
    }
}

pub(super) async fn preflight_project_open(
    source: Option<&ProjectSessionHandle>,
    selection: Option<ProjectSelection>,
) -> Option<ProjectTaskEvent> {
    let interactive = selection.is_some();
    let source = source.map(|session| session.as_ref() as &dyn ProjectSessionPort);
    match lifecycle_guard::has_unsaved_author_state(source).await {
        Ok(false) => None,
        Ok(true) => Some(match selection {
            Some(selection) => ProjectTaskEvent::ProjectOpenNeedsSave(selection),
            None => ProjectTaskEvent::Failed(lifecycle_guard::unsaved_author_state_error()),
        }),
        Err(error) => Some(project_open_finished(
            ProjectTaskEvent::Failed(error),
            interactive,
        )),
    }
}

pub(super) fn project_open_finished(
    event: ProjectTaskEvent,
    interactive: bool,
) -> ProjectTaskEvent {
    if interactive {
        ProjectTaskEvent::InteractiveProjectOpenFinished(Box::new(event))
    } else {
        event
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) async fn finish_web_document_open(
    provider: &ProjectStoreProviderHandle,
    source: cell_project::ProjectDocumentProjectHandle,
    mut known: Vec<ProjectStoreRecord>,
    label: &str,
    restore_preferences: bool,
) -> Result<ProjectTaskEvent, ProjectTaskFailure> {
    let project = source.manifest().project_id;
    let name = source.manifest().name.clone();
    let author = document_project::open_author_main(source.as_ref())
        .await
        .map_err(ProjectTaskFailure::Session)?;
    let main = author.as_ref().map(|snapshot| snapshot.asset.id);
    let preloaded_ui = match author.as_ref() {
        Some(snapshot)
            if snapshot.asset.kind == AssetKind::Custom("ui".into()) && !snapshot.dirty =>
        {
            Some((
                snapshot.baseline,
                Box::new(
                    document_project::ui_layout(snapshot).map_err(ProjectTaskFailure::Session)?,
                ),
            ))
        }
        _ => None,
    };
    let port = document_project::SelectedDocumentPort::mount(
        source,
        author.as_ref(),
        None,
        Instant::now(),
    )
    .map_err(ProjectTaskFailure::Session)?;
    let (browser_state, scene_tool_state, scene_tool_warning) = if restore_preferences {
        let browser_state = read_browser_state(provider, project).await;
        let (scene_tool_state, scene_tool_warning) = read_scene_tool_state(provider, project).await;
        (browser_state, scene_tool_state, scene_tool_warning)
    } else {
        (None, None, None)
    };
    let label = format!("{label} · {name}");
    let had_known = !known.is_empty();
    known.retain(|record| record.project_id != project);
    known.push(ProjectStoreRecord {
        project_id: project,
        name,
        locator: ProjectLocator::BrowserProject(project),
    });
    let (projects, label) = if had_known {
        (known, label)
    } else {
        lifecycle::project_list_projection(known, provider.list_document_projects().await, label)
    };
    Ok(document_project::into_open_event_with_ui(
        port,
        main,
        preloaded_ui,
        |session| ProjectTaskEvent::ProjectOpened {
            label,
            session,
            projects,
            browser_state,
            scene_tool_state,
            scene_tool_warning,
        },
    ))
}

#[cfg(target_arch = "wasm32")]
impl WebProjectRuntime {
    pub(super) fn new() -> Self {
        Self {
            projects: Vec::new(),
        }
    }
}
