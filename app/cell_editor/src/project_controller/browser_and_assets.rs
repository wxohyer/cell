//! 项目创建/打开、资产创建与复制粘贴、工作区偏好持久化、浏览器操作分发及测试辅助钩子。

use super::*;

impl ProjectController {
    pub fn create_project(&mut self, selection: ProjectSelection) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(outcome) = self.guard_document_recovery_transition() {
                return outcome;
            }
            let ProjectSelection::NativePath(path) = selection else {
                return outcome("Desktop 项目创建需要原生 .cell 路径");
            };
            let root = std::path::PathBuf::from(path);
            let name = root
                .file_stem()
                .and_then(|value| value.to_str())
                .filter(|value| !value.is_empty())
                .unwrap_or("Untitled")
                .to_owned();
            let Some(provider) = self.provider.clone() else {
                return outcome("项目存储服务未就绪");
            };
            let previous = self.session.clone();
            self.dispatch_task(
                move || async move {
                    if let Err(error) = lifecycle_guard::guard_author_state(
                        previous
                            .as_ref()
                            .map(|source| source.as_ref() as &dyn ProjectSessionPort),
                    )
                    .await
                    {
                        return ProjectTaskEvent::Failed(error);
                    }
                    let request =
                        cell_project::ProjectLifecycleRequest::create(ProjectCreateRequest {
                            name,
                            locator: Some(ProjectLocator::DesktopPath(root.clone())),
                        });
                    let selected_at = std::time::Instant::now();
                    match cell_project::ProjectLifecycleCommands::trusted_local(provider.as_ref())
                        .create_empty_document_project_for_request(request)
                        .await
                    {
                        Ok(source) => match document_project::SelectedDocumentPort::mount(
                            source,
                            None,
                            Some(root),
                            selected_at,
                        ) {
                            Ok(session) => {
                                saved_open::document_opened_event("创建项目", session, None)
                            }
                            Err(error) => {
                                ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error))
                            }
                        },
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    }
                },
                "正在创建项目…".into(),
            )
        }
        #[cfg(target_arch = "wasm32")]
        {
            let ProjectSelection::WebProjectName(name) = selection else {
                return outcome("Web 项目创建需要逻辑项目名称");
            };
            let pending = format!("正在创建 Web 项目“{}”…", name.trim());
            self.begin_web_document_selection(
                WebDocumentSelection::Create(ProjectCreateRequest {
                    name,
                    locator: None,
                }),
                pending,
                None,
            )
        }
    }

    pub fn open_project(&mut self, selection: ProjectSelection) -> ProjectControllerOutcome {
        self.open_selected_project(selection, true)
    }

    pub(crate) fn open_selected_project(
        &mut self,
        selection: ProjectSelection,
        allow_recovery_wait: bool,
    ) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        let mut result = {
            let ProjectSelection::NativePath(path) = &selection else {
                return outcome("Desktop 项目打开需要原生 .cell 路径");
            };
            self.begin_native_project_open(
                std::path::Path::new(path),
                "打开项目",
                ProjectAccessMode::Writable,
                Some((&selection, allow_recovery_wait)),
            )
        };
        #[cfg(target_arch = "wasm32")]
        let mut result = {
            let ProjectSelection::WebProject(project) = selection else {
                return outcome("Web 项目打开需要逻辑 ProjectId");
            };
            self.begin_web_document_selection(
                WebDocumentSelection::Open(project),
                "正在打开 Web 项目…".into(),
                Some((selection, allow_recovery_wait)),
            )
        };
        if result.project_open.is_none()
            && (result.error_code.is_some() || !self.tasks.is_pending())
        {
            result.project_open = Some(ProjectOpenFeedback::Finished);
            result
                .error_code
                .get_or_insert(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy,
                ));
        }
        result
    }

    pub(super) fn project_open_recovery_gate(
        &mut self,
        interactive: Option<(&ProjectSelection, bool)>,
    ) -> Option<ProjectControllerOutcome> {
        let mut blocked = self.guard_document_recovery_transition()?;
        if let Some((selection, allow_wait)) = interactive {
            blocked.project_open = Some(
                if allow_wait
                    && self.document_recovery.needs_poll()
                    && blocked.error_code
                        == Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy,
                        ))
                {
                    ProjectOpenFeedback::WaitingForRecovery(selection.clone())
                } else {
                    ProjectOpenFeedback::Finished
                },
            );
        }
        Some(blocked)
    }

    pub(crate) fn project_open_recovery_pending(&self) -> bool {
        self.document_recovery.needs_poll()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn apply_startup(
        &mut self,
        startup: Result<DesktopProjectStartup, cell_project::DesktopProjectStartupError>,
    ) -> Option<ProjectControllerOutcome> {
        match startup {
            Ok(startup) => startup.path.map(|path| {
                self.open_project_path_with_access(&path, "打开项目", startup.access_mode)
            }),
            Err(error) => {
                self.model.state = ProjectExplorerState::Error;
                self.model.message = error.to_string();
                None
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_project_path_with_access(
        &mut self,
        path: &std::path::Path,
        label: &str,
        access_mode: ProjectAccessMode,
    ) -> ProjectControllerOutcome {
        self.begin_native_project_open(path, label, access_mode, None)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn begin_native_project_open(
        &mut self,
        path: &std::path::Path,
        label: &str,
        access_mode: ProjectAccessMode,
        interactive: Option<(&ProjectSelection, bool)>,
    ) -> ProjectControllerOutcome {
        let selected_at = std::time::Instant::now();
        if self.external_command_pending {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "原项目命令仍在进行，请完成后再切换",
            );
        }
        if let Some(outcome) = self.project_open_recovery_gate(interactive) {
            return outcome;
        }
        if !self
            .browser_state_writer
            .flush_blocking(Duration::from_secs(2))
        {
            return controller_error(
                ProjectControllerErrorCode::Internal,
                "浏览器状态仍在保存，暂未切换项目，请稍后重试",
            );
        }
        let Some(provider) = self.provider.clone() else {
            return outcome("项目存储服务未就绪");
        };
        let old_session = self.session.clone();
        let selection = interactive.map(|(selection, _)| selection.clone());
        let open = saved_open::NativeOpen::new(provider, path, access_mode, label)
            .with_interactive_feedback(selection.is_some());
        let pending_status = format!("{label}…");
        if self.tasks.is_pending() {
            return outcome("项目操作正在进行，请稍候");
        }
        self.open_preview_generation = self.open_preview_generation.wrapping_add(1);
        let generation = self.open_preview_generation;
        self.dispatch_task(
            move || async move {
                if let Some(event) = preflight_project_open(old_session.as_ref(), selection).await {
                    return event;
                }
                open.start(generation, selected_at).await
            },
            pending_status,
        )
    }

    pub fn create_asset(
        &mut self,
        parent: Option<&ProjectBrowserEntryRef>,
        template: ProjectAssetTemplate,
    ) -> ProjectControllerOutcome {
        let parent = match self.resolve_destination(parent) {
            Ok(parent) => parent,
            Err(error) => return error,
        };
        let parent_key = entry_key(&parent);
        let (stem, extension, kind, label) = match template {
            ProjectAssetTemplate::Blueprint => {
                ("New Blueprint", ".bp", AssetKind::Blueprint, "创建蓝图")
            }
            ProjectAssetTemplate::Ui => {
                ("New UI", ".eui", AssetKind::Custom("ui".into()), "创建 UI")
            }
            ProjectAssetTemplate::Scene => ("New Scene", ".scene", AssetKind::Scene, "创建场景"),
            ProjectAssetTemplate::RenderRecipe => (
                "New Render Recipe",
                ".cellrenderrecipe",
                scene_editor::render_recipe_asset_kind(),
                "创建渲染配方",
            ),
            ProjectAssetTemplate::Prefab => {
                ("New Prefab", ".prefab", AssetKind::Prefab, "创建预设件")
            }
            ProjectAssetTemplate::ParticleSystem => (
                "New Effect",
                ".fx",
                scene_editor::effect_asset_kind(),
                "创建特效",
            ),
        };
        let name = self.unique_child_name(&parent_key, stem, extension);
        self.execute(
            ProjectCommand::CreateAsset { parent, name, kind },
            label,
            CommandCompletionEffects::default(),
        )
    }

    pub fn copy_entries(
        &mut self,
        entries: Vec<ProjectBrowserEntryRef>,
        cut: bool,
    ) -> ProjectControllerOutcome {
        if entries.is_empty() {
            return outcome(if cut {
                "没有可剪切的项目资源"
            } else {
                "没有可复制的项目资源"
            });
        }
        let selected = match self.resolve_entry_snapshots(&entries) {
            Ok(selected) => selected,
            Err(error) => return error,
        };
        if selected
            .iter()
            .any(|item| item.kind == ProjectEntryKind::ProjectRoot)
        {
            return outcome("项目根目录不能放入项目剪贴板");
        }
        if !cut
            && selected
                .iter()
                .any(|item| item.kind == ProjectEntryKind::Folder)
        {
            return outcome("当前只支持复制资源；文件夹可使用剪切后粘贴移动");
        }
        let count = entries.len();
        let generation = self.next_clipboard_generation();
        self.clipboard = Some(ProjectClipboard {
            entries,
            cut,
            generation,
        });
        outcome(format!(
            "已{} {count} 个项目资源",
            if cut { "剪切" } else { "复制" }
        ))
    }

    pub fn paste_entries(
        &mut self,
        destination: Option<&ProjectBrowserEntryRef>,
    ) -> ProjectControllerOutcome {
        let Some(clipboard) = self.clipboard.clone() else {
            return outcome("项目剪贴板为空");
        };
        let targets = match self.resolve_entries(&clipboard.entries) {
            Ok(targets) => targets,
            Err(mut error) => {
                if error.error_code == Some(ProjectControllerErrorCode::StaleEntry) {
                    error.status = "项目剪贴板中的资源已经变化".into();
                }
                return error;
            }
        };
        let destination = match self.resolve_destination(destination) {
            Ok(destination) => destination,
            Err(error) => return error,
        };
        if clipboard.cut {
            self.execute(
                ProjectCommand::MoveEntries {
                    targets,
                    destination,
                },
                "粘贴移动",
                CommandCompletionEffects::clear_clipboard(clipboard.generation),
            )
        } else {
            let assets = targets
                .iter()
                .filter_map(|target| match target {
                    ProjectEntryRef::Asset { id } => Some(*id),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if assets.len() != targets.len() {
                return outcome("当前只支持复制资源");
            }
            self.execute(
                ProjectCommand::DuplicateAssets {
                    assets,
                    destination,
                },
                "粘贴复制",
                CommandCompletionEffects::default(),
            )
        }
    }

    pub(crate) fn workbench_layout_source(&self) -> Option<ProjectSessionHandle> {
        let session = self.session.as_ref()?;
        session.document_session()?;
        Some(session.clone())
    }

    pub(crate) fn queue_workbench_layout(&mut self, bytes: Vec<u8>) -> Result<u64, String> {
        let session = self.workbench_layout_source().ok_or("项目布局会话不可用")?;
        let generation = self
            .browser_state_writer
            .queue_project_preference(session, WORKBENCH_LAYOUT_KEY, bytes)
            .map_err(|error| error.to_string())?;
        self.pending_layout_write = Some(generation);
        self.layout_write_completion = None;
        self.browser_state_poll_pending = true;
        Ok(generation)
    }

    pub(crate) fn take_workbench_layout_completion(&mut self) -> Option<(u64, bool)> {
        if self.pending_layout_write.is_some() {
            self.collect_browser_state_completions();
        }
        self.layout_write_completion.take()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn flush_workspace_preferences_for_close(&self) -> bool {
        self.browser_state_writer
            .flush_blocking(Duration::from_secs(2))
    }

    pub(crate) fn request_workspace_preference_flush(&self) {
        self.browser_state_writer.request_flush();
    }

    pub fn restored_browser_state(&self) -> Option<ProjectBrowserViewState> {
        self.restored_browser_state.clone()
    }

    #[cfg(test)]
    pub(crate) fn persist_workspace_preference(
        &mut self,
        project: ProjectId,
        key: &str,
        bytes: Vec<u8>,
    ) -> Option<ProjectControllerOutcome> {
        if self.current_project_id() != Some(project) || bytes.len() > 16 * 1024 {
            return Some(controller_error(
                ProjectControllerErrorCode::StaleSource,
                "偏好所属项目已变化或数据超出预算",
            ));
        }
        let provider = self.provider.clone()?;
        match self.browser_state_writer.queue(
            provider,
            ProjectUserStateKey::new(project, key),
            bytes,
        ) {
            Ok(_) => {
                self.browser_state_poll_pending = true;
                None
            }
            Err(error) => Some(scene_tool_write_warning(error)),
        }
    }
    #[cfg(test)]
    pub fn restored_scene_tool_state(&self) -> Option<FloatingToolPanelState> {
        self.restored_scene_tool_state
    }

    /// Call only after a committed drag, reset, or explicit orientation change.
    /// Bind expected_project when restoring the view, so delayed actions cannot cross projects.
    /// Read-only author sessions may still save personal UI preferences, as with Browser state.
    #[cfg(test)]
    pub fn persist_scene_tool_state(
        &mut self,
        expected_project: ProjectId,
        state: &FloatingToolPanelState,
    ) -> Option<ProjectControllerOutcome> {
        if self.current_project_id() != Some(expected_project) {
            return Some(controller_error(
                ProjectControllerErrorCode::StaleSource,
                "场景工具偏好所属项目已变化，未保存旧视图状态",
            ));
        }
        let Some(provider) = self.provider.clone() else {
            return Some(controller_error(
                ProjectControllerErrorCode::Internal,
                "项目存储服务未就绪，场景工具偏好未保存",
            ));
        };
        let bytes = match encode_scene_tool_state(state) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Some(controller_error(
                    ProjectControllerErrorCode::Internal,
                    format!("场景工具偏好无法编码：{error}"),
                ));
            }
        };
        let key = ProjectUserStateKey::new(expected_project, SCENE_TOOL_STATE_KEY);
        match self.browser_state_writer.queue(provider, key, bytes) {
            Ok(_) => {
                self.browser_state_poll_pending = true;
                None
            }
            Err(error) => Some(scene_tool_write_warning(error)),
        }
    }

    pub fn save_browser_state(
        &mut self,
        state: &ProjectBrowserViewState,
    ) -> Option<ProjectControllerOutcome> {
        let (Some(provider), Some(session)) = (self.provider.clone(), self.session.as_ref()) else {
            return None;
        };
        let bytes = match encode_browser_state(state) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Some(controller_error(
                    ProjectControllerErrorCode::Internal,
                    format!("项目浏览器状态无法编码：{error}"),
                ));
            }
        };
        let key = ProjectUserStateKey::new(
            session.manifest().project_id,
            PROJECT_BROWSER_VIEW_STATE_KEY,
        );
        match self.browser_state_writer.queue(provider, key, bytes) {
            Ok(_) => {
                self.browser_state_poll_pending = true;
                None
            }
            Err(error) => Some(browser_state_write_warning(None, error)),
        }
    }

    pub(super) fn open_asset(
        &mut self,
        entry: &ProjectBrowserEntryRef,
        pinned: bool,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        let target =
            match self.resolve_entry_snapshot(entry, ProjectControllerErrorCode::StaleEntry) {
                Ok(target) => target,
                Err(error) => return error,
            };
        let (
            ProjectEntryRef::Asset { id },
            ProjectEntryKind::Asset { asset_kind: kind },
            Some(path),
        ) = (target.key, target.kind, target.relative_path)
        else {
            return outcome(format!("{} 不是可打开资源", entry.entry_key));
        };
        if kind == AssetKind::Audio {
            if let Some(source) = self.session.as_ref()
                && let Some(documents) = source.document_session()
                && let Err(error) = documents.authorize_asset_view(id)
            {
                return scene_port_outcome(error);
            }
            self.scene.browser_selection = Some(id);
            return outcome(format!("已在属性面板预览 {}", target.display_name));
        }
        let descriptor = self.editor_registry.route_asset(&kind, path.as_str());
        if let Some(source) = self.session.clone()
            && let Some(documents) = source.document_session()
        {
            if descriptor.kind == EditorKind::Asset && !is_raster_asset(&kind) {
                return scene_controller_error(
                    ProjectSessionErrorCode::Unsupported,
                    "此资源类型没有预览器",
                );
            }
            if let Err(error) = documents.authorize_asset_view(id) {
                return scene_port_outcome(error);
            }
            if owns_document_view(descriptor.kind)
                && let Err(error) = documents.current_open_document(id)
            {
                if !matches!(
                    error.code(),
                    ProjectSessionErrorCode::NotFound | ProjectSessionErrorCode::RevisionConflict
                ) {
                    return scene_port_outcome(error);
                }
                let access = entry.clone();
                let prior = self.document_recovery.prior_publication(&source);
                return self.dispatch_task(
                    move || async move {
                        let result = async {
                            prior.wait(&OperationContext::default()).await?;
                            source
                                .document_session()
                                .expect("document project")
                                .open_document(id)
                                .await
                                .map(|_| ())
                        }
                        .await;
                        ProjectTaskEvent::DocumentAssetOpened {
                            source,
                            access,
                            pinned,
                            result,
                        }
                    },
                    format!("正在打开 {}…", target.display_name),
                );
            }
        }
        if (is_raster_asset(&kind)
            || matches!(descriptor.kind, EditorKind::Model | EditorKind::Effect))
            && pinned
        {
            self.pin_image_document(id);
        }
        let name = target.display_name;
        self.author_surface_suspended = false;
        self.scene.browser_selection = Some(id);
        self.scene.selected_prefab = (kind == AssetKind::Prefab).then_some(id);
        if self.active_document == Some((id, descriptor.kind))
            && self.active_editor == descriptor.kind
        {
            return outcome(format!("已激活 {name}"));
        }
        let blueprint_had_error = self.blueprint_author_has_error();
        self.invalidate_blueprint_work();
        self.active_editor = descriptor.kind;
        self.active_document = Some((id, descriptor.kind));
        if descriptor.kind == EditorKind::Ui {
            if self.ui_author.asset != Some(id) {
                self.reset_ui_state();
            }
            self.ui_author.asset = Some(id);
            let reusable = self
                .session
                .as_ref()
                .and_then(|session| session.current_explorer_snapshot().ok())
                .as_ref()
                .is_some_and(|current| self.try_rebase_retained_ui(id, current));
            if !reusable {
                self.invalidate_ui_snapshot();
                self.start_ui_refresh();
            }
        } else if descriptor.kind == EditorKind::Blueprint {
            let reusable = !blueprint_had_error
                && self
                    .session
                    .as_ref()
                    .and_then(|session| session.current_explorer_snapshot().ok())
                    .as_ref()
                    .is_some_and(|current| self.try_rebase_retained_blueprint(id, current));
            if !reusable {
                self.start_blueprint_refresh();
            }
        }
        if matches!(descriptor.kind, EditorKind::Scene | EditorKind::Prefab) {
            let changed_scene = self.scene.asset != Some(id);
            if changed_scene {
                self.scene.selection.clear();
            }
            self.scene.asset = Some(id);
            if changed_scene {
                // Cancel only the previous Scene's unfinished reader. Completed immutable
                // snapshots remain retained by their open document entry below.
                self.invalidate_scene_snapshot();
                self.scene.snapshot = self.scene.cached_snapshots.get(&id).cloned();
                // The arriving document owns its demand, independent of the departed tab.
                self.scene.display_demand = self.scene.snapshot.as_ref().map(|s| s.demand);
            }
            let current = self
                .session
                .as_ref()
                .and_then(|session| session.current_explorer_snapshot().ok());
            if let Some(current) = current.as_ref() {
                self.try_rebase_retained_scene(id, current);
            }
            let reusable = self.scene.snapshot.as_ref().is_some_and(|snapshot| {
                current.as_ref().is_some_and(|current| {
                    snapshot.project == current.project_id
                        && snapshot.scene_asset == id
                        && snapshot.project_revision.value() == current.generation
                })
            });
            if reusable {
                self.scene.refresh_requested = false;
                self.scene.error = None;
                if self.scene.load_plan.is_none()
                    && self.scene.pending.is_none_or(|pending| pending.scene != id)
                {
                    self.scene.load_plan = self
                        .scene
                        .cached_load_plans
                        .get(&id)
                        .filter(|plan| !plan.is_complete())
                        .cloned();
                }
            } else {
                if !changed_scene {
                    self.invalidate_scene_snapshot();
                }
                self.start_scene_refresh();
            }
        }
        if is_raster_asset(&kind) {
            self.refresh_image_cache();
        }
        outcome(format!(
            "{} {} · {}",
            if pinned { "打开" } else { "Preview" },
            name,
            descriptor.title
        ))
    }

    pub fn handle(
        &mut self,
        source_id: &str,
        action: ProjectExplorerAction,
    ) -> ProjectControllerOutcome {
        if source_id != PROJECT_BROWSER_SOURCE_ID {
            return stale_source(source_id);
        }
        resource_browser::dispatch(self, source_id, action)
    }

    pub(super) fn execute(
        &mut self,
        command: ProjectCommand,
        label: &str,
        effects: CommandCompletionEffects,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        if self.has_pending_operation() {
            return outcome("项目操作正在进行，请稍候");
        }
        let command = match command {
            ProjectCommand::ImportFiles { destination, files }
                if self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.document_session().is_some())
                    && files.iter().any(|f| {
                        crate::image_file_picker::is_image_source(&f.name)
                            || crate::editor_registry::gaussian_extension(&f.name).is_some()
                    }) =>
            {
                return self.import_document_preview_files(destination, files, label);
            }
            command => command,
        };
        if matches!(command, ProjectCommand::Undo | ProjectCommand::Redo)
            && self
                .session
                .as_ref()
                .is_some_and(|s| s.document_session().is_some())
        {
            return self.execute_active_document_history(command, label, effects);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_mode == ProjectAuthoringMode::Session
            && matches!(
                command,
                ProjectCommand::SaveAll | ProjectCommand::CommitWorkingCopy { .. }
            )
        {
            return self.save_project();
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_mode == ProjectAuthoringMode::Session
            && matches!(
                command,
                ProjectCommand::ApplySemanticAction { .. }
                    | ProjectCommand::Undo
                    | ProjectCommand::Redo
                    | ProjectCommand::CreateCheckpoint { .. }
                    | ProjectCommand::CreateFolder { .. }
                    | ProjectCommand::CreateAsset { .. }
                    | ProjectCommand::RenameEntry { .. }
                    | ProjectCommand::MoveEntries { .. }
                    | ProjectCommand::DeleteEntries { .. }
                    | ProjectCommand::RestoreEntries { .. }
                    | ProjectCommand::SetEntrypoint { .. }
                    | ProjectCommand::UpdateProjectSettings { .. }
                    | ProjectCommand::DuplicateAssets { .. }
                    | ProjectCommand::ImportFiles { .. }
                    | ProjectCommand::ReplaceAssetContent { .. }
                    | ProjectCommand::ExtractDomainArtifact { .. }
            )
        {
            // Core owns the supported command set, reducers, authorization and
            // exact recovery/history effects. Never force Save or retry a
            // rejected session command through the durable path.
            return self.execute_session_command(command, label, effects);
        }
        let Some(session) = self.session.clone() else {
            return outcome("未打开可写项目");
        };
        let save_all = matches!(command, ProjectCommand::SaveAll);
        if save_all && session.document_session().is_some() {
            return self.dispatch_document_save(session, None);
        }
        let label = label.to_owned();
        let pending_label = label.clone();
        self.dispatch_task(
            move || async move {
                let event = match session.execute_command(command, label.clone()).await {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label,
                        effects,
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                };
                if save_all {
                    ProjectTaskEvent::ProjectSaveCompleted(Box::new(event))
                } else {
                    event
                }
            },
            format!("{pending_label}…"),
        )
    }

    pub(crate) fn set_model_thumbnail_view(
        &mut self,
        asset: AssetId,
        current: &cell_3d::asset::ModelAsset,
        view: cell_3d::asset::ModelThumbnailView,
    ) -> ProjectControllerOutcome {
        if current.thumbnail_view == view {
            return ProjectControllerOutcome::default();
        }
        let mut updated = current.clone();
        updated.thumbnail_view = view;
        let bytes = match cell_3d::asset::AssetDocument::new(cell_3d::asset::AssetData::Model(
            updated,
        ))
        .encode()
        {
            Ok(bytes) => bytes,
            Err(error) => return outcome(format!("编码模型缩略图设置失败：{error}")),
        };
        self.execute(
            ProjectCommand::ReplaceAssetContent {
                asset,
                role: "content".into(),
                bytes,
            },
            "更新模型缩略图视角",
            CommandCompletionEffects::default(),
        )
    }

    pub(super) fn execute_drop(
        &mut self,
        source_id: &str,
        keys: Vec<String>,
        destination_key: String,
        copy: bool,
    ) -> ProjectControllerOutcome {
        let entries = keys
            .iter()
            .cloned()
            .map(|key| browser_entry(source_id, key))
            .collect::<Vec<_>>();
        let targets = match self.resolve_entries(&entries) {
            Ok(targets) => targets,
            Err(mut error) => {
                if error.error_code == Some(ProjectControllerErrorCode::StaleEntry) {
                    error.status = "拖放目标已变化，请刷新后重试".into();
                }
                return error;
            }
        };
        let destination = browser_entry(source_id, destination_key);
        let destination = match self.resolve_destination(Some(&destination)) {
            Ok(destination) => destination,
            Err(error) => return error,
        };
        if copy {
            let assets = targets
                .iter()
                .filter_map(|target| match target {
                    ProjectEntryRef::Asset { id } => Some(*id),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if assets.len() != targets.len() {
                return outcome("第一阶段只支持复制资源，文件夹请使用移动");
            }
            self.execute(
                ProjectCommand::DuplicateAssets {
                    assets,
                    destination,
                },
                "拖放复制",
                CommandCompletionEffects::default(),
            )
        } else {
            self.execute(
                ProjectCommand::MoveEntries {
                    targets,
                    destination,
                },
                "拖放移动",
                CommandCompletionEffects::default(),
            )
        }
    }

    pub(super) fn refresh(&mut self) {
        self.material_previews.invalidate_model_options();
        if let Some(session) = self.session.clone() {
            if !self.tasks.is_pending()
                && let Ok(snapshot) = session.current_explorer_snapshot()
            {
                self.document_revision =
                    Some(cell_project::ProjectRevision::new(snapshot.generation));
                self.document_metadata = document_metadata_from_snapshot(&snapshot);
                self.function_package_stamp = snapshot.entries.iter().filter_map(|entry| {
                    if !matches!(&entry.kind, ProjectEntryKind::Asset { asset_kind } if asset_kind == &blueprint_editor::function_package_kind()) {
                        return None;
                    }
                    let ProjectEntryRef::Asset { id } = entry.key else { return None; };
                    Some((id, format!("{}\n{}", entry.relative_path.as_ref().map_or("", |p|p.as_str()), entry.display_name)))
                }).take(33).collect();
                self.function_package_stamp.sort();
            }
            self.refresh_image_cache();
            self.refresh_asset_thumbnails();
            self.refresh_material_preview();
            self.refresh_model_preview();

            let mut snapshot =
                snapshot_from_session_projection(session.as_ref(), &self.browser_projection);
            if matches!(
                self.browser_projection,
                BrowserProjection::Directory(Some(_))
            ) && snapshot
                .as_ref()
                .is_err_and(|error| error.code() == ProjectSessionErrorCode::NotFound)
            {
                // Repair the view after its directory was deleted. Mutation
                // destinations continue to use the strict resolver.
                self.browser_projection = BrowserProjection::Directory(None);
                snapshot =
                    snapshot_from_session_projection(session.as_ref(), &self.browser_projection);
            }
            match snapshot
                .map_err(|error| error.to_string())
                .and_then(|snapshot| model_from_project_snapshot(session.as_ref(), &snapshot))
            {
                Ok(model) => self.model = model,
                Err(error) => {
                    self.model.state = ProjectExplorerState::Error;
                    self.model.message = error;
                }
            }
        }
    }

    pub(super) fn refresh_external(&mut self) -> ProjectControllerOutcome {
        self.images.clear_failures();
        self.asset_thumbnails.clear_failures();
        let Some(session) = self.session.clone() else {
            return outcome("未打开项目");
        };
        match session.poll_external_changes() {
            Ok(ProjectSessionExternalState::Unchanged) => {
                self.refresh();
                self.invalidate_scene_snapshot();
                self.start_scene_refresh();
                ProjectControllerOutcome {
                    status: "已从 ProjectSession 刷新项目树".into(),
                    model_changed: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            Ok(ProjectSessionExternalState::ReloadAvailable { paths }) => {
                let changed_paths = paths.len();
                self.dispatch_task(
                    move || async move {
                        match session.reload_external_changes().await {
                            Ok(()) => ProjectTaskEvent::ExternalReloaded { changed_paths },
                            Err(error) => {
                                ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error))
                            }
                        }
                    },
                    "正在重新加载外部变化…".into(),
                )
            }
            Ok(ProjectSessionExternalState::Conflict { paths }) => {
                self.model.state = ProjectExplorerState::Conflict;
                self.model.message = format!("{} 个外部变化与本地历史冲突", paths.len());
                ProjectControllerOutcome {
                    status: self.model.message.clone(),
                    model_changed: true,
                    error_code: Some(ProjectControllerErrorCode::Session(
                        ProjectSessionErrorCode::ExternalConflict,
                    )),
                    ..ProjectControllerOutcome::default()
                }
            }
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Session(error)),
        }
    }

    pub(super) fn resolve_entries(
        &self,
        entries: &[ProjectBrowserEntryRef],
    ) -> Result<Vec<ProjectEntryRef>, ProjectControllerOutcome> {
        Ok(self
            .resolve_entry_snapshots(entries)?
            .into_iter()
            .map(|entry| entry.key)
            .collect())
    }

    pub(super) fn resolve_entry(
        &self,
        entry: &ProjectBrowserEntryRef,
    ) -> Result<ProjectEntryRef, ProjectControllerOutcome> {
        Ok(self
            .resolve_entry_snapshot(entry, ProjectControllerErrorCode::StaleEntry)?
            .key)
    }

    pub(super) fn resolve_entry_snapshot(
        &self,
        entry: &ProjectBrowserEntryRef,
        missing_code: ProjectControllerErrorCode,
    ) -> Result<ProjectEntrySnapshot, ProjectControllerOutcome> {
        self.resolve_entry_snapshots_with_code(std::slice::from_ref(entry), missing_code)
            .map(|mut entries| entries.remove(0))
    }

    pub(super) fn resolve_entry_snapshots(
        &self,
        entries: &[ProjectBrowserEntryRef],
    ) -> Result<Vec<ProjectEntrySnapshot>, ProjectControllerOutcome> {
        self.resolve_entry_snapshots_with_code(entries, ProjectControllerErrorCode::StaleEntry)
    }

    pub(super) fn resolve_entry_snapshots_with_code(
        &self,
        entries: &[ProjectBrowserEntryRef],
        missing_code: ProjectControllerErrorCode,
    ) -> Result<Vec<ProjectEntrySnapshot>, ProjectControllerOutcome> {
        if let Some(entry) = entries
            .iter()
            .find(|entry| entry.source_id != PROJECT_BROWSER_SOURCE_ID)
        {
            return Err(stale_source(&entry.source_id));
        }
        let Some(session) = self.session.as_ref() else {
            return Err(controller_error(
                ProjectControllerErrorCode::Session(ProjectSessionErrorCode::NotFound),
                "未打开项目",
            ));
        };
        let snapshot = session.current_explorer_snapshot().map_err(|error| {
            controller_error(
                ProjectControllerErrorCode::Session(error.code()),
                error.to_string(),
            )
        })?;
        let mut resolved = Vec::with_capacity(entries.len());
        for reference in entries {
            let Some(entry) = snapshot
                .entries
                .iter()
                .find(|entry| entry_key(&entry.key) == reference.entry_key)
            else {
                return Err(controller_error(
                    missing_code,
                    format!("项目条目 {} 已经变化，请刷新后重试", reference.entry_key),
                ));
            };
            resolved.push(entry.clone());
        }
        Ok(resolved)
    }

    pub(super) fn resolve_destination(
        &self,
        destination: Option<&ProjectBrowserEntryRef>,
    ) -> Result<ProjectEntryRef, ProjectControllerOutcome> {
        let Some(destination) = destination else {
            let Some(session) = self.session.as_ref() else {
                return Err(controller_error(
                    ProjectControllerErrorCode::Session(ProjectSessionErrorCode::NotFound),
                    "未打开项目",
                ));
            };
            return Ok(ProjectEntryRef::Project {
                id: session.manifest().project_id,
            });
        };
        let entry =
            self.resolve_entry_snapshot(destination, ProjectControllerErrorCode::StaleDestination)?;
        match entry.kind {
            ProjectEntryKind::ProjectRoot | ProjectEntryKind::Folder => Ok(entry.key),
            _ => Err(controller_error(
                ProjectControllerErrorCode::InvalidDestination,
                format!("{} 不是有效的项目目标目录", destination.entry_key),
            )),
        }
    }

    pub(super) fn next_clipboard_generation(&mut self) -> u64 {
        self.clipboard_generation = self.clipboard_generation.wrapping_add(1).max(1);
        self.clipboard_generation
    }

    pub(super) fn clear_clipboard(&mut self) {
        self.next_clipboard_generation();
        self.clipboard = None;
    }

    pub(super) fn clear_clipboard_if_generation(&mut self, generation: u64) {
        if self
            .clipboard
            .as_ref()
            .is_some_and(|clipboard| clipboard.generation == generation)
        {
            self.clear_clipboard();
        }
    }

    pub(super) fn unique_child_name(&self, parent: &str, stem: &str, extension: &str) -> String {
        let labels = self
            .model
            .items
            .iter()
            .filter(|item| item.parent_key.as_deref() == Some(parent))
            .map(|item| item.label.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        (1..=10_000)
            .map(|index| {
                if index == 1 {
                    format!("{stem}{extension}")
                } else {
                    format!("{stem} {index}{extension}")
                }
            })
            .find(|candidate| !labels.contains(candidate.as_str()))
            .unwrap_or_else(|| format!("{stem} 10001{extension}"))
    }

    pub(super) fn current_catalog(&self) -> Result<db::ResourceCatalog, String> {
        self.session
            .as_ref()
            .ok_or_else(|| "未打开项目".to_owned())?
            .current_catalog()
            .map_err(|error| error.to_string())
    }

    #[cfg(test)]
    pub(crate) fn history_state_for_test(&self) -> cell_project::ProjectHistoryState {
        self.session.as_ref().unwrap().history_state().unwrap()
    }

    // The toolbar falls back to disabled on a failed read. Tests need to
    // distinguish that failure from a genuinely empty active document history.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn document_history_for_test(&self) -> cell_project::ProjectHistoryState {
        let source = self.session.as_ref().unwrap();
        let documents = source.document_session().expect("document project");
        let (asset, _) = self.active_document().expect("active document");
        pollster::block_on(cell_project::retry_immutable_session_read(
            &cell_storage::OperationContext::default(),
            "read active document history",
            || async {
                let snapshot = documents.current_open_document(asset)?;
                documents.document_history(snapshot.baseline)
            },
        ))
        .unwrap()
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn document_state_for_test(&self) -> cell_project::ProjectDocumentSessionState {
        let source = self.session.as_ref().unwrap();
        let documents = source.document_session().expect("document project");
        pollster::block_on(cell_project::retry_immutable_session_read(
            &cell_storage::OperationContext::default(),
            "read document session state",
            || async { documents.state() },
        ))
        .unwrap()
    }

    #[cfg(test)]
    pub(crate) fn current_catalog_for_test(&self) -> Result<db::ResourceCatalog, String> {
        self.current_catalog()
    }

    #[cfg(test)]
    pub(crate) fn has_pending_recovery_for_test(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        {
            self.session_recovery.has_work()
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            false
        }
    }

    #[cfg(all(test, feature = "memory-authoring-test"))]
    pub(crate) fn hold_background_publication_for_test(&mut self, hold: bool) {
        self.session_recovery
            .hold_background_publication_for_test(hold);
    }

    /// Observe only the exact in-flight controller task queue in CPU regressions.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn set_project_task_completion_waker_for_test(&self, wake: eui_winit::HostWaker) {
        assert!(
            self.tasks.is_pending(),
            "bind the current controller task, not an idle host"
        );
        // Bind only this controller task host. Recent/session-save task hosts
        // have independent queues even when their worker threads share a name.
        self.tasks.set_completion_waker(Some(wake));
    }

    /// A deterministic first-writer barrier for real host interaction regressions.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn pause_writer_for_test(&mut self) -> std::sync::mpsc::Sender<()> {
        assert!(!self.tasks.is_pending());
        let (send, receive) = std::sync::mpsc::channel();
        let receive = Arc::new(std::sync::Mutex::new(Some(receive)));
        self.tasks = ProjectTaskHost::with_spawner(Arc::new(move |name, task| {
            let receive = receive.lock().unwrap().take();
            std::thread::Builder::new()
                .name(name.into())
                .spawn(move || {
                    if receive.is_none_or(|gate| gate.recv().is_ok()) {
                        task();
                    }
                })
                .map(|_| ())
        }));
        send
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn set_user_state_root_for_test(&mut self, root: std::path::PathBuf) {
        self.set_isolated_user_state_provider_for_test(root);
        self.recent_projects.enabled_for_test = true;
        self.refresh_recent_projects(None);
    }

    /// Isolate provider state without scheduling unrelated Recent reads.
    /// Fixtures testing Recent navigation use set_user_state_root_for_test instead.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn set_isolated_user_state_provider_for_test(&mut self, root: std::path::PathBuf) {
        let provider = DesktopProjectStoreProvider::with_user_state_root(root);
        crate::session_api::configure_product_provider(&provider)
            .expect("fresh dedicated test provider accepts product domains/template");
        self.provider = Some(Arc::new(provider));
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn set_product_user_state_provider_for_test(&mut self, root: std::path::PathBuf) {
        self.set_user_state_root_for_test(root);
    }
}
