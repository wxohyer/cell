//! 全局命令上下文与执行、快捷导航、Web 项目弹窗、字体失败回退及导出文件轮询。

use super::*;
use blueprint_editor_frontend::debugger::DebuggerIntent;

impl CellEditor {
    pub(super) fn handle_project_activity_action(&mut self, kind: UiActionKind) -> bool {
        match kind {
            UiActionKind::SelectionChanged | UiActionKind::Expanded => {
                self.focus_project_browser_inspector();
                self.request_project_browser_focus();
                true
            }
            UiActionKind::Collapsed if self.inspector_owner == InspectorOwner::Editor => {
                if let Some((region, _, _)) = self.tool_view_owner("project") {
                    self.with_workbench_mut(|workbench| {
                        workbench.set_region_visible(region, true);
                    });
                }
                self.focus_project_browser_inspector();
                self.request_project_browser_focus();
                true
            }
            _ => false,
        }
    }

    pub(super) fn project_browser_project_owner_visible(&self) -> bool {
        self.project_browser_surface_visible()
            && matches!(&self.inspector_owner, InspectorOwner::Project(entry) if entry.source_id == "project")
    }

    pub(super) fn project_browser_surface_visible(&self) -> bool {
        let Some((region, host_id, container)) = self.tool_view_owner("project") else {
            return false;
        };
        let scene = self.declarative.runtime().scene();
        let visible = scene
            .with_widget(self.ids.workbench, |widget| {
                let state = widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .layout_state();
                if state.panel_maximized {
                    return region == WorkbenchRegion::Panel;
                }
                match region {
                    WorkbenchRegion::PrimarySideBar => state.primary_side_bar_visible,
                    WorkbenchRegion::SecondarySideBar => state.secondary_side_bar_visible,
                    WorkbenchRegion::Panel => state.panel_visible,
                    _ => false,
                }
            })
            .unwrap_or(false);
        visible
            && scene
                .with_widget(host_id, |widget| {
                    let host = widget
                        .as_any()
                        .downcast_ref::<eui_components::SideBarHost>()
                        .unwrap();
                    host.active_key() == Some(container.as_str())
                        && host.view_expanded(&container, "project") == Some(true)
                })
                .unwrap_or(false)
    }

