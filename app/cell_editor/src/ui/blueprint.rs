//! Unified Blueprint editing and execution routing. All author writes use ProjectSession.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use cell_project::ProjectSessionErrorCode;

impl CellEditor {
    pub(super) fn show_blueprint_warning(
        &mut self,
        context: Option<crate::blueprint_actions::BlueprintEditContext>,
        message: &str,
    ) {
        self.blueprint_views
            .set_operation_feedback(context, Some(message.to_owned()));
        self.show_project_message("blueprint-input", message, eui::MessageKind::Warning, false);
    }

    pub(super) fn process_blueprint_navigation(&mut self, input: &InputFrame) {
        self.process_blueprint_breakpoint_shortcut(input);
        self.blueprint_views.begin_navigation_frame();
        if let Some(views) = &self.shared_event_navigation.views {
            views.begin_navigation_frame();
            let scene = self.declarative.runtime_mut().scene_mut();
            if let Some(canvas) = views.debug_canvas_widget()
                && let Some(point) = input
                    .pointer_position()
                    .filter(|point| scene.hit_test_widget(*point) == Some(canvas))
            {
                Self::apply_blueprint_navigation(views, scene, input, point);
            }
            return;
        }
        let overlay_focused = self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .next()
            .is_some();
        if let Some(trial) = &self.application_run_ui.graph_trial_canvas {
            let views = &trial.views;
            views.begin_navigation_frame();
            let scene = self.declarative.runtime_mut().scene_mut();
            let Some(canvas) = views.debug_canvas_widget().filter(|_| !overlay_focused) else {
                return;
            };
            if let Some(point) = input.pointer_position().filter(|point| {
                scene.overlay_manager().topmost_blocking(*point).is_none()
                    && scene.hit_test_widget(*point) == Some(canvas)
            }) {
                Self::apply_blueprint_navigation(views, scene, input, point);
            }
            return;
        }
        if !self.editor_area_visible() || overlay_focused {
            return;
        }
        let Some(geometry) = self.blueprint_views.canvas_geometry() else {
            return;
        };
        let focused = self.declarative.runtime().scene().focused_widget() == Some(geometry.widget);
        if focused && !self.text_editor_focused() {
            if input.just_triggered("blueprint.run")
                && !input.active("shortcut.command")
                && !input.just_triggered("view.blueprint-maximize")
            {
                self.handle_blueprint_command("blueprint-run");
            }
            if input.just_triggered("blueprint.reset_view") {
                self.handle_blueprint_command("blueprint-fit");
            }
        }
        let Some(point) = input
            .pointer_position()
            .filter(|p| geometry.screen_to_document(*p).is_some())
        else {
            return;
        };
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
        if !self
            .editor_documents
            .canvas_point_available(&self.declarative, point)
        {
            return;
        }
        Self::apply_blueprint_navigation(
            &self.blueprint_views,
            self.declarative.runtime_mut().scene_mut(),
            input,
            point,
        );
    }

    fn apply_blueprint_navigation(
        views: &blueprint_editor_frontend::blueprint_surface::BlueprintViews,
        scene: &mut eui::UiScene,
        input: &InputFrame,
        point: Vec2,
    ) {
        let pixel_pan = input.axis2d("blueprint.canvas.pan_pixel_scroll");
        let pixel_zoom = input.axis2d("blueprint.canvas.zoom_pixel_scroll");
        let pan = pixel_pan + input.axis2d("blueprint.canvas.pan_trackpad");
        let scroll_zoom = pixel_zoom.y + input.axis2d("blueprint.canvas.zoom_trackpad").y;
        let wheel = input.axis1d("blueprint.canvas.zoom_wheel");
        let pinch = input.axis1d("blueprint.canvas.zoom_pinch");
        let suppress_wheel = pixel_pan != Vec2::ZERO || pixel_zoom != Vec2::ZERO || wheel != 0.;
        if suppress_wheel || pan != Vec2::ZERO || scroll_zoom != 0. || pinch != 0. {
            // Exponential zoom makes the same scroll distance produce the same scale ratio
            // regardless of how the OS batches the trackpad samples.
            let factor = 2.0_f32.powf(wheel * 0.12)
                * crate::editor_input::canvas_scroll_zoom_factor(scroll_zoom)
                * (1. + pinch).clamp(0.5, 1.5);
            views.navigate_canvas(scene, point, pan, factor, suppress_wheel);
        }
    }

