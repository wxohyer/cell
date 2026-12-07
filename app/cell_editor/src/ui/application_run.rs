//! Device-independent control intents for the frozen application run.
use super::*;
pub(super) use crate::application_run_control::AuthorStartGate;
use crate::application_run_control::{LiveApplicationUi, PreparingRun};

use cell_runtime::RunState;
use eui::{UiAction, Widget};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod message_tests {
    use super::super::application_run_tests::project_notice;
    use super::*;

    #[test]
    fn application_control_runtime_diagnostic_uses_one_message_until_retired() {
        let mut app = CellEditor::new();
        let text = "运行诊断：界面资源路径缺失".to_string();
        app.publish_application_run_diagnostic(Some(text.clone()));
        let (id, kind, message) = project_notice(&app, "run-diagnostic").unwrap();
        assert_eq!(kind, eui::MessageKind::Error);
        assert_eq!(message, text);
        app.publish_application_run_diagnostic(Some(text.clone()));
        assert_eq!(
            project_notice(&app, "run-diagnostic"),
            Some((id, eui::MessageKind::Error, text))
        );
        app.stop_application_run();
        assert!(project_notice(&app, "run-diagnostic").is_none());
    }

    #[test]
    fn application_control_runtime_start_failure_is_a_message_error() {
        let mut app = CellEditor::new();
        app.publish_application_start_failure(1, "缺少事件参数".into());
        let (_, kind, message) = project_notice(&app, "run-prompt").unwrap();
        assert_eq!(kind, eui::MessageKind::Error);
        assert_eq!(message, "项目运行准备失败：缺少事件参数");
    }
}

fn append_run_diagnostics(
    output: &mut crate::run_output::RunOutputPanel,
    observation: &cell_runtime::RunObservation,
    cursor: &mut u64,
) {
    let (missed, start) = crate::application_run_control::consume_diagnostic_window(
        observation.diagnostics_total,
        observation.diagnostics.len(),
        cursor,
    );
    if missed > 0 {
        output.push_error(
            Some(observation.run),
            &format!("有 {missed} 条较早诊断已移出运行窗口，未能保留其正文。"),
        );
    }
    for diagnostic in observation.diagnostics.iter().skip(start) {
        output.push_error(Some(observation.run), &diagnostic.message);
    }
}

fn retain_application_failure(
    output: &mut crate::run_output::RunOutputPanel,
    visible: &mut Option<String>,
    run: Option<::blueprint::RunId>,
    context: &str,
    error: impl std::fmt::Display,
) {
    let message =
        super::automation_runtime::bounded_start_diagnostic(&format!("{context}：{error}"));
    output.push_error(run, &message);
    // The first failure can stop the run; subsequent cleanup must not hide that cause.
    if visible.is_none() {
        *visible = Some(message);
    }
}

pub(super) fn retain_scene_render_failure(
    output: &mut crate::run_output::RunOutputPanel,
    visible: &mut Option<String>,
    status: &mut String,
    live: &mut LiveApplicationUi,
    error: impl std::fmt::Display,
) {
    if visible.is_none() {
        retain_application_failure(
            output,
            visible,
            Some(live.run.observe().run),
            "运行场景绘制失败",
            error,
        );
    }
    *status = visible.clone().unwrap();
    live.host.scene_host.cancel_camera_navigation();
    live.scene_presentation.suspend_render();
    let _ = live.run.pause();
}

impl CellEditor {
    pub(super) fn show_application_prompt(&mut self, message: String) {
        self.show_project_message("run-prompt", &message, eui::MessageKind::Warning, false);
        self.set_status_left(message);
    }