    pub(super) fn project_browser_write_context_active(&self) -> bool {
        if !self.project_browser_project_owner_visible() {
            return false;
        }
        let scene = self.declarative.runtime().scene();
        let focused = scene.focused_widget();
        scene
            .with_widget(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                [
                    browser.asset_view_id(),
                    browser.source_tree_id(),
                    browser.rename_input_id(),
                ]
                .into_iter()
                .any(|id| focused == Some(id))
            })
            .unwrap_or(false)
    }

    // The browser can own focus with no selection (including after deletion).
    // Inspector selection is therefore not a reliable undo target.
    fn browser_history(&self, command: CellEditorCommand) -> Option<Option<String>> {
        if !matches!(command, CellEditorCommand::Undo | CellEditorCommand::Redo)
            || !self.project_browser_surface_visible()
        {
            return None;
        }
        let scene = self.declarative.runtime().scene();
        let focus = scene.focused_widget()?;
        let browser_focused = scene
            .with_widget(self.ids.project_browser, |w| {
                let browser = w.as_any().downcast_ref::<ProjectBrowser>().unwrap();
                [
                    browser.asset_view_id(),
                    browser.source_tree_id(),
                    self.ids.project_browser,
                ]
                .contains(&focus)
            })
            .unwrap_or(false);
        if !browser_focused {
            return None;
        }
        let history = self.project_controller.resource_history()?;
        Some(if command == CellEditorCommand::Undo {
            history.undo
        } else {
            history.redo
        })
    }

    pub(super) fn history_command_title(&self, command: CellEditorCommand) -> String {
        match self.browser_history(command) {
            Some(Some(label)) => format!(
                "{}「{}」",
                command.title(),
                label.chars().take(60).collect::<String>()
            ),
            Some(None) => format!("{}资源操作", command.title()),
            None => command.title().to_owned(),
        }
    }

    pub(super) fn project_browser_shortcut_action(
        &mut self,
        shortcut: ProjectBrowserShortcut,
    ) -> Option<ProjectBrowserAction> {
        if !self.project_browser_write_context_active() {
            return None;
        }
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                match shortcut {
                    ProjectBrowserShortcut::Rename => browser.begin_selected_rename_action(),
                    ProjectBrowserShortcut::Duplicate => browser.selected_duplicate_action(),
                    ProjectBrowserShortcut::Delete => browser.request_selected_delete_action(),
                }
            })
            .flatten()
    }

    pub(super) fn open_audio_import_picker(&mut self, target: Option<&ProjectBrowserEntryRef>) {
        match self.project_controller.audio_import_target(target) {
            Ok((project, destination)) => {
                if self.audio_picker.pick(
                    project,
                    destination,
                    self.project_controller.uses_document_import_limits(),
                ) {
                    self.audio_import_generation =
                        Some(self.project_controller.application_session_generation());
                }
            }
            Err(outcome) => self.apply_project_outcome(outcome),
        }
    }

    pub(super) fn open_resource_import_picker(
        &mut self,
        destination: Option<&ProjectBrowserEntryRef>,
    ) {
        if self.package_picker.is_pending()
            || self.project_switch_pending()
            || self.effect_alias_import.is_some()
        {
            return;
        }
        match self
            .project_controller
            .resolve_resource_import_target(destination)
        {
            Ok((project, destination, revision)) => {
                let generation = self.project_controller.application_session_generation();
                self.package_picker
                    .pick_resources(crate::resource_package_picker::ImportTarget {
                        project,
                        destination,
                        revision,
                        generation,
                        document_limits: self.project_controller.uses_document_import_limits(),
                    });
            }
            Err(outcome) => self.apply_project_outcome(outcome),
        }
    }

    pub(super) fn command_context(&self) -> CellEditorCommandContext {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                let source_id = browser
                    .selected_entry()
                    .map(|entry| entry.source_id.clone())
                    .or_else(|| {
                        browser
                            .current_location()
                            .map(|location| location.source_id.clone())
                    });
                let mut selected_entries = browser.selected_entries().to_vec();
                if selected_entries.is_empty() {
                    selected_entries.extend(browser.selected_entry().cloned());
                }
                let destination = source_id.and_then(|source_id| {
                    browser
                        .selected_creation_parent_key()
                        .map(|entry_key| ProjectBrowserEntryRef {
                            source_id,
                            entry_key,
                        })
                });
                CellEditorCommandContext {
                    selected_entries,
                    destination,
                    ..CellEditorCommandContext::default()
                }
            })
            .unwrap_or_default()
    }

    pub(super) fn execute_command_id(&mut self, id: &str) -> bool {
        if id.starts_with("trash.") {
            return self.execute_trash_command(id);
        }
        if id.starts_with("file.recent.") {
            return self.open_recent_project(id);
        }
        if matches!(
            self.commands.resolve(id),
            Some(
                CellEditorCommand::OpenProject
                    | CellEditorCommand::NewProject
                    | CellEditorCommand::ImportProject
            )
        ) {
            self.pending_recent_project = None;
            self.pending_settings_navigation = None;
        }
        self.execute_navigation_continuation(id)
    }

    pub(super) fn execute_navigation_continuation(&mut self, id: &str) -> bool {
        let Some(command) = self.commands.resolve(id) else {
            return false;
        };

        if self.ui_behavior_test_active()
            && !matches!(
                command,
                CellEditorCommand::StopProject
                    | CellEditorCommand::PauseProject
                    | CellEditorCommand::ResumeProject
                    | CellEditorCommand::OutputConsole
            )
        {
            return false;
        }
        if self.handle_settings_command(command) {
            return true;
        }
        if let Some(result) = self.handle_explicit_run_command(command) {
            self.report_application_command_result(result);
            return true;
        }
        if matches!(
            command,
            CellEditorCommand::RunProject
                | CellEditorCommand::DebugProject
                | CellEditorCommand::PauseProject
                | CellEditorCommand::ResumeProject
                | CellEditorCommand::StopProject
        ) {
            let result = match command {
                CellEditorCommand::RunProject => self.start_application_run(),
                CellEditorCommand::DebugProject => {
                    self.execute_titlebar_debugger_intent(DebuggerIntent::StartProject)
                }
                CellEditorCommand::PauseProject => self.pause_application_run(),
                CellEditorCommand::ResumeProject => self.continue_from_titlebar(),
                CellEditorCommand::StopProject => {
                    self.stop_application_run();
                    Ok(())
                }
                _ => unreachable!(),
            };
            self.report_application_command_result(result);
            return true;
        }

        if self.application_input_owned()
            && (basic_edit::is_basic(command)
                || matches!(command, CellEditorCommand::Undo | CellEditorCommand::Redo))
        {
            return false;
        }
        if basic_edit::is_basic(command) && self.queue_basic_menu(command) {
            return true;
        }
        if matches!(
            command,
            CellEditorCommand::OpenProject | CellEditorCommand::NewProject
        ) && !self.project_navigation_ready()
        {
            self.pending_recent_project = None;
            return true;
        }
        #[allow(unused_mut)]
        let mut context = self.command_context();
        if command == CellEditorCommand::OpenProject {
            if let Some((generation, selection)) = self.pending_recent_project.take() {
                if generation != self.project_controller.application_session_generation() {
                    return false;
                }
                context.open_project = Some(selection);
            }
        } else if matches!(
            command,
            CellEditorCommand::NewProject | CellEditorCommand::ImportProject
        ) {
            self.pending_recent_project = None;
        }
        if !self.command_enabled(command, &context) {
            return false;
        }
        if let Some(label) = self.browser_history(command) {
            let Some(action) = label else {
                return false;
            };
            let history = if command == CellEditorCommand::Undo {
                cell_project::ProjectCommand::Undo
            } else {
                cell_project::ProjectCommand::Redo
            };
            let outcome = self
                .project_controller
                .execute_resource_action(history, format!("{}「{action}」", command.title()));
            self.apply_project_outcome(outcome);
            return true;
        }
        #[allow(unused_mut)]
        let mut execution =
            self.commands
                .execute(command, context.clone(), &mut self.project_controller);
        if execution == CellEditorCommandExecution::OpenFunctionLibraries {
            self.function_catalog_retries = 0;
            self.capture_function_rebind_target();
            self.function_libraries.show();
            if let Err(error) = self.refresh_function_catalog() {
                self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
            }
            return true;
        }
        if execution == CellEditorCommandExecution::NeedsFunctionPackageSelection {
            let target = self
                .project_controller
                .image_import_target(context.destination.as_ref());
            match target {
                Ok((project, destination)) => {
                    match self.project_controller.application_run_source() {
                        Ok((_, revision, _)) => {
                            self.function_package_picker
                                .pick(project, destination, revision)
                        }
                        Err(error) => {
                            self.with_workbench_mut(|workbench| {
                                workbench.chrome_mut().status_left = error
                            });
                        }
                    }
                }
                Err(error) => self.apply_project_outcome(error),
            }
            return true;
        }
        if execution == CellEditorCommandExecution::NeedsProjectSettings {
            if let Err(error) = self.open_project_settings() {
                self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
            }
            return true;
        }
        if execution == CellEditorCommandExecution::NeedsProjectImport {
            #[cfg(target_arch = "wasm32")]
            match self.project_import_picker.pick() {
                Ok(()) => self.show_scene_import_message(
                    "请在导入对话框中选择项目目录",
                    eui::MessageKind::Info,
                    true,
                ),
                Err(error) => self.show_scene_import_message(error, eui::MessageKind::Error, true),
            }
            return true;
        }
        if execution == CellEditorCommandExecution::NeedsAudioSelection {
            self.open_audio_import_picker(context.destination.as_ref());
            return true;
        }
        if execution == CellEditorCommandExecution::NeedsResourceSelection {
            self.open_resource_import_picker(context.destination.as_ref());
            return true;
        }
        if matches!(
            execution,
            CellEditorCommandExecution::NeedsImageSelection
                | CellEditorCommandExecution::NeedsHdrTextureSelection
                | CellEditorCommandExecution::NeedsGaussianSelection
                | CellEditorCommandExecution::NeedsGlbSelection
        ) {
            match self
                .project_controller
                .image_import_target(context.destination.as_ref())
            {
                Ok((project, destination)) => {
                    if matches!(execution, CellEditorCommandExecution::NeedsGlbSelection) {
                        if self.scene_gltf_picker.pick_into(project, Some(destination)) {
                            self.show_scene_import_message(
                                "正在选择 glTF / GLB 模型…",
                                eui::MessageKind::Info,
                                true,
                            );
                        }
                    } else if matches!(
                        execution,
                        CellEditorCommandExecution::NeedsGaussianSelection
                    ) {
                        self.gaussian_picker.pick(
                            project,
                            destination,
                            self.project_controller.uses_document_import_limits(),
                        );
                    } else if matches!(
                        execution,
                        CellEditorCommandExecution::NeedsHdrTextureSelection
                    ) {
                        self.hdr_texture_picker.pick(project, destination, false);
                    } else {
                        self.image_picker.pick(
                            project,
                            destination,
                            self.project_controller.uses_document_import_limits(),
                        );
                    }
                }
                Err(outcome) => self.apply_project_outcome(outcome),
            }
            return true;
        }
        if let CellEditorCommandExecution::NeedsProjectSelection(purpose) = execution {
            #[cfg(target_arch = "wasm32")]
            {
                self.open_web_project_dialog(purpose);
                return true;
            }
            #[cfg(not(target_arch = "wasm32"))]
            match if command == CellEditorCommand::ReopenHdrReadOnly {
                self.project_picker.pick_hdr_recovery_readonly()
            } else {
                self.project_picker.pick(purpose)
            } {
                ProjectSelectionResult::Selected(selection) => {
                    context = self.command_context();
                    match purpose {
                        ProjectSelectionPurpose::Create => context.new_project = Some(selection),
                        ProjectSelectionPurpose::Open => context.open_project = Some(selection),
                        ProjectSelectionPurpose::SaveAs => {
                            context.save_project_as = Some(selection)
                        }
                    }
                    execution =
                        self.commands
                            .execute(command, context, &mut self.project_controller);
                }
                ProjectSelectionResult::Cancelled => {
                    execution = CellEditorCommandExecution::Completed(ProjectControllerOutcome {
                        status: match purpose {
                            ProjectSelectionPurpose::Create => "已取消创建项目",
                            ProjectSelectionPurpose::Open => "已取消打开项目",
                            ProjectSelectionPurpose::SaveAs => "已取消另存为项目",
                        }
                        .into(),
                        ..ProjectControllerOutcome::default()
                    });
                }
                ProjectSelectionResult::Unsupported(message) => {
                    execution = CellEditorCommandExecution::Completed(ProjectControllerOutcome {
                        status: message,
                        ..ProjectControllerOutcome::default()
                    });
                }
            }
        }
        if execution == CellEditorCommandExecution::ToggleBlueprintMaximize {
            self.toggle_blueprint_maximize();
            return true;
        }
        if execution == CellEditorCommandExecution::ToggleOutputConsole {
            self.toggle_output_console();
            return true;
        }
        if execution == CellEditorCommandExecution::OpenStartPage {
            self.open_start_page();
            return true;
        }
        if execution == CellEditorCommandExecution::OpenFunctions {
            self.show_declaration_editor(blueprint_functions::MemberPage::Functions);
            return true;
        }
        if execution == CellEditorCommandExecution::OpenVariables {
            self.show_declaration_editor(blueprint_functions::MemberPage::Variables);
            return true;
        }
        if execution == CellEditorCommandExecution::OpenParticleHierarchy {
            return self.show_particle_hierarchy();
        }
        if let CellEditorCommandExecution::OpenHierarchy(kind) = execution {
            self.show_hierarchy(kind);
            self.refresh_scene_ui();
            return true;
        }
        let CellEditorCommandExecution::Completed(outcome) = execution else {
            unreachable!("project path picker must resolve or cancel the command")
        };
        self.apply_project_outcome(outcome);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        self.wait_for_project_task_for_test();
        true
    }

    pub(super) fn command_enabled(
        &self,
        command: CellEditorCommand,
        context: &CellEditorCommandContext,
    ) -> bool {
        self.command_enabled_with_run_gate(command, context, &std::cell::OnceCell::new())
    }

    pub(super) fn command_enabled_with_run_gate(
        &self,
        command: CellEditorCommand,
        context: &CellEditorCommandContext,
        run_gate: &std::cell::OnceCell<bool>,
    ) -> bool {
        if self.project_switch_pending()
            && matches!(
                command,
                CellEditorCommand::OpenProject
                    | CellEditorCommand::NewProject
                    | CellEditorCommand::ImportProject
                    | CellEditorCommand::SaveProject
                    | CellEditorCommand::SaveProjectAs
            )
        {
            return false;
        }
        if self.ui_behavior_test_active()
            && !matches!(
                command,
                CellEditorCommand::StopProject
                    | CellEditorCommand::PauseProject
                    | CellEditorCommand::ResumeProject
                    | CellEditorCommand::OutputConsole
                    | CellEditorCommand::ManageFunctionLibraries
            )
        {
            return false;
        }
        if command == CellEditorCommand::ParticleHierarchy {
            return self.particle_scope_asset().is_some();
        }
        if matches!(
            command,
            CellEditorCommand::ExportSavedNativeRun | CellEditorCommand::ExportSavedWebRun
        ) && self.package_picker.is_pending()
        {
            return false;
        }
        if command == CellEditorCommand::SaveProject && self.settings_tab_active() {
            return self.project_settings.save_available()
                && self.project_controller.can_modify_project();
        }
        if let Some(action) = self.browser_history(command) {
            return action.is_some()
                && self.project_controller.can_modify_project()
                && !self.application_input_owned()
                && !self.text_editor_focused();
        }
        if self.author_surface_is_blueprint() {
            // SaveProject uses the shared project gate below. A graph's capability
            // snapshot only governs actions scoped to that graph and its history.
            let operation = match command {
                CellEditorCommand::Undo => Some("project.undo"),
                CellEditorCommand::Redo => Some("project.redo"),
                _ => None,
            };
            // Undo can remove the owning attachment. Its document history still
            // exists and can redo the change without a graph capability lease.
            let owner_history_without_graph =
                matches!(command, CellEditorCommand::Undo | CellEditorCommand::Redo)
                    && matches!(
                        self.project_controller.active_document(),
                        Some((
                            _,
                            EditorKind::Ui
                                | EditorKind::Scene
                                | EditorKind::Prefab
                                | EditorKind::Effect,
                        ))
                    )
                    && self.project_controller.blueprint_snapshot().is_none()
                    && self.project_controller.can_modify_project();
            if !owner_history_without_graph
                && operation.is_some_and(|op| self.blueprint_views.operation_reason(op).is_some())
            {
                return false;
            }
            if basic_edit::is_basic(command)
                && !self.text_editor_focused()
                && self.blueprint_basic_target_active()
            {
                return self.basic_command_enabled(command);
            }
        }
        if let Some(enabled) = self.explicit_run_command_enabled_with_gate(command, run_gate) {
            return enabled;
        }
        #[cfg(target_arch = "wasm32")]
        if self.project_import_picker.is_pending() {
            return false;
        }

        if matches!(
            command,
            CellEditorCommand::RunProject
                | CellEditorCommand::DebugProject
                | CellEditorCommand::PauseProject
                | CellEditorCommand::ResumeProject
                | CellEditorCommand::StopProject
        ) {
            let shared = self.application_run_ui.shared.borrow();
            return match command {
                CellEditorCommand::RunProject | CellEditorCommand::DebugProject => {
                    self.project_controller.current_project_id().is_some()
                        && !self.application_run_ui.running()
                        && !self.application_run_ui.tasks.is_pending()
                }
                CellEditorCommand::PauseProject => shared.as_ref().is_some_and(|live| {
                    live.run.observe().state == cell_runtime::RunState::Running
                }),
                CellEditorCommand::ResumeProject => shared
                    .as_ref()
                    .is_some_and(|live| live.run.observe().state == cell_runtime::RunState::Paused),
                CellEditorCommand::StopProject => {
                    self.application_run_ui.preparing.is_some() || shared.is_some()
                }
                _ => false,
            };
        }
        if self.application_input_owned()
            && (basic_edit::is_basic(command)
                || matches!(command, CellEditorCommand::Undo | CellEditorCommand::Redo))
        {
            return false;
        }
        if basic_edit::is_basic(command) && self.basic_command_enabled(command) {
            return true;
        }
        if command == CellEditorCommand::ImportProject
            && self.platform.kind != eui_winit::PlatformKind::Web
        {
            return false;
        }
        self.commands
            .is_enabled(command, context, &self.project_controller)
            && !(command == CellEditorCommand::ImportImages && self.image_picker.is_pending())
            && !(command == CellEditorCommand::ImportHdrTexture
                && self.hdr_texture_picker.is_pending())
            && !(command == CellEditorCommand::ImportAudio && self.audio_picker.is_pending())
            && !(command == CellEditorCommand::ImportFunctionPackage
                && self.function_package_picker.is_pending())
            && !(command == CellEditorCommand::ImportGaussian && self.gaussian_picker.is_pending())
            && !(command == CellEditorCommand::ImportResources && self.package_picker.is_pending())
            && !(command == CellEditorCommand::ImportGlb && self.scene_gltf_picker.is_pending())
            && !(self.text_editor_focused()
                && matches!(
                    command,
                    CellEditorCommand::Undo
                        | CellEditorCommand::Redo
                        | CellEditorCommand::Cut
                        | CellEditorCommand::Copy
                        | CellEditorCommand::Paste
                ))
            && (!matches!(
                command,
                CellEditorCommand::Cut | CellEditorCommand::Copy | CellEditorCommand::Paste
            ) || self.project_browser_project_owner_visible())
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) fn wait_for_project_task_for_test(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.project_controller.has_pending_operation()
            || self.project_controller.has_pending_publication()
            || self.project_controller.has_pending_asset_creation_probe()
        {
            self.sync_author_interaction_hint();
            if let Some(outcome) = self.project_controller.poll_async() {
                self.apply_project_outcome(outcome);
            } else {
                assert!(
                    std::time::Instant::now() < deadline,
                    "project task did not complete"
                );
                std::thread::yield_now();
            }
        }
    }

    pub(super) fn sync_command_states(&mut self) {
        self.project_controller
            .refresh_asset_creation_capabilities();
        let creation = [
            (
                ProjectBrowserAssetTemplate::Blueprint,
                crate::project_controller::ProjectAssetTemplate::Blueprint,
            ),
            (
                ProjectBrowserAssetTemplate::Ui,
                crate::project_controller::ProjectAssetTemplate::Ui,
            ),
            (
                ProjectBrowserAssetTemplate::Scene,
                crate::project_controller::ProjectAssetTemplate::Scene,
            ),
            (
                ProjectBrowserAssetTemplate::Prefab,
                crate::project_controller::ProjectAssetTemplate::Prefab,
            ),
            (
                ProjectBrowserAssetTemplate::RenderRecipe,
                crate::project_controller::ProjectAssetTemplate::RenderRecipe,
            ),
            (
                ProjectBrowserAssetTemplate::ParticleSystem,
                crate::project_controller::ProjectAssetTemplate::ParticleSystem,
            ),
        ]
        .into_iter()
        .map(|(browser, template)| {
            (
                browser,
                self.project_controller
                    .asset_creation_disabled_reason(template),
            )
        })
        .collect::<Vec<_>>();
        let unchanged = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_browser, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .is_some_and(|browser| {
                        browser.creation_availability_matches("project", &creation)
                    })
            })
            .unwrap_or(false);
        if !unchanged {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.ids.project_browser, |widget| {
                    if let Some(browser) = widget.as_any_mut().downcast_mut::<ProjectBrowser>() {
                        browser.set_creation_availability("project", creation);
                    }
                });
        }
        self.sync_recent_project_menu();
        self.sync_start_page();
        let context = self.command_context();
        let states = self
            .commands
            .groups()
            .iter()
            .flat_map(|group| group.commands.iter().copied())
            .map(|command| {
                let enabled = self.command_enabled(command, &context);
                let creation_template = match command {
                    CellEditorCommand::NewBlueprint => {
                        Some(crate::project_controller::ProjectAssetTemplate::Blueprint)
                    }
                    CellEditorCommand::NewUi => {
                        Some(crate::project_controller::ProjectAssetTemplate::Ui)
                    }
                    CellEditorCommand::NewScene => {
                        Some(crate::project_controller::ProjectAssetTemplate::Scene)
                    }
                    CellEditorCommand::NewPrefab => {
                        Some(crate::project_controller::ProjectAssetTemplate::Prefab)
                    }
                    CellEditorCommand::NewRenderRecipe => {
                        Some(crate::project_controller::ProjectAssetTemplate::RenderRecipe)
                    }
                    CellEditorCommand::NewParticleSystem => {
                        Some(crate::project_controller::ProjectAssetTemplate::ParticleSystem)
                    }
                    _ => None,
                };
                let extra = if let Some(template) = creation_template.filter(|_| !enabled) {
                    self.project_controller
                        .asset_creation_disabled_reason(template)
                } else if command == CellEditorCommand::Duplicate && !enabled {
                    self.basic_command_disabled_reason(command)
                } else {
                    command.title_shortcut().map(str::to_owned)
                };
                (command, enabled, extra, self.history_command_title(command))
            })
            .collect::<Vec<_>>();
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.title_menu, |widget| {
                let Some(menu) = widget.as_any_mut().downcast_mut::<eui::Menu>() else {
                    return;
                };
                for (command, enabled, extra, title) in states {
                    if matches!(command, CellEditorCommand::Undo | CellEditorCommand::Redo) {
                        menu.set_item_label(command.id(), title);
                    }
                    menu.set_item_enabled(command.id(), enabled);
                    menu.set_item_extra(command.id(), extra);
                }
            });
    }

    pub(super) fn text_editor_focused(&self) -> bool {
        let scene = self.declarative.runtime().scene();
        let focused = scene.focused_widget();
        self.application_clipboard_context().is_some()
            || focused.is_some_and(|id| {
                scene
                    .with_widget(id, |widget| widget.as_any().is::<eui::TextInput>())
                    .unwrap_or(false)
            })
            || scene.clipboard_offer().is_some()
            || self.author_views.clipboard_context().is_some()
            || focused == Some(self.ids.project_name_input)
            || scene
                .with_widget(self.ids.project_browser, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectBrowser>()
                        .is_some_and(|browser| focused == Some(browser.rename_input_id()))
                })
                .unwrap_or(false)
    }

    pub(super) fn handle_editor_command(&mut self, command: &str) {
        let outcome = self.project_controller.activate_editor(command);
        self.inspector_owner = InspectorOwner::Editor;
        self.apply_project_outcome(outcome);
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn open_web_project_dialog(&mut self, purpose: ProjectSelectionPurpose) {
        self.project_dialog = Some(purpose);
        let service_ready = self.project_controller.project_service_ready();
        let (title, message, name, name_enabled) = match purpose {
            ProjectSelectionPurpose::Create => (
                "创建 Web 项目",
                if service_ready {
                    "元数据以 IndexedDB 为权威，项目内容由 OPFS 安全镜像。"
                } else {
                    "Web 项目服务正在初始化；可以先输入项目名称。"
                },
                "Untitled",
                true,
            ),
            ProjectSelectionPurpose::Open => {
                ("打开 Web 项目", "选择此浏览器中已有的逻辑项目。", "", false)
            }
            ProjectSelectionPurpose::SaveAs => (
                "另存为 Web 项目",
                if service_ready {
                    "将以当前最新项目格式重新保存为新的浏览器逻辑项目。"
                } else {
                    "Web 项目服务正在初始化；可以先输入新项目名称。"
                },
                "Untitled",
                true,
            ),
        };
        self.declarative
            .view_model_mut()
            .insert("project.dialog-title".into(), UiValue::Text(title.into()));
        self.declarative.view_model_mut().insert(
            "project.dialog-message".into(),
            UiValue::Text(message.into()),
        );
        self.declarative.apply_bindings();
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_name_input,
            |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<TextInput>()
                    .expect("project-name-input must reference TextInput");
                input.set_text(name);
                input.set_enabled(name_enabled);
                input.clear_error();
            },
        );
        self.sync_web_project_list();
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_modal,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Modal>()
                    .expect("project-modal must reference Modal")
                    .set_visible(true);
            },
        );
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn sync_web_project_list(&mut self) {
        let projects = self.project_controller.web_projects().to_vec();
        let mut mapping = Vec::with_capacity(projects.len());
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_list,
            |widget| {
                let list = widget
                    .as_any_mut()
                    .downcast_mut::<ListView>()
                    .expect("project-list must reference ListView");
                list.clear_items();
                for project in projects {
                    let id = list.add_item(
                        ListItem::new(project.name)
                            .with_key(project.project_id.to_string())
                            .with_secondary(format!("ProjectId {}", project.project_id)),
                    );
                    mapping.push((id, project.project_id));
                }
                list.set_selected(mapping.first().map(|(id, _)| *id));
            },
        );
        self.web_project_items = mapping;
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn confirm_web_project_dialog(&mut self) {
        let Some(purpose) = self.project_dialog else {
            return;
        };
        if !self.project_controller.project_service_ready() {
            self.declarative.view_model_mut().insert(
                "project.dialog-message".into(),
                UiValue::Text("Web 项目服务仍在初始化，请稍候。".into()),
            );
            self.declarative.apply_bindings();
            return;
        }
        let selection = match purpose {
            ProjectSelectionPurpose::Create | ProjectSelectionPurpose::SaveAs => {
                let name = self
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(self.ids.project_name_input, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<TextInput>()
                            .expect("project-name-input must reference TextInput")
                            .text()
                            .trim()
                            .to_owned()
                    })
                    .unwrap_or_default();
                if name.is_empty() {
                    self.declarative.runtime_mut().scene_mut().with_widget_mut(
                        self.ids.project_name_input,
                        |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<TextInput>()
                                .expect("project-name-input must reference TextInput")
                                .set_error("请输入项目名称");
                        },
                    );
                    return;
                }
                ProjectSelection::WebProjectName(name)
            }
            ProjectSelectionPurpose::Open => {
                let selected = self
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(self.ids.project_list, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<ListView>()
                            .expect("project-list must reference ListView")
                            .selected()
                    })
                    .flatten();
                let Some(project) = selected.and_then(|selected| {
                    self.web_project_items
                        .iter()
                        .find(|(item, _)| *item == selected)
                        .map(|(_, project)| *project)
                }) else {
                    self.declarative.view_model_mut().insert(
                        "project.dialog-message".into(),
                        UiValue::Text("请选择一个项目".into()),
                    );
                    self.declarative.apply_bindings();
                    return;
                };
                ProjectSelection::WebProject(project)
            }
        };
        self.close_web_project_dialog();
        let command = match purpose {
            ProjectSelectionPurpose::Create => CellEditorCommand::NewProject,
            ProjectSelectionPurpose::Open => CellEditorCommand::OpenProject,
            ProjectSelectionPurpose::SaveAs => CellEditorCommand::SaveProjectAs,
        };
        let mut context = self.command_context();
        match purpose {
            ProjectSelectionPurpose::Create => context.new_project = Some(selection),
            ProjectSelectionPurpose::Open => context.open_project = Some(selection),
            ProjectSelectionPurpose::SaveAs => context.save_project_as = Some(selection),
        }
        if let CellEditorCommandExecution::Completed(outcome) =
            self.commands
                .execute(command, context, &mut self.project_controller)
        {
            self.apply_project_outcome(outcome);
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn close_web_project_dialog(&mut self) {
        self.project_dialog = None;
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_modal,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Modal>()
                    .expect("project-modal must reference Modal")
                    .set_visible(false);
            },
        );
    }

    pub(super) fn restore_project_panel(
        &mut self,
        state: Option<&resource_browser::ProjectBrowserViewState>,
    ) {
        self.reset_workbench_layout();
        self.browser_state_generation = self.project_controller.application_session_generation();
        let collapsed = state.map_or(true, |state| state.panel_collapsed);
        let maximized = state.is_some_and(|state| state.browser.maximized);
        self.project_panel_collapsed = collapsed;
        self.with_workbench_mut(|workbench| {
            workbench.set_panel_maximized(maximized);
            workbench.set_region_visible(WorkbenchRegion::Panel, !collapsed);
        });
        self.capture_workbench_layout_baseline();
    }

    pub(super) fn set_project_panel_collapsed(&mut self, collapsed: bool) {
        if self.project_panel_collapsed != collapsed {
            self.project_panel_collapsed = collapsed;
            self.persist_browser_state();
        }
    }

    pub(super) fn persist_browser_state(&mut self) {
        if self.browser_state_generation != self.project_controller.application_session_generation()
        {
            return;
        }
        if let Some(state) =
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.project_browser, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectBrowser>()
                        .expect("project-browser id must reference ProjectBrowser")
                        .snapshot()
                })
        {
            if self.project_controller.update_browser_projection(&state) {
                self.browser_thumbnail_projection = None;
                // Replacing Browser source data clears its external authorization even when
                // the Scene and viewport have not changed. Renew it for the new directory.
                self.scene_drop_configuration = None;
                let model = self.project_controller.model().clone();
                self.declarative.runtime_mut().scene_mut().with_widget_mut(
                    self.ids.project_browser,
                    |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<ProjectBrowser>()
                            .expect("project-browser id must reference ProjectBrowser")
                            .set_model(model)
                            .expect("directory query must form a valid browser model");
                    },
                );
            }
            let state = resource_browser::ProjectBrowserViewState {
                browser: state,
                panel_collapsed: self.project_panel_collapsed,
            };
            if let Some(warning) = self.project_controller.save_browser_state(&state) {
                self.apply_project_outcome(warning);
            }
        }
    }
}

