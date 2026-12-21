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

    // Only a verified, installed edit of a standalone or host-embedded graph
    // can leave all catalog metadata and preview resources unchanged. A clean
    // transition needs a full refresh to resolve the aggregate project/folder state.
    fn update_blueprint_explorer_after_edit(
        &mut self,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        use eui_components::{ProjectExplorerItemKind, ProjectExplorerItemState};
        let Some((asset, kind)) = self.active_document() else {
            return false;
        };
        if !matches!(
            kind,
            EditorKind::Blueprint
                | EditorKind::Ui
                | EditorKind::Scene
                | EditorKind::Prefab
                | EditorKind::Effect
        ) {
            return false;
        }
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

    pub(super) fn advance_host_projection_after_embedded_blueprint_edit(
        &mut self,
        asset: AssetId,
        kind: EditorKind,
        from_revision: cell_project::ProjectRevision,
        to_revision: cell_project::ProjectRevision,
        after_document_revision: Option<u64>,
        dirty: bool,
    ) -> bool {
        match kind {
            EditorKind::Ui => {
                self.authoring
                    .ui_author
                    .advance_revision_for_embedded_blueprint(
                        asset,
                        from_revision,
                        to_revision,
                        after_document_revision,
                        dirty,
                    );
                true
            }
            EditorKind::Scene | EditorKind::Prefab => {
                if let Some(snapshot) = self.scene.snapshot.as_mut()
                    && snapshot.scene_asset == asset
                    && snapshot.project_revision == from_revision
                {
                    Arc::make_mut(snapshot).project_revision = to_revision;
                    if let Some(cached) = self.scene.cached_snapshots.get_mut(&asset)
                        && cached.project_revision == from_revision
                    {
                        Arc::make_mut(cached).project_revision = to_revision;
                    }
                    self.scene.refresh_requested = false;
                    self.scene.error = None;
                }
                true
            }
            EditorKind::Effect => {
                if !self.try_advance_effect_author_projection(asset, from_revision, to_revision) {
                    self.invalidate_effect_author_projection();
                }
                true
            }
            _ => false,
        }
    }

    fn try_preserve_host_for_embedded_blueprint_edit(
        &mut self,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        let Some((active_asset, kind)) = self.active_document() else {
            return false;
        };
        if !matches!(
            kind,
            EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect
        ) {
            return false;
        }
        let [
            cell_project::ProjectChange::Semantic {
                asset,
                after_author_revision: Some(after),
                diff,
                ..
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: dirty_asset,
                dirty,
            },
        ] = result.diff.changes.as_slice()
        else {
            return false;
        };
        if *asset != active_asset
            || *dirty_asset != active_asset
            || !is_pure_blueprint_semantic_diff(diff)
        {
            return false;
        }
        self.advance_host_projection_after_embedded_blueprint_edit(
            active_asset,
            kind,
            result.diff.from_revision,
            result.revision,
            Some(*after),
            *dirty,
        )
    }

    pub(super) fn apply_task_event(&mut self, event: ProjectTaskEvent) -> ProjectControllerOutcome {
        match event {
            ProjectTaskEvent::ProjectOpenNeedsSave(selection) => ProjectControllerOutcome {
                project_open: Some(ProjectOpenFeedback::NeedsSave(selection)),
                ..outcome("当前项目有未保存的修改")
            },
            ProjectTaskEvent::InteractiveProjectOpenFinished(event) => {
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
                let result = self.apply_task_event(*event);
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
                    self.open_preview.saved_preview = Some(*preview);
                    Some((std::time::Instant::now(), presented))
                } else {
                    None
                };
                let status = if self.open_preview.saved_preview.is_some() {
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
                    self.open_preview.saved_preview = None;
                }
                result
            }
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::NativeOpenFinished { event, main } => {
                self.open_preview.saved_preview = None;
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
                self.open_preview.saved_preview = None;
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
                    self.open_preview.document_open_frame = Some(presentation);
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
                    self.browser_state.browser_state_writer.request_flush();
                }
                if let Err(message) = register_session_adapters(session.as_ref()) {
                    return self.apply_task_failure(ProjectTaskFailure::Internal(message));
                }
                self.refresh_recent_projects(Some(session.clone()));
                self.reset_scene_state();
                if let Some(previous) = self.session.replace(session) {
                    let _ = previous;
                }
                self.session_binding_generation = self.session_binding_generation.wrapping_add(1);
                self.authoring.blueprint_capabilities.retire();
                self.authoring.asset_creation.retire();
                self.bind_breakpoint_session();
                #[cfg(target_arch = "wasm32")]
                {
                    self.web.projects = projects;
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let _ = projects;
                }
                self.browser_state.restored_browser_state = browser_state;
                self.browser_state.restored_scene_tool_state = scene_tool_state;
                if let Some(warning) = scene_tool_warning {
                    self.browser_state.browser_state_warnings.push_back(controller_error(
                        ProjectControllerErrorCode::Internal,
                        warning,
                    ));
                }
                self.browser_state.browser_projection = BrowserProjection::Full;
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
                        let embedded_host_preserved = installed_graph
                            && self.try_preserve_host_for_embedded_blueprint_edit(&result);
                        let preserve_document_scene = !embedded_host_preserved
                            && session
                                .as_ref()
                                .is_some_and(|source| source.document_session().is_some())
                            && self.try_apply_document_scene_result(&result);
                        let preserve_document_effect = !embedded_host_preserved
                            && session
                                .as_ref()
                                .is_some_and(|source| source.document_session().is_some())
                            && self.try_apply_document_effect_result(&result);
                        // An isolated edit on a standalone graph has a verified
                        // revision edge. Keep inactive Scene payloads until tab
                        // activation rechecks their complete dependency closure.
                        let keep_inactive_scenes = installed_graph
                            && matches!(self.active_document(), Some((_, EditorKind::Blueprint)))
                            && result.diff.isolated_author_edit().is_some();
                        if embedded_host_preserved {
                            // 内嵌蓝图的纯蓝图局部编辑已原地推进宿主版本，禁止连带整文档失效回读。
                        } else if preserve_document_scene {
                            // 场景宿主常规编辑已在内存原地重投影，仅在无 UI 同步保护时按需失效 UI。
                            if !preserve_document_ui {
                                self.invalidate_ui_snapshot();
                            }
                        } else if keep_inactive_scenes {
                            self.invalidate_ui_snapshot();
                        } else if preserve_document_ui {
                            self.invalidate_scene_snapshot_only();
                        } else if preserve_document_effect {
                            self.invalidate_scene_snapshot_only();
                            self.invalidate_ui_snapshot();
                        } else {
                            self.invalidate_scene_snapshot();
                        }
                        if installed_graph {
                            self.record_verified_author_edit(&result);
                            explorer_updated = self.update_blueprint_explorer_after_edit(&result);
                        } else {
                            self.retire_blueprint_projection();
                        }
                        if !embedded_host_preserved
                            && !keep_inactive_scenes
                            && !preserve_document_scene
                        {
                            self.invalidate_material_author_projection();
                            self.invalidate_render_recipe_author_projection();
                            if !preserve_document_effect {
                                self.invalidate_effect_author_projection();
                            }
                            self.invalidate_saved_material_preview_key();
                        }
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
                let preserve_applied_ui = result.status == ProjectCommandStatus::Applied
                    && (effects.preserve_ui_snapshot
                        || self.try_apply_document_ui_result(&result));
                let preserve_applied_scene = result.status == ProjectCommandStatus::Applied
                    && self.try_apply_document_scene_result(&result);
                let preserve_applied_effect = result.status == ProjectCommandStatus::Applied
                    && self.try_apply_document_effect_result(&result);
                if result.status == ProjectCommandStatus::Applied
                    && result.diff.author_edits_without_catalog_changes().is_some()
                {
                    // Catalog proof is deferred until an inactive document returns.
                    // An active editor still refreshes conservatively, but never
                    // invalidates another domain's inactive retained view.
                    if self.active_scene_asset().is_some() && !preserve_applied_scene {
                        self.invalidate_scene_snapshot_only();
                    }
                    if self.active_ui_asset().is_some() && !preserve_applied_ui {
                        self.invalidate_ui_snapshot();
                    }
                } else if (result.status == ProjectCommandStatus::Applied
                    && !preserve_applied_ui
                    && !preserve_applied_scene
                    && !preserve_applied_effect)
                    || result.status == ProjectCommandStatus::Conflict
                    || (result.status != ProjectCommandStatus::Applied && retained_scene_stale)
                {
                    self.invalidate_scene_snapshot();
                } else if result.status == ProjectCommandStatus::Applied {
                    if !preserve_applied_scene {
                        self.invalidate_scene_snapshot_only();
                    }
                    if !preserve_applied_ui {
                        self.invalidate_ui_snapshot();
                    }
                }
                if result.status == ProjectCommandStatus::Applied {
                    // Undo/Redo and Save can change the author source independently of
                    // the preview's saved material. Retire its disposable projection.
                    self.invalidate_material_author_projection();
                    self.invalidate_render_recipe_author_projection();
                    if !preserve_applied_effect {
                        self.invalidate_effect_author_projection();
                    }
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

fn is_blueprint_semantic_kind(kind: &str) -> bool {
    kind.starts_with("blueprint.") || kind.starts_with("behavior.")
}

fn is_pure_blueprint_semantic_diff(diff: &cell_semantics::SemanticDiff) -> bool {
    !diff.changes.is_empty()
        && diff.changes.iter().all(|change| match change {
            cell_semantics::SemanticChange::NodeUpdated { before, after } => {
                is_blueprint_semantic_kind(before.reference.kind.as_str())
                    && is_blueprint_semantic_kind(after.reference.kind.as_str())
            }
            cell_semantics::SemanticChange::NodeEnabledChanged { target, .. }
            | cell_semantics::SemanticChange::NodeRemoved { target }
            | cell_semantics::SemanticChange::PropertyChanged { target, .. } => {
                is_blueprint_semantic_kind(target.kind.as_str())
            }
            cell_semantics::SemanticChange::NodeAdded { node } => {
                is_blueprint_semantic_kind(node.reference.kind.as_str())
            }
            cell_semantics::SemanticChange::RelationAdded { relation }
            | cell_semantics::SemanticChange::RelationRemoved { relation } => {
                is_blueprint_semantic_kind(relation.source.kind.as_str())
                    && is_blueprint_semantic_kind(relation.target.kind.as_str())
            }
        })
}

