//! 场景视口刷新、拖放导入、缩略图同步、场景命令与检视器焦点绑定。

use super::*;

impl CellEditor {
    pub(super) fn refresh_visible_images(&mut self) -> bool {
        if !self.project_browser_surface_visible() {
            let pictures = self.project_controller.set_visible_images(&[]);
            let assets = self.project_controller.set_visible_asset_thumbnails(&[]);
            return pictures || assets;
        }
        if self.project_controller.has_pending_operation() {
            return false;
        }
        let assets = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_browser, |widget| {
                resource_browser::visible_asset_interest(
                    widget
                        .as_any()
                        .downcast_ref::<ProjectBrowser>()
                        .expect("project browser"),
                )
            })
            .unwrap_or_default();
        let images_changed = self.project_controller.set_visible_images(&assets);
        let assets_changed = self
            .project_controller
            .set_visible_asset_thumbnails(&assets);
        images_changed || assets_changed
    }

    /// Interest is scheduling state; only a changed authorized pixel projection
    /// mutates Browser widgets. It must never refresh unrelated editor panels.
    pub(super) fn sync_project_browser_thumbnails(&mut self) -> bool {
        let mut image_thumbnails = self
            .project_controller
            .image_previews()
            .into_iter()
            .map(|(asset, preview)| (asset, preview.thumbnail))
            .collect::<Vec<_>>();
        image_thumbnails.extend(self.project_controller.asset_thumbnail_previews());
        image_thumbnails.sort_by_key(|(asset, _)| *asset);
        if self
            .browser_thumbnail_projection
            .as_ref()
            .is_some_and(|before| {
                before.len() == image_thumbnails.len()
                    && before.iter().zip(&image_thumbnails).all(
                        |((asset, pixels), (next_asset, next))| {
                            asset == next_asset
                                && pixels.width == next.width
                                && pixels.height == next.height
                                && std::sync::Arc::ptr_eq(&pixels.pixels, &next.pixels)
                        },
                    )
            })
        {
            return false;
        }
        self.browser_thumbnail_projection = Some(image_thumbnails.clone());
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                let keys = image_thumbnails
                    .iter()
                    .map(|(asset, _)| asset.to_string())
                    .collect::<Vec<_>>();
                browser.retain_image_thumbnails(&keys);
                for (asset, preview) in image_thumbnails {
                    browser.set_image_thumbnail(
                        asset.to_string(),
                        preview.pixels,
                        preview.width,
                        preview.height,
                    );
                }
            });
        true
    }

    pub(super) fn refresh_scene_ui(&mut self) {
        self.advance_blueprint_navigation();
        self.resume_active_ui_projection();
        if self.blueprint_maximize_project.is_some()
            && (self.blueprint_maximize_project
                != self.project_controller.current_project_id().zip(
                    self.project_controller
                        .active_document()
                        .map(|(asset, _)| asset),
                )
                || !self.author_surface_is_blueprint())
        {
            self.restore_blueprint_maximize();
        }
        if self.scene_focus_owner.is_some() && self.scene_focus_owner != self.scene_layout_owner() {
            self.set_scene_focus(false);
        }
        if let Some((lease, value)) = self.scene_ui.submitted_transform() {
            self.editor_documents
                .preview_inspector_submission(lease, value);
        }
        let mut opened_ui_logic = false;
        if self.pending_ui_logic_navigation.is_some()
            && !self.project_controller.has_pending_operation()
        {
            let intent = self
                .pending_ui_logic_navigation
                .take()
                .expect("pending navigation");
            if self.project_controller.current_project_id() == Some(intent.project)
                && self.project_controller.active_document() == Some((intent.asset, EditorKind::Ui))
            {
                if let Some((revision, graph, node)) = self
                    .project_controller
                    .ui_behavior_entry(&intent.host_event, intent.target)
                {
                    self.inspector_host.ui.cancel_focused_draft_for_transition(
                        &mut self.declarative,
                        &self.author_views,
                    );
                    self.inspector_host
                        .blueprint
                        .cancel_focused_draft(&mut self.declarative, &self.blueprint_views);
                    self.project_controller.select_blueprint_graph_target(graph);
                    self.pending_ui_entry_focus =
                        Some((intent.project, intent.asset, revision, graph, node));
                    self.editor_documents.set_ui_author_surface(
                        &mut self.declarative,
                        ui_editor_frontend::author_view::UiAuthorSurface::Logic,
                    );
                    self.inspector_owner = InspectorOwner::Editor;
                    self.basic_edits.retire_view_offers();
                    opened_ui_logic = true;
                } else if let Err(error) = self.start_shared_event_navigation(intent) {
                    self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
                }
            }
        }
        let scene_observation = self.authoring_observations.spans(
            cell_project::diagnostics::ProjectPerformanceStage::UiSceneBuild,
            &self.project_controller,
        );
        self.editor_documents.sync_observed(
            &mut self.declarative,
            &mut self.project_controller,
            self.preview_error.is_some(),
            self.authoring_observations.pending(),
        );
        drop(scene_observation);
        self.sync_project_browser_thumbnails();
        if let Some(ids) = self.editor_documents.active_scene_ids() {
            self.scene_ui.set_canvas_ids(ids);
        }
        if let Some(views) = self.editor_documents.active_ui_views() {
            let ids: Vec<_> = ["ui-author-hierarchy", "ui-author-palette"]
                .into_iter()
                .filter_map(|name| self.declarative.output().id(name))
                .collect();
            views.rebind_sidebars(self.declarative.runtime_mut().scene_mut(), &ids);
            self.author_views = views;
        }
        let inspector_observation = self.authoring_observations.spans(
            cell_project::diagnostics::ProjectPerformanceStage::UiInspectorRefresh,
            &self.project_controller,
        );
        #[cfg(feature = "allocation-diagnostics")]
        let _ui_inspector_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::INSPECTOR_REFRESH);
        self.inspector_host
            .sync_ui(
                &mut self.declarative,
                &self.project_controller,
                &self.author_views,
            )
            .expect("UI Inspector rows must reconcile");
        #[cfg(feature = "allocation-diagnostics")]
        drop(_ui_inspector_phase);
        self.inspector_host
            .sync_blueprint(
                &mut self.declarative,
                &mut self.project_controller,
                self.editor_documents.active_blueprint_views(),
                &mut self.blueprint_views,
            )
            .expect("Blueprint Inspector rows must reconcile");
        // 切换文档或打开资源内的蓝图时，检查器会重新绑定当前画布。
        self.sync_blueprint_interaction_preferences();
        drop(inspector_observation);
        self.authoring_observations
            .after_refresh(&self.project_controller, &self.editor_documents);

        let document = self
            .project_controller
            .current_project_id()
            .zip(self.project_controller.active_document())
            .map(|(project, (asset, kind))| (project, asset, kind));
        let document_changed = self.presented_document != document;
        let opening_blueprint =
            document_changed && matches!(document, Some((_, _, EditorKind::Blueprint)));
        if document_changed {
            if !opening_blueprint
                && matches!(self.presented_document, Some((_, _, EditorKind::Blueprint)))
            {
                self.leave_blueprint_sidebar();
            }
            self.presented_document = document;
            if document.is_some() {
                self.start_page_pinned = false;
            }
            if let Some((_, _, kind)) = document {
                self.show_author_hierarchy(kind);
            }
        }
        self.editor_documents.validate_scene_gestures(
            &self.declarative,
            &self.project_controller,
            self.preview_error.is_some(),
        );
        self.sync_scene_inspector();
        if self.scene_ui.submitted_transform().is_none() {
            self.editor_documents
                .preview_inspector_draft(self.scene_ui.draft_transform());
        }
        if let Some((component, point)) = self.editor_documents.scene_curve_control_point() {
            self.scene_ui.select_curve_control_point(component, point);
        }
        let curve_mode = self.editor_documents.scene_curve_control_mode();
        if let Some(snapshot) = self.project_controller.scene_snapshot() {
            let curves = snapshot
                .scene
                .components
                .values()
                .filter(|component| {
                    cell_3d::parametric::ParametricCurve::from_component(&component.kind).is_some()
                })
                .map(|component| component.id)
                .collect::<Vec<_>>();
            for component in curves {
                self.scene_ui
                    .set_curve_control_mode(component, curve_mode == Some(component));
            }
        }
        if let Some((component, kind)) = self.editor_documents.scene_visual_component() {
            self.scene_ui
                .sync_parametric_preview(&mut self.declarative, component, &kind);
        } else if let Some(draft) = &self.scene_parameter_draft {
            let (component, kind) = draft.inspector_preview();
            self.scene_ui
                .sync_parametric_preview(&mut self.declarative, component, kind);
        } else if let Some((component, kind)) = self
            .editor_documents
            .active_scene_parameter_preview_target()
        {
            self.scene_ui
                .sync_parametric_preview(&mut self.declarative, component, &kind);
        }
        self.refresh_author_ui();
        if opened_ui_logic {
            self.show_hierarchy(EditorKind::Ui);
            if let Some(canvas) = self
                .blueprint_views
                .canvas_widget_id(self.declarative.runtime().scene())
            {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .request_focus(canvas);
            }
        }
        self.sync_hierarchy_trees();
        self.sync_model_hierarchy();
        self.sync_model_controls();
        self.sync_particle_workbench();
        if opening_blueprint {
            self.show_blueprint_sidebar_view("blueprint-variables");
        }
        self.sync_graph_directory();
        self.sync_blueprint_breadcrumb();
        self.sync_blueprint_palette();
        self.select_inspector_tab();
        // Document mounting establishes the real view identity after the early binding pass.
        self.sync_recipe_author();
        self.sync_material_author();
        if let Some((project, asset, revision, graph, node)) = self.pending_ui_entry_focus {
            if self.project_controller.current_project_id() != Some(project)
                || self.project_controller.active_document() != Some((asset, EditorKind::Ui))
                || self.project_controller.blueprint_graph_target() != Some(graph)
                || !self
                    .editor_documents
                    .active_ui_views()
                    .is_some_and(|views| {
                        views.surface() == ui_editor_frontend::author_view::UiAuthorSurface::Logic
                    })
                || self
                    .project_controller
                    .ui_snapshot()
                    .is_some_and(|snapshot| snapshot.document_revision != revision)
            {
                self.pending_ui_entry_focus = None;
            } else if self
                .project_controller
                .blueprint_snapshot()
                .is_some_and(|snapshot| {
                    snapshot.project == project
                        && snapshot.asset == asset
                        && snapshot.document_revision == revision
                        && snapshot.graph == graph
                        && snapshot.document.node(node).is_some()
                })
            {
                self.project_controller.blueprint_select_node(Some(node));
                if self
                    .blueprint_views
                    .focus_node(self.declarative.runtime_mut().scene_mut(), node)
                {
                    self.pending_ui_entry_focus = None;
                }
            }
        }
        self.sync_application_output();
        self.sync_editor_titlebar();
        self.refresh_scene_drop_target();
        self.sync_start_page_visibility();
    }

    pub(super) fn editor_area_visible(&self) -> bool {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |widget| {
                let w = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let bounds = w.region_bounds(WorkbenchRegion::Editor);
                !w.layout_state().panel_maximized && bounds.width() > 0. && bounds.height() > 0.
            })
            .unwrap_or(false)
    }

    pub(super) fn scene_drop_bounds(&self) -> Option<math::Rect> {
        self.preview_error
            .is_none()
            .then(|| self.scene_viewport_bounds())
            .flatten()
    }

    pub(super) fn scene_viewport_bounds(&self) -> Option<math::Rect> {
        if !self.project_controller.scene_editor_active() {
            return None;
        }
        self.visible_viewport_bounds(self.scene_ui.viewport)
    }

    pub(super) fn visible_viewport_bounds(&self, viewport: WidgetId) -> Option<math::Rect> {
        let scene = self.declarative.runtime().scene();
        let editor = scene.with_widget(self.ids.workbench, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            (!workbench.layout_state().panel_maximized)
                .then(|| workbench.region_bounds(WorkbenchRegion::Editor))
        })??;
        let viewport = scene.with_widget(viewport, |widget| widget.bounds())?;
        let bounds = math::Rect::from_min_max(
            Vec2::new(
                editor.min.x.max(viewport.min.x),
                editor.min.y.max(viewport.min.y),
            ),
            Vec2::new(
                editor.max.x.min(viewport.max.x),
                editor.max.y.min(viewport.max.y),
            ),
        );
        [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]
            .iter()
            .all(|value| value.is_finite())
            .then_some(bounds)
            .filter(|bounds| bounds.width() > 0. && bounds.height() > 0.)
    }

    pub(super) fn show_model_import_result(&mut self, outcome: &ProjectControllerOutcome) {
        if outcome.status.starts_with("正在导入 glTF") {
            self.scene_import_feedback_pending = true;
            self.show_scene_import_message(
                "正在导入 3D 资源，完成后会显示结果…",
                eui::MessageKind::Loading,
                true,
            );
        } else if outcome.error_code.is_some() {
            self.show_scene_import_message(outcome.status.clone(), eui::MessageKind::Error, true);
        }
    }

    pub(super) fn refresh_scene_drop_target(&mut self) {
        let configuration = self
            .project_controller
            .scene_drop_target_id()
            .zip(self.scene_drop_bounds());
        let rows = self.particle_resource_drop_rows();
        let cache = configuration
            .clone()
            .or_else(|| rows.first().map(|(_, id, rect)| (id.clone(), *rect)));
        if cache == self.scene_drop_configuration
            && rows == self.particle_workbench.resource_drop_rows
        {
            return;
        }
        let geometry_changed = self
            .scene_drop_configuration
            .as_ref()
            .zip(cache.as_ref())
            .is_some_and(|((_, previous), (_, current))| previous != current)
            || rows != self.particle_workbench.resource_drop_rows;
        self.particle_workbench.resource_drop_rows = rows.clone();
        self.scene_drop_configuration = cache;
        let target = configuration.map(|(id, bounds)| eui_components::ProjectBrowserDropTarget {
            id,
            bounds,
            accepted_entries: self
                .project_controller
                .model()
                .items
                .iter()
                .filter(|item| {
                    item.kind == eui_components::ProjectExplorerItemKind::Prefab
                        || item.kind
                            == eui_components::ProjectExplorerItemKind::Custom("cell.effect".into())
                        || item.kind
                            == eui_components::ProjectExplorerItemKind::Custom(
                                "gaussian-splat".into(),
                            )
                })
                .map(|item| ProjectBrowserEntryRef {
                    source_id: "project".into(),
                    entry_key: item.key.clone(),
                })
                // Keep the temporary allocation bounded as well as the component's
                // accepted target. The sentinel entry causes atomic rejection above its limit.
                .take(65_537)
                .collect(),
        });
        let mut targets: Vec<_> = target.into_iter().collect();
        for (key, id, bounds) in rows {
            use eui_components::ProjectExplorerItemKind as Kind;
            let accepted_entries = self
                .project_controller
                .model()
                .items
                .iter()
                .filter(|item| match item.kind {
                    Kind::Audio => {
                        matches!(key.as_str(), "view" | "group:resources" | "group:audio")
                            || key.starts_with("audio:")
                    }
                    Kind::Model => {
                        matches!(key.as_str(), "view" | "group:resources" | "group:models")
                    }
                    Kind::Texture => matches!(key.as_str(), "group:textures" | "group:resources"),
                    _ => false,
                })
                .take(65_537)
                .map(|item| ProjectBrowserEntryRef {
                    source_id: "project".into(),
                    entry_key: item.key.clone(),
                })
                .collect::<Vec<_>>();
            if !accepted_entries.is_empty() {
                targets.push(eui_components::ProjectBrowserDropTarget {
                    id,
                    bounds,
                    accepted_entries,
                });
            }
        }
        // Drop targets contain presentation data, never Widget identities or children.

        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .unwrap();
                if geometry_changed {
                    // A layout change ends the old pointer gesture. Completed intents remain
                    // queued and still pass the current Scene/geometry checks before writing.
                    browser.cancel_drag();
                }
                if browser.set_drop_targets(targets).is_err() {
                    // An oversized or invalid target never leaves a prior scene target active.
                    let _ = browser.set_drop_targets(Vec::new());
                }
            });
    }

    pub(super) fn handle_scene_drop(
        &mut self,
        source_id: String,
        keys: Vec<String>,
        target: String,
        position: Vec2,
    ) {
        if target.starts_with("fx-drop:") {
            self.handle_particle_resource_drop(source_id, keys, target, position);
            return;
        }
        let visible_target = self.scene_drop_bounds().is_some_and(|bounds| {
            position.x.is_finite()
                && position.y.is_finite()
                && position.x >= bounds.min.x
                && position.x < bounds.max.x
                && position.y >= bounds.min.y
                && position.y < bounds.max.y
        });
        if !visible_target
            || keys.len() != 1
            || !self
                .editor_documents
                .canvas_point_available(&self.declarative, position)
        {
            self.apply_editor_warning(
                "请将单个 Prefab、特效、高斯模型或声音拖入当前可编辑的场景视口",
            );
            return;
        }
        let entry = ProjectBrowserEntryRef {
            source_id,
            entry_key: keys.into_iter().next().unwrap(),
        };
        let outcome = self.project_controller.scene_drop_resource(&target, entry);
        self.inspector_owner = InspectorOwner::Editor;
        self.apply_project_outcome(outcome);
    }

    pub(super) fn set_scene_preview_error(&mut self, error: Option<String>) {
        if self.preview_error == error {
            return;
        }
        self.preview_error = error;
        self.pending_preview_status = Some(self.preview_error.as_deref().map_or_else(
            || "场景预览已恢复".into(),
            crate::scene_ui::preview_failure_status,
        ));
        // Invalidate a coordinate owner captured before this GPU completion immediately.
        // The next frame publishes the status; queued actions are already unable to write.
        self.refresh_scene_ui();
        self.declarative.apply_bindings();
    }

    pub(super) fn show_scene_import_message(
        &mut self,
        content: impl Into<String>,
        kind: eui::MessageKind,
        persistent: bool,
    ) {
        self.show_project_message("scene-3d-import", content, kind, persistent);
    }

    pub(super) fn show_project_message(
        &mut self,
        key: &str,
        content: impl Into<String>,
        kind: eui::MessageKind,
        persistent: bool,
    ) {
        self.with_project_messages(|messages| {
            let config = eui::MessageConfig::new(content, kind)
                .with_key(key)
                .closable(true);
            messages.open(if persistent {
                config.persistent()
            } else {
                config.with_duration(8.0)
            });
        });
    }

    pub(super) fn with_project_messages(&mut self, update: impl FnOnce(&mut eui::Message)) {
        let Some(id) = self.declarative.output().id("project-import-messages") else {
            return;
        };
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |widget| {
                let host = widget
                    .as_any_mut()
                    .downcast_mut::<crate::blueprint_messages::BlueprintMessages>()
                    .expect("project message host");
                update(&mut host.message);
            });
    }

    fn scene_layout_owner(&self) -> Option<(db::ProjectId, db::AssetId)> {
        let (asset, kind) = self.project_controller.active_document()?;
        if !matches!(kind, EditorKind::Scene | EditorKind::Prefab)
            || self.editor_documents.active_scene_ids().is_none()
        {
            return None;
        }
        self.project_controller
            .current_project_id()
            .map(|p| (p, asset))
    }

    fn set_scene_focus(&mut self, enabled: bool) {
        self.scene_focus_owner = if enabled {
            self.scene_layout_owner()
        } else {
            None
        };
        let active = self.scene_focus_owner.is_some();
        self.editor_documents
            .maximize_active_group(&mut self.declarative, active);
        self.with_workbench_mut(|workbench| workbench.set_editor_maximized(active));
    }

    pub(super) fn handle_scene_command(&mut self, command: &str) {
        if command == "scene-focus" {
            if !self.application_input_owned() && self.scene_layout_owner().is_some() {
                self.set_scene_focus(self.scene_focus_owner.is_none());
            }
            return;
        }
        if let Some(ids) = self.editor_documents.active_scene_ids()
            && scene_editor_frontend::scene_document_view::SceneDocumentView::layout_command(
                ids,
                &mut self.declarative,
                command,
            )
        {
            return;
        }
        self.inspector_owner = InspectorOwner::Editor;
        if matches!(
            command,
            "scene-create" | "scene-place" | "scene-delete" | "scene-save"
        ) && let Some(error) = self.preview_error.as_deref()
        {
            self.apply_editor_warning(crate::scene_ui::preview_failure_status(error));
            return;
        }
        let outcome = match command {
            "scene-display-fast" | "scene-display-preview" => {
                let fast = command == "scene-display-fast";
                let preset = if fast {
                    cell_3d::display::DisplayPreset::EditFast
                } else {
                    cell_3d::display::DisplayPreset::EditPreview
                };
                if let Some(demand) = self.editor_documents.set_scene_display_preset(preset) {
                    self.project_controller.set_scene_resource_demand(demand);
                }
                crate::scene_ui::status(if fast {
                    "Edit Fast · 简洁着色"
                } else {
                    "Edit Preview · 材质和场景光照预览"
                })
            }
            "scene-tool-move"
            | "scene-tool-rotate"
            | "scene-tool-scale"
            | "scene-tool-universal" => {
                use crate::scene_gizmo::Tool;
                let space_label = self.editor_documents.scene_space().label();
                let (tool, hint) = match command {
                    "scene-tool-rotate" => (
                        Tool::Rotate,
                        format!("旋转 · {space_label}：拖动轴环，松开提交"),
                    ),
                    "scene-tool-scale" => (
                        Tool::Scale,
                        "缩放 · 局部坐标：拖动轴端或中心方块，松开提交".to_string(),
                    ),
                    "scene-tool-universal" => (
                        Tool::Universal,
                        format!("通用变换 · {space_label}：箭头平移、轴环旋转、方块缩放"),
                    ),
                    _ => (
                        Tool::Move,
                        format!("平移 · {space_label}：拖动箭头或平面方块，松开提交"),
                    ),
                };
                self.editor_documents.set_scene_tool(tool);
                if let Some(ids) = self.editor_documents.active_scene_ids() {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .request_focus(ids.viewport);
                }
                crate::scene_ui::status(hint)
            }
            "scene-space-toggle" => {
                let msg = self.editor_documents.toggle_scene_space().map_or_else(
                    || "当前没有活动场景视图".to_string(),
                    |space| format!("坐标系已切换为：{}", space.label()),
                );
                if let Some(ids) = self.editor_documents.active_scene_ids() {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .request_focus(ids.viewport);
                }
                crate::scene_ui::status(msg)
            }
            "scene-pivot-cycle" => {
                let msg = self.editor_documents.cycle_scene_pivot().map_or_else(
                    || "当前没有活动场景视图".to_string(),
                    |pivot| format!("变换枢轴已切换为：{}", pivot.label()),
                );
                if let Some(ids) = self.editor_documents.active_scene_ids() {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .request_focus(ids.viewport);
                }
                crate::scene_ui::status(msg)
            }
            "scene-snap-toggle" => {
                let msg = self.editor_documents.toggle_scene_snap().map_or_else(
                    || "当前没有活动场景视图".to_string(),
                    |(enabled, cfg)| {
                        if enabled {
                            format!(
                                "吸附已开启（平移 {:.2}m / 旋转 {:.0}° / 缩放 {:.2}）",
                                cfg.translate_step, cfg.rotate_step_deg, cfg.scale_step
                            )
                        } else {
                            "吸附已关闭".to_string()
                        }
                    },
                );
                if let Some(ids) = self.editor_documents.active_scene_ids() {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .request_focus(ids.viewport);
                }
                crate::scene_ui::status(msg)
            }
            "scene-view-camera" => {
                if let Some(ids) = self.editor_documents.active_scene_ids() {
                    let intent = eui_components::ViewportNavigationAction::ToggleCamera;
                    let _ = self
                        .editor_documents
                        .camera_action(&mut self.declarative, &intent.to_ui(ids.viewport));
                }
                ProjectControllerOutcome::default()
            }
            "scene-fit" => {
                self.editor_documents.fit();
                crate::scene_ui::status("已适应场景")
            }
            "scene-refresh" => self.project_controller.scene_refresh(),
            "scene-create" => self.project_controller.scene_create_entity(),
            "scene-place" => self.project_controller.scene_instantiate_selected_prefab(),
            "scene-delete" => self.project_controller.scene_delete_entity(),
            "scene-save" => self.project_controller.scene_save(),
            "scene-next-clip" => self
                .editor_documents
                .next_scene_animation()
                .map_or_else(crate::scene_ui::warning, |name| {
                    crate::scene_ui::status(format!("动画片段：{name} · 点击播放动画"))
                }),
            "scene-play" => self
                .editor_documents
                .play_scene_animation()
                .map_or_else(crate::scene_ui::warning, |_| {
                    crate::scene_ui::status("动画播放中")
                }),
            "scene-pause" => self
                .editor_documents
                .pause_scene_animation()
                .map_or_else(crate::scene_ui::warning, |_| {
                    crate::scene_ui::status("动画已暂停")
                }),
            "scene-step-back" => self
                .editor_documents
                .step_scene_animation_back()
                .map_or_else(crate::scene_ui::warning, |_| {
                    crate::scene_ui::status("已退回前一帧")
                }),
            "scene-stop" => self
                .editor_documents
                .stop_scene_animation()
                .map_or_else(crate::scene_ui::warning, |_| {
                    crate::scene_ui::status("已回到第0帧")
                }),
            "scene-step" => self
                .editor_documents
                .step_scene_animation()
                .map_or_else(crate::scene_ui::warning, |_| {
                    crate::scene_ui::status("动画已单步")
                }),
            "scene-import-cancel" => self.project_controller.scene_cancel_import(),
            "effect-bindings" => self
                .editor_documents
                .open_effect_bindings(&mut self.declarative, &mut self.project_controller)
                .map_or_else(crate::scene_ui::warning, |_| {
                    crate::scene_ui::status("修改为临时草稿；确认一次写入，取消不改作品")
                }),
            "resource-import" | "effect-import" => {
                let context = self.command_context();
                self.open_resource_import_picker(context.destination.as_ref());
                return;
            }
            "scene-import" => {
                self.import_scene_glb();
                return;
            }
            _ => return,
        };
        self.editor_documents
            .sync_scene_playback_widgets(&mut self.declarative);
        self.editor_documents
            .sync_scene_display_widgets(&mut self.declarative);
        self.apply_project_outcome(outcome);
    }

    pub(super) fn import_scene_glb(&mut self) {
        if !self.project_controller.can_modify_project()
            || self.project_controller.has_pending_operation()
        {
            self.apply_editor_warning("项目忙碌或不可写，请稍后导入");
            return;
        }
        let Some(project) = self.project_controller.current_project_id() else {
            self.apply_editor_warning("请先打开项目");
            return;
        };
        if self.scene_gltf_picker.pick(project) {
            self.apply_project_outcome(crate::scene_ui::status(
                "选择 glTF / GLB 模型及其同目录来源",
            ));
        }
    }

    pub(super) fn refresh_inspector_binding(&mut self) {
        self.sync_audio_inspector();
        self.sync_material_author();
        self.sync_recipe_author();
        let text = match &self.inspector_owner {
            InspectorOwner::Editor => self.project_controller.active_editor_status(),
            InspectorOwner::ProjectBrowser => "请选择一个项目资源".into(),
            InspectorOwner::Project(entry) if entry.source_id == "project" => self
                .project_controller
                .model()
                .items
                .iter()
                .find(|item| item.key == entry.entry_key)
                .map(|item| {
                    let kind = item.secondary.as_deref().unwrap_or("Folder");
                    item.tooltip.as_ref().map_or_else(
                        || format!("{} · {kind}", item.label),
                        |path| format!("{} · {kind}\n{path}", item.label),
                    )
                })
                .unwrap_or_else(|| "请选择一个项目资源".into()),
            InspectorOwner::Project(entry) => {
                format!("只读来源 {} · {}", entry.source_id, entry.entry_key)
            }
        };
        self.declarative
            .view_model_mut()
            .insert("editor.properties-empty".into(), UiValue::Text(text));
    }

    pub(super) fn focus_project_browser_inspector(&mut self) {
        let entry = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                browser.selected_entry().cloned().or_else(|| {
                    browser
                        .current_location()
                        .map(|location| ProjectBrowserEntryRef {
                            source_id: location.source_id.clone(),
                            entry_key: location.entry_key.clone(),
                        })
                })
            })
            .flatten();
        self.inspector_owner =
            entry.map_or(InspectorOwner::ProjectBrowser, InspectorOwner::Project);
        self.refresh_inspector_binding();
        self.select_inspector_tab();
    }

    pub(super) fn request_project_browser_focus(&mut self) {
        let target = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_browser, |widget| {
                let browser = widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                let state = browser.snapshot();
                if state.asset_view_visible {
                    Some(browser.asset_view_id())
                } else if state.source_tree_visible {
                    Some(browser.source_tree_id())
                } else {
                    None
                }
            })
            .flatten();
        if let Some(target) = target {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .request_focus(target);
        }
    }

    pub(super) fn request_project_browser_rename_focus(&mut self) {
        let target =
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.project_browser, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectBrowser>()
                        .expect("project-browser id must reference ProjectBrowser")
                        .rename_input_id()
                });
        if let Some(target) = target {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .request_focus(target);
        }
    }
}
