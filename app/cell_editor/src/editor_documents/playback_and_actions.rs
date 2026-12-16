//! `EditorDocuments` 的场景动画播放控制、GPU 编码、重排与标签页动作分派。

use super::*;

impl EditorDocuments {
    pub fn play_scene_animation(&mut self) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Some(SceneDocumentView {
            preview, snapshot, ..
        }) = record.surface.scene_mut()
        else {
            return Err("当前文档不是 Scene".into());
        };
        let snapshot = snapshot.as_ref().ok_or("Scene 快照尚未就绪")?;
        preview.ensure_first_animation(snapshot)?;
        preview.play_animation();
        Ok(())
    }
    pub fn scene_animation_playing(&self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .is_some_and(|record| !record.spatial_logic_active() && matches!(record.surface.scene(), Some(SceneDocumentView { preview, .. }) if preview.is_animation_playing()))
    }
    /// Advance the active Scene once per input frame, independently of GPU redraw count.
    pub fn tick_scene_animation(&mut self, delta_seconds: f32) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Ok(());
        };
        if record.spatial_logic_active() {
            return Ok(());
        }
        if let Some(SceneDocumentView {
            preview,
            snapshot: Some(snapshot),
            ..
        }) = record.surface.scene_mut()
        {
            preview.update_animation(snapshot, f64::from(delta_seconds.max(0.)))?;
        }
        Ok(())
    }
    pub fn next_scene_animation(&mut self) -> Result<String, String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Some(SceneDocumentView {
            preview, snapshot, ..
        }) = record.surface.scene_mut()
        else {
            return Err("当前文档不是 Scene".into());
        };
        let snapshot = snapshot.as_ref().ok_or("Scene 快照尚未就绪")?;
        preview.next_animation_clip(snapshot)
    }
    pub fn sync_scene_playback_widgets(&mut self, ui: &mut DeclarativeUi) {
        let visible = self.visible_keys(ui);
        for (key, record) in &self.records {
            if self.active.as_ref() != Some(key) && !visible.contains(key) {
                continue;
            }
            if record.spatial_logic_active() {
                continue;
            }
            if let Some(SceneDocumentView { preview, ids, .. }) = record.surface.scene() {
                let (time, duration) = preview.playback_position();
                let value = if duration > 0. {
                    (time / duration) as f32
                } else {
                    0.
                };
                let value_changed = ui.runtime().scene().with_widget(ids.timeline, |w| {
                    let slider = w.as_any().downcast_ref::<eui::Slider>().unwrap();
                    (slider.value() - slider.normalize_value(value)).abs() > f32::EPSILON
                }) == Some(true);
                if value_changed {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(ids.timeline, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::Slider>()
                                .unwrap()
                                .set_value(value)
                        });
                }
                let text = format!(
                    "帧 {} · {time:.3}/{duration:.2}s{}",
                    (time * 60.).floor() as u64,
                    preview
                        .playback_warning()
                        .map(|s| format!(" · {s}"))
                        .unwrap_or_default()
                );
                let label_changed = ui.runtime().scene().with_widget(ids.time_label, |w| {
                    w.as_any().downcast_ref::<eui::Label>().unwrap().text() != text
                }) == Some(true);
                if label_changed {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(ids.time_label, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::Label>()
                                .unwrap()
                                .set_text(text)
                        });
                }
            }
        }
    }
    pub fn scene_playback_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<(), String>> {
        let record = self.records.get_mut(self.active.as_ref()?)?;
        if record.spatial_logic_active() {
            return None;
        }
        let Some(SceneDocumentView {
            preview,
            ids,
            snapshot: Some(snapshot),
            ..
        }) = record.surface.scene_mut()
        else {
            return None;
        };
        let result = if action.source == ids.timeline
            && matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::EditCancelled
            ) {
            let UiActionValue::Number(value) = action.value else {
                return None;
            };
            if !value.is_finite() {
                return Some(Err("时间必须为有限数".into()));
            }
            preview.ensure_first_animation(snapshot).and_then(|_| {
                let (_, duration) = preview.playback_position();
                preview.seek_animation(snapshot, value.clamp(0., 1.) * duration)
            })
        } else if action.source == ids.playback_loop && action.kind == UiActionKind::ValueChanged {
            let UiActionValue::Bool(value) = action.value else {
                return None;
            };
            preview.set_looping(snapshot, value)
        } else if action.source == ids.playback_speed
            && action.kind == UiActionKind::SelectionChanged
        {
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            else {
                return None;
            };
            key.parse::<f64>()
                .map_err(|_| "无效播放速度".into())
                .and_then(|value| preview.set_speed(snapshot, value))
        } else {
            return None;
        };
        self.sync_scene_playback_widgets(ui);
        Some(result)
    }
    pub fn stop_scene_animation(&mut self) -> Result<(), String> {
        let record = self
            .records
            .get_mut(self.active.as_ref().ok_or("没有打开的Scene")?)
            .ok_or("没有打开的Scene")?;
        let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() else {
            return Err("当前文档不是Scene".into());
        };
        preview.stop_animation();
        Ok(())
    }
    pub fn step_scene_animation_back(&mut self) -> Result<(), String> {
        let record = self
            .records
            .get_mut(self.active.as_ref().ok_or("没有打开的Scene")?)
            .ok_or("没有打开的Scene")?;
        let Some(SceneDocumentView {
            preview,
            snapshot: Some(snapshot),
            ..
        }) = record.surface.scene_mut()
        else {
            return Err("Scene尚未就绪".into());
        };
        preview.ensure_first_animation(snapshot)?;
        preview.step_frame(snapshot, false)
    }
    pub fn pause_scene_animation(&mut self) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() else {
            return Err("当前文档不是 Scene".into());
        };
        preview.pause_animation();
        Ok(())
    }
    pub fn step_scene_animation(&mut self) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Some(SceneDocumentView {
            preview, snapshot, ..
        }) = record.surface.scene_mut()
        else {
            return Err("当前文档不是 Scene".into());
        };
        let snapshot = snapshot.as_ref().ok_or("Scene 快照尚未就绪")?;
        preview.ensure_first_animation(snapshot)?;
        preview.step_animation(snapshot)
    }
    /// Measure each visible toolbar against its own split width.
    pub fn reflow(&mut self, ui: &mut DeclarativeUi) -> bool {
        let mut changed = false;
        for key in self.visible_keys(ui) {
            let Some(record) = self.records.get(&key) else {
                continue;
            };
            if record.spatial_logic_active() {
                continue;
            }
            let Some(toolbar) = (match &record.surface {
                Surface::Preview(document) => document.toolbar(),
                _ => None,
            }) else {
                continue;
            };
            let width = ui
                .runtime()
                .scene()
                .with_widget(record.root, |w| w.bounds().width())
                .unwrap_or(0.);
            let available = (width - 28.).clamp(0., 720.);
            let width_changed = ui.runtime().scene().with_widget(toolbar, |widget| {
                let toolbar = widget
                    .as_any()
                    .downcast_ref::<eui_components::EditToolbar>()
                    .unwrap();
                (toolbar.width() - available).abs() >= 0.5
            }) == Some(true);
            if width_changed {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(toolbar, |widget| {
                        changed |= widget
                            .as_any_mut()
                            .downcast_mut::<eui_components::EditToolbar>()
                            .unwrap()
                            .set_width(available);
                    });
            }
            if let Surface::Preview(document) = &record.surface {
                changed |= document.reflow(ui);
            }
        }
        changed
    }

    pub fn release_unused_material_images(
        &mut self,
        visible: &[String],
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) {
        // One warm target per 3D editor kind, besides all visible split views.
        // Reuse the registry allocations only while their documents remain open.
        let mut live_images = std::collections::BTreeSet::new();
        let mut warm = [None; 4];
        let stats = frame.images.stats();
        let retain = stats.images < 48 && stats.bytes < 192 * 1024 * 1024;
        for (key, record) in &self.records {
            let image = match &record.surface {
                Surface::Preview(doc) => doc.image(),
                Surface::Scene(doc) => Some(doc.image),
                _ => None,
            };
            let Some(image) = image else { continue };
            let active = self.active.as_ref() == Some(key);
            if active || visible.contains(key) {
                live_images.insert(image);
            }
            let slot = match record.kind {
                EditorKind::Model => 0,
                EditorKind::Effect => 1,
                EditorKind::Scene => 2,
                EditorKind::Prefab => 3,
                _ => continue,
            };
            if active
                || (retain
                    && warm[slot].is_none()
                    && self.material_images.contains(&image)
                    && frame
                        .images
                        .get(image)
                        .is_some_and(|t| t.estimated_bytes() <= 16 * 1024 * 1024))
            {
                warm[slot] = Some(image);
            }
        }
        live_images.extend(warm.into_iter().flatten());
        live_images.extend(
            self.active_effect()
                .and_then(|effect| effect.texture_preview_image()),
        );
        for image in self.material_images.difference(&live_images) {
            frame.images.unregister(*image);
        }
        self.material_images = live_images;
    }

    pub fn encode_gpu(
        &mut self,
        ui: &DeclarativeUi,
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) -> Result<bool, String> {
        let visible = self.visible_keys(ui);
        self.release_unused_material_images(&visible, frame);
        #[cfg(feature = "pathtrace")]
        self.retire_recipe_trace_receipts();
        let mut encoded = false;
        for key in visible {
            if let Some(record) = self.records.get_mut(&key) {
                if record.spatial_logic_active() {
                    let mut bp_frame =
                        blueprint_editor_frontend::blueprint_paint::BlueprintGpuFrame {
                            context: frame.context,
                            encoder: frame.encoder,
                            pins: frame.pins,
                            images: frame.images,
                            resources: frame.resources,
                            scale_factor: frame.scale_factor,
                        };
                    if let Some(logic) = record.spatial.as_ref().and_then(|s| s.logic.as_ref()) {
                        encoded |= logic
                            .views
                            .encode_grid(ui.runtime().scene(), &mut bp_frame)?;
                    }
                    continue;
                }
                if let Surface::Preview(document) = &mut record.surface {
                    document.encode(ui, frame);
                }
                if let Surface::Ui(document) = &mut record.surface {
                    match document.views.surface() {
                        ui_editor_frontend::author_view::UiAuthorSurface::Logic => {
                            let mut bp_frame =
                                blueprint_editor_frontend::blueprint_paint::BlueprintGpuFrame {
                                    context: frame.context,
                                    encoder: frame.encoder,
                                    pins: frame.pins,
                                    images: frame.images,
                                    resources: frame.resources,
                                    scale_factor: frame.scale_factor,
                                };
                            encoded |= document
                                .logic
                                .views
                                .encode_grid(ui.runtime().scene(), &mut bp_frame)?;
                        }
                        ui_editor_frontend::author_view::UiAuthorSurface::Layout => {
                            encoded |= document.encode_layout_grid(frame)?;
                        }
                    }
                }
                if let Surface::Blueprint(document) = &record.surface {
                    let mut bp_frame =
                        blueprint_editor_frontend::blueprint_paint::BlueprintGpuFrame {
                            context: frame.context,
                            encoder: frame.encoder,
                            pins: frame.pins,
                            images: frame.images,
                            resources: frame.resources,
                            scale_factor: frame.scale_factor,
                        };
                    encoded |= document
                        .views
                        .encode_grid(ui.runtime().scene(), &mut bp_frame)?;
                }
                if let Some(SceneDocumentView {
                    image,
                    preview,
                    snapshot,
                    ids,
                    ..
                }) = record.surface.scene_mut()
                {
                    let bounds = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |w| w.bounds())
                        .unwrap_or(math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
                    if bounds.width() > 0.
                        && bounds.height() > 0.
                        && preview.encode(frame, *image, bounds, snapshot.as_ref())?
                    {
                        log::trace!(target: "cell_editor_realtime", "scene viewport encoded asset={}", record.asset);
                        encoded = true;
                    }
                }
            }
        }
        Ok(encoded)
    }

    /// Runtime tabs carry no author record. Restore the actual surviving Grid owner
    /// through the same Controller activation path used by normal tab selection.
    pub(crate) fn restore_author_after_runtime(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
    ) -> Option<ProjectControllerOutcome> {
        let project = controller.current_project_id()?;
        let next = ui
            .runtime()
            .scene()
            .with_widget(self.tabs, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>()?;
                grid.active_view_key().map(str::to_owned)
            })
            .flatten()?;
        let record = self.records.get(&next)?;
        if controller.has_pending_operation() {
            // Stop must not replace an in-flight author's view lease. Restore its
            // existing tab until the definite result is consumed.
            let current = self.active.clone()?;
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(self.tabs, |widget| {
                    let grid = widget
                        .as_any_mut()
                        .downcast_mut::<WorkbenchViewGrid>()
                        .unwrap();
                    if let Some(group) = grid
                        .snapshot()
                        .groups
                        .iter()
                        .find(|group| group.view_order.contains(&current))
                    {
                        grid.set_active_view(&group.key, &current);
                    }
                });
            return None;
        }
        Some(controller.open_document(project, record.asset))
    }

    pub fn is_navigation_action(&self, ui: &DeclarativeUi, action: &UiAction) -> bool {
        if action.source == self.tabs {
            return true;
        }
        ui.runtime()
            .scene()
            .with_widget(self.tabs, |widget| {
                let mut navigation = false;
                widget.visit_all_children(&mut |child| {
                    navigation |= child.id() == action.source && child.as_any().is::<TabView>();
                });
                navigation
            })
            .unwrap_or(false)
    }

    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
        action: &UiAction,
    ) -> Option<ProjectControllerOutcome> {
        let project = self
            .project
            .filter(|p| Some(*p) == controller.current_project_id())?;
        if matches!(
            action.kind,
            UiActionKind::SelectionChanged | UiActionKind::Cleared
        ) && let Some(spatial) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .and_then(|record| record.spatial.as_ref())
            && spatial.refresh_local_selection(
                ui,
                action.source,
                controller.project_write_access_for_presentation()
                    && !controller.has_pending_operation()
                    && controller.blueprint_edit_context().is_some(),
            )
        {
            return None;
        }
        if let Some((context, name, target)) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .and_then(|record| record.spatial.as_ref())
            .and_then(|spatial| spatial.local_reference_action(ui, action))
        {
            return Some(controller.create_spatial_local_reference(context, name, target));
        }
        if let Some((context, operation, partial_transform)) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .and_then(|record| record.spatial.as_ref())
            .and_then(|spatial| spatial.host_preset_action(ui, action))
        {
            use cell_id::IdGeneratorExt;
            let mut arguments = std::collections::BTreeMap::from([(
                "behavior.operation".parse().unwrap(),
                cell_semantics::SemanticValue::Text(operation.into()),
            )]);
            if let Some((component, target)) = partial_transform {
                arguments.insert(
                    "behavior.transform_component".parse().unwrap(),
                    cell_semantics::SemanticValue::Text(component.into()),
                );
                arguments.insert(
                    "behavior.target".parse().unwrap(),
                    cell_semantics::SemanticValue::Reference(Box::new(target)),
                );
            }
            return Some(controller.apply_behavior_author_request(
                context,
                cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: blueprint_editor::graph_semantic_ref(
                        context.asset.into_raw(),
                        context.graph,
                    ),
                    operation: "behavior.host_node_create".parse().unwrap(),
                    arguments,
                    expected_revision: Some(context.document_revision),
                    dry_run: false,
                },
                "添加基础组件操作",
            ));
        }
        let moved = action.source == self.tabs && action.kind == UiActionKind::Moved;
        let key = if moved {
            ui.runtime()
                .scene()
                .with_widget(self.tabs, |w| {
                    let state = w
                        .as_any()
                        .downcast_ref::<WorkbenchViewGrid>()
                        .unwrap()
                        .snapshot();
                    state
                        .groups
                        .iter()
                        .find(|g| Some(&g.key) == state.active_group.as_ref())
                        .and_then(|g| g.active_view.clone())
                })
                .flatten()?
        } else {
            if !matches!(
                action.kind,
                UiActionKind::SelectionChanged | UiActionKind::CloseRequested
            ) {
                return None;
            }
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            else {
                return None;
            };
            let valid = ui
                .runtime()
                .scene()
                .with_widget(self.tabs, |w| {
                    if action.source == self.tabs {
                        return action.kind == UiActionKind::SelectionChanged
                            && w.as_any()
                                .downcast_ref::<WorkbenchViewGrid>()
                                .is_some_and(|grid| grid.active_view_key() == Some(key.as_str()));
                    }
                    let mut valid = false;
                    w.visit_all_children(&mut |child| {
                        if child.id() == action.source
                            && let Some(tabs) = child.as_any().downcast_ref::<TabView>()
                        {
                            valid = tabs.pages().iter().any(|p| p.key() == Some(key.as_str()));
                        }
                    });
                    valid
                })
                .unwrap_or(false);
            if !valid {
                return None;
            }
            key.clone()
        };
        let asset = self.records.get(&key)?.asset;
        if controller.has_pending_operation() {
            if let Some(active) = &self.active {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut(self.tabs, |widget| {
                        let grid = widget
                            .as_any_mut()
                            .downcast_mut::<WorkbenchViewGrid>()
                            .unwrap();
                        if let Some(group) = grid
                            .snapshot()
                            .groups
                            .iter()
                            .find(|g| g.view_order.contains(active))
                        {
                            grid.set_active_view(&group.key, active);
                        }
                    });
            }
            return Some(ProjectControllerOutcome {
                status: "文档操作进行中，请稍候".into(),
                ..Default::default()
            });
        }
        if action.kind != UiActionKind::CloseRequested {
            return Some(controller.open_document(project, asset));
        }
        let Some(record) = self.records.get(&key) else {
            return None;
        };
        match record.document_view.map_or_else(
            || controller.document_close_handle(asset, record.kind),
            |view| Ok(Some(view)),
        ) {
            Ok(Some(baseline)) => match controller.release_document_view(baseline, true) {
                Ok(()) => {
                    self.closing.remove(&key);
                }
                Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {
                    self.closing.insert(key, baseline);
                    return Some(ProjectControllerOutcome {
                        status: "正在同步最后一笔编辑，同步后关闭文档".into(),
                        ..Default::default()
                    });
                }
                Err(error) => {
                    controller.report_document_close_error(error);
                    return Some(ProjectControllerOutcome {
                        status: "文档关闭失败，已保留编辑视图".into(),
                        ..Default::default()
                    });
                }
            },
            Ok(None) => {}
            Err(error) => {
                controller.report_document_close_error(error);
                return Some(ProjectControllerOutcome {
                    status: "无法确认要关闭的文档".into(),
                    ..Default::default()
                });
            }
        }
        Some(self.finish_tab_close(ui, controller, project, asset, key))
    }

    pub(super) fn finish_tab_close(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
        project: db::ProjectId,
        asset: AssetId,
        key: String,
    ) -> ProjectControllerOutcome {
        let mut next = None;
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.tabs, |w| {
                let grid = w.as_any_mut().downcast_mut::<WorkbenchViewGrid>().unwrap();
                grid.close_view(&key);
                let state = grid.snapshot();
                next = state
                    .groups
                    .iter()
                    .find(|g| Some(&g.key) == state.active_group.as_ref())
                    .and_then(|g| g.active_view.clone())
                    .or_else(|| state.groups.iter().find_map(|g| g.active_view.clone()));
            });
        let document_closed = self.records.remove(&key).is_some_and(|mut record| {
            if let Surface::Scene(document) = &mut record.surface {
                document.cancel_view_interaction();
            }
            true
        });
        if self.preview_image.as_ref() == Some(&key) {
            self.preview_image = None;
        }
        let was_active = controller
            .active_document()
            .is_some_and(|(id, _)| id == asset);
        if document_closed {
            // Every open document owns one set of CPU/GPU resource references. Closing an
            // inactive tab must release those references too; activation never does.
            controller.close_document(asset);
        }
        if was_active {
            self.active = None;
            if let Some(record) = next.as_ref().and_then(|key| self.records.get(key)) {
                return controller.open_document(project, record.asset);
            }
        }
        ProjectControllerOutcome {
            status: "已关闭文档视图；修改保留在项目中".into(),
            ..Default::default()
        }
    }
}