impl CellEditor {
    pub(super) fn delete_requested(&self, input: &eui::UiInputFrame) -> bool {
        if self.input_state.delete {
            return true;
        }
        #[cfg(test)]
        return input.delete_count() > 0;
        #[cfg(not(test))]
        {
            let _ = input;
            false
        }
    }
    pub(super) fn rename_requested(&self, input: &eui::UiInputFrame) -> bool {
        if self.input_state.rename {
            return true;
        }
        #[cfg(test)]
        return input.rename_requested();
        #[cfg(not(test))]
        {
            let _ = input;
            false
        }
    }
    pub(super) fn duplicate_requested(&self, input: &eui::UiInputFrame) -> bool {
        if self.input_state.duplicate {
            return true;
        }
        #[cfg(test)]
        return input.duplicate_requested();
        #[cfg(not(test))]
        {
            let _ = input;
            false
        }
    }

    pub(super) fn process_ui_navigation(&mut self, input: &InputFrame) {
        self.author_views.set_canvas_wheel_routed(false);
        if !self.editor_area_visible()
            || !self.project_controller.ui_editor_active()
            || self.ui_behavior_test_active()
        {
            return;
        }
        let Some(point) = input.pointer_position() else {
            return;
        };
        if !self.author_views.canvas_point_available(point)
            || !self
                .editor_documents
                .canvas_point_available(&self.declarative, point)
        {
            return;
        }
        if self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .topmost_blocking(point)
            .is_some()
        {
            return;
        }
        let pixel_pan = input.axis2d("ui.canvas.pan_pixel_scroll");
        let pixel_zoom = input.axis2d("ui.canvas.zoom_pixel_scroll");
        let wheel_pan = input.axis2d("ui.canvas.pan_wheel");
        let pan = pixel_pan + wheel_pan + input.axis2d("ui.canvas.pan_trackpad");
        let scroll_zoom = pixel_zoom.y + input.axis2d("ui.canvas.zoom_trackpad").y;
        let pinch = input.axis1d("ui.canvas.zoom_pinch");
        self.author_views.set_canvas_wheel_routed(
            pixel_pan != Vec2::ZERO || pixel_zoom != Vec2::ZERO || wheel_pan != Vec2::ZERO,
        );
        let factor = crate::editor_input::canvas_scroll_zoom_factor(scroll_zoom)
            * (1. + pinch).clamp(0.5, 1.5);
        let zoomed = self.author_views.zoom_canvas_at(point, factor);
        let panned = self.author_views.pan_canvas_by(pan);
        if zoomed || panned {
            self.author_views
                .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
        }
    }

