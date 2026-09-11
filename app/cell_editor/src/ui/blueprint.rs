//! Unified Blueprint editing and execution routing. All author writes use ProjectSession.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::blueprint_runtime::BlueprintRunTarget;

impl CellEditor {
    pub(super) fn process_blueprint_navigation(&mut self, input: &InputFrame) {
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
            if input.just_triggered("blueprint.run") {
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
        if self.blueprint_run.is_running() {
            self.blueprint_run.stop();
            self.clear_blueprint_messages();
        }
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

    fn clear_blueprint_messages(&mut self) {
        if let Some(id) = self.declarative.output().id("blueprint-messages") {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<crate::blueprint_messages::BlueprintMessages>()
                        .unwrap()
                        .message
                        .destroy(None);
                });
        }
    }

    fn blueprint_target(&self) -> Option<BlueprintRunTarget> {
        let snapshot = self.project_controller.blueprint_snapshot()?;
        Some(BlueprintRunTarget {
            project: snapshot.project,
            asset: snapshot.asset,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
        })
    }

    pub(super) fn sync_blueprint_runtime(&mut self, delta: f64) {
        if self
            .blueprint_run
            .synchronize_target(self.blueprint_target())
        {
            self.clear_blueprint_messages();
        }
        let bounds = self
            .editor_area_visible()
            .then(|| self.blueprint_views.canvas_geometry())
            .flatten()
            .map(|g| g.bounds);
        if let Some(id) = self.declarative.output().id("blueprint-messages") {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<crate::blueprint_messages::BlueprintMessages>()
                        .unwrap()
                        .viewport = bounds;
                });
        }
        self.blueprint_run.tick(delta);
        let messages = self.blueprint_run.take_screen_messages();
        // print_to_log is already respected by the runtime's normal console output.
        let _ = self.blueprint_run.take_console_messages();
        if !messages.is_empty() {
            if let Some(id) = self.declarative.output().id("blueprint-messages") {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |widget| {
                        let host = &mut widget
                            .as_any_mut()
                            .downcast_mut::<crate::blueprint_messages::BlueprintMessages>()
                            .unwrap()
                            .message;
                        for message in messages {
                            let c = message
                                .color
                                .map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
                            let mut config =
                                eui::MessageConfig::new(message.text, eui::MessageKind::Info)
                                    .with_duration(message.duration.as_secs_f32())
                                    .with_text_color(math::Color32::from_rgba_unmultiplied(
                                        c[0], c[1], c[2], c[3],
                                    ));
                            config.key = message.key;
                            host.open(config);
                        }
                    });
            }
        }
        self.editor_documents.sync_blueprint_toolbar(
            &mut self.declarative,
            &self.project_controller,
            &self.blueprint_run,
        );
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
                if self.blueprint_run.is_running() {
                    self.blueprint_run.stop();
                    self.clear_blueprint_messages();
                }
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
                self.blueprint_run.stop();
                self.clear_blueprint_messages();
            }
            "blueprint-run" => {
                if !self.project_controller.has_pending_operation() {
                    if let Some(snapshot) = self.project_controller.blueprint_snapshot() {
                        let target = BlueprintRunTarget {
                            project: snapshot.project,
                            asset: snapshot.asset,
                            project_revision: snapshot.project_revision,
                            document_revision: snapshot.document_revision,
                        };
                        let document = snapshot.document.clone();
                        self.clear_blueprint_messages();
                        if let Err(error) = self.blueprint_run.start(target, &document) {
                            self.with_workbench_mut(|workbench| {
                                workbench.chrome_mut().status_left = error;
                            });
                        }
                    }
                }
            }
            _ => return,
        }
        self.sync_blueprint_runtime(0.);
    }
}
