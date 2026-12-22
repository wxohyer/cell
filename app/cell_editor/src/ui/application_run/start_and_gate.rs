//! CellEditor 应用运行诊断发布、作者启动门控与各类运行入口发起实现。

use super::*;

impl CellEditor {
    pub(in super::super) fn show_application_prompt(&mut self, message: String) {
        self.show_project_message("run-prompt", &message, eui::MessageKind::Warning, false);
        self.set_status_left(message);
    }

    pub(in super::super) fn report_application_command_result(
        &mut self,
        result: Result<(), String>,
    ) {
        match result {
            Ok(()) => self.set_status_left(self.application_run_ui.status.clone()),
            Err(error) => self.show_application_prompt(error),
        }
    }

    pub(super) fn publish_application_run_diagnostic(&mut self, diagnostic: Option<String>) {
        let previous = self.application_run_ui.visible_diagnostic.take();
        if let Some(message) = &diagnostic {
            self.application_run_ui.status = message.clone();
        }
        let status = diagnostic
            .as_ref()
            .unwrap_or(&self.application_run_ui.status)
            .clone();
        let update_status =
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.workbench, |widget| {
                    let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                    workbench.chrome().status_left != status
                        && (diagnostic.is_some()
                            || previous
                                .as_ref()
                                .is_some_and(|message| workbench.chrome().status_left == *message))
                })
                == Some(true);
        if update_status {
            self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = status);
        }
        let mut surface_changed = false;
        if let Some(id) = self.application_run_ui.view
            && self
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<crate::application_run_surface::ApplicationRunSurface>()
                        .is_some_and(|surface| !surface.has_diagnostic(&diagnostic))
                })
                == Some(true)
        {
            surface_changed = true;
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(surface) = widget
                        .as_any_mut()
                        .downcast_mut::<crate::application_run_surface::ApplicationRunSurface>(
                    ) {
                        surface.set_diagnostic(diagnostic.clone());
                    }
                });
        }
        if let Some(message) = &diagnostic {
            if previous.as_ref() != Some(message) || surface_changed {
                self.show_project_message("run-diagnostic", message, eui::MessageKind::Error, true);
            }
        } else if previous.is_some() {
            self.with_project_messages(|messages| {
                messages.destroy(Some("run-diagnostic"));
            });
        }
        self.application_run_ui.visible_diagnostic = diagnostic;
    }
    pub(super) fn publish_application_start_failure(&mut self, sequence: u64, error: String) {
        let error = super::automation_runtime::bounded_start_diagnostic(&error);
        self.run_output.fail(&error);
        let label = if self.ui_behavior_test_asset().is_some() {
            "界面测试"
        } else if self.application_run_ui.scene_preview.is_some() {
            "场景预览"
        } else {
            "项目运行"
        };
        self.application_run_ui.status = format!("{label}准备失败：{error}");
        self.application_run_ui.automation_start_outcome = Some((sequence, Err(error)));
        let status = self.application_run_ui.status.clone();
        log::warn!("运行准备 {sequence} 失败：{status}");
        self.show_project_message("run-prompt", &status, eui::MessageKind::Error, false);
        self.set_status_left(status);
    }
    pub(in super::super) fn current_live_gate(&self) -> AuthorStartGate {
        match self.current_live_gate_without_settings() {
            AuthorStartGate::Pending => AuthorStartGate::Pending,
            _ if self.project_settings.blocks_author_action() => AuthorStartGate::DraftActive,
            gate => gate,
        }
    }
    pub(in super::super) fn current_live_gate_without_settings(&self) -> AuthorStartGate {
        self.current_live_gate_without_settings_with_pending(
            self.project_controller.has_pending_author_operation(),
        )
    }
    /// Shares all GUI Draft facts while allowing an ingress owner to omit its own
    /// external occupancy from the pending fact (never local commands/recovery).
    pub(in super::super) fn current_live_gate_without_settings_with_pending(
        &self,
        pending_author: bool,
    ) -> AuthorStartGate {
        if pending_author
            || self.blueprint_views.has_pending_widget_getter_requests()
            || self.hierarchy_views.has_pending_control_reference_actions()
        {
            return AuthorStartGate::Pending;
        }
        let scene = self.declarative.runtime().scene();
        let toolbar_draft = self.editor_titlebar.as_ref().is_some_and(|(id, _)| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<crate::titlebar_toolbar::TitlebarToolbar>()
                        .is_some_and(|toolbar| toolbar.has_unconfirmed_draft())
                })
                .unwrap_or(false)
        });
        if toolbar_draft
            || self.behavior_reuse.has_unconfirmed_draft(scene)
            || self.has_blueprint_member_draft()
            || self.ui_resource_author.has_unconfirmed_draft(scene)
            || self.inspector_host.ui.has_unconfirmed_draft(scene)
            || self.author_views.has_unconfirmed_canvas_draft(scene)
            || self.inspector_host.blueprint.has_unconfirmed_draft(scene)
            || self.blueprint_views.has_unconfirmed_draft(scene)
            || self.scene_ui.has_unconfirmed_author_draft(scene)
            || self.editor_documents.scene_draft().is_some()
        {
            AuthorStartGate::DraftActive
        } else {
            AuthorStartGate::Ready
        }
    }
    pub(in super::super) fn author_start_gate(&self) -> AuthorStartGate {
        match (self.application_run_ui.gate, self.current_live_gate()) {
            (AuthorStartGate::Pending, _) | (_, AuthorStartGate::Pending) => {
                AuthorStartGate::Pending
            }
            (AuthorStartGate::DraftActive, _) | (_, AuthorStartGate::DraftActive) => {
                AuthorStartGate::DraftActive
            }
            _ => AuthorStartGate::Ready,
        }
    }
    /// Retire the conservative input-batch snapshot only after all actions and
    /// receipts have been consumed. Execution earlier in the batch still sees
    /// the frozen gate; the final toolbar/menu projection sees the live Draft
    /// and pending facts without needing another input or an idle redraw loop.
    pub(in super::super) fn settle_application_run_gate(&mut self) -> bool {
        let gate = self.current_live_gate();
        if self.application_run_ui.gate == gate {
            return false;
        }
        self.application_run_ui.gate = gate;
        let ready = std::cell::OnceCell::new();
        let states = [
            CellEditorCommand::TryCurrentGraph,
            CellEditorCommand::TestCurrentUi,
            CellEditorCommand::PreviewCurrentResource,
        ]
        .map(|command| {
            (
                command,
                self.explicit_run_command_enabled_with_gate(command, &ready)
                    .unwrap_or(false),
            )
        });
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.title_menu, |widget| {
                let Some(menu) = widget.as_any_mut().downcast_mut::<eui::Menu>() else {
                    return false;
                };
                states
                    .into_iter()
                    .fold(false, |changed, (command, enabled)| {
                        menu.set_item_enabled(command.id(), enabled) || changed
                    })
            })
            .unwrap_or(false)
    }
    pub(in super::super) fn start_application_run(&mut self) -> Result<(), String> {
        self.start_application_run_with_debug(false)
    }
    pub(in super::super) fn start_scene_behavior_preview(
        &mut self,
        asset: db::AssetId,
    ) -> Result<(), String> {
        if self.project_controller.active_document() != Some((asset, EditorKind::Scene)) {
            return Err("场景预览目标已过期".into());
        }
        let source = self.project_controller.scene_execution_source()?;
        let seed = if source.scene.main_camera.is_none() {
            Some(self.editor_documents.active_scene_view_snapshot(&source)?)
        } else {
            None
        };
        cell_player::scene::camera::RunCameraPlan::from_source(
            &source.scene,
            &source.projection,
            seed,
        )?;
        self.start_application_target(
            super::ui_behavior_test::RunPurpose::ScenePreview(asset),
            None,
            false,
            seed,
        )
    }
    pub(in super::super) fn start_application_run_debug(&mut self) -> Result<(), String> {
        self.start_application_run_with_debug(true)
    }
    pub(in super::super) fn start_application_run_with_debug(
        &mut self,
        debug: bool,
    ) -> Result<(), String> {
        self.start_application_target(
            super::ui_behavior_test::RunPurpose::Project,
            None,
            debug,
            None,
        )
    }
    pub(in super::super) fn start_application_graph(
        &mut self,
        graph: crate::blueprint_actions::BlueprintEditContext,
    ) -> Result<(), String> {
        self.start_application_graph_with_debug(graph, false)
    }
    pub(in super::super) fn start_application_graph_debug(
        &mut self,
        graph: crate::blueprint_actions::BlueprintEditContext,
    ) -> Result<(), String> {
        self.start_application_graph_with_debug(graph, true)
    }
    pub(in super::super) fn start_application_graph_with_debug(
        &mut self,
        graph: crate::blueprint_actions::BlueprintEditContext,
        debug: bool,
    ) -> Result<(), String> {
        if self.project_controller.blueprint_edit_context() != Some(graph) {
            return Err("图试跑来源已过期".into());
        }
        self.start_application_target(
            super::ui_behavior_test::RunPurpose::GraphTrial(graph),
            None,
            debug,
            None,
        )
    }

    pub(in super::super) fn start_application_ui_test(
        &mut self,
        asset: db::AssetId,
    ) -> Result<(), String> {
        self.start_application_target(
            super::ui_behavior_test::RunPurpose::UiTest(asset),
            None,
            false,
            None,
        )
    }
    pub(in super::super) fn start_application_event_once(
        &mut self,
        graph: crate::blueprint_actions::BlueprintEditContext,
        node: blueprint_editor::NodeId,
    ) -> Result<(), String> {
        self.start_application_target(
            super::ui_behavior_test::RunPurpose::EventOnce(graph),
            Some(node),
            false,
            None,
        )
    }
    pub(in super::super) fn application_graph_target(
        &self,
    ) -> Option<(crate::blueprint_actions::BlueprintEditContext, u64)> {
        if let Some(preparing) = &self.application_run_ui.preparing {
            return preparing.graph.map(|graph| (graph, preparing.sequence));
        }
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref()?;
        if !matches!(
            live.run.observe().state,
            RunState::Running | RunState::Paused
        ) {
            return None;
        }
        live.host.frozen_input().trial_graph.map(|selection| {
            (
                crate::blueprint_actions::BlueprintEditContext {
                    project: selection.project,
                    asset: selection.asset,
                    project_revision: selection.project_revision,
                    document_revision: selection.document_revision,
                    graph: blueprint_editor::GraphTarget::Definition {
                        definition: selection.definition,
                        graph: selection.graph,
                    },
                },
                self.application_run_ui.next_sequence,
            )
        })
    }
    pub(in super::super) fn start_application_target(
        &mut self,
        purpose: super::ui_behavior_test::RunPurpose,
        explicit_entry: Option<blueprint_editor::NodeId>,
        debug_on_start: bool,
        editor_view: Option<cell_player::scene::camera::EditorViewSnapshot>,
    ) -> Result<(), String> {
        use crate::application_run_control::RunPurpose;
        let graph = match purpose {
            RunPurpose::EventOnce(graph) | RunPurpose::GraphTrial(graph) => Some(graph),
            _ => None,
        };
        let scene_preview = match purpose {
            RunPurpose::ScenePreview(asset) => Some(asset),
            _ => None,
        };
        let ui_test = match purpose {
            RunPurpose::UiTest(asset) => Some(asset),
            _ => None,
        };
        if self.function_libraries.is_visible() {
            return Err("请先关闭函数包执行授权窗口，再启动运行".into());
        }
        if [
            self.ids.project_modal,
            self.ids.effect_binding_modal,
            self.declarative.output().id("shared-event-modal").unwrap(),
        ]
        .into_iter()
        .any(|id| {
            self.declarative
                .runtime()
                .scene()
                .with_widget(id, |w| {
                    w.as_any()
                        .downcast_ref::<eui::Modal>()
                        .is_some_and(eui::Modal::is_visible)
                })
                .unwrap_or(false)
        }) {
            return Err("请先关闭当前编辑对话框，再启动运行".into());
        }
        if self.project_settings.blocks_author_action() {
            return Err("请先完成或取消项目设置，再运行".into());
        }
        match self.author_start_gate() {
            AuthorStartGate::Ready => {}
            AuthorStartGate::DraftActive => return Err("请先确认或取消当前编辑，再运行项目".into()),
            AuthorStartGate::Pending => return Err("请等待作者操作的确切回执，再运行项目".into()),
        }

        if self.application_run_ui.running() {
            return Err("项目已在运行，请先终止后重新运行".into());
        }
        if self.application_run_ui.tasks.is_pending() {
            return Err("上一轮运行准备正在结束，请稍候".into());
        }
        if self.application_run_ui.shared.borrow().is_some() {
            self.stop_application_run();
        }
        self.audio_preview.retire(&self.audio_device);
        self.effect_audio.stop(&self.audio_device);
        // Also request activation before asynchronous frozen-resource reads.
        let audio_error = self.audio_device.borrow_mut().unlock().err();
        if let Some(error) = audio_error {
            log::warn!("声音输出设备暂不可用：{error}");
            self.show_project_message(
                "run-audio",
                "声音输出设备暂不可用",
                eui::MessageKind::Warning,
                false,
            );
        }
        let (session, revision, generation) = self.project_controller.application_run_source()?;
        let project = session.manifest().project_id;
        let author_cursor = session.author_cursor().map_err(|error| error.to_string())?;
        let sequence = self
            .application_run_ui
            .next_sequence
            .checked_add(1)
            .ok_or("运行准备序号已耗尽")?;
        let focus = self.declarative.runtime().scene().focused_widget();
        self.application_run_ui.previous_focus = focus;
        self.application_run_ui.previous_focus_action = self
            .project_controller
            .active_document()
            .and_then(|(asset, _)| {
                self.editor_titlebar.as_ref().and_then(|(id, _)| {
                    self.declarative
                        .runtime()
                        .scene()
                        .with_widget(*id, |w| {
                            w.as_any()
                                .downcast_ref::<crate::titlebar_toolbar::TitlebarToolbar>()
                                .and_then(|t| focus.and_then(|f| t.action_kind_for_source(f)))
                                .map(|action| (asset, action))
                        })
                        .flatten()
                })
            });
        self.application_run_ui.next_sequence = sequence;
        let asset = match purpose {
            RunPurpose::UiTest(asset) | RunPurpose::ScenePreview(asset) => Some(asset),
            RunPurpose::EventOnce(context) | RunPurpose::GraphTrial(context) => Some(context.asset),
            RunPurpose::Project => None,
        };
        // This metadata is already authorized and cached by the controller. A graph
        // can belong to UI/Scene/Prefab even though its code is a Blueprint graph.
        let document = self
            .project_controller
            .document_catalog()
            .ok()
            .and_then(|catalog| catalog.into_iter().find(|(id, _, _)| Some(*id) == asset));
        let source_kind = document.as_ref().map(|(_, _, kind)| *kind).or_else(|| {
            self.project_controller
                .active_document()
                .filter(|(id, _)| Some(*id) == asset)
                .map(|(_, kind)| kind)
        });
        let name = document
            .map(|(_, name, _)| name)
            .unwrap_or_else(|| "运行准备".into());
        let origin = match purpose {
            RunPurpose::UiTest(_) => crate::output_service::OutputOrigin::Ui,
            RunPurpose::ScenePreview(_) => crate::output_service::OutputOrigin::Scene,
            RunPurpose::EventOnce(_) | RunPurpose::GraphTrial(_) => match source_kind {
                Some(EditorKind::Ui) => crate::output_service::OutputOrigin::Ui,
                Some(EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect) => {
                    crate::output_service::OutputOrigin::Scene
                }
                Some(EditorKind::Blueprint) => crate::output_service::OutputOrigin::Blueprint,
                _ => crate::output_service::OutputOrigin::Application,
            },
            RunPurpose::Project => crate::output_service::OutputOrigin::Application,
        };
        self.run_output
            .set_preparation_source(crate::output_service::OutputSource {
                origin,
                asset,
                display_name: name,
            });
        self.application_run_ui.purpose = purpose;
        self.application_run_ui.diagnostic_cursor = 0;
        self.application_run_ui.scene_preview = scene_preview;
        self.application_run_ui.scene_camera_seed = editor_view;
        let context = cell_storage::OperationContext::default()
            .with_priority(cell_storage::OperationPriority::High);
        let token = context.cancellation.clone();
        self.application_run_ui.preparing = Some(PreparingRun {
            debug_on_start,
            sequence,
            project,
            session_generation: generation,
            token,
            graph,
        });
        self.application_run_ui.automation_start_outcome = None;
        self.application_run_ui.deferred_start_input = None;
        let trial_entry = explicit_entry.or_else(|| {
            graph.and_then(|context| {
                self.project_controller
                    .blueprint_snapshot()
                    .filter(|snapshot| snapshot.graph == context.graph)
                    .and_then(|snapshot| {
                        self.project_controller
                            .blueprint_selected_node()
                            .filter(|id| {
                                snapshot
                                    .document
                                    .node(*id)
                                    .is_some_and(|node| node.template.is_event_entry())
                            })
                    })
            })
        });
        let entry = if let Some(asset) = ui_test {
            crate::author_run_service::AuthorRunEntry::UiTest(asset)
        } else if let Some(asset) = scene_preview {
            crate::author_run_service::AuthorRunEntry::Asset(asset)
        } else if let Some(graph) = graph {
            let blueprint_editor::GraphTarget::Definition {
                definition,
                graph: graph_id,
            } = graph.graph;
            let selection = crate::author_run_service::TrialSelection {
                project: graph.project,
                asset: graph.asset,
                project_revision: graph.project_revision,
                document_revision: graph.document_revision,
                definition,
                graph: graph_id,
                selected: trial_entry,
            };
            if matches!(purpose, RunPurpose::GraphTrial(_)) {
                crate::author_run_service::AuthorRunEntry::InteractiveGraphTrial(selection)
            } else {
                crate::author_run_service::AuthorRunEntry::GraphTrial(selection)
            }
        } else {
            crate::author_run_service::AuthorRunEntry::Main
        };
        let request = crate::author_run_service::AuthorRunRequest {
            project,
            revision,
            author_cursor,
            policy: crate::run_input::RunReadPolicy::ConfirmedAuthor,
            entry,
            limits: Default::default(),
        };
        let cache = self.project_controller.application_resource_cache();
        let function_grants = self.function_execution_approvals.for_project(project);
        let result = self.application_run_ui.tasks.dispatch(move || async move {
            let result = async {
                let prepared = crate::author_run_service::prepare_source(
                    session.as_ref(),
                    request,
                    &function_grants,
                    Some(cache),
                    context,
                )
                .await?;
                // Camera/editor-view policy is presentation, kept outside the
                // common source/compile/permission preparation factory.
                if prepared.entry == crate::run_compile::RunEntryKind::Scene {
                    let scene = prepared
                        .scenes
                        .get(&prepared.frozen.root)
                        .ok_or("运行根场景未准备")?;
                    cell_player::scene::camera::RunCameraPlan::from_source(
                        &scene.source.scene,
                        &scene.source.projection,
                        editor_view,
                    )?;
                }
                Ok(prepared)
            }
            .await;
            (sequence, result)
        });
        if let Err(error) = result {
            self.application_run_ui.preparing = None;
            self.publish_application_start_failure(sequence, error.to_string());
            return Err(error.to_string());
        }
        self.application_run_ui.status = if ui_test.is_some() {
            "正在准备当前界面及蓝图…"
        } else if scene_preview.is_some() {
            "正在冻结当前场景与依赖…"
        } else if graph.is_some() {
            "正在冻结当前图与依赖…"
        } else {
            "正在冻结主入口与依赖…"
        }
        .into();
        self.run_output.preparing(&self.application_run_ui.status);
        Ok(())
    }
}