    pub(super) fn apply_blueprint_action(&mut self, action: BlueprintEditAction) {
        self.blueprint_views
            .set_operation_feedback(Some(action.context), None);
        let outcome = self.project_controller.apply_blueprint_edit(action.clone());
        if outcome.error_code.is_none()
            && let Some((request, binding, view)) =
                self.project_controller.blueprint_submission_identity()
        {
            self.blueprint_views
                .bind_field_submission(&action, request, binding, view);
            self.blueprint_views
                .bind_creation_submission(&action, request, binding, view);
        }
        self.blueprint_views.move_submission_result(
            &action,
            outcome.error_code.is_none() && self.project_controller.has_pending_operation(),
        );
        self.apply_project_outcome(outcome);
    }

    pub(super) fn sync_blueprint_palette(&mut self) {
        let context = self.project_controller.blueprint_edit_context();
        let mut availability = self.project_controller.blueprint_operation_availability();
        if !self.editor_area_visible() {
            availability.blocked_reason = Some("请先显示蓝图编辑区".into());
        }
        self.blueprint_views
            .set_operation_availability(availability.clone());
        self.blueprint_palette
            .set_operation_availability(availability);
        let geometry = self
            .blueprint_views
            .canvas_geometry()
            .filter(|g| Some(g.context) == context);
        self.blueprint_palette.set_context(
            context,
            geometry,
            self.editor_area_visible()
                && self
                    .project_controller
                    .project_write_access_for_presentation()
                && !self.project_controller.blueprint_author_admission_pending(),
        );
        self.blueprint_palette
            .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
    }

    /// Project authorized runtime output only. ApplicationRun owns all execution and time.
    /// Changing the visible author graph must not cancel its frozen invocation.
    pub(super) fn sync_application_output(&mut self) {
        let (runtime_scope, runtime_bounds) = self
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .map(|live| {
                (
                    Some(live.run.observe().run),
                    // The graph canvas owns the visible bounds while scene input is retired.
                    (live.authorized
                        && (live.surface_visible
                            || self.application_run_ui.graph_trial_canvas_visible()))
                    .then_some(live.bounds),
                )
            })
            .unwrap_or((None, None));
        let bounds = if runtime_scope.is_some() {
            runtime_bounds
        } else {
            self.editor_area_visible()
                .then(|| self.blueprint_views.canvas_geometry())
                .flatten()
                .map(|g| g.bounds)
        };
        if let Some(id) = self.declarative.output().id("blueprint-messages")
            && self
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    let messages = widget
                        .as_any()
                        .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                        .unwrap();
                    messages.runtime_scope() != runtime_scope || messages.viewport != bounds
                })
                == Some(true)
        {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    let messages = w
                        .as_any_mut()
                        .downcast_mut::<crate::blueprint_messages::BlueprintMessages>()
                        .unwrap();
                    messages.set_runtime_scope(runtime_scope);
                    messages.viewport = bounds;
                });
        }
        let runtime_messages = self
            .application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .filter(|live| live.authorized)
            .map(|live| (live.run.observe().run, live.host.take_outputs()));
        if let Some((run, messages)) = runtime_messages {
            self.dispatch_application_messages(run, messages);
        }
        self.run_output.set_status(&self.application_run_ui.status);
        self.sync_run_output();
    }

    pub(super) fn handle_blueprint_command(&mut self, command: &str) {
        self.inspector_owner = InspectorOwner::Editor;
        match command {
            "blueprint-fit" => {
                self.blueprint_views
                    .fit_canvas(self.declarative.runtime_mut().scene_mut());
                self.sync_blueprint_palette();
            }
            "blueprint-undo" | "blueprint-redo" => {
                self.execute_command_id(if command == "blueprint-undo" {
                    "edit.undo"
                } else {
                    "edit.redo"
                });
            }
            "blueprint-save" => {
                if let Some(context) = self.project_controller.blueprint_edit_context() {
                    self.apply_blueprint_action(BlueprintEditAction {
                        context,
                        kind: BlueprintEditKind::Save,
                    });
                }
            }
            "blueprint-stop" => {
                if let Err(error) = self.stop_current_graph_trial() {
                    self.show_application_prompt(error);
                }
            }
            "blueprint-run" => {
                if let Err(error) = self.try_current_graph() {
                    self.show_application_prompt(error);
                }
            }
            _ => return,
        }
        self.sync_application_output();
    }
}

