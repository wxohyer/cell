//! 每帧核心管线：`update_editor_frame`（输入与布局更新）与 `process_editor_frame`（动作处理与网格输出）。

use super::*;

impl CellEditor {
    pub(super) fn update_editor_frame(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        self.publish_status_fps();
        #[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
        self.pump_browser_lifecycle();
        #[cfg(feature = "allocation-diagnostics")]
        let _allocation_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::UI_UPDATE);
        #[cfg(feature = "read-scale-benchmark")]
        self.advance_read_scale_benchmark(size);
        self.material_overlay.frame_index = self.material_overlay.frame_index.wrapping_add(1);

        self.application_run_ui.library_advance.begin_frame();
        self.tick_audio_preview();
        self.sync_audio_inspector();
        self.publish_audio_device_warnings();
        self.poll_project_settings();
        self.poll_runtime_breakpoint_binding();
        self.poll_runtime_debugger();
        self.poll_blueprint_breakpoints();
        // Ordinary 3D tabs have no runtime input fence. Arrange them once in
        // update_with_input_filter, preserving pre-input geometry for live runs.
        let spatial_tab = matches!(
            self.project_controller.active_document(),
            Some((
                _,
                EditorKind::Scene | EditorKind::Prefab | EditorKind::Model | EditorKind::Effect
            ))
        );
        if spatial_tab
            && self.application_run_ui.ui_test_window.is_none()
            && self.application_run_ui.preparing.is_none()
            && self.application_run_ui.shared.borrow().is_none()
            && self.application_run_ui.view.is_none()
        {
            self.sync_ui_test_layer_context();
        } else {
            self.prepare_ui_test_geometry(size);
            self.refresh_ui_test_layer_context();
        }
        self.poll_shared_event_navigation();
        self.poll_blueprint_reference_navigation();
        self.poll_workbench_layout();
        self.poll_recovery_prompt();
        self.poll_function_libraries();
        self.poll_behavior_reuse();
        self.poll_blueprint_declarations();
        self.sync_variable_tree(self.ids.blueprint_variables_panel);
        self.sync_function_tree(self.ids.blueprint_functions_panel);
        self.sync_run_output();
        self.poll_ui_resource_author();
        self.poll_plot_author();
        // Retire completed author forms before freezing the gate for this input frame.
        self.application_run_ui.gate = self.current_live_gate();
        let focused = input
            .window_focused()
            .unwrap_or_else(|| self.declarative.runtime().scene().is_window_focused());
        self.author_views.set_preview_host_window_focused(focused);
        self.sync_variable_drop_geometry(focused);
        self.sync_function_drop_geometry(focused);
        let run_view_bounds = self.application_run_ui.view.and_then(|id| {
            self.declarative
                .runtime()
                .scene()
                .with_widget(id, |w| w.visibility().is_visible().then(|| w.bounds()))
                .flatten()
                .filter(|bounds| bounds.width() > 0. && bounds.height() > 0.)
        });
        let run_view_visible = self.ui_behavior_test_view_visible() && run_view_bounds.is_some();
        let graph_visible = self.application_run_ui.graph_trial_canvas_visible();
        let overlay_keyboard_owned = self.declarative.runtime().scene().overlay_keyboard_owned();
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            let retire_scene_input = (!focused && live.window_focused)
                || (!run_view_visible && live.surface_visible)
                || overlay_keyboard_owned;
            live.window_focused = focused;
            live.surface_visible = run_view_visible && !graph_visible;
            if graph_visible && let Some(bounds) = run_view_bounds {
                live.bounds = bounds;
            }
            if !run_view_visible {
                live.run.blueprint_input_parts().1.retire();
            }
            if (retire_scene_input
                || !run_view_visible
                || live.run.session().state() != cell_runtime::RunState::Running)
                && let Some(canvas) = &mut self.application_run_ui.graph_trial_canvas
            {
                canvas.pointer_click.cancel();
            }
            if retire_scene_input {
                live.host.scene_host.cancel_camera_navigation();
                live.scene_presentation.retire_input();
            }
            if !focused || !run_view_visible {
                if let Some(owner) = live.focused.take() {
                    let _ = live.host.blur_owner(owner);
                }
                live.platform = Default::default();
                live.flush_input = false;
            }
        }
        self.update_application_run(0.);

        self.pump_automation();
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(progress) = self.project_import_picker.take_progress() {
                self.with_workbench_mut(|w| w.chrome_mut().status_left = progress);
            }
            if let Some(result) = self.project_import_picker.poll() {
                match result {
                    Ok(Some(request)) => {
                        let outcome = self.project_controller.import_local_project(request);
                        self.project_import_running =
                            self.project_controller.has_pending_operation();
                        self.show_scene_import_message(
                            &outcome.status,
                            eui::MessageKind::Info,
                            true,
                        );
                        self.apply_project_outcome(outcome);
                    }
                    Ok(None) => self.show_scene_import_message(
                        "已取消项目导入",
                        eui::MessageKind::Info,
                        false,
                    ),
                    Err(error) => {
                        self.show_scene_import_message(error, eui::MessageKind::Error, true)
                    }
                }
            }
        }

        if let Some(demand) = self.editor_documents.active_scene_display_demand() {
            self.project_controller.set_scene_resource_demand(demand);
        }
        let model_camera_or_trace_feedback =
            self.editor_documents
                .active_model_mut()
                .is_some_and(|model| {
                    matches!(
                        model.control_state().tab,
                        asset_preview::model_controls::ControlTab::Camera
                            | asset_preview::model_controls::ControlTab::Ray
                    ) && model.feedback_pending()
                });
        if let Some(effect) = self.editor_documents.active_effect_mut() {
            use crate::global_preferences::RenderQuality;
            use cell_3d::display::QualityProfile;
            effect.set_effect_quality(match self.render_quality {
                RenderQuality::High => QualityProfile::High,
                RenderQuality::Medium => QualityProfile::Balanced,
                RenderQuality::Low => QualityProfile::Low,
            });
        }
        // 暂停中的烟火也会分帧预热或回退。先读取回执，避免漏掉完成的最后一帧。
        let effect_feedback = self
            .editor_documents
            .active_effect()
            .is_some_and(|effect| effect.feedback_pending());
        self.editor_documents
            .flush_material_feedback(&mut self.declarative);
        self.thumbnail_activity.observe(input);
        let delta_seconds = input.delta_seconds();
        if let Err(error) = self.editor_documents.tick_scene_animation(delta_seconds) {
            self.set_scene_preview_error(Some(error));
        }
        let playing = self
            .editor_documents
            .tick_preview_animations(&mut self.declarative, delta_seconds);
        if playing {
            self.sync_model_controls();
        }
        if playing || effect_feedback {
            self.sync_particle_timeline_playhead();
        }
        self.editor_documents
            .sync_scene_playback_widgets(&mut self.declarative);
        self.editor_documents
            .sync_scene_display_widgets(&mut self.declarative);
        self.author_views.tick_pan_inertia(delta_seconds);
        self.author_views
            .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
        self.blueprint_views
            .tick_pan_inertia(self.declarative.runtime_mut().scene_mut(), delta_seconds);
        if graph_visible && let Some(trial) = &self.application_run_ui.graph_trial_canvas {
            trial
                .views
                .tick_pan_inertia(self.declarative.runtime_mut().scene_mut(), delta_seconds);
        }
        if let Some(views) = &self.shared_event_navigation.views {
            views.tick_pan_inertia(self.declarative.runtime_mut().scene_mut(), delta_seconds);
        }
        self.editor_documents
            .tick_scene_camera_inertia(&self.declarative, delta_seconds);
        let scene_input = crate::editor_input::scene_frame_input(input);
        self.editor_documents.begin_scene_input();
        let scene_curve_keys_consumed =
            self.handle_particle_curve_shortcuts(input) || self.handle_scene_curve_shortcuts(input);
        if !scene_curve_keys_consumed {
            self.focus_scene_viewport_for_transform(input);
        }
        if scene_input.primary_pressed
            && self.editor_area_visible()
            && let Some((project, asset)) = input
                .pointer_position()
                .and_then(|point| self.editor_documents.document_at(&self.declarative, point))
            && self
                .project_controller
                .active_document()
                .is_none_or(|(id, _)| id != asset)
        {
            let outcome = self.project_controller.open_document(project, asset);
            self.inspector_owner =
                if self
                    .project_controller
                    .active_document()
                    .is_some_and(|(_, kind)| {
                        matches!(
                            kind,
                            crate::editor_registry::EditorKind::Asset
                                | crate::editor_registry::EditorKind::Model
                                | crate::editor_registry::EditorKind::Effect
                        )
                    })
                {
                    InspectorOwner::Project(ProjectBrowserEntryRef {
                        source_id: "project".into(),
                        entry_key: asset.to_string(),
                    })
                } else {
                    InspectorOwner::Editor
                };
            self.apply_project_outcome(outcome);
        }
        if input.cancel_requested() || input.window_focused() == Some(false) {
            if input.cancel_requested() {
                self.project_controller.cancel_hdr_texture_import();
            }
            self.cancel_scene_create();
            self.inspector_host
                .material
                .cancel_draft(&mut self.declarative);
            if input.cancel_requested() {
                self.cancel_particle_unconfirmed_draft();
            } else {
                self.interrupt_particle_input();
            }
            self.recipe_inspector.cancel_draft(&mut self.declarative);
            self.sync_recipe_candidate();
            self.sync_material_overlay();
            self.cancel_ui_resource_author_draft();
            self.blueprint_palette.cancel();
            if input.cancel_requested() && self.scene_parameter_draft.is_none() {
                self.editor_documents.escape_scene_curve_controls();
            } else {
                self.editor_documents.cancel_scene_gestures();
            }
            self.hierarchy_views
                .cancel(self.declarative.runtime_mut().scene_mut());
        }
        // Publish messages produced by this tick before an instantaneous UI event goes idle.
        self.update_application_run(input.delta_seconds());
        self.sync_particle_trial_selection();
        self.sync_application_output();
        self.scene_ui.begin_input(scene_input);
        if let Some(status) = self.pending_preview_status.take() {
            if self.preview_error.is_some() {
                self.apply_editor_warning(status);
            } else {
                self.apply_project_outcome(crate::scene_ui::status(status));
            }
        }
        // This frame has not produced its author actions/Drafts yet. Consume
        // receipts and recovery here, but decide new publication only after
        // process_frame has handled the current device-independent actions.
        if let Some(outcome) = self.project_controller.poll_async_without_publication() {
            self.apply_project_outcome(outcome);
        }
        #[cfg(feature = "pathtrace")]
        let trace_serviced = {
            self.editor_documents
                .sync_trace_cpu_budget(&mut self.project_controller);
            self.editor_documents
                .service_model_trace_views(&mut self.declarative, &mut self.project_controller)
        };
        #[cfg(not(feature = "pathtrace"))]
        let trace_serviced = false;
        if trace_serviced || model_camera_or_trace_feedback {
            self.sync_model_controls();
        }
        if self.material_overlay.inspector_pending {
            self.sync_material_author();
        }
        if let Some(result) = self.asset_thumbnail_host.poll() {
            self.completed_asset_thumbnail = Some(result);
        }
        if !self.project_controller.has_pending_operation()
            && let Some(result) = self.completed_asset_thumbnail.take()
            && self
                .project_controller
                .accept_asset_thumbnail_result(result)
        {
            self.sync_project_browser_thumbnails();
        }
        if self.thumbnail_activity.allows_background_work()
            && !self.project_controller.has_pending_operation()
            && self.asset_thumbnail_host.allows_background_work()
            && !self.editor_documents.scene_camera_inertia_active()
        {
            self.project_controller
                .request_asset_thumbnail_cache_lookup();
        }
        if self.thumbnail_activity.allows_background_work()
            && !self.project_controller.has_pending_operation()
            && self.asset_thumbnail_host.allows_background_work()
            && !self.editor_documents.scene_camera_inertia_active()
        {
            self.project_controller.request_idle_asset_thumbnail();
            if let Some((key, snapshot)) = self.project_controller.take_ready_asset_thumbnail()
                && let Err(message) = self.asset_thumbnail_host.start(key.clone(), snapshot)
            {
                self.project_controller.accept_asset_thumbnail_result(
                    crate::asset_thumbnail::ThumbnailResult {
                        key,
                        result: Err(message),
                    },
                );
                self.refresh_scene_ui();
            }
        }
        #[cfg(feature = "scene-demo")]
        if self.scene_demo_request.is_some()
            && self.project_controller.project_service_ready()
            && !self.project_controller.has_pending_operation()
        {
            let request = self
                .scene_demo_request
                .take()
                .expect("pending demo request");
            let outcome = self.project_controller.create_scene_demo(request);
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.hdr_texture_picker.poll() {
            let outcome = match result {
                Ok(Some(selected)) => self
                    .project_controller
                    .import_selected_hdr_texture(selected),
                Ok(None) => crate::scene_ui::status("已取消导入HDR纹理"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.image_picker.poll() {
            let outcome = match result {
                Ok(Some(selected)) => self.project_controller.import_selected_images(selected),
                Ok(None) => crate::scene_ui::status("已取消导入图片"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.audio_picker.poll() {
            let origin = self.audio_import_generation.take();
            let outcome = match result {
                Ok(Some(selected))
                    if origin == Some(self.project_controller.application_session_generation())
                        && !self.project_switch_pending() =>
                {
                    self.project_controller.import_selected_audio(selected)
                }
                Ok(Some(_)) => crate::scene_ui::warning("项目会话已切换，未导入声音"),
                Ok(None) => crate::scene_ui::status("已取消导入声音"),
                Err(error) => crate::scene_ui::warning(error),
            };
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.function_package_picker.poll() {
            let outcome = match result {
                Ok(Some(selected)) => self.project_controller.import_function_package(selected),
                Ok(None) => crate::scene_ui::status("已取消导入函数包"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        self.poll_package_file_result();
        if let Some(result) = self.gaussian_picker.poll() {
            let outcome = match result {
                Ok(Some(mut selected)) => {
                    let file = selected.files.remove(0);
                    self.project_controller.import_gaussian_file(
                        selected.project,
                        selected.destination,
                        file.name,
                        file.bytes,
                    )
                }
                Ok(None) => crate::scene_ui::status("已取消导入高斯模型"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.effect_picker.poll() {
            let outcome = match result {
                Ok(Some(file)) => self.project_controller.import_effect_descriptor(
                    file.project,
                    file.destination,
                    file.name,
                    file.bytes,
                    Default::default(),
                ),
                Ok(None) => crate::scene_ui::status("已取消特效导入"),
                Err(error) => crate::scene_ui::status(error),
            };
            self.apply_project_outcome(outcome);
        }
        if let Some(result) = self.scene_gltf_picker.poll() {
            let outcome = match result {
                Ok(Some(file))
                    if self.project_controller.current_project_id() == Some(file.project) =>
                {
                    self.project_controller
                        .scene_import_source_into(file.source, file.destination)
                }
                Ok(Some(_)) => crate::scene_ui::status("项目已改变，未导入此前选择的文件"),
                Ok(None) => crate::scene_ui::status("已取消导入"),
                Err(error) => crate::scene_ui::status(error),
            };
            if outcome.status.starts_with("正在导入 glTF") {
                self.scene_import_feedback_pending = true;
                self.show_scene_import_message(
                    "正在导入 3D 资源，完成后会显示结果…",
                    eui::MessageKind::Loading,
                    true,
                );
            } else if outcome.error_code.is_some() {
                self.show_scene_import_message(
                    outcome.status.clone(),
                    eui::MessageKind::Error,
                    true,
                );
            }
            self.apply_project_outcome(outcome);
        }
        if input.cancel_requested() || input.window_focused() == Some(false) {
            self.refresh_scene_ui();
        }
        let focused = self.declarative.runtime().scene().focused_widget();
        let delete = self.delete_requested(input) && focused.is_some();
        let particle_delete = delete
            && !input.cancel_requested()
            && input.window_focused() != Some(false)
            && self.handle_particle_delete();
        if delete
            && !particle_delete
            && self.author_target().is_none()
            && self.editor_documents.scene_curve_control_mode().is_none()
            && focused
                .is_some_and(|id| id == self.scene_ui.hierarchy || id == self.scene_ui.viewport)
        {
            self.handle_scene_command("scene-delete");
        }
        let browser_shortcut = if self.rename_requested(input) {
            Some(ProjectBrowserShortcut::Rename)
        } else if self.duplicate_requested(input) {
            Some(ProjectBrowserShortcut::Duplicate)
        } else if self.delete_requested(input) && !particle_delete {
            Some(ProjectBrowserShortcut::Delete)
        } else {
            None
        };
        let shortcut_action =
            browser_shortcut.and_then(|shortcut| self.project_browser_shortcut_action(shortcut));
        if let Some(action) = shortcut_action {
            self.handle_browser_action(action);
        }
        if input.cancel_requested() && !self.declarative.runtime().scene().overlay_keyboard_owned()
        {
            if self.author_surface_is_blueprint()
                && self.editor_area_visible()
                && !self.text_editor_focused()
            {
                self.blueprint_views
                    .cancel_presented_layout(self.declarative.runtime_mut().scene_mut());
            }
            self.inspector_host
                .ui
                .cancel_focused_draft(&mut self.declarative, &self.author_views);
            self.inspector_host
                .blueprint
                .cancel_focused_draft(&mut self.declarative, &self.blueprint_views);
            let cancelled_rename = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(self.ids.project_browser, |widget| {
                    let browser = widget
                        .as_any_mut()
                        .downcast_mut::<ProjectBrowser>()
                        .expect("project-browser id must reference ProjectBrowser");
                    let cancelled_rename = browser.rename_target().is_some();
                    browser.cancel_rename();
                    browser.cancel_drag();
                    cancelled_rename
                })
                .unwrap_or(false);
            if cancelled_rename {
                self.with_workbench_mut(|workbench| {
                    workbench.chrome_mut().status_left = "已取消重命名".into();
                });
            }
        }
        let point = input.pointer_position().filter(|p| {
            self.editor_area_visible()
                && self.blueprint_views.canvas_hit(*p).is_some()
                && self
                    .editor_documents
                    .canvas_point_available(&self.declarative, *p)
                && self
                    .declarative
                    .runtime()
                    .scene()
                    .overlay_manager()
                    .topmost_blocking(*p)
                    .is_none()
        });
        let disconnect_cursor = self.blueprint_views.update_disconnect_cursor(point);
        self.sync_editor_titlebar();
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        self.editor_ui_before_input(input);
        if self.realtime_rendering.ui && self.editor_area_visible() {
            self.editor_documents
                .repaint_visible_ui_canvases(&mut self.declarative);
        }
        if input.cancel_requested() {
            self.sync_blueprint_inspector_group_interaction();
        }
        let blueprint_input_view = self.application_run_ui.view.filter(|_| {
            self.application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| run_view_visible && live.run.has_blueprint_input())
        });
        let prepare_pointer = input.pointer_pressed() && self.blueprint_inspector_active();
        let mut graph_trial_focus = self
            .application_run_ui
            .graph_trial_canvas
            .as_mut()
            .filter(|_| graph_visible)
            .map(|canvas| {
                (
                    &mut canvas.input_focus_generation,
                    &mut canvas.pointer_click,
                )
            });
        let run = &self.application_run_ui.shared;
        let inspector = &self.inspector_host.blueprint;
        let views = &self.blueprint_views;
        let mut prepare = |scene: &mut eui::UiScene| {
            inspector.sync_group_interaction(scene, views);
        };
        let quick_create_shortcuts = &mut self.quick_create_shortcuts;
        let track_quick_create = quick_create_shortcuts.held()
            || input
                .events()
                .iter()
                .any(blueprint_spawn_input::is_quick_create_key);
        let mut input_error = None;
        let mut filter = |scene: &mut eui::UiScene, event: &input::UiInputEvent| {
            if track_quick_create {
                let intent = quick_create_shortcuts.observe(scene, event);
                use blueprint_spawn_input::QuickCreateIntent::{Comment, FocusSelection, Node};
                views.set_quick_create_input(
                    match intent {
                        Some(Node(template)) => Some(template),
                        _ => None,
                    },
                    matches!(intent, Some(Comment)),
                    matches!(intent, Some(FocusSelection)),
                );
            }
            if scene_curve_keys_consumed
                && matches!(
                    event.kind,
                    input::UiInputEventKind::Key { .. }
                        | input::UiInputEventKind::Text { .. }
                        | input::UiInputEventKind::Command {
                            command: input::UiInputCommand::Cut,
                            ..
                        }
                )
            {
                return true;
            }
            let Some(view) = blueprint_input_view else {
                return false;
            };
            let graph_trial_input = graph_trial_focus.as_mut().map(|(previous, pointer_click)| {
                let current = (scene.focused_widget() == Some(view)
                    && !scene.overlay_keyboard_owned())
                .then(|| scene.focus_generation());
                if previous.is_some()
                    && **previous != current
                    && let Some(live) = run.borrow_mut().as_mut()
                {
                    live.run.blueprint_input_parts().1.retire();
                    pointer_click.cancel();
                }
                **previous = current;
                (run, &mut **pointer_click)
            });
            match crate::application_run_surface::ApplicationRunSurface::filter_blueprint_input(
                scene,
                view,
                graph_trial_input,
                event,
            ) {
                Ok(consumed) => consumed,
                Err(error) => {
                    input_error = Some(error);
                    false
                }
            }
        };
        let mut frame = self.declarative.runtime_mut().update_with_input_filter(
            size,
            input,
            prepare_pointer.then_some(&mut prepare),
            (blueprint_input_view.is_some() || scene_curve_keys_consumed || track_quick_create)
                .then_some(&mut filter),
        );
        if track_quick_create {
            views.set_quick_create_input(None, false, false);
        }
        if let Some(error) = input_error {
            self.show_project_message(
                "blueprint-run-input",
                format!("蓝图输入处理失败：{error}"),
                eui::MessageKind::Error,
                false,
            );
        }
        let cursor_visible = disconnect_cursor == Some(eui::CursorIcon::Hidden);
        if cursor_visible || self.disconnect_cursor_visible {
            frame.cursor_icon = Some(if cursor_visible {
                eui::CursorIcon::Hidden
            } else {
                eui::CursorIcon::Default
            });
        }
        self.disconnect_cursor_visible = cursor_visible;
        let node_cursor = self
            .blueprint_views
            .node_drag_cursor(self.declarative.runtime().scene());
        if let Some(cursor) = node_cursor {
            frame.cursor_icon = Some(cursor);
        } else if self.node_drag_cursor_visible
            && !cursor_visible
            && frame.cursor_icon.is_none_or(|cursor| {
                matches!(
                    cursor,
                    eui::CursorIcon::Grabbing
                        | eui::CursorIcon::Crosshair
                        | eui::CursorIcon::Hidden
                )
            })
        {
            // A receipt, owner switch or focus loss can cancel without a pointer Move.
            frame.cursor_icon = Some(eui::CursorIcon::Default);
        }
        self.node_drag_cursor_visible = node_cursor.is_some();
        self.editor_documents.validate_scene_gestures(
            &self.declarative,
            &self.project_controller,
            self.preview_error.is_some(),
        );
        let hover = crate::editor_input::scene_hover_probe(
            input,
            self.declarative.runtime().scene().is_window_focused(),
        )
        .filter(|_| {
            self.editor_area_visible()
                && self.preview_error.is_none()
                && self.project_controller.scene_error().is_none()
                && !self.project_controller.has_pending_author_operation()
        });
        self.editor_documents
            .update_scene_hover(&self.declarative, hover);
        self.finish_application_input_batch();
        self.merge_application_platform(&mut frame);
        if let Some(text) = self.run_output.take_clipboard_text() {
            let request = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .request_clipboard_copy(text);
            frame.clipboard_requests.push(request);
        }
        if let Some(text) = self.global_settings.take_clipboard_text() {
            let request = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .request_clipboard_copy(text);
            frame.clipboard_requests.push(request);
        }
        if self.declarative.runtime().scene().overlay_keyboard_owned()
            && let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut()
        {
            live.host.scene_host.cancel_camera_navigation();
            live.scene_presentation.retire_input();
        }
        self.author_views.merge_platform_frame(&mut frame);
        self.basic_edits.merge_frame(&mut frame);
        self.author_views
            .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
        self.authoring_observations.update_complete();
        frame
    }

    pub(super) fn process_editor_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        #[cfg(feature = "allocation-diagnostics")]
        let _allocation_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::PROCESS_FRAME);
        self.retire_scene_create_if_stale();
        self.retire_scene_parameter_if_stale();
        self.inspector_host
            .ui
            .begin_action_batch(&self.author_views);
        let mut changed = self.declarative.capture_bindings(&frame);
        changed |= self.process_author_actions();
        for request in self.blueprint_views.take_event_once_requests() {
            if let Err(error) = self.trigger_event_once(request) {
                self.run_output.fail(&error);
                self.show_application_prompt(error);
            }
            changed = true;
        }
        for request in self.blueprint_views.take_timeline_edit_requests() {
            self.open_blueprint_timeline(request.context, request.node);
            changed = true;
        }
        changed |= self.process_blueprint_variable_drops();
        changed |= self.process_blueprint_function_drops();
        if let Some(message) = self.blueprint_views.take_sequence_advisory() {
            self.show_project_message(
                "blueprint-sequence",
                message,
                eui::MessageKind::Warning,
                false,
            );
            changed = true;
        }
        for message in self.blueprint_views.take_ui_feedback() {
            self.show_project_message(
                "blueprint-input",
                &message,
                eui::MessageKind::Warning,
                false,
            );
            self.set_status_left(message);
            changed = true;
        }
        for edit in self.blueprint_views.take_edit_actions() {
            self.apply_blueprint_action(edit);
            changed = true;
        }
        if let Some(edit) = self.blueprint_timeline.take_pending_edit() {
            self.apply_blueprint_action(edit);
            changed = true;
        }
        if self.blueprint_timeline.take_close_requested() {
            self.close_blueprint_timeline();
            changed = true;
        }
        changed |= self.sync_blueprint_timeline();
        for drop in self.blueprint_palette.take_drops() {
            let current = self.blueprint_views.canvas_geometry();
            if !self.editor_area_visible()
                || current != Some(drop.geometry)
                || self.project_controller.blueprint_edit_context() != Some(drop.context)
            {
                self.show_blueprint_warning(
                    self.project_controller.blueprint_edit_context(),
                    "画布已变化，未添加节点；请在当前画布重新操作。",
                );
                self.set_status_left("画布已变化，未添加节点；请重新操作".into());
                changed = true;
                continue;
            }
            if self.editor_area_visible()
                && current == Some(drop.geometry)
                && self.project_controller.blueprint_edit_context() == Some(drop.context)
            {
                let point = drop
                    .point
                    .unwrap_or_else(|| (drop.geometry.bounds.min + drop.geometry.bounds.max) * 0.5);
                if !self
                    .editor_documents
                    .canvas_point_available(&self.declarative, point)
                {
                    self.show_blueprint_warning(
                        Some(drop.context),
                        "此位置不能放置节点，请选择可见的空白画布。",
                    );
                    self.set_status_left("此位置不能放置节点，请选择空白画布".into());
                    changed = true;
                    continue;
                }
                if let Some(position) = drop.geometry.screen_to_document(point) {
                    self.apply_blueprint_action(crate::blueprint_actions::BlueprintEditAction {
                        context: drop.context,
                        kind: match drop.library {
                            Some(entry) => {
                                crate::blueprint_actions::BlueprintEditKind::CreateLibraryCall {
                                    entry,
                                    position,
                                }
                            }
                            None => crate::blueprint_actions::BlueprintEditKind::Create {
                                template: drop.template,
                                position,
                            },
                        },
                    });
                    changed = true;
                } else {
                    self.show_blueprint_warning(
                        Some(drop.context),
                        "画布位置已失效，请重新选择放置位置。",
                    );
                    self.set_status_left("画布位置已失效，请重新操作".into());
                    changed = true;
                }
            }
        }
        for node in self.blueprint_views.take_actions() {
            self.select_blueprint_nodes_from_ui(node.into_iter().collect(), node);
            changed = true;
        }
        for (nodes, primary) in self.blueprint_views.take_selection_actions() {
            self.select_blueprint_nodes_from_ui(nodes, primary);
            changed = true;
        }
        changed |= self.process_variable_declaration_navigation();
        let mut ui_inspector_changed = false;
        for action in &frame.actions {
            if self.handle_graph_trial_layout_control(action) {
                changed = true;
                continue;
            }
            if action.source == self.ids.workbench
                && action.kind == UiActionKind::ViewChanged
                && let UiActionValue::Text(view) = &action.value
                && let Some(collapsed) = match view.as_str() {
                    "panel:false" => Some(true),
                    "panel:true" => Some(false),
                    _ => None,
                }
            {
                self.set_project_panel_collapsed(collapsed);
                self.sync_command_states();
                changed = true;
                continue;
            }
            if self.handle_model_controls_action(action)
                || self.handle_model_hierarchy_action(action)
                || self.handle_particle_workbench_action(action)
                || self.handle_audio_inspector_action(action)
            {
                changed = true;
                continue;
            }
            if self.handle_ui_test_window_action(action) {
                changed = true;
                continue;
            }
            if self.run_output.handle_action(action) {
                if let Some((run, generation)) = self.run_output.take_library_diagnostics_revoke() {
                    let status = self
                        .revoke_application_library_diagnostics(run, generation)
                        .map_or_else(|error| error, |_| "此运行的日志与进度权限已撤销".to_owned());
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = status
                    });
                }
                if let Some((run, generation)) = self.run_output.take_library_ui_revoke() {
                    let status = self
                        .revoke_application_ui_value(run, generation)
                        .map_or_else(
                            |error| error,
                            |_| "此运行的控件函数读写权限已撤销".to_owned(),
                        );
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = status
                    });
                }
                while let Some((run, generation, access)) =
                    self.run_output.take_library_animator_revoke()
                {
                    let status = self
                        .revoke_application_scene_animator(run, generation, access)
                        .map_or_else(|error| error, |_| "此运行的动画函数权限已撤销".to_owned());
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = status
                    });
                }
                while let Some((run, generation, access)) =
                    self.run_output.take_library_public_number_revoke()
                {
                    let status = self
                        .revoke_application_public_number(run, generation, access)
                        .map_or_else(|error| error, |_| "此运行的公开属性函数权限已撤销".into());
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = status
                    });
                }
                self.sync_run_output();
                changed = true;
                continue;
            }
            if self.process_blueprint_breadcrumb_action(action) {
                continue;
            }
            if self.process_graph_directory_action(action) {
                changed = true;
                continue;
            }
            if self.handle_runtime_debugger_tab_action(action) {
                changed = true;
            }
            if matches!(action.source, source if source == self.ids.activity_bar || source == self.ids.primary_side_bar)
                && matches!(
                    action.kind,
                    UiActionKind::SelectionChanged | UiActionKind::Expanded
                )
                && matches!(&action.value, UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "behavior-reuse")
            {
                if let Err(error) = self.open_behavior_reuse() {
                    self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
                }
                changed = true;
            }
            if (action.source == self.ids.activity_bar
                || action.source == self.ids.primary_side_bar)
                && matches!(
                    action.kind,
                    UiActionKind::SelectionChanged | UiActionKind::Expanded
                )
                && matches!(&action.value, UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == "ui-resource-author")
            {
                if let Err(error) = self.open_ui_resource_author() {
                    self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
                }
                changed = true;
            }
            if self.handle_ui_resource_author_action(action) {
                changed = true;
                continue;
            }
            #[cfg(feature = "memory-first-authoring")]
            if self.recovery_prompt.handle_action(action) {
                self.project_controller
                    .set_recovery_pending(self.recovery_prompt.blocks_authoring());
                changed = true;
                continue;
            }
            if self
                .blueprint_views
                .handle_variable_drop_action(action, self.declarative.runtime_mut().scene_mut())
                || self.handle_variable_tree_action(action)
                || self.handle_function_tree_action(action)
            {
                changed = true;
                continue;
            }
            if self.handle_blueprint_functions_action(action) {
                changed = true;
                continue;
            }
            if self.handle_function_library_action(action) {
                changed = true;
                continue;
            }
            if self.handle_blueprint_variables_action(action) {
                changed = true;
                continue;
            }
            if self.handle_behavior_reuse_action(action) {
                changed = true;
                continue;
            }
            if self.handle_debugger_action(action) {
                changed = true;
                continue;
            }
            if self.handle_recipe_author_action(action) {
                changed = true;
                continue;
            }
            if self.handle_material_author_action(action) {
                changed = true;
                continue;
            }
            if self.handle_project_switch_action(action) {
                changed = true;
                continue;
            }
            if self.handle_global_settings_action(action) {
                changed = true;
                continue;
            }
            if self.handle_start_page_action(action) {
                changed = true;
                continue;
            }
            if self.handle_project_settings_action(action) {
                changed = true;
                continue;
            }
            if self.apply_application_viewport_action(action) {
                changed = true;
                continue;
            }
            if self.inspector_host.ui.handle_action(
                action,
                &self.author_views,
                &mut self.declarative,
            ) {
                ui_inspector_changed = true;
                // Settle each explicit confirmation before admitting the next
                // candidate. Later fields keep their original lease and receive
                // Busy/conflict feedback instead of silently disappearing.
                let (_, result) = self.dispatch_author_actions();
                if let Some(result) = result {
                    if !matches!(
                        result,
                        ui_editor_frontend::inspector::UiInspectorDispatchResult::Pending
                    ) {
                        self.author_views.clear_submitted_inspector_number_preview();
                    }
                    self.inspector_host
                        .ui
                        .finish_dispatch(action.source, result);
                }
                changed = true;
                continue;
            }
            if self.inspector_host.blueprint.handle_action(
                action,
                &self.blueprint_views,
                &mut self.declarative,
            ) {
                changed = true;
                continue;
            }
            if let Some(trial) = &self.application_run_ui.graph_trial_canvas
                && trial.views.handle_action(action)
            {
                trial
                    .views
                    .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                changed = true;
                continue;
            }
            if self.blueprint_views.handle_action(action) {
                changed = true;
                continue;
            }
            if self
                .hierarchy_views
                .handle_action(action, self.declarative.runtime().scene())
            {
                self.process_hierarchy_actions();
                changed = true;
                continue;
            }

            if self
                .blueprint_views
                .handle_node_search_action(action, self.declarative.runtime_mut().scene_mut())
            {
                // AX/按钮确认与指针/键盘确认进入相同作者队列，不依赖下一次人机输入才提交。
                for edit in self.blueprint_views.take_edit_actions() {
                    self.apply_blueprint_action(edit);
                }
                changed = true;
                continue;
            }
            if self
                .blueprint_palette
                .handle_action(action, self.declarative.runtime_mut().scene_mut())
            {
                changed = true;
                continue;
            }

            if self.shared_event_action(action) {
                changed = true;
                continue;
            }
            if let Some(outcome) = self.editor_documents.action(
                &mut self.declarative,
                &mut self.project_controller,
                action,
            ) {
                self.inspector_owner = InspectorOwner::Editor;
                if let Some((asset, kind)) = self.project_controller.active_document() {
                    if matches!(
                        kind,
                        crate::editor_registry::EditorKind::Asset
                            | crate::editor_registry::EditorKind::Model
                            | crate::editor_registry::EditorKind::Effect
                    ) {
                        self.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
                            source_id: "project".into(),
                            entry_key: asset.to_string(),
                        });
                    } else if self
                        .editor_documents
                        .is_navigation_action(&self.declarative, action)
                    {
                        self.show_author_hierarchy(kind);
                    }
                }
                self.apply_project_outcome(outcome);
                // Retire the previous owner even when multiple tab switches share one frame.
                self.sync_editor_titlebar();
                changed = true;
                continue;
            }

            if self.handle_editor_titlebar_action(action) {
                changed = true;
                continue;
            }

            if self
                .scene_ui
                .transform_group_action(&mut self.declarative, action)
                || self.scene_transform_action(action)
            {
                // Expansion and local numeric edits can finish without a Project outcome.
                // Present changed rows in this input batch, before the shell renders again.
                self.sync_scene_inspector();
                if self.scene_ui.submitted_transform().is_none() {
                    self.editor_documents
                        .preview_inspector_draft(self.scene_ui.draft_transform());
                }
                changed = true;
                continue;
            }
            if self.handle_section_author_action(action) {
                changed = true;
                continue;
            }
            if let Some((version, entity, entities, active)) =
                self.scene_ui.entity_active_batch_action(action)
            {
                let valid = self
                    .project_controller
                    .scene_snapshot()
                    .is_some_and(|snapshot| {
                        (
                            snapshot.project,
                            snapshot.scene_asset,
                            snapshot.project_revision,
                            snapshot.author_revision,
                        ) == version
                            && entities
                                .iter()
                                .all(|id| snapshot.scene.entities.contains_key(id))
                    })
                    && self.project_controller.scene_selected_entity() == Some(entity)
                    && self.project_controller.scene_edit_ready()
                    && self.project_controller.can_modify_project();
                if valid {
                    let label = if entities.len() > 1 {
                        "批量设置实体启用状态"
                    } else {
                        "设置实体启用状态"
                    };
                    let outcome = self.project_controller.scene_submit_edit(
                        scene_editor::SceneEditRequest::SetEntitiesActive { entities, active },
                        label,
                        false,
                    );
                    self.apply_project_outcome(outcome);
                } else {
                    self.apply_editor_warning("实体状态已改变，请重新操作");
                }
                changed = true;
                continue;
            }
            if self.scene_parameter_action(action) {
                changed = true;
                continue;
            }
            if let Some(result) = self
                .scene_ui
                .material_action(action, &mut self.project_controller)
            {
                self.apply_project_outcome(result);
                changed = true;
                continue;
            }
            if let Some(entity) = self.scene_ui.hierarchy_action(action) {
                self.inspector_owner = InspectorOwner::Editor;
                let result = self.project_controller.select_scene_entity(entity);
                self.apply_project_outcome(result);
                changed = true;
                continue;
            }
            if let Some(result) = self
                .editor_documents
                .scene_display_action(&mut self.declarative, action)
            {
                match result {
                    Ok(demand) => {
                        self.project_controller.set_scene_resource_demand(demand);
                    }
                    Err(error) => self.apply_editor_warning(error),
                }
                changed = true;
                continue;
            }
            if let Some(result) = self
                .editor_documents
                .scene_playback_action(&mut self.declarative, action)
            {
                if let Err(error) = result {
                    self.apply_editor_warning(error);
                }
                changed = true;
                continue;
            }
            if self.scene_create_action(action) {
                changed = true;
                continue;
            }
            match self.editor_documents.preview_action(
                &mut self.declarative,
                &mut self.project_controller,
                action,
            ) {
                Err(error) => {
                    self.apply_editor_warning(error);
                    changed = true;
                    continue;
                }
                Ok(true) => {
                    if self
                        .editor_documents
                        .active_model_mut()
                        .is_some_and(|model| model.is_trace_mode_action(action))
                    {
                        self.reveal_model_controls();
                    }
                    self.sync_model_controls();
                    changed = true;
                    continue;
                }
                Ok(false) => {}
            }
            if let Some((asset, command)) = self.editor_documents.command_for(action) {
                if self
                    .project_controller
                    .active_document()
                    .is_some_and(|(id, _)| id == asset)
                {
                    if command.starts_with("blueprint-") {
                        self.handle_blueprint_command(command);
                    } else {
                        self.handle_scene_command(command);
                    }
                }
                changed = true;
                continue;
            }
            if let Some(outcome) = self.editor_documents.scene_gesture_action(
                &self.declarative,
                &mut self.project_controller,
                action,
                self.preview_error.is_some(),
            ) {
                if self.editor_documents.scene_interaction_active()
                    && self.scene_parameter_draft.is_some()
                {
                    self.scene_parameter_draft = None;
                    self.editor_documents.set_scene_parameter_preview(None);
                    self.scene_ui.cancel_author_drafts(&mut self.declarative);
                }
                if outcome == ProjectControllerOutcome::default() {
                    self.refresh_scene_ui();
                } else {
                    self.apply_project_outcome(outcome);
                }
                changed = true;
                continue;
            }
            if let Some(result) = self.editor_documents.pick_action(&self.declarative, action) {
                let selection = self.editor_documents.active_scene_ids().and_then(|ids| {
                    eui_components::ImageViewportAction::from_ui(action, ids.viewport)
                });
                match result {
                    Ok(Some(entity)) => {
                        self.inspector_owner = InspectorOwner::Editor;
                        let mode = scene_editor_frontend::editor_controller::selection_mode_from_viewport_action(
                            selection.as_ref(),
                        );
                        self.editor_documents.cancel_scene_gestures();
                        let outcome = self.project_controller.pick_scene_entity(entity, mode);
                        self.apply_project_outcome(outcome);
                    }
                    Ok(None) => {
                        self.editor_documents.cancel_scene_gestures();
                        let outcome = self.project_controller.clear_scene_selection();
                        self.apply_project_outcome(outcome);
                    }
                    Err(error) => self.apply_editor_warning(error),
                }
                changed = true;
                continue;
            }
            if let Some(result) = self
                .editor_documents
                .camera_action(&mut self.declarative, action)
            {
                match result {
                    Ok(true) => {
                        self.inspector_owner = InspectorOwner::Editor;
                        self.refresh_scene_ui();
                    }
                    Ok(false) => {}
                    Err(error) => self.apply_editor_warning(error),
                }
                changed = true;
                continue;
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
                && command.starts_with("ui-author-")
            {
                let outcome = match command.as_str() {
                    "ui-author-save" => self.project_controller.ui_save(),
                    "ui-author-refresh" => self.project_controller.ui_refresh(),
                    _ => continue,
                };
                self.apply_project_outcome(outcome);
                changed = true;
                continue;
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
                && command.starts_with("scene-")
            {
                self.handle_scene_command(&command);
                changed = true;
                continue;
            }
            #[cfg(target_arch = "wasm32")]
            if action.source == self.ids.project_dialog_cancel
                && action.kind == UiActionKind::Activated
            {
                self.close_web_project_dialog();
                changed = true;
                continue;
            }
            #[cfg(target_arch = "wasm32")]
            if action.source == self.ids.project_dialog_confirm
                && action.kind == UiActionKind::Activated
            {
                self.confirm_web_project_dialog();
                changed = true;
                continue;
            }
            #[cfg(target_arch = "wasm32")]
            if action.source == self.ids.project_modal && action.kind == UiActionKind::Dismissed {
                self.project_dialog = None;
                changed = true;
                continue;
            }
            if action.source == self.ids.title_menu
                && action.kind == UiActionKind::Activated
                && let UiActionValue::Text(command) = &action.value
            {
                changed |= self.execute_command_id(command);
                continue;
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
                && command.starts_with("editor-")
            {
                self.handle_editor_command(&command);
                changed = true;
            }
            for browser_action in self.browser_actions(action) {
                self.handle_browser_action(browser_action);
                changed = true;
            }
            if action.source == self.ids.activity_bar
                && let UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(value)),
                    ..
                } = &action.value
            {
                if matches!(
                    action.kind,
                    UiActionKind::SelectionChanged | UiActionKind::Expanded
                ) {
                    if value == "blueprint-variables" {
                        self.show_blueprint_sidebar_view(value);
                        changed = true;
                    }
                    self.structure_editor = match value.as_str() {
                        "scene-hierarchy-view" => Some(crate::editor_registry::EditorKind::Scene),
                        "model-hierarchy-view" => Some(EditorKind::Model),
                        "ui-hierarchy-view" => Some(crate::editor_registry::EditorKind::Ui),
                        "blueprint-hierarchy-view" => {
                            Some(crate::editor_registry::EditorKind::Blueprint)
                        }
                        _ => self.structure_editor,
                    };
                }
                if value == "project"
                    && matches!(
                        action.kind,
                        UiActionKind::SelectionChanged
                            | UiActionKind::Expanded
                            | UiActionKind::Collapsed
                    )
                {
                    let handled = self.handle_project_activity_action(action.kind);
                    if self
                        .tool_view_owner("project")
                        .is_some_and(|(region, _, _)| region == WorkbenchRegion::Panel)
                    {
                        self.set_project_panel_collapsed(
                            action.kind == UiActionKind::Collapsed && !handled,
                        );
                    }
                    self.sync_command_states();
                    changed = true;
                } else if action.kind == UiActionKind::SelectionChanged
                    && (value == "user" || value == "settings")
                {
                    changed |= self.reset_global_activity();
                    if value == "settings" {
                        self.open_global_settings();
                        changed = true;
                    }
                }
            }
        }
        if ui_inspector_changed {
            changed |= self.process_author_actions();
            #[cfg(feature = "allocation-diagnostics")]
            let _ui_inspector_phase = crate::allocation_diagnostics::stage(
                crate::allocation_diagnostics::INSPECTOR_REFRESH,
            );
            self.inspector_host
                .sync_ui(
                    &mut self.declarative,
                    &self.project_controller,
                    &self.author_views,
                )
                .expect("UI Inspector action rows must reconcile");
            #[cfg(feature = "allocation-diagnostics")]
            drop(_ui_inspector_phase);
        }
        if !frame.actions.is_empty() {
            changed |= self.sync_blueprint_inspector_group_interaction();
        }
        for edit in self.blueprint_views.take_edit_actions() {
            self.apply_blueprint_action(edit);
            changed = true;
        }
        changed |= self.process_ui_widget_getter_requests();
        changed |= self.process_hierarchy_actions();
        if self.finish_scene_parameters() {
            changed = true;
        }
        changed |= self.process_basic_edits();
        self.sync_author_interaction_hint();
        if let Some(outcome) = self.project_controller.poll_async() {
            self.apply_project_outcome(outcome);
            changed = true;
        }
        // This turn can receive a completed export after update's earlier poll.
        // Handoff only after the final normal-frame receipt consumer, without
        // keeping an extra redraw/pending gate alive while content is suspended.
        changed |= self.service_export_files();
        changed |= self.resume_settings_navigation();
        changed |= self.resume_project_switch();
        changed |= self.editor_documents.reflow(&mut self.declarative);
        if self.refresh_visible_images() {
            changed |= self.sync_project_browser_thumbnails();
        }
        changed |= self.reconcile_project_settings_tab();
        changed |= self.sync_start_page_visibility();
        self.refresh_scene_drop_target();
        // All input-batch actions and their available receipts are complete.
        // Release only the old frame snapshot before the final Run projection.
        changed |= self.settle_application_run_gate();
        changed |= self.sync_editor_titlebar();
        // Actions can reveal a dock or restore it after Stop. Publish its newest
        // accepted presentation before this frame is rendered, without another input.
        changed |= self.sync_run_output();
        // A canvas drag can move the preview without emitting a Project command or EUI
        // action. Consume its field changes in this input frame, including hidden axes.
        if self.inspector_host.ui.needs_field_sync(&self.author_views) {
            changed |= self
                .inspector_host
                .sync_ui(
                    &mut self.declarative,
                    &self.project_controller,
                    &self.author_views,
                )
                .expect("UI Inspector canvas projection");
        }
        let mesh_changed = changed || frame.mesh_changed;
        let mesh = if changed {
            self.declarative.apply_bindings();
            let _render_observation = self.authoring_observations.spans(
                cell_project::diagnostics::ProjectPerformanceStage::UiRenderFrame,
                &self.project_controller,
            );
            self.declarative.runtime_mut().render(size)
        } else {
            frame.mesh.clone()
        };
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        let (mesh, mesh_changed) = if self.editor_ui_after_frame(&frame) {
            self.declarative.apply_bindings();
            let mesh = self.declarative.runtime_mut().render(size);
            self.editor_ui_after_selection_render();
            (mesh, true)
        } else {
            (mesh, mesh_changed)
        };
        self.sync_blueprint_palette();
        self.sync_basic_clipboard_offer();
        self.persist_workbench_layout(false);
        self.application_run_ui.library_advance.end_frame();
        FrameOutput::new(mesh, mesh_changed)
    }
}