    /// Last arranged title-bar geometry, shared by live hit testing and the
    /// host's native-event snapshot. This is presentation, not author state.
    pub(super) fn title_bar_interaction_geometry(&self) -> Option<(math::Rect, Vec<math::Rect>)> {
        if !self.platform.supports_title_bar_overlay() {
            return None;
        }
        let scene = self.declarative.runtime().scene();
        let (chrome, regions) = scene
            .with_widget(self.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>()?;
                Some((
                    workbench.title_bar_custom_chrome_bounds(),
                    workbench.title_bar_interactive_regions_with_overlays(scene.overlay_manager()),
                ))
            })
            .flatten()?;
        Some((chrome, regions))
    }
}

impl CellEditor {
    pub(super) fn retire_unconfirmed_author_drafts_for_font_failure(&mut self) {
        // A confirmed parameter has no local Draft and retains its submitted preview.
        if self.scene_parameter_draft.is_some() {
            self.cancel_scene_parameter_draft();
        } else {
            // Rejected/late BeginEdit can set blocked without owning the
            // submitted preview. Retire only that empty editing qualification.
            self.scene_parameter_blocked = false;
            self.scene_ui.cancel_parameter_interaction();
            self.scene_ui
                .cancel_parameter_widgets(&mut self.declarative);
        }
        self.cancel_scene_create();
        if let Some(id) = self.editor_titlebar.as_ref().map(|(id, _)| *id) {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(toolbar) = widget
                        .as_any_mut()
                        .downcast_mut::<crate::titlebar_toolbar::TitlebarToolbar>(
                    ) {
                        toolbar.cancel_unconfirmed_draft();
                    }
                });
        }
        if let Some(tree) = self.variable_tree.as_mut() {
            tree.cancel_unconfirmed_draft(&mut self.declarative);
        }
        if let Some(tree) = self.function_tree.as_mut() {
            tree.cancel_unconfirmed_draft(&mut self.declarative);
        }
        for form in [&mut self.blueprint_variables, &mut self.blueprint_functions]
            .into_iter()
            .flatten()
        {
            form.cancel_unconfirmed_draft(&mut self.declarative);
        }
        self.retire_unconfirmed_behavior_reuse_drafts();
        self.hierarchy_views
            .cancel(self.declarative.runtime_mut().scene_mut());
        self.inspector_host
            .material
            .cancel_draft(&mut self.declarative);
        self.recipe_inspector.cancel_draft(&mut self.declarative);
        self.sync_material_overlay();
        self.sync_recipe_candidate();
        self.cancel_ui_resource_author_draft();
        self.scene_ui.cancel_author_drafts(&mut self.declarative);
        self.inspector_host
            .ui
            .cancel_focused_draft_for_transition(&mut self.declarative, &self.author_views);
        self.author_views
            .cancel_canvas_drafts(self.declarative.runtime_mut().scene_mut());
        self.inspector_host
            .blueprint
            .cancel_focused_draft_for_transition(&mut self.declarative, &self.blueprint_views);
        self.blueprint_views
            .cancel_input_drafts(self.declarative.runtime_mut().scene_mut());
        self.editor_documents
            .retire_unconfirmed_input_drafts(&mut self.declarative);
        // Refresh existing projections in this non-content turn. Keep the
        // established autosave quiet window and every actual pending command.
        self.sync_author_interaction_hint();
        self.application_run_ui.gate = self.current_live_gate();
    }

    pub(super) fn retire_font_failed_runtime_surface(&mut self) {
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.surface_visible = false;
            live.run.blueprint_input_parts().1.retire();
            live.host.scene_host.cancel_camera_navigation();
            live.scene_presentation.retire_input();
            if let Some(owner) = live.focused.take() {
                let _ = live.host.blur_owner(owner);
            }
            live.platform = Default::default();
            live.flush_input = false;
        }
    }
}

