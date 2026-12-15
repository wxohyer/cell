//! 后台异步任务派发（Native/WASM）与 `ProjectTaskEvent` 统一状态回填。

use super::*;

impl ProjectController {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn dispatch_task<Factory, F>(
        &mut self,
        factory: Factory,
        pending_status: String,
    ) -> ProjectControllerOutcome
    where
        Factory: FnOnce() -> F + Send + 'static,
        F: std::future::Future<Output = ProjectTaskEvent> + 'static,
    {
        if !self.tasks.is_pending() {
            // Web temporarily lends its resource cell to reads and writes. Preserve the
            // last known access only for presentation while our own task owns that cell.
            self.scene.presentation_write_access = self.has_project_write_access();
        }
        self.cancel_background_reads();
        match self.tasks.dispatch(factory) {
            Ok(ProjectTaskDispatch::Pending) => outcome(pending_status),
            Ok(ProjectTaskDispatch::Busy) => outcome("项目操作正在进行，请稍候"),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn dispatch_task<Factory, F>(
        &mut self,
        factory: Factory,
        pending_status: String,
    ) -> ProjectControllerOutcome
    where
        Factory: FnOnce() -> F + 'static,
        F: std::future::Future<Output = ProjectTaskEvent> + 'static,
    {
        if !self.tasks.is_pending() {
            // Web temporarily lends its resource cell to reads and writes. Preserve the
            // last known access only for presentation while our own task owns that cell.
            self.scene.presentation_write_access = self.has_project_write_access();
        }
        self.cancel_background_reads();
        match self.tasks.dispatch(factory) {
            Ok(ProjectTaskDispatch::Pending) => outcome(pending_status),
            Ok(ProjectTaskDispatch::Busy) => outcome("项目操作正在进行，请稍候"),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        }
    }

    // Only a verified, installed edit of a standalone graph can leave all
    // catalog metadata and preview resources unchanged. A clean transition
    // needs a full refresh to resolve the aggregate project/folder state.
    fn update_blueprint_explorer_after_edit(
        &mut self,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        use eui_components::{ProjectExplorerItemKind, ProjectExplorerItemState};
        let Some((asset, EditorKind::Blueprint)) = self.active_document() else {
            return false;
        };
        if self.model.state != ProjectExplorerState::Ready
            || self.model.generation != result.diff.from_revision.value()
            || !self.blueprint_snapshot().is_some_and(|snapshot| {
                snapshot.asset == asset
                    && snapshot.dirty
                    && snapshot.project_revision == result.revision
            })
        {
            return false;
        }
        // SelectedDocumentPort projects the project dirty flag on the root
        // and every folder. Assets each have their own document dirty flag.
        let key = asset.to_string();
        for item in &mut self.model.items {
            if item.key == key
                || matches!(
                    item.kind,
                    ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                )
            {
                item.state = ProjectExplorerItemState::Dirty;
            }
        }
        self.model.generation = result.revision.value();
        true
    }

    pub(super) fn apply_task_event(&mut self, event: ProjectTaskEvent) -> ProjectControllerOutcome {
        match event {
            ProjectTaskEvent::ProjectOpenNeedsSave(selection) => ProjectControllerOutcome {
                project_open: Some(ProjectOpenFeedback::NeedsSave(selection)),
                ..outcome("当前项目有未保存的修改")
            },
            ProjectTaskEvent::InteractiveProjectOpenFinished(event) => {
                #[cfg(feature = "memory-authoring-test")]
                let mut completed = self.apply_authoring_task_event(*event);
                #[cfg(not(feature = "memory-authoring-test"))]
                let mut completed = self.apply_task_event(*event);
                completed.project_open = Some(ProjectOpenFeedback::Finished);
                completed
            }
            ProjectTaskEvent::DocumentProjectSaved {
                source,
                ticket,
                result,
            } => self.finish_document_save(source, ticket, result),
            ProjectTaskEvent::ProjectSaveCompleted(event) => {
                if let ProjectTaskEvent::CommandCompleted { result, .. } = event.as_ref() {
                    self.retain_document_blueprint_after_save(result);
                }
                let missing_publication = matches!(
                    event.as_ref(),
                    ProjectTaskEvent::CommandCompleted { result, .. }
                        if result.status != ProjectCommandStatus::Applied
                            && !(result.status == ProjectCommandStatus::Validated
                                && result.diagnostics.is_empty())
                );
                let mut completed = self.apply_task_event(*event);
                if missing_publication && completed.error_code.is_none() {
                    completed.error_code = Some(ProjectControllerErrorCode::Internal);
                    completed.status = "未收到项目发布成功的回执".into();
                }
                completed.project_save_completed = true;
                completed
            }
            ProjectTaskEvent::Observed { trace, busy, event } => {
                drop(busy);
                let _consume = trace
                    .span(cell_project::diagnostics::ProjectPerformanceStage::UiReceiptConsume);
                let mut outcome = self.apply_task_event(*event);
                outcome.authoring_trace = Some(trace);
                outcome
            }
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::FileManagerRevealed {
                host_generation,
                result,
            } => {
                if self.session_binding_generation != host_generation {
                    return outcome("资源定位请求已结束，项目已切换");
                }
                match result {
                    Ok(status) => outcome(status),
                    Err(message) => controller_error(ProjectControllerErrorCode::Internal, message),
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SceneSessionStructureNoop { key, label } => {
                if self.scene_request_is_current(key) {
                    outcome(format!("{label} · 无变化"))
                } else {
                    outcome("Scene 结构操作目标已切换；无作品修改")
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SessionHistoryCompleted {
                project,
                session,
                label,
                result,
                blueprint,
                scene_selection,
                effects,
            } => self.apply_session_history(
                (project, session),
                label,
                result,
                blueprint,
                scene_selection,
                effects,
            ),
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SessionAutosaved {
                project,
                session,
                cursor,
                result,
            } => match result {
                Ok(saved) if saved.command.status == ProjectCommandStatus::Applied => self
                    .apply_session_publication(project, session, "自动保存项目".into(), Ok(saved)),
                Ok(saved) => {
                    self.session_recovery.save_failed(project, cursor);
                    outcome(format!("自动保存未完成：{:?}", saved.command.status))
                }
                Err(error) => {
                    self.session_recovery.save_failed(project, cursor);
                    scene_port_outcome(error)
                }
            },
            ProjectTaskEvent::HdrImportCompleted(reply) => self.finish_hdr_import(*reply),
            ProjectTaskEvent::HdrImportVerified(reply) => self.finish_hdr_verification(*reply),
            ProjectTaskEvent::RecipeOutcomeVerified {
                owner,
                result,
                history_reset,
            } => self.finish_recipe_outcome(owner, result, history_reset),
            ProjectTaskEvent::RecipeAuthorRead { key, result } => {
                self.finish_render_recipe_author_read(key, result)
            }
            ProjectTaskEvent::RecipeAuthorApplied {
                version,
                lease,
                session,
                result,
            } => self.finish_render_recipe_author_apply(version, lease, session, result),
            ProjectTaskEvent::EffectOutcomeVerified { owner, result } => {
                self.finish_effect_outcome(owner, result)
            }
            ProjectTaskEvent::EffectAuthorRead { key, result } => {
                self.finish_effect_author_read(key, result)
            }
            ProjectTaskEvent::EffectAuthorApplied {
                version,
                lease,
                session,
                result,
            } => self.finish_effect_author_apply(version, lease, session, result),
            ProjectTaskEvent::MaterialOutcomeVerified {
                owner,
                result,
                history_reset,
            } => self.finish_material_outcome(owner, result, history_reset),
            ProjectTaskEvent::MaterialAuthorRead { key, result } => {
                self.finish_material_author_read(key, result)
            }
            ProjectTaskEvent::MaterialAuthorApplied {
                request,
                session,
                result,
            } => self.finish_material_author_apply(*request, session, result),
            #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
            ProjectTaskEvent::LifecycleCompleted {
                sequence,
                event,
                core_receipt,
                host_outcome,
                original_intent,
                original_request,
            } => {
                if self.lifecycle.active != Some(sequence) {
                    // Retain late facts without installing an old Session or
                    // disturbing the currently active lifecycle flight.
                    let returned = match lifecycle::project_open_event(&event) {
                        ProjectTaskEvent::ProjectOpened { session, .. } => Some((
                            lifecycle::returned_session_record(session, &original_intent),
                            self.session.as_ref().is_some_and(|current| {
                                ProjectSessionHandle::ptr_eq(current, session)
                            }),
                        )),
                        _ => None,
                    };
                    let host_outcome = host_outcome.or_else(|| {
                        (core_receipt.is_none() && returned.is_some()).then(||
                            crate::automation::lifecycle_protocol::HostLifecycleOutcome::ActivationFailed {
                                error:serde_json::json!({"kind":"stale_source","message":"late original session result not installed by this retired sequence"})
                            })
                    });
                    let completion = lifecycle::ProjectLifecycleCompletion {
                        sequence,
                        project: self.current_project_id(),
                        generation: self.session_binding_generation,
                        error: Some(ProjectControllerErrorCode::StaleSource),
                        status: "原生命周期结果已退役，未替换当前会话".into(),
                        original_intent: Some(original_intent),
                        original_request,
                        core_receipt,
                        host_outcome,
                        returned_session_record: returned
                            .as_ref()
                            .map(|(record, _)| record.clone()),
                        target_installed: returned.map(|(_, installed)| installed),
                    };
                    self.lifecycle.retain(completion);
                    return controller_error(
                        ProjectControllerErrorCode::Internal,
                        "项目生命周期回执已退役，未替换当前会话",
                    );
                }
                self.lifecycle.core_receipt = core_receipt;
                self.lifecycle.host_outcome = host_outcome;
                let opened = lifecycle::project_open_event(&event);
                self.lifecycle.activation_started =
                    matches!(opened, ProjectTaskEvent::ProjectOpened { .. });
                if let ProjectTaskEvent::ProjectOpened { session, .. } = opened {
                    self.lifecycle
                        .observe_returned_session(session, &original_intent);
                }
                #[cfg(feature = "memory-authoring-test")]
                let result = self.apply_authoring_task_event(*event);
                #[cfg(not(feature = "memory-authoring-test"))]
                let result = self.apply_task_event(*event);
                #[cfg(feature = "memory-authoring-test")]
                if result.error_code
                    == Some(ProjectControllerErrorCode::Session(
                        ProjectSessionErrorCode::Busy,
                    ))
                    && self.defer_automation_lifecycle_activation(sequence)
                {
                    // The session is installed, but the original activation still
                    // owns its completion. Do not turn a read-only Busy into a
                    // terminal Open receipt or dispatch another Open.
                    return outcome("项目会话已打开，正在等待作者状态就绪…");
                }
                if self.lifecycle.active == Some(sequence) {
                    self.complete_automation_lifecycle(
                        sequence,
                        result.error_code,
                        result.status.clone(),
                    );
                }
                result
            }
            ProjectTaskEvent::SavedRunExported {
                project,
                session,
                generation,
                result,
            } => self.accept_runtime_export(project, session, generation, result),
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::RuntimeExportStaged {
                publication,
                result,
            } => self.accept_runtime_export_stage(publication, result),
            ProjectTaskEvent::PackageExported {
                project,
                session,
                generation,
                result,
            } => self.accept_package_export(project, session, generation, result),
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::PackageExportStaged { candidate, result } => {
                self.accept_package_export_stage(candidate, result)
            }
            ProjectTaskEvent::ImportUnknownRequired { unknown, error } => {
                self.retain_import_unknown(unknown, error)
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::ImportUnknownObserved {
                session,
                command,
                result,
            } => self.accept_import_unknown_observation(session, command, result),
            ProjectTaskEvent::PackageImportCleanupRequired {
                session,
                cleanup,
                context,
                error,
            } => self.retain_package_import_cleanup(session, cleanup, context, error),
            ProjectTaskEvent::PackageImportCleanupCompleted {
                session,
                cleanup,
                result,
            } => self.accept_package_import_cleanup(session, cleanup, result),
            ProjectTaskEvent::PackageImportCompleted {
                project,
                session,
                generation,
                label,
                result,
            } => {
                if self.current_project_id() != Some(project)
                    || self.session_binding_generation != generation
                    || self
                        .session
                        .as_ref()
                        .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &session))
                {
                    return outcome(format!(
                        "原项目 {project} 的{label}已结束，当前视图保持不变"
                    ));
                }
                match result {
                    Ok(result) => self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                        result,
                        label,
                        effects: CommandCompletionEffects::default(),
                    }),
                    Err(error) => self.apply_task_failure(ProjectTaskFailure::Session(error)),
                }
            }
            ProjectTaskEvent::Blueprint(event) => self.apply_blueprint_event(event),
            ProjectTaskEvent::Ui(event) => self.apply_ui_event(event),
            #[cfg(all(feature = "scene-demo", not(target_arch = "wasm32")))]
            ProjectTaskEvent::SceneDemoReady { demo, projects } => {
                let scene = demo.scene;
                let mut result = self.apply_task_event(ProjectTaskEvent::ProjectOpened {
                    session: demo.session,
                    projects,
                    label: "已保存独立三维验收工程".into(),
                    browser_state: None,
                    scene_tool_state: None,
                    scene_tool_warning: None,
                });
                if result.error_code.is_none() {
                    let opened = self.handle(
                        PROJECT_BROWSER_SOURCE_ID,
                        ProjectExplorerAction::OpenPinned {
                            key: scene.to_string(),
                        },
                    );
                    result.status = opened.status;
                    result.error_code = opened.error_code;
                }
                result
            }
            ProjectTaskEvent::ProviderReady { provider, projects } => {
                self.provider = Some(provider);
                self.refresh_recent_projects(None);
                #[cfg(target_arch = "wasm32")]
                {
                    self.web.projects = projects;
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = projects;
                ProjectControllerOutcome {
                    status: "项目服务已就绪".into(),
                    project_list_changed: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::SavedPreviewAvailable { mut preview, open } => {
                let selected_at = preview.selected_at;
                saved_open::trace_stage(preview.selected_at, "controller_received");
                let presented = if preview.proof.valid() {
                    let (signal, presented) = std::sync::mpsc::sync_channel(1);
                    preview.presented_signal = Some(signal);
                    self.saved_preview = Some(*preview);
                    Some((std::time::Instant::now(), presented))
                } else {
                    None
                };
                let status = if self.saved_preview.is_some() {
                    "已保存版本 · 正在恢复编辑状态"
                } else {
                    "正在打开项目…"
                };
                let result = self.dispatch_task(
                    move || async move {
                        let recovered = open.restore(selected_at).await;
                        // Start recovery immediately. Let fast sessions present one frame before
                        // handing off. A hidden window or failed renderer must still finish open.
                        if matches!(
                            &recovered,
                            ProjectTaskEvent::NativeOpenFinished { main: Some(_), .. }
                        ) && let Some((started, presented)) = presented
                        {
                            let _ = presented.recv_timeout(
                                Duration::from_secs(2).saturating_sub(started.elapsed()),
                            );
                        }
                        recovered
                    },
                    status.into(),
                );
                if result.error_code.is_some() {
                    self.saved_preview = None;
                }
                result
            }
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::NativeOpenFinished { event, main } => {
                self.saved_preview = None;
                #[cfg(feature = "memory-authoring-test")]
                let result = self.apply_native_open_activation(*event, main);
                #[cfg(not(feature = "memory-authoring-test"))]
                let result = self.apply_task_event(*event);
                self.open_recovered_main(result, main)
            }
            ProjectTaskEvent::DocumentProjectMounted {
                event,
                directory,
                main,
                preloaded_ui,
            } => {
                let expected = match lifecycle::project_open_event(&event) {
                    ProjectTaskEvent::ProjectOpened { session, .. } => Some(session.clone()),
                    _ => None,
                };
                let result = self.apply_task_event(*event);
                if expected
                    .as_ref()
                    .zip(self.session.as_ref())
                    .is_some_and(|(expected, actual)| {
                        ProjectSessionHandle::ptr_eq(expected, actual)
                    })
                {
                    self.mount_document_directory(directory);
                    if let Some((baseline, layout)) = preloaded_ui
                        && let Err(error) = self.install_open_document_ui(baseline, *layout)
                    {
                        return scene_port_outcome(error);
                    }
                    return self.open_recovered_main(result, main);
                }
                result
            }
            ProjectTaskEvent::DocumentAssetOpened {
                source,
                access,
                pinned,
                result,
            } => {
                if self
                    .session
                    .as_ref()
                    .is_none_or(|current| !ProjectSessionHandle::ptr_eq(current, &source))
                {
                    return outcome("旧项目文档读取已完成");
                }
                match result {
                    Ok(()) => self.open_asset(&access, pinned),
                    Err(error) => scene_port_outcome(error),
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::CleanDocumentOpened {
                event,
                baseline,
                layout,
                presentation,
            } => {
                self.saved_preview = None;
                let result = self.apply_task_event(*event);
                if result.error_code.is_some() {
                    return result;
                }
                let asset = baseline.asset();
                if let Err(error) = self.install_open_document_ui(baseline, *layout) {
                    return scene_port_outcome(error);
                }
                let result = self.open_recovered_main(result, Some(asset));
                if result.error_code.is_none() {
                    self.document_open_frame = Some(presentation);
                }
                result
            }
            ProjectTaskEvent::ProjectOpened {
                session,
                projects,
                label,
                browser_state,
                scene_tool_state,
                scene_tool_warning,
            } => {
                if let Some(outcome) = self.guard_document_recovery_transition() {
                    return outcome;
                }
                let already_open = self.session.as_ref().is_some_and(|current| {
                    current.manifest().project_id == session.manifest().project_id
                });
                if self.session.is_some() {
                    self.browser_state_writer.request_flush();
                }
                if let Err(message) = register_session_adapters(session.as_ref()) {
                    return self.apply_task_failure(ProjectTaskFailure::Internal(message));
                }
                self.refresh_recent_projects(Some(session.clone()));
                self.reset_scene_state();
                if let Some(previous) = self.session.replace(session) {
                    #[cfg(feature = "memory-authoring-test")]
                    if !self
                        .session
                        .as_ref()
                        .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, &previous))
                    {
                        self.session_recovery.retire(&previous);
                        self.retire_authoring_activation_binding(
                            &previous,
                            self.session_binding_generation,
                        );
                    }
                    #[cfg(not(feature = "memory-authoring-test"))]
                    let _ = previous;
                }
                #[cfg(feature = "memory-authoring-test")]
                self.session_recovery
                    .activate(self.session.as_ref().expect("installed session"));
                self.session_binding_generation = self.session_binding_generation.wrapping_add(1);
                self.blueprint_capabilities.retire();
                self.asset_creation.retire();
                self.bind_breakpoint_session();
                #[cfg(feature = "memory-authoring-test")]
                if let Err(error) = self.activate_production_authoring() {
                    return scene_port_outcome(error);
                }
                #[cfg(target_arch = "wasm32")]
                {
                    self.web.projects = projects;
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let _ = projects;
                }
                self.restored_browser_state = browser_state;
                self.restored_scene_tool_state = scene_tool_state;
                if let Some(warning) = scene_tool_warning {
                    self.browser_state_warnings.push_back(controller_error(
                        ProjectControllerErrorCode::Internal,
                        warning,
                    ));
                }
                self.browser_projection = BrowserProjection::Full;
                self.clear_clipboard();
                self.refresh();
                ProjectControllerOutcome {
                    status: if already_open {
                        format!("{label}（已打开）")
                    } else {
                        label
                    },
                    model_changed: true,
                    project_list_changed: cfg!(target_arch = "wasm32"),
                    restore_browser_state: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            ProjectTaskEvent::CommandCompleted {
                result,
                label,
                effects,
            } => {
                if !effects.external_result_owner
                    && let Some(source) = self.session.clone()
                    && source.document_session().is_some()
                {
                    self.confirm_consumed_document_result(source, result.clone());
                }
                if result.diff.changes.iter().any(|change| {
                    matches!(
                        change,
                        cell_project::ProjectChange::EntryCreated { .. }
                            | cell_project::ProjectChange::EntryRemoved { .. }
                            | cell_project::ProjectChange::EntryRenamed { .. }
                            | cell_project::ProjectChange::EntryMoved { .. }
                            | cell_project::ProjectChange::AssetRevisionChanged { .. }
                            | cell_project::ProjectChange::ResourceSavedSelectionChanged { .. }
                    )
                }) {
                    self.document_directory.invalidate();
                }
                self.scene_import_cancel = None;
                if result.status == ProjectCommandStatus::Validated && result.diagnostics.is_empty()
                {
                    return ProjectControllerOutcome {
                        finish_rename: effects.finish_rename,
                        ..outcome(format!("{label} · 无变化"))
                    };
                }
                if result.status == ProjectCommandStatus::AcceptedInSession {
                    // The direct import API carries the original Diff, but its Revision
                    // is only Published. Never fabricate a cursor edge or install this
                    // possibly late receipt's history over a newer in-memory author root.
                    let session = self.session.clone();
                    let cursor = session
                        .as_ref()
                        .and_then(|source| source.author_cursor().ok().flatten());
                    if let Some(source) = session.as_ref() {
                        self.request_document_recovery(source.clone(), result.revision.value());
                    }
                    let mut explorer_updated = false;
                    if !result.diff.changes.is_empty() {
                        let preserve_document_ui = session
                            .as_ref()
                            .is_some_and(|source| source.document_session().is_some())
                            && (effects.preserve_ui_snapshot
                                || self.try_apply_document_ui_result(&result));
                        let installed_graph = self.try_apply_document_blueprint_result(&result);
                        // An isolated edit on a standalone graph has a verified
                        // revision edge. Keep inactive Scene payloads until tab
                        // activation rechecks their complete dependency closure.
                        let keep_inactive_scenes = installed_graph
                            && matches!(self.active_document(), Some((_, EditorKind::Blueprint)))
                            && result.diff.isolated_author_edit().is_some();
                        if keep_inactive_scenes {
                            self.invalidate_ui_snapshot();
                        } else if preserve_document_ui {
                            self.invalidate_scene_snapshot_only();
                        } else {
                            self.invalidate_scene_snapshot();
                        }
                        if installed_graph {
                            self.record_verified_author_edit(&result);
                            explorer_updated = self.update_blueprint_explorer_after_edit(&result);
                        } else {
                            #[cfg(feature = "memory-authoring-test")]
                            self.retire_blueprint_view(Some(&result.diff));
                            #[cfg(not(feature = "memory-authoring-test"))]
                            self.retire_blueprint_projection();
                        }
                        self.invalidate_material_author_projection();
                        self.invalidate_render_recipe_author_projection();
                        self.invalidate_effect_author_projection();
                        self.invalidate_saved_material_preview_key();
                        #[cfg(feature = "memory-authoring-test")]
                        {
                            // Old view leases and Draft baselines cannot be rebound
                            // without the original from/to edge. Reacquire memory views.
                            if !keep_inactive_scenes {
                                self.scene.cached_snapshots.clear();
                                self.scene.cached_load_plans.clear();
                            }
                            self.scene.session_author_cursors.clear();
                            self.scene.session_cursor = cursor;
                        }
                    }
                    #[cfg(feature = "memory-authoring-test")]
                    if let Some(source) = session.as_ref()
                        && source.document_session().is_none()
                    {
                        // Retain the actual authority for recovery; a current cursor
                        // alone proves neither RecoverySynced nor Saved.
                        self.session_recovery.activate(source);
                    }
                    if !explorer_updated {
                        self.refresh();
                    }
                    if let Some(generation) = effects.clear_clipboard_generation {
                        self.clear_clipboard_if_generation(generation);
                    }
                    return ProjectControllerOutcome {
                        status: cursor.map_or_else(
                            || format!("{label} · 已被会话接受"),
                            |cursor| format!("{label} · 已被会话接受，当前会话编辑 {}", cursor.seq),
                        ),
                        model_changed: true,
                        finish_rename: effects.finish_rename,
                        ..Default::default()
                    };
                }
                let retained_scene_stale = self
                    .scene
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.project_revision != result.revision);
                if result.status == ProjectCommandStatus::Applied
                    && !effects.preserve_ui_snapshot
                    && result.diff.author_edits_without_catalog_changes().is_some()
                {
                    // Catalog proof is deferred until an inactive document returns.
                    // An active editor still refreshes conservatively, but never
                    // invalidates another domain's inactive retained view.
                    if self.active_scene_asset().is_some() {
                        self.invalidate_scene_snapshot_only();
                    }
                    if self.active_ui_asset().is_some() {
                        self.invalidate_ui_snapshot();
                    }
                } else if (result.status == ProjectCommandStatus::Applied
                    && !effects.preserve_ui_snapshot)
                    || result.status == ProjectCommandStatus::Conflict
                    || (result.status != ProjectCommandStatus::Applied && retained_scene_stale)
                {
                    self.invalidate_scene_snapshot();
                }
                if result.status == ProjectCommandStatus::Applied {
                    // Undo/Redo and Save can change the author source independently of
                    // the preview's saved material. Retire its disposable projection.
                    self.invalidate_material_author_projection();
                    self.invalidate_render_recipe_author_projection();
                    self.invalidate_effect_author_projection();
                    // The definite receipt supplies the cache epoch even when a
                    // concurrent disposable reader makes metadata refresh Busy.
                    self.document_revision = Some(result.revision);
                    self.record_verified_author_edit(&result);
                    if let Some(generation) = effects.clear_clipboard_generation {
                        self.clear_clipboard_if_generation(generation);
                    }
                    self.refresh();
                    ProjectControllerOutcome {
                        status: format!("{label} · Revision {}", result.revision.value()),
                        model_changed: true,
                        finish_rename: effects.finish_rename,
                        ..ProjectControllerOutcome::default()
                    }
                } else {
                    let diagnostic = result.diagnostics.first();
                    let message = diagnostic
                        .map_or_else(|| format!("{label}失败"), |value| value.message.clone());
                    let conflict = result.status == ProjectCommandStatus::Conflict;
                    if conflict {
                        self.model.state = ProjectExplorerState::Conflict;
                        self.model.message = message.clone();
                    }
                    ProjectControllerOutcome {
                        status: message,
                        model_changed: conflict,
                        discard_submitted_edit: true,
                        error_code: diagnostic
                            .map(|value| ProjectControllerErrorCode::Command(value.code)),
                        ..ProjectControllerOutcome::default()
                    }
                }
            }
            ProjectTaskEvent::ExternalReloaded { changed_paths } => {
                self.refresh();
                self.invalidate_scene_snapshot();
                ProjectControllerOutcome {
                    status: format!("已重新加载 {changed_paths} 个外部变化"),
                    model_changed: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::ProjectSessionSaved {
                project,
                session,
                label,
                result,
            } => self.apply_project_session_save(project, session, label, result),
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SceneSessionImportCompleted {
                project,
                session,
                result,
            } => {
                self.scene_import_cancel = None;
                let current = self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                let outcome = match result {
                    Ok((prefab, accepted)) => {
                        if current {
                            self.scene.browser_selection = Some(prefab);
                            self.scene.selected_prefab = Some(prefab);
                        }
                        self.apply_session_history(
                            (project, session),
                            "导入 glTF".into(),
                            Ok(accepted),
                            None,
                            None,
                            CommandCompletionEffects::default(),
                        )
                    }
                    Err(error) => {
                        controller_error(ProjectControllerErrorCode::Import, error.to_string())
                    }
                };
                completed_scene_import(outcome)
            }
            ProjectTaskEvent::SceneImportCompleted {
                project,
                session,
                generation,
                result,
            } => {
                if self.current_project_id() != Some(project)
                    || self.session_binding_generation != generation
                    || self
                        .session
                        .as_ref()
                        .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &session))
                {
                    if session.document_session().is_some()
                        && let Ok(imported) = result
                    {
                        self.confirm_consumed_document_result(session, imported.applied);
                    }
                    return completed_scene_import(outcome("原项目导入已结束，当前项目保持不变"));
                }
                self.scene_import_cancel = None;
                completed_scene_import(match result {
                    Ok(imported) => {
                        // A later author Undo may already have removed this Prefab.
                        let selected =
                            if session.document_session().is_some() {
                                imported.applied.diff.changes.iter().any(|change| matches!(change,
                                cell_project::ProjectChange::EntryCreated { entry }
                                if entry.key == (ProjectEntryRef::Asset { id: imported.prefab })
                            ))
                            } else {
                                session.current_catalog().ok().is_some_and(|catalog| {
                                    catalog
                                        .assets
                                        .get(&imported.prefab)
                                        .is_some_and(|asset| asset.kind == db::AssetKind::Prefab)
                                })
                            };
                        if selected {
                            self.scene.browser_selection = Some(imported.prefab);
                            self.scene.selected_prefab = Some(imported.prefab);
                        }
                        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result: imported.applied,
                            label: "导入 glTF".into(),
                            effects: CommandCompletionEffects::default(),
                        })
                    }
                    Err(scene_editor::GltfImportError::NotApplied(result)) => self
                        .apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result: *result,
                            label: "导入 glTF".into(),
                            effects: CommandCompletionEffects::default(),
                        }),
                    Err(error) => {
                        self.invalidate_scene_snapshot();
                        if matches!(
                            &error,
                            scene_editor::GltfImportError::Import(
                                cell_3d_tools::ImportError::Cancelled
                            )
                        ) || matches!(&error, scene_editor::GltfImportError::Session(e) if e.code() == ProjectSessionErrorCode::Cancelled)
                        {
                            return completed_scene_import(outcome(
                                "模型导入已取消，项目保持此前状态",
                            ));
                        }
                        let code = match &error {
                            scene_editor::GltfImportError::Session(error) => {
                                ProjectControllerErrorCode::Session(error.code())
                            }
                            scene_editor::GltfImportError::InvalidInput(_) => {
                                ProjectControllerErrorCode::Session(
                                    ProjectSessionErrorCode::InvalidRequest,
                                )
                            }
                            scene_editor::GltfImportError::Cleanup { .. } => {
                                ProjectControllerErrorCode::Internal
                            }
                            _ => ProjectControllerErrorCode::Import,
                        };
                        controller_error(code, error.to_string())
                    }
                })
            }
            ProjectTaskEvent::SceneLoadAdvanced {
                key,
                frozen_input,
                result,
            } => self.apply_scene_load_batch(key, frozen_input, *result),
            ProjectTaskEvent::SceneSnapshotLoaded { key, result } => {
                let cancelled = if self
                    .scene
                    .pending_read
                    .as_ref()
                    .is_some_and(|(pending, _)| *pending == key)
                {
                    self.scene.pending_read.take().unwrap().1.finish()
                } else {
                    false
                };
                if self.scene.pending == Some(key) {
                    self.scene.pending = None;
                    self.scene.pending_payload = false;
                }
                if !self.scene_request_is_current(key) {
                    return outcome(self.scene_status());
                }
                if cancelled
                    || result
                        .as_ref()
                        .err()
                        .is_some_and(|e| e.code() == ProjectSessionErrorCode::Cancelled)
                {
                    self.scene.refresh_requested = true;
                    return outcome("场景只读任务已取消，等待重新调度");
                }
                match result {
                    Ok(snapshot) => {
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(scene_editor::SceneSourceProvenance::Author {
                            author_cursor: Some(cursor),
                            ..
                        }) = snapshot.author_provenance()
                        {
                            match self.session.as_ref().unwrap().author_cursor() {
                                Ok(Some(current)) if current == *cursor => {}
                                Ok(_) => {
                                    self.invalidate_scene_snapshot_only();
                                    return outcome("场景作者读取游标已变化，正在重新读取…");
                                }
                                Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                                    return self
                                        .defer_scene_snapshot_validation(key, snapshot, error);
                                }
                                Err(error) => {
                                    self.scene.error = Some(error.to_string());
                                    return scene_port_outcome(error);
                                }
                            }
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if self.scene.session_edits
                            && !matches!(
                                snapshot.author_provenance(),
                                Some(scene_editor::SceneSourceProvenance::Author {
                                    author_cursor: Some(_),
                                    ..
                                })
                            )
                            && self.scene.session_author_cursors.contains_key(&key.scene)
                            && self
                                .scene
                                .cached_snapshots
                                .get(&key.scene)
                                .is_some_and(|retained| {
                                    retained.project_revision == snapshot.project_revision
                                })
                        {
                            return outcome("已忽略旧 Head 的 Scene 读取回执；会话作者视图仍保留");
                        }
                        if snapshot.project != key.project || snapshot.scene_asset != key.scene {
                            self.scene.error = Some("场景快照身份与请求不一致".into());
                            return scene_controller_error(
                                ProjectSessionErrorCode::InvalidTarget,
                                "场景快照身份与请求不一致",
                            );
                        }
                        let current =
                            match self.session.as_ref().unwrap().current_explorer_snapshot() {
                                Ok(current) => current,
                                #[cfg(feature = "memory-authoring-test")]
                                Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                                    return self
                                        .defer_scene_snapshot_validation(key, snapshot, error);
                                }
                                Err(error) => {
                                    self.scene.error = Some(error.to_string());
                                    return scene_port_outcome(error);
                                }
                            };
                        if current.project_id != key.project
                            || current.generation != snapshot.project_revision.value()
                        {
                            self.invalidate_scene_snapshot();
                            return outcome("场景读取期间项目版本已变化，正在重新读取…");
                        }
                        self.scene
                            .selection
                            .retain_existing(|entity| snapshot.scene.entities.contains_key(&entity));
                        self.scene
                            .cached_snapshots
                            .insert(snapshot.scene_asset, snapshot.clone());
                        #[cfg(feature = "memory-authoring-test")]
                        {
                            self.scene.snapshot_validation_retries = 0;
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if self.scene.session_edits
                            && let Some(scene_editor::SceneSourceProvenance::Author {
                                author_cursor: Some(cursor),
                                ..
                            }) = snapshot.author_provenance()
                        {
                            self.scene
                                .session_author_cursors
                                .insert(snapshot.scene_asset, *cursor);
                            self.scene.session_cursor = Some(*cursor);
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if !matches!(
                            snapshot.author_provenance(),
                            Some(scene_editor::SceneSourceProvenance::Author {
                                author_cursor: Some(_),
                                ..
                            })
                        ) {
                            self.scene
                                .session_author_cursors
                                .remove(&snapshot.scene_asset);
                        }
                        self.scene.snapshot = Some(snapshot);
                        self.scene.error = None;
                        outcome(self.scene_status())
                    }
                    Err(error) => {
                        // The worker retries only the blocked read stage. Exhaustion is
                        // terminal: reopening the descriptor must not reset a payload loop.
                        self.scene.refresh_requested = false;
                        self.scene.error = Some(error.to_string());
                        scene_port_outcome(error)
                    }
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SceneSessionEditCompleted {
                key,
                session,
                label,
                result,
                delivery,
            } => {
                if self.scene.pending == Some(key) {
                    self.scene.pending = None;
                }
                let current = self.scene_request_is_current(key);
                let accepted = match result {
                    Ok(Some(result))
                        if result.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                    {
                        result
                    }
                    Ok(Some(result)) => {
                        if current {
                            if result.status == cell_project::ProjectSessionEditStatus::Conflict
                                && self.resync_scene_session_scalar(key).is_ok()
                            {
                                return scene_controller_error(
                                    ProjectSessionErrorCode::RevisionConflict,
                                    "Scene 会话基线已变化，已重新同步作者视图；旧操作未提交",
                                );
                            }
                            self.scene.error =
                                Some(format!("Scene 会话编辑被拒绝：{:?}", result.status,));
                        }
                        return scene_controller_error(
                            ProjectSessionErrorCode::RevisionConflict,
                            format!("{label} 未被项目会话接受：{:?}", result.status),
                        );
                    }
                    Ok(None) => {
                        self.scene.error = None;
                        return outcome(format!("{label}：没有需要提交的修改"));
                    }
                    Err(error) => {
                        if current {
                            if error.code() == ProjectSessionErrorCode::RevisionConflict
                                && self.resync_scene_session_scalar(key).is_ok()
                            {
                                return scene_port_outcome(error);
                            }
                            self.scene.error = Some(error.to_string());
                        }
                        return scene_port_outcome(error);
                    }
                };
                let same_binding = self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                self.record_session_accepted(key.project, session, &accepted);
                if !same_binding || self.current_project_id() != Some(key.project) {
                    return outcome("原项目 Scene 编辑已被会话接受");
                }
                self.retire_session_blueprint_for_changes(&accepted.changes);
                self.scene.session_cursor = Some(accepted.to);
                self.scene
                    .session_author_cursors
                    .insert(key.scene, accepted.to);
                self.model.can_undo = accepted.history.can_undo;
                self.model.can_redo = accepted.history.can_redo;
                if let Some(item) = self
                    .model
                    .items
                    .iter_mut()
                    .find(|item| item.key == key.scene.to_string())
                {
                    item.state = eui_components::ProjectExplorerItemState::Dirty;
                }
                if !current {
                    if let Some(Ok(snapshot)) = delivery.as_ref()
                        && snapshot.project == key.project
                        && snapshot.scene_asset == key.scene
                    {
                        self.scene.cached_load_plans.remove(&key.scene);
                        self.scene
                            .cached_snapshots
                            .insert(key.scene, snapshot.clone());
                    }
                    return outcome("Scene 编辑已接受；切回时重新投影");
                }
                match delivery {
                    Some(Ok(snapshot))
                        if snapshot.project == key.project && snapshot.scene_asset == key.scene =>
                    {
                        self.scene.cached_load_plans.remove(&key.scene);
                        self.scene
                            .cached_snapshots
                            .insert(key.scene, snapshot.clone());
                        self.scene.snapshot = Some(snapshot);
                        self.scene.error = None;
                        ProjectControllerOutcome {
                            status: format!("{label} · 会话编辑 {}", accepted.to.seq),
                            model_changed: true,
                            ..ProjectControllerOutcome::default()
                        }
                    }
                    _ => {
                        self.scene.error = Some("Scene 已接受，回显等待保存后重新读取".into());
                        outcome("Scene 已接受，回显等待保存后重新读取")
                    }
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SceneSessionSaved {
                key,
                session,
                label,
                result,
            } => self.apply_document_session_publication(key.project, session, label, result),
            ProjectTaskEvent::SceneEditCompleted {
                key,
                label,
                select_created,
                result,
            } => {
                if self.scene.pending == Some(key) {
                    self.scene.pending = None;
                }
                let same_project = self
                    .session
                    .as_ref()
                    .is_some_and(|session| session.manifest().project_id == key.project);
                let current = self.scene_request_is_current(key);
                match result {
                    Ok(Some(result)) if same_project => {
                        // A published edit must always update the one Browser/history projection,
                        // even if the user switched Scene or editor while application was pending.
                        if current && select_created {
                            let roots = scene_editor::created_scene_entities(&result, key.scene);
                            if !roots.is_empty() {
                                let primary = roots.first().copied();
                                self.scene.selection.set_many(roots, primary);
                            }
                        }
                        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result,
                            label,
                            effects: CommandCompletionEffects::default(),
                        })
                    }
                    Ok(Some(_)) => outcome("原项目操作已完成，当前项目保持不变"),
                    Ok(None) => {
                        if current {
                            self.invalidate_scene_snapshot();
                        }
                        ProjectControllerOutcome {
                            discard_submitted_edit: current,
                            ..outcome(format!("{label}：没有需要提交的修改"))
                        }
                    }
                    Err(error) => {
                        if current {
                            // Even a failed provider response may follow an externally advanced
                            // revision. Keep the old picture and re-read before allowing edits.
                            self.invalidate_scene_snapshot();
                            self.scene.error = Some(error.to_string());
                            ProjectControllerOutcome {
                                discard_submitted_edit: true,
                                ..scene_port_outcome(error)
                            }
                        } else {
                            outcome(self.scene_status())
                        }
                    }
                }
            }
            ProjectTaskEvent::Failed(failure) => {
                self.scene_import_cancel = None;
                self.apply_task_failure(failure)
            }
        }
    }
}
