//! 项目浏览器事件分发、控制器结果应用、作者动作路由与层级面板切换。

use super::*;

impl CellEditor {
    pub(super) fn browser_actions(&mut self, action: &eui::UiAction) -> Vec<ProjectBrowserAction> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.project_browser, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser")
                    .actions_from_ui(action)
            })
            .unwrap_or_default()
    }

    pub(super) fn handle_browser_action(&mut self, action: ProjectBrowserAction) {
        match action {
            ProjectBrowserAction::RevealInFileManager {
                target,
                source_root,
                source_generation,
                host_generation,
            } => {
                let outcome = self.project_controller.reveal_in_file_manager(
                    target,
                    source_root,
                    source_generation,
                    host_generation,
                );
                self.apply_project_outcome(outcome);
            }
            ProjectBrowserAction::CreateAsset {
                destination,
                template,
            } => {
                let command = match template {
                    ProjectBrowserAssetTemplate::Blueprint => CellEditorCommand::NewBlueprint,
                    ProjectBrowserAssetTemplate::Ui => CellEditorCommand::NewUi,
                    ProjectBrowserAssetTemplate::Scene => CellEditorCommand::NewScene,
                    ProjectBrowserAssetTemplate::Prefab => CellEditorCommand::NewPrefab,
                    ProjectBrowserAssetTemplate::RenderRecipe => CellEditorCommand::NewRenderRecipe,
                    ProjectBrowserAssetTemplate::ParticleSystem => {
                        CellEditorCommand::NewParticleSystem
                    }
                };
                let context = CellEditorCommandContext {
                    destination: Some(destination),
                    ..CellEditorCommandContext::default()
                };
                if self.command_enabled(command, &context) {
                    let execution =
                        self.commands
                            .execute(command, context, &mut self.project_controller);
                    if let CellEditorCommandExecution::Completed(outcome) = execution {
                        self.apply_project_outcome(outcome);
                    }
                }
            }
            ProjectBrowserAction::ImportPackage { destination } => {
                if self.package_picker.is_pending() {
                    return;
                }
                match self.project_controller.package_import_target(&destination) {
                    Ok((project, destination, revision)) => {
                        self.package_picker.pick(project, destination, revision)
                    }
                    Err(error) => self.apply_project_outcome(error),
                }
            }
            ProjectBrowserAction::ExportPackage { entries } => {
                if self.package_picker.is_pending() {
                    return;
                }
                let outcome = self.project_controller.export_resource_package(&entries);
                self.apply_project_outcome(outcome);
            }
            ProjectBrowserAction::Explorer { source_id, action } => {
                if let ProjectExplorerAction::DropOnTarget {
                    keys,
                    target,
                    position,
                } = action
                {
                    self.handle_scene_drop(source_id, keys, target, position);
                    return;
                }
                let begin_rename = matches!(&action, ProjectExplorerAction::BeginRename { .. });
                let inspected_key = match &action {
                    ProjectExplorerAction::Select { key }
                    | ProjectExplorerAction::OpenPreview { key }
                    | ProjectExplorerAction::OpenPinned { key }
                    | ProjectExplorerAction::ContextRequested { key } => Some(key.clone()),
                    _ => None,
                };
                if let Some(entry_key) = inspected_key {
                    self.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
                        source_id: source_id.clone(),
                        entry_key,
                    });
                }
                self.handle_explorer_action(&source_id, action);
                if begin_rename && source_id == "project" {
                    self.request_project_browser_rename_focus();
                }
            }
            ProjectBrowserAction::Import3d { destination } => {
                match self.project_controller.scene_import_target(&destination) {
                    Ok((project, target)) => {
                        if self.scene_gltf_picker.pick_into(project, Some(target)) {
                            self.apply_project_outcome(crate::scene_ui::status(
                                "选择 glTF / GLB 模型导入到该文件夹",
                            ));
                        }
                    }
                    Err(error) => self.apply_project_outcome(error),
                }
            }
            ProjectBrowserAction::ImportAudio { destination } => {
                let context = CellEditorCommandContext {
                    destination: Some(destination),
                    ..CellEditorCommandContext::default()
                };
                if self.command_enabled(CellEditorCommand::ImportAudio, &context) {
                    self.open_audio_import_picker(context.destination.as_ref());
                }
            }
            ProjectBrowserAction::ImportEffect { destination } => {
                if self.effect_picker.is_pending() {
                    return;
                }
                match self
                    .project_controller
                    .image_import_target(Some(&destination))
                {
                    Ok((project, destination)) => {
                        self.effect_picker.pick(project, destination);
                    }
                    Err(error) => self.apply_project_outcome(error),
                }
            }
            ProjectBrowserAction::MaximizeRequested { maximized } => {
                if maximized
                    && self
                        .tool_view_owner("project")
                        .is_some_and(|(region, _, _)| region != WorkbenchRegion::Panel)
                {
                    self.declarative.runtime_mut().scene_mut().with_widget_mut(
                        self.ids.project_browser,
                        |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<ProjectBrowser>()
                                .unwrap()
                                .set_maximized(false);
                        },
                    );
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left =
                            "将项目浏览器停靠到底部后可最大化".into();
                    });
                    return;
                }
                let mut applied = maximized;
                self.with_workbench_mut(|workbench| {
                    workbench.set_panel_maximized(maximized);
                    applied = workbench.layout_state().panel_maximized;
                });
                if applied {
                    self.project_panel_collapsed = false;
                }
                self.declarative.runtime_mut().scene_mut().with_widget_mut(
                    self.ids.project_browser,
                    |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<ProjectBrowser>()
                            .expect("project-browser id must reference ProjectBrowser")
                            .set_maximized(applied);
                    },
                );
                self.persist_browser_state();
            }
            ProjectBrowserAction::StateChanged => self.persist_browser_state(),
        }
    }

    pub(super) fn handle_explorer_action(&mut self, source_id: &str, action: ProjectExplorerAction) {
        let function_package = source_id == "project"
            && match &action {
                ProjectExplorerAction::OpenPreview { key }
                | ProjectExplorerAction::OpenPinned { key } => {
                    key.parse::<db::AssetId>().ok().is_some_and(|asset| {
                        self.project_controller
                            .function_package_stamp()
                            .iter()
                            .any(|(id, _)| *id == asset)
                    })
                }
                _ => false,
            };
        if function_package {
            self.function_catalog_retries = 0;
            self.capture_function_rebind_target();
            self.function_libraries.show();
            if let Err(error) = self.refresh_function_catalog() {
                self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
            }
            return;
        }
        let document = match &action {
            ProjectExplorerAction::Select { key }
            | ProjectExplorerAction::OpenPreview { key }
            | ProjectExplorerAction::OpenPinned { key } => {
                self.project_controller.document_for_entry(source_id, key)
            }
            _ => None,
        };
        let outcome = self.project_controller.handle(source_id, action);
        if let Some((asset, kind)) = document
            && self.project_controller.active_document() == Some((asset, kind))
        {
            if matches!(
                kind,
                crate::editor_registry::EditorKind::Asset
                    | crate::editor_registry::EditorKind::Model
                    | crate::editor_registry::EditorKind::Effect
            ) {
                self.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
                    source_id: source_id.into(),
                    entry_key: asset.to_string(),
                });
            } else {
                self.inspector_owner = InspectorOwner::Editor;
                self.show_author_hierarchy(kind);
            }
        }
        self.apply_project_outcome(outcome);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        self.wait_for_project_task_for_test();
    }

    pub(super) fn apply_editor_warning(&mut self, message: impl Into<String>) {
        self.apply_project_outcome(crate::scene_ui::warning(message));
    }

    pub(super) fn apply_project_outcome(&mut self, mut outcome: ProjectControllerOutcome) {
        if let Some(owner) = outcome.ui_projection_rejected
            && self
                .project_controller
                .current_project_id()
                .zip(self.project_controller.active_ui_asset())
                == Some(owner)
        {
            self.author_views.discard_pending_canvas_inspector_preview();
        }
        // 打开、保存、导入和蓝图错误各有带来源校验的专属消息入口。
        let editor_failure = outcome.error_code.is_some()
            && outcome.project_open.is_none()
            && !outcome.project_save_completed
            && !outcome.scene_import_completed
            && outcome.blueprint_failure.is_none()
            && outcome.ui_projection_rejected.is_none_or(|owner| {
                self.project_controller
                    .current_project_id()
                    .zip(self.project_controller.active_ui_asset())
                    == Some(owner)
            });
        #[cfg(target_arch = "wasm32")]
        let editor_failure = editor_failure && !self.project_import_running;
        if (outcome.editor_warning || editor_failure) && !outcome.status.is_empty() {
            let kind = if editor_failure {
                eui::MessageKind::Error
            } else {
                eui::MessageKind::Warning
            };
            self.show_project_message("editor-operation", &outcome.status, kind, false);
        }
        self.observe_project_switch(&mut outcome);
        #[cfg(not(target_arch = "wasm32"))]
        let preview_detached = self.sync_saved_open_preview();
        if outcome.asset_creation_capabilities_changed {
            self.sync_command_states();
            return;
        }
        if outcome.blueprint_capabilities_changed {
            self.sync_blueprint_palette();
            // 拖动可能已松手且动画已结束。让画布立即核对等待中的意图，
            // 无需下一次指针事件或连续绘制。
            self.blueprint_views
                .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
            // 能力是独立的只读完成事件；同时刷新已有属性行的可用状态，
            // 不重新读取作者正文，也不以全量视图刷新覆盖正在输入的 Draft。
            self.inspector_host
                .blueprint
                .sync(&mut self.declarative, &self.blueprint_views)
                .expect("Blueprint capability rows must reconcile");
            self.sync_command_states();
            return;
        }
        let blueprint_failure_owner = outcome.blueprint_failure.and_then(|origin| {
            (origin.binding_generation == self.project_controller.application_session_generation())
                .then(|| self.blueprint_views.operation_owner_context())
                .flatten()
                .filter(|owner| owner.same_graph(origin.context))
        });
        if outcome.error_code.is_some()
            && let Some(owner) = blueprint_failure_owner
        {
            let message = blueprint::blueprint_operation_failure_message(&outcome);
            log::debug!(target: "cell_editor::blueprint", "author operation failed: {}", outcome.status);
            outcome.status.clone_from(&message);
            self.project_controller
                .invalidate_blueprint_operation_availability();
            self.show_blueprint_warning(Some(owner), &message);
        }
        if outcome.error_code.is_none() && outcome.restore_browser_state {
            self.blueprint_views.set_operation_feedback(None, None);
        }
        #[cfg(feature = "allocation-diagnostics")]
        let _receipt_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::RECEIPT_PROJECTION);
        let _receipt_refresh = outcome.authoring_trace.map(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiReceiptRefresh)
        });
        self.authoring_observations
            .received(outcome.authoring_trace);
        // Retire disposable package projections at the lifecycle completion,
        // before a following close/open request can reuse the same project path.
        self.retire_function_library_scope();
        self.consume_blueprint_member_outcome(&outcome);
        if let Some(receipt) = outcome.blueprint_submission.as_deref() {
            let accepted = matches!(
                receipt.result,
                crate::project_controller::BlueprintSubmissionResult::Accepted { .. }
            );
            self.blueprint_views.field_submission_result(
                receipt.request,
                receipt.binding_generation,
                receipt.view_generation,
                accepted,
            );
            self.blueprint_views.creation_submission_result(
                receipt.request,
                receipt.binding_generation,
                receipt.view_generation,
                accepted,
            );
        }
        if let Some(pixels) = outcome.preview_pixels
            && !outcome.scene_residency_only
            && !outcome.scene_import_completed
            && !outcome.model_changed
            && !outcome.finish_rename
            && !outcome.project_list_changed
            && !outcome.restore_browser_state
            && outcome.error_code.is_none()
            && !outcome.discard_submitted_edit
            && outcome.blueprint_submission.is_none()
        {
            // Read/GPU qualification has already completed in the one controller.
            // Publish only its actual pixel consumers; no author/Inspector refresh.
            if pixels == crate::project_controller::PreviewPixelsChange::Images {
                self.editor_documents
                    .sync_image_previews(&mut self.declarative, &self.project_controller);
            }
            self.sync_project_browser_thumbnails();
            self.set_status_left(outcome.status);
            return;
        }
        if outcome.scene_residency_only
            && outcome.error_code.is_none()
            && !outcome.discard_submitted_edit
        {
            self.editor_documents
                .sync_scene_residency(&self.project_controller);
            self.set_status_left(outcome.status);
            return;
        }
        #[cfg(target_arch = "wasm32")]
        if self.project_import_running && !self.project_controller.has_pending_operation() {
            self.project_import_running = false;
            let kind = if outcome.error_code.is_some() {
                eui::MessageKind::Error
            } else {
                eui::MessageKind::Success
            };
            self.show_scene_import_message(&outcome.status, kind, outcome.error_code.is_some());
        }

        let import_feedback =
            if self.scene_import_feedback_pending && outcome.scene_import_completed {
                self.scene_import_feedback_pending = false;
                let kind = if outcome.error_code.is_some() {
                    eui::MessageKind::Error
                } else if outcome.status.starts_with("导入 glTF") {
                    eui::MessageKind::Success
                } else {
                    eui::MessageKind::Warning
                };
                let content = if kind == eui::MessageKind::Success {
                    "3D 资源导入完成，已加入项目文件夹".into()
                } else {
                    outcome.status.clone()
                };
                Some((content, kind))
            } else {
                None
            };
        if outcome.discard_submitted_edit {
            self.scene_ui.reject_submitted_transform();
            self.scene_ui.reject_section(outcome.status.clone());
            self.editor_documents
                .discard_submitted_edits(outcome.blueprint_submission.is_some());
            if self.scene_parameter_draft.is_none() {
                self.editor_documents.set_scene_parameter_preview(None);
            }
            if outcome.blueprint_submission.is_some() {
                self.blueprint_views.reject_submitted_pointer_edits();
            } else {
                self.blueprint_views.reject_submitted_move();
            }
        }
        if outcome.model_changed {
            self.scene_drop_configuration = None;
        }
        #[cfg(target_arch = "wasm32")]
        if outcome.project_list_changed {
            self.sync_web_project_list();
        }
        if outcome.model_changed || outcome.restore_browser_state || outcome.finish_rename {
            self.browser_thumbnail_projection = None;
            let model = self.project_controller.model().clone();
            let file_manager_label = self.project_controller.file_manager_label();
            let file_manager_generation = self.project_controller.application_session_generation();
            let restored_browser_state = outcome
                .restore_browser_state
                .then(|| self.project_controller.restored_browser_state())
                .flatten();
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_browser,
                |widget| {
                    let browser = widget
                        .as_any_mut()
                        .downcast_mut::<ProjectBrowser>()
                        .expect("project-browser id must reference ProjectBrowser");
                    if outcome.model_changed {
                        browser
                            .set_model(model)
                            .expect("project diff must form a valid browser model");
                    }
                    browser.set_file_manager_host(
                        "project",
                        file_manager_label,
                        file_manager_generation,
                    );
                    if let Some(state) = &restored_browser_state {
                        browser.restore(&state.browser);
                    } else if outcome.restore_browser_state {
                        browser.set_maximized(false);
                    }
                    if outcome.finish_rename {
                        browser.finish_rename();
                    }
                },
            );
            if outcome.restore_browser_state {
                self.restore_project_panel(restored_browser_state.as_ref());
            }
        }
        self.set_status_left(outcome.status);
        let active_status = self.project_controller.active_editor_status();
        self.declarative
            .view_model_mut()
            .insert("editor.active-status".into(), UiValue::Text(active_status));
        self.sync_primary_structure();
        self.refresh_inspector_binding();
        self.sync_command_states();
        #[cfg(not(target_arch = "wasm32"))]
        if outcome.restore_browser_state
            && self
                .project_controller
                .clean_document_open_frame()
                .is_some()
        {
            self.reveal_saved_preview_handoff();
        }
        self.refresh_scene_ui();
        // Completion may arrive during update with no UI actions in the frame.
        // Publish its bindings now instead of waiting for another user input.
        self.declarative.apply_bindings();
        if let Some((content, kind)) = import_feedback {
            self.show_scene_import_message(content, kind, true);
        }
        if outcome.restore_browser_state {
            self.persist_browser_state();
            #[cfg(not(target_arch = "wasm32"))]
            if preview_detached
                && outcome.error_code.is_none()
                && self.project_controller.active_document().is_some()
            {
                // Reveal the newly opened Main tab even if the restored browser
                // preference had covered the entire editor.
                self.reveal_saved_preview_handoff();
            }
        }
    }

    pub(super) fn sync_primary_structure(&mut self) {
        self.declarative.view_model_mut().insert(
            "editor.primary-structure".into(),
            UiValue::Text(self.project_controller.active_editor_status()),
        );
    }

    pub(super) fn refresh_author_ui(&mut self) {
        let active = self.project_controller.ui_editor_active()
            && self.project_controller.active_document().is_some();
        if !active {
            self.project_controller
                .set_ui_layout_projection_active(false);
            self.author_views.set_read_only(true);
            return;
        }
        let layout_active = self.ui_author_surface()
            == Some(ui_editor_frontend::author_view::UiAuthorSurface::Layout);
        if let Some(outcome) = self
            .project_controller
            .set_ui_layout_projection_active(layout_active)
        {
            self.apply_project_outcome(outcome);
        }
        let palette = self.declarative.runtime().scene().theme().palette;
        let active_button = if active {
            "editor-ui-button"
        } else if self.project_controller.scene_editor_active() {
            "editor-scene-button"
        } else {
            "editor-blueprint-button"
        };
        for name in [
            "editor-ui-button",
            "editor-scene-button",
            "editor-blueprint-button",
        ] {
            if let Some(id) = self.declarative.output().id(name) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                        let background = if name == active_button {
                            palette.accent
                        } else {
                            palette.field
                        };
                        let foreground = if name == active_button {
                            palette.canvas
                        } else {
                            palette.text
                        };
                        if button.style().normal.background != background
                            || button.style().normal.text_color != foreground
                        {
                            let style = button.style_mut();
                            style.normal.background = background;
                            style.normal.text_color = foreground;
                        }
                    });
            }
        }

        let snapshot: Option<&crate::project_controller::UiAuthorSnapshot> =
            self.project_controller.ui_snapshot();
        let writable = self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_operation();
        let save_enabled = writable && snapshot.is_some_and(|s| s.dirty);
        let refresh_enabled =
            snapshot.is_some() && !self.project_controller.has_pending_operation();
        for (name, enabled) in [
            ("ui-author-save", save_enabled),
            ("ui-author-refresh", refresh_enabled),
        ] {
            if let Some(id) = self.declarative.output().id(name) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .unwrap()
                            .set_enabled(enabled);
                    });
            }
        }
        self.author_views.set_selections(
            self.project_controller.ui_selected_node(),
            self.project_controller.ui_selected_nodes().to_vec(),
        );
        // Keep actual write access independent of the command-in-flight gate below.
        // A normal geometry submission must not disable and re-enable every field.
        self.author_views.set_read_only(
            !self
                .project_controller
                .project_write_access_for_presentation(),
        );
        self.author_views
            .set_busy(self.project_controller.has_pending_operation());
        self.author_views
            .set_error(self.project_controller.ui_error().map(str::to_owned));
        self.author_views
            .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
        self.declarative.view_model_mut().insert(
            "ui.author-status".into(),
            UiValue::Text(self.project_controller.ui_status()),
        );
    }

    pub(super) fn process_author_actions(&mut self) -> bool {
        self.dispatch_author_actions().0
    }

    pub(super) fn dispatch_author_actions(
        &mut self,
    ) -> (
        bool,
        Option<ui_editor_frontend::inspector::UiInspectorDispatchResult>,
    ) {
        use crate::ui_author_view::UiAuthorAction;
        use ui_editor_frontend::inspector::UiInspectorDispatchResult;
        let actions = self.author_views.drain_actions();
        let changed = !actions.is_empty();
        let mut dispatched = None;
        for action in actions {
            self.inspector_owner = InspectorOwner::Editor;
            let canvas_placement = matches!(
                &action,
                UiAuthorAction::SetSlot {
                    generation: Some(_),
                    ..
                } | UiAuthorAction::SetSlots {
                    generation: Some(_),
                    ..
                } | UiAuthorAction::DuplicateWithSlots {
                    generation: Some(_),
                    ..
                }
            );
            let valid = |node, revision| {
                self.project_controller.ui_snapshot().is_some_and(|s| {
                    s.document_revision == revision
                        && s.document
                            .as_ref()
                            .is_some_and(|d| d.nodes.contains_key(&node))
                })
            };
            let outcome = match action {
                UiAuthorAction::EnsureEventHandler(intent) => {
                    if self
                        .project_controller
                        .ui_snapshot()
                        .is_some_and(|snapshot| {
                            snapshot.project == intent.project
                                && snapshot.asset == intent.asset
                                && snapshot.project_revision == intent.project_revision
                                && snapshot.document_revision == intent.revision
                        })
                    {
                        self.inspector_host.ui.cancel_focused_draft_for_transition(
                            &mut self.declarative,
                            &self.author_views,
                        );
                        self.author_views
                            .cancel_canvas_drafts(self.declarative.runtime_mut().scene_mut());
                    }
                    let outcome = self.project_controller.ui_ensure_event_handler(&intent);
                    if outcome.error_code.is_none()
                        && intent.action
                            != ui_editor_frontend::author_view::UiEventHandlerAction::Unbind
                    {
                        self.pending_ui_logic_navigation = Some(intent);
                    }
                    outcome
                }
                UiAuthorAction::SelectMany { primary, nodes } => {
                    self.project_controller.ui_select_nodes(primary, nodes)
                }
                UiAuthorAction::SetSlots {
                    edits,
                    revision,
                    generation,
                } if !edits.is_empty()
                    && edits.iter().all(|(node, _)| valid(*node, revision))
                    && generation
                        .is_none_or(|g| self.author_views.geometry_generation() == Some(g)) =>
                {
                    self.project_controller.ui_set_layouts(edits)
                }
                UiAuthorAction::DeleteMany { nodes, revision }
                    if !nodes.is_empty() && nodes.iter().all(|node| valid(*node, revision)) =>
                {
                    self.project_controller.ui_delete_nodes(nodes)
                }
                UiAuthorAction::Select(Some(node)) => self.project_controller.ui_select_node(node),
                UiAuthorAction::Select(None) => self.project_controller.ui_clear_selection(),
                UiAuthorAction::Create {
                    parent,
                    tag,
                    revision,
                } if valid(parent, revision) => self
                    .project_controller
                    .ui_create_widget_from_palette(&tag, parent),
                UiAuthorAction::Clone { node, revision } if valid(node, revision) => {
                    self.project_controller.ui_clone_node(node)
                }
                UiAuthorAction::DuplicateMany { nodes, revision }
                    if !nodes.is_empty() && nodes.iter().all(|node| valid(*node, revision)) =>
                {
                    self.project_controller.ui_duplicate_nodes(nodes)
                }
                UiAuthorAction::DuplicateWithSlots {
                    edits,
                    revision,
                    generation,
                } if !edits.is_empty()
                    && edits.iter().all(|(node, _)| valid(*node, revision))
                    && generation
                        .is_none_or(|g| self.author_views.geometry_generation() == Some(g)) =>
                {
                    self.project_controller.ui_duplicate_nodes_with_slots(edits)
                }
                UiAuthorAction::Reorder {
                    node,
                    index,
                    revision,
                } if valid(node, revision) => self.project_controller.ui_reorder_node(node, index),
                UiAuthorAction::Reparent {
                    node,
                    parent,
                    index,
                    revision,
                    reset_layout,
                } if valid(node, revision) && valid(parent, revision) => self
                    .project_controller
                    .ui_reparent_node(node, parent, index, reset_layout),
                UiAuthorAction::Delete { node, revision } if valid(node, revision) => {
                    self.project_controller.ui_select_node(node);
                    self.project_controller.ui_delete_selected()
                }
                UiAuthorAction::Save { root, revision } if valid(root, revision) => {
                    self.project_controller.ui_save()
                }
                UiAuthorAction::SetProperties { edits, revision }
                    if !edits.is_empty() && edits.iter().all(|edit| valid(edit.node, revision)) =>
                {
                    self.project_controller.ui_set_properties(edits)
                }
                UiAuthorAction::SetProperty {
                    node,
                    revision,
                    property,
                    value,
                } if valid(node, revision) => {
                    self.project_controller.ui_select_node(node);
                    self.project_controller.ui_set_property(&property, value)
                }
                UiAuthorAction::CreatePlotCurve {
                    revision,
                    catalog_token,
                    curve,
                } if valid(curve.target, revision) => match catalog_token {
                    Some(token) => match self.plot_author.valid_context(token) {
                        Some(c) => self.project_controller.ui_create_plot_curve(Some(c), curve),
                        None => crate::scene_ui::warning("函数目录来源已变化，请重新读取"),
                    },
                    None => self.project_controller.ui_create_plot_curve(None, curve),
                },
                UiAuthorAction::SetPlotCurve {
                    revision,
                    catalog_token,
                    curve,
                } if valid(curve.target, revision) => {
                    if let Some(token) = catalog_token {
                        match self.plot_author.valid_context(token) {
                            Some(context) => self
                                .project_controller
                                .ui_set_plot_curve_from_context(context, curve),
                            None => crate::scene_ui::warning("函数目录来源已变化，请重新读取"),
                        }
                    } else {
                        self.project_controller.ui_set_plot_curve(curve)
                    }
                }
                UiAuthorAction::RemovePlotCurve {
                    node,
                    revision,
                    series,
                } if valid(node, revision) => {
                    self.project_controller.ui_remove_plot_curve(node, series)
                }
                UiAuthorAction::ReloadPlotCatalog { node, revision } if valid(node, revision) => {
                    match self.plot_author.reload() {
                        Ok(()) => {
                            self.author_views.clear_plot_function_catalog();
                            crate::scene_ui::status("正在重新读取函数目录…")
                        }
                        Err(error) => crate::scene_ui::warning(&error),
                    }
                }
                UiAuthorAction::SetSlot {
                    node,
                    revision,
                    generation,
                    slot,
                } if valid(node, revision)
                    && generation
                        .is_none_or(|g| self.author_views.geometry_generation() == Some(g)) =>
                {
                    self.project_controller.ui_select_node(node);
                    self.project_controller.ui_set_layout(slot)
                }
                _ => crate::scene_ui::warning("UI 文档或布局已变化，请重新操作"),
            };
            dispatched = Some(if outcome.error_code.is_some() || outcome.editor_warning {
                UiInspectorDispatchResult::Rejected(outcome.status.clone())
            } else if self.project_controller.has_pending_operation() {
                UiInspectorDispatchResult::Pending
            } else {
                UiInspectorDispatchResult::Completed
            });
            self.apply_project_outcome(outcome);
            if canvas_placement && !matches!(dispatched, Some(UiInspectorDispatchResult::Pending)) {
                self.author_views.discard_pending_canvas_inspector_preview();
            }
        }
        (changed, dispatched)
    }

    pub(super) fn hierarchy_key(kind: crate::editor_registry::EditorKind) -> &'static str {
        match kind {
            crate::editor_registry::EditorKind::RenderRecipe => "project",
            crate::editor_registry::EditorKind::Scene
            | crate::editor_registry::EditorKind::Prefab => "scene-hierarchy-view",
            EditorKind::Model => "model-hierarchy-view",
            crate::editor_registry::EditorKind::Ui => "ui-hierarchy-view",
            _ => "blueprint-hierarchy-view",
        }
    }

    pub(super) fn tool_view_owner(&self, key: &str) -> Option<(WorkbenchRegion, WidgetId, String)> {
        for (region, id) in [
            (WorkbenchRegion::PrimarySideBar, self.ids.primary_side_bar),
            (
                WorkbenchRegion::SecondarySideBar,
                self.ids.secondary_side_bar,
            ),
            (WorkbenchRegion::Panel, self.ids.panel),
        ] {
            let container = self
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    let host = widget
                        .as_any()
                        .downcast_ref::<eui_components::SideBarHost>()?;
                    host.pages()
                        .iter()
                        .find(|page| {
                            host.view_keys(&page.key)
                                .is_some_and(|keys| keys.contains(&key))
                        })
                        .map(|page| page.key.clone())
                })
                .flatten();
            if let Some(container) = container {
                return Some((region, id, container));
            }
        }
        None
    }

    /// Current active tool attachment; retained Widget lookup also finds hidden docks.
    pub(crate) fn tool_view_visible(&self, key: &str) -> bool {
        let Some((region, host_id, container)) = self.tool_view_owner(key) else {
            return false;
        };
        let scene = self.declarative.runtime().scene();
        let region_visible = scene
            .with_widget(self.ids.workbench, |widget| {
                let workbench = widget
                    .as_any()
                    .downcast_ref::<eui_components::Workbench>()
                    .unwrap();
                if workbench.has_exclusive_body() {
                    return workbench.exclusive_region_visible(region);
                }
                if workbench.editor_maximized() {
                    return false;
                }
                let state = workbench.layout_state();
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
        region_visible
            && scene
                .with_widget(host_id, |widget| {
                    let host = widget
                        .as_any()
                        .downcast_ref::<eui_components::SideBarHost>()
                        .unwrap();
                    host.active_key() == Some(container.as_str())
                        && (host.view_count(&container) == Some(1)
                            || host.view_expanded(&container, key) == Some(true))
                })
                .unwrap_or(false)
    }

    pub(crate) fn sync_run_output(&mut self) -> bool {
        let visible = self.tool_view_visible("run-output");
        self.run_output
            .sync_for_visibility(&mut self.declarative, visible)
    }

    pub(super) fn show_author_hierarchy(&mut self, kind: crate::editor_registry::EditorKind) {
        self.show_hierarchy(
            if self.author_surface_is_blueprint() {
                crate::editor_registry::EditorKind::Blueprint
            } else if kind == EditorKind::Prefab {
                EditorKind::Scene
            } else {
                kind
            },
        );
    }

    pub(super) fn show_hierarchy(&mut self, kind: crate::editor_registry::EditorKind) {
        if kind == EditorKind::RenderRecipe {
            self.structure_editor = Some(kind);
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.activity_bar,
                |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ActivityBar>()
                        .unwrap()
                        .set_active_key(Some("project"))
                },
            );
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(self.ids.panel, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui_components::SideBarHost>()
                        .unwrap()
                        .set_active_key("project")
                });
            self.with_workbench_mut(|workbench| {
                workbench.set_region_visible(WorkbenchRegion::PrimarySideBar, false);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
            });
            return;
        }
        if matches!(
            kind,
            crate::editor_registry::EditorKind::Material
                | crate::editor_registry::EditorKind::Effect
                | crate::editor_registry::EditorKind::Prefab
        ) {
            if kind == EditorKind::Material
                && let Some((region, host_id, container)) = self.tool_view_owner("project")
            {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(host_id, |widget| {
                        let host = widget
                            .as_any_mut()
                            .downcast_mut::<eui_components::SideBarHost>()
                            .unwrap();
                        host.set_active_key(&container);
                        host.set_view_expanded(&container, "project", true);
                    });
                self.with_workbench_mut(|workbench| {
                    if region != WorkbenchRegion::PrimarySideBar {
                        workbench.set_region_visible(WorkbenchRegion::PrimarySideBar, false);
                    }
                    workbench.set_region_visible(region, true);
                });
            }
            return;
        }
        self.structure_editor = Some(kind);
        let key = Self::hierarchy_key(kind);
        if let Some((region, host_id, container)) = self.tool_view_owner(key) {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.activity_bar,
                |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ActivityBar>()
                        .unwrap()
                        .set_active_key(Some(&container));
                },
            );
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(host_id, |widget| {
                    let host = widget

                        .as_any_mut()
                        .downcast_mut::<eui_components::SideBarHost>()
                        .unwrap();
                    host.set_active_key(&container);
                    host.set_view_expanded(&container, key, true);
                });
            self.with_workbench_mut(|workbench| workbench.set_region_visible(region, true));
        }
    }
}