    pub(super) fn report_application_command_result(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => self.set_status_left(self.application_run_ui.status.clone()),
            Err(error) => self.show_application_prompt(error),
        }
    }

    fn publish_application_run_diagnostic(&mut self, diagnostic: Option<String>) {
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
    fn publish_application_start_failure(&mut self, sequence: u64, error: String) {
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
    pub(super) fn current_live_gate(&self) -> AuthorStartGate {
        match self.current_live_gate_without_settings() {
            AuthorStartGate::Pending => AuthorStartGate::Pending,
            _ if self.project_settings.blocks_author_action() => AuthorStartGate::DraftActive,
            gate => gate,
        }
    }
    pub(super) fn current_live_gate_without_settings(&self) -> AuthorStartGate {
        self.current_live_gate_without_settings_with_pending(
            self.project_controller.has_pending_author_operation(),
        )
    }
    /// Shares all GUI Draft facts while allowing an ingress owner to omit its own
    /// external occupancy from the pending fact (never local commands/recovery).
    pub(super) fn current_live_gate_without_settings_with_pending(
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
            || self
                .blueprint_variables
                .as_ref()
                .is_some_and(|form| form.has_draft(scene))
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
    pub(super) fn author_start_gate(&self) -> AuthorStartGate {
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
    pub(super) fn settle_application_run_gate(&mut self) -> bool {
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
    pub(super) fn start_application_run(&mut self) -> Result<(), String> {
        self.start_application_run_with_debug(false)
    }
    pub(super) fn start_scene_behavior_preview(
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
        scene_editor_frontend::scene_camera::RunCameraPlan::from_source(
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
    pub(super) fn start_application_run_debug(&mut self) -> Result<(), String> {
        self.start_application_run_with_debug(true)
    }
    pub(super) fn start_application_run_with_debug(&mut self, debug: bool) -> Result<(), String> {
        self.start_application_target(
            super::ui_behavior_test::RunPurpose::Project,
            None,
            debug,
            None,
        )
    }
    pub(super) fn start_application_graph(
        &mut self,
        graph: crate::blueprint_actions::BlueprintEditContext,
    ) -> Result<(), String> {
        self.start_application_graph_with_debug(graph, false)
    }
    pub(super) fn start_application_graph_debug(
        &mut self,
        graph: crate::blueprint_actions::BlueprintEditContext,
    ) -> Result<(), String> {
        self.start_application_graph_with_debug(graph, true)
    }
    pub(super) fn start_application_graph_with_debug(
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

    pub(super) fn start_application_ui_test(&mut self, asset: db::AssetId) -> Result<(), String> {
        self.start_application_target(
            super::ui_behavior_test::RunPurpose::UiTest(asset),
            None,
            false,
            None,
        )
    }
    pub(super) fn start_application_event_once(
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
    pub(super) fn application_graph_target(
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
    pub(super) fn start_application_target(
        &mut self,
        purpose: super::ui_behavior_test::RunPurpose,
        explicit_entry: Option<blueprint_editor::NodeId>,
        debug_on_start: bool,
        editor_view: Option<scene_editor_frontend::scene_camera::EditorViewSnapshot>,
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
                Some(EditorKind::Scene | EditorKind::Prefab) => {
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
                                snapshot.document.node(*id).is_some_and(|node| {
                                    node.template == blueprint_editor::NodeTemplate::BeginPlay
                                })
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
            crate::author_run_service::AuthorRunEntry::GraphTrial(
                crate::author_run_service::TrialSelection {
                    project: graph.project,
                    asset: graph.asset,
                    project_revision: graph.project_revision,
                    document_revision: graph.document_revision,
                    definition,
                    graph: graph_id,
                    selected: trial_entry,
                },
            )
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
                    scene_editor_frontend::scene_camera::RunCameraPlan::from_source(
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
    pub(super) fn pause_application_run(&mut self) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("项目尚未完成运行准备")?;
        live.scene_presentation.retire_input();
        live.run.pause()?;
        live.host
            .synchronize_gate(RunState::Paused)
            .map_err(|error| error.to_string())?;
        self.application_run_ui.status = self
            .application_run_ui
            .visible_diagnostic
            .clone()
            .unwrap_or_else(|| "项目运行已暂停".into());
        Ok(())
    }
    pub(super) fn resume_application_run(&mut self) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("没有可继续的项目运行")?;
        live.run.resume()?;
        self.application_run_ui.request_runtime_progress();
        live.scene_presentation.retry_render();
        live.host
            .synchronize_gate(RunState::Running)
            .map_err(|error| error.to_string())?;
        self.application_run_ui.status = self
            .application_run_ui
            .visible_diagnostic
            .clone()
            .unwrap_or_else(|| "项目运行中".into());
        Ok(())
    }
    pub(super) fn stop_application_run(&mut self) {
        let ui_test = self.ui_behavior_test_asset().is_some();
        let quiet_once = matches!(
            self.application_run_ui.purpose,
            crate::application_run_control::RunPurpose::EventOnce(_)
        );
        self.application_run_ui.event_once_started = None;
        self.application_run_ui.event_once_paused = None;
        let restore_test_focus = self
            .application_run_ui
            .view
            .is_some_and(|view| self.declarative.runtime().scene().focused_widget() == Some(view));
        self.application_run_ui.deferred_start_input = None;
        self.application_run_ui.authorization_retry.clear();
        for (_, request) in self.application_run_ui.scene_read_queue.drain(..) {
            request.context.cancellation.cancel();
        }
        if let Some(preparing) = self.application_run_ui.preparing.take() {
            preparing.token.cancel();
            self.application_run_ui.automation_start_outcome =
                Some((preparing.sequence, Err("运行准备已取消".into())));
        }
        let stopped = self.application_run_ui.shared.borrow_mut().take();
        if let Some(mut live) = stopped {
            live.run.stop(&mut live.host);
            if live.authorized {
                let run = live.run.observe().run;
                let messages = live.host.take_outputs();
                for message in &messages {
                    if message.scope.run == run {
                        live.output_window.push(&message.message);
                    }
                }
                self.dispatch_application_messages(run, messages);
            }
            append_run_diagnostics(
                &mut self.run_output,
                &live.run.observe(),
                &mut self.application_run_ui.diagnostic_cursor,
            );
            self.application_run_ui
                .retired_scene_images
                .push(live.scene_presentation.clear());
        }
        self.application_run_ui.bound_session_generation = None;
        self.application_run_ui.scene_preview = None;
        self.application_run_ui.scene_camera_seed = None;
        self.application_run_ui.waiting_scene_presentation = false;
        self.application_run_ui.status = if self.ui_behavior_test_asset().is_some() {
            "界面测试已停止 · 记录已保留"
        } else {
            "项目运行已终止"
        }
        .into();
        self.run_output.stop();
        self.publish_application_run_diagnostic(None);
        if self.application_run_ui.view.take().is_some() {
            if self.application_run_ui.ui_test_window.is_some() {
                self.close_ui_behavior_test_view(restore_test_focus);
            } else {
                self.with_workbench_mut(|workbench| {
                    workbench.set_exclusive_body(None);
                });
            }
            if !ui_test
                && let Some(outcome) = self.editor_documents.restore_author_after_runtime(
                    &mut self.declarative,
                    &mut self.project_controller,
                )
            {
                self.apply_project_outcome(outcome);
            }
        }
        self.sync_editor_titlebar();
        if ui_test || quiet_once {
            self.application_run_ui.previous_focus_action = None;
            self.application_run_ui.previous_focus = None;
            return;
        }
        let action = self.application_run_ui.previous_focus_action.take();
        let restored = action
            .filter(|(asset, _)| {
                self.project_controller
                    .active_document()
                    .is_some_and(|(current, _)| current == *asset)
            })
            .and_then(|(_, action)| {
                self.editor_titlebar.as_ref().and_then(|(id, _)| {
                    self.declarative
                        .runtime()
                        .scene()
                        .with_widget(*id, |w| {
                            w.as_any()
                                .downcast_ref::<crate::titlebar_toolbar::TitlebarToolbar>()
                                .and_then(|toolbar| toolbar.action_id(action))
                        })
                        .flatten()
                })
            })
            .or_else(|| self.application_run_ui.previous_focus.take());
        self.application_run_ui.previous_focus = None;
        if let Some(id) = restored {
            self.declarative.runtime_mut().focus_widget(id);
        }
    }
    fn validate_deferred_application_run(
        &self,
        input: &crate::run_compile::PreparedRunInput,
        pending: &PreparingRun,
    ) -> Result<(), cell_project::ProjectSessionPortError> {
        use cell_project::{ProjectSessionErrorCode as Code, ProjectSessionPortError as Error};
        let conflict = || {
            Error::new(
                Code::RevisionConflict,
                "install run",
                "准备期间作者版本或会话已变化，请重新运行",
            )
        };
        if pending.sequence != self.application_run_ui.next_sequence
            || pending.token.is_cancelled()
            || pending.session_generation
                != self.project_controller.application_session_generation()
            || Some(pending.project) != self.project_controller.current_project_id()
            || pending.project != input.frozen.project
        {
            return Err(conflict());
        }
        let (session, revision, generation) =
            self.project_controller.application_run_install_source()?;
        if revision != input.frozen.project_revision || generation != pending.session_generation {
            return Err(conflict());
        }
        if session.author_cursor()? != input.frozen.author_cursor {
            return Err(conflict());
        }
        let assets = input
            .frozen
            .assets
            .keys()
            .map(|key| key.asset)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        session.authorize_asset_views(input.frozen.project, &assets, input.frozen.project_revision)
    }
    pub(super) fn install_deferred_application_run(&mut self) {
        let Some(ready) = self.application_run_ui.deferred_start_input.as_ref() else {
            return;
        };
        let Some(pending) = self.application_run_ui.preparing.as_ref() else {
            self.application_run_ui.deferred_start_input = None;
            return;
        };
        if pending.sequence != ready.sequence {
            self.application_run_ui.deferred_start_input = None;
            return;
        }
        // Cancellation and session retirement must discard compiled input even
        // while personal preferences are loading or an author retry is delayed.
        if pending.token.is_cancelled()
            || pending.sequence != self.application_run_ui.next_sequence
            || pending.session_generation
                != self.project_controller.application_session_generation()
            || Some(pending.project) != self.project_controller.current_project_id()
        {
            self.stop_application_run();
            return;
        }
        // Keep the existing compiled input and author retry budget intact. The
        // breakpoint task's Host completion waker resumes the preparation lane;
        // no frame, recompilation or global author-busy state is required.
        // A load error ends this wait; installation reports configuration().
        if self.project_controller.breakpoint_load_pending()
            || web_time::Instant::now() < ready.retry_at
        {
            return;
        }
        let Some(mut ready) = self.application_run_ui.deferred_start_input.take() else {
            return;
        };
        let Some(pending) = self.application_run_ui.preparing.as_ref() else {
            return;
        };
        if pending.sequence != ready.sequence {
            return;
        }
        match self.validate_deferred_application_run(&ready.input, pending) {
            Err(error)
                if error.code() == cell_project::ProjectSessionErrorCode::Busy
                    && ready.retries < 8 =>
            {
                let millis = 16u64 << ready.retries.min(3);
                ready.retries += 1;
                ready.retry_at = web_time::Instant::now() + Duration::from_millis(millis);
                self.application_run_ui.deferred_start_input = Some(ready);
            }
            Err(error) => {
                self.application_run_ui.preparing.take();
                self.publish_application_start_failure(ready.sequence, error.to_string());
            }
            Ok(()) => {
                let pending = self.application_run_ui.preparing.take().unwrap();
                match self.install_application_run(
                    ready.input,
                    pending.session_generation,
                    pending.debug_on_start,
                ) {
                    Ok(()) => {
                        self.application_run_ui.automation_start_outcome =
                            Some((pending.sequence, Ok(())))
                    }
                    Err(error) => self.publish_application_start_failure(pending.sequence, error),
                }
            }
        }
    }
    /// Consume preparation receipts independently of visible frames; never tick the VM or clock.
    pub(super) fn service_application_run_preparation(&mut self) -> bool {
        if let Some((key, result)) = self.application_run_ui.authorization_retry.poll() {
            let current = self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| {
                    live.run.observe().run == key.run
                        && live.run.observe().state == RunState::Running
                        && self.application_run_ui.bound_session_generation
                            == Some(key.session_generation)
                        && self.project_controller.application_session_generation()
                            == key.session_generation
                        && live.host.has_pending_builtins()
                });
            if current {
                if let Err(error) = result {
                    self.stop_application_run();
                    self.run_output
                        .fail(&format!("运行授权重试任务失败：{error}"));
                } else {
                    // The read result is only a wake. The ordinary continuation
                    // below reauthorizes the current source before any work.
                    self.application_run_ui.request_runtime_progress();
                }
            }
        }
        let before = (
            self.application_run_ui
                .preparing
                .as_ref()
                .map(|p| p.sequence),
            self.application_run_ui.bound_session_generation,
        );
        let mut consumed = false;
        if self
            .application_run_ui
            .bound_session_generation
            .is_some_and(|generation| {
                generation != self.project_controller.application_session_generation()
            })
            || self
                .application_run_ui
                .preparing
                .as_ref()
                .is_some_and(|preparing| {
                    Some(preparing.project) != self.project_controller.current_project_id()
                        || preparing.session_generation
                            != self.project_controller.application_session_generation()
                })
        {
            self.stop_application_run();
        }
        if let Some(completion) = self.application_run_ui.tasks.poll() {
            consumed = true;
            let result =
                completion
                    .map_err(|error| error.to_string())
                    .and_then(|(sequence, result)| {
                        let pending = self
                            .application_run_ui
                            .preparing
                            .as_ref()
                            .ok_or("运行准备已取消")?;
                        if pending.sequence != sequence || pending.token.is_cancelled() {
                            return Err("运行准备回执已过期".into());
                        }
                        result
                    });
            if let Some(preparing) = self.application_run_ui.preparing.as_ref() {
                match result {
                    Ok(input) => {
                        self.application_run_ui.deferred_start_input =
                            Some(crate::application_run_control::DeferredRunInput {
                                sequence: preparing.sequence,
                                input,
                                retries: 0,
                                retry_at: web_time::Instant::now(),
                            });
                    }
                    Err(error) => {
                        let sequence = preparing.sequence;
                        self.application_run_ui.preparing.take();
                        self.application_run_ui.deferred_start_input = None;
                        self.publish_application_start_failure(sequence, error);
                    }
                }
            }
        }
        self.install_deferred_application_run();
        consumed
            || before
                != (
                    self.application_run_ui
                        .preparing
                        .as_ref()
                        .map(|p| p.sequence),
                    self.application_run_ui.bound_session_generation,
                )
    }

    pub(super) fn update_application_run(&mut self, delta: f32) {
        // The normal UI update owns a frame spanning both advances and its
        // actions. Direct driver callers retain one explicit standalone turn.
        let standalone = !self.application_run_ui.library_advance.in_frame();
        if standalone {
            self.application_run_ui.library_advance.begin_frame();
        }
        self.advance_application_runtime(delta, true);
        if standalone {
            self.application_run_ui.library_advance.end_frame();
        }
    }
    pub(super) fn service_application_runtime_progress(&mut self) {
        // A genuine Host notification is an independent driver turn when no UI
        // frame is open. Retire its epoch afterwards; otherwise every future
        // notification would reuse the first turn's expired soft deadline.
        // Service re-entry inside a UI frame still shares that frame's quota.
        let standalone = !self.application_run_ui.library_advance.in_frame();
        if standalone {
            self.application_run_ui.library_advance.begin_frame();
        }
        self.advance_application_runtime(0., false);
        if standalone {
            self.application_run_ui.library_advance.end_frame();
        }
        self.sync_application_output();
        self.run_output.collect();
    }
    fn advance_application_runtime(&mut self, delta: f32, presentation: bool) {
        self.service_application_run_preparation();
        // There is no runtime source to authorize without a live run. Keep
        // preparation/receipt draining below, but do not contend with a preview
        // worker for a revision that will never be consumed.
        let source = self
            .application_run_ui
            .shared
            .borrow()
            .is_some()
            .then(|| self.project_controller.application_run_install_source());
        let mut visible_diagnostic = self
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .filter(|live| {
                matches!(
                    live.run.observe().state,
                    RunState::Stopped | RunState::Faulted | RunState::Paused
                )
            })
            .and(self.application_run_ui.visible_diagnostic.clone());
        if let Some(completion) = self.application_run_ui.scene_tasks.poll() {
            let active_read = self.application_run_ui.scene_read_active.take();
            match completion {
                Ok((run, sequence, result)) => {
                    if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut()
                        && live.run.observe().run == run
                        && let Err(error) = live.host.deliver_scene_preparation(sequence, result)
                    {
                        retain_application_failure(
                            &mut self.run_output,
                            &mut visible_diagnostic,
                            Some(run),
                            "场景准备回执失败",
                            error,
                        );
                    }
                }
                Err(error) => {
                    if let Some((run, sequence)) = active_read
                        && let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut()
                        && live.run.observe().run == run
                    {
                        retain_application_failure(
                            &mut self.run_output,
                            &mut visible_diagnostic,
                            Some(run),
                            "场景准备任务失败",
                            &error,
                        );
                        let _ = live
                            .host
                            .deliver_scene_preparation(sequence, Err(error.to_string()));
                    }
                }
            }
        }
        let mut authorization_error = None;
        let mut authorization_retry = None;
        let mut show_diagnostic_console = false;
        let mut shared = self.application_run_ui.shared.borrow_mut();
        if let Some(live) = shared.as_mut() {
            // Preparation only queues startup. Late notifications cannot take
            // its first time slice, but receipts still drain while debug-paused.
            let may_advance = presentation || live.run.has_started_normal_tick();
            live.authorized = false;
            let mut temporarily_unavailable = source.as_ref().is_some_and(|source| {
                source.as_ref().is_err_and(|error| {
                    matches!(
                        error.code(),
                        cell_project::ProjectSessionErrorCode::Busy
                            | cell_project::ProjectSessionErrorCode::RevisionConflict
                    )
                })
            });
            if let Some(Err(error)) = &source
                && !temporarily_unavailable
            {
                authorization_error = Some(format!("运行来源授权已失效：{error}"));
            }
            if let Some(Ok((session, revision, _))) = &source {
                if *revision != live.run.frozen_input().project_revision {
                    live.run.source_changed();
                }
                match session.author_cursor() {
                    Ok(cursor) if cursor != live.run.frozen_input().author_cursor => {
                        live.run.source_changed()
                    }
                    Ok(_) => {}
                    Err(error)
                        if matches!(
                            error.code(),
                            cell_project::ProjectSessionErrorCode::Busy
                                | cell_project::ProjectSessionErrorCode::RevisionConflict
                        ) =>
                    {
                        temporarily_unavailable = true
                    }
                    Err(error) => {
                        authorization_error = Some(format!("运行作者授权已失效：{error}"))
                    }
                }
                // A Busy cursor cannot be followed by an asset grant in this frame.
                if !temporarily_unavailable && authorization_error.is_none() {
                    let assets = live
                        .run
                        .frozen_input()
                        .assets
                        .keys()
                        .map(|key| key.asset)
                        .collect::<std::collections::BTreeSet<_>>()
                        .into_iter()
                        .collect::<Vec<_>>();
                    match session.authorize_asset_views(
                        live.run.frozen_input().project,
                        &assets,
                        *revision,
                    ) {
                        Ok(()) if !temporarily_unavailable && authorization_error.is_none() => {
                            live.authorized = true
                        }
                        Ok(()) => {}
                        Err(error)
                            if matches!(
                                error.code(),
                                cell_project::ProjectSessionErrorCode::Busy
                                    | cell_project::ProjectSessionErrorCode::RevisionConflict
                            ) =>
                        {
                            temporarily_unavailable = true
                        }
                        Err(error) => {
                            authorization_error = Some(format!("运行授权已失效：{error}"))
                        }
                    }
                }
            }
            if live.authorized {
                self.application_run_ui.authorization_retry.clear();
            } else if temporarily_unavailable
                && authorization_error.is_none()
                && live.run.observe().state == RunState::Running
                && live.host.has_pending_builtins()
            {
                // A genuine suspended builtin exists (possibly from explicit
                // debug execution), so this never bootstraps ordinary startup.
                if let Some(generation) = self.application_run_ui.bound_session_generation {
                    authorization_retry = Some((
                        crate::application_run_authorization_retry::RetryKey {
                            run: live.run.observe().run,
                            session_generation: generation,
                        },
                        live.run.frozen_input().project,
                        source
                            .as_ref()
                            .and_then(|s| s.as_ref().ok())
                            .map(|(_, revision, _)| *revision)
                            .unwrap_or(live.run.frozen_input().project_revision),
                        live.run
                            .frozen_input()
                            .assets
                            .keys()
                            .map(|k| k.asset)
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect::<Vec<_>>(),
                    ));
                }
            }
            if !live.authorized {
                visible_diagnostic = None;
                live.host.scene_host.cancel_camera_navigation();
                live.scene_presentation.retire_input();
                if let Some(owner) = live.focused.take() {
                    let _ = live.host.blur_owner(owner);
                }
                live.platform = Default::default();
                live.flush_input = false;
            }
            // Source admission stays in the editor; the shared driver owns the
            // same budget, completion, domain sampling and VM advance sequence.
            let state = live.run.observe().state;
            let needs_epoch = live.authorized
                && ((may_advance && state == RunState::Running)
                    || (matches!(state, RunState::Running | RunState::Paused)
                        && live.host.builtin_work_ready()));
            let epoch = if needs_epoch {
                self.application_run_ui.library_advance.work_epoch()
            } else {
                None
            };
            if presentation && may_advance && live.authorized && state == RunState::Running {
                live.host
                    .scene_host
                    .set_audio_listener_fallback(live.scene_presentation.audio_listener_pose());
            }
            let dt = Duration::try_from_secs_f32(delta.max(0.)).unwrap_or(Duration::ZERO);
            match live.run.drive_frame(
                &mut live.host.core,
                dt,
                cell_player::driver::AdvanceOptions {
                    authorized: live.authorized,
                    may_advance,
                    presentation,
                },
                epoch,
            ) {
                Ok(report) => {
                    if let Some(tick) = report.tick
                        && self.application_run_ui.event_once_started.is_some()
                    {
                        self.application_run_ui.event_once_steps = self
                            .application_run_ui
                            .event_once_steps
                            .saturating_add(tick.steps);
                    }
                    if report.request_progress {
                        self.application_run_ui.request_runtime_progress();
                    }
                }
                Err(error) => {
                    if let Some(tick) = error.partial_tick
                        && self.application_run_ui.event_once_started.is_some()
                    {
                        self.application_run_ui.event_once_steps = self
                            .application_run_ui
                            .event_once_steps
                            .saturating_add(tick.steps);
                    }
                    retain_application_failure(
                        &mut self.run_output,
                        &mut visible_diagnostic,
                        Some(live.run.observe().run),
                        error.stage.label(),
                        error.message,
                    );
                }
            }
            let observation = live.run.observe();
            let display_enabled = live.host.diagnostic_enabled()
                && matches!(observation.state, RunState::Running | RunState::Paused);
            let stamp = (
                observation.run,
                live.host.diagnostic_generation(),
                live.host.diagnostic_grant_generation(),
                display_enabled,
            );
            if live.authorized && self.application_run_ui.diagnostic_display_stamp != Some(stamp) {
                let snapshot = live
                    .host
                    .diagnostic_snapshot(observation.run, observation.state);
                if !snapshot.rows.is_empty()
                    && self.application_run_ui.diagnostic_output_run != Some(observation.run)
                {
                    self.application_run_ui.diagnostic_output_run = Some(observation.run);
                    show_diagnostic_console = true;
                }
                self.run_output.set_library_progress(Some(snapshot));
                self.application_run_ui.diagnostic_display_stamp = Some(stamp);
            } else if !live.authorized {
                self.run_output.set_library_progress(None);
                self.application_run_ui.diagnostic_display_stamp = None;
            }
            let ui_access = live
                .authorized
                .then(|| {
                    live.host
                        .ui_value_snapshot(observation.run, observation.state)
                })
                .flatten();
            if ui_access.is_some()
                && self.application_run_ui.diagnostic_output_run != Some(observation.run)
            {
                self.application_run_ui.diagnostic_output_run = Some(observation.run);
                show_diagnostic_console = true;
            }
            self.run_output.set_library_ui_access(ui_access);
            let animator_access = live
                .authorized
                .then(|| {
                    live.host
                        .scene_animator_snapshot(observation.run, observation.state)
                })
                .flatten();
            if animator_access.is_some()
                && self.application_run_ui.diagnostic_output_run != Some(observation.run)
            {
                self.application_run_ui.diagnostic_output_run = Some(observation.run);
                show_diagnostic_console = true;
            }
            self.run_output.set_library_animator_access(animator_access);
            let public_access = live
                .authorized
                .then(|| {
                    live.host
                        .public_number_snapshot(observation.run, observation.state)
                })
                .flatten();
            if public_access.is_some()
                && self.application_run_ui.diagnostic_output_run != Some(observation.run)
            {
                self.application_run_ui.diagnostic_output_run = Some(observation.run);
                show_diagnostic_console = true;
            }
            self.run_output
                .set_library_public_number_access(public_access);

            append_run_diagnostics(
                &mut self.run_output,
                &observation,
                &mut self.application_run_ui.diagnostic_cursor,
            );
            self.application_run_ui.status = match observation.state {
                RunState::Running if observation.source_stale => "项目运行中 · 作者来源已变化",
                RunState::Running => "项目运行中",
                RunState::Paused => "项目运行已暂停",
                RunState::Completed => "项目运行已完成",
                RunState::Stopped => "项目运行已终止",
                RunState::Faulted => "项目运行故障",
                RunState::Preparing => "正在准备项目运行",
            }
            .into();
            if matches!(
                self.application_run_ui.purpose,
                crate::application_run_control::RunPurpose::UiTest(_)
            ) {
                self.application_run_ui.status = self
                    .application_run_ui
                    .status
                    .replace("项目运行", "界面测试");
            }
            if live.authorized
                && self.application_run_ui.bound_session_generation
                    == Some(self.project_controller.application_session_generation())
                && Some(live.run.frozen_input().project)
                    == self.project_controller.current_project_id()
                && let Some(diagnostic) = observation
                    .diagnostics
                    .last()
                    .filter(|_| visible_diagnostic.is_none())
            {
                let message = super::automation_runtime::bounded_start_diagnostic(&format!(
                    "运行诊断：{}",
                    diagnostic.message
                ));
                self.application_run_ui.status = message.clone();
                visible_diagnostic = Some(message);
            }
            for request in live.host.scene_host.take_preparation_requests() {
                self.application_run_ui
                    .scene_read_queue
                    .push_back((live.run.observe().run, request));
            }
        }
        let authorized = shared.as_ref().is_some_and(|live| live.authorized);
        drop(shared);
        if let Some((key, project, revision, assets)) = authorization_retry
            && let Some(session) = self
                .project_controller
                .application_authorization_retry_source(project, key.session_generation)
            && let Err(error) = self
                .application_run_ui
                .authorization_retry
                .request(key, session, project, revision, assets)
        {
            self.stop_application_run();
            self.run_output
                .fail(&format!("运行授权重试派发失败：{error}"));
        }
        if show_diagnostic_console {
            self.show_run_output();
            self.refresh_ui_test_layer_context();
        }
        // Busy source/cursor/authorization probes leave the original immutable read queued.
        // No failed receipt or new grant is fabricated; the next eligible frame retries it.
        // Terminal failures below retire the run and cancel its queued requests normally.
        if authorized && !self.application_run_ui.scene_tasks.is_pending() {
            while let Some((run, request)) = self.application_run_ui.scene_read_queue.pop_front() {
                if request.context.cancellation.is_cancelled() {
                    continue;
                }
                let input = self
                    .application_run_ui
                    .shared
                    .borrow()
                    .as_ref()
                    .filter(|live| live.run.observe().run == run)
                    .map(|live| live.host.frozen_input().clone());
                let Some(input) = input else {
                    request.context.cancellation.cancel();
                    continue;
                };
                let sequence = request.sequence;
                let result = if let Some(Ok((session, _, _))) = &source {
                    let session = session.clone();
                    let cache = self.project_controller.application_resource_cache();
                    self.application_run_ui
                        .scene_tasks
                        .dispatch(move || async move {
                            let result = crate::frozen_scene_input::prepare_scene_with_cache(
                                &input.frozen,
                                session.as_ref(),
                                request.key,
                                request.context,
                                Some(cache),
                            )
                            .await;
                            (run, sequence, result)
                        })
                        .map_err(|e| e.to_string())
                } else {
                    Err("场景准备的项目会话已结束".into())
                };
                match result {
                    Ok(_) => self.application_run_ui.scene_read_active = Some((run, sequence)),
                    Err(error) => {
                        retain_application_failure(
                            &mut self.run_output,
                            &mut visible_diagnostic,
                            Some(run),
                            "场景准备派发失败",
                            &error,
                        );
                        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut()
                            && live.run.observe().run == run
                        {
                            let _ = live.host.deliver_scene_preparation(sequence, Err(error));
                        }
                    }
                }
                break;
            }
        }
        if presentation {
            self.apply_application_focus_intents();
        }
        if let Some(error) = authorization_error {
            let run = self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .map(|live| live.run.observe().run);
            retain_application_failure(
                &mut self.run_output,
                &mut visible_diagnostic,
                run,
                "运行授权失败",
                &error,
            );
            self.stop_application_run();
            self.application_run_ui.status = error;
        }
        self.publish_application_run_diagnostic(visible_diagnostic);
        self.finish_event_once_if_ready();
        if presentation && let Some(view) = self.application_run_ui.view {
            crate::application_run_surface::ApplicationRunSurface::invalidate_changed_view(
                self.declarative.runtime_mut().scene_mut(),
                view,
            );
        }
    }
    fn install_application_run(
        &mut self,
        input: Arc<crate::run_compile::PreparedRunInput>,
        generation: u64,
        debug_on_start: bool,
    ) -> Result<(), String> {
        let breakpoint_bindings = crate::debug_breakpoints::binding::bind_configuration(
            self.project_controller.breakpoint_configuration()?,
            &input,
        )?;
        let mut scene_presentation =
            crate::runtime_scene_surface::RuntimeScenePresentation::default();
        if input.entry == crate::run_compile::RunEntryKind::Scene {
            let scene = input
                .scenes
                .get(&input.frozen.root)
                .ok_or("运行根场景未准备")?;
            let plan = scene_editor_frontend::scene_camera::RunCameraPlan::from_source(
                &scene.source.scene,
                &scene.source.projection,
                self.application_run_ui.scene_camera_seed,
            )?;
            scene_presentation.install_camera_plan(plan);
        }
        let registry = crate::author_run_service::runtime_registry()?;
        let ui_host = crate::runtime_ui_host::RuntimeUiHost::new(
            input.clone(),
            registry,
            self.declarative.runtime().scene().font_atlas(),
            self.declarative.runtime().scene().image_atlas(),
            self.declarative.theme(),
        );
        let mut host =
            crate::application_runtime_host::ApplicationRuntimeHost::new(input.clone(), ui_host)?;
        host.set_runtime_progress_waker(self.application_run_ui.runtime_progress_waker.clone());
        host.scene_host.set_audio_device(self.audio_device.clone());
        host.scene_host
            .set_audio_listener_fallback(scene_presentation.audio_listener_pose());
        let mut bounds = math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        self.with_workbench_mut(|workbench| {
            let rect = workbench.bounds();
            bounds = math::Rect::from_min_max(
                rect.min + Vec2::new(0., workbench.style().title_bar_height.min(rect.height())),
                rect.max,
            );
        });
        for region in ["main", "left", "right"] {
            host.set_region_size(region, Vec2::new(bounds.width(), bounds.height()))
                .map_err(|error| error.to_string())?;
        }
        host.scene_preview = self.application_run_ui.scene_preview.is_some();
        host.scene_host.gate_effect_presentation = !matches!(
            self.application_run_ui.purpose,
            crate::application_run_control::RunPurpose::EventOnce(_)
        );
        #[cfg(test)]
        let mut run = crate::application_run::ApplicationRun::start_with_test_limits(
            input.clone(),
            &mut host,
            breakpoint_bindings.policies.clone(),
            self.application_run_ui
                .test_run_limits
                .clone()
                .unwrap_or_default(),
        )?;
        #[cfg(not(test))]
        let mut run = crate::application_run::ApplicationRun::start_with_debug_policies(
            input.clone(),
            &mut host,
            breakpoint_bindings.policies.clone(),
        )?;
        self.breakpoint_binding.installed(
            run.observe().run,
            self.project_controller.application_session_generation(),
            breakpoint_bindings,
        );
        let debug_lease = if debug_on_start {
            let epoch = self
                .application_run_ui
                .library_advance
                .work_epoch()
                .ok_or("运行驱动预算代次耗尽")?;
            host.begin_library_advance_for_epoch(epoch);
            match run.debug_on_start(self.application_run_ui.next_sequence, &mut host) {
                Ok(lease) => {
                    if let Err(error) = host.synchronize_gate(RunState::Paused) {
                        run.stop(&mut host);
                        return Err(error.to_string());
                    }
                    lease
                }
                Err(error) => {
                    run.stop(&mut host);
                    return Err(error);
                }
            }
        } else {
            None
        };
        if let Some(message) = self.declarative.output().id("blueprint-messages") {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(message, |widget| {
                    if let Some(host) = widget
                        .as_any_mut()
                        .downcast_mut::<crate::blueprint_messages::BlueprintMessages>(
                    ) {
                        host.message.destroy(None);
                    }
                });
        }
        let run_id = run.observe().run;
        let source_name = input
            .frozen
            .assets
            .get(&input.frozen.root)
            .map(|source| {
                source
                    .path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or(source.path.as_str())
            })
            .unwrap_or("当前资源")
            .to_owned();
        let quiet_once = matches!(
            self.application_run_ui.purpose,
            crate::application_run_control::RunPurpose::EventOnce(_)
        );
        let mut surface_id = None;
        let label = if quiet_once {
            self.application_run_ui.event_once_started = Some(web_time::Instant::now());
            self.application_run_ui.event_once_paused = None;
            self.application_run_ui.event_once_steps = 0;
            format!("触发事件一次 · {source_name}")
        } else {
            let surface = crate::application_run_surface::ApplicationRunSurface::widget(
                self.application_run_ui.shared.clone(),
            );
            surface_id = Some(surface.id());
            if let Some(asset) = self.ui_behavior_test_asset() {
                if let Err(error) = self.install_ui_behavior_test_view(surface, asset, run_id) {
                    run.stop(&mut host);
                    return Err(error);
                }
                format!("界面 · {source_name}")
            } else {
                self.with_workbench_mut(|workbench| {
                    workbench.set_exclusive_body(Some(surface));
                });
                format!("运行 · {source_name}")
            }
        };
        self.run_output
            .register_runtime_sources(run_id, &input.frozen);
        self.run_output.begin(run_id, &label);
        self.application_run_ui.diagnostic_output_run = None;
        self.application_run_ui.diagnostic_display_stamp = None;
        *self.application_run_ui.shared.borrow_mut() = Some(LiveApplicationUi {
            output_window: crate::run_observation::RunOutputWindow::new(run_id),
            run,
            host,
            scene_presentation,
            scene_presentation_owner: None,
            bounds,
            regions: BTreeMap::new(),
            focused: None,
            platform: Default::default(),
            surface_visible: true,
            window_focused: self.declarative.runtime().scene().is_window_focused(),
            flush_input: false,
            authorized: true,
        });
        self.application_run_ui.bound_session_generation = Some(generation);
        self.application_run_ui.view = surface_id;
        self.application_run_ui.status = if self.ui_behavior_test_asset().is_some() {
            "界面测试中"
        } else {
            "项目运行中"
        }
        .into();
        if let Some(id) = surface_id {
            self.declarative.runtime_mut().focus_widget(id);
        }
        self.refresh_ui_test_layer_context();
        if debug_on_start && let Err(error) = self.adopt_debug_start(debug_lease) {
            // Runtime installation already succeeded and its real startup
            // task remains paused. A transient inspection/panel failure
            // cannot turn that accepted run into a failed startup receipt.
            self.application_run_ui.status =
                format!("运行已在启动边界暂停，调试面板暂不可用：{error}");
            self.show_project_message(
                "run-prompt",
                self.application_run_ui.status.clone(),
                eui::MessageKind::Warning,
                false,
            );
        }
        Ok(())
    }

    pub(super) fn apply_application_viewport_action(&mut self, action: &UiAction) -> bool {
        let Some(view) = self.application_run_ui.view else {
            return false;
        };
        if action.source != view {
            return false;
        }
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return false;
        };
        if !live.authorized
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != RunState::Running
            || live.host.scene_host.active_scene().is_none()
        {
            return false;
        }
        let result = live.scene_presentation.apply_action(action, view);
        drop(shared);
        match result {
            Ok(changed) => changed,
            Err(error) => {
                let message = format!("运行视图操作失败：{error}");
                self.application_run_ui.status = message.clone();
                self.show_application_prompt(message);
                false
            }
        }
    }
    pub(super) fn encode_application_scene(&mut self, post: &mut eui_winit::UiSurfaceGpuFrame<'_>) {
        for image in self.application_run_ui.retired_scene_images.drain(..) {
            post.frame.images.unregister(image);
        }
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return;
        };
        let Some(owner) = live.host.scene_host.active_scene() else {
            if live.scene_presentation_owner.take().is_some() {
                live.scene_presentation.release_image(&mut post.frame);
            }
            return;
        };
        if !live.authorized || !live.surface_visible {
            return;
        }
        let source = match live.host.scene_host.render_source(owner) {
            Ok(source) => source,
            Err(error) => {
                retain_scene_render_failure(
                    &mut self.run_output,
                    &mut self.application_run_ui.visible_diagnostic,
                    &mut self.application_run_ui.status,
                    live,
                    format!("场景已失效：{error}"),
                );
                return;
            }
        };
        if live.scene_presentation_owner != Some(owner) {
            let initialized = live.scene_presentation.arrange(live.bounds).and_then(|_| {
                let snapshot =
                    scene_editor_frontend::scene_execution::SceneRenderSource::render_snapshot(
                        &source,
                    )
                    .ok_or("运行场景尚未就绪")?;
                let plan = scene_editor_frontend::scene_camera::RunCameraPlan::from_source(
                    &snapshot.source.scene,
                    snapshot.projection,
                    self.application_run_ui.scene_camera_seed,
                )?;
                live.scene_presentation.install_camera_plan(plan);
                Ok(())
            });
            if let Err(error) = initialized {
                retain_scene_render_failure(
                    &mut self.run_output,
                    &mut self.application_run_ui.visible_diagnostic,
                    &mut self.application_run_ui.status,
                    live,
                    format!("观察范围无效：{error}"),
                );
                return;
            }
            live.scene_presentation_owner = Some(owner);
        }
        let receipt = source.presentation_receipt();
        let waiting = source.waiting_animators();
        let textures = match cell_player::scene::execution_view::resolve_world_textures(
            post,
            live.host.world_ui_outputs(owner),
        ) {
            Ok(t) => t,
            Err(error) => {
                retain_scene_render_failure(
                    &mut self.run_output,
                    &mut self.application_run_ui.visible_diagnostic,
                    &mut self.application_run_ui.status,
                    live,
                    error,
                );
                return;
            }
        };
        match live
            .scene_presentation
            .encode(&mut post.frame, live.bounds, &source, &textures)
        {
            Err(error) => {
                retain_scene_render_failure(
                    &mut self.run_output,
                    &mut self.application_run_ui.visible_diagnostic,
                    &mut self.application_run_ui.status,
                    live,
                    error,
                );
            }
            Ok(true) => {
                live.host.scene_host.effects_presented(receipt);
                if self.application_run_ui.waiting_scene_presentation
                    && self.application_run_ui.visible_diagnostic.is_none()
                {
                    self.application_run_ui.status =
                        if live.run.observe().state == RunState::Paused {
                            "已暂停"
                        } else if self.application_run_ui.scene_preview.is_some() {
                            "场景预览中"
                        } else {
                            "项目运行中"
                        }
                        .into();
                    self.application_run_ui.waiting_scene_presentation = false;
                }
            }
            Ok(false) => {
                if waiting > 0 && self.application_run_ui.visible_diagnostic.is_none() {
                    self.application_run_ui.status =
                        "正在准备机械/特效首帧，相关动画等待呈现".into();
                    self.application_run_ui.waiting_scene_presentation = true;
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "sync_debug_budget_tests.rs"]
mod sync_debug_budget_tests;

impl CellEditor {
    pub(super) fn application_clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        if self.declarative.runtime().scene().focused_widget() != self.application_run_ui.view {
            return None;
        }
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref()?;
        if live.bounds.width() <= 0.
            || live.bounds.height() <= 0.
            || !live.authorized
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != RunState::Running
        {
            return None;
        }
        let root = live.focused?;
        let owner = live.host.effective_focused_owner(root).unwrap_or(root);
        live.host.driver(owner).ok()?.clipboard_context()
    }
    pub(super) fn complete_application_clipboard(
        &mut self,
        completion: &eui::ClipboardCompletion,
    ) -> bool {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return false;
        };
        if live.bounds.width() <= 0.
            || live.bounds.height() <= 0.
            || !live.authorized
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != RunState::Running
            || self.declarative.runtime().scene().focused_widget() != self.application_run_ui.view
        {
            return false;
        }
        let Some(root) = live.focused else {
            return false;
        };
        let owner = live.host.effective_focused_owner(root).unwrap_or(root);
        let Ok(driver) = live.host.driver_mut(owner) else {
            return false;
        };
        if driver.scene().clipboard_session() != completion.session {
            return false;
        }
        if driver
            .complete_clipboard(completion.clone())
            .unwrap_or(false)
        {
            live.flush_input = true;
        }
        true
    }
    pub(super) fn finish_application_input_batch(&mut self) {
        let navigation_warning = self.application_run_ui.view.and_then(|view| {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(view, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<crate::application_run_surface::ApplicationRunSurface>()
                        .and_then(|surface| {
                            surface.finish_input_batch();
                            surface.take_navigation_warning()
                        })
                })
                .flatten()
        });
        if let Some(warning) = navigation_warning {
            self.show_application_prompt(format!("运行视图操作失败：{warning}"));
        }
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            let owners = live
                .host
                .renderables()
                .into_iter()
                .map(|entry| entry.owner)
                .chain(live.host.world_ui_owners())
                .map(|owner| live.host.effective_focused_owner(owner).unwrap_or(owner))
                .collect::<std::collections::BTreeSet<_>>();
            for owner in owners {
                let _ = live.host.finish_input_batch(owner);
            }
        }
    }
    pub(super) fn merge_application_platform(&mut self, frame: &mut UiFrame) {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return;
        };
        let mut platform = std::mem::take(&mut live.platform);
        if live.bounds.width() > 0.
            && live.bounds.height() > 0.
            && live.authorized
            && live.surface_visible
            && live.window_focused
            && self.declarative.runtime().scene().focused_widget() == self.application_run_ui.view
            && live.run.observe().state == RunState::Running
        {
            frame.ime_position = platform.ime_position;
            if platform.cursor_icon.is_some() {
                frame.cursor_icon = platform.cursor_icon;
            }
            frame
                .clipboard_requests
                .append(&mut platform.clipboard_requests);
            if platform.clipboard_text.is_some() {
                frame.clipboard_text = platform.clipboard_text;
            }
        }
        frame.animations_active |= platform.animations_active;
    }
}

impl CellEditor {
    fn apply_application_focus_intents(&mut self) {
        let mut focus_outer = None;
        let mut shared = self.application_run_ui.shared.borrow_mut();
        if let Some(live) = shared.as_mut() {
            let intents = if live.authorized || live.run.observe().state != RunState::Running {
                live.host.take_focus_intents()
            } else {
                Vec::new()
            };
            let outer_focus = self.declarative.runtime().scene().focused_widget();
            if live.authorized
                && live.surface_visible
                && live.window_focused
                && live.run.observe().state == RunState::Running
                && (outer_focus.is_none() || outer_focus == self.application_run_ui.view)
            {
                for intent in intents {
                    if live.host.input_lease(intent.owner).ok() != Some(intent) {
                        continue;
                    }
                    if let Some(previous) = live.focused.filter(|owner| *owner != intent.owner) {
                        let _ = live.host.blur_owner(previous);
                    }
                    if let Ok(driver) = live.host.driver_mut(intent.owner)
                        && driver.set_host_focus(true).is_err()
                    {
                        continue;
                    }
                    live.focused = Some(intent.owner);
                    focus_outer = self.application_run_ui.view;
                }
            }
        }
        drop(shared);
        if let Some(view) = focus_outer {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .request_focus(view);
        }
    }
}

impl CellEditor {
    pub(super) fn application_input_owned(&self) -> bool {
        self.application_run_ui
            .view
            .is_some_and(|view| self.declarative.runtime().scene().focused_widget() == Some(view))
            && self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| live.surface_visible)
    }
}

/// A transient writer lock is retryable only for this bounded immutable read.
/// The caller retains the original ProjectRevision and compares the first cursor.

impl CellEditor {
    /// GUI and Bridge revoke the same current Run capability. This only
    /// reduces runtime authority; it never writes or undoes author content.
    pub(super) fn revoke_application_library_diagnostics(
        &mut self,
        run: ::blueprint::RunId,
        expected_generation: u64,
    ) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("运行已结束，未撤销其他运行的权限")?;
        let observation = live.run.observe();
        if observation.run != run
            || !matches!(observation.state, RunState::Running | RunState::Paused)
        {
            return Err("运行身份已改变，未撤销其他运行的权限".into());
        }
        live.host
            .revoke_diagnostics(expected_generation)
            .map_err(|error| error.to_string())?;
        self.run_output
            .set_library_progress(Some(live.host.diagnostic_snapshot(run, observation.state)));
        self.application_run_ui.request_runtime_progress();
        Ok(())
    }
}

impl CellEditor {
    /// Original current Run and generation are shared by GUI and Bridge controls.
    pub(super) fn revoke_application_ui_value(
        &mut self,
        run: ::blueprint::RunId,
        expected: u64,
    ) -> Result<(), String> {
        self.revoke_application_object_access(run, expected, None)
    }
    pub(super) fn revoke_application_scene_animator(
        &mut self,
        run: ::blueprint::RunId,
        expected: u64,
        access: crate::application_runtime_host::SceneAnimatorAccess,
    ) -> Result<(), String> {
        self.revoke_application_object_access(run, expected, Some(access))
    }
    fn revoke_application_object_access(
        &mut self,
        run: ::blueprint::RunId,
        expected: u64,
        animator: Option<crate::application_runtime_host::SceneAnimatorAccess>,
    ) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("对象函数运行已结束")?;
        let observation = live.run.observe();
        if observation.run != run
            || !matches!(observation.state, RunState::Running | RunState::Paused)
        {
            return Err("对象函数运行身份已改变".into());
        }
        let (revoked, changed) = if let Some(access) = animator {
            let before = live.host.scene_animator_snapshot(run, observation.state);
            let revoked = live.host.revoke_scene_animator(run, expected, access);
            let after = live.host.scene_animator_snapshot(run, observation.state);
            let changed = revoked.is_ok() || before != after;
            if changed {
                self.run_output.set_library_animator_access(after);
            }
            (revoked, changed)
        } else {
            let before = live.host.ui_value_snapshot(run, observation.state);
            let revoked = live.host.revoke_ui_value(run, expected);
            let after = live.host.ui_value_snapshot(run, observation.state);
            let changed = revoked.is_ok() || before != after;
            if changed {
                self.run_output.set_library_ui_access(after);
            }
            (revoked, changed)
        };
        // A pending data demand may already contain an authorized Query result.
        // Recheck that demand on its next slice, without erasing committed values.
        // Generation exhaustion also closes the grant before returning an error.
        let invalidated = changed.then(|| live.run.session_mut().notify_library_query_changed());
        if changed {
            self.application_run_ui.request_runtime_progress();
        }
        drop(shared);
        if let Some(Err(error)) = invalidated {
            // Revocation must remain effective even when a checked epoch cannot
            // advance. Retire the original Run rather than resume a stale demand.
            let message = format!("对象函数权限已撤销，查询缓存失效失败，运行已终止：{error}");
            self.stop_application_run();
            self.run_output.fail(&message);
            return Err(message);
        }
        revoked.map_err(|error| error.to_string())
    }
}

impl CellEditor {
    pub(super) fn revoke_application_public_number(
        &mut self,
        run: ::blueprint::RunId,
        expected: u64,
        access: crate::application_runtime_host::PublicNumberAccess,
    ) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("公开属性函数运行已结束")?;
        let observation = live.run.observe();
        if observation.run != run
            || !matches!(observation.state, RunState::Running | RunState::Paused)
        {
            return Err("公开属性函数运行身份已改变".into());
        }
        let before = live.host.public_number_snapshot(run, observation.state);
        let revoked = live.host.revoke_public_number(run, expected, access);
        let after = live.host.public_number_snapshot(run, observation.state);
        let changed = revoked.is_ok() || before != after;
        let invalidated = changed.then(|| live.run.session_mut().notify_library_query_changed());
        if changed {
            self.run_output.set_library_public_number_access(after);
            self.application_run_ui.request_runtime_progress();
        }
        drop(shared);
        if let Some(Err(error)) = invalidated {
            let message = format!("公开属性函数权限已撤销，查询缓存失效失败，运行已终止：{error}");
            self.stop_application_run();
            self.run_output.fail(&message);
            return Err(message);
        }
        revoked.map_err(|error| error.to_string())
    }
}
