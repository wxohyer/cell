//! `EuiApplication` 宿主接口实现：窗口生命周期、输入路由、剪贴板、原生菜单与 GPU 帧编码。

use super::*;

impl EuiApplication for CellEditor {
    fn native_accessibility_enabled() -> bool {
        crate::runtime_options::frozen().native_accessibility
    }

    fn gpu_requirements() -> render::core::device_profile::GpuRequirements {
        #[cfg(feature = "pathtrace")]
        let mut requirements = render::pathtrace::gpu_requirements(false);
        #[cfg(not(feature = "pathtrace"))]
        let mut requirements = render::core::device_profile::GpuRequirements::default();
        requirements.preferred_compute_storage_buffers =
            requirements.preferred_compute_storage_buffers.max(8);
        requirements
    }
    fn optional_gpu_features() -> wgpu::Features {
        render::fire_preview::OPTIONAL_FEATURES
    }
    fn set_host_waker(&mut self, wake: eui_winit::HostWaker) {
        self.model_controls.set_waker(wake.clone());
        #[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
        self.browser_lifecycle.set_waker(wake.clone());
        #[cfg(feature = "pathtrace")]
        self.editor_documents
            .set_recipe_trace_host_waker(wake.clone());
        self.blueprint_navigation
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.asset_thumbnail_host.set_host_waker(wake.clone());
        self.shared_event_navigation
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.workbench_layout
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.project_settings.set_completion_waker(wake.clone());
        self.audio_inspector.set_completion_waker(wake.clone());
        self.effect_audio.set_completion_waker(wake.clone());
        self.particle_workbench
            .logic
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.behavior_reuse.set_completion_waker(wake.clone());
        #[cfg(feature = "memory-first-authoring")]
        self.recovery_prompt.set_waker(wake.clone());
        #[cfg(feature = "memory-first-authoring")]
        self.set_recovery_reconciliation_waker(wake.clone());
        self.run_output.set_waker(wake.clone());
        self.function_libraries.set_waker(wake.clone());
        self.ui_resource_author.set_completion_waker(wake.clone());
        self.plot_author
            .tasks
            .set_completion_waker(Some(wake.clone()));
        let runtime_wake = self
            .application_run_ui
            .bind_runtime_progress_waker(wake.clone());
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.host
                .set_runtime_progress_waker(Some(runtime_wake.clone()));
        }
        self.application_run_ui
            .scene_tasks
            .set_completion_waker(Some(runtime_wake.clone()));
        self.application_run_ui
            .authorization_retry
            .set_waker(runtime_wake);
        self.application_run_ui
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.boot_automation(wake);
    }

    fn can_close_host_window(&mut self) -> bool {
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        if let Some(automation) = &mut self.automation {
            automation.set_accepting_requests(false);
        }
        self.project_controller
            .resume_retained_import_observation_for_close();
        self.pump_automation();
        self.project_controller.cancel_runtime_export_for_close();
        self.project_controller.cancel_package_export_for_close();
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        let engine_drained = self.automation.as_ref().is_none_or(|automation| {
            automation.close_is_drained() && !automation.has_unresolved_project_results()
        });
        #[cfg(not(all(unix, not(target_arch = "wasm32"))))]
        let engine_drained = true;
        let ready = if !engine_drained
            || self.project_controller.has_pending_operation()
            || self.project_controller.recent_projects_pending()
        {
            self.apply_project_outcome(crate::scene_ui::status(
                "项目操作、发布交付或原请求回执仍未完成，请完成后再退出",
            ));
            false
        } else if self.project_settings.dirty() {
            self.protect_settings_exit();
            false
        } else {
            true
        };
        let ready = if ready
            && let Some(outcome) = self.project_controller.guard_document_recovery_transition()
        {
            self.apply_project_outcome(outcome);
            false
        } else {
            ready
        };
        let ready = ready && self.flush_workbench_layout_on_close();
        if !ready {
            // A refused close is not a persistent pause. Original work continues,
            // and clients can resolve/save/query it through the same service.
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            if let Some(automation) = &mut self.automation {
                automation.set_accepting_requests(true);
            }
        }
        ready
    }

    fn service_host_work(&mut self) -> bool {
        #[cfg(feature = "pathtrace")]
        let trace_changed = self.editor_documents.retire_recipe_trace_receipts();
        #[cfg(feature = "pathtrace")]
        let trace_changed = self
            .editor_documents
            .sync_trace_cpu_budget(&mut self.project_controller)
            || trace_changed;
        #[cfg(not(feature = "pathtrace"))]
        let trace_changed = false;
        let project_changed = self.pump_automation();
        let publication_changed = self.service_export_files();
        let model_environment_changed = self.poll_model_environment();
        // Resource receipts must be consumed even when the window has no visible frames.
        // A host notification does not advance the independent simulation clock.
        let prepared = self.service_application_run_preparation();
        let breakpoints_changed = self.poll_runtime_breakpoint_binding();
        let breakpoint_canvas_changed = self.poll_blueprint_breakpoints();
        if self.application_run_ui.take_runtime_progress() {
            self.service_application_runtime_progress();
        }
        // Computation receipts service only the original zero-time continuation.
        // An accepted, due diagnostic projection can separately request a normal
        // UI frame; ordinary Console traffic keeps its previous scheduling.
        project_changed
            || model_environment_changed
            || publication_changed
            || prepared
            || breakpoints_changed
            || breakpoint_canvas_changed
            || trace_changed
            || (self.tool_view_visible("run-output")
                && ((self.application_run_ui.diagnostic_output_run.is_some()
                    && self.run_output.library_progress_frame_due())
                    || self.run_output.library_ui_access_frame_due()))
    }
    fn retire_gpu_receipts(&mut self) -> bool {
        #[cfg(feature = "pathtrace")]
        {
            let retired = self.editor_documents.retire_recipe_trace_receipts();
            return self
                .editor_documents
                .sync_trace_cpu_budget(&mut self.project_controller)
                || retired;
        }
        #[cfg(not(feature = "pathtrace"))]
        false
    }
    fn init() -> Self {
        Self::new()
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn ui_preparation_failed(&mut self, error: eui::FontLoadError) {
        // A presentation failure never cancels accepted Project commands or their
        // Applied receipts. Only the unavailable view loses input qualification.
        self.retire_unconfirmed_author_drafts_for_font_failure();
        self.retire_font_failed_runtime_surface();
        self.application_run_ui.status = format!("运行视图字体准备失败：{error}");
        self.font_recovery = if error == eui::FontLoadError::AtlasCapacity
            && self.font_recovery == FontRecovery::Ready
        {
            FontRecovery::Requested
        } else {
            FontRecovery::AwaitingNormalFrame
        };
    }

    fn ui_preparation_recovery_frame(&mut self, size: Vec2) -> Option<FrameOutput> {
        if self.font_recovery != FontRecovery::Requested {
            return None;
        }
        self.font_recovery = FontRecovery::AwaitingNormalFrame;
        let font = self.runtime().font_atlas();
        // Host already retired the failed input batch. Repaint the current
        // widget tree only, never run update or dispatch a Project command.
        self.invalidate_detached_ui_surface_residency();
        self.runtime_mut()
            .scene_mut()
            .invalidate_surface_residency();
        font.borrow_mut().trim_glyph_cache();
        let mut mesh = self.runtime_mut().render(size);
        if font.borrow().last_error() == Some(eui::FontLoadError::AtlasCapacity)
            && font.borrow_mut().reduce_zoom_quality()
        {
            font.borrow_mut().take_error();
            self.runtime_mut().retire_display_input();
            self.runtime_mut()
                .scene_mut()
                .invalidate_surface_residency();
            mesh = self.runtime_mut().render(size);
        }
        if font.borrow().last_error().is_none() {
            self.font_recovery = FontRecovery::Repainted;
        }
        // The Host consumes any final error and rejects the entire candidate.
        Some(FrameOutput::new(mesh, true))
    }
    fn suspended_ui_window_focus(&mut self, focused: bool) {
        if !focused {
            self.effect_audio.stop(&self.audio_device);
        }
        self.declarative
            .runtime_mut()
            .scene_mut()
            .observe_suspended_window_focus(focused);
        self.author_views.set_preview_host_window_focused(focused);
        if !focused && let Some(canvas) = &mut self.application_run_ui.graph_trial_canvas {
            canvas.pointer_click.cancel();
        }
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.window_focused = focused;
            if !focused {
                live.run.blueprint_input_parts().1.retire();
            }
            if let Err(error) = live.host.observe_display_suspended_window_focus(focused) {
                log::error!("failed to observe actual focus on suspended runtime UI: {error}");
            }
        }
        self.retire_font_failed_runtime_surface();
    }

    fn input_config() -> InputConfig {
        CellEditorCommandRegistry::new().input_config()
    }

    fn input_config_source() -> Option<&'static str> {
        Some(CellEditorCommandRegistry::input_config_source())
    }

    #[cfg(target_arch = "wasm32")]
    fn web_file_drop_enabled() -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn web_can_drop_files(&self, position: Vec2) -> bool {
        self.audio_drop_destination(Some(position)).is_some()
    }

    #[cfg(target_arch = "wasm32")]
    fn web_drop_files(&mut self, files: web_sys::FileList, position: Vec2) {
        self.handle_web_audio_drop(files, position);
    }

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(drop) = input.dropped_files() {
            if let Some((path, position)) = input.dropped_file() {
                self.open_start_page_drop(path, position);
            }
            self.handle_external_audio_drop(drop);
        }
        self.input_state = EditorInputState {
            delete: input.just_triggered("editor.delete"),
            rename: input.just_triggered("editor.rename"),
            duplicate: input.just_triggered("editor.duplicate"),
        };
        self.author_views
            .set_input_actions(crate::ui_author_view::UiAuthorInputActions {
                author_shortcuts_managed: true,
                confirm: input.just_triggered("editor.confirm"),
                cancel: input.just_triggered("editor.cancel"),
                delete: input.just_triggered("editor.delete"),
                navigate_up: input.just_triggered("editor.navigate_up"),
                navigate_down: input.just_triggered("editor.navigate_down"),
                navigate_home: input.just_triggered("editor.navigate_home"),
                navigate_end: input.just_triggered("editor.navigate_end"),
            });
        self.blueprint_views
            .set_input_actions(crate::blueprint_surface::BlueprintInputActions {
                author_shortcuts_managed: true,
                disconnect: input.active("blueprint.disconnect"),
                spawn_node: None,
                create_comment: false,
                focus_selection: false,
                disconnect_modifiers: input.modifier_mask("blueprint.disconnect"),
                confirm: input.just_triggered("editor.confirm"),
                cancel: input.just_triggered("editor.cancel"),
                delete: input.just_triggered("editor.delete"),
                navigate_up: input.just_triggered("editor.navigate_up"),
                navigate_down: input.just_triggered("editor.navigate_down"),
                navigate_home: input.just_triggered("editor.navigate_home"),
                navigate_end: input.just_triggered("editor.navigate_end"),
            });
        self.hierarchy_views
            .set_cancel_requested(input.just_triggered("editor.cancel"));
        // 搜索是当前输入所有者；仍将原始规范 UI 帧交给 TextInput/按钮，
        // 但不能先行执行底层画布导航、作品快捷键或 Space 试跑。
        if self.blueprint_views.node_search_open() {
            return;
        }
        self.process_ui_navigation(input);
        self.process_blueprint_navigation(input);
        if self.application_input_owned() {
            return;
        }
        self.queue_basic_input(input);
        let Some(command) = self.commands.triggered_command(input) else {
            return;
        };
        if self.text_editor_focused()
            && matches!(
                command,
                crate::command::CellEditorCommand::Undo
                    | crate::command::CellEditorCommand::Redo
                    | crate::command::CellEditorCommand::Cut
                    | crate::command::CellEditorCommand::Copy
                    | crate::command::CellEditorCommand::Paste
            )
        {
            return;
        }
        if matches!(
            command,
            CellEditorCommand::Cut | CellEditorCommand::Copy | CellEditorCommand::Paste
        ) && !self.project_browser_write_context_active()
        {
            return;
        }
        self.execute_command_id(command.id());
    }

    fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        let mut demand = if self.editor_area_visible() {
            self.editor_documents
                .scene_gpu_frame_demand(&self.declarative)
        } else {
            Default::default()
        };
        #[cfg(not(target_arch = "wasm32"))]
        demand.merge(self.saved_scene_gpu.gpu_frame_demand());
        demand.merge(self.editor_documents.recipe_trace_readback_demand());
        demand.merge(self.model_material_frame_demand());
        if let Some(live) = self.application_run_ui.shared.borrow().as_ref()
            && live.authorized
            && live.surface_visible
        {
            if let Some(effect) = live.effect_presentation.as_ref() {
                demand.merge(effect.demand());
            }
            if live.host.scene_host.active_scene().is_some() {
                demand.merge(live.scene_presentation.gpu_frame_demand());
            }
        }
        let thumbnail = self.asset_thumbnail_host.frame_demand();
        demand.merge(eui_winit::FrameDemand {
            gpu_readback_pending: thumbnail.gpu_readback_pending,
            gpu_readback_generation: thumbnail.gpu_readback_generation,
            ..Default::default()
        });
        if self.thumbnail_activity.allows_background_work() {
            demand.cpu_preparation_pending |= thumbnail.cpu_preparation_pending;
            demand.budget_deferred |= thumbnail.budget_deferred;
        }
        demand
    }

    fn frame_policy(&self) -> eui_winit::FramePolicy {
        if self.editor_area_visible() && self.editor_documents.live_fire_playing() {
            eui_winit::FramePolicy::Max
        } else {
            eui_winit::FramePolicy::Dirty
        }
    }

    fn ui_retained_layer_enabled(&self) -> bool {
        self.ui_offscreen_rendering
    }

    fn needs_continuous_redraw(&self) -> bool {
        if self.realtime_rendering.enabled()
            && self.editor_area_visible()
            && self
                .editor_documents
                .needs_realtime_redraw(&self.declarative, self.realtime_rendering)
        {
            return true;
        }
        #[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
        if self.browser_lifecycle.needs_frame() {
            return true;
        }
        #[cfg(feature = "read-scale-benchmark")]
        if self.read_scale_benchmark.needs_frame() {
            return true;
        }
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        if self.automation_editor_ui.needs_frame() || self.automation_screenshot.needs_frame() {
            return true;
        }
        if self.package_picker.is_pending()
            || self.function_package_picker.is_pending()
            || self.function_libraries.is_pending()
        {
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        if self.project_import_picker.is_pending() {
            return true;
        }

        self.audio_preview.needs_frame(&self.audio_device)
            || self.audio_inspector.needs_frame()
            || self.effect_audio.needs_frame()
            || self.particle_workbench.logic.tasks.is_pending()
            || self.blueprint_navigation.tasks.is_pending()
            || self.blueprint_navigation.selecting_pending()
            || self.shared_event_navigation.tasks.is_pending()
            || self.workbench_layout.tasks.is_pending()
            || self.application_run_ui.needs_frame()
            || self.project_settings.needs_frame()
            || self.debugger_ui.needs_frame()
            || self.behavior_reuse.needs_frame()
            || self.recovery_prompt_needs_frame()
            || self
                .run_output
                .needs_frame_for_visibility(self.tool_view_visible("run-output"))
            || self.ui_resource_author.needs_frame()
            || self.plot_author.needs_frame()
            || self.editor_documents.scene_animation_playing()
            || (self.editor_area_visible() && self.editor_documents.scene_fire_needs_redraw())
            || self.basic_edits.needs_frame()
            || self.author_views.pan_inertia_active()
            || self.blueprint_views.pan_inertia_active()
            || self
                .application_run_ui
                .graph_trial_canvas
                .as_ref()
                .is_some_and(|trial| {
                    self.application_run_ui.graph_trial_canvas_visible()
                        && trial.views.pan_inertia_active()
                })
            || self
                .shared_event_navigation
                .views
                .as_ref()
                .is_some_and(|views| views.pan_inertia_active())
            || self.editor_documents.scene_camera_inertia_active()
            || self.editor_documents.material_feedback_pending()
            || (self.material_overlay.inspector_pending
                && self
                    .project_controller
                    .active_document()
                    .is_some_and(|(_, kind)| kind == EditorKind::Material))
            || self.editor_documents.model_animation_active()
            || self.project_controller.needs_background_poll()
            || self.pending_settings_navigation.is_some()
            || self.pending_preview_status.is_some()
            || self.scene_gltf_picker.is_pending()
            || self.image_picker.is_pending()
            || self.hdr_texture_picker.is_pending()
            || self.audio_picker.is_pending()
            || self.gaussian_picker.is_pending()
    }

    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        if self.platform.supports_native_menu() {
            let context = self.command_context();
            let run_gate = std::cell::OnceCell::new();
            self.commands
                .groups()
                .iter()
                .map(|group| {
                    NativeMenuGroup::new(
                        group.title,
                        group
                            .commands
                            .iter()
                            .filter(|command| **command != CellEditorCommand::ImportProject)
                            .flat_map(|command| {
                                let enabled = self
                                    .command_enabled_with_run_gate(*command, &context, &run_gate);
                                let title = if *command == CellEditorCommand::Duplicate && !enabled
                                {
                                    self.basic_command_disabled_reason(*command)
                                        .map(|reason| format!("{} · {reason}", command.title()))
                                        .unwrap_or_else(|| command.title().into())
                                } else {
                                    self.history_command_title(*command)
                                };
                                let mut item =
                                    NativeMenuItem::new(command.id(), title).with_enabled(enabled);
                                if let Some(accelerator) = command.accelerator() {
                                    item = item.with_accelerator(accelerator);
                                }
                                if *command == CellEditorCommand::OpenProject {
                                    vec![
                                        item,
                                        NativeMenuItem::submenu(
                                            "Open Recent",
                                            self.recent_native_items(),
                                        ),
                                        NativeMenuItem::submenu(
                                            "项目回收站",
                                            self.trash_native_items(),
                                        ),
                                    ]
                                } else {
                                    vec![item]
                                }
                            }),
                    )
                })
                .collect()
        } else {
            Vec::new()
        }
    }

    fn handle_native_menu_command(&mut self, command: &str) -> bool {
        self.execute_command_id(command)
    }

    fn clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        if self.settings_tab_active() {
            let scene = self.declarative.runtime().scene();
            return scene
                .clipboard_offer()
                .map(|(target, snapshot)| (scene.clipboard_session(), target, snapshot));
        }
        self.application_clipboard_context()
            .or_else(|| self.author_views.clipboard_context())
            .or_else(|| {
                let scene = self.declarative.runtime().scene();
                scene
                    .clipboard_offer()
                    .map(|(target, snapshot)| (scene.clipboard_session(), target, snapshot))
            })
            .or_else(|| self.basic_clipboard_context())
    }
    fn complete_clipboard(&mut self, completion: eui::ClipboardCompletion) {
        if self.complete_application_clipboard(&completion) {
            return;
        }
        if self.basic_edits.accepts(&completion) {
            self.basic_edits.complete(completion);
        } else if completion.session == self.declarative.runtime().scene().clipboard_session() {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .complete_clipboard(completion);
        } else {
            self.author_views.complete_clipboard(completion);
        }
    }

    #[cfg(all(unix, not(target_arch = "wasm32")))]
    fn take_screenshot_request(&mut self) -> Option<eui_winit::HostScreenshotRequest> {
        self.automation_screenshot
            .take_host_request(self.automation_wake.clone())
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        self.update_editor_frame(input, size)
    }

    fn observe_host_frame(&mut self, stats: eui_winit::HostFrameStats) {
        self.observe_status_fps();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.observe_clean_document_frame();
            self.observe_saved_open_preview_frame();
        }
        self.authoring_observations.observe_host_frame(stats);
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let output = self.process_editor_frame(frame, size);
        self.sync_effect_audio();
        output
    }

    fn window_chrome_hit_test(&self, position: Vec2, _window_size: Vec2) -> WindowChromeHitTest {
        let Some((chrome, regions)) = self.title_bar_interaction_geometry() else {
            return WindowChromeHitTest::Client;
        };
        let contains = |bounds: math::Rect| {
            position.x >= bounds.min.x
                && position.x <= bounds.max.x
                && position.y >= bounds.min.y
                && position.y <= bounds.max.y
        };
        if regions.into_iter().any(contains) {
            WindowChromeHitTest::InteractiveTitleBar
        } else if chrome.width() > 0.0 && chrome.height() > 0.0 && contains(chrome) {
            WindowChromeHitTest::DragRegion
        } else {
            WindowChromeHitTest::Client
        }
    }

    fn window_chrome_interactive_regions(&self, _window_size: Vec2) -> Vec<math::Rect> {
        self.title_bar_interaction_geometry()
            .map(|(_, regions)| regions)
            .unwrap_or_default()
    }

    fn gpu_surface_unavailable(&mut self) {
        self.effect_audio.stop(&self.audio_device);
        self.editor_documents.suspend_fire_presentation();
        self.asset_thumbnail_host.suspend_background_work();
        #[cfg(feature = "pathtrace")]
        self.editor_documents.withdraw_recipe_trace_surface_work();
    }

    fn gpu_ui_surface_plans(&self, plans: &mut Vec<eui::UiSurfacePlan>) {
        if let Some(live) = self.application_run_ui.shared.borrow().as_ref() {
            if live.authorized && live.surface_visible {
                live.host.export_gpu_plans(plans);
            }
        }
    }
    fn invalidate_detached_ui_surface_residency(&mut self) {
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.host.invalidate_gpu_surface_residency();
        }
    }
    fn gpu_ui_surface_ready(
        &mut self,
        image: eui::ExternalImageId,
        generation: u64,
        ready: bool,
    ) -> bool {
        self.application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .is_some_and(|live| live.host.accept_gpu_surface(image, generation, ready))
    }
    fn gpu_frame_presented(&mut self) {
        match self.font_recovery {
            FontRecovery::Repainted => {
                self.font_recovery = FontRecovery::AwaitingNormalFrame;
                let message = if self.runtime().font_atlas().borrow().zoom_raster_limit() < 128.0 {
                    "已重建字体缓存并降低放大文字的采样精度。"
                } else {
                    "已重建字体缓存，可以继续编辑。"
                };
                self.application_run_ui.status = message.into();
                self.show_project_message(
                    "font-capacity",
                    message,
                    eui::MessageKind::Warning,
                    false,
                );
            }
            // A normal presentation must succeed before another recovery, so
            // content generated only during update cannot cause a retry loop.
            FontRecovery::AwaitingNormalFrame => self.font_recovery = FontRecovery::Ready,
            _ => {}
        }
        if self.editor_area_visible() {
            self.editor_documents
                .gpu_frame_presented(self.declarative.runtime().scene().is_window_focused());
        }
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            if let Some(effect) = &mut live.effect_presentation {
                effect.presented();
            }
            let current = live.scene_presentation.world_ui_presentation();
            live.host.world_input().publish(current);
        }
    }
    fn encode_gpu_frame_after_ui_surfaces(&mut self, post: &mut eui_winit::UiSurfaceGpuFrame<'_>) {
        self.encode_application_scene(post);
    }
    fn encode_gpu_frame(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) {
        #[cfg(not(target_arch = "wasm32"))]
        self.saved_scene_gpu.encode(
            frame,
            self.project_controller
                .saved_open_preview()
                .map(|source| source.generation),
        );
        #[cfg(feature = "read-scale-benchmark")]
        self.read_scale_benchmark
            .observe_scale_factor(f64::from(frame.scale_factor));
        if let Some(views) = &self.shared_event_navigation.views {
            let mut bp_frame = blueprint_editor_frontend::blueprint_paint::BlueprintGpuFrame {
                context: frame.context,
                encoder: frame.encoder,
                pins: frame.pins,
                images: frame.images,
                resources: frame.resources,
                scale_factor: frame.scale_factor,
            };
            let _ = views.encode_grid(self.declarative.runtime().scene(), &mut bp_frame);
        }
        if self.application_run_ui.graph_trial_canvas_visible()
            && let Some(canvas) = &self.application_run_ui.graph_trial_canvas
        {
            let mut bp_frame = blueprint_editor_frontend::blueprint_paint::BlueprintGpuFrame {
                context: frame.context,
                encoder: frame.encoder,
                pins: frame.pins,
                images: frame.images,
                resources: frame.resources,
                scale_factor: frame.scale_factor,
            };
            let _ = canvas
                .views
                .encode_grid(self.declarative.runtime().scene(), &mut bp_frame);
        }

        self.asset_thumbnail_host
            .set_device_resources(frame.context.device_resources().clone());

        if self.editor_area_visible() {
            match self.editor_documents.encode_gpu(&self.declarative, frame) {
                Ok(true) => self.set_scene_preview_error(None),
                Ok(false) => {}
                Err(error) => self.set_scene_preview_error(Some(error)),
            }
        } else {
            self.editor_documents
                .release_unused_material_images(&[], frame);
        }
        self.encode_model_material_images(frame);
        if self.thumbnail_activity.allows_background_work()
            && !self.project_controller.has_pending_author_operation()
            && !self.editor_documents.scene_camera_inertia_active()
        {
            if let Err(error) = self.asset_thumbnail_host.encode_pending(frame) {
                log::warn!("thumbnail preparation deferred: {error}");
            }
        } else {
            self.asset_thumbnail_host.suspend_background_work();
        }
    }
}
