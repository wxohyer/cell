//! 全局命令上下文、执行分发、可用性判定、菜单状态同步与 Web 项目弹窗。

use super::*;
use blueprint_editor_frontend::debugger::DebuggerIntent;

impl CellEditor {
    pub(super) fn command_context(&self) -> CellEditorCommandContext {
        self.with_widget_as::<ProjectBrowser, _>(self.ids.project_browser, |browser| {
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
        if let Some(result) = match command {
            CellEditorCommand::RunProject => Some(self.start_application_run()),
            CellEditorCommand::DebugProject => {
                Some(self.execute_titlebar_debugger_intent(DebuggerIntent::StartProject))
            }
            CellEditorCommand::PauseProject => Some(self.pause_application_run()),
            CellEditorCommand::ResumeProject => Some(self.continue_from_titlebar()),
            CellEditorCommand::StopProject => {
                self.stop_application_run();
                Some(Ok(()))
            }
            _ => None,
        } {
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
        let execution =
            self.commands
                .execute(command, context.clone(), &mut self.project_controller);
        match execution {
            CellEditorCommandExecution::OpenFunctionLibraries => {
                self.function_catalog_retries = 0;
                self.capture_function_rebind_target();
                self.function_libraries.show();
                if let Err(error) = self.refresh_function_catalog() {
                    self.set_status_left(error);
                }
                true
            }
            CellEditorCommandExecution::NeedsFunctionPackageSelection => {
                match self
                    .project_controller
                    .image_import_target(context.destination.as_ref())
                {
                    Ok((project, destination)) => {
                        match self.project_controller.application_run_source() {
                            Ok((_, revision, _)) => {
                                self.function_package_picker
                                    .pick(project, destination, revision);
                            }
                            Err(error) => self.set_status_left(error),
                        }
                    }
                    Err(error) => self.apply_project_outcome(error),
                }
                true
            }
            CellEditorCommandExecution::NeedsProjectSettings => {
                if let Err(error) = self.open_project_settings() {
                    self.set_status_left(error);
                }
                true
            }
            CellEditorCommandExecution::NeedsProjectImport => {
                #[cfg(target_arch = "wasm32")]
                match self.project_import_picker.pick() {
                    Ok(()) => self.show_scene_import_message(
                        "请在导入对话框中选择项目目录",
                        eui::MessageKind::Info,
                        true,
                    ),
                    Err(error) => {
                        self.show_scene_import_message(error, eui::MessageKind::Error, true)
                    }
                }
                true
            }
            CellEditorCommandExecution::NeedsAudioSelection => {
                self.open_audio_import_picker(context.destination.as_ref());
                true
            }
            CellEditorCommandExecution::NeedsResourceSelection => {
                self.open_resource_import_picker(context.destination.as_ref());
                true
            }
            CellEditorCommandExecution::NeedsImageSelection
            | CellEditorCommandExecution::NeedsHdrTextureSelection
            | CellEditorCommandExecution::NeedsGaussianSelection
            | CellEditorCommandExecution::NeedsGlbSelection => {
                match self
                    .project_controller
                    .image_import_target(context.destination.as_ref())
                {
                    Ok((project, destination)) => match execution {
                        CellEditorCommandExecution::NeedsGlbSelection => {
                            if self.scene_gltf_picker.pick_into(project, Some(destination)) {
                                self.show_scene_import_message(
                                    "正在选择 glTF / GLB 模型…",
                                    eui::MessageKind::Info,
                                    true,
                                );
                            }
                        }
                        CellEditorCommandExecution::NeedsGaussianSelection => {
                            self.gaussian_picker.pick(
                                project,
                                destination,
                                self.project_controller.uses_document_import_limits(),
                            );
                        }
                        CellEditorCommandExecution::NeedsHdrTextureSelection => {
                            self.hdr_texture_picker.pick(project, destination, false);
                        }
                        _ => {
                            self.image_picker.pick(
                                project,
                                destination,
                                self.project_controller.uses_document_import_limits(),
                            );
                        }
                    },
                    Err(outcome) => self.apply_project_outcome(outcome),
                }
                true
            }
            CellEditorCommandExecution::NeedsProjectSelection(purpose) => {
                #[cfg(target_arch = "wasm32")]
                {
                    self.open_web_project_dialog(purpose);
                    true
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let outcome = match if command == CellEditorCommand::ReopenHdrReadOnly {
                        self.project_picker.pick_hdr_recovery_readonly()
                    } else {
                        self.project_picker.pick(purpose)
                    } {
                        ProjectSelectionResult::Selected(selection) => {
                            let mut context = self.command_context();
                            match purpose {
                                ProjectSelectionPurpose::Create => {
                                    context.new_project = Some(selection)
                                }
                                ProjectSelectionPurpose::Open => {
                                    context.open_project = Some(selection)
                                }
                                ProjectSelectionPurpose::SaveAs => {
                                    context.save_project_as = Some(selection)
                                }
                            }
                            match self.commands.execute(
                                command,
                                context,
                                &mut self.project_controller,
                            ) {
                                CellEditorCommandExecution::Completed(outcome) => outcome,
                                _ => return true,
                            }
                        }
                        ProjectSelectionResult::Cancelled => ProjectControllerOutcome {
                            status: match purpose {
                                ProjectSelectionPurpose::Create => "已取消创建项目",
                                ProjectSelectionPurpose::Open => "已取消打开项目",
                                ProjectSelectionPurpose::SaveAs => "已取消另存为项目",
                            }
                            .into(),
                            ..ProjectControllerOutcome::default()
                        },
                        ProjectSelectionResult::Unsupported(message) => ProjectControllerOutcome {
                            status: message,
                            ..ProjectControllerOutcome::default()
                        },
                    };
                    self.apply_project_outcome(outcome);
                    #[cfg(all(test, not(target_arch = "wasm32")))]
                    self.wait_for_project_task_for_test();
                    true
                }
            }
            CellEditorCommandExecution::ToggleBlueprintMaximize => {
                self.toggle_blueprint_maximize();
                true
            }
            CellEditorCommandExecution::ToggleOutputConsole => {
                self.toggle_output_console();
                true
            }
            CellEditorCommandExecution::OpenStartPage => {
                self.open_start_page();
                true
            }
            CellEditorCommandExecution::OpenFunctions => {
                self.show_declaration_editor(blueprint_functions::MemberPage::Functions);
                true
            }
            CellEditorCommandExecution::OpenVariables => {
                self.show_declaration_editor(blueprint_functions::MemberPage::Variables);
                true
            }
            CellEditorCommandExecution::OpenParticleHierarchy => self.show_particle_hierarchy(),
            CellEditorCommandExecution::OpenHierarchy(kind) => {
                self.show_hierarchy(kind);
                self.refresh_scene_ui();
                true
            }
            CellEditorCommandExecution::Completed(outcome) => {
                self.apply_project_outcome(outcome);
                #[cfg(all(test, not(target_arch = "wasm32")))]
                self.wait_for_project_task_for_test();
                true
            }
            CellEditorCommandExecution::ApplicationRuntime(_) => false,
        }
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
        let picker_busy = match command {
            CellEditorCommand::ImportImages => self.image_picker.is_pending(),
            CellEditorCommand::ImportHdrTexture => self.hdr_texture_picker.is_pending(),
            CellEditorCommand::ImportAudio => self.audio_picker.is_pending(),
            CellEditorCommand::ImportFunctionPackage => self.function_package_picker.is_pending(),
            CellEditorCommand::ImportGaussian => self.gaussian_picker.is_pending(),
            CellEditorCommand::ImportResources => self.package_picker.is_pending(),
            CellEditorCommand::ImportGlb => self.scene_gltf_picker.is_pending(),
            _ => false,
        };
        self.commands
            .is_enabled(command, context, &self.project_controller)
            && !picker_busy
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
            .with_widget_as::<ProjectBrowser, _>(self.ids.project_browser, |browser| {
                browser.creation_availability_matches("project", &creation)
            })
            .unwrap_or(false);
        if !unchanged {
            self.with_widget_as_mut_preserving_structure::<ProjectBrowser, _>(
                self.ids.project_browser,
                |browser| browser.set_creation_availability("project", creation),
            );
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
        self.with_widget_as_mut::<eui::Menu, _>(self.ids.title_menu, |menu| {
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
            || self
                .with_widget_as::<ProjectBrowser, _>(self.ids.project_browser, |browser| {
                    focused == Some(browser.rename_input_id())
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
        self.with_widget_as_mut::<TextInput, _>(self.ids.project_name_input, |input| {
            input.set_text(name);
            input.set_enabled(name_enabled);
            input.clear_error();
        });
        self.sync_web_project_list();
        self.with_widget_as_mut::<Modal, _>(self.ids.project_modal, |modal| {
            modal.set_visible(true);
        });
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn sync_web_project_list(&mut self) {
        let projects = self.project_controller.web_projects().to_vec();
        let mut mapping = Vec::with_capacity(projects.len());
        self.with_widget_as_mut::<ListView, _>(self.ids.project_list, |list| {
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
        });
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
                    .with_widget_as::<TextInput, _>(self.ids.project_name_input, |input| {
                        input.text().trim().to_owned()
                    })
                    .unwrap_or_default();
                if name.is_empty() {
                    self.with_widget_as_mut::<TextInput, _>(
                        self.ids.project_name_input,
                        |input| input.set_error("请输入项目名称"),
                    );
                    return;
                }
                ProjectSelection::WebProjectName(name)
            }
            ProjectSelectionPurpose::Open => {
                let selected = self
                    .with_widget_as::<ListView, _>(self.ids.project_list, ListView::selected)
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
        self.with_widget_as_mut::<Modal, _>(self.ids.project_modal, |modal| {
            modal.set_visible(false);
        });
    }
}