/// 对用户展示稳定中文含义，不把 provider、权限协议或版本编号作为产品文案。
pub(super) fn blueprint_operation_failure_message(outcome: &ProjectControllerOutcome) -> String {
    let reason = match outcome.error_code {
        Some(
            crate::project_controller::ProjectControllerErrorCode::StaleSource
            | crate::project_controller::ProjectControllerErrorCode::StaleEntry
            | crate::project_controller::ProjectControllerErrorCode::StaleDestination,
        ) => "目标已更新，请重新选择后操作",
        Some(crate::project_controller::ProjectControllerErrorCode::Session(code)) => match code {
            ProjectSessionErrorCode::Unsupported => "当前项目暂不支持此操作",
            ProjectSessionErrorCode::ReadOnly => "当前项目只读，无法修改蓝图",
            ProjectSessionErrorCode::PermissionDenied
            | ProjectSessionErrorCode::AuthenticationRequired => "没有修改此蓝图的权限",
            ProjectSessionErrorCode::Busy | ProjectSessionErrorCode::LeaseBusy => {
                "项目正在处理其他操作，请稍后再操作"
            }
            ProjectSessionErrorCode::RevisionConflict
            | ProjectSessionErrorCode::ExternalConflict => "蓝图已更新，请重新选择目标后操作",
            ProjectSessionErrorCode::InvalidTarget | ProjectSessionErrorCode::NotFound => {
                "目标节点或引脚已变化，请重新选择"
            }
            ProjectSessionErrorCode::InvalidRequest => "此操作的目标或参数不可用，请检查节点与引脚",
            ProjectSessionErrorCode::BudgetExceeded => "本次修改超出处理上限，请减少操作范围",
            ProjectSessionErrorCode::Cancelled => "操作已取消，未确认的编辑已停止",
            ProjectSessionErrorCode::RecoveryRequired | ProjectSessionErrorCode::FaultedSession => {
                "项目需要先完成状态恢复，请勿重复提交此操作"
            }
            _ => "暂时无法确认操作结果，请等待项目状态更新",
        },
        _ => "操作未能完成，请检查项目状态后再操作",
    };
    format!("蓝图操作未完成：{reason}。")
}

impl CellEditor {
    pub(super) fn restore_blueprint_maximize(&mut self) {
        self.blueprint_maximize_project = None;
        self.editor_documents
            .maximize_active_group(&mut self.declarative, false);
        self.with_workbench_mut(|workbench| workbench.set_editor_maximized(false));
    }
    pub(super) fn toggle_blueprint_maximize(&mut self) {
        let modal = [
            self.shared_event_modal(),
            Some(self.ids.project_modal),
            Some(self.ids.effect_binding_modal),
            Some(self.ids.project_settings_modal),
        ]
        .into_iter()
        .flatten()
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
        });
        if modal
            || self.application_input_owned()
            || !self.author_surface_is_blueprint()
            || self.text_editor_focused()
            || self
                .declarative
                .runtime()
                .scene()
                .overlay_manager()
                .focus_scopes()
                .next()
                .is_some()
        {
            return;
        }
        self.inspector_host
            .blueprint
            .cancel_focused_draft(&mut self.declarative, &self.blueprint_views);
        self.blueprint_views
            .cancel_input_drafts(self.declarative.runtime_mut().scene_mut());
        if self.blueprint_maximize_project.is_some() {
            self.restore_blueprint_maximize();
        } else if let Some(project) = self.project_controller.current_project_id() {
            self.blueprint_maximize_project = self
                .project_controller
                .active_document()
                .map(|(asset, _)| (project, asset));
            self.editor_documents
                .maximize_active_group(&mut self.declarative, true);
            self.with_workbench_mut(|workbench| workbench.set_editor_maximized(true));
        }
    }
}