impl CellEditor {
    pub(super) fn apply_global_rendering_preferences(
        &mut self,
        preferences: &crate::global_preferences::GlobalPreferences,
    ) {
        if self.render_quality != preferences.render_quality {
            self.render_quality = preferences.render_quality;
            let quality = self.render_quality.profile();
            self.editor_documents
                .apply_scene_quality_preference(quality);
            if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
                live.scene_presentation.set_display_quality(quality);
            }
            if let Some(view) = self.application_run_ui.view {
                crate::application_run_surface::ApplicationRunSurface::invalidate_changed_view(
                    self.declarative.runtime_mut().scene_mut(),
                    view,
                );
            }
        }
        self.realtime_rendering = crate::editor_documents::RealtimeRendering {
            ui: preferences.ui_realtime_rendering,
            scene: preferences.scene_realtime_rendering,
        };
        #[cfg(not(target_arch = "wasm32"))]
        let offscreen = preferences
            .ui_surface_cache_enabled(std::env::var("CELL_UI_SURFACE_CACHE").ok().as_deref());
        #[cfg(target_arch = "wasm32")]
        let offscreen = preferences.ui_surface_cache_enabled(None);
        if self.ui_offscreen_rendering != offscreen {
            self.ui_offscreen_rendering = offscreen;
            self.declarative
                .runtime_mut()
                .scene_mut()
                .set_surface_cache_enabled(offscreen);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let split_mesh =
            preferences.ui_split_mesh_enabled(std::env::var("CELL_UI_SPLIT_MESH").ok().as_deref());
        #[cfg(target_arch = "wasm32")]
        let split_mesh = preferences.ui_split_mesh_enabled(None);
        if self.ui_split_mesh_output != split_mesh {
            self.ui_split_mesh_output = split_mesh;
            self.declarative
                .runtime_mut()
                .scene_mut()
                .set_split_mesh_output(split_mesh);
        }
        #[cfg(feature = "pathtrace")]
        if self
            .project_controller
            .set_model_preview_ray_tracing_enabled(preferences.model_preview_ray_tracing)
        {
            self.editor_documents.sync_model_rendering_preference(
                &mut self.declarative,
                &mut self.project_controller,
            );
            self.sync_model_controls();
        }
    }

