//! 外壳服务与交互辅助：项目浏览器壳层状态/快捷键、UI 画布导航、标题栏命中几何、字体失败回退、全局渲染偏好及资源导入导出轮询。

use super::*;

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
        let visible = self
            .with_widget_as::<Workbench, _>(self.ids.workbench, |workbench| {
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
        visible
            && self
                .with_widget_as::<eui_components::SideBarHost, _>(host_id, |host| {
                    host.active_key() == Some(container.as_str())
                        && host.view_expanded(&container, "project") == Some(true)
                })
                .unwrap_or(false)
    }

    pub(super) fn project_browser_write_context_active(&self) -> bool {
        if !self.project_browser_project_owner_visible() {
            return false;
        }
        let focused = self.declarative.runtime().scene().focused_widget();
        self.with_widget_as::<ProjectBrowser, _>(self.ids.project_browser, |browser| {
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
    pub(super) fn browser_history(&self, command: CellEditorCommand) -> Option<Option<String>> {
        if !matches!(command, CellEditorCommand::Undo | CellEditorCommand::Redo)
            || !self.project_browser_surface_visible()
        {
            return None;
        }
        let focus = self.declarative.runtime().scene().focused_widget()?;
        let browser_focused = self
            .with_widget_as::<ProjectBrowser, _>(self.ids.project_browser, |browser| {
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
        self.with_widget_as_mut::<ProjectBrowser, _>(self.ids.project_browser, |browser| {
            match shortcut {
                ProjectBrowserShortcut::Rename => browser.begin_selected_rename_action(),
                ProjectBrowserShortcut::Duplicate => browser.selected_duplicate_action(),
                ProjectBrowserShortcut::Delete => browser.request_selected_delete_action(),
            }
        })
        .flatten()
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
        if let Some(state) = self
            .with_widget_as::<ProjectBrowser, _>(self.ids.project_browser, ProjectBrowser::snapshot)
        {
            if self.project_controller.update_browser_projection(&state) {
                self.browser_thumbnail_projection = None;
                // Replacing Browser source data clears its external authorization even when
                // the Scene and viewport have not changed. Renew it for the new directory.
                self.scene_drop_configuration = None;
                let model = self.project_controller.model().clone();
                self.with_widget_as_mut::<ProjectBrowser, _>(
                    self.ids.project_browser,
                    |browser| {
                        browser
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

    pub(super) fn delete_requested(&self, input: &eui::UiInputFrame) -> bool {
        #[cfg(test)]
        {
            self.input_state.delete || input.delete_count() > 0
        }
        #[cfg(not(test))]
        {
            let _ = input;
            self.input_state.delete
        }
    }

    pub(super) fn rename_requested(&self, input: &eui::UiInputFrame) -> bool {
        #[cfg(test)]
        {
            self.input_state.rename || input.rename_requested()
        }
        #[cfg(not(test))]
        {
            let _ = input;
            self.input_state.rename
        }
    }

    pub(super) fn duplicate_requested(&self, input: &eui::UiInputFrame) -> bool {
        #[cfg(test)]
        {
            self.input_state.duplicate || input.duplicate_requested()
        }
        #[cfg(not(test))]
        {
            let _ = input;
            self.input_state.duplicate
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
            || self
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
        let overlays = self.declarative.runtime().scene().overlay_manager();
        self.with_widget_as::<Workbench, _>(self.ids.workbench, |workbench| {
            (
                workbench.title_bar_custom_chrome_bounds(),
                workbench.title_bar_interactive_regions_with_overlays(overlays),
            )
        })
    }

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
            self.with_widget_as_mut_preserving_structure::<crate::titlebar_toolbar::TitlebarToolbar, _>(
                id,
                |toolbar| toolbar.cancel_unconfirmed_draft(),
            );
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
