//! Unified Blueprint editing and execution routing. All author writes use ProjectSession.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};

impl CellEditor {
    pub(super) fn process_blueprint_navigation(&mut self, input: &InputFrame) {
        self.process_blueprint_breakpoint_shortcut(input);
        self.blueprint_views.begin_navigation_frame();
        if !self.editor_area_visible()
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
        let pixel = input.axis2d("blueprint.canvas.pan_pixel_scroll");
        let pan = pixel + input.axis2d("blueprint.canvas.pan_trackpad");
        let wheel = input.axis1d("blueprint.canvas.zoom_wheel");
        let pinch = input.axis1d("blueprint.canvas.zoom_pinch");
        if pan.length_squared() > f32::EPSILON
            || wheel.abs() > f32::EPSILON
            || pinch.abs() > f32::EPSILON
        {
            let factor = 2.0_f32.powf(wheel * 0.12) * (1. + pinch).clamp(0.5, 1.5);
            self.blueprint_views.navigate_canvas(
                self.declarative.runtime_mut().scene_mut(),
                point,
                pan,
                factor,
                pixel.length_squared() > 0. || wheel != 0.,
            );
        }
    }

    pub(super) fn apply_blueprint_action(&mut self, action: BlueprintEditAction) {
        let outcome = self.project_controller.apply_blueprint_edit(action.clone());
        self.blueprint_views.move_submission_result(
            &action,
            outcome.error_code.is_none() && self.project_controller.has_pending_operation(),
        );
        self.apply_project_outcome(outcome);
    }

    pub(super) fn sync_blueprint_palette(&mut self) {
        let context = self.project_controller.blueprint_edit_context();
        let geometry = self
            .blueprint_views
            .canvas_geometry()
            .filter(|g| Some(g.context) == context);
        self.blueprint_palette.set_context(
            context,
            geometry,
            self.editor_area_visible()
                && self.project_controller.can_modify_project()
                && !self.project_controller.has_pending_operation(),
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
                    (live.surface_visible && live.authorized).then_some(live.bounds),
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
        self.run_output.sync(&mut self.declarative);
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
                    self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
                }
            }
            "blueprint-run" => {
                if let Err(error) = self.try_current_graph() {
                    self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
                }
            }
            _ => return,
        }
        self.sync_application_output();
    }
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
        self.blueprint_inspector_rows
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