    fn import_selected_resources(
        &mut self,
        target: crate::resource_package_picker::ImportTarget,
        files: crate::resource_package_picker::ResourceFiles,
    ) -> ProjectControllerOutcome {
        use crate::image_file_picker::SelectedImages;
        use crate::resource_package_picker::{ResourceFiles, SelectedPackage};
        let crate::resource_package_picker::ImportTarget {
            project,
            destination,
            generation,
            revision,
            document_limits,
        } = target;
        if self.project_switch_pending()
            || generation != self.project_controller.application_session_generation()
            || self.project_controller.current_project_id() != Some(project)
        {
            return crate::scene_ui::warning("项目会话已切换，未导入此前选择的资源");
        }
        match files {
            ResourceFiles::Package(bytes) => {
                self.project_controller
                    .import_resource_package(SelectedPackage {
                        project,
                        destination,
                        revision,
                        bytes,
                    })
            }
            ResourceFiles::Effect(file) => self.begin_effect_alias_import(
                crate::resource_package_picker::ImportTarget {
                    project,
                    destination,
                    generation,
                    revision,
                    document_limits,
                },
                file,
            ),
            ResourceFiles::Model(source) => {
                let outcome = self
                    .project_controller
                    .scene_import_source_into(source, Some(destination));
                self.show_model_import_result(&outcome);
                outcome
            }
            ResourceFiles::Audio(files) => {
                self.project_controller
                    .import_selected_audio(SelectedImages {
                        project,
                        destination,
                        files,
                    })
            }
            ResourceFiles::Images(files) => {
                self.project_controller
                    .import_selected_images(SelectedImages {
                        project,
                        destination,
                        files,
                    })
            }
            ResourceFiles::Gaussian(file) => self.project_controller.import_gaussian_file(
                project,
                destination,
                file.name,
                file.bytes,
            ),
        }
    }

