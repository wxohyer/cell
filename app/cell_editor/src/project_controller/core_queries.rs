//! 项目控制器初始化、权限与写访问查询、运行源构建以及文档激活/打开/关闭。

use super::*;

impl ProjectController {
    /// Current editable Scene source for the formal frozen ApplicationRun preparation.
    /// This only reads the authoritative projection; it owns no second runtime read scheduler.
    pub(crate) fn scene_execution_source(&self) -> Result<Arc<SceneResourceSnapshot>, String> {
        self.current_scene_snapshot()
            .map_err(|error| error.status)?;
        if self.has_pending_author_operation() {
            return Err("请等待已提交的场景操作完成".into());
        }
        self.scene
            .snapshot
            .clone()
            .ok_or_else(|| "场景尚未就绪".into())
    }
    pub(crate) fn application_resource_cache(
        &self,
    ) -> Arc<editor_resources::resource_cache::ResourceCache> {
        self.resource_cache.clone()
    }

    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let provider: ProjectStoreProviderHandle = Arc::new(DesktopProjectStoreProvider::new());
            crate::session_api::configure_product_provider(provider.as_ref())
                .expect("fresh native provider accepts the formal product domain assembly");
            let mut controller = Self {
                package_export: None,
                package_import_cleanup: None,
                import_unknown: None,
                runtime_export: None,
                resource_cache: Arc::new(editor_resources::resource_cache::ResourceCache::new(
                    editor_resources::resource_cache::ResourceCacheLimits {
                        max_total_bytes: 1536 * 1024 * 1024,
                        ..Default::default()
                    },
                )),
                model: ProjectExplorerModel::default(),
                session: None,
                access_presentation: Default::default(),
                session_binding_generation: 0,
                saved_preview: None,
                open_preview_generation: 0,
                document_open_frame: None,
                document_directory: Default::default(),
                pending_document_history: None,
                document_recovery: Default::default(),
                function_package_stamp: Vec::new(),
                #[cfg(feature = "memory-authoring-test")]
                authoring_activation_retry: Default::default(),
                external_command_pending: false,
                recovery_pending: false,
                author_interaction_active: false,
                lifecycle: Default::default(),
                provider: Some(provider),
                recent_projects: Default::default(),
                tasks: ProjectTaskHost::new(),
                #[cfg(feature = "memory-authoring-test")]
                session_saves: ProjectTaskHost::new(),
                #[cfg(feature = "memory-authoring-test")]
                session_recovery: SessionRecoveryHost::default(),
                images: ImageControllerState::default(),
                asset_thumbnails: AssetThumbnailState::default(),
                material_previews: MaterialPreviewState::default(),
                author_material_previews: Default::default(),
                material_draft_previews: Default::default(),
                material_author: Default::default(),
                render_recipe_author: Default::default(),
                effect_author: Default::default(),
                recipe_previews: Default::default(),
                #[cfg(feature = "pathtrace")]
                recipe_traces: Default::default(),
                #[cfg(feature = "pathtrace")]
                model_traces: Default::default(),
                hdr_imports: Default::default(),
                model_previews: ModelPreviewState::default(),
                browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
                pending_layout_write: None,
                layout_write_completion: None,
                debug_breakpoints: Default::default(),
                browser_state_warnings: VecDeque::new(),
                browser_state_poll_pending: false,
                restored_browser_state: None,
                restored_scene_tool_state: None,
                browser_projection: BrowserProjection::Full,
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                active_document: None,
                author_surface_suspended: false,
                document_metadata: Vec::new(),
                document_revision: None,
                clipboard: None,
                clipboard_generation: 0,
                verified_author_revisions: VecDeque::new(),
                scene: SceneControllerState::default(),
                scene_import_cancel: None,
                ui_author: UiControllerState::default(),
                blueprint_author: BlueprintControllerState::default(),
                blueprint_capabilities: Default::default(),
                asset_creation: Default::default(),
            };
            controller.refresh_recent_projects(None);
            let _ = controller.apply_startup(DesktopProjectStartup::from_environment());
            controller
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut controller = Self {
                package_export: None,
                package_import_cleanup: None,
                import_unknown: None,
                runtime_export: None,
                resource_cache: Arc::new(editor_resources::resource_cache::ResourceCache::new(
                    editor_resources::resource_cache::ResourceCacheLimits {
                        max_total_bytes: 1536 * 1024 * 1024,
                        ..Default::default()
                    },
                )),
                model: ProjectExplorerModel::default(),
                session: None,
                access_presentation: Default::default(),
                session_binding_generation: 0,
                document_directory: Default::default(),
                pending_document_history: None,
                document_recovery: Default::default(),
                function_package_stamp: Vec::new(),
                #[cfg(feature = "memory-authoring-test")]
                authoring_activation_retry: Default::default(),
                external_command_pending: false,
                recovery_pending: false,
                author_interaction_active: false,
                lifecycle: Default::default(),
                provider: None,
                recent_projects: Default::default(),
                tasks: ProjectTaskHost::new(),
                #[cfg(feature = "memory-authoring-test")]
                session_saves: ProjectTaskHost::new(),
                #[cfg(feature = "memory-authoring-test")]
                session_recovery: SessionRecoveryHost::default(),
                images: ImageControllerState::default(),
                asset_thumbnails: AssetThumbnailState::default(),
                material_previews: MaterialPreviewState::default(),
                author_material_previews: Default::default(),
                material_draft_previews: Default::default(),
                material_author: Default::default(),
                render_recipe_author: Default::default(),
                effect_author: Default::default(),
                recipe_previews: Default::default(),
                #[cfg(feature = "pathtrace")]
                recipe_traces: Default::default(),
                #[cfg(feature = "pathtrace")]
                model_traces: Default::default(),
                hdr_imports: Default::default(),
                model_previews: ModelPreviewState::default(),
                browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
                pending_layout_write: None,
                layout_write_completion: None,
                debug_breakpoints: Default::default(),
                browser_state_warnings: VecDeque::new(),
                browser_state_poll_pending: false,
                restored_browser_state: None,
                restored_scene_tool_state: None,
                browser_projection: BrowserProjection::Full,
                web: WebProjectRuntime::new(),
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                active_document: None,
                author_surface_suspended: false,
                document_metadata: Vec::new(),
                document_revision: None,
                clipboard: None,
                clipboard_generation: 0,
                verified_author_revisions: VecDeque::new(),
                scene: SceneControllerState::default(),
                scene_import_cancel: None,
                ui_author: UiControllerState::default(),
                blueprint_author: BlueprintControllerState::default(),
                blueprint_capabilities: Default::default(),
                asset_creation: Default::default(),
            };
            controller.start_web_registry();
            controller
        }
    }

    pub fn model(&self) -> &ProjectExplorerModel {
        &self.model
    }

    pub fn update_browser_projection(&mut self, state: &ProjectBrowserState) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let Some(next) = BrowserProjection::from_state(state, session.manifest().project_id) else {
            return false;
        };
        if next == self.browser_projection {
            return false;
        }
        self.browser_projection = next;
        self.refresh();
        true
    }

    pub fn current_project_id(&self) -> Option<ProjectId> {
        self.session
            .as_ref()
            .map(|session| session.manifest().project_id)
    }

    pub fn has_open_project(&self) -> bool {
        self.session.is_some()
    }

    pub fn can_modify_project(&self) -> bool {
        !self.has_pending_operation() && self.project_write_access_for_presentation()
    }

    /// Presentation only while our resource reader owns the Session gate.
    /// Confirmed commands still recheck live access and Project authorization.
    pub(crate) fn project_write_access_for_presentation(&self) -> bool {
        if self.background_read_in_flight() {
            return self.session.as_ref().is_some_and(|current| {
                self.access_presentation
                    .borrow()
                    .as_ref()
                    .is_some_and(|cached| {
                        cached.binding_generation == self.session_binding_generation
                            && cached.source.upgrade().is_some_and(|source| {
                                ProjectSessionHandle::ptr_eq(&source, current)
                            })
                            && cached.writable
                    })
            });
        }
        self.has_project_write_access()
    }

    /// Access mode is independent of the temporary command-busy input gate.
    pub(crate) fn uses_document_import_limits(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.document_session().is_some())
    }

    pub fn has_project_write_access(&self) -> bool {
        let Some(session) = self.session.as_ref() else {
            self.access_presentation.borrow_mut().take();
            return false;
        };
        match session.access_mode() {
            Ok(mode) => {
                let writable = mode == ProjectAccessMode::Writable;
                *self.access_presentation.borrow_mut() = Some(ProjectAccessPresentation {
                    source: ProjectSessionHandle::downgrade(session),
                    binding_generation: self.session_binding_generation,
                    writable,
                });
                writable
            }
            Err(error) => {
                if error.code() != ProjectSessionErrorCode::Busy {
                    self.access_presentation.borrow_mut().take();
                }
                false
            }
        }
    }

    pub fn can_select_project(&self) -> bool {
        !self.tasks.is_pending() && !self.external_command_pending
    }

    pub fn can_open_project(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.can_select_project();
        #[cfg(target_arch = "wasm32")]
        return self.can_select_project() && !self.web.projects.is_empty();
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn project_service_ready(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return true;
        #[cfg(target_arch = "wasm32")]
        return self.provider.is_some();
    }

    /// Composition-root resolver lease, bound to the exact open session. Runtime
    /// hosts only receive the frozen result and never this mutation-capable port.
    pub(crate) fn application_run_source(
        &self,
    ) -> Result<(ProjectSessionHandle, cell_project::ProjectRevision, u64), String> {
        self.application_run_install_source()
            .map_err(|error| error.to_string())
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn recovery_ui_source(
        &self,
    ) -> Option<(ProjectId, ProjectSessionHandle, bool, u64)> {
        let session = self.session.clone()?;
        let readonly = session.access_mode().ok() != Some(ProjectAccessMode::Writable);
        Some((
            session.manifest().project_id,
            session,
            readonly,
            self.session_binding_generation,
        ))
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    pub(crate) fn poll_async_without_publication(&mut self) -> Option<ProjectControllerOutcome> {
        self.poll_async()
    }
    #[cfg(all(test, not(feature = "memory-authoring-test")))]
    pub(crate) fn hold_background_publication_for_test(&mut self, _hold: bool) {}
    pub(crate) fn set_author_interaction_active(&mut self, active: bool) {
        self.author_interaction_active = active;
    }
    pub(crate) fn set_recovery_pending(&mut self, pending: bool) {
        self.recovery_pending = pending;
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn register_restored_session(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        report: &cell_project::session_recovery::RecoveryRestoreReport,
    ) -> Result<(), String> {
        let current = self
            .session
            .as_ref()
            .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
        self.session_recovery.restored(project, session, report)?;
        if current {
            self.activate_production_authoring()
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn install_recovered_projection(
        &mut self,
        project: ProjectId,
        session: &ProjectSessionHandle,
        generation: u64,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(project)
            || self.session_binding_generation != generation
            || self
                .session
                .as_ref()
                .is_none_or(|current| !ProjectSessionHandle::ptr_eq(current, session))
        {
            return outcome("原项目的未保存修改已恢复");
        }
        self.recovery_pending = false;
        self.retire_session_lifecycle_projections();
        self.refresh();
        ProjectControllerOutcome {
            status: "未保存修改已恢复；请检查并保存项目".into(),
            model_changed: true,
            ..Default::default()
        }
    }
    /// QA observation only: every original source worker/receipt is drained before capture export.
    #[cfg(feature = "read-scale-benchmark")]
    pub(crate) fn read_scale_capture_quiescent(&self) -> bool {
        !self.has_pending_operation()
            && !self.has_pending_author_operation()
            && !self.has_pending_publication()
            && !self.session_recovery.has_pending_io()
    }

    pub(crate) fn application_session_generation(&self) -> u64 {
        self.session_binding_generation
    }
    pub(crate) fn function_package_stamp(&self) -> &[(AssetId, String)] {
        &self.function_package_stamp
    }
    pub(crate) fn application_source_is_current(
        &self,
        source: &ProjectSessionHandle,
        generation: u64,
    ) -> bool {
        self.session_binding_generation == generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, source))
    }
    /// Clone the existing session only for a paced, readonly availability probe.
    /// Its future completion is never a freeze or execution authorization.
    pub(crate) fn application_authorization_retry_source(
        &self,
        project: ProjectId,
        generation: u64,
    ) -> Option<ProjectSessionHandle> {
        (self.session_binding_generation == generation
            && self.current_project_id() == Some(project))
        .then(|| self.session.clone())
        .flatten()
    }
    /// Typed install preflight over the already open unique session.
    pub(crate) fn application_run_install_source(
        &self,
    ) -> Result<(ProjectSessionHandle, cell_project::ProjectRevision, u64), ProjectSessionPortError>
    {
        if self.has_pending_author_operation() {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "install run",
                "作者操作正在进行，请等待确切回执后运行",
            ));
        }
        let session = self.session.clone().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::NotFound,
                "install run",
                "请先打开项目",
            )
        })?;
        if Some(session.manifest().project_id) != self.current_project_id() {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "install run",
                "运行项目会话已变化",
            ));
        }
        let revision = session.current_project_revision()?;
        Ok((session, revision, self.session_binding_generation))
    }
    pub(super) fn session_save_pending(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        {
            self.session_saves.is_pending()
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            false
        }
    }
    /// Publication is independent of author admission. Awaiters must drain this
    /// lane, but subsequent scalar edits must not be blocked by it.
    pub(crate) fn has_pending_publication(&self) -> bool {
        self.session_save_pending()
    }
    #[cfg(all(feature = "memory-authoring-test", not(target_arch = "wasm32")))]
    pub(super) fn dispatch_session_save<Factory, F>(
        &mut self,
        factory: Factory,
        status: String,
    ) -> ProjectControllerOutcome
    where
        Factory: FnOnce() -> F + Send + 'static,
        F: std::future::Future<Output = ProjectTaskEvent> + 'static,
    {
        if let Some(outcome) = self.queued_effect_save_denial() {
            return outcome;
        }
        match self.session_saves.dispatch(factory) {
            Ok(ProjectTaskDispatch::Pending) => outcome(status),
            Ok(ProjectTaskDispatch::Busy) => outcome("保存正在进行；后续修改仍可编辑"),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        }
    }
    #[cfg(all(feature = "memory-authoring-test", target_arch = "wasm32"))]
    pub(super) fn dispatch_session_save<Factory, F>(
        &mut self,
        factory: Factory,
        status: String,
    ) -> ProjectControllerOutcome
    where
        Factory: FnOnce() -> F + 'static,
        F: std::future::Future<Output = ProjectTaskEvent> + 'static,
    {
        if let Some(outcome) = self.queued_effect_save_denial() {
            return outcome;
        }
        match self.session_saves.dispatch(factory) {
            Ok(ProjectTaskDispatch::Pending) => outcome(status),
            Ok(ProjectTaskDispatch::Busy) => outcome("保存正在进行；后续修改仍可编辑"),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        }
    }
    pub fn has_pending_operation(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_error.is_some() || self.scene.deferred_snapshot.is_some() {
            return true;
        }
        self.project_transaction_pending() || self.local_pending_operation()
    }

    /// Active transaction gates shared by public commands and admitted writes.
    /// Queues and disposable author reads must not block their own dispatch.
    pub(super) fn project_transaction_pending(&self) -> bool {
        self.pending_document_history.is_some()
            || self.external_command_pending
            || self.recovery_pending
            || self.package_import_cleanup.is_some()
            || self.import_unknown.is_some()
    }

    /// Only the explicitly tagged Scene residency read is disposable here. Every other root
    /// task (including unknown command results) still blocks a new execution baseline.
    pub fn has_pending_author_operation(&self) -> bool {
        self.external_command_pending || self.has_pending_author_operation_without_external()
    }

    /// Local author/recovery work excluding the automation engine's own
    /// outstanding receipt flag. Classification must not temporarily mutate the
    /// Controller to ignore that flag; every other author gate remains intact.
    pub fn has_pending_author_operation_without_external(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_error.is_some() || self.scene.deferred_snapshot.is_some() {
            return true;
        }
        self.pending_document_history.is_some()
            || self.recovery_pending
            || self.package_import_cleanup.is_some()
            || self.import_unknown.is_some()
            || self.author_read_requested()
            || self.material_author_queued()
            || self.render_recipe_author_queued()
            || self.effect_author_queued()
            || self.blueprint_author_queued()
            || self.scene.queued_edit.is_some()
            || (self.tasks.is_pending() && !self.scene.pending_payload)
    }

    /// Runtime has its own task host, but shares the Session's exclusive resource-read gate.
    /// Let cancelled/previous editor readers drain before starting the next runtime batch.
    #[cfg(test)]
    pub fn set_scene_payload_loading_suspended(&mut self, suspended: bool) {
        self.scene.payload_loading_suspended = suspended;
    }

    pub fn needs_background_poll(&self) -> bool {
        if self.recent_projects.is_pending() {
            return true;
        }
        if self.document_recovery.needs_poll() || self.document_directory.needs_poll() {
            return true;
        }
        #[cfg(feature = "pathtrace")]
        if self.recipe_traces.is_pending() || self.model_traces.is_pending() {
            return true;
        }
        #[cfg(feature = "memory-authoring-test")]
        let recovery_pending = self.session_recovery.has_work();
        #[cfg(not(feature = "memory-authoring-test"))]
        let recovery_pending = false;
        #[cfg(feature = "memory-authoring-test")]
        let activation_retry =
            self.authoring_activation_retry_pending() || self.scene.deferred_snapshot.is_some();
        #[cfg(not(feature = "memory-authoring-test"))]
        let activation_retry = false;
        self.tasks.is_pending()
            || self
                .import_unknown
                .as_ref()
                .is_some_and(|unknown| unknown.has_work())
            || self.runtime_export_work_pending()
            || self.package_export.is_some()
            || self
                .package_import_cleanup
                .as_ref()
                .is_some_and(|cleanup| cleanup.has_work())
            || activation_retry
            || self.session_save_pending()
            || self.material_author_read_requested()
            || self.render_recipe_author_read_requested()
            || self.effect_author_read_requested()
            || self.material_author_queued()
            || self.render_recipe_author_queued()
            || self.effect_author_queued()
            || self.blueprint_author_queued()
            || recovery_pending
            || self.scene.queued_edit.is_some()
            || self.images.is_pending()
            || self.asset_thumbnails.needs_background_poll()
            || self.author_material_previews.needs_background_poll()
            || self.material_draft_previews.is_pending()
            || self.material_previews.is_pending()
            || self.model_previews.is_pending()
            || self.recipe_previews.is_pending()
            || self.scene.refresh_requested
            || (self.scene.load_plan.is_some() && !self.scene.payload_loading_suspended)
            || self.ui_refresh_needed()
            || self.blueprint_refresh_needed()
            || !self.browser_state_writer.is_idle()
            || self.breakpoint_background_pending()
            || self.blueprint_capabilities.needs_poll()
            || self.asset_creation.needs_poll()
            || !self.browser_state_warnings.is_empty()
            || self.browser_state_poll_pending
    }

    #[cfg(target_arch = "wasm32")]
    pub fn web_projects(&self) -> &[ProjectStoreRecord] {
        &self.web.projects
    }

    pub fn can_undo(&self) -> bool {
        if let Some(history) = self.active_document_history() {
            return history.can_undo;
        }
        self.model.can_undo
    }

    pub fn can_redo(&self) -> bool {
        if let Some(history) = self.active_document_history() {
            return history.can_redo;
        }
        self.model.can_redo
    }

    pub fn can_paste(&self) -> bool {
        self.clipboard.is_some()
            && self.session.as_ref().is_some_and(|session| {
                session
                    .access_mode()
                    .is_ok_and(|mode| mode == ProjectAccessMode::Writable)
            })
    }

    pub fn active_editor_status(&self) -> String {
        let descriptor = self.editor_registry.descriptor(self.active_editor);
        format!("{} · {}", descriptor.title, descriptor.summary)
    }

    pub fn activate_editor(&mut self, command: &str) -> ProjectControllerOutcome {
        let editor = match command {
            "editor-blueprint" => EditorKind::Blueprint,
            "editor-ui" => EditorKind::Ui,
            "editor-scene" => EditorKind::Scene,
            "editor-prefab" => EditorKind::Prefab,
            _ => return outcome(format!("未知编辑器命令 {command}")),
        };
        if self.active_editor != editor || self.author_surface_suspended {
            self.author_surface_suspended = false;
            self.invalidate_blueprint_work();
            self.active_editor = editor;
            self.active_document = match editor {
                EditorKind::Scene | EditorKind::Prefab => self.scene.asset.and_then(|asset| {
                    self.document_metadata
                        .iter()
                        .any(|(id, _, kind)| *id == asset && *kind == editor)
                        .then_some((asset, editor))
                }),
                EditorKind::Ui => self.ui_author.asset.map(|asset| (asset, editor)),
                _ => None,
            };
            if matches!(editor, EditorKind::Scene | EditorKind::Prefab) {
                let reusable = self.scene.asset.is_some_and(|asset| {
                    self.scene.snapshot.as_ref().is_some_and(|snapshot| {
                        self.session
                            .as_ref()
                            .and_then(|session| session.current_explorer_snapshot().ok())
                            .is_some_and(|current| {
                                snapshot.project == current.project_id
                                    && snapshot.scene_asset == asset
                                    && snapshot.project_revision.value() == current.generation
                            })
                    })
                });
                if !reusable {
                    self.invalidate_scene_snapshot();
                    self.start_scene_refresh();
                }
            } else if editor == EditorKind::Ui {
                self.invalidate_ui_snapshot();
                self.start_ui_refresh();
            } else if editor == EditorKind::Blueprint {
                self.start_blueprint_refresh();
            }
        }
        outcome(self.active_editor_status())
    }

    pub fn scene_editor_active(&self) -> bool {
        !self.author_surface_suspended
            && matches!(self.active_editor, EditorKind::Scene | EditorKind::Prefab)
    }

    pub fn active_scene_asset(&self) -> Option<AssetId> {
        if !self.scene_editor_active() {
            return None;
        }
        let (asset, kind) = self.active_document?;
        // 共用空间缓存不代表当前作者目标；切换编辑器种类后不能借用上一文档。
        (kind == self.active_editor
            && matches!(kind, EditorKind::Scene | EditorKind::Prefab)
            && self.scene.asset == Some(asset))
        .then_some(asset)
    }

    /// Use the already-authorized document catalog for imported material slot labels.
    pub(crate) fn preview_asset_name(&self, asset: AssetId) -> Option<&str> {
        self.document_metadata
            .iter()
            .find(|(id, _, _)| *id == asset)
            .map(|(_, title, _)| title.as_str())
    }

    /// Document tabs use their authorized source independently of Browser paging.
    pub fn document_catalog(&self) -> Result<Vec<(AssetId, String, EditorKind)>, String> {
        if self.session.is_none() {
            return Err("未打开项目".into());
        }
        Ok(self.document_metadata.clone())
    }

    pub fn open_document(
        &mut self,
        project: ProjectId,
        asset: AssetId,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(project) {
            return outcome("项目已改变，忽略旧场景标签");
        }
        self.open_asset(
            &browser_entry(PROJECT_BROWSER_SOURCE_ID, asset.to_string()),
            self.document_metadata
                .iter()
                .find(|(id, _, _)| *id == asset)
                .is_none_or(|(_, _, kind)| {
                    !matches!(
                        kind,
                        EditorKind::Asset
                            | EditorKind::Model
                            | EditorKind::Effect
                            | EditorKind::Prefab
                    )
                })
                || self.image_document_is_pinned(asset),
        )
    }

    pub fn active_document(&self) -> Option<(AssetId, EditorKind)> {
        self.active_document
    }

    /// Retire author input ownership while a non-asset Workbench page is active.
    /// Retain document snapshots, resource residency and dispatch guards: a confirmed
    /// write already preparing on a worker must still complete and deliver its receipt.
    pub(crate) fn suspend_author_surface(&mut self) {
        self.author_surface_suspended = true;
        self.active_document = None;
    }

    pub(crate) fn author_surface_suspended(&self) -> bool {
        self.author_surface_suspended
    }

    pub fn document_for_entry(&self, source: &str, key: &str) -> Option<(AssetId, EditorKind)> {
        let ProjectEntryRef::Asset { id } = self.resolve_entry(&browser_entry(source, key)).ok()?
        else {
            return None;
        };
        self.document_catalog()
            .ok()?
            .into_iter()
            .find(|(asset, _, _)| *asset == id)
            .map(|(id, _, kind)| (id, kind))
    }

    pub fn close_document(&mut self, asset: AssetId) {
        self.forget_image_document(asset);
        self.forget_material_preview(asset);
        self.forget_model_preview(asset);
        if self.active_document.is_some_and(|(id, _)| id == asset) {
            self.invalidate_blueprint_work();
            self.active_document = None;
        }
        if self.ui_author.asset == Some(asset) {
            self.reset_ui_state();
        }

        if self.scene.asset == Some(asset) {
            self.scene.asset = None;
            self.scene.selection.clear();
            self.scene.snapshot = None;
            self.invalidate_scene_snapshot();
        }
        self.scene.cached_snapshots.remove(&asset);
        self.scene.cached_load_plans.remove(&asset);
        self.resource_cache.clear_unused();
    }
}