    pub(super) fn poll_package_file_result(&mut self) -> bool {
        if let Some(result) = self.package_picker.poll() {
            use crate::resource_package_picker::PackageFileResult;
            let outcome = match result {
                Ok(PackageFileResult::Import(Ok(Some(selected)))) => {
                    self.import_selected_resources(selected.target, selected.files)
                }
                Ok(PackageFileResult::Import(Ok(None))) => {
                    crate::scene_ui::status("已取消导入资源")
                }
                Ok(PackageFileResult::Import(Err(error))) => crate::scene_ui::warning(error),
                #[cfg(any(test, target_arch = "wasm32"))]
                Ok(PackageFileResult::Saved(true)) => {
                    crate::scene_ui::status(if cfg!(target_arch = "wasm32") {
                        "已请求浏览器下载资源包"
                    } else {
                        "资源包已保存到项目外"
                    })
                }
                #[cfg(any(test, target_arch = "wasm32"))]
                Ok(PackageFileResult::Saved(false)) => crate::scene_ui::status("已取消导出资源包"),
                #[cfg(not(target_arch = "wasm32"))]
                Ok(PackageFileResult::ResourceSelected(selected)) => self
                    .project_controller
                    .select_package_export_output(selected),
                #[cfg(not(target_arch = "wasm32"))]
                Ok(PackageFileResult::RuntimeSelected(selected)) => self
                    .project_controller
                    .select_runtime_export_output(selected),
                #[cfg(target_arch = "wasm32")]
                Ok(PackageFileResult::Published(saved)) => crate::scene_ui::status(if saved {
                    "已请求浏览器下载 .cellapp 已发布项目"
                } else {
                    "已取消保存已发布项目"
                }),
                Err(error) => {
                    self.project_controller.cancel_runtime_export_selection();
                    self.project_controller.cancel_package_export_selection();
                    crate::scene_ui::status(error)
                }
            };
            self.apply_project_outcome(outcome);
            return true;
        }
        false
    }

    pub(super) fn service_export_files(&mut self) -> bool {
        let mut changed = false;
        // A synchronous Native choice can finish in this same service turn;
        // consume it and start the original write without requiring a UI frame.
        for _ in 0..2 {
            changed |= self.poll_package_file_result();
            changed |= self.handoff_ready_exports();
        }
        changed
    }
    pub(super) fn handoff_ready_exports(&mut self) -> bool {
        let mut changed = false;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(outcome) = self.project_controller.service_package_export_delivery() {
            self.apply_project_outcome(outcome);
            changed = true;
        }
        if !self.package_picker.is_pending() {
            match self.project_controller.package_export_needs_selection() {
                Ok(true) => {
                    changed = true;
                    self.project_controller.package_export_selection_started();
                    #[cfg(not(target_arch = "wasm32"))]
                    self.package_picker.choose_resource_output();
                    #[cfg(target_arch = "wasm32")]
                    if let Some(bytes) = self.project_controller.take_package_export_for_browser() {
                        self.package_picker.save(bytes);
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    changed = true;
                    self.apply_project_outcome(crate::scene_ui::status(format!(
                        "资源包来源已失效，未交付：{error}"
                    )));
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(outcome) = self.project_controller.service_runtime_export_delivery() {
            self.apply_project_outcome(outcome);
            changed = true;
        }
        if !self.package_picker.is_pending() {
            match self.project_controller.runtime_export_needs_selection() {
                Ok(true) => {
                    changed = true;
                    self.project_controller.runtime_export_selection_started();
                    #[cfg(not(target_arch = "wasm32"))]
                    self.package_picker.choose_runtime_output();
                    #[cfg(target_arch = "wasm32")]
                    if let Some(bytes) = self.project_controller.take_runtime_export_for_browser() {
                        self.package_picker.save_runtime(bytes);
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    changed = true;
                    self.apply_project_outcome(crate::scene_ui::status(format!(
                        "运行包已构建；原来源已失效，未交付：{error}"
                    )));
                }
            }
        }
        changed
    }
}
